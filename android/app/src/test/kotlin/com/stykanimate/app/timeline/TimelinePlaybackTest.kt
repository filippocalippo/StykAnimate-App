package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.generated.Facts
import com.stykanimate.engine.generated.timelineFrames
import com.stykanimate.engine.generated.timelinePlaybackRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TimelinePlaybackTest {
    @Test fun goToUsesTheSheetLimitOnlyInAdvancedMode() {
        assertEquals(21, seekLimit(false, 21))
        assertEquals(1, seekLimit(false, 0))
        assertEquals(10_000_000, seekLimit(true, 21))
    }

    private fun CoreConnection.ready(until: (Facts) -> Boolean) = testing.await {
        it.timeline.ready && !it.playhead.pending && until(it)
    }

    @Test
    fun aPreviewNeverEditsTheAnimationAndResetFollowsFutureGrowth() {
        TestCore.start().use { core ->
            core.openSample()
            val opened = core.ready { it.timeline.playbackEnd == it.playhead.total }
            val first = FrameTarget.from(opened.timeline, opened.strip.cards.first())
            assertFalse(first.preview(core, -1, 2))
            assertFalse(first.preview(core, 4, 4))
            assertFalse(first.preview(core, 4, opened.playhead.total + 1))
            assertTrue(first.preview(core, 3, 10))
            val restricted = core.ready { it.timeline.playbackStart == 3 && it.timeline.playbackEnd == 10 }
            assertEquals(opened.timeline.revision, restricted.timeline.revision)
            assertFalse(restricted.editor.undo)
            assertTrue(first.preview(core, 3, 4))
            core.ready { it.timeline.playbackStart == 3 && it.timeline.playbackEnd == 4 }
            assertTrue(first.preview(core, 0, opened.playhead.total))
            core.ready { it.timeline.playbackStart == 0 && it.timeline.playbackEnd == opened.playhead.total }
            assertTrue(first.send(core, CardAction.Hold, first.hold + 1))
            val longer = core.ready { it.playhead.total == opened.playhead.total + 1 }
            assertEquals(longer.playhead.total, longer.timeline.playbackEnd)
            // Even bypassing the Kotlin guard, an old menu cannot restrict a newer version.
            core.send {
                timelinePlaybackRange(first.document, first.lineage, first.revision, 1, 2)
                timelineFrames(1, 17)
            }
            val ignored = core.ready { it.timeline.firstFrame == 1 && it.timeline.frames == 17 }
            assertEquals(longer.playhead.total, ignored.timeline.playbackEnd)
            assertEquals(0, ignored.timeline.playbackStart)
        }
    }

    @Test
    fun advancedGoToCanStageAnUnwrittenTickWithoutGrowingTheAnimationUntilAKeyIsInserted() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-advanced")
            val start = core.ready { it.timeline.advanced && it.timeline.window.any { row -> row.kind == 0 } }
            val row = start.timeline.window.first { it.kind == 0 }
            CellTarget(start.timeline.document, start.timeline.lineage, start.timeline.revision, row.id, 4).select(core)
            core.ready { it.timeline.selectionStart == 4 && it.playhead.tick == 4.0 }
            core.run("timeline-go-to-frame", 240.0)
            val future = core.ready { it.playhead.tick == 239.0 }
            assertEquals(start.playhead.total, future.playhead.total)
            assertEquals(start.timeline.revision, future.timeline.revision)
            assertFalse(future.editor.undo)
            core.send { timelineFrames(231, 12) }
            val empty = core.ready { it.timeline.firstFrame == 231 }
            assertTrue(empty.strip.cards.isEmpty())
            core.run("insert-blank-key")
            val authored = core.ready {
                it.editor.undo && it.timeline.total >= 240 && it.timeline.window.first { r -> r.id == row.id }.cells.any { key -> key.tick == 239 }
            }
            assertTrue(authored.timeline.window.filter { it.kind == 2 || it.kind == 3 }.all { fixed -> fixed.cells.none { it.tick == 239 } })
            core.run("undo")
            val restored = core.ready { it.editor.redo && !it.editor.undo && it.timeline.total == start.timeline.total }
            assertEquals(start.editor.frames, restored.editor.frames)
            core.run("timeline-simple")
            core.ready { !it.timeline.advanced }
            core.run("timeline-go-to-frame", 240.0)
            val bounded = core.ready { it.playhead.tick == (start.playhead.total - 1).toDouble() }
            assertFalse(bounded.editor.undo)
        }
    }

    @Test
    fun simpleRangesAnchorAtTheAddressedCardAndIncludeTheFinalHold() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("timeline-simple")
            val start = core.ready { !it.timeline.advanced && it.strip.cards.size >= 5 }
            val from = FrameTarget.from(start.timeline, start.strip.cards[1])
            val lastCard = start.strip.cards[3]
            assertFalse(from.send(core, CardAction.SelectRange, -1))
            assertFalse(from.send(core, CardAction.SelectRange, start.editor.frames))
            assertTrue(from.send(core, CardAction.SelectRange, lastCard.index))
            val selected = core.ready {
                it.timeline.selectionStart == from.tick && it.timeline.selectionEnd == lastCard.tick && it.playhead.tick.toInt() == lastCard.tick
            }
            assertEquals(from.tick until lastCard.end, selectedPreview(selected.timeline, selected.strip.cards, from))
            assertNull(selectedPreview(selected.timeline, emptyList(), from))
            assertFalse(selected.editor.undo)
            val reverse = FrameTarget.from(selected.timeline, lastCard)
            assertTrue(reverse.send(core, CardAction.SelectRange, 0))
            val back = core.ready { it.timeline.selectionStart == 0 && it.timeline.selectionEnd == lastCard.tick && it.playhead.tick == 0.0 }
            assertEquals(0 until lastCard.end, selectedPreview(back.timeline, back.strip.cards, reverse))
            core.run("timeline-advanced")
            core.ready { it.timeline.advanced }
            assertFalse(reverse.send(core, CardAction.SelectRange, 1))
        }
    }
}
