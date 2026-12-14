package com.stykanimate.app.testing

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.engine.Backend
import com.stykanimate.engine.PointerKind
import com.stykanimate.engine.PointerPhase
import com.stykanimate.engine.StykCore
import com.stykanimate.engine.generated.Facts
import org.junit.Assume.assumeTrue
import java.io.File
import java.nio.file.Files

/**
 * The real core in a JVM test of the app (docs/ANDROID-INTERFACE.md, "Testing", level 1): the binding built for this
 * computer (`npm run android:jvm` builds it), started with `Platform.TEST` (in-memory services, a clock that moves only
 * when the test says, the CPU for the stage), connected through the same [CoreConnection] the app uses. A test skips,
 * saying so, when the binding is not built.
 */
object TestCore {
    private val library = System.getProperty("styk.jvmLibrary")?.let(::File)
    private val repository = System.getProperty("styk.repository")?.let(::File)

    /** Skips the calling test when the binding for this computer is not built. */
    fun assumeBuilt() = assumeTrue("the binding for this computer is not built: npm run android:jvm builds $library", library?.isFile == true)

    /**
     * A JVM test has no Android main thread, and every thread of it may wait for the core. The library guards its blocking
     * calls with a main-thread check that reads Android's main looper; the library's own tests replace it, and this does the
     * same from another module (the guard is internal to the library: docs/ANDROID-INTERFACE.md names the gap).
     */
    private val backgroundThreads: Unit by lazy {
        val field = Class.forName("com.stykanimate.engine.Threads").getDeclaredField("isMainThread")
        field.isAccessible = true
        field.set(null, { false })
    }

    /** Starts a core in a scratch folder and connects to it. Close it at the end of the test (`use`). */
    fun start(): CoreConnection {
        assumeBuilt()
        backgroundThreads
        val folder = Files.createTempDirectory("styk-app-test").toFile().apply { deleteOnExit() }
        return CoreConnection.start(StykCore.Config(folder, StykCore.Platform.TEST, listOf(Backend.CPU)))
    }

    /** Real desktop disk services and codecs for native import/export tests. A test owns the folder. */
    fun startDisk(folder: File): CoreConnection {
        assumeBuilt()
        backgroundThreads
        return CoreConnection.start(StykCore.Config(folder, StykCore.Platform.ANDROID, listOf(Backend.CPU)))
    }

    /** A file of the repository by its path from the repository's root. */
    fun file(path: String): File = repository!!.resolve(path)

    /** The sample project Home opens (the app's build copies the same file into its assets). */
    val sample: File get() = file(System.getProperty("styk.sample")!!)
}

/** Opens the sample as Home's tile does and waits until the editor has its frames, its timeline and its stage. */
fun CoreConnection.openSample(): Facts {
    open(TestCore.sample)
    return testing.await { it.documents.active != 0L && it.playhead.total > 0 && !it.playhead.pending && it.editor.frames > 0 }
}

/**
 * Gives the stage a surface in memory of [width] × [height] pixels at [density] (as a phone's surface view does), fits the
 * artboard to it (the registry's `zoom-reset`, the stage's Fit), waits for the picture, and returns it as ARGB words.
 * Pointers then are in the stage's logical pixels: `width / density` wide.
 */
fun CoreConnection.stageAt(width: Int, height: Int, density: Float, publish: Boolean = true): IntArray {
    val size = Triple(width, height, density)
    if (attached[this] != size) {
        val before = stage.value
        testing.core.attach(width, height, density)
        run("zoom-reset")
        // A new size refits the artboard: the stage's facts change once its picture answers it.
        // Paparazzi may ask for the picture while Compose is measuring the stage. An await that
        // synchronously calls pull() would then publish mutable state into that composition as the
        // background pump is publishing it globally. Only non-composable tests need a synchronous pull.
        val ready: (Facts) -> Boolean = { it.stage !== before && it.stage.ready }
        runCatching {
            if (publish) testing.await(3_000, ready) else testing.core.awaitFacts(3_000, ready)
        }
        attached[this] = size
    }
    return testing.paint(width, height)
}

/**
 * Where a figure's stroke is in a stage picture ([width] pixels wide, ARGB), as a person finds one: a dark pixel with the
 * white artboard close on both sides (so not the pasteboard at the artboard's edge), the middle one of all such pixels
 * (a stick's body: a figure's very end is its artwork, which moves the figure). Pressing a segment's body poses its joint
 * (the core's rule), so a drag from there poses the figure. Null when no stroke is on the artboard.
 */
fun strokeIn(pixels: IntArray, width: Int, density: Float = 1f): Pair<Float, Float>? = strokesIn(pixels, width, density).let { it.getOrNull(it.size / 2) }

/**
 * Every pixel of a figure's stroke in a stage picture (see [strokeIn]), top to bottom: dark, with the white artboard within
 * eight logical pixels on both sides, across or along (a stroke is thicker on a tablet's zoom).
 */
fun strokesIn(pixels: IntArray, width: Int, density: Float = 1f): List<Pair<Float, Float>> {
    fun white(index: Int) = index in pixels.indices && pixels[index] and 0xffffff == 0xffffff
    fun dark(pixel: Int) = (pixel shr 16 and 0xff) < 90 && (pixel shr 8 and 0xff) < 90 && (pixel and 0xff) < 90
    val reach = (8 * density).toInt()
    return pixels.indices.filter { index ->
        val x = index % width
        x >= reach && x < width - reach && dark(pixels[index]) &&
            ((white(index - reach) && white(index + reach)) || (white(index - reach * width) && white(index + reach * width)))
    }.map { (it % width).toFloat() to (it / width).toFloat() }
}

/**
 * Poses a figure with one finger as a person does on the stage laid out at [width] × [height] pixels and [density]: a tap
 * on a stick selects its figure, then a press there and a drag poses the joint the stick turns. A press that turns out to
 * take the figure itself (its very end) is let go and undone, and the next point along the strokes is tried. Leaves the
 * finger down, mid-drag, and returns where it is (logical pixels); [release] lets go.
 */
fun CoreConnection.poseAStick(width: Int, height: Int, density: Float): Pair<Float, Float> {
    val strokes = strokesIn(stageAt(width, height, density), width, density)
    check(strokes.isNotEmpty()) { "no figure on the stage" }
    for (attempt in 1..9) {
        val (x, y) = strokes[strokes.size * attempt / 10]
        val at = x / density to y / density
        fingers(PointerPhase.DOWN, at, afterMillis = 600)
        fingers(PointerPhase.UP, at, afterMillis = 80)
        testing.await { !it.selection.pending }
        fingers(PointerPhase.DOWN, at, afterMillis = 600)
        var last = at
        for (step in 1..10) {
            last = (at.first + step * 5f) to (at.second - step * 3f)
            fingers(PointerPhase.MOVE, last)
        }
        val kind = runCatching { testing.await(2_000) { it.editor.gestureKind != 0 }.editor.gestureKind }.getOrDefault(0)
        if (kind == 1) return last
        val before = editor.value
        fingers(PointerPhase.UP, last)
        testing.await { it.editor.gestureKind == 0 }
        if (kind == 0) continue
        if (before.undo) { run("undo"); testing.await { it.editor.redo } }
    }
    error("no stick of the stage posed a joint")
}

/** Lifts the finger [poseAStick] left down, where it is. */
fun CoreConnection.release(at: Pair<Float, Float>) = fingers(PointerPhase.UP, at)

/** The size each core's stage was last given ([stageAt]), so that the same size is not waited for twice. */
private val attached = java.util.WeakHashMap<CoreConnection, Triple<Int, Int, Float>>()

/** The time a pointer event says, on the core's clock: a test moves the clock itself. */
private var clock = 1_000L

/**
 * Fingers on the stage, as the core's touch model receives them from a `MotionEvent` (logical pixels of the stage). Each
 * call is one event of every finger in [points], in order; [phase] applies to all of them.
 */
fun CoreConnection.fingers(phase: PointerPhase, vararg points: Pair<Float, Float>, afterMillis: Long = 16) {
    clock += afterMillis
    points.forEachIndexed { id, (x, y) -> pointer(id, phase, PointerKind.FINGER, x, y, clock) }
}

/** A quick tap of [count] fingers together anywhere on the stage: the core undoes with two and redoes with three. */
fun CoreConnection.multiTap(count: Int) {
    val points = Array(count) { (300f + 40f * it) to 260f }
    fingers(PointerPhase.DOWN, *points, afterMillis = 400)
    fingers(PointerPhase.UP, *points, afterMillis = 60)
}
