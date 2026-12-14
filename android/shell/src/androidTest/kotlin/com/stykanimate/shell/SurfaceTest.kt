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
     * - `mesh-instances.json` on a Mali GPU through GLES: the 3D mesh's faces are not drawn (Vulkan on the same GPU draws them).
     */
    private fun knownGap(backend: Backend, gpu: String, name: String): Boolean = when {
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
                    val gap = knownGap(backend, stage.description, name)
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

    /**
     * The Mali GLES experiment (docs/ANDROID.md, "What is left"): `mesh-instances.json`'s 3D faces with the renderer's four
     * samples per pixel and with one. The faces are the only part drawn with a 4-sample depth buffer whose colour resolves
     * into a page of an array texture; if they appear with one sample, that is where Mali's GLES fails. Reported, not
     * asserted: one phone run tells.
     */
    @Test
    fun glesDrawsTheMeshFacesWithOneSampleAndWithFour() {
        launch(listOf(Backend.GLES)).use { scenario ->
            val stage = scenario.stage()
            val opened = stage.waitFor("GLES opens", allowFailure = true) { it.presented > 0 }
            assumeTrue("GLES cannot draw on this device: ${stage.failure}", !opened.failed && opened.backend == Backend.GLES)
            fixture("mesh-instances.json").use { document ->
                // Both clearing and changing MSAA post work. Clear resets the painter, so set the mode
                // afterwards and drain that turn too, or the comparison can race a blank presentation.
                for (single in listOf(true, false)) {
                    stage.showAndWait(null, 0)
                    val before = stage.status.presented
                    stage.singleSampleForTest(single)
                    stage.awaitPresented(before, FRAME_TIMEOUT_MILLIS)
                    stage.showAndWait(document, 1)
                    val parity = scenario.surfaceAgainstCpu(stage, "GLES-mesh-instances-${if (single) 1 else 4}-samples")
                    measure("GLES mesh-instances tick 1 requested ${if (single) 1 else 4} samples (virtual GL translator capped to 1) on ${stage.description}: solid ${parity.solid}, mean ${"%.4f".format(parity.mean)}, max ${parity.max}, passes ${parity.passes}")
                }
            }
            stage.show(null, 0)
        }
    }

    /** The first 3D document on a device must not turn every later 2D project into the empty card. */
    @Test
    fun aGlesMeshCannotBlankTheNextProject() {
        launch(listOf(Backend.GLES)).use { scenario ->
            val stage = scenario.stage()
            val opened = stage.waitFor("GLES opens", allowFailure = true) { it.presented > 0 }
            assumeTrue("GLES cannot draw on this device: ${stage.failure}", !opened.failed && opened.backend == Backend.GLES)
            fixture("pose-native.json").use { twoD ->
                stage.showAndWait(twoD, 6)
                assertPasses("GLES before mesh", scenario.surfaceAgainstCpu(stage, "GLES-before-mesh"))
                fixture("mesh-instances.json").use { mesh -> stage.showAndWait(mesh, 1) }
                stage.showAndWait(twoD, 6)
                assertPasses("GLES after mesh", scenario.surfaceAgainstCpu(stage, "GLES-after-mesh"))
            }
            stage.show(null, 0)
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
