package com.stykanimate.app.core

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateOf
import com.stykanimate.app.BuildConfig
import com.stykanimate.app.home.IncomingFiles
import com.stykanimate.engine.Backend
import com.stykanimate.engine.StykCore
import com.stykanimate.engine.StykException
import java.io.File
import java.lang.ref.WeakReference
import java.util.UUID

/** Where the app's core is: still starting, running, or unable to start (with what the binding said). */
sealed interface CoreState {
    data object Starting : CoreState

    data class Ready(val core: CoreConnection) : CoreState

    data class Failed(val message: String) : CoreState
}

/**
 * The process's one core (docs/ANDROID-INTERFACE.md, "The core"): started once, on a thread of its own, the first time the
 * app asks, and kept for the life of the process, across activities and rotations. The activity passes the lifecycle on
 * ([CoreConnection.foreground], [CoreConnection.background], [CoreConnection.trimMemory]); the system ending the process
 * ends it (unsaved work has its recovery copy from `background`).
 */
class CoreHolder(context: Context) {
    private val context = context.applicationContext
    private val incoming = IncomingFiles(this.context)
    private var visible: Boolean? = null
    private var activity: WeakReference<Activity>? = null

    /** An intent on recreation is already queued if the original process (and its core) is still alive. */
    internal val processToken = UUID.randomUUID().toString()

    private val current = mutableStateOf<CoreState>(CoreState.Starting)

    /** The core's state; the app's root shows a quiet start until it is [CoreState.Ready]. */
    val state: State<CoreState> get() = current

    @Volatile
    private var started = false

    /** Starts the core on a background thread unless it is started already. Any thread; returns at once. */
    fun start() {
        synchronized(this) {
            if (started) return
            started = true
        }
        Thread({
            val next = try {
                val folder = File(context.filesDir, "styk")
                if (!folder.isDirectory && !folder.mkdirs() && !folder.isDirectory) {
                    throw StykException("Cannot create the StykAnimate project folder")
                }
                val backends = if (BuildConfig.RASTER_PROBE) listOf(Backend.CPU) else Backend.AUTO
                CoreState.Ready(CoreConnection.start(StykCore.Config(folder, backends = backends, context = context)))
            } catch (failure: StykException) {
                CoreState.Failed(failure.message ?: failure.toString())
            } catch (failure: UnsatisfiedLinkError) {
                CoreState.Failed(failure.message ?: failure.toString())
            }
            // Activity callbacks and arrivals run on this same thread. A cold start cannot miss an early stop,
            // or leave a stale activity bound to the share sheet. Provider work itself stays off the main thread.
            Handler(Looper.getMainLooper()).post {
                if (next is CoreState.Ready) {
                    val core = next.core
                    core.setActivity(activity?.get())
                    visible?.let { if (it) core.foreground() else core.background() }
                    incoming.attach(core)
                }
                current.value = next
            }
        }, "styk-core-start").start()
    }

    internal fun receive(intent: Intent?) = incoming.receive(intent)

    internal fun started() {
        visible = true
        connection?.foreground()
    }

    internal fun resumed(owner: Activity) {
        activity = WeakReference(owner)
        connection?.setActivity(owner)
    }

    internal fun paused(owner: Activity) {
        if (activity?.get() !== owner) return
        activity = null
        connection?.setActivity(null)
    }

    internal fun stopped() {
        visible = false
        connection?.background()
    }

    /** The running core, or null before it is ready. */
    val connection: CoreConnection? get() = (current.value as? CoreState.Ready)?.core
}
