package com.stykanimate.app.timeline

import com.stykanimate.app.sampleCard
import android.view.ViewConfiguration
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipe
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.MainActivity
import com.stykanimate.app.core
import com.stykanimate.app.shot
import com.stykanimate.engine.StykText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Fresh portrait phone profile, with Advanced / Fit rows visible. No imported projects or files. */
@RunWith(AndroidJUnit4::class)
class TimelineTrackTouchTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun holdSweepMoveUndoAndCancelAReplacementWithoutMovingTheOtherTracks() {
        val core = rule.core()
        rule.waitUntil(15_000) { core.registry.value.commands.isNotEmpty() }
        rule.sampleCard(StykText.get("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) { core.timeline.value.ready && !core.playhead.value.pending && core.editor.value.frames > 1 }
        core.run("timeline-advanced")
        rule.waitUntil(10_000) {
            val t = core.timeline.value
            t.advanced && t.ready && t.firstRow == 0 && t.window.getOrNull(2)?.kind == 0
        }
        val original = core.timeline.value
        val id = original.window[2].id
        // Compact heights can show fewer than three tracks. Reach the editable
        // row the way a user does, rather than assuming it is initially on-screen.
        if (rule.onAllNodesWithTag("timeline-tracks").fetchSemanticsNodes().isEmpty()) {
            rule.onNodeWithTag(RULER_TAG).performTouchInput {
                swipe(start = center, end = center - Offset(0f, height * 4f), durationMillis = 400)
            }
            rule.waitUntil(5_000) { rule.onAllNodesWithTag("timeline-tracks").fetchSemanticsNodes().isNotEmpty() }
        }
        rule.onNodeWithTag("timeline-tracks").performScrollToIndex(2)
        val row = rule.onNodeWithTag("timeline-cells-2").assertIsDisplayed()
        val density = rule.activity.resources.displayMetrics.density
        val width = row.fetchSemanticsNode().boundsInRoot.width
        val pitch = StripView(width, original.total, density).pixelsPerFrame
        assertTrue("the first two keys should fit this device", width > 5f * pitch)
        val hold = ViewConfiguration.getLongPressTimeout().toLong() + 150L

        fun drag(from: Int, to: Int, cancelGesture: Boolean = false) {
            row.performTouchInput {
                val point = Offset((from + 0.5f) * pitch, height / 2f)
                down(point)
                moveTo(point, delayMillis = hold)
                moveTo(Offset((to + 0.5f) * pitch, point.y), delayMillis = 32)
                if (cancelGesture) cancel() else up()
            }
        }

        fun selected(first: Int, last: Int) {
            rule.waitUntil(10_000) {
                val sheet = core.timeline.value
                sheet.ready && !core.playhead.value.pending && sheet.window.any { it.id == id && it.selected } &&
                    sheet.selectionStart == first && sheet.selectionEnd == last
            }
        }

        // Sweep across one authored key without changing the document.
        drag(2, 4)
        selected(2, 4)
        assertFalse(core.editor.value.undo)
        rule.shot("timeline-track-selected")
        drag(4, 3, cancelGesture = true)
        rule.waitForIdle()
        selected(2, 4)
        assertFalse(core.editor.value.undo)

        // Same stroke released: one real edit on this track only.
        drag(4, 3)
        rule.waitUntil(10_000) {
            val sheet = core.timeline.value
            sheet.ready && core.editor.value.undo && sheet.window.first { it.id == id }.cells.any { it.tick == 3 }
        }
        val changed = core.timeline.value
        assertFalse(changed.window.first { it.id == id }.cells.any { it.tick == 4 })
        for (fixed in original.window.filter { it.kind == 2 || it.kind == 3 }) {
            assertEquals(fixed.cells, changed.window.single { it.id == fixed.id }.cells)
        }
        rule.shot("timeline-track-moved")
        core.run("undo")
        rule.waitUntil(10_000) {
            val t = core.timeline.value
            t.ready && core.editor.value.redo && !core.editor.value.undo &&
                t.window.first { it.id == id }.cells == original.window[2].cells
        }

        // Dropping on another key is never a silent replacement. Back out before any mutation.
        if (core.timeline.value.selectionStart != 4 || core.timeline.value.selectionEnd != 4) {
            row.performTouchInput { click(Offset(4.5f * pitch, height / 2f)) }
        }
        selected(4, 4)
        drag(4, 0)
        rule.onNodeWithTag("confirm-replace-key").assertIsDisplayed()
        rule.shot("timeline-track-replace")
        rule.onNodeWithTag("key-cancel").performClick()
        rule.onNodeWithTag(CELL_SHEET).assertDoesNotExist()
        assertFalse(core.editor.value.undo)
        assertTrue(core.editor.value.redo)
        assertEquals(original.window[2].cells, core.timeline.value.window.first { it.id == id }.cells)
    }
}
