package com.stykanimate.app.flow

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.fingers
import com.stykanimate.app.testing.multiTap
import com.stykanimate.app.testing.openSample
import com.stykanimate.engine.PointerPhase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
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
            val window = core.testing.await { it.timeline.frames == facts.playhead.total }.timeline
            assertTrue("the timeline has rows", window.window.isNotEmpty())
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
    fun oneFingerPosesAJointAndTheLabelShowsItsAngle() {
        TestCore.start().use { core ->
            core.openSample()
            core.run("select-all")
            core.testing.await { it.selection.figures > 0 }
            val joint = findJoint(core)
            assumeTrue("the stage is not painted on this computer yet (StykCore.Testing.paint): no joint to put a finger on", joint != null)
            val (x, y) = joint!!
            core.fingers(PointerPhase.DOWN, x to y)
            for (step in 1..8) core.fingers(PointerPhase.MOVE, (x + step * 6f) to (y - step * 4f))
            val posing = core.testing.await { it.editor.gestureKind != 0 }
            assertTrue("the label names the angle: ${posing.editor.gesture}", posing.editor.gesture.endsWith("°"))
            core.fingers(PointerPhase.UP, (x + 48f) to (y - 32f))
            val posed = core.testing.await { it.editor.gesture.isEmpty() && it.editor.undo }
            assertTrue(posed.editor.undo)
            core.multiTap(2)
            core.testing.await { !it.editor.undo }
        }
    }

    /**
     * Where a joint is on the stage, as a person finds it: a red joint handle in the stage's picture (the core's CPU
     * painter), in the stage's logical pixels; null while the library does not paint on this computer.
     */
    private fun findJoint(core: CoreConnection): Pair<Float, Float>? {
        val (width, height) = 960 to 540
        val pixels = runCatching { core.testing.paint(width, height) }.getOrNull() ?: return null
        for (index in pixels.indices) {
            val pixel = pixels[index]
            val (r, g, b) = Triple(pixel shr 16 and 0xff, pixel shr 8 and 0xff, pixel and 0xff)
            if (r > 200 && g < 60 && b < 60) return (index % width).toFloat() to (index / width).toFloat()
        }
        return null
    }
}
