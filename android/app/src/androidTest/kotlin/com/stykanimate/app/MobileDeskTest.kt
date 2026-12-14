package com.stykanimate.app

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.click
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.timeline.STRIP_TAG
import com.stykanimate.engine.StykText
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class MobileDeskTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    /** PixelCopy reads the last actual surface buffer, which can lag Compose after the surface gets larger.
     * The sample's empty centre is white. Do not accept the previous dark pasteboard or a black resize buffer. */
    private fun waitForPaint() {
        rule.waitUntil(15_000) {
            runCatching {
                val bitmap = rule.stagePixels()
                try {
                    bitmap.getPixel(bitmap.width / 2, bitmap.height / 2) and 0xffffff == 0xffffff
                } finally {
                    bitmap.recycle()
                }
            }.getOrDefault(false)
        }
    }

    @Test
    fun focusRetainsTheSurfaceAndCommandSearchCanSeek() {
        val core = rule.core()
        rule.waitUntil(10_000) { core.registry.value.commands.isNotEmpty() }
        fun label(key: String) = StykText.get(key)
        rule.sampleCard(label("native.phone.sampleName")).performClick()
        rule.waitUntil(20_000) { core.documents.value.active != 0L && core.editor.value.frames > 1 }
        rule.waitUntil(10_000) { runCatching { rule.stageView().height > 0 }.getOrDefault(false) }
        waitForPaint()
        val before = rule.stageView()
        val oldArea = before.width * before.height
        rule.onNodeWithContentDescription(label("commands.layoutFocus")).performClick()
        rule.onNodeWithTag(STRIP_TAG).assertDoesNotExist()
        rule.waitForIdle()
        rule.waitUntil(10_000) { before.width * before.height > oldArea }
        waitForPaint()
        rule.shot("mobile-focus")
        assertSame(before, rule.stageView())
        assertTrue(before.width * before.height > oldArea)
        rule.onNodeWithContentDescription(label("commands.layoutFocus")).performClick()
        rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        waitForPaint()
        rule.onNodeWithContentDescription(label("native.phone.allTools")).performClick()
        rule.onNodeWithContentDescription(label("common.search")).performTextInput("2")
        rule.waitUntil(5_000) { core.tools.value.results.any { it.kind == 2 && it.frame == 2 } }
        val frame = core.tools.value.results.first { it.kind == 2 && it.frame == 2 }
        rule.onNodeWithText(frame.label).assertIsDisplayed()
        rule.shot("mobile-search")
        rule.onNodeWithText(frame.label).performClick()
        rule.waitUntil(5_000) { !core.tools.value.shown && core.playhead.value.tick.toInt() == 1 }
        rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        rule.shot("mobile-seek")

        // The first touch is deliberately clear of the figure: a pinch of empty space must navigate the stage,
        // not steer a selected limb. The view grows; project keys do not change.
        rule.waitUntil(10_000) {
            val head = core.playhead.value
            head.shownTick == 1.0 && head.stageReady && core.stage.value.let { it.ready && it.zoom > 0.0 && it.handles.size >= 3 }
        }
        // The text field and IME leave after search. Start the pinch on the settled editor, not on the sheet's last frame.
        rule.waitForIdle()
        waitForPaint()
        val zoom = core.stage.value.zoom
        val frames = core.editor.value.frames
        var pixelScale = 1f
        rule.onStage {
            pixelScale = density
            // Start away from the stick, then open around it to keep its joints visible after zoom.
            val at = Offset(width * .28f, height * .35f)
            down(0, at - Offset(width * .135f, 0f))
            down(1, at + Offset(width * .135f, 0f))
            for (step in 1..12) {
                val span = Offset(width * (.135f + step * .0105f), 0f)
                moveTo(0, at - span, delayMillis = 16)
                moveTo(1, at + span, delayMillis = 16)
            }
            up(1)
            up(0)
        }
        // A zoom fact alone can arrive ahead of the renderer. Require three different projected joints to
        // land on actual dark pixels of the zoomed stick, not on the old picture or the Compose overlay.
        var matches = 0
        try {
            rule.waitUntil(15_000) {
                val stage = core.stage.value
                if (!stage.ready || stage.zoom < zoom * 1.75 || stage.handles.size < 3) return@waitUntil false
                val pixels = rule.stagePixels()
                try {
                    matches = stage.handles.count { mark ->
                        val x = (mark.x * pixelScale).toInt()
                        val y = (mark.y * pixelScale).toInt()
                        x in 0 until pixels.width && y in 0 until pixels.height &&
                            (pixels.getPixel(x, y) and 0xffffff) < 0x999999
                    }
                    matches >= 3
                } finally { pixels.recycle() }
            }
        } catch (timeout: ComposeTimeoutException) {
            rule.shot("mobile-pinch-not-applied")
            val state = core.stage.value
            throw AssertionError("pinch: $zoom -> "+state.zoom+", matching joints: $matches, dp scale $pixelScale; " +
                "handles="+state.handles+", head="+core.playhead.value, timeout)
        }
        assertTrue(core.editor.value.frames == frames)
        rule.shot("mobile-pinch")

        // A real tap latches Stretch; activating it without a pointer must also release it.
        rule.onNodeWithTag("stage-modifiers").performClick()
        rule.onNodeWithTag("stage-modifier-1").performTouchInput { click() }
        rule.waitUntil(5_000) { core.stage.value.modifiers.any { it.id == 1 && it.active } }
        rule.shot("mobile-modifier")
        rule.onNodeWithTag("stage-modifier-1").performClick()
        rule.waitUntil(5_000) { core.stage.value.modifiers.any { it.id == 1 && !it.active } }
        rule.onNodeWithTag("stage-modifiers").performClick()
    }
}
