package com.stykanimate.app.shots

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.AppScreens
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import com.stykanimate.app.testing.density
import com.stykanimate.app.testing.multiTap
import com.stykanimate.app.testing.stageSizes
import com.stykanimate.app.testing.poseAStick
import com.stykanimate.app.testing.release
import org.junit.AfterClass
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test

/**
 * Every state of the first flow at every size, light and dark (docs/ANDROID-INTERFACE.md, "Testing", level 2), from the
 * real core's facts: Home, the editor at rest, posing with the label, Redo offered, a frame added, playing. Written to
 * `android/app/build/shots/`; look at them. One core for the class (starting one takes a second).
 */
class FirstFlowShots {
    @get:Rule
    val paparazzi = shots()

    companion object {
        private var core: CoreConnection? = null

        @BeforeClass
        @JvmStatic
        fun startCore() {
            TestCore.assumeBuilt()
            core = TestCore.start()
        }

        @AfterClass
        @JvmStatic
        fun closeCore() {
            core?.close()
        }
    }

    private fun everywhere(name: String) {
        for (size in ShotSize.entries) for (dark in listOf(false, true)) shoot(name, size, dark)
    }

    private fun shoot(name: String, size: ShotSize, dark: Boolean) = paparazzi.shoot(name, size, dark, core) { AppScreens(core!!) }

    @Test
    fun theFlow() {
        val core = core!!
        everywhere("01-home")
        core.openSample()
        everywhere("02-editor-at-rest")
        // Posing: at each size, a finger on a stick of the stage as laid out there, held mid-drag: the label shows the angle.
        for (size in ShotSize.entries) {
            val (width, height) = stageSizes.getValue(size)
            val finger = core.poseAStick(width, height, size.density)
            for (dark in listOf(false, true)) shoot("03-posing", size, dark)
            core.release(finger)
            core.testing.await { it.editor.gestureKind == 0 && it.editor.undo }
            // Two fingers tapped together undo the pose: the bar then offers Redo.
            core.multiTap(2)
            core.testing.await { it.editor.redo }
        }
        everywhere("04-undone-redo-offered")
        val frames = core.playhead.value.total
        core.run("add-frame")
        core.testing.await { it.playhead.total == frames + 1 }
        everywhere("05-frame-added")
        core.run("play")
        core.testing.await { it.playhead.playing }
        core.testing.core.advanceClock(400)
        everywhere("06-playing")
        core.run("play")
        core.testing.await { !it.playhead.playing }
    }
}
