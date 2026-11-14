package com.stykanimate.engine

import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.HandlerThread
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Audio focus on a device: playback's focus is granted, taken by another holder (as another app would take it) for good and
 * for a while, and given back; headphones pulled stop playback. No engine: the class calls no native method, and this test
 * loads none. Another app's request is played by a second focus request of this process, which Android treats the same way.
 */
@RunWith(AndroidJUnit4::class)
class AudioFocusTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val audio = context.getSystemService(AudioManager::class.java)
    private val thread = HandlerThread("audio-focus-test").apply { start() }
    private val handler = Handler(thread.looper)
    private val events = LinkedBlockingQueue<String>()
    private val listener = object : AudioFocus.Listener {
        override fun onFocusLost(transient: Boolean) {
            events.add(if (transient) "lost for a while" else "lost")
        }

        override fun onBecomingNoisy() {
            events.add("noisy")
        }
    }
    private lateinit var focus: AudioFocus
    private val others = mutableListOf<AudioFocusRequest>()

    @Before
    fun open() {
        focus = AudioFocus(context, listener, handler)
    }

    @After
    fun close() {
        focus.close()
        others.forEach { audio.abandonAudioFocusRequest(it) }
        thread.quitSafely()
    }

    /** Another app asking for the sound. */
    private fun another(gain: Int): Int {
        val request = AudioFocusRequest.Builder(gain)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
            .setOnAudioFocusChangeListener({}, handler)
            .build()
        others.add(request)
        return audio.requestAudioFocus(request)
    }

    private fun granted() {
        // A call on the device refuses every request: nothing here can be tested then.
        assumeTrue("audio focus is refused (a call in progress?)", focus.request())
        assertTrue(focus.held)
    }

    @Test
    fun anotherAppTakingTheSoundForGoodStopsPlayback() {
        granted()
        assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, another(AudioManager.AUDIOFOCUS_GAIN))
        assertEquals("lost", events.poll(5, TimeUnit.SECONDS))
        assertFalse("the focus is given up: the next play asks again", focus.held)
        // Asking again takes it back from the other holder.
        assertTrue(focus.request())
    }

    @Test
    fun aCallTakingTheSoundForAWhileStopsPlaybackAndNothingResumesByItself() {
        granted()
        assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, another(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT))
        assertEquals("lost for a while", events.poll(5, TimeUnit.SECONDS))
        audio.abandonAudioFocusRequest(others.removeAt(0))
        assertNull("the sound coming back starts nothing", events.poll(1, TimeUnit.SECONDS))
        assertFalse(focus.held)
    }

    @Test
    fun aNotificationPlayingAlongsideIsLeftToAndroid() {
        granted()
        assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, another(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_MAY_DUCK))
        assertNull("ducking does not stop playback", events.poll(1, TimeUnit.SECONDS))
        assertTrue(focus.held)
    }

    @Test
    fun headphonesPulledStopPlaybackOnlyWhilePlaying() {
        // The system's broadcast cannot be sent by an app; its receiver is given the intent Android would deliver.
        val pulled = Intent(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        focus.noisy.onReceive(context, pulled)
        assertNull("not playing: nothing to stop", events.poll(200, TimeUnit.MILLISECONDS))
        granted()
        focus.noisy.onReceive(context, pulled)
        assertEquals("noisy", events.poll(1, TimeUnit.SECONDS))
    }

    @Test
    fun givingTheSoundBackEndsEveryCallback() {
        granted()
        focus.abandon()
        assertFalse(focus.held)
        assertEquals(AudioManager.AUDIOFOCUS_REQUEST_GRANTED, another(AudioManager.AUDIOFOCUS_GAIN))
        assertNull("a focus given back is not lost again", events.poll(1, TimeUnit.SECONDS))
        focus.close()
        assertTrue(runCatching { focus.request() }.isFailure)
    }
}
