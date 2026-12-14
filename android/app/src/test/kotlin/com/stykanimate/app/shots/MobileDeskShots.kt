package com.stykanimate.app.shots

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.LocalLanguage
import com.stykanimate.engine.generated.setSetting
import com.stykanimate.app.settings.settingsOverlay
import com.stykanimate.app.shell.AppScreens
import com.stykanimate.app.shell.Editor
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import com.stykanimate.app.tools.ALL_TOOLS
import com.stykanimate.engine.generated.showSettings
import com.stykanimate.engine.generated.showTools
import org.junit.Rule
import org.junit.Test

/** The real Rust CPU stage inside the same Compose shell, including compact constraints and large accessibility type. */
class MobileDeskShots {
    @get:Rule val paparazzi = shots()

    @Test
    fun italianHomeAndEditor() {
        TestCore.start().use { core ->
            core.device(true, 390f, 824f)
            core.send { setSetting("locale", "it") }
            core.testing.await { it.settings.applied.any { row -> row.key == "locale" && row.value == "it" } }
            paparazzi.shoot("desk-italian-home", ShotSize.PHONE, false, core) {
                CompositionLocalProvider(LocalLanguage provides "it") { AppScreens(core) }
            }
            core.open(TestCore.file("android/app/src/main/assets/lessons/Sprint.json"))
            core.testing.await { it.documents.active != 0L && it.editor.frames == 12 && !it.playhead.pending }
            paparazzi.shoot("desk-italian-editor", ShotSize.PHONE_SIDE, true, core) {
                CompositionLocalProvider(LocalLanguage provides "it") { AppScreens(core) }
            }
        }
    }

    @Test
    fun editorAndDestinations() {
        TestCore.start().use { core ->
            core.device(true, 390f, 824f)
            // The input is a real two-figure, twelve-key project, not a bitmap pasted over the canvas.
            core.open(TestCore.file("android/app/src/main/assets/lessons/Sprint.json"))
            core.testing.await { it.documents.active != 0L && it.editor.frames == 12 && !it.playhead.pending }
            paparazzi.shoot("desk-portrait", ShotSize.PHONE, false, core) { AppScreens(core) }
            paparazzi.shoot("desk-portrait", ShotSize.PHONE, true, core) { AppScreens(core) }
            paparazzi.shoot("desk-wide", ShotSize.TABLET, true, core) { AppScreens(core) }
            paparazzi.shoot("desk-left", ShotSize.PHONE_SIDE, true, core) { AppScreens(core, leftHand = true) }
            paparazzi.shoot("desk-small-large-type", ShotSize.PHONE, false, core) {
                val density = LocalDensity.current.density
                CompositionLocalProvider(LocalDensity provides Density(density, 1.65f)) {
                    Box(Modifier.requiredSize(320.dp, 568.dp)) { AppScreens(core) }
                }
            }
            fun show(name: String, sheet: Overlay.Sheet) {
                paparazzi.shoot(name, ShotSize.PHONE, false, core) {
                    CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides WindowLayout.PHONE) {
                        Editor { show(sheet) }
                    }
                }
            }
            show("desk-project", Overlay.Sheet("project-menu"))
            core.send { showTools("") }
            core.testing.await { it.tools.shown && it.tools.groups.isNotEmpty() }
            show("desk-tools", Overlay.Sheet(ALL_TOOLS))
            core.send { showSettings("interface", "") }
            core.testing.await { it.settings.shown && it.settings.rows.isNotEmpty() }
            show("desk-settings", settingsOverlay())
        }
    }
}
