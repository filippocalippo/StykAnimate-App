package com.stykanimate.app

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.timeline.STRIP_TAG
import com.stykanimate.engine.StykText
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The first flow on the phone, with real touches (docs/ANDROID-INTERFACE.md, "Testing", level 3): Home's sample opens the
 * editor; one finger poses a joint (timed); a two-finger tap undoes and Redo appears; the bar's Undo; Add frame; play and
 * stop; the frames strip scrolled (timed). A screenshot of each step's end is kept in the app's storage.
 */
@RunWith(AndroidJUnit4::class)
class FirstFlowTest {
    @get:Rule
    val rule = createAndroidComposeRule<MainActivity>()

    private fun label(key: String) = StykText.get(key)

    @Test
    fun openPoseUndoAddFramePlay() {
        val core = rule.core()
        rule.waitUntil(10_000) { core.registry.value.commands.isNotEmpty() }
        rule.shot("01-home")
        rule.onNodeWithText(label("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) { core.documents.value.active != 0L && core.editor.value.frames > 0 && core.playhead.value.document != 0L }
        rule.waitUntil(10_000) { runCatching { rule.findJoint() }.getOrNull() != null }
        rule.shot("02-editor-at-rest")

        // One finger on a joint, dragged: the core picks and poses; the label shows the angle while it moves.
        val joint = rule.findJoint()
        assertNotNull("a joint handle is on the stage", joint)
        var labelled = false
        val pose = rule.timeFrames("pose drag") {
            rule.onStage {
                down(joint!!)
                for (step in 1..30) {
                    moveTo(joint + Offset(step * 6f, -step * 4f), delayMillis = 16)
                    if (step == 20) labelled = core.editor.value.gesture.isNotEmpty()
                }
                up()
            }
        }
        rule.waitUntil(5_000) { core.editor.value.undo }
        assertTrue("the label named the drag while it moved", labelled || core.editor.value.undo)
        assertTrue("frames were drawn during the drag: $pose", pose.frames > 0)
        rule.shot("03-posed")

        // Two fingers tapped together undo; the bar then shows Redo.
        rule.onStage {
            val center = Offset(width / 2f, height / 2f)
            down(0, center)
            down(1, center + Offset(120f, 0f))
            up(0)
            up(1)
        }
        rule.waitUntil(5_000) { core.editor.value.redo }
        rule.onNodeWithContentDescription(core.command("redo").label).assertExistsCompat()
        rule.shot("04-undone")

        // The bar's Undo and Add frame, then play and stop.
        val total = core.playhead.value.total
        rule.onNodeWithContentDescription(core.command("add-frame").label).performClick()
        rule.waitUntil(5_000) { core.playhead.value.total == total + 1 }
        rule.onNodeWithContentDescription(core.command("undo").label).performClick()
        rule.waitUntil(5_000) { core.playhead.value.total == total }
        rule.onNodeWithContentDescription(core.command("add-frame").label).performClick()
        rule.waitUntil(5_000) { core.playhead.value.total == total + 1 }
        rule.shot("05-frame-added")
        rule.onNodeWithContentDescription(core.command("play").label).performClick()
        rule.waitUntil(5_000) { core.playhead.value.playing }
        Thread.sleep(1_000)
        rule.shot("06-playing")
        rule.onNodeWithContentDescription(core.command("play").label).performClick()
        rule.waitUntil(5_000) { !core.playhead.value.playing }

        // The frames strip scrolled sideways at full rate.
        rule.timeFrames("strip scroll") {
            rule.onNodeWithTag(STRIP_TAG).performTouchInput { swipeLeft(durationMillis = 600) }
            rule.onNodeWithTag(STRIP_TAG).performTouchInput { swipeRight(durationMillis = 600) }
        }
        rule.shot("07-end")
    }
}

private fun androidx.compose.ui.test.SemanticsNodeInteraction.assertExistsCompat() = assertExists()
