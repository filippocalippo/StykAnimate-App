package com.stykanimate.app

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.compose.ui.test.onNodeWithTag
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.timeline.STRIP_TAG
import com.stykanimate.engine.StykText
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
        val core = rule.homeCore()
        rule.shot("01-home")
        rule.sampleCard(label("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) { core.documents.value.active != 0L && core.editor.value.frames > 0 && core.playhead.value.document != 0L }
        rule.waitUntil(10_000) { runCatching { rule.findJoint() }.getOrNull() != null }
        rule.shot("02-editor-at-rest")

        val (pose, displacement) = rule.dragProjectedJoint(core, "pose drag")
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
        rule.waitUntil(5_000) {
            core.editor.value.redo && core.stage.value.ready && (displacement() ?: Double.MAX_VALUE) < 0.1
        }
        rule.onNodeWithContentDescription(core.command("redo").label).assertExistsCompat()
        rule.shot("04-undone")

        // The bar's Undo and Add frame, then play and stop.
        val total = core.playhead.value.total
        fun tap(command: String) {
            rule.waitUntil(10_000) {
                val playing = core.playhead.value.playing
                core.command(command).enabled && (playing ||
                    core.stage.value.ready && !core.playhead.value.pending && core.timeline.value.ready)
            }
            rule.waitForIdle()
            rule.onNodeWithContentDescription(core.command(command).label).assertIsDisplayed().assertIsEnabled().performClick()
        }
        fun checkTotal(expected: Int, after: String) {
            try {
                rule.waitUntil(10_000) {
                    core.playhead.value.total == expected && core.stage.value.ready &&
                        !core.playhead.value.pending && core.timeline.value.ready
                }
            } catch (failure: Throwable) {
                rule.shot("transport-$after")
                throw AssertionError("$after expected $expected; ${core.editor.value}; ${core.playhead.value}; " +
                    "add ${core.command("add-frame")}; undo ${core.command("undo")}; ${core.notices.value}", failure)
            }
        }
        tap("add-frame")
        checkTotal(total + 1, "first-add")
        tap("undo")
        checkTotal(total, "undo")
        tap("add-frame")
        checkTotal(total + 1, "second-add")
        rule.shot("05-frame-added")
        val startingTick = core.playhead.value.shownTick
        tap("play")
        val observations = mutableSetOf<String>()
        val presented = mutableSetOf<Double>()
        try {
            rule.waitUntil(10_000) {
                val now = core.playhead.value
                if (observations.size < 10) observations += "running=${now.playing} tick=${now.tick} displayed=${now.shownTick} pending=${now.pending}"
                if (now.playing && now.shownTick >= 0.0 && now.shownTick != startingTick) presented += now.shownTick
                presented.size >= 3
            }
        } catch (failure: Throwable) {
            runCatching { rule.shot("transport-not-started") }
            throw AssertionError("Play from $startingTick: $observations; ${core.playhead.value}; ${core.command("play")}; ${core.notices.value}", failure)
        }
        rule.shot("06-playing")
        tap("play")
        rule.waitUntil(10_000) { !core.playhead.value.playing }

        // The frames strip scrolled sideways at full rate.
        rule.timeFrames("strip scroll") {
            rule.onNodeWithTag(STRIP_TAG).performTouchInput { swipeLeft(durationMillis = 600) }
            rule.onNodeWithTag(STRIP_TAG).performTouchInput { swipeRight(durationMillis = 600) }
        }
        rule.shot("07-end")
    }
}

private fun androidx.compose.ui.test.SemanticsNodeInteraction.assertExistsCompat() = assertExists()
