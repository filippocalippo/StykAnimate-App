package com.stykanimate.app.timeline

import com.stykanimate.app.sampleCard
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.MainActivity
import com.stykanimate.app.core
import com.stykanimate.app.shot
import com.stykanimate.engine.StykText
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Run on a fresh app profile. It uses only the packaged sample and undoes the sole key edit. */
@RunWith(AndroidJUnit4::class)
class TimelineAdvancedTouchTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private fun clickItem(tag: String) {
        rule.onNodeWithTag(tag).performScrollTo().assertIsDisplayed().performClick()
    }

    @Test
    fun keyEasingPlaybackBoundsTwoFingerZoomAndRecreation() {
        val core = rule.core()
        rule.waitUntil(15_000) { core.registry.value.commands.isNotEmpty() }
        rule.sampleCard(StykText.get("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) {
            core.timeline.value.ready && !core.playhead.value.pending && core.editor.value.frames > 1
        }
        core.run("timeline-advanced")
        rule.waitUntil(10_000) {
            val t = core.timeline.value
            t.advanced && t.ready && t.window.any { it.kind == 0 && it.id == t.activeLayer && it.cells.isNotEmpty() }
        }
        val original = core.timeline.value
        val layer = original.window.first { it.kind == 0 && it.id == original.activeLayer }
        val project = original.document
        val firstEnd = core.editor.value.frameEnd
        val total = original.total
        assertTrue(firstEnd in 2 until total)

        // This path is available even when the landscape shell has space for only one overview row.
        rule.onNodeWithTag(FRAME_BUTTON_TAG).performClick()
        clickItem("edit-layer-frames")
        rule.waitUntil(10_000) { core.timeline.value.window.any { it.id == layer.id && it.selected } }
        rule.shot("timeline-advanced-keys")
        clickItem("key-easing")
        clickItem("easing-constant")
        rule.waitUntil(10_000) {
            val t = core.timeline.value
            t.ready && t.window.any { it.id == layer.id && it.cells.firstOrNull()?.easing == 5 } && core.editor.value.undo
        }
        for (fixed in original.window.filter { it.kind == 2 || it.kind == 3 }) {
            assertEquals(fixed.cells, core.timeline.value.window.single { it.id == fixed.id }.cells)
        }
        core.run("undo")
        rule.waitUntil(10_000) {
            val t = core.timeline.value
            t.ready && core.editor.value.redo && t.window.any { it.id == layer.id && it.cells == layer.cells }
        }

        // Preview the current whole hold, then remove the restriction without adding a history entry.
        rule.onNodeWithTag(FRAME_BUTTON_TAG).performClick()
        clickItem("playback-range")
        clickItem("preview-card")
        rule.shot("timeline-preview-one-hold")
        clickItem("preview-apply")
        rule.waitUntil(10_000) { core.timeline.value.playbackStart == 0 && core.timeline.value.playbackEnd == firstEnd }
        rule.onNodeWithTag(FRAME_BUTTON_TAG).performClick()
        clickItem("playback-range")
        clickItem("preview-entire")
        clickItem("preview-apply")
        rule.waitUntil(10_000) { core.timeline.value.playbackStart == 0 && core.timeline.value.playbackEnd == total }
        assertTrue(core.editor.value.redo)

        val strip = rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        val density = rule.activity.resources.displayMetrics.density
        val viewport = StripView(strip.fetchSemanticsNode().boundsInRoot.width, total, density)
        val pitch = viewport.pixelsPerFrame
        assertTrue(viewport.width > 3.5f * pitch)
        // Scale by 1.5 around time 2. At 3.25 old pitches a tap should now hit tick 2, not 3.
        strip.performTouchInput {
            val y = height / 3f
            down(0, Offset(pitch, y))
            down(1, Offset(3f * pitch, y))
            moveTo(0, Offset(0.5f * pitch, y), delayMillis = 30)
            moveTo(1, Offset(3.5f * pitch, y), delayMillis = 30)
            up(1)
            up(0)
        }
        rule.onNodeWithTag(RULER_TAG).performTouchInput { click(Offset(3.25f * pitch, height / 2f)) }
        rule.waitUntil(10_000) { core.playhead.value.tick == 2.0 && !core.playhead.value.pending }
        rule.shot("timeline-zoom")

        // No in-flight operation or stale overlay may affect a recreated activity.
        rule.activityRule.scenario.recreate()
        rule.waitUntil(20_000) {
            val sheet = core.timeline.value
            sheet.document == project && sheet.ready && core.playhead.value.tick == 2.0
        }
        rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        rule.onNodeWithTag(FRAME_SHEET).assertDoesNotExist()
        rule.onNodeWithTag(CELL_SHEET).assertDoesNotExist()
        assertEquals(total, core.playhead.value.total)
        assertTrue(core.editor.value.redo)
    }
}
