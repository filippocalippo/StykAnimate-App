package com.stykanimate.app

import android.content.Intent
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.stykanimate.app.export.ShareBehaviour
import com.stykanimate.app.timeline.STRIP_TAG
import com.stykanimate.engine.ExportProvider
import com.stykanimate.engine.StykText
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/**
 * Home, Share and a file handed over by another app, on the phone with real touches (docs/ANDROID-INTERFACE.md, "Testing",
 * level 3): a canvas tile starts a new animation, Back goes Home with it kept, Continue goes back, a card held answers with
 * its menu; Share exports a GIF of the sample into the app's storage; a file another app opens StykAnimate with opens in its
 * own tab. A screenshot of each step's end is kept in the app's storage. The share sheet is not opened (no other app is
 * touched) and the file it would send is checked instead.
 */
@RunWith(AndroidJUnit4::class)
class HomeShareTest {
    @get:Rule
    val rule = createAndroidComposeRule<MainActivity>()

    private fun label(key: String, vararg args: Pair<String, Any>) = StykText.get(key, "", args.toMap())

    @Before
    fun quiet() {
        ShareBehaviour.openShareSheetWhenReady = false
    }

    @After
    fun loud() {
        ShareBehaviour.openShareSheetWhenReady = true
    }

    @Test
    fun aNewAnimationThenHomeAndBackAndACardsMenu() {
        val core = rule.homeCore()
        rule.shot("home-01-at-start")
        rule.onNodeWithText(label("home.start.square")).performClick()
        rule.waitUntil(20_000) { core.documents.value.active != 0L && core.stage.value.canvasWidth == 720 && !core.home.value.shown }
        rule.shot("home-02-square-in-front")

        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitUntil(10_000) { core.home.value.shown }
        val name = core.documents.value.projects.first { it.id == core.documents.value.active }.let { it.name.ifEmpty { it.title } }
        rule.shot("home-03-home-over-it")
        rule.onNodeWithContentDescription(label("native.home.continueName", "name" to name)).performClick()
        // The Home fact flips before the editor and its BackHandler recompose.
        rule.waitUntil(10_000) { !core.home.value.shown && core.stage.value.ready }
        rule.waitForIdle()
        rule.onNodeWithTag(STRIP_TAG).assertIsDisplayed()
        assertTrue("Continue reattaches the stage", rule.stageView().isAttachedToWindow)

        // A listed card held: its menu where the finger is (the sample, listed once it opened).
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitUntil(10_000) { core.home.value.shown }
        rule.sampleCard(label("native.phone.sampleName")).performTouchInput { longClick() }
        rule.waitUntil(5_000) { rule.onAllNodesWithText(label("home.project.openIt")).fetchSemanticsNodes().isNotEmpty() }
        rule.shot("home-04-held-menu")
    }

    @Test
    fun shareMakesAGifInTheAppsStorage() {
        val core = rule.homeCore()
        // A preceding test may have opened another project. Bring the sample fully above the bottom bar.
        rule.sampleCard(label("native.phone.sampleName")).performClick()
        try {
            rule.waitUntil(20_000) {
                !core.home.value.shown && !core.documents.value.opening && core.editor.value.frames == 6 &&
                    core.playhead.value.document == core.documents.value.active && core.playhead.value.stageReady
            }
        } catch (failure: Throwable) {
            rule.shot("share-sample-not-ready")
            throw AssertionError("home=${core.home.value.shown}; ${core.documents.value}; ${core.playhead.value}; " +
                "${core.editor.value}; ${core.notices.value}", failure)
        }
        val before = core.share.value.ended
        rule.onNodeWithContentDescription(label("native.phone.share")).performClick()
        rule.onNodeWithText(label("native.share.gif")).performClick()
        rule.shot("share-01-gif-chosen")
        rule.onNodeWithText(label("native.share.go", "way" to label("native.share.gif"))).performClick()
        rule.waitUntil(60_000) { core.share.value.ended > before }
        val share = core.share.value
        assertEquals("done: ${share.message}", 0, share.outcome)
        assertEquals("image/gif", share.mime)
        val file = File(share.file)
        val folder = checkNotNull(file.canonicalFile.parentFile)
        val exports = File(rule.activity.filesDir, "exports").canonicalFile
        assertTrue("$file must have an isolated share directory", file.isFile && folder.name.startsWith("share-") && folder.parentFile == exports)
        assertTrue("a GIF", file.readBytes().take(3) == "GIF".toByteArray().toList())
        rule.shot("share-02-ready")
    }

    @Test
    fun aFileAnotherAppOpensUsWithOpensInItsOwnTab() {
        val core = rule.homeCore()
        // A project another app hands over: here one of the app's own shared files, by its content address.
        val shared = File(rule.activity.filesDir, "exports").apply { mkdirs() }.resolve("handed-over.json")
        rule.activity.assets.open("samples/sample.json").use { input -> shared.outputStream().use(input::copyTo) }
        val uri = ExportProvider.uriFor(rule.activity, shared)
        val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/octet-stream").addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        // Sent to the app as another app sends it: the running activity is single-task, so it receives it as a new intent.
        val before = core.documents.value.active
        try {
            rule.deliverDocument(Intent(view).setClass(rule.activity, MainActivity::class.java))
            rule.waitUntil(20_000) {
                val docs = core.documents.value
                docs.active != 0L && docs.active != before && !docs.opening && core.editor.value.frames == 6 &&
                    core.playhead.value.document == docs.active && core.playhead.value.stageReady
            }
            rule.shot("incoming-01-opened")
        } finally {
            shared.delete()
        }
    }
}
