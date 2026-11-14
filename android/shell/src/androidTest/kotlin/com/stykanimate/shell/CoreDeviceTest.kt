package com.stykanimate.shell

import android.graphics.Bitmap
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.PixelCopy
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.engine.StykCore
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.Facts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * The application core on the phone (docs/ANDROID.md, "The Kotlin API"): started with the device's services, its stage on a
 * real surface drawing what its own CPU picture shows (D13), a pen's `MotionEvent`s with their history and pressure making
 * one stroke, and a contact the system cancelled (a palm) leaving nothing.
 */
@RunWith(AndroidJUnit4::class)
class CoreDeviceTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    private fun start(): StykCore {
        val folder = context.filesDir.resolve("styk-core-test-${System.nanoTime()}").apply { mkdirs() }
        return StykCore.start(StykCore.Config(folder, StykCore.Platform.ANDROID, context = context))
    }

    private fun <T> withCore(test: (StykCore, ActivityScenario<CoreActivity>) -> T): T = start().use { core ->
        ActivityScenario.launch(CoreActivity::class.java).use { scenario ->
            scenario.onActivity { it.attach(core) }
            try {
                test(core, scenario)
            } finally {
                scenario.onActivity { it.detach() }
            }
        }
    }

    /** A repository fixture copied into the app's own storage, as a project the person saved there. */
    private fun project(name: String) = context.filesDir.resolve("styk-core-test-projects").apply { mkdirs() }.resolve(name).apply { writeBytes(asset("fixtures/$name")) }

    private fun surface(scenario: ActivityScenario<CoreActivity>): Triple<IntArray, Int, Int> {
        var width = 0
        var height = 0
        scenario.onActivity { width = it.surfaceView.width; height = it.surfaceView.height }
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val thread = HandlerThread("pixel-copy").apply { start() }
        try {
            var result = PixelCopy.ERROR_UNKNOWN
            for (attempt in 0 until 40) {
                val done = CountDownLatch(1)
                scenario.onActivity { PixelCopy.request(it.surfaceView, bitmap, { code -> result = code; done.countDown() }, Handler(thread.looper)) }
                assertTrue("the surface was read back", done.await(30, TimeUnit.SECONDS))
                if (result != PixelCopy.ERROR_SOURCE_NO_DATA) break
                Thread.sleep(50)
            }
            assertEquals("PixelCopy's result", PixelCopy.SUCCESS, result)
        } finally {
            thread.quitSafely()
        }
        val pixels = IntArray(width * height)
        bitmap.getPixels(pixels, 0, width, 0, 0, width, height)
        bitmap.recycle()
        return Triple(pixels, width, height)
    }

    @Test
    fun theCoreOpensAProjectOnThePhoneAndItsStageDrawsWhatItsCpuPictureShows() = withCore { core, scenario ->
        core.open(project("pose-native.json"))
        core.testing.awaitFacts(60_000) { it.documents.projects.size == 1 && !it.playhead.pending }
        core.seek(6.0)
        core.testing.awaitFacts(30_000) { it.playhead.shownTick == 6.0 && it.playhead.stageReady }
        val presented = core.stage.status.presented
        core.stage.waitFor("the frame on the surface") { it.presented > presented }
        val (pixels, width, height) = surface(scenario)
        val parity = core.testing.compareWithCpu(pixels, width, height, dumpPath("core-pose-native-6"))
        measure("core stage: ${core.stage.description}: parity solid ${parity.solid}, mean ${"%.4f".format(parity.mean)}, max ${parity.max}")
        assertTrue("$parity", parity.passes)
    }

    private fun stroke(core: StykCore, tool: Int, cancel: Boolean, x0: Float, y0: Float) {
        val start = SystemClock.uptimeMillis()
        val properties = arrayOf(MotionEvent.PointerProperties().apply { id = 0; toolType = tool })
        fun at(t: Float) = arrayOf(MotionEvent.PointerCoords().apply { x = x0 + 300 * t; y = y0 + 120 * t; pressure = 0.3f + 0.6f * t; size = 0.05f })
        val source = if (tool == MotionEvent.TOOL_TYPE_STYLUS) InputDevice.SOURCE_STYLUS else InputDevice.SOURCE_TOUCHSCREEN
        fun event(action: Int, time: Long, t: Float) = MotionEvent.obtain(start, time, action, 1, properties, at(t), 0, 0, 1f, 1f, 0, 0, source, 0)
        val down = event(MotionEvent.ACTION_DOWN, start, 0f)
        core.motion(down)
        down.recycle()
        // One move event carrying four historical samples each, as the system batches them between frames.
        for (frame in 0 until 6) {
            val move = event(MotionEvent.ACTION_MOVE, start + 16L * frame + 4, (frame * 5 + 1) / 31f)
            for (sample in 2..5) move.addBatch(start + 16L * frame + 4L * sample, at((frame * 5 + sample) / 31f), 0)
            core.motion(move)
            move.recycle()
        }
        val end = event(if (cancel) MotionEvent.ACTION_CANCEL else MotionEvent.ACTION_UP, start + 110, 1f)
        core.motion(end)
        end.recycle()
    }

    private fun drawingLayers(facts: Facts) = facts.timeline.window.count { it.drawing }

    @Test
    fun aPenStrokeBecomesOneStrokeAndACancelledPalmLeavesNothing() = withCore { core, scenario ->
        core.newDocument()
        core.testing.awaitFacts(60_000) { it.documents.projects.size == 1 && !it.playhead.pending }
        core.setWorkspace(Workspace.DRAW)
        core.testing.awaitFacts { it.stage.workspace == 1 }
        var (x, y) = 0f to 0f
        scenario.onActivity { x = it.surfaceView.width / 2f - 150; y = it.surfaceView.height / 2f - 60 }
        // A pen: one stroke, on a drawing layer it makes.
        stroke(core, MotionEvent.TOOL_TYPE_STYLUS, cancel = false, x, y)
        val drawn = core.testing.awaitFacts(30_000) { drawingLayers(it) == 1 && it.documents.projects.single().unsaved }
        measure("core pen stroke: ${drawn.timeline.window.first { it.drawing }.name}")
        // A palm on the drawing: a finger the system cancels. The drawing layer is as it was. (On a document with no drawing
        // layer yet, Draw makes one at the press: reported, docs/ANDROID.md, "What is left".)
        Thread.sleep(300)
        val before = core.facts().timeline.window.first { it.drawing }.version
        stroke(core, MotionEvent.TOOL_TYPE_FINGER, cancel = true, x, y + 200)
        Thread.sleep(800)
        val after = core.facts()
        assertEquals("the cancelled contact made no layer", 1, drawingLayers(after))
        assertEquals("the cancelled contact changed nothing the drawing shows", before, after.timeline.window.first { it.drawing }.version)
    }

    /**
     * Per frame of a scrub with the core behind the stage, on the small and the large scene: what the main thread spends
     * (the seek sent, then the facts that bring the frame read and decoded) and how long until the stage shows the frame.
     * Reported, not asserted: the budget (1 ms at the 95th percentile on the main thread) is read from these lines.
     */
    @Test
    fun theMainThreadsCostPerFrameWithTheCoreBehindTheStage() {
        val workloads = listOf("small", "large").filter { assetExists("workload-$it.json") }
        assumeTrue("the workloads are generated by npm run android:test (perf/workloads.mjs)", workloads.isNotEmpty())
        for (id in workloads) withCore { core, _ ->
            val file = context.filesDir.resolve("styk-core-test-projects").apply { mkdirs() }.resolve("workload-$id.json").apply { writeBytes(asset("workload-$id.json")) }
            core.open(file)
            val opened = core.testing.awaitFacts(120_000) { it.documents.projects.size == 1 && !it.playhead.pending && it.playhead.stageReady }
            core.setTimelineWindow(0, 12, 0, 48)
            val frames = minOf(opened.playhead.total, 61)
            val main = LongArray(frames - 1)
            val shown = DoubleArray(frames - 1)
            for (tick in 1 until frames) {
                val started = System.nanoTime()
                var spent = 0L
                var at = System.nanoTime()
                core.seek(tick.toDouble())
                spent += System.nanoTime() - at
                var facts = core.facts()
                while (!(facts.playhead.shownTick == tick.toDouble() && facts.playhead.stageReady)) {
                    if (System.nanoTime() - started > 30_000_000_000) throw AssertionError("frame $tick was not shown within 30 s")
                    Thread.sleep(1)
                    at = System.nanoTime()
                    val next = core.facts()
                    // A read that brought nothing new is a frame the main thread would not have been woken for.
                    if (next !== facts) spent += System.nanoTime() - at
                    facts = next
                }
                main[tick - 1] = spent / 1000
                shown[tick - 1] = (System.nanoTime() - started) / 1e6
            }
            val sortedMain = main.sorted()
            val sortedShown = shown.sorted()
            measure("core $id on ${Build.MODEL} (${core.stage.description}): per frame over ${frames - 1}: main thread median ${sortedMain[sortedMain.size / 2]} µs, " +
                "95th ${sortedMain[(sortedMain.size - 1) * 95 / 100]} µs, worst ${sortedMain.last()} µs; shown in median ${"%.1f".format(sortedShown[sortedShown.size / 2])} ms, worst ${"%.1f".format(sortedShown.last())} ms")
        }
    }
}
