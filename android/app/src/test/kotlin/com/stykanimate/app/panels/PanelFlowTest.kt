package com.stykanimate.app.panels

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.stageAt
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Test

/** Round trips against the native binding, not a second Android copy of the project model. */
class PanelFlowTest {
    @Test fun drawControlsProjectTheRustStudioAndIgnoreStaleToolEdits() {
        TestCore.start().use { core ->
            core.openSample()
            core.setWorkspace(Workspace.DRAW)
            val brush = core.testing.await { it.stage.workspace == 1 && it.properties.drawBar.isNotEmpty() }.properties.drawBar.single()
            assertEquals(0, brush.tool)
            assertTrue(brush.tools.size >= 5)
            assertTrue(brush.presets.isNotEmpty())
            assertTrue(brush.sliders.isNotEmpty())
            val fraction = if (brush.sliders.first().fraction > .5) .25 else .75
            core.send {
                drawControl(brush.tool, 1, 0, fraction)
                drawControl(brush.tool, 4, 0x1177cc, 0.0)
                drawControl(brush.tool, 7, 0, 1.0)
            }
            val changed = core.testing.await { f -> f.properties.drawBar.any { it.color == 0x1177cc && it.mirrorX } }
            assertNotEquals(brush.sliders.first().display, changed.properties.drawBar.single().sliders.first().display)
            core.send {
                drawControl(brush.tool, 0, 4, 0.0)
                drawControl(brush.tool, 4, 0xff00ff, 0.0)
                drawControl(4, 2, 2, 0.0)
                drawControl(4, 9, 0, 1.0)
            }
            val shape = core.testing.await { f -> f.properties.drawBar.any { it.tool == 4 && it.fill } }.properties.drawBar.single()
            assertTrue(shape.choices[2].selected)
            assertEquals("a late colour from the old brush must not reach a different tool", 0x1177cc, shape.color)
            core.setWorkspace(Workspace.ANIMATE)
            core.testing.await { it.stage.workspace == 0 && it.properties.drawBar.isEmpty() }
        }
    }

    @Test fun libraryPagesExistOnlyWhileRequestedAndNeverChangeTheDocument() {
        TestCore.start().use { core ->
            val initial = core.openSample()
            assertTrue(initial.properties.library.isEmpty())
            core.send { assetWindow(0, 12) }
            val open = core.testing.await { f -> f.properties.library.any { it.available || it.error } }.properties.library.single()
            assertTrue("private app library must be configured: ${open.status}", open.available && !open.error)
            assertTrue(open.cards.size <= 12)
            core.send { assetAction(0, 0, "walk cycle"); assetAction(1, 2, "") }
            val searched = core.testing.await { f -> f.properties.library.any { it.search == "walk cycle" && it.filter == 2 } }
            assertTrue(searched.properties.library.single().cards.isEmpty())
            core.send { assetWindow(0, 0) }
            val closed = core.testing.await { it.properties.library.isEmpty() }
            assertFalse(closed.editor.undo)
        }
    }

    @Test fun cancellingABackgroundPreviewOrMovieclipKeepsTheOriginalScene() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("background-style")
            core.testing.await { it.properties.background.isNotEmpty() }
            core.send { backgroundPaint(3, 0x234567, 0x789abc, 42.0) }
            val draft = core.testing.await { f -> f.properties.background.any { it.fill == 3 && it.canApply } }.properties.background.single()
            assertEquals(listOf(0x234567, 0x789abc), draft.stops.map { it.color })
            assertEquals(42.0, draft.angle, 0.0)
            core.send { backgroundClose() }
            assertFalse(core.testing.await { it.properties.background.isEmpty() }.editor.undo)
            core.run("movieclip-new")
            core.testing.await { it.properties.dialog.isNotEmpty() }
            core.send { movieclipName("Stage copy") }
            core.testing.await { f -> f.properties.dialog.any { it.name == "Stage copy" } }
            core.send { movieclipDialogCancel() }
            val original = core.testing.await { it.properties.dialog.isEmpty() }
            assertTrue(original.properties.path.isEmpty())
            assertFalse(original.editor.undo)
        }
    }

    @Test fun realDrawingLayerCanBeRenamedUndoneAndRedone() {
        TestCore.start().use { core ->
            core.openSample()
            core.send { timelineRows(0, 48) }
            val start = core.testing.await { it.timeline.ready && it.timeline.window.isNotEmpty() }.timeline
            core.send(requireNotNull(layerCommand(start, null, 3, 1)))
            val created = core.testing.await { it.timeline.ready && it.timeline.rows == start.rows + 1 }.timeline
            val row = created.window.first { candidate -> candidate.drawing && start.window.none { it.id == candidate.id } }
            core.send(requireNotNull(layerCommand(created, row, 5, name = "Ink check")))
            core.testing.await { f -> f.timeline.ready && f.timeline.window.any { it.id == row.id && it.name == "Ink check" } }
            core.run("undo")
            core.testing.await { f -> f.timeline.ready && f.timeline.window.any { it.id == row.id && it.name == row.name } && f.editor.redo }
            core.run("redo")
            core.testing.await { f -> f.timeline.ready && f.timeline.window.any { it.id == row.id && it.name == "Ink check" } }
        }
    }

    @Test fun buildUtilitiesDoNotCommitAnEmptyFigure() {
        TestCore.start().use { core ->
            core.openSample()
            core.stageAt(640, 360, 1f)
            core.setWorkspace(Workspace.BUILD)
            val initial = core.testing.await { it.stage.workspace == 2 && it.build.active }.build
            core.send { buildTool(3); buildToggle(0); structureWindow(0, 18) }
            val chain = core.testing.await { it.build.tool == 3 && it.build.snap != initial.snap }.build
            assertTrue(chain.structure.size <= 18)
            core.send { buildTool(0); buildRigMode(1); buildToggle(0) }
            core.testing.await { it.build.rigMode == 1 && it.build.snap == initial.snap }
            core.setWorkspace(Workspace.ANIMATE)
            val exit = core.testing.await { it.stage.workspace == 0 || it.build.question != 0 }
            if (exit.build.question != 0) core.send { buildAnswer(2) }
            assertFalse(core.testing.await { !it.build.active && it.stage.workspace == 0 }.editor.undo)
        }
    }

    @Test fun effectsCatalogueAddsToSceneAndOneUndoRestoresThePreviousCount() {
        TestCore.start().use { core ->
            val initial = core.openSample()
            val count = initial.effects.groups.sumOf { it.items.size }
            core.send { effectCatalogue(true, false) }
            val catalogue = core.testing.await { it.effects.catalogueOpen && it.effects.catalogue.any { choice -> choice.enabled } }.effects.catalogue
            val choice = catalogue.first { it.enabled }
            core.send { effectAdd(choice.id) }
            val added = core.testing.await { it.editor.undo && it.effects.groups.sumOf { group -> group.items.size } == count + 1 }
            assertTrue(added.effects.groups.any { it.picture && it.items.isNotEmpty() })
            core.run("undo")
            core.testing.await { it.editor.redo && it.effects.groups.sumOf { group -> group.items.size } == count }
        }
    }
}
