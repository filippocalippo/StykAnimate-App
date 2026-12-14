package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.timelineLayerAction
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.TimelineRow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AdvancedTimelineTest {
    private fun CoreConnection.ready(until: (Facts) -> Boolean) = testing.await {
        it.timeline.ready && !it.playhead.pending && until(it)
    }

    private fun Facts.layer(): TimelineRow = timeline.window.first { it.kind == 0 }

    private fun Facts.target(tick: Int): CellTarget =
        CellTarget(timeline.document, timeline.lineage, timeline.revision, layer().id, tick)

    private fun CoreConnection.selectKey(at: Int): Facts {
        val before = ready { it.timeline.advanced && it.timeline.window.any { row -> row.kind == 0 } }
        before.target(at).select(this)
        return ready { it.layer().selected && it.timeline.selectionStart == at && it.timeline.selectionEnd == at && it.playhead.tick.toInt() == at }
    }

    @Test
    fun advancedAddOffsetsOneTrackButSimpleAddKeepsAllHoldsAligned() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.selectKey(0)
            val original = start.layer().cells.map { it.tick }
            val inserted = listOf(0, 1) + original.drop(1).map { it + 1 }
            val fixed = start.timeline.window.filter { it.kind == 2 || it.kind == 3 }
            assertEquals(2, fixed.size)
            assertTrue(fixed.all { it.cells.map { key -> key.tick } == original })
            core.run("add-frame")
            val advanced = core.ready { it.playhead.total == start.playhead.total + 1 && it.editor.undo }
            assertEquals(inserted, advanced.layer().cells.map { it.tick })
            for (row in fixed) assertEquals(row.cells, advanced.timeline.window.single { it.id == row.id }.cells)
            // Overview cards split at the union of scene, camera and user-layer keys, not just active keys.
            assertEquals((original + inserted).distinct().sorted(), advanced.strip.cards.map { it.tick })
            core.run("undo")
            core.ready { it.editor.redo && it.playhead.total == start.playhead.total }
            core.run("timeline-simple")
            core.ready { !it.timeline.advanced }
            core.seek(0.0)
            core.ready { it.playhead.tick == 0.0 }
            core.run("add-frame")
            val simple = core.ready { it.playhead.total == start.playhead.total + 1 && it.editor.undo }
            assertEquals(inserted, simple.strip.cards.map { it.tick })
            for (row in simple.timeline.window) assertEquals(inserted, row.cells.map { it.tick })
        }
    }

    @Test
    fun keyDurationChangesOnlyTheChosenTrackAndUndoRestoresEveryExposure() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.selectKey(0)
            val first = start.layer().cells.first()
            val old = first.end - first.tick
            val key = start.target(0)
            assertFalse(key.edit(core, CellAction.Resize, 0, first.tick))
            assertTrue(key.edit(core, CellAction.Resize, old + 2, first.tick))
            val longer = core.ready { it.layer().cells.first().end == first.end + 2 }
            for (fixed in start.timeline.window.filter { it.kind == 2 || it.kind == 3 }) {
                assertEquals(fixed.cells, longer.timeline.window.single { it.id == fixed.id }.cells)
            }
            assertFalse(key.edit(core, CellAction.Resize, 1, first.tick))
            core.run("undo")
            val undone = core.ready { it.editor.redo && it.playhead.total == start.playhead.total }
            assertEquals(start.layer().cells, undone.layer().cells)
        }
    }

    @Test
    fun easeAndCopyANativeKeyWithoutChangingTheSceneOrCamera() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.selectKey(4)
            assertEquals(4, start.layer().cells.single { it.tick == 4 }.easing)
            assertTrue(start.target(4).edit(core, CellAction.Easing, 5))
            val held = core.ready { it.layer().cells.any { e -> e.tick == 4 && e.easing == 5 && !e.tween } }
            assertEquals(start.playhead.total, held.playhead.total)
            val selected = core.selectKey(4)
            assertTrue(selected.target(4).edit(core, CellAction.Copy, 1))
            val copied = core.ready { it.layer().cells.any { e -> e.tick == 5 } }
            assertTrue(copied.layer().cells.any { it.tick == 4 })
            assertTrue(copied.timeline.window.filter { it.kind == 2 || it.kind == 3 }.none { row -> row.cells.any { it.tick == 5 } })
            val moving = core.selectKey(5)
            assertTrue(moving.target(5).edit(core, CellAction.Move, 1))
            val moved = core.ready { it.layer().cells.any { e -> e.tick == 6 } }
            assertFalse(moved.layer().cells.any { it.tick == 5 })
            core.run("undo")
            val again = core.ready { it.editor.redo && it.layer().cells.any { e -> e.tick == 5 } }
            assertEquals(copied.layer().cells, again.layer().cells)
        }
    }

    @Test
    fun drawingCelsCanChangeTrackAndSeekWithoutRunningAnAnimationEdit() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.ready { it.timeline.advanced }.timeline
            core.send { timelineLayerAction(start.document, start.lineage, start.revision, "", 3, 1, "") }
            val one = core.ready { it.timeline.window.count { row -> row.drawing } == 1 }.timeline
            val first = one.window.first { it.drawing }.id
            core.send { timelineLayerAction(one.document, one.lineage, one.revision, "", 3, 1, "") }
            core.ready { it.timeline.window.count { row -> row.drawing } == 2 }
            core.setWorkspace(Workspace.DRAW)
            val draw = core.ready { it.stage.workspace == 1 }
            val cel = CellTarget(draw.timeline.document, draw.timeline.lineage, draw.timeline.revision, first, 3)
            cel.select(core)
            val selected = core.ready { it.playhead.tick == 3.0 && it.timeline.window.any { row -> row.id == first && row.selected } }
            val frame = FrameTarget.from(selected.timeline, selected.strip.cards.first())
            assertTrue(frame.send(core, CardAction.Select))
            val sought = core.ready { it.playhead.tick == 0.0 }
            assertEquals(draw.playhead.total, sought.playhead.total)
            assertEquals(draw.timeline.revision, sought.timeline.revision)
            assertEquals(1, sought.stage.workspace)
        }
    }

    @Test
    fun aPunctuationRichIdSurvivesNavigationAndCannotBeReusedInAnotherDocument() {
        val original = CellTarget(1L, 2L, 3L, "layer:42#raw/雪", 4)
        val decoded = CellTarget.decode("1:2:3:4:layer:42#raw/雪")
        assertEquals(original, decoded)
        val sheet = Timeline.EMPTY.copy(document = 1L, lineage = 2L, revision = 3L, total = 5, ready = true, advanced = true)
        assertTrue(original.current(sheet))
        assertFalse(original.current(sheet.copy(document = 2L)))
        assertFalse(original.current(sheet.copy(advanced = false)))
        assertFalse(original.current(sheet.copy(total = 4)))
    }
}
