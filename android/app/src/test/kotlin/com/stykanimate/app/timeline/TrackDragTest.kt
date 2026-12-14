package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.timelineFrames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TrackDragTest {
    private fun CoreConnection.ready(until: (Facts) -> Boolean) = testing.await {
        it.timeline.ready && !it.playhead.pending && until(it)
    }

    private fun CoreConnection.openTrack(): Facts {
        openSample()
        run("timeline-advanced")
        return ready { it.timeline.advanced && it.timeline.window.any { row -> row.kind == 0 && row.cells.size >= 4 } }
    }

    private fun Timeline.id() = window.first { it.kind == 0 }.id

    @Test
    fun edgesPreserveTheGrabPointAndMovingBackOutOfTheEdgeBandStopsPanning() {
        val view = StripView(280f, 20, 1f)
        val drag = TrackDrag(CellTarget(1, 2, 3, "layer:ink", 6), 4..8, 6, 90f)
        assertEquals(0..4, drag.moved(0, -100f, view.total).span)
        assertEquals(15..19, drag.moved(19, 305f, view.total).span)
        assertEquals(0f, drag.edgeSpeed(view), 0f)
        assertTrue(drag.moved(0, 0f, view.total).edgeSpeed(view) > 0f)
        assertTrue(drag.moved(19, 279f, view.total).edgeSpeed(view) < 0f)
        assertEquals(1..6, drag.copy(original = null).moved(1, 20f, view.total).span)
        assertNull(CellTarget.decode("move:4:2:5:1:2:3:4:layer"))
        assertNull(CellTarget.decode("move:4:8:9999999:1:2:3:4:layer"))
        val decoded = CellTarget.decode("move:4:8:5:1:2:3:6:layer:ink")
        assertEquals("layer:ink", decoded?.id)
        assertEquals(PendingDrop(4..8, 5), decoded?.pending)
    }

    @Test
    fun rangeDragStartsAtTheTouchedCellAndMovesOnlyAfterItWasSelected() {
        TestCore.start().use { core ->
            val start = core.openTrack()
            val id = start.timeline.id()
            val overlays = Overlays()
            // Sweep backwards. This must not reuse the previous anchor at zero or mutate the file.
            val sweep = requireNotNull(TrackDrag.start(start.timeline, id, 6, 120f)).moved(4, 80f, start.timeline.total)
            assertNull(sweep.original)
            assertTrue(sweep.drop(core, overlays))
            val selected = core.ready { it.timeline.selectionStart == 4 && it.timeline.selectionEnd == 6 && it.playhead.tick == 4.0 }
            assertFalse(selected.editor.undo)
            val picked = requireNotNull(TrackDrag.start(selected.timeline, id, 5, 100f))
            assertEquals(4..6, picked.original)
            val moved = picked.moved(6, 120f, start.timeline.total)
            assertFalse(moved.needsConfirmation(selected.timeline))
            assertTrue(moved.drop(core, overlays))
            val changed = core.ready { it.editor.undo && it.timeline.window.first { row -> row.id == id }.cells.any { key -> key.tick == 5 } }
            assertFalse(overlays.isOpen(CELL_SHEET))
            assertFalse(changed.timeline.window.first { it.id == id }.cells.any { it.tick == 4 })
            assertFalse(moved.drop(core, overlays))
            core.run("undo")
            val undone = core.ready { it.editor.redo && !it.editor.undo }
            assertEquals(start.timeline.window.map { it.cells }, undone.timeline.window.map { it.cells })
        }
    }

    @Test
    fun occupiedDestinationAndHiddenKeysRequireConfirmationBeforeReplacement() {
        TestCore.start().use { core ->
            val start = core.openTrack()
            val id = start.timeline.id()
            val overlays = Overlays()
            CellTarget(start.timeline.document, start.timeline.lineage, start.timeline.revision, id, 4).select(core)
            val selected = core.ready { it.timeline.selectionStart == 4 && it.timeline.selectionEnd == 4 && it.playhead.tick == 4.0 }
            val picked = requireNotNull(TrackDrag.start(selected.timeline, id, 4, 100f))
            val collision = picked.moved(8, 200f, start.timeline.total)
            assertTrue(collision.needsConfirmation(selected.timeline))
            assertTrue(collision.drop(core, overlays))
            val modal = overlays.top as Overlay.Sheet
            val proposal = requireNotNull(CellTarget.decode(modal.argument))
            assertEquals(PendingDrop(4..4, 8), proposal.pending)
            overlays.back()
            core.send { timelineFrames(8, 8) }
            val hidden = core.ready { it.timeline.firstFrame == 8 }
            assertFalse(hidden.editor.undo)
            assertTrue(picked.moved(9, 220f, start.timeline.total).needsConfirmation(hidden.timeline))
            core.send { timelineFrames(0, 21) }
            val visible = core.ready { it.timeline.firstFrame == 0 }
            assertTrue(proposal.current(visible.timeline))
            assertTrue(proposal.edit(core, CellAction.Move, 4))
            val replaced = core.ready { it.editor.undo && it.timeline.window.first { row -> row.id == id }.cells.none { key -> key.tick == 4 } }
            assertEquals(1, replaced.timeline.window.first { it.id == id }.cells.count { it.tick == 8 })
            assertFalse(proposal.current(replaced.timeline))
            core.run("undo")
            val undone = core.ready { it.editor.redo && !it.editor.undo }
            assertEquals(start.timeline.window.map { it.cells }, undone.timeline.window.map { it.cells })
        }
    }
}
