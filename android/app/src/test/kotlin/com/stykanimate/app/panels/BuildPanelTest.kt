package com.stykanimate.app.panels

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Test

/** The visible registry state and the actual handler must agree, even on non-editing Build changes. */
class BuildPanelTest {
    private fun Facts.available(id: String) = registry.commands.single { it.id == id }.enabled

    @Test fun segmentActionsTrackTheSelectedJointTheClipboardAndTheCorrectWorkspace() {
        TestCore.start().use { core ->
            core.openSample()
            val untouched = core.testing.await { !it.selection.pending && it.selection.sections.isNotEmpty() }
            assertFalse(untouched.available("split-segment"))
            core.setWorkspace(Workspace.BUILD)
            val build = core.testing.await { it.build.active && it.build.structure.isNotEmpty() }
            assertFalse(build.available("split-segment"))
            assertTrue(build.available("tool-line"))
            assertFalse(build.available("add-sprite-segment"))
            val joint = build.build.structure.first { it.children }.index
            core.send { structureSelect(joint, false) }
            val selected = core.testing.await { it.build.selected == joint && it.available("split-segment") }
            assertTrue(selected.available("duplicate-segment"))
            assertTrue(selected.available("copy-builder-appearance"))
            assertFalse(selected.available("paste-builder-appearance"))
            core.run("copy-builder-appearance")
            val copied = core.testing.await { it.build.canPaste && it.available("paste-builder-appearance") }
            assertEquals(untouched.timeline.revision, copied.timeline.revision)
            assertFalse(copied.editor.undo)

            core.run("split-segment")
            core.testing.await { it.editor.undo && it.build.parts == build.build.parts + 1 }
            core.run("undo")
            core.testing.await { it.editor.redo && !it.editor.undo && it.build.parts == build.build.parts }
            core.send { structureFold(joint) }
            core.testing.await { it.build.rows < build.build.rows }
            core.send { structureFold(joint); structureRename("Studio rig") }
            core.testing.await { it.build.rows == build.build.rows && it.build.name == "Studio rig" && it.editor.undo }
            core.setWorkspace(Workspace.ANIMATE)
            core.testing.await { it.build.question == 1 }
            core.send { buildAnswer(3) }
            core.testing.await { it.build.active && it.build.question == 0 && it.build.name == "Studio rig" }
            core.setWorkspace(Workspace.ANIMATE)
            core.testing.await { it.build.question == 1 }
            core.send { buildAnswer(0) }
            val completed = core.testing.await { !it.build.active && it.stage.workspace == 0 && it.editor.undo }
            assertFalse(completed.available("split-segment"))
            assertFalse(completed.available("paste-builder-appearance"))
            core.run("undo")
            core.testing.await { !it.editor.undo && it.editor.redo && it.timeline.revision == untouched.timeline.revision }
        }
    }

    @Test fun branchHighlightsCanCrossAPageAndNeverMasqueradeAsShiftSelection() {
        TestCore.start().use { core ->
            core.openSample()
            core.setWorkspace(Workspace.BUILD)
            val build = core.testing.await { it.build.active && it.build.structure.size == 7 }.build
            val root = build.structure.first()
            assertTrue(root.children)
            core.send { structureSelect(root.index, false) }
            core.testing.await { it.build.selected == root.index && it.build.structure.count { row -> row.selected } == 1 }
            core.send { structureBranch(root.index) }
            val branch = core.testing.await { it.build.structure.count { row -> row.selected } == 4 }.build
            assertEquals(1, branch.selectedParts)
            assertTrue(branch.structure.take(4).all { it.selected })
            assertTrue(branch.structure.drop(4).none { it.selected })
            core.send { structureWindow(2, 2) }
            core.testing.await { it.build.firstRow == 2 && it.build.structure.size == 2 && it.build.structure.all { row -> row.selected } }
            core.send { structureWindow(6, 2) }
            core.testing.await { it.build.firstRow == 6 && it.build.structure.size == 1 }
            core.send { structureFold(root.index) }
            // Only 4 rows survive. The old last page no longer exists.
            val shorter = core.testing.await { it.build.rows == 4 && it.build.firstRow == 2 }
            assertEquals(2, shorter.build.structure.size)
            assertFalse(shorter.editor.undo)
            core.send { structureWindow(0, 18); structureFold(root.index) }
            core.testing.await { it.build.firstRow == 0 && it.build.structure.count { row -> row.selected } == 4 }
            core.send { structureSelect(build.structure.last().index, false) }
            val single = core.testing.await { it.build.selected == build.structure.last().index }
            assertEquals(1, single.build.structure.count { it.selected })
            assertFalse(single.editor.undo)
        }
    }
}
