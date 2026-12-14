package com.stykanimate.app

import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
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
import kotlin.math.hypot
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

        // PixelCopy above proves the surface isn't blank; Compose draws handles separately. Target the
        // most isolated *movable joint*, not the median dark pixel (often a crossing of several figures).
        rule.waitUntil(10_000) { core.stage.value.ready && core.stage.value.handles.isNotEmpty() }
        val marks = core.stage.value.handles
        val joint = checkNotNull(marks.filter { !it.root && !it.fixed && !it.connector && it.radius > 0.0 }
            .maxByOrNull { candidate ->
                marks.filter { it != candidate }.minOfOrNull { hypot(it.x - candidate.x, it.y - candidate.y) } ?: 0.0
            }) { "No projected movable joint: $marks" }
        fun displacement() = core.stage.value.handles.firstOrNull { it.uid == joint.uid && it.joint == joint.joint }
            ?.let { hypot(it.x - joint.x, it.y - joint.y) }

        // Dispatch at real display cadence through the window, not a series of performTouchInput
        // blocks. Re-querying Compose semantics during an in-flight pose caused SnapshotStateObserver
        // to cross threads on API 36.1. The input still traverses the actual nested Android stage.
        val stage = rule.stageView()
        val location = IntArray(2)
        rule.runOnUiThread { stage.getLocationInWindow(location) }
        val point = Offset(joint.x.toFloat(), joint.y.toFloat()) * stage.resources.displayMetrics.density
        check(point.x in 0f..stage.width.toFloat() && point.y in 0f..stage.height.toFloat())
        val delta = Offset(if (point.x < stage.width * .7f) stage.width * .17f else -stage.width * .17f,
            if (point.y > stage.height * .3f) -stage.height * .12f else stage.height * .12f)
        val start = SystemClock.uptimeMillis()
        fun finger(action: Int, progress: Float) {
            val at = point + delta * progress + Offset(location[0].toFloat(), location[1].toFloat())
            rule.runOnUiThread {
                val props = MotionEvent.PointerProperties().apply {
                    id = 0
                    toolType = MotionEvent.TOOL_TYPE_FINGER
                }
                val coords = MotionEvent.PointerCoords().apply { x = at.x; y = at.y; pressure = 1f; size = .2f }
                val event = MotionEvent.obtain(start, SystemClock.uptimeMillis(), action, 1, arrayOf(props),
                    arrayOf(coords), 0, 0, 1f, 1f, 0, 0, InputDevice.SOURCE_TOUCHSCREEN, 0)
                try {
                    check(rule.activity.dispatchTouchEvent(event)) { "Stage did not handle touch at $at" }
                } finally {
                    event.recycle()
                }
            }
        }
        val pose = rule.timeFrames("pose drag") {
            try {
                finger(MotionEvent.ACTION_DOWN, 0f)
                for (step in 1..36) {
                    SystemClock.sleep(16) // model a 60 Hz finger, including intermediate rendered motion
                    finger(MotionEvent.ACTION_MOVE, step / 36f)
                    if (step == 18) rule.waitUntil(5_000) { core.editor.value.gesture.isNotEmpty() }
                }
                finger(MotionEvent.ACTION_UP, 1f)
                rule.waitUntil(5_000) {
                    core.editor.value.undo && core.stage.value.ready && (displacement() ?: 0.0) > 1.0
                }
            } catch (failure: Throwable) {
                rule.shot("pose-diagnostic")
                throw AssertionError("Target $joint; editor ${core.editor.value}; stage ${core.stage.value}", failure)
            }
        }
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
