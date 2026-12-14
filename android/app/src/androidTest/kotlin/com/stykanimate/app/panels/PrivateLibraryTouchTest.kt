package com.stykanimate.app.panels

import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.MainActivity
import com.stykanimate.app.shot
import com.stykanimate.engine.StykText
import com.stykanimate.engine.generated.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Only for an empty managed emulator. Recycle a newly created, verified sample copy. */
@RunWith(AndroidJUnit4::class)
class PrivateLibraryTouchTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private fun words(key: String) = StykText.get(key)
    private fun panel() = rule.onNodeWithContentDescription(words("native.phone.panels")).performClick()
    private fun choose(label: String) = rule.onNode(hasText(label) and hasClickAction() and isNotSelected() and
        SemanticsMatcher.expectValue(SemanticsProperties.Role, Role.Tab)).assertIsDisplayed().performClick()
    private fun item(label: String) = rule.onNode(hasText(label) and hasClickAction()).performScrollTo().assertIsDisplayed().performClick()

    @Test
    fun aPrivateThumbnailCanBeRecycledAndRestoredOnAndroid() {
        val core = rule.openTestSample()
        panel()
        choose(words("native.phone.library"))
        fun library() = core.properties.value.library.firstOrNull()
        fun page(check: (AssetLibrary) -> Boolean): AssetLibrary {
            try {
                rule.waitUntil(15_000) { library()?.let { it.available && !it.busy && check(it) } == true }
            } catch (timeout: ComposeTimeoutException) {
                rule.shot("panels-bin-error")
                throw AssertionError("library=${library()}, dialogs=${core.properties.value.libraryDialog}, notices=${core.notices.value}", timeout)
            }
            return requireNotNull(library())
        }
        val root = page { it.crumbs.size == 1 && it.canAdd }
        val before = root.cards.map { it.id }.toSet()
        require(root.total == root.cards.size && root.total <= 8) { "Use an empty instrumented profile" }
        // A previous clean run can leave the private bin folder, but not any trashed items.
        root.cards.singleOrNull { it.isBin }?.let { bin ->
            core.send { assetAction(4, 0, bin.id) }
            val existing = page { it.crumbs.size == 2 && it.crumbs.last().isBin }
            require(existing.total == 0) { "Private bin must be empty before this check" }
            core.send { assetAction(2, 0, "") }
            page { it.crumbs.size == 1 && it.canAdd }
        }
        item(root.add.ifBlank { words("app.addToLibrary") })
        val original = page { it.cards.any { c -> c.id !in before && c.selected && c.picture > 0L } }
            .cards.single { it.id !in before && it.selected }
        val pixels = requireNotNull(core.preview(1, original.picture))
        assertTrue(validPicture(pixels))
        // Touch only the new copy. No existing card is ever selected for recycling.
        assertEquals(original.id, library()!!.cards.single { it.selected }.id)
        item(core.command("library-remove").label.ifBlank { words("common.remove") })
        rule.waitUntil(8_000) { core.properties.value.libraryDialog.singleOrNull()?.kind == 2 }
        val prompt = core.properties.value.libraryDialog.single()
        rule.onNode(hasText(prompt.button) and hasClickAction() and hasAnyAncestor(isDialog())).performScrollTo().performClick()
        val trashed = page { it.cards.any { c -> c.isBin } && it.cards.none { c -> c.id == original.id } }
        assertNull(core.preview(1, original.picture))
        item(trashed.add.ifBlank { words("app.addToLibrary") })
        val replacement = page { it.cards.any { c -> c.label == original.label && c.picture > 0L } }
        val binCard = replacement.cards.single { it.isBin }
        core.send { assetAction(4, 0, binCard.id) }
        val bin = page { it.crumbs.size == 2 && it.crumbs.last().isBin && it.cards.any { c -> c.picture > 0L } }
        val kept = bin.cards.single()
        assertTrue(pixels.contentEquals(requireNotNull(core.preview(1, kept.picture))))
        // The active timeline layer is also called "Figure 1". Require the library
        // asset's kind as well, not the first matching label underneath the sheet.
        rule.onNode(hasText(kept.label) and hasText(kept.detail) and hasClickAction())
            .performScrollTo().assertIsDisplayed().performClick()
        page { it.cards.singleOrNull()?.selected == true }
        rule.shot("panels-private-bin")
        item(words("app.restore"))
        page { it.crumbs.size == 2 && it.cards.isEmpty() }
        core.send { assetAction(2, 0, "") }
        val restored = page { it.crumbs.size == 1 && it.cards.count { c -> c.picture > 0L } == root.cards.count { c -> c.kind != 3 } + 2 }
        assertTrue(restored.cards.any { it.label == original.label })
        assertTrue(restored.cards.map { it.label }.toSet().size == restored.cards.size)
        assertFalse(core.editor.value.undo)
        rule.shot("panels-private-restored")
        rule.closeTestSample(core)
    }
}
