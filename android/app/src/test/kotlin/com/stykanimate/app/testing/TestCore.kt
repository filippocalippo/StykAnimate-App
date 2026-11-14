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
