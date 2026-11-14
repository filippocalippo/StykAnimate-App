package com.stykanimate.shell

import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.engine.Backend
import com.stykanimate.engine.StykPanicException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * What the stage presents on a real surface is what the CPU rasterizer draws of the same draw list, by the app's parity rule
 * (D13), on each backend this device can open; a lost device is drawn again right; a panic on the render thread reaches Kotlin.
 */
@RunWith(AndroidJUnit4::class)
class SurfaceTest {
    /**
     * The documents `styk-raster`'s GPU parity test compares, at its ticks, and two project files with pictures. Every case is
     * compared and measured; a case listed in [knownGaps] for this backend and GPU is reported and does not fail the test.
     */
    private val cases = listOf(
        "mesh-instances.json" to 1,
        "outlined-text.json" to 0,
        "smoke.json" to 12,
        "pose-native.json" to 6,
        "explosions.json" to 6,
        "drawing-cel.json" to 0,
        "project-images.styk" to 0,
        "modern-media.piv" to 30,
    )

    /**
     * Differences that are not the stage's, found on a phone and reported to the code that owns them (docs/ANDROID.md, "What is
     * left"). The parity rule is not loosened for them: each is still compared, measured and printed, and the test fails if one
     * starts to pass, so the list is shortened when its cause is fixed.
     *
     * - `project-images.styk` on a letterboxed portrait surface: the GPU renderer draws a strip of the document's background
     *   picture inside the canvas, the CPU rasterizer does not (also on a desktop GPU: the ignored test
     *   `a_background_picture_partly_outside_a_letterboxed_canvas_draws_the_same_on_both_renderers` in `styk-android`).
     * - `mesh-instances.json` on a Mali GPU through GLES: the 3D mesh's faces are not drawn (Vulkan on the same GPU draws them).
     */
    private fun knownGap(backend: Backend, gpu: String, name: String, width: Int, height: Int): Boolean = when {
        name == "project-images.styk" && backend != Backend.CPU && height > width -> true
        name == "mesh-instances.json" && backend == Backend.GLES && gpu.contains("Mali") -> true
        else -> false
    }

    @Test
    fun vulkanDrawsWhatTheCpuDraws() = drawsWhatTheCpuDraws(Backend.VULKAN)

    @Test
    fun glesDrawsWhatTheCpuDraws() = drawsWhatTheCpuDraws(Backend.GLES)

    @Test
    fun theCpuBackendPostsWhatTheCpuDraws() = drawsWhatTheCpuDraws(Backend.CPU)

    private fun drawsWhatTheCpuDraws(backend: Backend) {
        launch(listOf(backend)).use { scenario ->
            val stage = scenario.stage()
            val opened = stage.waitFor("$backend opens", allowFailure = true) { it.presented > 0 }
            measure("backend $backend: ${stage.description}${stage.failure?.let { " ($it)" } ?: ""}")
            assumeTrue("$backend cannot draw on this device: ${stage.failure}", !opened.failed && opened.backend == backend)
            // Every case is compared before the test fails, so one run shows every picture that differs.
            val failures = mutableListOf<String>()
            for ((name, tick) in cases) {
                fixture(name).use { document ->
                    stage.showAndWait(document, tick)
                    val status = stage.status
                    val what = "$backend $name tick $tick at ${status.width}x${status.height}"
                    val parity = scenario.surfaceAgainstCpu(stage, "$backend-$name-$tick")
                    val gap = knownGap(backend, stage.description, name, status.width, status.height)
                    measure("parity $what: solid ${parity.solid}, mean ${"%.4f".format(parity.mean)}, raw ${"%.4f".format(parity.raw)}, max ${parity.max}" +
                        if (gap) " (a known gap, not the stage's)" else "")
                    when {
                        gap && parity.passes -> failures += "$what passes now: take it out of the known gaps"
                        !gap && !parity.passes -> failures += "$what: $parity"
                    }
                }
            }
            stage.show(null, 0)
            assertTrue(failures.joinToString("\n"), failures.isEmpty())
        }
    }

    /** The app's order when Vulkan fails to start on a phone: reported, and GLES (or the CPU) draws, with no crash. */
    @Test
    fun aVulkanThatFailsToStartFallsThroughToTheNextBackend() {
        launch(refuse = Backend.VULKAN).use { scenario ->
            val stage = scenario.stage()
            val status = stage.waitFor("a frame from the next backend") { it.presented > 0 }
            measure("refused Vulkan: ${stage.description}")
            assertTrue("$status", !status.failed && status.backend != Backend.VULKAN && status.backend != null)
            fixture("pose-native.json").use { document ->
                stage.showAndWait(document, 6)
                assertPasses("after Vulkan was refused", scenario.surfaceAgainstCpu(stage, "refused-vulkan"))
            }
            stage.show(null, 0)
        }
    }

    @Test
    fun aLostDeviceIsReportedAndTheFrameDrawnAgainOnANewOne() {
        launch().use { scenario ->
            val stage = scenario.stage()
            stage.waitFor("the first frame") { it.presented > 0 }
            assumeTrue("the stage draws on the CPU here: no device to lose", stage.status.backend != Backend.CPU)
            // A project with pictures, which have to be made again on the new device.
            fixture("modern-media.piv").use { document ->
                stage.showAndWait(document, 30)
                val before = stage.status
                stage.loseDeviceForTest()
                val after = stage.waitFor("a new device and the frame on it") { it.deviceLosses == 1 && it.presented > before.presented }
                assertEquals(before.backend, after.backend)
                assertPasses("after a lost device", scenario.surfaceAgainstCpu(stage))
                waitForLive("one device, the new one") { it.devices == 1L }
            }
        }
    }

    @Test
    fun aPanicOnTheRenderThreadStopsTheStageAndReachesKotlin() {
        launch().use { scenario ->
            val stage = scenario.stage()
            val first = stage.waitFor("the first frame") { it.presented > 0 }
            stage.failForTest()
            val panic = assertThrows(StykPanicException::class.java) { stage.awaitPresented(first.presented + 1_000, FRAME_TIMEOUT_MILLIS) }
            assertTrue(panic.message, panic.message!!.contains("a test asked the render thread to fail"))
            val status = stage.status
            assertTrue("$status", status.failed && status.stopped && !status.attached)
            waitForLive("the stopped stage released its window, surface and device") { it.windows == 0L && it.surfaces == 0L && it.devices == 0L }
        }
    }
}
