package com.stykanimate.app.core

import android.view.MotionEvent
import android.view.SurfaceHolder
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.structuralEqualityPolicy
import com.stykanimate.engine.DockModifier
import com.stykanimate.engine.PointerKind
import com.stykanimate.engine.PointerPhase
import com.stykanimate.engine.Press
import com.stykanimate.engine.StageEvent
import com.stykanimate.engine.StykCore
import com.stykanimate.engine.generated.CommandState
import com.stykanimate.engine.generated.Dialogs
import com.stykanimate.engine.generated.Documents
import com.stykanimate.engine.generated.Editor
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.Home
import com.stykanimate.engine.generated.Recovery
import com.stykanimate.engine.generated.Share
import com.stykanimate.engine.generated.Jobs
import com.stykanimate.engine.generated.Notices
import com.stykanimate.engine.generated.Playhead
import com.stykanimate.engine.generated.Registry
import com.stykanimate.engine.generated.Selection
import com.stykanimate.engine.generated.Stage
import com.stykanimate.engine.generated.Strip
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.WireMessages
import java.io.File
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The interface's one connection to the application core (docs/ANDROID-INTERFACE.md, "The core"). Every screen reads the
 * core's facts here, one [Section] per section of facts, and sends everything it does through here: commands by their
 * registry id, the stage's input, the system's lifecycle. Nothing here computes anything about a document.
 *
 * **Threads.** The core runs on its own thread and tells this connection when it published new facts; a thread of this
 * connection (`styk-facts`) then takes them (the binding decodes only the sections that changed) and publishes every
 * changed section in one Compose snapshot, so a frame never shows half of a change and the main thread never decodes.
 * Every message call returns at once from any thread (the binding copies and posts it).
 */
@Stable
class CoreConnection private constructor() : AutoCloseable {
    private lateinit var core: StykCore

    /** Every command with its label, icon, enabled state, why not, toggle state: what buttons and menus show. */
    val registry = Section(Registry.EMPTY)

    /** The open projects; which one is in front (none: Home). */
    val documents = Section(Documents.EMPTY)

    /** The frame on show and playback. */
    val playhead = Section(Playhead.EMPTY)

    /** What is selected, and the Properties panel's sections for it. */
    val selection = Section(Selection.EMPTY)

    /** The window of the timeline the screen asked for ([setTimelineWindow]). */
    val timeline = Section(Timeline.EMPTY)

    /** What the person is told now: confirmations, warnings, errors, work in progress. */
    val notices = Section(Notices.EMPTY)

    /** The file pickers the core asks for. */
    val dialogs = Section(Dialogs.EMPTY)

    /** Work in progress: opening, saving, exporting, importing, with its progress. */
    val jobs = Section(Jobs.EMPTY)

    /** The stage's view of the project in front: its canvas, its zoom, whether the picture is current. */
    val stage = Section(Stage.EMPTY)

    /** The editor's chrome: whether Undo and Redo have something to do, the gesture label, the frame box. */
    val editor = Section(Editor.EMPTY)

    /** The frames strip: the Simple timeline's cards in the timeline window's frames. */
    val strip = Section(Strip.EMPTY)

    /** Home: whether it shows, the projects as the person arranged them (scopes, search, window), Start's canvases, its asks. */
    val home = Section(Home.EMPTY)

    /** Share's export: running, its progress and time left, and the file the last one made. */
    val share = Section(Share.EMPTY)

    /** The unsaved work an earlier run left: the recovery offer and its copies. */
    val recovery = Section(Recovery.EMPTY)

    private val stageEventState = mutableStateOf<StageEvent?>(null, structuralEqualityPolicy())

    /** The last thing that happened to the stage's graphics (a backend opened or refused, a device lost, a failure). */
    val stageEvent: State<StageEvent?> get() = stageEventState

    private val commandsById = derivedStateOf { registry.value.commands.associateBy(CommandState::id) }

    /**
     * The command [id] as the registry has it now, or a disabled stand-in while the registry has not crossed yet (and for
     * an id it does not know). Read inside a composable through [rememberCommand], which recomposes only when this one
     * command changes.
     */
    fun command(id: String): CommandState = commandsById.value[id] ?: CommandState.EMPTY.copy(id = id)

    // --- Facts in -----------------------------------------------------------------------------------------------------

    private val pump: ExecutorService = Executors.newSingleThreadExecutor { runnable -> Thread(runnable, "styk-facts").apply { isDaemon = true } }
    private val queued = AtomicBoolean(false)

    @Volatile
    private var shown: Facts = Facts.EMPTY

    private val listener = object : StykCore.Listener {
        override fun onFacts(serial: Long) {
            if (queued.compareAndSet(false, true)) pump.execute { queued.set(false); pull() }
        }

        override fun onStageEvent(event: StageEvent) {
            Snapshot.withMutableSnapshot { stageEventState.value = event }
        }
    }

    /** Takes the newest facts and publishes the sections that changed, all in one snapshot. */
    private fun pull() {
        val facts = core.facts()
        // Under the lock, so that a test's pull on its own thread and this connection's never publish out of order.
        synchronized(this) {
            if (facts === shown || facts.serial < shown.serial) return
            shown = facts
            Snapshot.withMutableSnapshot {
                registry.publish(facts.registry)
                documents.publish(facts.documents)
                playhead.publish(facts.playhead)
                selection.publish(facts.selection)
                timeline.publish(facts.timeline)
                notices.publish(facts.notices)
                dialogs.publish(facts.dialogs)
                jobs.publish(facts.jobs)
                stage.publish(facts.stage)
                editor.publish(facts.editor)
                strip.publish(facts.strip)
                home.publish(facts.home)
                share.publish(facts.share)
                recovery.publish(facts.recovery)
            }
        }
    }

    // --- Commands and messages ----------------------------------------------------------------------------------------

    /** Runs a registry command by its id: what a button, a menu item or a tile does. */
    fun run(command: String) = core.run(command)

    /** Runs a registry command that takes a number (a frame, an amount). */
    fun run(command: String, number: Double) = core.run(command, number)

    /** Runs a registry command that takes a text (a name). */
    fun run(command: String, text: String) = core.run(command, text)

    /** Any messages of the generated writers, in one batch, in order. */
    fun send(write: WireMessages.() -> Unit) = core.send(write)

    fun seek(tick: Double) = core.seek(tick)

    /** Plays, or pauses while playing. */
    fun play() = core.play()

    /** Opens a project file in the app's own storage (a sample, a recovery copy). Its progress shows in [jobs]. */
    fun open(file: File) = core.open(file)

    /** Opens a provider's document the system's picker gave. */
    fun open(address: String, name: String, mime: String = "") = core.open(address, name, mime)

    fun newDocument() = core.newDocument()

    fun activate(document: Long) = core.activate(document)

    fun answerDialog(dialog: Long, address: String, name: String) = core.answerDialog(dialog, address, name)

    /** Answers a picker of [dialogs] with nothing: the person dismissed it. */
    fun dismissDialog(dialog: Long) = core.answerDialog(dialog, null)

    fun dismissNotice(notice: Long) = core.dismissNotice(notice)

    fun cancelJob(job: Long) = core.cancelJob(job)

    /** The rows and frames of the timeline the screen shows: [timeline] holds only those. */
    fun setTimelineWindow(firstRow: Int, rows: Int, firstFrame: Int, frames: Int) = core.setTimelineWindow(firstRow, rows, firstFrame, frames)

    fun setLanguage(locale: String) = core.setLanguage(locale)

    // --- Input --------------------------------------------------------------------------------------------------------

    /** A `MotionEvent` of the stage's view, with its history: the core decides what fingers and pens mean. */
    fun motion(event: MotionEvent) = core.motion(event)

    /**
     * Ends whatever the stage's fingers began (the interface took the gesture, a sheet opened over it): [event] is the
     * last event the stage saw, sent again as cancelled. Its contacts leave nothing behind.
     */
    fun cancel(event: MotionEvent) {
        val cancelled = MotionEvent.obtain(event)
        cancelled.action = MotionEvent.ACTION_CANCEL
        try {
            core.motion(cancelled)
        } finally {
            cancelled.recycle()
        }
    }

    /** One pointer event in the stage's logical pixels, for what does not arrive as a `MotionEvent`. */
    fun pointer(id: Int, phase: PointerPhase, kind: PointerKind, x: Float, y: Float, timeMillis: Long) = core.pointer(id, phase, kind, x, y, timeMillis)

    /** A pinch the interface recognised: zooms the stage about a point, in logical pixels. */
    fun zoom(factor: Float, x: Float, y: Float) = core.zoom(factor, x, y)

    /** Two fingers moving together: pans the stage, in logical pixels. */
    fun pan(dx: Float, dy: Float) = core.pan(dx, dy)

    /** A button of the modifier dock: pressed, released, lost, or toggled without a pointer. */
    fun modifier(modifier: DockModifier, press: Press, timeMillis: Long) = core.modifier(modifier, press, timeMillis)

    /** The window, in logical pixels, and whether the primary pointer is coarse: at start and whenever it changes. */
    fun device(coarse: Boolean, width: Float, height: Float) = core.device(coarse, width, height)

    /** Physical pixels per logical pixel of the stage's view. */
    fun setDensity(density: Float) = core.setDensity(density)

    // --- The stage and the lifecycle ----------------------------------------------------------------------------------

    /** The stage's `SurfaceHolder.Callback`: the surface handed over, resized and lost. */
    val surfaceCallback: SurfaceHolder.Callback get() = core.surfaceCallback

    /** `onStart`. */
    fun foreground() = core.foreground()

    /** `onStop`: unsaved work gets its recovery copy now. */
    fun background() = core.background()

    /** `onTrimMemory(level)`. */
    fun trimMemory(level: Int) = core.trimMemory(level)

    // --- Tests --------------------------------------------------------------------------------------------------------

    /** What the JVM and instrumented tests do with a connection (never the interface itself). */
    val testing: Testing by lazy { Testing() }

    inner class Testing internal constructor() {
        /** The core's own test calls: its clock, its waits, its CPU painter. */
        val core: StykCore.Testing get() = this@CoreConnection.core.testing

        /**
         * Waits until the core's facts satisfy [until], then publishes them to the sections on this thread at once, so a
         * screenshot or an assertion that follows sees them. Not on the main thread.
         */
        fun await(timeoutMillis: Long = 10_000, until: (Facts) -> Boolean): Facts {
            val facts = runCatching { core.awaitFacts(timeoutMillis, until) }.getOrElse { failure ->
                val last = this@CoreConnection.core.facts()
                throw AssertionError("${failure.message}: playhead ${last.playhead}, editor ${last.editor}, notices ${last.notices.notices}", failure)
            }
            pull()
            return facts
        }

        /** The stage's picture at [width] × [height] pixels, painted on the CPU from the frame the core shows (ARGB). */
        fun paint(width: Int, height: Int): IntArray = core.paint(width, height)
    }

    // --- Closing ------------------------------------------------------------------------------------------------------

    /** Stops the core and this connection's thread. Not on the main thread, unless the activity is finishing. */
    override fun close() {
        core.close()
        pump.shutdown()
        pump.awaitTermination(2, TimeUnit.SECONDS)
    }

    companion object {
        /**
         * Starts the core and connects to it. Blocks until the core has started (tens of milliseconds): call it from a
         * background thread, never the main thread.
         */
        fun start(config: StykCore.Config): CoreConnection {
            val connection = CoreConnection()
            connection.core = StykCore.start(config, connection.listener)
            return connection
        }
    }
}
