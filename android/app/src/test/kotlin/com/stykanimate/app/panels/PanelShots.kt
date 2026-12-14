package com.stykanimate.app.panels

import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.shell.Editor
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.testing.*
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.*
import org.junit.Rule
import org.junit.Test

/** The real editor, surrounding rails and artboard are deliberately present, not detached panel previews. */
class PanelShots {
    @get:Rule val paparazzi = shots()

    @Test fun toolSheetsAtThePhoneBreakpoints() {
        TestCore.start().use { core ->
            core.openSample()
            fun shot(tab: String, size: ShotSize, dark: Boolean) {
                paparazzi.shoot("panel-" + tab, size, dark, core) {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val layout = WindowLayout.of(maxWidth, maxHeight)
                        CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides layout) {
                            Editor { show(Overlay.Sheet(PANELS, tab)) }
                        }
                    }
                }
            }
            core.testing.await { it.timeline.ready && !it.selection.pending }
            shot("properties", ShotSize.PHONE, false)
            shot("layers", ShotSize.PHONE_SIDE, true)
            shot("camera", ShotSize.PHONE, true)
            core.send { assetWindow(0, 12) }
            core.testing.await { f -> f.properties.library.any { it.available && !it.busy && it.canAdd } }
            core.run("add-to-library")
            core.testing.await { f -> f.properties.library.any { page -> !page.busy && page.cards.any { it.kind == 0 } } }
            shot("library", ShotSize.PHONE, false)
            core.send { assetWindow(0, 0) }
            core.testing.await { it.properties.library.isEmpty() }
            shot("effects", ShotSize.PHONE, true)
            core.send { effectCatalogue(true, false) }
            val fx = core.testing.await { f -> f.effects.catalogueOpen && f.effects.catalogue.any { it.enabled } }
            val effect = fx.effects.catalogue.first { it.enabled }
            core.send { effectAdd(effect.id) }
            core.testing.await { f -> f.editor.undo && f.effects.groups.any { it.items.isNotEmpty() } }
            shot("effects", ShotSize.TABLET, true)
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo }
            core.setWorkspace(Workspace.DRAW)
            core.testing.await { it.stage.workspace == 1 && it.properties.drawBar.isNotEmpty() }
            shot("draw", ShotSize.PHONE, false)
            shot("draw", ShotSize.PHONE_SIDE, true)
            core.setWorkspace(Workspace.BUILD)
            core.testing.await { it.stage.workspace == 2 && it.build.active }
            shot("build", ShotSize.PHONE_SIDE, true)
            shot("structure", ShotSize.TABLET, false)
        }
    }

    @Test fun colorPickerOnTheActualInspector() {
        TestCore.start().use { core ->
            core.openSample()
            val scene = core.testing.await { f -> !f.selection.pending &&
                f.selection.sections.any { it.id == "appearance" && it.rows.any { row -> row.kind == 6 && row.enabled } } }
            val index = scene.selection.sections.first { it.id == "appearance" }.rows.indexOfFirst { it.kind == 6 && it.enabled }
            core.send { editProperty("appearance", index, 2, Double.NaN, "", false) }
            val picker = core.testing.await { it.selection.picker.isNotEmpty() }.selection.picker.single()
            core.send { paintControl(picker.id, 1, "#3567EF") }
            core.testing.await { f -> f.selection.picker.any { it.hex.endsWith("3567EF", true) } }
            fun showPicker(size: ShotSize, dark: Boolean, name: String = "panel-paint") {
                paparazzi.shoot(name, size, dark, core) {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val layout = WindowLayout.of(maxWidth, maxHeight)
                        CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides layout,
                            androidx.compose.ui.platform.LocalInspectionMode provides true) {
                            Editor { show(Overlay.Sheet(PANELS, "properties")) }
                        }
                    }
                }
            }
            showPicker(ShotSize.PHONE, true)
            showPicker(ShotSize.PHONE_SIDE, false)
            core.send { paintControl(picker.id, 15, "1") }
            core.testing.await { f -> f.selection.picker.any { it.eyedropper == 2 } }
            showPicker(ShotSize.PHONE_SIDE, true, "panel-sampler")
            core.send { paintControl(picker.id, 0, "") }
            core.testing.await { it.selection.picker.isEmpty() }
        }
    }

    @Test fun cameraAndMotionOnNativeStage() {
        TestCore.start().use { core ->
            core.openSample()
            fun shot(name: String, size: ShotSize, dark: Boolean) {
                val timeline = core.testing.await { f -> f.timeline.ready && f.timeline.window.any { it.kind == 3 } }.timeline
                val camera = timeline.window.first { it.kind == 3 }
                if (core.selection.value.kind != "camera") core.send(requireNotNull(layerCommand(timeline, camera, 0)))
                core.testing.await { !it.selection.pending && it.selection.kind == "camera" }
                core.send { cameraMonitor(384) }
                core.testing.await { !it.selection.cameraPending && it.selection.cameraPicture > 0L }
                paparazzi.shoot(name, size, dark, core) {
                    BoxWithConstraints(Modifier.fillMaxSize()) {
                        val layout = WindowLayout.of(maxWidth, maxHeight)
                        CompositionLocalProvider(LocalCore provides core, LocalWindowLayout provides layout) {
                            Editor { show(Overlay.Sheet(PANELS, "camera")) }
                        }
                    }
                }
                core.send { cameraMonitor(0) }
                core.testing.await { it.selection.cameraPicture == 0L }
            }
            core.send { timelineRows(0, 16) }
            shot("camera-monitor", ShotSize.PHONE, false)
            core.send { editProperty("tabs", 0, 2, Double.NaN, "motion", false) }
            core.testing.await { f -> f.selection.sections.any { it.id == "motion" } }
            shot("camera-moves", ShotSize.TABLET, true)
            shot("camera-moves", ShotSize.PHONE_SIDE, false)
        }
    }
}
