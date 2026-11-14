package com.stykanimate.shell

import android.content.pm.ActivityInfo
import android.view.View
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.engine.Backend
import com.stykanimate.engine.LiveResources
import com.stykanimate.engine.StykStage
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Everything a phone does to a surface, twenty times: a rotation (the activity is made again and the stage handed over), a trip
 * to the background and back (the surface destroyed and made again), and the view hidden and shown (a new surface). After every
 * step the picture on the surface is the CPU's; after the twenty rounds the stage holds one window, one surface and one device,
 * and the process's memory has not grown.
 */
@RunWith(AndroidJUnit4::class)
class LifecycleTest {
    /** Growth allowed over twenty rounds: less than one leaked phone-sized surface (three 1080 × 2400 buffers are 31 MiB). */
    private val pssGrowthKib = 24L * 1024
    private val nativeGrowthBytes = 16L * 1024 * 1024

    @Test
    fun twentyRoundsOfRotationBackgroundAndANewSurfaceKeepThePictureAndTheMemory() {
        launch().use { scenario ->
            val stage = scenario.stage()
            stage.waitFor("the first frame") { it.presented > 0 }
            // The test keeps the document: handed to the activity, it would play it, and the frame would move between the
            // read-back and the comparison.
            val document = fixture("pose-native.json")
            stage.showAndWait(document, 6)
            assertPasses("before the rounds", scenario.surfaceAgainstCpu(stage))
            // A first round puts what a round makes once (the other orientation's surface size, caches) into the baseline.
            round(scenario, stage, 0)
            val memoryBefore = Memory.now()
            val liveBefore = LiveResources.now()
            for (round in 1..20) round(scenario, stage, round)
            val memoryAfter = Memory.now()
            val liveAfter = LiveResources.now()
            scenario.onActivity { it.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED }
            measure("lifecycle: 20 rounds on ${stage.description}: native heap ${memoryBefore.nativeHeap / 1024} -> ${memoryAfter.nativeHeap / 1024} KiB, " +
                "PSS ${memoryBefore.pssKib} -> ${memoryAfter.pssKib} KiB, graphics ${memoryBefore.graphicsKib} -> ${memoryAfter.graphicsKib} KiB, " +
                "device losses ${stage.status.deviceLosses}")
            // The CPU backend draws into the window without a surface or a device.
            val gpu = if (stage.status.backend == Backend.CPU) 0L else 1L
            assertEquals("one window, surface and device", Triple(1L, gpu, gpu), Triple(liveAfter.windows, liveAfter.surfaces, liveAfter.devices))
            assertEquals("the same as after the first round", liveBefore.copy(documents = 0), liveAfter.copy(documents = 0))
            assertTrue("native heap grew ${memoryAfter.nativeHeap - memoryBefore.nativeHeap} bytes", memoryAfter.nativeHeap - memoryBefore.nativeHeap < nativeGrowthBytes)
            assertTrue("PSS grew ${memoryAfter.pssKib - memoryBefore.pssKib} KiB", memoryAfter.pssKib - memoryBefore.pssKib < pssGrowthKib)
            stage.show(null, 0)
            document.close()
        }
    }

    private fun round(scenario: ActivityScenario<ShellActivity>, stage: StykStage, round: Int) {
        val landscape = round % 2 == 0
        var presented = stage.status.presented
        scenario.onActivity { it.requestedOrientation = if (landscape) ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_PORTRAIT }
        stage.waitFor("round $round: rotated") { it.attached && (it.width > it.height) == landscape && it.presented > presented }
        assertPasses("round $round rotated", scenario.surfaceAgainstCpu(stage, "lifecycle-$round-rotated"))

        presented = stage.status.presented
        scenario.moveToState(Lifecycle.State.CREATED)
        stage.waitFor("round $round: in the background") { !it.attached }
        scenario.moveToState(Lifecycle.State.RESUMED)
        stage.waitFor("round $round: back") { it.attached && it.presented > presented }
        assertPasses("round $round back from the background", scenario.surfaceAgainstCpu(stage, "lifecycle-$round-back"))

        presented = stage.status.presented
        scenario.onActivity { it.surfaceView.visibility = View.GONE }
        stage.waitFor("round $round: surface destroyed") { !it.attached }
        scenario.onActivity { it.surfaceView.visibility = View.VISIBLE }
        stage.waitFor("round $round: a new surface") { it.attached && it.presented > presented }
        assertPasses("round $round on a new surface", scenario.surfaceAgainstCpu(stage, "lifecycle-$round-surface"))
    }
}
