package com.stykanimate.app.core

import android.content.Context
import androidx.compose.runtime.State
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import com.stykanimate.engine.StykCore
import com.stykanimate.engine.StykException
import java.io.File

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
class CoreHolder(private val context: Context) {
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
                val folder = File(context.filesDir, "styk").apply { mkdirs() }
                CoreState.Ready(CoreConnection.start(StykCore.Config(folder)))
            } catch (failure: StykException) {
                CoreState.Failed(failure.message ?: failure.toString())
            } catch (failure: UnsatisfiedLinkError) {
                CoreState.Failed(failure.message ?: failure.toString())
            }
            Snapshot.withMutableSnapshot { current.value = next }
        }, "styk-core-start").start()
    }

    /** The running core, or null before it is ready. */
    val connection: CoreConnection? get() = (current.value as? CoreState.Ready)?.core
}
