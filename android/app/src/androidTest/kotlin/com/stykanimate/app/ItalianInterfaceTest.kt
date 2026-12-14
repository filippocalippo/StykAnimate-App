package com.stykanimate.app

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.engine.StykText
import com.stykanimate.engine.generated.setSetting
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Change the app's language, not the device language. No export or chooser is launched. */
@RunWith(AndroidJUnit4::class)
class ItalianInterfaceTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun switchOnHomeAndInspectShareInItalian() {
        val core = rule.homeCore()
        fun language() = core.settings.value.applied.firstOrNull { it.key == "locale" }?.value
        rule.waitUntil(10_000) { language() != null }
        val original = checkNotNull(language())
        try {
            // Exercise the same path a new user must find, including the long, scrollable
            // language list. A direct setSetting call could hide an unreachable choice.
            rule.onNodeWithContentDescription(StykText.get("settings.title", original)).performClick()
            rule.waitUntil(10_000) {
                val settings = core.settings.value
                settings.shown && settings.rows.any { it.key == "locale" && it.options.any { o -> o.value == "it" } }
            }
            rule.onNodeWithText(StykText.get("settings.language", original)).performScrollTo().performClick()
            if (original != "it") {
                val choice = rule.onNode(hasText("Italiano") and hasClickAction()).performScrollTo().assertIsDisplayed()
                rule.shot("italian-language")
                choice.performClick()
            }
            rule.waitUntil(10_000) { language() == "it" }
            rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
            rule.waitUntil(10_000) { !core.settings.value.shown }
            val sprint = rule.sampleCard("Corsa mattutina").assertIsDisplayed()
            rule.shot("italian-home")
            sprint.performClick()
            rule.waitUntil(20_000) {
                val stage = core.stage.value
                !core.home.value.shown && stage.ready && stage.document == core.documents.value.active &&
                    stage.handles.isNotEmpty() && core.editor.value.frames == 12
            }
            rule.onNodeWithContentDescription("Condividi").assertIsDisplayed().performClick()
            rule.onNodeWithText("Progetto").performScrollTo().assertIsDisplayed().performClick()
            rule.onNodeWithText("12 fotogrammi", substring = true).performScrollTo().assertIsDisplayed()
            rule.onNodeWithText("Condividi File .styk").performScrollTo().assertIsDisplayed().assertIsEnabled()
            rule.shot("italian-share")
            assertEquals("1 fotogramma", StykText.get("native.home.frames", "it", mapOf("count" to 1)))
            assertEquals("2 fotogrammi", StykText.get("native.home.frames", "it", mapOf("count" to 2)))
        } finally {
            core.send { setSetting("locale", original) }
            rule.waitUntil(10_000) { language() == original }
        }
    }
}
