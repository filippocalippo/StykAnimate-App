package com.stykanimate.app.panels

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.MainActivity
import com.stykanimate.app.onStage
import com.stykanimate.app.shot
import com.stykanimate.app.stagePixels
import com.stykanimate.engine.StykText
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Run on the clean managed test profile. The only input is the packaged sample. The library copy stays inside
 * that profile; both document edits and the draw stroke are undone. No system picker, clipboard or user storage.
 */
@RunWith(AndroidJUnit4::class)
class EditorPanelsTouchTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private fun words(key: String) = StykText.get(key)
    private fun panel() = rule.onNodeWithContentDescription(words("native.phone.panels")).performClick()
    // The timeline's Camera track remains mounted under the sheet. Use the actual tab role,
    // never position or the first similarly labelled node in another part of the editor.
    // Build is also the currently selected workspace; the destination panel is not selected yet.
    private fun choose(label: String) = rule.onNode(hasText(label) and hasClickAction() and isNotSelected() and
        SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).assertIsDisplayed().performClick()
    private fun item(label: String) = rule.onNode(hasText(label) and hasClickAction()).performScrollTo().assertIsDisplayed().performClick()

    @Test
    fun colourPlaneCancelsAndSamplesTheActualFrameWithoutChoosingAnotherFigure() {
        val core = rule.openTestSample()
        fun colour() = core.selection.value.sections.firstOrNull { it.id == "appearance" }
            ?.rows?.firstOrNull { it.kind == 6 && it.enabled }
        fun picker() = core.selection.value.picker.firstOrNull()
        rule.waitUntil(15_000) { !core.selection.value.pending && colour() != null }
        val original = colour()!!.color
        val figure = core.selection.value.figure
        panel()
        item(colour()!!.label)
        rule.waitUntil(10_000) { picker()?.eyedropper == 1 }
        val plane = rule.onNodeWithContentDescription(words("colorPicker.saturationAndBrightness"))
            .performScrollTo().assertIsDisplayed()
        plane.performTouchInput {
            down(center)
            moveTo(Offset(width * .86f, height * .21f), delayMillis = 80)
            cancel()
        }
        rule.waitForIdle()
        assertFalse("a cancelled colour preview committed a command", core.editor.value.undo)
        assertEquals(original, requireNotNull(parseHex(picker()!!.hex)))
        rule.onNodeWithContentDescription(words("colorPicker.hue")).performScrollTo().performTouchInput {
            click(Offset(width * .63f, height * .5f))
        }
        plane.performScrollTo().performTouchInput {
            down(center)
            for (step in 1..10) moveTo(Offset(width * (.5f + step * .031f), height * (.5f - step * .031f)), delayMillis = 16)
            up()
        }
        rule.waitUntil(10_000) { core.editor.value.undo && picker()?.hex?.let { parseHex(it) != original } == true }
        val chosen = requireNotNull(parseHex(picker()!!.hex))
        assertTrue("the chosen hue was lost when leaving grey", (chosen and 255) > (chosen ushr 16 and 255))
        rule.shot("panels-paint-plane")
        item(words("colorPicker.pickAColorFromTheCanvas"))
        rule.waitUntil(10_000) { picker()?.eyedropper == 2 && core.stage.value.ready }
        rule.waitForIdle()
        // The dismissed sheet and the SurfaceView use separate frame clocks.
        // Confirm the retargeted surface is showing the expected sample before
        // sending the single tap. A stale (pre-resize) Stage.ready is not enough.
        var centre = -1
        try {
            rule.waitUntil(15_000) {
                val image = rule.stagePixels()
                try {
                    centre = image.getPixel(image.width / 2, image.height / 2) and 0xffffff
                    centre == 0xffffff && core.stage.value.ready && !core.selection.value.pending
                } finally { image.recycle() }
            }
            rule.onStage { click(center) }
            rule.waitUntil(15_000) { picker()?.let { it.eyedropper == 2 && parseHex(it.hex) == 0xffffff } == true }
        } catch (failure: AssertionError) {
            rule.shot("panels-sampling-error")
            val p = picker()
            throw AssertionError("Sample at #${centre.toString(16)}: state=${p?.eyedropper}, hex=${p?.hex}, reason=${p?.error}, stage=${core.stage.value.ready}, pending=${core.selection.value.pending}", failure)
        }
        assertEquals(figure, core.selection.value.figure)
        rule.shot("panels-sampled-frame")
        rule.onNode(hasText(words("common.done")) and hasClickAction()).performClick()
        rule.waitUntil(10_000) { picker()?.eyedropper == 1 }
        item(words("common.done"))
        rule.waitUntil(10_000) { picker() == null && !core.selection.value.pending && colour()?.color == 0xffffff }
        core.run("undo")
        rule.waitUntil(15_000) { core.editor.value.redo && !core.selection.value.pending && colour()?.color != 0xffffff }
        if (core.editor.value.undo) {
            assertEquals(chosen, colour()!!.color)
            core.run("undo")
        }
        rule.waitUntil(15_000) { !core.editor.value.undo && !core.selection.value.pending && colour()?.color == original }
        assertTrue(core.editor.value.redo)
        rule.closeTestSample(core)
    }

    @Test
    fun buildStructureSplitAndAnEffectBothUseRealHistory() {
        val core = rule.openTestSample()
        core.setWorkspace(Workspace.BUILD)
        rule.waitUntil(15_000) { core.build.value.active && core.build.value.structure.any { it.children } }
        val rig = core.build.value
        val joint = rig.structure.first { it.children }
        panel()
        choose(words("chrome.structure"))
        item(joint.label)
        rule.waitUntil(10_000) { core.build.value.selected == joint.index && core.command("split-segment").enabled }
        rule.onNodeWithContentDescription(words("builderContextMenu.selectBranch")).performClick()
        rule.waitUntil(10_000) { core.build.value.structure.count { it.selected } > 1 }
        rule.shot("panels-branch-selection")
        // A branch highlight is not the scope of a split. Return to one particular part.
        item(rig.structure.last().label)
        rule.waitUntil(10_000) { core.build.value.selected == rig.structure.last().index }
        item(joint.label)
        rule.waitUntil(10_000) { core.build.value.selected == joint.index && core.command("split-segment").enabled }
        choose(words("chrome.build"))
        if (core.build.value.branch) {
            rule.onNodeWithText(words("chrome.wholeBranch")).performScrollTo().performClick()
            rule.waitUntil(5_000) { !core.build.value.branch }
        }
        item(core.command("split-segment").label)
        rule.waitUntil(15_000) { core.build.value.parts == rig.parts + 1 && core.editor.value.undo }
        rule.shot("panels-split")
        core.run("undo")
        rule.waitUntil(12_000) { !core.editor.value.undo && core.build.value.parts == rig.parts }
        item(words("common.done"))
        rule.waitUntil(12_000) { !core.build.value.active || core.build.value.question != 0 }
        if (core.build.value.question != 0) item(words("builderMode.discardChanges"))
        rule.waitUntil(12_000) { !core.build.value.active && core.stage.value.workspace == 0 && !core.selection.value.pending }

        panel()
        choose(words("native.phone.effects"))
        fun effects() = core.effects.value.groups.sumOf { it.items.size }
        val count = effects()
        rule.onNodeWithText(words("vfxInspector.addEffect")).assertIsDisplayed().performClick()
        rule.waitUntil(15_000) { core.effects.value.catalogueOpen && core.effects.value.catalogue.any { it.enabled } }
        val choice = core.effects.value.catalogue.first { it.enabled }
        item(choice.name)
        rule.waitUntil(20_000) { !core.effects.value.catalogueOpen && core.editor.value.undo && effects() == count + 1 }
        rule.shot("panels-effect")
        core.run("undo")
        rule.waitUntil(12_000) { core.editor.value.redo && !core.editor.value.undo && effects() == count }
        rule.closeTestSample(core)
    }

    @Test
    fun libraryCameraMotionAndFloatingInkAreEditableOnTheActualStage() {
        val core = rule.openTestSample()
        val originalLayer = core.timeline.value.activeLayer

        panel()
        choose(words("native.phone.library"))
        fun library() = core.properties.value.library.firstOrNull()
        rule.waitUntil(15_000) { library()?.let { it.available && !it.busy && it.canAdd } == true }
        val before = library()!!.cards.map { it.id }.toSet()
        item(library()!!.add.ifBlank { words("app.addToLibrary") })
        try {
            rule.waitUntil(12_000) {
                library()?.cards?.any { it.id !in before && it.picture > 0L } == true
            }
        } catch (timeout: ComposeTimeoutException) {
            rule.shot("panels-private-library-error")
            val state = library()
            throw AssertionError("Library before=$before, available=${state?.available} busy=${state?.busy} " +
                "status=${state?.status} cards=${state?.cards?.map { it.id to it.picture }} " +
                "dialogs=${core.properties.value.libraryDialog.map { it.kind }} notices=${core.notices.value}", timeout)
        }
        val poster = library()!!.cards.first { it.id !in before && it.picture > 0L }
        assertTrue(validPicture(requireNotNull(core.preview(1, poster.picture))))
        assertFalse(core.editor.value.undo)
        rule.shot("panels-private-library")

        choose(words("layers.camera"))
        rule.waitUntil(10_000) { library() == null && core.timeline.value.ready }
        assertNull(core.preview(1, poster.picture))
        item(words("inspectorView.motion"))
        rule.waitUntil(15_000) {
            core.selection.value.kind == "camera" && core.selection.value.sections.any { it.id == "motion" }
        }
        val monitor = core.selection.value.sections.first { it.id == "preview" }
        if (!monitor.open) item(monitor.title)
        rule.waitUntil(20_000) { core.selection.value.cameraPicture > 0L }
        val cameraId = core.selection.value.cameraPicture
        assertTrue(validPicture(requireNotNull(core.preview(2, cameraId))))
        rule.onNodeWithContentDescription(words("inspectorView.showCompositionGuides")).performClick()
        rule.waitUntil(5_000) {
            rule.onAllNodesWithContentDescription(words("inspectorView.preview")).fetchSemanticsNodes().isNotEmpty()
        }
        rule.shot("panels-camera-monitor")
        val follow = core.selection.value.sections.single { it.id == "motion" }.rows.first { it.kind == 11 }
        item(follow.label)
        rule.waitUntil(15_000) { core.editor.value.undo && core.selection.value.sections.any { it.id == "motion-card" } }
        rule.shot("panels-camera-motion")
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitUntil(8_000) { core.selection.value.cameraPicture == 0L }
        core.run("undo")
        rule.waitUntil(15_000) { core.timeline.value.ready && !core.editor.value.undo && core.editor.value.redo }
        val timeline = core.timeline.value
        core.send(requireNotNull(layerCommand(timeline, timeline.window.first { it.id == originalLayer }, 0)))
        rule.waitUntil(10_000) { core.timeline.value.activeLayer == originalLayer && !core.selection.value.pending }

        core.setWorkspace(Workspace.DRAW)
        fun bar() = core.properties.value.drawBar.firstOrNull()
        fun mask() = bar()?.selection?.firstOrNull()
        rule.waitUntil(8_000) { core.stage.value.ready && bar()?.tool == 0 }
        rule.waitForIdle()
        rule.onStage {
            down(Offset(width * .36f, height * .47f))
            for (step in 1..16) {
                moveTo(Offset(width * (.36f + step * .012f), height * (.47f + step * .003f)), delayMillis = 16)
            }
            up()
        }
        rule.waitUntil(15_000) {
            core.editor.value.undo && core.timeline.value.ready && core.timeline.value.window.any { it.drawing }
        }
        val drawn = core.timeline.value.revision
        panel()
        rule.onNodeWithContentDescription(bar()!!.tools[3].label).performClick()
        rule.waitUntil(8_000) { bar()?.tool == 3 }
        item(words("drawingView.selectAll"))
        rule.waitUntil(12_000) { mask()?.preview?.isNotEmpty() == true && mask()?.pending == false }
        item(words("common.copy"))
        rule.waitUntil(8_000) { bar()?.clipToken?.isNotEmpty() == true }
        item(words("common.paste"))
        rule.waitUntil(8_000) { mask()?.pasting == true && bar()?.tool == 5 }
        rule.waitForIdle()
        rule.onStage {
            down(center)
            for (step in 1..12) moveTo(center + Offset(width * step * .012f, 0f), delayMillis = 16)
            up()
        }
        rule.waitUntil(10_000) { mask()?.let { !it.pending && it.pasting && it.x > 0.0 } == true }
        assertEquals(drawn, core.timeline.value.revision)
        rule.shot("panels-paste-position")
        rule.onNodeWithContentDescription(words("commands.drawingApply")).performClick()
        rule.waitUntil(15_000) { mask() == null && core.timeline.value.ready && core.timeline.value.revision != drawn }
        rule.shot("panels-paste-commit")
        core.run("undo")
        rule.waitUntil(12_000) { core.timeline.value.ready && core.timeline.value.revision == drawn }
        core.run("undo")
        rule.waitUntil(12_000) { !core.editor.value.undo && core.timeline.value.ready && core.timeline.value.window.none { it.drawing } }
        assertTrue(core.editor.value.redo)
        rule.closeTestSample(core)
    }
}
