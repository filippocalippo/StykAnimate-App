package com.stykanimate.engine

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper

/**
 * Playback's share of the phone's sound, which Android hands out as audio focus (docs/ANDROID.md, "Sound").
 *
 * The binding calls [request] when the core starts playing (the timeline's play or a scrub) and [abandon] when it stops. When
 * another app takes the sound for good (music, a video) or for a while (a call, an assistant, navigation), or when the sound
 * is about to come out of the speaker because headphones were pulled or a Bluetooth device went away, [Listener] says so and
 * the binding sends the core the command that stops playback. Playback is not resumed by itself when the sound comes back:
 * the person presses play again, as in other editors. A short loss that lets others play quietly alongside (a notification)
 * is left to Android, which lowers the volume by itself.
 *
 * The rest of the sound path (the AAudio stream, its clock, reopening it on a new device) is the engine's, in Rust: this class
 * holds no stream and calls no native method. Every callback arrives on [handler]'s thread (the main thread unless another is
 * given) and must only post the command, never wait.
 */
class AudioFocus(
    context: Context,
    private val listener: Listener,
    private val handler: Handler = Handler(Looper.getMainLooper()),
) : AutoCloseable {
    /** What the binding does when the sound is taken away: stop playback through the core's command. */
    interface Listener {
        /** Another app took the sound: for good (`transient` false) or for a while (a call: `transient` true). */
        fun onFocusLost(transient: Boolean)

        /** The sound is about to move from headphones to the speaker (`ACTION_AUDIO_BECOMING_NOISY`). */
        fun onBecomingNoisy()
    }

    private val context = context.applicationContext ?: context
    private val audio = this.context.getSystemService(AudioManager::class.java)
    private val lock = Any()
    private var heldFocus = false
    private var listening = false
    private var closed = false

    private val focus: AudioFocusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build(),
        )
        // A loss with ducking is Android's to handle (it lowers the volume); nothing here pauses for it.
        .setWillPauseWhenDucked(false)
        .setAcceptsDelayedFocusGain(false)
        .setOnAudioFocusChangeListener({ change -> changed(change) }, handler)
        .build()

    internal val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && held) listener.onBecomingNoisy()
        }
    }

    /** Whether playback holds the focus now. */
    val held: Boolean get() = synchronized(lock) { heldFocus }

    /**
     * Asks for the sound before playback starts. False when Android refuses it (a call is in progress): the binding then
     * plays nothing, as the core's playback without sound does.
     */
    fun request(): Boolean {
        synchronized(lock) {
            check(!closed) { "AudioFocus is closed" }
            if (heldFocus) return true
            if (audio.requestAudioFocus(focus) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return false
            heldFocus = true
            if (!listening) {
                val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
                if (Build.VERSION.SDK_INT >= 33) {
                    context.registerReceiver(noisy, filter, null, handler, Context.RECEIVER_NOT_EXPORTED)
                } else {
                    context.registerReceiver(noisy, filter, null, handler)
                }
                listening = true
            }
            return true
        }
    }

    /** Run Android's potentially blocking binder calls on the focus handler, not on Styk's render thread.
     * A denied request (for example during a call) is an interruption too. Closing wins over queued work. */
    internal fun follow(playing: Boolean) {
        handler.post {
            val denied = synchronized(lock) {
                if (closed) return@post
                if (playing) !request() else {
                    release()
                    false
                }
            }
            if (denied) listener.onFocusLost(transient = true)
        }
    }

    /** Gives the sound back when playback stops. Nothing happens when it is not held. */
    fun abandon() {
        synchronized(lock) { release() }
    }

    /** Gives the sound back and stops listening for good. */
    override fun close() {
        synchronized(lock) {
            release()
            closed = true
        }
    }

    private fun release() {
        if (heldFocus) {
            audio.abandonAudioFocusRequest(focus)
            heldFocus = false
        }
        if (listening) {
            context.unregisterReceiver(noisy)
            listening = false
        }
    }

    private fun changed(change: Int) {
        val transient = when (change) {
            AudioManager.AUDIOFOCUS_LOSS -> false
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> true
            else -> return
        }
        // The focus is given up whatever the loss: the next play asks again, and nothing resumes by itself.
        val wasHeld = synchronized(lock) {
            val was = heldFocus
            release()
            was
        }
        if (wasHeld) listener.onFocusLost(transient)
    }
}
