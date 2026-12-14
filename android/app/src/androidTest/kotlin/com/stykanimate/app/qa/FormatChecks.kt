package com.stykanimate.app.qa

import android.graphics.BitmapFactory
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.stykanimate.app.AppRule
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.export.ShareBehaviour
import com.stykanimate.app.findJoint
import com.stykanimate.app.onStage
import com.stykanimate.app.shot
import com.stykanimate.engine.StykText
import com.stykanimate.engine.generated.shareExport
import com.stykanimate.engine.generated.timelineLayerAction
import com.stykanimate.engine.generated.timelineRows
import org.json.JSONObject
import org.junit.Assert.assertEquals
import java.io.File
import java.util.zip.ZipFile

/**
 * Separate probes for the raw Rust wire and the Android Share UI. No external chooser, gallery or
 * other application. Only the opt-in RoundTripTest in a disposable profile calls these.
 */
internal class FormatChecks(
    private val rule: AppRule,
    private val core: CoreConnection,
    private val dir: File,
    private val report: JSONObject,
) {
    private val source = File(dir, "Walker.styk")
    private val original = source.readBytes()
    private val active get() = core.documents.value.projects.single { it.id == core.documents.value.active }

    private fun waitFor(label: String, timeout: Long = 30_000, ready: () -> Boolean) {
        try {
            rule.waitUntil(timeout) { ready() }
        } catch (failure: Throwable) {
            rule.shot("formats-not-ready")
            throw AssertionError("$label: ${core.share.value}, ${core.playhead.value}, ${core.notices.value}", failure)
        }
    }

    private fun raw(kind: Int, extension: String, sample: String = "wire-$kind"): File {
        val folder = File(dir, sample).apply { check(mkdir()) }
        val prior = core.share.value.ended
        val old = core.notices.value.notices.map { it.id }.toSet()
        core.send { shareExport(kind, "recommended", false, folder.absolutePath) }
        waitFor("raw $extension request $kind", 150_000) {
            val result = core.share.value
            val error = core.notices.value.notices.firstOrNull { it.id !in old && it.tone >= 3 }
            check(error == null || result.running || result.ended > prior) { "$extension: $error" }
            result.ended > prior
        }
        val result = core.share.value
        assertEquals("$extension: ${result.message}", 0, result.outcome)
        assertEquals(kind, result.kind)
        val file = File(result.file)
        check(file.parentFile == folder && file.extension == extension && file.length() > 0) { "$extension: $result" }
        return file
    }

    private fun keep(file: File, name: String) {
        val copy = file.copyTo(File(dir, name))
        report.put(name, copy.length())
    }

    private fun seek(tick: Int) {
        core.seek(tick.toDouble())
        waitFor("display tick $tick") {
            val play = core.playhead.value
            play.stageReady && !play.pending && play.shownTick == tick.toDouble() && core.stage.value.ready
        }
    }

    private fun sequence(): List<File> {
        val first = raw(2, "png")
        val ordered = checkNotNull(first.parentFile?.listFiles()).sortedBy { it.name }
        assertEquals(first, ordered.first())
        assertEquals(48, ordered.size)
        ordered.forEachIndexed { index, file ->
            check(file.name.endsWith("-" + (index + 1).toString().padStart(5, '0') + ".png")) { file.name }
            check(file.renameTo(File(first.parentFile, index.toString().padStart(4, '0') + ".png")))
        }
        return List(48) { File(first.parentFile, it.toString().padStart(4, '0') + ".png") }
    }

    private fun frame(reference: List<File>) {
        val png = raw(4, "png")
        val pixels = checkNotNull(BitmapFactory.decodeFile(png.path))
        try {
            assertEquals(960, pixels.width)
            assertEquals(540, pixels.height)
            // The desktop-generated Walker has a visible white Scene layer. Its reference
            // renderer emits opaque white here even with preserveAlpha; test hidden Scene separately.
            assertEquals("Frame should preserve the authored white Scene", -1, pixels.getPixel(0, 0))
        } finally {
            pixels.recycle()
        }
        val bytes = png.readBytes()
        check(bytes.contentEquals(reference[18].readBytes())) { "Displayed tick 18 and exported PNG differ" }
        check(!bytes.contentEquals(reference.first().readBytes())) { "Blank or stale image" }
        keep(png, "Frame.png")
        check(bytes.contentEquals(viaShare(4, "frame", "image/png", "png").readBytes())) { "UI PNG differs from current tick" }
    }

    private fun transparentScene() {
        core.send { timelineRows(0, 16) }
        waitFor("Scene layer loaded") { core.timeline.value.run { ready && window.any { it.kind == 2 && !it.hidden } } }
        val way = core.timeline.value
        val scene = way.window.single { it.kind == 2 }
        core.send { timelineLayerAction(way.document, way.lineage, way.revision, scene.id, 1, 0, "") }
        waitFor("Hidden Scene painted") {
            val t = core.timeline.value
            val p = core.playhead.value
            t.ready && t.revision != way.revision && t.window.any { it.id == scene.id && it.hidden } &&
                p.stageReady && p.shownRevision == t.revision
        }
        val png = raw(4, "png", "transparent")
        val pixels = checkNotNull(BitmapFactory.decodeFile(png.path))
        try {
            assertEquals(960, pixels.width)
            assertEquals(540, pixels.height)
            assertEquals("Frame should retain transparency with Scene hidden", 0, pixels.getPixel(0, 0) ushr 24)
            check((0 until pixels.height step 3).any { y ->
                (0 until pixels.width step 3).any { x -> (pixels.getPixel(x, y) ushr 24) > 200 }
            }) { "Hidden Scene also lost the figure" }
        } finally {
            pixels.recycle()
        }
        core.run("undo")
        waitFor("Authored Scene restored") {
            val t = core.timeline.value
            t.ready && t.revision == way.revision && t.window.any { it.id == scene.id && !it.hidden } &&
                core.playhead.value.stageReady
        }
        report.put("hiddenSceneAlpha", 0).put("visibleSceneAlpha", 255)
    }

    private fun selectedFigure() {
        // This synthetic desktop document has one articulated Walker (UID 1), a ground and a ball.
        // Never set the selection via a test-only API; use its current selection or tap the body.
        if (core.stage.value.handles.none { it.uid.toDouble() == 1.0 }) {
            waitFor("visible rig") { runCatching { rule.findJoint() != null }.getOrDefault(false) }
            val stroke = checkNotNull(rule.findJoint())
            rule.onStage { click(stroke) }
        }
        waitFor("Walker selected") { core.stage.value.handles.count { it.uid.toDouble() == 1.0 } >= 3 }
        val figure = raw(6, "stkz")
        keep(figure, "Walker.stkz")
        keep(viaShare(6, "figure", "application/octet-stream", "stkz"), "Selection.stkz")
        assertEquals(18.0, core.playhead.value.shownTick, 0.001)
        check(!active.unsaved)
    }

    private fun projectCopy() {
        seek(0)
        core.run("add-frame")
        waitFor("dirty 49-tick project") {
            core.playhead.value.total == 49 && active.unsaved && core.stage.value.ready
        }
        val project = raw(5, "styk")
        check(active.unsaved && !active.saving) { "A project copy must not mark the working document saved" }
        check(!project.readBytes().contentEquals(original)) { "Export ignored the unsaved edit" }
        check(source.readBytes().contentEquals(original)) { "Sharing overwrote the desktop source" }
        keep(project, "Copy.styk")
        keep(viaShare(5, "project", "application/octet-stream", "styk"), "Project.styk")
        check(active.unsaved && !active.saving && source.readBytes().contentEquals(original))
    }

    private fun label(key: String, vararg args: Pair<String, Any>) = StykText.get(key, "", args.toMap())

    private val destinations = mutableSetOf<File>()

    private fun viaShare(kind: Int, key: String, mime: String, extension: String): File {
        val prior = core.share.value.ended
        val title = label("native.share.$key")
        val button = if (key == "frames") title else label("native.share.${key}Detail")
        rule.onNodeWithContentDescription(label("native.phone.share")).performClick()
        rule.onNodeWithText(title).performScrollTo().assertIsDisplayed().performClick()
        rule.onNodeWithText(label("native.share.go", "way" to button))
            .performScrollTo().assertIsDisplayed().assertIsEnabled().performClick()
        waitFor("UI requested $key", 150_000) {
            check(!core.transfer.deliveryFailed) { "Share could not create a destination for $key" }
            core.share.value.ended > prior
        }
        val result = core.share.value
        assertEquals(result.message, 0, result.outcome)
        assertEquals(kind, result.kind)
        waitFor("deliver $key") {
            check(!core.transfer.deliveryFailed) { "Share could not prepare $key" }
            core.transfer.ready?.ended == result.ended
        }
        val ready = checkNotNull(core.transfer.ready)
        assertEquals(mime, ready.mime)
        val file = File(ready.file).canonicalFile
        val exports = File(rule.activity.filesDir, "exports").canonicalFile
        val folder = checkNotNull(file.parentFile)
        check(file.isFile && file.extension == extension && folder.parentFile == exports && folder.name.startsWith("share-"))
        check(destinations.add(folder)) { "Reused a previously shareable folder" }
        if (kind == 2) {
            check(!File(result.file).exists()) { "The app still exposes unbundled output" }
            rule.shot("formats-ready")
        }
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
        check(!core.home.value.shown) { "Back from Share should not leave the editor" }
        return file
    }

    private fun zipFromUi(reference: List<File>) {
        val zip = viaShare(2, "frames", "application/zip", "zip")
        ZipFile(zip).use { archive ->
            val entries = archive.entries().asSequence().toList()
            assertEquals(reference.size, entries.size)
            assertEquals(entries.size, entries.map { it.name }.toSet().size)
            entries.forEachIndexed { index, entry ->
                val expected = reference[index]
                val suffix = (index + 1).toString().padStart(5, '0') + ".png"
                check(!entry.isDirectory && entry.name.endsWith(suffix) && '/' !in entry.name && '\\' !in entry.name) { entry.name }
                assertEquals(entry.name, expected.length(), entry.size)
                val bytes = archive.getInputStream(entry).use { it.readBytes() }
                check(bytes.contentEquals(expected.readBytes())) { "Wrong image at ${entry.name}" }
            }
        }
        keep(zip, "Frames.zip")
    }

    fun verify() {
        ShareBehaviour.openShareSheetWhenReady = false
        try {
            val images = sequence()
            // Ticks 0 and 12 of Walker are identical on desktop too. Tick 18 is a distinct pose.
            seek(18)
            frame(images)
            transparentScene()
            selectedFigure()
            zipFromUi(images)
            projectCopy()
            report.put("frames", images.size).put("selectedTick", 18).put("dirtyTicks", core.playhead.value.total)
        } finally {
            ShareBehaviour.openShareSheetWhenReady = true
        }
    }
}
