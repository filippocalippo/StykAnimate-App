package com.stykanimate.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.timeline.STRIP_TAG
import com.stykanimate.engine.StykText
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Fresh-install path: the launcher card opens editable keys, not just a bundled thumbnail. */
@RunWith(AndroidJUnit4::class)
class SprintSampleTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun morningSprintOpensFromHomeAndHasEditablePoses() {
        val core = rule.homeCore()
        rule.shot("sprint-home")
        rule.sampleCard(StykText.get("native.phone.sprintName")).performClick()
        rule.waitUntil(20_000) {
            val stage = core.stage.value
            !core.home.value.shown && stage.ready && stage.document == core.documents.value.active &&
                core.editor.value.frames == 12 && stage.handles.count { !it.fixed && !it.root } >= 10
        }
        // Confirm that the renderer presented the warm sky of the actual project, not the white creation
        // buffer. PixelCopy reads SurfaceView alone, so the Home vector or a Compose overlay cannot pass.
        rule.waitUntil(15_000) {
            val pixels = rule.stagePixels()
            try {
                (1..15).any { row ->
                    val color = pixels.getPixel(pixels.width / 4, pixels.height * row / 16)
                    val red = color shr 16 and 255
                    val green = color shr 8 and 255
                    val blue = color and 255
                    red > 230 && green in 150..226 && blue < 178
                }
            } finally { pixels.recycle() }
        }
        rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        rule.shot("sprint-editor")
    }
}
