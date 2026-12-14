package com.stykanimate.app.timeline

import com.stykanimate.app.sampleCard
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.MainActivity
import com.stykanimate.app.core
import com.stykanimate.app.shot
import com.stykanimate.app.timeFrames
import com.stykanimate.engine.StykText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Real Android input injection against the installed test app; not a host-side simulation. */
@RunWith(AndroidJUnit4::class)
class TimelineTouchTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun selectScrubCancelHoldApplyAndSafelyCancelDeletion() {
        val core = rule.core()
        rule.waitUntil(10_000) { core.registry.value.commands.isNotEmpty() }
        rule.sampleCard(StykText.get("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) {
            core.timeline.value.ready && !core.playhead.value.pending && core.strip.value.cards.size >= 2 && core.editor.value.frame == 0
        }
        val total = core.playhead.value.total
        val firstEnd = core.editor.value.frameEnd
        val strip = rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        val ruler = rule.onNodeWithTag(RULER_TAG).assertIsDisplayed()
        val density = rule.activity.resources.displayMetrics.density
        val viewport = StripView(strip.fetchSemanticsNode().boundsInRoot.width, total, density)
        val pitch = viewport.pixelsPerFrame
        val grip = viewport.x(firstEnd) - 8f * density
        assertTrue("sample grip is visible at this phone size", grip in 0f..viewport.width)

        // Tap the second scene card, then seek within the first card via TalkBack's one-based slider.
        if (viewport.x(firstEnd + 0.5) < viewport.width) {
            strip.performTouchInput { click(Offset(viewport.x(firstEnd + 0.5), height / 3f)) }
            rule.waitUntil(5_000) { core.editor.value.frame == 1 }
        }
        ruler.performSemanticsAction(SemanticsActions.SetProgress) { it(2f) }
        rule.waitUntil(5_000) { core.playhead.value.tick == 1.0 }
        rule.timeFrames("ruler scrub") {
            ruler.performTouchInput {
                down(Offset(pitch * 1.5f, height / 2f))
                repeat(10) { step -> moveTo(Offset(pitch * (1.5f + 0.2f * (step + 1)), height / 2f), delayMillis = 16) }
                up()
            }
        }
        rule.waitUntil(5_000) { core.playhead.value.tick == 3.0 && !core.playhead.value.pending }
        assertEquals(total, core.playhead.value.total)
        assertEquals("first hold selected after scrub", 0, core.editor.value.frame)
        assertTrue("sample must allow duration changes", core.command(CardAction.Hold.command).enabled)
        rule.shot("timeline-before-hold")

        fun offset() = strip.fetchSemanticsNode().config[SemanticsProperties.HorizontalScrollAxisRange].value()
        fun detail() = rule.onNodeWithTag(FRAME_BUTTON_TAG).fetchSemanticsNode().config[SemanticsProperties.StateDescription]
        val before = detail()
        val left = offset()

        // ACTION_CANCEL and a second finger both cancel previews, not unintentional commits.
        strip.performTouchInput {
            val p = Offset(grip, height * 0.7f)
            down(p)
            moveTo(p - Offset(pitch, 0f), delayMillis = 30)
        }
        rule.waitForIdle()
        rule.shot("timeline-grip-preview")
        assertTrue("the duration preview must appear before the edit ($before)", before != detail())
        assertEquals("the row must not pan during resize", left, offset(), 0.01f)
        assertEquals(total, core.playhead.value.total)
        strip.performTouchInput { cancel() }
        rule.waitForIdle()
        assertEquals("cancel restores the prior duration", before, detail())
        assertEquals("cancel must not pan", left, offset(), 0.01f)
        strip.performTouchInput {
            val p = Offset(grip, height * 0.7f)
            down(0, p)
            moveTo(0, p - Offset(pitch, 0f), delayMillis = 30)
            down(1, p - Offset(2 * pitch, 0f))
            up(1)
            up(0)
        }
        rule.waitForIdle()
        assertEquals("another finger cancels the gesture", before, detail())
        assertEquals("a second finger must not pan the grip", left, offset(), 0.01f)
        assertEquals(total, core.playhead.value.total)
        strip.performTouchInput {
            val p = Offset(grip, height * 0.7f)
            down(p)
            moveTo(p - Offset(pitch, 0f), delayMillis = 30)
            up()
        }
        try {
            rule.waitUntil(7_500) { core.playhead.value.total == total - 1 && core.timeline.value.ready }
        } catch (failure: androidx.compose.ui.test.ComposeTimeoutException) {
            rule.shot("timeline-hold-failed")
            val editor = core.editor.value
            val play = core.playhead.value
            throw AssertionError(
                "Expected ${total - 1}, got ${play.total} at tick ${play.tick}, card ${editor.frame}, " +
                    "hold ${editor.frameEnd - editor.frameTick}, pending ${play.pending}, ready ${core.timeline.value.ready}, " +
                    "pitch $pitch, grip $grip, width ${viewport.width}, density $density", failure,
            )
        }
        core.run("undo")
        rule.waitUntil(5_000) { core.playhead.value.total == total && core.editor.value.redo && core.timeline.value.ready }

        // Every gesture has a menu equivalent reachable from the full-height frame button.
        rule.onNodeWithTag(FRAME_BUTTON_TAG).performClick()
        rule.onNodeWithTag("hold-plus").performClick()
        rule.onNodeWithTag("hold-apply").performClick()
        rule.waitUntil(5_000) { core.playhead.value.total == total + 1 && core.timeline.value.ready }
        rule.onNodeWithTag(FRAME_BUTTON_TAG).performClick()
        rule.onNodeWithTag("delete-frame").performScrollTo().performClick()
        rule.onNodeWithTag("confirm-delete").assertIsDisplayed()
        rule.shot("timeline-confirm-delete")
        rule.onNodeWithTag("frame-cancel").performClick()
        rule.onNodeWithTag("confirm-delete").assertDoesNotExist()
        assertEquals(total + 1, core.playhead.value.total)
        rule.onNodeWithTag("duplicate-frame").performScrollTo().performClick()
        rule.waitUntil(5_000) { core.playhead.value.total == total + 2 && core.timeline.value.ready }
        rule.shot("timeline-duplicate")
        // A regular drag outside the grip still scrolls, without producing a new edit.
        val revision = core.timeline.value.revision
        strip.performTouchInput {
            down(Offset(width * 0.8f, height * 0.3f))
            moveTo(Offset(width * 0.6f, height * 0.3f), delayMillis = 60)
            moveTo(Offset(width * 0.4f, height * 0.3f), delayMillis = 60)
            up()
        }
        rule.waitForIdle()
        assertTrue("ordinary swipe pans", offset() > left)
        assertEquals(revision, core.timeline.value.revision)
    }
}
