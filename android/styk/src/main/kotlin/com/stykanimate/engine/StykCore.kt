package com.stykanimate.engine

import android.content.Context
import android.content.res.Configuration
import android.view.MotionEvent
import android.view.SurfaceHolder
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.FactsDecoder
import com.stykanimate.engine.generated.MotionSampleBatch
import com.stykanimate.engine.generated.Wire
import com.stykanimate.engine.generated.WireMessages
import com.stykanimate.engine.generated.activate
import com.stykanimate.engine.generated.advanceClock
import com.stykanimate.engine.generated.answerDialog
import com.stykanimate.engine.generated.background
import com.stykanimate.engine.generated.cancelJob
import com.stykanimate.engine.generated.device
import com.stykanimate.engine.generated.dismissNotice
import com.stykanimate.engine.generated.foreground
import com.stykanimate.engine.generated.hold
import com.stykanimate.engine.generated.language
import com.stykanimate.engine.generated.modifier
import com.stykanimate.engine.generated.newDocument
import com.stykanimate.engine.generated.openAddress
import com.stykanimate.engine.generated.openFile
import com.stykanimate.engine.generated.pan
import com.stykanimate.engine.generated.play
import com.stykanimate.engine.generated.pausePlayback
import com.stykanimate.engine.generated.pointer
import com.stykanimate.engine.generated.run
import com.stykanimate.engine.generated.seek
import com.stykanimate.engine.generated.stageDensity
import com.stykanimate.engine.generated.timelineWindow
import com.stykanimate.engine.generated.workspace
import com.stykanimate.engine.generated.trimMemory
import com.stykanimate.engine.generated.zoom
import java.io.File

/**
 * The application core (docs/ANDROID.md, "The Kotlin API"): the app's state, its commands, its documents and its stage,
 * running on a thread of its own. A screen reads [facts] and sends messages; it never holds a document or edits one.
 *
 * **Threads.** One core thread owns the core, the stage's graphics device and its surface. Every call here may come from any
 * thread and returns at once (it copies what it was given and posts it to the core's thread, a few microseconds), except
 * [start] and the waits of [Testing], which block and refuse the main thread, and the stage's `surfaceDestroyed`, which
 * waits for the core's thread to let go of the surface (one frame at most), as Android requires. Nothing the core does ever
 * waits for the main thread, and the main thread never waits for the core: a slow command delays the next facts, never a
 * frame of the interface.
 *
 * **Facts.** The core publishes its facts after each turn, one buffer per section (`generated/<Part>Wire.kt`), and calls
 * [Listener.onFacts]. [facts] returns them as immutable values; a section that did not change is the same object as in the
 * previous [Facts], so a screen compares by reference. Only the sections that changed cross and are decoded, so the cost
 * per frame follows what a screen shows (the timeline's window, the selection's rows), never the document's size.
 *
 * **Messages.** Everything a screen does is a message: [send] writes any of them (the generated writers, one file per part)
 * into one batch; the methods below are the common ones. Messages run on the core's thread in the order sent.
 */
class StykCore private constructor(
    @Volatile private var handle: Long,
    /** Where the core runs: on a phone, or on a computer for tests. */
    val platform: Platform,
) : AutoCloseable {

    /** Where a core runs. */
    enum class Platform(internal val code: Int) {
        /** On Android, with the system's files, sound, fonts and the document providers. */
        ANDROID(0),

        /**
         * On a computer, for tests (`gradlew :styk:test`): files on disk in [Config.dataDir], settings, recovery and
         * palettes in memory, no sound, and a clock that moves only when a test moves it ([Testing.advanceClock]), so the
         * facts are the same on every run. The stage draws on the CPU into [Testing.paint].
         */
        TEST(1),
    }

    /** How a core starts. */
    class Config @JvmOverloads constructor(
        /** The app's own storage: settings, recovery copies, the projects folder. Must exist. */
        val dataDir: File,
        val platform: Platform = Platform.ANDROID,
        /** Tried in order for the stage: Vulkan, then GLES, then the CPU, unless the app chooses. */
        val backends: List<Backend> = Backend.AUTO,
        /** A catalogue locale ("en", "it"), or empty for the system's. [StykCore.setLanguage] changes it later. */
        val language: String = "",
        /**
         * The app's context, on Android: the documents the person picks (`ContentResolver`), playback's audio focus, the
         * display's density and the person's language for text. Null on a computer.
         */
        val context: Context? = null,
    )

    /** What the core tells the app, on the core's thread: return at once, never wait for the main thread there. */
    interface Listener {
        /** New facts were published (`serial` grows by one each time): post a frame to the main thread and read [facts] there. */
        fun onFacts(serial: Long) {}

        /** Something happened to the stage (a backend opened, a device lost, the stage stopped). */
        fun onStageEvent(event: StageEvent) {}
    }

    /** The platform halves on Android (documents, clipboard, sharing), for [setActivity]. */
    private var bridge: AndroidBridge? = null

    /** Playback's audio focus on Android: held while the core plays, and a loss pauses it (docs/ANDROID.md, "Sound"). */
    private var focus: AudioFocus? = null
    @Volatile
    private var playing = false

    /** The render thread carries just the serial and one playback bit. Never decode the entire editor or
     * make a blocking Android audio service request here; the UI's facts reader runs separately. */
    internal fun published(serial: Long, now: Boolean, listener: Listener?) {
        if (now != playing) {
            playing = now
            focus?.follow(now)
        }
        listener?.onFacts(serial)
    }

    private val decoder = FactsDecoder()
    private val known = LongArray(Wire.SECTION_COUNT + 1)
    private val batch = WireMessages()
    private val samples = MotionSampleBatch(MOTION_CAPACITY)

    /** Read a current selection (0), library (1) or camera monitor (2) picture off the main thread: width, height, ARGB words. */
    fun preview(kind: Int, token: Long): IntArray? {
        Threads.requireBackground("Reading a drawing preview")
        if (kind !in 0..2 || token <= 0L) return null
        return NativeBridge.corePreview(handle(), kind, token)
    }

    private fun handle(): Long = handle.takeIf { it != 0L } ?: throw StykException("this core is closed")

    // --- Facts ---------------------------------------------------------------------------------------------------------

    /**
     * The newest facts. Any thread; never waits. Copies and decodes only the sections that changed since the last call
     * (none at all when nothing did: the same [Facts] is returned). Costs microseconds for a screen's worth of facts.
     */
    fun facts(): Facts = synchronized(decoder) {
        val changed = NativeBridge.coreFacts(handle(), known) ?: return decoder.facts
        decoder.update(known[0], known.copyOfRange(1, known.size), changed)
    }

    // --- Messages ------------------------------------------------------------------------------------------------------

    /**
     * Sends messages written by [write] into one batch, run on the core's thread in order. Any thread; never waits. The
     * writers are the generated extensions of [WireMessages] (`run`, `seek`, `editProperty`, …), one file per part.
     */
    fun send(write: WireMessages.() -> Unit) {
        synchronized(batch) {
            batch.clear()
            batch.write()
            if (batch.count > 0) NativeBridge.coreSend(handle(), batch.buffer, batch.size)
        }
    }

    /** Runs a registry command by its id ("undo", "select-all"): what a button, a menu item or a shortcut does. */
    fun run(command: String) = send { this.run(command, Double.NaN, "") }

    /** Runs a registry command that takes a number (a frame, an amount). */
    fun run(command: String, number: Double) = send { this.run(command, number, "") }

    /** Runs a registry command that takes a text (a name). */
    fun run(command: String, text: String) = send { this.run(command, Double.NaN, text) }

    fun seek(tick: Double) = send { this.seek(tick) }

    /** Plays, or pauses while playing. */
    fun play() = send { this.play() }

    /** Ordered and idempotent even if the last play or pause has not yet reached published facts. */
    fun pause() = send { this.pausePlayback() }

    /** A system callback can already be in the handler when a closing core releases focus. */
    private fun interrupted() {
        try {
            pause()
        } catch (failure: StykException) {
            if (handle != 0L) throw failure
        }
    }

    /** Opens a project file by its path (the app's own storage, a test's folder). Progress shows in the `jobs` facts. */
    fun open(file: File) = send { this.openFile(file.path) }

    /** Opens a provider's document: the `content://` address the system's picker gave, its display name and type. */
    @JvmOverloads
    fun open(address: String, name: String, mime: String = "", readOnly: Boolean = false) =
        send { this.openAddress(address, name, mime, readOnly) }

    /** Opens a new animation. */
    fun newDocument() = send { this.newDocument() }

    /** Brings an open project to the front (`Project.id`). */
    fun activate(document: Long) = send { this.activate(document) }

    /** Answers a file picker of the `dialogs` facts with a file, or null when the person dismissed it. */
    fun answerDialog(dialog: Long, file: File?) = send { this.answerDialog(dialog, file?.path ?: "", "", "", false) }

    /** Answers a file picker of the `dialogs` facts with a provider's document. */
    @JvmOverloads
    fun answerDialog(dialog: Long, address: String, name: String, readOnly: Boolean = false) =
        send { this.answerDialog(dialog, "", address, name, readOnly) }

    fun dismissNotice(notice: Long) = send { this.dismissNotice(notice) }

    fun cancelJob(job: Long) = send { this.cancelJob(job) }

    /** The rows and frames of the timeline the screen shows: the `timeline` facts hold only those. */
    fun setTimelineWindow(firstRow: Int, rows: Int, firstFrame: Int, frames: Int) = send { this.timelineWindow(firstRow, rows, firstFrame, frames) }

    /** The interface's language: a catalogue locale, or empty for the system's. Labels in the facts follow it. */
    fun setLanguage(locale: String) = send { this.language(locale) }

    /**
     * The activity in front (`onResume`, and null at `onPause`): a finished export's share sheet opens over it. Without one
     * it opens as a task of its own.
     */
    fun setActivity(activity: android.app.Activity?) {
        bridge?.activity = activity?.let { java.lang.ref.WeakReference(it) }
    }

    /** Switches the workspace; the `stage` facts say which is on. */
    fun setWorkspace(workspace: Workspace) = send { this.workspace(workspace.code) }

    /**
     * The activity's configuration (`onConfigurationChanged`, and once at start, which [start] does from its context): the
     * display's density and the person's language reach the text tool's fonts.
     */
    fun configurationChanged(configuration: Configuration) {
        val locale = if (configuration.locales.isEmpty) "" else configuration.locales[0].toLanguageTag()
        NativeBridge.platformConfigure(configuration.densityDpi, locale)
    }

    // --- Input ---------------------------------------------------------------------------------------------------------

    /**
     * One `MotionEvent` on the stage's view, with its history: every sample (pressure, tilt, orientation, the pen's
     * buttons, its time) reaches the core in one call, and the core decides what fingers, pens and the mouse mean
     * (docs/native/stage.md, "Touch"). Coordinates are the view's physical pixels. Call it from the view's
     * `onTouchEvent` (and `onGenericMotionEvent` for hover); nothing is allocated per sample.
     */
    fun motion(event: MotionEvent) {
        synchronized(samples) {
            samples.clear()
            Motion.write(event, samples)
            if (samples.count > 0) NativeBridge.coreMotion(handle(), samples.buffer, samples.count)
        }
    }

    /**
     * One pointer event, in the stage's logical pixels, for what does not come as a `MotionEvent` (a test, a gesture a
     * recogniser passes on). [timeMillis] is on the monotonic clock.
     */
    @JvmOverloads
    fun pointer(id: Int, phase: PointerPhase, kind: PointerKind, x: Float, y: Float, timeMillis: Long, button: Int = 0, modifiers: Int = 0) =
        send { this.pointer(id, phase.code, kind.code, button, modifiers, x, y, timeMillis) }

    /** A pinch: zooms the stage by [factor] about a point in logical pixels. */
    fun zoom(factor: Float, x: Float, y: Float) = send { this.zoom(factor, x, y) }

    /** Two fingers moving together: pans the stage, in logical pixels. */
    fun pan(dx: Float, dy: Float) = send { this.pan(dx, dy) }

    /**
     * A button of the modifier dock (docs/native/stage.md, "Touch"): held while another finger works it is a one-off, a
     * quick tap that steered nothing latches it. [timeMillis] is on the monotonic clock.
     */
    fun modifier(modifier: DockModifier, press: Press, timeMillis: Long) = send { this.modifier(modifier.code, press.code, timeMillis) }

    /** The device: a coarse primary pointer (a phone, a tablet) and the window in logical pixels. At start and on resize. */
    fun device(coarse: Boolean, width: Float, height: Float) = send { this.device(coarse, width, height) }

    /** Physical pixels per logical pixel of the stage's view (`resources.displayMetrics.density`). */
    fun setDensity(density: Float) = send { this.stageDensity(density) }

    // --- Lifecycle -----------------------------------------------------------------------------------------------------

    /** `onStop`: the app is in the background; unsaved work gets its recovery copy now. */
    fun background() = send { this.background() }

    /** `onStart`: the app is in front again. */
    fun foreground() = send { this.foreground() }

    /**
     * `onTrimMemory(level)`: what the core lets go of depends on the level (frames of projects behind, then every kept
     * frame and picture). Also releases the stage's graphics device when no surface is attached.
     */
    fun trimMemory(level: Int) {
        send { this.trimMemory(MemoryPressure.of(level).code) }
        stage.trimMemory()
    }

    // --- The stage -----------------------------------------------------------------------------------------------------

    /**
     * The core's stage: add [surfaceCallback] to the stage's `SurfaceView` holder. It draws the project in front, with
     * every overlay, on the core's thread; a lost surface and a lost device are the core's to handle.
     */
    val stage: StykStage = StykStage(NativeBridge.coreStage(handle()))

    /** The stage's `SurfaceHolder.Callback`: the surface handed over, resized and lost. */
    val surfaceCallback: SurfaceHolder.Callback get() = stage

    // --- Tests ---------------------------------------------------------------------------------------------------------

    /** What tests do with a core: available on every platform, but [Testing.advanceClock] only on [Platform.TEST]. */
    val testing: Testing = Testing()

    inner class Testing internal constructor() {
        /** Moves the core's clock forward (a [Platform.TEST] core only: its clock moves only so). */
        fun advanceClock(millis: Int) = send { this.advanceClock(millis) }

        /**
         * Gives the core's stage a surface in memory of [width] × [height] physical pixels at [density] physical pixels a
         * logical one, as a phone's `SurfaceView` would: its view, picking and drags then work on a computer. Pointers are
         * in logical pixels (`width / density` wide).
         */
        @JvmOverloads
        fun attach(width: Int, height: Int, density: Float = 1f) {
            setDensity(density)
            NativeBridge.coreTestAttach(handle(), width, height)
        }

        /**
         * Compares a picture read back from the core's stage (`PixelCopy`, `width × height` ARGB words) with the core's own
         * CPU picture of the frame it shows, by the app's parity rule (D13). When it fails and [dump] names a path in the
         * app's own storage, both pictures are written beside it. Not on the main thread.
         */
        @JvmOverloads
        fun compareWithCpu(argb: IntArray, width: Int, height: Int, dump: String? = null): Parity {
            Threads.requireBackground("Comparing with the CPU's picture")
            return Parity.fromNative(NativeBridge.coreTestCompare(handle(), argb, width, height, dump))
        }

        /**
         * Opt-in timing snapshot, without causing a paint: submitted count, backend, device losses,
         * window post ms, frame latency/build ms, paint ms and four painter subtimings. The last seven
         * are -1 when unavailable (CPU or before the first sampled post). Not touch-to-photon timing.
         */
        fun frameTimings(): DoubleArray = NativeBridge.coreTestMetrics(handle())

        /** The core's thread works for [millis] milliseconds, as a slow command would. */
        fun hold(millis: Int) = send { this.hold(millis) }

        /**
         * Waits until the facts satisfy [until], and returns them; throws after [timeoutMillis]. Not on the main thread.
         */
        fun awaitFacts(timeoutMillis: Long = 10_000, until: (Facts) -> Boolean): Facts {
            Threads.requireBackground("Waiting for the core's facts")
            val deadline = System.nanoTime() + timeoutMillis * 1_000_000
            while (true) {
                val facts = facts()
                if (until(facts)) return facts
                if (System.nanoTime() > deadline) throw StykException("the facts did not come within $timeoutMillis ms (serial ${facts.serial})")
                Thread.sleep(2)
            }
        }

        /**
         * The stage's picture drawn on the CPU from the frame the core shows, over the pasteboard, [width] × [height] pixels
         * from the top left (the size [attach] gave), as ARGB words (`Bitmap.setPixels`): a screenshot test's picture. Waits
         * for the frame the stage asked for, up to [timeoutMillis]. Not on the main thread.
         */
        @JvmOverloads
        fun paint(width: Int, height: Int, timeoutMillis: Long = 10_000): IntArray {
            Threads.requireBackground("Painting the stage on the CPU")
            val deadline = System.nanoTime() + timeoutMillis * 1_000_000
            while (true) {
                try {
                    return NativeBridge.coreTestPaint(handle(), width, height)
                } catch (waiting: StykException) {
                    // The frame the stage asked for is still being built: asked again shortly.
                    if (waiting.message != "the stage has no frame yet" || System.nanoTime() > deadline) throw waiting
                    Thread.sleep(5)
                }
            }
        }
    }

    // --- Closing -------------------------------------------------------------------------------------------------------

    /**
     * Stops the core: its thread, its workers and its stage end, and the device, the surface and the documents are
     * released. Unsaved work is not saved: call [background] first when the system may end the app. Waits for the core's
     * thread to end (up to a few seconds): not on the main thread, unless the activity is finishing.
     */
    override fun close() {
        val closing = synchronized(this) { handle.also { handle = 0L } }
        if (closing == 0L) return
        focus?.close()
        stage.close()
        NativeBridge.coreClose(closing)
    }

    companion object {
        /** Samples one `MotionEvent` can carry at most (its history and its pointers); more are dropped, oldest first. */
        const val MOTION_CAPACITY = 1024

        /**
         * Starts a core: its thread, then the core on it with the platform's services, with nothing open (Home). Blocks
         * until the core has started (tens of milliseconds; more on the first start after an install): call it from a
         * background thread. Throws [StykException] when the core cannot start.
         */
        @JvmStatic
        @JvmOverloads
        fun start(config: Config, listener: Listener? = null): StykCore {
            Threads.requireBackground("Starting the core")
            val context = config.context
            context?.let { NativeBridge.platformConfigure(it.resources.configuration.densityDpi, it.resources.configuration.locales.let { l -> if (l.isEmpty) "" else l[0].toLanguageTag() }) }
            val native = NativeCoreListener(listener)
            val bridge = context?.let { AndroidBridge(it) }
            val handle = NativeBridge.coreStart(config.dataDir.path, config.platform.code, config.backends.map { it.code }.toIntArray(), config.language, native, bridge)
            val core = StykCore(handle, config.platform)
            core.bridge = bridge
            if (context != null) {
                // Losing the sound or unplugging headphones pauses playback; a second loss cannot resume it.
                core.focus = AudioFocus(context, object : AudioFocus.Listener {
                    override fun onFocusLost(transient: Boolean) = core.interrupted()

                    override fun onBecomingNoisy() = core.interrupted()
                })
            }
            native.core = core
            return core
        }
    }
}

/** The workspaces (the band's Animate, Draw and Build). */
enum class Workspace(internal val code: Int) { ANIMATE(0), DRAW(1), BUILD(2) }

/** A pointer's phase, as [StykCore.pointer] sends it. */
enum class PointerPhase(internal val code: Int) { DOWN(0), MOVE(1), UP(2), CANCEL(3) }

/** What made a pointer event: the core gives each its own slop and gestures. */
enum class PointerKind(internal val code: Int) { MOUSE(0), PEN(1), FINGER(2) }

/**
 * A button of the modifier dock (docs/native/stage.md, "Touch"): what it does depends on the workspace and the tool, and
 * the core offers the set for each.
 */
enum class DockModifier(internal val code: Int) {
    /** The right button: bends a joint. */
    BEND(0),
    /** Ctrl: a joint's drag changes its segment's length. */
    STRETCH(1),
    /** Shift: a tap adds the figure to the selection. */
    ADD(2),
    /** Alt: a joint's drag rotates and scales the whole figure. */
    TRANSFORM(3),
    /** R held: drags move the joints' handles. */
    HANDLES(4),
    /** D held: a 3D part's drag moves it toward or away. */
    DEPTH(5),
    /** Shift in Draw: a straight line from the last stroke. */
    LINE(6),
    /** Alt in Draw: picks a colour from the canvas. */
    PICK(7),
    /** Ctrl in Draw: a drag resizes the brush. */
    SIZE(8),
    /** Alt in Draw's selection: removes from it. */
    SUBTRACT(9),
    /** Shift in Draw's shapes: snaps the angles to 15°. */
    SNAP(10),
}

/** What a finger did to a dock button. */
enum class Press(internal val code: Int) {
    /** A finger went down on it. */
    DOWN(0),
    /** That finger lifted: a quick tap that steered nothing latches the button, or releases its latch. */
    UP(1),
    /** The finger was lost: the hold ends, nothing latches. */
    CANCEL(2),
    /** Pressed without a pointer (a keyboard, assistive technology): latches or releases. */
    TOGGLE(3),
}

/** `onTrimMemory`'s levels as the core reads them. */
internal enum class MemoryPressure(val code: Int) {
    MODERATE(0),
    LOW(1),
    CRITICAL(2);

    companion object {
        // ComponentCallbacks2: RUNNING_MODERATE 5, RUNNING_LOW 10, RUNNING_CRITICAL 15, UI_HIDDEN 20, BACKGROUND 40, COMPLETE 80.
        fun of(level: Int): MemoryPressure = when {
            level >= 80 || level == 15 -> CRITICAL
            level >= 40 || level == 10 -> LOW
            else -> MODERATE
        }
    }
}

