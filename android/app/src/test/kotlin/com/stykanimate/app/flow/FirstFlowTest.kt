package com.stykanimate.app.flow

import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.fingers
import com.stykanimate.app.testing.multiTap
import com.stykanimate.app.testing.openSample
import com.stykanimate.app.testing.poseAStick
import com.stykanimate.app.testing.release
import com.stykanimate.engine.PointerPhase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The first flow on the real core, as the screens send it (docs/ANDROID-INTERFACE.md, "Testing", level 1): Home's sample
 * opens into the editor at rest; a finger poses a joint and the label shows its angle; a two-finger tap undoes and the
 * bar offers Redo; a three-finger tap redoes; Undo in the bar undoes; Add frame adds a frame; Play plays and stops.
 * Each step asserts the facts the screen shows.
 */
class FirstFlowTest {
    @Test
    fun theSampleOpensIntoTheEditorAtRestWithItsFramesStrip() {
        TestCore.start().use { core ->
            val facts = core.openSample()
            assertTrue("a project is in front: the editor shows", facts.documents.active != 0L)
            // The frame box: "Frame 1 of N · H f".
            assertEquals(0, facts.editor.frame)
            assertTrue("the sample has frames", facts.editor.frames > 1)
            assertTrue("the frame on show holds at least one frame", facts.editor.frameEnd > facts.editor.frameTick)
            assertFalse("nothing to undo or redo at rest", facts.editor.undo || facts.editor.redo)
            assertEquals("no gesture: no label", "", facts.editor.gesture)
            // The strip asks for its window of frames and the timeline crosses as that window.
            core.setTimelineWindow(0, 64, 0, facts.playhead.total)
            val windowed = core.testing.await { it.timeline.frames == facts.playhead.total && it.strip.cards.isNotEmpty() }
            assertTrue("the timeline has rows", windowed.timeline.window.isNotEmpty())
            // The strip draws the core's own cards: with the whole animation in the window, the frame box's cards, in order.
            assertEquals(windowed.editor.frames, windowed.strip.count)
            assertEquals((0 until windowed.strip.count).toList(), windowed.strip.cards.map { it.index })
            assertEquals(0, windowed.strip.cards.first().tick)
            assertEquals(facts.playhead.total, windowed.strip.cards.last().end)
            // Half the frames: only the cards that reach into them cross.
            core.setTimelineWindow(0, 16, 0, facts.playhead.total / 2)
            val half = core.testing.await { it.timeline.frames == facts.playhead.total / 2 }.strip
            assertTrue("fewer cards cross for half the frames", half.cards.size < windowed.strip.cards.size && half.cards.all { it.tick < facts.playhead.total / 2 })
        }
    }

    @Test
    fun undoAndRedoByFingersAndByTheBarAndAddFrameAndPlay() {
        TestCore.start().use { core ->
            val opened = core.openSample()
            val frames = opened.playhead.total
            // Add frame (the bar's big button) adds a frame after the one on show, and goes to it.
            core.run("add-frame")
            val added = core.testing.await { it.playhead.total == frames + 1 && it.editor.undo }
            assertEquals("the playhead is on the new frame", 1.0, added.playhead.tick, 0.0)
            // Two fingers tapped together anywhere on the stage undo; the bar then offers Redo.
            core.multiTap(2)
            val undone = core.testing.await { it.playhead.total == frames && it.editor.redo }
            assertTrue("Redo is there to tap", undone.editor.redo)
            // Three fingers redo.
            core.multiTap(3)
            core.testing.await { it.playhead.total == frames + 1 && !it.editor.redo }
            // The bar's Undo is the same command.
            core.run("undo")
            core.testing.await { it.playhead.total == frames && it.editor.redo }
            // Play plays; Play again stops.
            core.run("play")
            core.testing.await { it.playhead.playing }
            core.testing.core.advanceClock(500)
            core.run("play")
            core.testing.await { !it.playhead.playing }
        }
    }

    @Test
    fun oneFingerPosesAFigureAndTheLabelShowsTheAngle() {
        TestCore.start().use { core ->
            // The sample opens with a figure selected: a finger on its stick poses the joint that stick turns.
            val opened = core.openSample()
            assertEquals("one figure is selected", 1, opened.selection.figures)
            // A tap on a stick selects its figure, then a press there and a drag poses the joint the stick turns.
            val finger = core.poseAStick(960, 540, 1f)
            val posing = core.editor.value
            assertTrue("the label names the angle: ${posing.gesture}", posing.gesture.endsWith("°"))
            assertEquals("the label stands at the finger", finger.first, posing.gestureX, 0.5f)
            core.release(finger)
            val posed = core.testing.await { it.editor.gesture.isEmpty() && it.editor.undo }
            assertTrue(posed.editor.undo)
            // Two fingers tapped together undo the pose (the tap that selected the figure stays in the history): Redo is offered.
            core.multiTap(2)
            core.testing.await { it.editor.redo }
        }
    }
}
