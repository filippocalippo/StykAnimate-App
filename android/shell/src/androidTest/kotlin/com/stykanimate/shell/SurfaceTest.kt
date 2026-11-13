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
    /** The documents `styk-raster`'s GPU parity test compares, at its ticks, and two project files with pictures. */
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
            for ((name, tick) in cases) {
                fixture(name).use { document ->
                    stage.showAndWait(document, tick)
                    assertPasses("$backend $name tick $tick at ${stage.status.width}x${stage.status.height}", scenario.surfaceAgainstCpu(stage))
                }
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
            fixture("project-images.styk").use { document ->
                stage.showAndWait(document, 0)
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
