package com.stykanimate.app.shots

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.AppScreens
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import org.junit.AfterClass
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test

/**
 * Every state of the first flow at every size, light and dark (docs/ANDROID-INTERFACE.md, "Testing", level 2), from the
 * real core's facts: Home, the editor at rest, a selection with its pill, and after Add frame. Written to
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
        for (size in ShotSize.entries) for (dark in listOf(false, true)) {
            paparazzi.shoot(name, size, dark, core) { AppScreens(core!!) }
        }
    }

    @Test
    fun theFlow() {
        val core = core!!
        everywhere("01-home")
        core.openSample()
        everywhere("02-editor-at-rest")
        core.run("select-all")
        core.testing.await { it.selection.figures > 0 && !it.selection.pending }
        everywhere("03-selected")
        val frames = core.playhead.value.total
        core.run("add-frame")
        core.testing.await { it.playhead.total == frames + 1 }
        everywhere("04-frame-added")
        core.run("undo")
        core.testing.await { it.playhead.total == frames && it.editor.redo }
        everywhere("05-undone-redo-offered")
    }
}
