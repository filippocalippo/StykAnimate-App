package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.timelineCellAction
import com.stykanimate.engine.generated.timelineFrames
import com.stykanimate.engine.generated.timelineLayerAction
import com.stykanimate.engine.generated.timelineRows
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The real Rust session through the Android JNI binding on a host JVM, not mocked command outcomes. */
class TimelineEditingTest {
    private fun CoreConnection.ready(until: (Facts) -> Boolean) = testing.await {
        it.timeline.ready && !it.playhead.pending && until(it)
    }

    private fun CoreConnection.layer(facts: Facts, id: String, action: Int, value: Int = 0, name: String = "") {
        val t = facts.timeline
        send { timelineLayerAction(t.document, t.lineage, t.revision, id, action, value, name) }
    }

    @Test
    fun selectHoldUndoRedoAndRejectLateCardEdits() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-simple")
            val opened = core.ready { !it.timeline.advanced && it.strip.cards.size >= 3 }
            val second = opened.strip.cards[1]
            val target = FrameTarget.from(opened.timeline, second)
            assertTrue(target.send(core, CardAction.Select))
            val selected = core.ready { it.editor.frame == second.index && it.playhead.tick == second.tick.toDouble() }
            val pose = FrameTarget.from(selected.timeline, selected.editor)
            assertFalse(pose.send(core, CardAction.Hold, 0))
            assertTrue(pose.send(core, CardAction.Hold, pose.hold + 3))
            val held = core.ready { it.playhead.total == selected.playhead.total + 3 && it.editor.undo }
            assertEquals(pose.hold + 3, held.editor.frameEnd - held.editor.frameTick)
            assertFalse("a stale open sheet cannot delete", pose.send(core, CardAction.Delete))
            // Bypass the Kotlin guard once: native must reject the same stale command. Window is an ordering fence.
            core.send {
                pose.write(this, CardAction.Delete)
                timelineFrames(1, 17)
            }
            val guarded = core.ready { it.timeline.firstFrame == 1 && it.timeline.frames == 17 }
            assertEquals(held.timeline.revision, guarded.timeline.revision)
            assertEquals(held.playhead.total, guarded.playhead.total)
            core.run("undo")
            val undone = core.ready { it.playhead.total == selected.playhead.total && it.editor.redo }
            assertEquals(second.end, undone.editor.frameEnd)
            core.run("redo")
            core.ready { it.playhead.total == held.playhead.total && !it.editor.redo }
        }
    }

    @Test
    fun sceneDuplicateAndDeleteUseTheAddressedCardRatherThanThePlayhead() {
        TestCore.start().use { core ->
            val start = core.openSample()
            val pose = FrameTarget.from(start.timeline, start.strip.cards[2])
            assertTrue(pose.send(core, CardAction.Duplicate))
            val copied = core.ready { it.playhead.total == start.playhead.total + 1 && it.editor.undo }
            assertEquals(pose.tick + 1.0, copied.playhead.tick, 0.0)
            assertEquals(start.editor.frames + 1, copied.editor.frames)
            val first = FrameTarget.from(copied.timeline, copied.strip.cards.first())
            assertTrue(first.send(core, CardAction.Delete))
            val removed = core.ready { it.playhead.total == copied.playhead.total - first.hold }
            assertEquals(copied.editor.frames - 1, removed.editor.frames)
            core.run("undo")
            val restored = core.ready { it.playhead.total == copied.playhead.total && it.editor.redo }
            assertEquals(copied.strip.cards, restored.strip.cards)
        }
    }

    @Test
    fun layerPagingAndStripScrollingStayIndependentIncludingLateExposures() {
        TestCore.start().use { core ->
            val opened = core.openSample()
            val first = FrameTarget.from(opened.timeline, opened.strip.cards.first())
            assertTrue(first.send(core, CardAction.Hold, 120))
            core.ready { it.playhead.total == opened.playhead.total + 120 - first.hold }
            core.send { timelineRows(2, 1); timelineFrames(118, 5) }
            val page = core.ready { it.timeline.firstRow == 2 && it.timeline.firstFrame == 118 && it.timeline.frames == 5 }
            assertEquals(1, page.timeline.window.size)
            assertTrue(page.timeline.window.single().cells.any { it.tick <= 118 && it.end > 118 })
            assertEquals(0, page.strip.cards.first().tick)
            assertEquals(120, page.strip.cards.first().end)
            core.send { timelineFrames(120, 4) }
            val next = core.ready { it.timeline.firstFrame == 120 }
            assertEquals(2, next.timeline.firstRow)
            assertTrue(next.strip.cards.all { it.end > 120 && it.tick < 124 })
            assertTrue(next.timeline.window.single().cells.any { it.tick == 120 })
            core.send { timelineRows(0, 2) }
            val top = core.ready { it.timeline.firstRow == 0 }
            assertEquals(120, top.timeline.firstFrame)
            assertEquals(listOf(3, 2), top.timeline.window.map { it.kind })
        }
    }

    @Test
    fun nativeLayerAndCellOperationsUseStableIdsAndAnExplicitRange() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.ready { it.timeline.advanced && it.timeline.window.any { row -> row.kind == 0 } }
            core.layer(start, "", 3)
            val created = core.ready { it.timeline.rows == start.timeline.rows + 1 }
            val id = created.timeline.window.single { row -> start.timeline.window.none { it.id == row.id } }.id
            core.layer(created, id, 5, name = "Ink")
            val named = core.ready { it.timeline.window.any { row -> row.id == id && row.name == "Ink" } }
            core.layer(named, id, 2, 1)
            val locked = core.ready { it.timeline.window.any { row -> row.id == id && row.locked } }
            core.layer(locked, id, 2, 0)
            val unlocked = core.ready { it.timeline.window.any { row -> row.id == id && !row.locked } }
            val sheet = unlocked.timeline
            core.send { timelineCellAction(sheet.document, sheet.lineage, sheet.revision, id, 1, 1, 0, 0) }
            val selected = core.ready { it.timeline.selectionStart == 1 && it.timeline.selectionEnd == 1 && it.playhead.tick == 1.0 }
            assertTrue(selected.timeline.window.any { it.id == id && it.selected })
            val after = selected.timeline
            core.send { timelineCellAction(after.document, after.lineage, after.revision, id, 4, 4, 1, 0) }
            val extended = core.ready { it.timeline.selectionStart == 1 && it.timeline.selectionEnd == 4 }
            assertEquals(4.0, extended.playhead.tick, 0.0)
            core.layer(extended, id, 4)
            val removed = core.ready { it.timeline.rows == start.timeline.rows }
            assertTrue(removed.timeline.window.none { it.id == id })
        }
    }

    @Test
    fun shorteningTheCurrentHoldAfterScrubbingItsLastTickIsOneUndoStep() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.ready { it.timeline.advanced && it.strip.cards.size >= 2 && it.timeline.activeLayer.isNotEmpty() }
            val first = start.strip.cards.first()
            assertTrue(first.end > first.tick + 1)
            assertTrue(FrameTarget.from(start.timeline, start.strip.cards[1]).send(core, CardAction.Select))
            core.ready { it.editor.frame == 1 }
            for (tick in first.tick + 1 until first.end) {
                core.seek(tick.toDouble())
                val sought = core.ready { it.playhead.tick == tick.toDouble() && it.editor.frame == 0 }
                assertEquals(start.timeline.activeLayer, sought.timeline.activeLayer)
                assertFalse(sought.editor.undo)
            }
            val target = FrameTarget.from(core.timeline.value, first)
            assertTrue(target.send(core, CardAction.Hold, target.hold - 1))
            val shorter = core.ready { it.playhead.total == start.playhead.total - 1 && it.editor.undo }
            assertEquals(first.end - 1, shorter.strip.cards.first().end)
            assertEquals(start.strip.cards.size, shorter.strip.cards.size)
            assertEquals(start.timeline.activeLayer, shorter.timeline.activeLayer)
            core.run("undo")
            val restored = core.ready { it.playhead.total == start.playhead.total && it.editor.redo }
            assertEquals(start.strip.cards, restored.strip.cards)
            assertFalse(restored.editor.undo)
        }
    }

    @Test
    fun readingTheTimelineInEitherModeDoesNotDirtyTheProject() {
        TestCore.start().use { core ->
            val start = core.openSample()
            for (mode in listOf("timeline-simple", "timeline-advanced")) {
                core.run(mode)
                core.ready { it.timeline.advanced == (mode == "timeline-advanced") }
                core.run("timeline-go-to-frame", 8.0)
                val sought = core.ready { it.playhead.tick == 7.0 }
                assertEquals(start.playhead.total, sought.playhead.total)
                assertFalse(sought.editor.undo)
                core.seek(0.0)
                core.ready { it.playhead.tick == 0.0 }
            }
        }
    }
}
