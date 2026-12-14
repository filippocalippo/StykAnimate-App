package com.stykanimate.app.qa

import android.app.Activity
import android.app.Instrumentation
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Debug
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.stykanimate.engine.ExportProvider
import com.stykanimate.engine.StykText
import com.stykanimate.app.sound.mix
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.PI
import kotlin.math.sin
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.lifecycle.Lifecycle
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.stykanimate.app.FrameTimes
import com.stykanimate.app.MainActivity
import com.stykanimate.app.core
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.deliverDocument
import com.stykanimate.app.export.ShareBehaviour
import com.stykanimate.app.findJoint
import com.stykanimate.app.onStage
import com.stykanimate.app.shot
import com.stykanimate.app.stagePixels
import com.stykanimate.app.stageView
import com.stykanimate.app.dragProjectedJoint
import com.stykanimate.engine.generated.Preferences
import com.stykanimate.engine.generated.recoveryAnswer
import com.stykanimate.engine.generated.reset
import com.stykanimate.engine.generated.set
import com.stykanimate.engine.generated.shareExport
import com.stykanimate.engine.generated.soundWindow
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Opt in with scripts/android-qa/roundtrip.mjs on an isolated emulator. Never in the default device run. */
@RunWith(AndroidJUnit4::class)
class RoundTripTest {
    companion object {
        private fun runId() = InstrumentationRegistry.getArguments().getString("stykQa").orEmpty()

        @BeforeClass @JvmStatic
        fun disposableEmulator() {
            assumeTrue("Requires the desktop fixture driver", Regex("[0-9a-f]{16}").matches(runId()))
            assumeTrue("Only the dedicated emulator", Build.HARDWARE == "ranchu" || Build.HARDWARE == "goldfish")
        }
    }

    @get:Rule val rule = createAndroidComposeRule<MainActivity>()
    private val harness get() = InstrumentationRegistry.getInstrumentation()
    private val files get() = harness.targetContext.filesDir
    private val dir get() = File(files, "android-qa/${runId()}")
    private val report = JSONObject().put("pid", Process.myPid()).put("sdk", Build.VERSION.SDK_INT).put("abi", Build.SUPPORTED_ABIS.first())

    private fun mark(name: String) {
        val temp = File(dir, "$name.tmp")
        temp.writeText(report.toString())
        check(temp.renameTo(File(dir, "$name.json")))
    }

    private var running: CoreConnection? = null

    private fun waitFor(label: String, timeout: Long = 30_000, ready: () -> Boolean) {
        // Instrumentation uses Compose's test clock. Pump it while waiting for Home -> Editor to attach
        // the SurfaceView, not just the native core thread; otherwise the stage cannot possibly be ready.
        try {
            rule.waitUntil(timeout) { ready() }
        } catch (failure: Throwable) {
            val core = running
            throw AssertionError("$label: ${core?.documents?.value}, ${core?.playhead?.value}, ${core?.editor?.value}, ${core?.notices?.value}", failure)
        }
    }

    private fun stoppedWait(label: String, timeout: Long = 30_000, ready: () -> Boolean) {
        val end = SystemClock.elapsedRealtime() + timeout
        while (!ready()) {
            check(SystemClock.elapsedRealtime() < end) { "Timed out: $label" }
            SystemClock.sleep(20)
        }
    }

    private fun CoreConnection.active() = documents.value.projects.single { it.id == documents.value.active }

    private fun start(): CoreConnection {
        val core = rule.core(60_000)
        running = core
        waitFor("running registry") { core.registry.value.commands.isNotEmpty() }
        return core
    }

    private fun open(core: CoreConnection, file: String, ticks: Int) {
        val before = core.documents.value.active
        val at = SystemClock.elapsedRealtime()
        val source = File(dir, file)
        check(source.isFile && source.length() > 0) { "Missing desktop fixture $file" }
        core.open(source)
        waitFor("open $file", 90_000) {
            val docs = core.documents.value
            docs.active != 0L && docs.active != before && !docs.opening && core.playhead.value.document == docs.active &&
                core.playhead.value.total == ticks && core.playhead.value.stageReady
        }
        report.put("openToReadyMs", SystemClock.elapsedRealtime() - at)
        assertEquals(960, core.stage.value.canvasWidth)
        assertEquals(540, core.stage.value.canvasHeight)
        assertEquals(24.0, core.playhead.value.fps.toDouble(), 0.001)
        assertEquals(ticks / 2, core.editor.value.frames)
        assertTrue("Opened desktop file must be clean", !core.active().unsaved)
    }

    private fun rotate() {
        val landscape = rule.activity.resources.configuration.orientation != Configuration.ORIENTATION_LANDSCAPE
        val desired = if (landscape) Configuration.ORIENTATION_LANDSCAPE else Configuration.ORIENTATION_PORTRAIT
        rule.runOnUiThread {
            rule.activity.requestedOrientation = if (landscape) ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
        waitFor("orientation $desired") { rule.activity.resources.configuration.orientation == desired }
    }

    private fun metrics(what: String, data: FrameTimes) {
        report.put(what, JSONObject().put("frames", data.frames).put("medianMs", data.medianMillis)
            .put("p95Ms", data.p95Millis).put("overRefresh", data.missed).put("refreshHz", data.refreshHz))
    }

    /** Instrumentation intercepts only the system activity result. The application still creates and answers a real picker request. */
    private fun cancelPicker(core: CoreConnection, command: String, request: () -> Unit = { core.run(command) }) {
        val monitor = harness.addMonitor(IntentFilter(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addDataType("*/*")
        }, Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null), true)
        val project = core.active()
        try {
            request()
            waitFor("$command must ask for a destination and accept cancellation") {
                monitor.hits > 0 && core.dialogs.value.dialogs.isEmpty() && !core.active().saving
            }
            rule.waitForIdle()
            assertEquals(1, monitor.hits)
            assertEquals(project, core.active())
        } finally {
            harness.removeMonitor(monitor)
        }
    }

    @Test
    fun providers() {
        val core = start()
        val resolver = harness.targetContext.contentResolver
        val base = Uri.parse("content://com.stykanimate.app.test.qa.documents")
        fun status(method: String = "status", data: Bundle? = null) = checkNotNull(resolver.call(base, method, null, data))
        fun queries() = status().getStringArrayList("queries").orEmpty()
        val before = core.documents.value.projects.size
        status("reset", Bundle().apply { putByteArray("sample", File(dir, "Walker.styk").readBytes()) })
        try {
            val multiple = Intent(Intent.ACTION_SEND_MULTIPLE).setClass(rule.activity, MainActivity::class.java)
                .setType("application/octet-stream").putParcelableArrayListExtra(Intent.EXTRA_STREAM,
                    arrayListOf(base.buildUpon().appendPath("one").build(), base.buildUpon().appendPath("two").build()))
            rule.deliverDocument(multiple)
            waitFor("first provider query") { queries().isNotEmpty() }
            val mainAnswered = CountDownLatch(1)
            val sent = SystemClock.elapsedRealtime()
            Handler(Looper.getMainLooper()).post { mainAnswered.countDown() }
            assertTrue("Main thread blocked by provider", mainAnswered.await(2, TimeUnit.SECONDS))
            report.put("mainWhileProviderHeldMs", SystemClock.elapsedRealtime() - sent)
            val single = Intent(Intent.ACTION_VIEW).setClass(rule.activity, MainActivity::class.java)
                .setDataAndType(base.buildUpon().appendPath("three").build(), "application/octet-stream")
            rule.deliverDocument(single)
            rotate()
            rule.activityRule.scenario.recreate()
            assertEquals(listOf("One.styk"), queries())
        } finally {
            status("release")
        }
        waitFor("three documents in tabs", 60_000) { !core.documents.value.opening && core.documents.value.projects.size >= before + 3 }
        val expected = listOf("One.styk", "Two.styk", "Three.styk")
        val tabs = core.documents.value.projects.drop(before).map { it.file }
        assertEquals("Interleaved provider queries", expected, queries())
        assertEquals("Dropped, duplicated or reordered tabs", expected, tabs)
        assertTrue("Provider was not released in time", !status().getBoolean("timedOut"))
        assertEquals("Three.styk", core.active().file)
        cancelPicker(core, "save-as")
        val original = checkNotNull(resolver.openInputStream(base.buildUpon().appendPath("three").build())).use { it.readBytes() }
        val ticks = core.playhead.value.total
        core.run("add-frame")
        waitFor("edit a read-only handoff") { core.playhead.value.total == ticks + 1 && core.active().unsaved && core.stage.value.ready }
        // Neither the share nor VIEW granted write access. Normal Save must ask for a new file.
        cancelPicker(core, "save")
        check(core.active().unsaved && core.playhead.value.total == ticks + 1)
        val unchanged = checkNotNull(resolver.openInputStream(base.buildUpon().appendPath("three").build())).use { it.readBytes() }
        check(original.contentEquals(unchanged))
        assertEquals(0, status().getInt("writes"))

        // Intercept the Android picker decision, not the storage. The new URI is served in the test
        // APK's process; the app must use ContentResolver and Rust must finish writing a real fd.
        val destination = base.buildUpon().appendPath("destination").build()
        status("create")
        val response = Intent().setData(destination)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        val accepted = harness.addMonitor(IntentFilter(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addDataType("*/*")
        }, Instrumentation.ActivityResult(Activity.RESULT_OK, response), true)
        fun saved() = checkNotNull(resolver.openInputStream(destination)).use { it.readBytes() }
        try {
            core.run("save")
            waitFor("new provider destination") {
                accepted.hits > 0 && !core.active().saving && !core.active().unsaved &&
                    core.active().file == "Saved.styk" && core.dialogs.value.dialogs.isEmpty()
            }
            assertEquals(1, accepted.hits)
            assertEquals(1, status().getInt("writes"))
            val first = saved()
            check(first.size > 4 && first.decodeToString(0, 4) == "STYK" && !first.contentEquals(original))
            File(dir, "SavedAs.styk").writeBytes(first)
            waitFor("saved project still editable") { core.stage.value.ready && core.command("undo").enabled }
            core.run("undo")
            waitFor("revert last edit") { core.playhead.value.total == ticks && core.active().unsaved && core.stage.value.ready }
            core.run("save")
            waitFor("second save to same destination") { !core.active().saving && !core.active().unsaved }
            assertEquals("Unexpected second picker", 1, accepted.hits)
            assertEquals(2, status().getInt("writes"))
            val second = saved()
            check(second.size > 4 && second.decodeToString(0, 4) == "STYK" && !first.contentEquals(second))
            File(dir, "SavedAgain.styk").writeBytes(second)
            val source = checkNotNull(resolver.openInputStream(base.buildUpon().appendPath("three").build())).use { it.readBytes() }
            check(source.contentEquals(original)) { "Provider source changed during Save As" }
            // The grant goes away after two successful saves. Only this
            // synthetic provider's own saved copy may be inspected here.
            status("finish")
            core.run("redo")
            waitFor("another edit before provider denial") { core.playhead.value.total == ticks + 1 && core.active().unsaved && core.stage.value.ready }
            val noticesBefore = core.notices.value.notices.map { it.id }.toSet()
            core.run("save")
            waitFor("save refused by the provider") {
                status().getInt("refusals") == 1 && !core.active().saving &&
                    core.notices.value.notices.any { it.id !in noticesBefore && it.tone == 3 }
            }
            assertTrue(core.active().unsaved && core.playhead.value.total == ticks + 1)
            assertEquals(2, status().getInt("writes"))
            check(second.contentEquals(saved())) { "Refused write changed the previous destination" }
            val digest = destination.toString().encodeToByteArray().fold(0xcbf29ce484222325uL) { hash, byte ->
                (hash xor byte.toUByte().toULong()) * 0x100000001b3uL
            }.toString(16).padStart(16, '0')
            val backup = File(files, "styk/projects/.copies/$digest Saved.styk").readBytes()
            check(backup.size > 4 && backup.decodeToString(0, 4) == "STYK" && !backup.contentEquals(second))
            File(dir, "RefusedCopy.styk").writeBytes(backup)
            harness.removeMonitor(accepted)
            waitFor("document-bound Save As action") { core.notices.value.notices.firstOrNull()?.saveCopy == true }
            val saveElsewhere = rule.onNodeWithText(StykText.get("common.saveAs"))
            saveElsewhere.assertIsDisplayed().assertIsEnabled()
            // The state can arrive while the previous cancellation banner is
            // still the last image posted by the Activity on older devices.
            rule.mainClock.advanceTimeByFrame()
            harness.waitForIdleSync()
            rule.shot("provider-denied")
            val retryNotice = core.notices.value.notices.first().id
            cancelPicker(core, "save-as") {
                saveElsewhere.performClick()
            }
            assertTrue(core.active().unsaved && core.playhead.value.total == ticks + 1)
            status("resume")
            core.run("save")
            waitFor("retry after granting access") { status().getInt("writes") == 3 && !core.active().saving && !core.active().unsaved }
            waitFor("stale Save As action removed") { core.notices.value.notices.none { it.id == retryNotice } }
            val retry = saved()
            File(dir, "Retried.styk").writeBytes(retry)
            assertEquals(1, accepted.hits)
            check(checkNotNull(resolver.openInputStream(base.buildUpon().appendPath("three").build())).use { it.readBytes() }.contentEquals(original))
            report.put("providerWrites", 3).put("firstBytes", first.size).put("secondBytes", second.size)
                .put("refusals", status().getInt("refusals")).put("backupBytes", backup.size).put("retryBytes", retry.size)
        } finally {
            harness.removeMonitor(accepted)
            status("finish")
        }
        report.put("tabs", tabs.joinToString()).put("cancelledPicker", true).put("readOnlySaveAs", true)
        mark("providers")
    }

    private fun CoreConnection.leftAndQuiet() =
        Preferences.HAND.of(settings.value) == "left" && !Preferences.HAPTICS.of(settings.value)

    /** Two separate instrumentation invocations: a configuration recreate alone can keep the in-memory settings. */
    @Test
    fun preferences() {
        val core = start()
        waitFor("initial preferences") { core.settings.value.preferences.isNotEmpty() }
        assertEquals("Use a fresh disposable profile", "right", Preferences.HAND.of(core.settings.value))
        assertTrue("Use a fresh disposable profile", Preferences.HAPTICS.of(core.settings.value))
        open(core, "Walker.styk", 48)
        val startup = core.notices.value.notices.filter { it.tone >= 3 }
        report.put("startupErrors", startup.joinToString { it.text })
        core.send {
            set(Preferences.HAND, "left")
            set(Preferences.HAPTICS, false)
        }
        waitFor("both preference changes") { core.leftAndQuiet() }
        val at = SystemClock.elapsedRealtime()
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        var size = 0L
        stoppedWait("settings write; startup: $startup, notices: ${core.notices.value}", 15_000) {
            val file = File(files, "styk").walkTopDown().firstOrNull { it.isFile && it.name == "settings.json" }
            val frontend = file?.let { runCatching { JSONObject(it.readText()).optJSONObject("frontend") }.getOrNull() }
            size = file?.length() ?: 0L
            frontend != null && frontend.optString("hand") == "left" && !frontend.optBoolean("haptics", true)
        }
        report.put("stopToSettingsMs", SystemClock.elapsedRealtime() - at).put("settingsBytes", size)
        rule.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        waitFor("preferences survived foreground") { core.leftAndQuiet() && core.playhead.value.stageReady }
        mark("preferences")
    }

    @Test
    fun preferencesReload() {
        val previous = JSONObject(File(dir, "preferences.json").readText())
        check(previous.getInt("pid") != Process.myPid()) { "Restart the application to check persistence" }
        val core = start()
        waitFor("preferences from disk") { core.leftAndQuiet() }
        val errors = core.notices.value.notices.filter { it.tone >= 3 }
        core.send {
            reset(Preferences.HAND)
            reset(Preferences.HAPTICS)
        }
        waitFor("restore test defaults") {
            Preferences.HAND.of(core.settings.value) == "right" && Preferences.HAPTICS.of(core.settings.value)
        }
        report.put("restoredHand", "left").put("restoredHaptics", false)
        assertTrue("Startup errors: $errors", errors.isEmpty())
        assertEquals("First-run error", "", previous.getString("startupErrors"))
        mark("preferencesReload")
    }

    /** Real encoders, no system share sheet. The host checks cadence and decodes each frame independently. */
    @Test
    fun sound() {
        val core = start()
        open(core, "Walker.styk", 48)
        val project = File(dir, "Walker.styk").readBytes()
        // The launcher decision is intercepted. Reading the actual recording still goes through
        // Android's ContentResolver, the native file service, the WAV decoder and waveform worker.
        val rate = 48_000
        val samples = rate * 3 / 4
        val wav = ByteBuffer.allocate(44 + samples * 2).order(ByteOrder.LITTLE_ENDIAN)
        wav.put("RIFF".toByteArray()).putInt(36 + samples * 2).put("WAVEfmt ".toByteArray()).putInt(16)
            .putShort(1).putShort(1).putInt(rate).putInt(rate * 2).putShort(2).putShort(16)
            .put("data".toByteArray()).putInt(samples * 2)
        repeat(samples) { wav.putShort((sin(2 * PI * 440 * it / rate) * 16_000).toInt().toShort()) }
        val source = File(files, "exports").apply { mkdirs() }.resolve("tone.wav").apply { writeBytes(wav.array()) }
        val response = Intent().setData(ExportProvider.uriFor(rule.activity, source)).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val monitor = harness.addMonitor(IntentFilter(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            addDataType("*/*")
        }, Instrumentation.ActivityResult(Activity.RESULT_OK, response), true)
        try {
            core.seek(6.0)
            waitFor("position before importing") { core.playhead.value.shownTick == 6.0 && core.playhead.value.stageReady }
            rule.onNodeWithContentDescription(StykText.get("native.phone.add")).performClick()
            rule.onNodeWithText(StykText.get("audioTimeline.importAudio")).performScrollTo().assertIsDisplayed().performClick()
            waitFor("WAV read and waveform") {
                val model = core.sound.value
                monitor.hits > 0 && model.ready && model.clips.singleOrNull()?.peaks?.any { it.level > 0 } == true
            }
            assertEquals(1, monitor.hits)
        } finally {
            harness.removeMonitor(monitor)
        }
        val audio = core.sound.value
        val clip = audio.clips.single()
        assertEquals(.25, clip.start, .001)
        assertEquals(.75, clip.duration, .001)
        assertTrue(clip.peaks.size <= 96)
        core.mix(audio, 9, clip = clip.id, amount = .75)
        waitFor("track gain") { core.sound.value.run { ready && clips.singleOrNull()?.gain == .75 } }
        core.seek(12.0)
        waitFor("split point") { core.sound.value.ready && core.playhead.value.shownTick == 12.0 && core.playhead.value.stageReady }
        val splitButton = rule.onNodeWithText(StykText.get("audioTimeline.splitAtPlayhead"))
        splitButton.performScrollTo()
        rule.waitForIdle()
        splitButton.assertIsDisplayed().assertIsEnabled().performClick()
        waitFor("split at playhead") { core.sound.value.run { ready && clips.size == 2 } }
        rule.shot("sound-two-clips")
        core.run("undo")
        waitFor("undo restores the original audio clip") {
            core.editor.value.redo && core.sound.value.run { ready && clips.singleOrNull()?.duration == .75 }
        }
        core.run("redo")
        waitFor("redo restores both audio clips") {
            !core.editor.value.redo && core.sound.value.run { ready && clips.size == 2 }
        }
        val split = core.sound.value.clips.sortedBy { it.start }
        assertEquals(.5, split.last().start, .001)
        assertEquals(.75, split.sumOf { it.duration }, .001)
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        waitFor("close mixer") { !core.sound.value.open && !core.home.value.shown }
        val folder = File(dir, "sound").apply { check(mkdir()) }
        fun export(kind: Int, name: String) {
            val prior = core.share.value.ended
            core.send { shareExport(kind, "recommended", true, folder.absolutePath) }
            waitFor("audio export $name", 150_000) { core.share.value.ended > prior }
            val result = core.share.value
            assertEquals(result.message, 0, result.outcome)
            assertEquals(kind, result.kind)
            val file = File(result.file)
            check(file.parentFile == folder && file.length() > 0)
            file.copyTo(File(dir, name))
            report.put(name, file.length())
        }
        source.delete() // The imported clip must be self-contained, no dependency on its provider.
        export(5, "Music.styk")
        export(0, "Music.mp4")
        // A silent tail can conceal a codec that discards its last AAC packets.
        // Place the second half-second flush against the video's two-second edge.
        core.send { soundWindow(0, 8, 0, 8) }
        waitFor("mixer reopened") { core.sound.value.run { ready && clips.size == 2 } }
        core.mix(core.sound.value, 8, clip = split.last().id, amount = 1.5)
        waitFor("final clip reaches last frame") {
            core.sound.value.run { ready && clips.any { it.id == split.last().id && it.start == 1.5 && it.duration == .5 } }
        }
        core.send { soundWindow(0, 0, 0, 0) }
        waitFor("tail ready") { !core.sound.value.open && core.playhead.value.stageReady }
        export(0, "Tail.mp4")
        assertTrue(project.contentEquals(File(dir, "Walker.styk").readBytes()))
        assertTrue(core.active().unsaved)
        report.put("clips", split.size).put("peaks", clip.peaks.size)
        mark("sound")
    }

    @Test
    fun formats() {
        val core = start()
        open(core, "Walker.styk", 48)
        FormatChecks(rule, core, dir, report).verify()
        mark("formats")
    }

    @Test
    fun media() {
        val core = start()
        open(core, "Walker.styk", 48)
        val folder = File(dir, "media").apply { check(mkdir()) }
        fun export(kind: Int, extension: String, mime: String, stem: String = "Walker"): File {
            val prior = core.share.value.ended
            val existing = core.notices.value.notices.map { it.id }.toSet()
            val started = SystemClock.elapsedRealtime()
            core.send { shareExport(kind, "recommended", false, folder.absolutePath) }
            waitFor("$extension native export", 150_000) {
                val share = core.share.value
                val error = core.notices.value.notices.firstOrNull { it.id !in existing && it.tone >= 3 }
                check(error == null || share.running || share.ended > prior) { "$extension: $error" }
                share.ended > prior
            }
            val result = core.share.value
            assertEquals("$extension: ${result.message}", 0, result.outcome)
            assertEquals(kind, result.kind)
            assertEquals(mime, result.mime)
            val file = File(result.file)
            check(file.parentFile == folder && file.extension == extension && file.length() > 0) { "$extension: $result" }
            report.put("$stem.$extension", JSONObject().put("bytes", file.length()).put("elapsedMs", SystemClock.elapsedRealtime() - started))
            val normalized = File(folder, "$stem.$extension")
            if (file != normalized) check(file.renameTo(normalized))
            return normalized
        }
        ShareBehaviour.openShareSheetWhenReady = false
        try {
            export(1, "gif", "image/gif")
            val pivot = export(3, "piv", "application/octet-stream")
            export(0, "mp4", "video/mp4")
            val source = core.documents.value.active
            core.open(pivot)
            waitFor("Pivot re-import") {
                val docs = core.documents.value
                docs.active != 0L && docs.active != source && !docs.opening &&
                    core.playhead.value.document == docs.active && core.playhead.value.stageReady
            }
            val playhead = core.playhead.value
            assertEquals(960, core.stage.value.canvasWidth)
            assertEquals(540, core.stage.value.canvasHeight)
            assertEquals(48, playhead.total)
            report.put("pivotTicks", playhead.total).put("pivotFps", playhead.fps).put("pivotCards", core.editor.value.frames)
            val secondary = File(dir, "Cadence.styk")
            check(secondary.isFile)
            val imported = core.documents.value.active
            core.open(secondary)
            waitFor("30fps cadence project") {
                val docs = core.documents.value
                docs.active != 0L && docs.active != imported && !docs.opening &&
                    core.playhead.value.document == docs.active && core.playhead.value.stageReady
            }
            assertEquals(320, core.stage.value.canvasWidth)
            assertEquals(180, core.stage.value.canvasHeight)
            assertEquals(144, core.playhead.value.total)
            assertEquals(30.0, core.playhead.value.fps.toDouble(), 0.001)
            export(1, "gif", "image/gif", "Cadence")
            mark("media")
        } finally {
            ShareBehaviour.openShareSheetWhenReady = true
        }
    }

    private fun pixels(core: CoreConnection, label: String) {
        val picture = rule.stagePixels()
        try {
            val width = picture.width
            val height = picture.height
            val words = IntArray(width * height)
            picture.getPixels(words, 0, width, 0, 0, width, height)
            val comparison = core.testing.core.compareWithCpu(words, width, height, File(dir, label).absolutePath)
            report.put(label, JSONObject().put("width", width).put("height", height).put("solid", comparison.solid)
                .put("mean", comparison.mean).put("max", comparison.max).put("passes", comparison.passes))
            assertTrue("$label: $comparison", comparison.passes)
        } finally {
            picture.recycle()
        }
    }

    @Suppress("DEPRECATION")
    @Test
    fun graphics() {
        val core = start()
        core.open(File(dir, "pose-native.json"))
        waitFor("VFX fixture") { core.playhead.value.total == 19 && core.playhead.value.stageReady }
        for (tick in listOf(0, 6, 12, 18, 6)) {
            if (tick == 18) rule.runOnUiThread { rule.activity.onTrimMemory(android.content.ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL) }
            core.seek(tick.toDouble())
            waitFor("VFX frame $tick") { core.playhead.value.stageReady && core.playhead.value.shownTick == tick.toDouble() }
            val label = if (tick == 6 && report.has("vfx6")) "vfx6afterTrim" else "vfx$tick"
            pixels(core, label)
        }
        mark("graphics")
    }

    @Test
    fun stress() {
        val core = start()
        report.put("beforePssKb", Debug.getPss())
        open(core, "Long.styk", 2400)
        report.put("openPssKb", Debug.getPss())
        // Submission to the driver's confirmed rendered-tick signal. This is not touch-to-photon timing.
        val initial = core.testing.core.frameTimings()
        val samples = ArrayList<DoubleArray>()
        val elapsed = List(25) { index ->
            val tick = ((index + 1) * 73).toDouble()
            val sent = SystemClock.elapsedRealtimeNanos()
            core.seek(tick)
            core.testing.await(30_000) { facts -> facts.playhead.stageReady && facts.playhead.shownTick == tick }
            val duration = (SystemClock.elapsedRealtimeNanos() - sent) / 1e6
            samples += core.testing.core.frameTimings()
            duration
        }.sorted()
        val last = samples.last()
        report.put("backend", last[1].toInt()).put("deviceLosses", last[2].toInt())
            .put("submittedFor25Seeks", (last[0] - initial[0]).toLong())
        listOf("windowPost", "frameLatency", "framePrepare", "paint", "plan", "residency", "drawSubmit", "signal").forEachIndexed { index, key ->
            val series = samples.map { it[index + 3] }.filter { it >= 0.0 }.sorted()
            if (series.isNotEmpty()) report.put(key + "MedianMs", series[series.size / 2])
        }
        report.put("seekToReadyMedianMs", elapsed[12]).put("seekToReadyP95Ms", elapsed[23])
        val at = SystemClock.elapsedRealtime()
        repeat(5) { pass ->
            val tick = if (pass % 2 == 0) 2398.0 else 0.0
            repeat(400) { core.seek(((it * 127 + pass * 131) % 2400).toDouble()) }
            core.seek(tick)
            waitFor("last frame after seek burst $pass") {
                val shown = core.playhead.value
                shown.stageReady && shown.tick == tick && shown.shownTick == tick
            }
        }
        report.put("seeks", 2005).put("seekBurstsMs", SystemClock.elapsedRealtime() - at).put("seekPssKb", Debug.getPss())
        val id = core.documents.value.active
        repeat(3) {
            rotate()
            rule.activityRule.scenario.recreate()
            waitFor("render after recreation") { core.playhead.value.stageReady && core.playhead.value.shownTick == 2398.0 }
            waitFor("valid recreated surface") { runCatching { rule.findJoint() != null }.getOrDefault(false) }
            pixels(core, "recreated$it")
            assertEquals(id, core.documents.value.active)
            assertEquals(1200, core.editor.value.frames)
        }
        report.put("recreatedPssKb", Debug.getPss())
        mark("stress")
    }

    @Test
    fun edit() {
        val core = start()
        check(core.recovery.value.copies.isEmpty()) { "Use a fresh disposable emulator, not a profile with recovery files" }
        val source = File(dir, "Walker.styk")
        val before = source.readBytes()
        open(core, source.name, 48)
        core.seek(0.0)
        waitFor("Walker visible at frame zero") {
            core.playhead.value.stageReady && core.playhead.value.shownTick == 0.0 && runCatching { rule.findJoint() != null }.getOrDefault(false)
        }
        pixels(core, "walker")
        val view = rule.stageView()
        report.put("stageWidth", view.width).put("stageHeight", view.height)
        val (pose, displacement) = rule.dragProjectedJoint(core, "Desktop fixture drag")
        waitFor("drag committed") { core.editor.value.undo && core.active().unsaved && core.playhead.value.stageReady }
        assertTrue("The actual drag must present a frame", pose.frames > 0)
        metrics("poseWindow", pose)
        rule.onStage {
            val center = Offset(width / 2f, height / 2f)
            down(0, center)
            down(1, center + Offset(width * 0.2f, 0f))
            up(0)
            up(1)
        }
        waitFor("two-finger undo restored the same joint") {
            core.editor.value.redo && (displacement() ?: Double.MAX_VALUE) < 0.1
        }
        core.run("redo")
        waitFor("redo") {
            core.active().unsaved && !core.editor.value.redo && core.playhead.value.stageReady &&
                (displacement() ?: 0.0) > 1.0
        }
        core.run("save")
        waitFor("durable save") { !core.active().unsaved && !core.active().saving }
        assertEquals(source.name, core.active().file)
        check(!source.readBytes().contentEquals(before)) { "Clean badge without a modified file" }
        source.copyTo(File(dir, "Edited.styk"))
        val folder = File(dir, "images").apply { check(mkdir()) }
        val prior = core.share.value.ended
        ShareBehaviour.openShareSheetWhenReady = false
        try {
            core.send { shareExport(2, "recommended", false, folder.absolutePath) }
            waitFor("PNG sequence", 150_000) { core.share.value.ended > prior }
            assertEquals(core.share.value.message, 0, core.share.value.outcome)
        } finally {
            ShareBehaviour.openShareSheetWhenReady = true
        }
        val images = folder.listFiles().orEmpty().filter { it.extension == "png" }.sortedBy { it.name }
        assertEquals(48, images.size)
        images.forEachIndexed { index, image ->
            check(image.name.endsWith("-" + (index + 1).toString().padStart(5, '0') + ".png"))
            check(image.renameTo(File(folder, index.toString().padStart(4, '0') + ".png")))
        }
        report.put("images", images.size)
        core.run("add-frame")
        waitFor("distinct unsaved frame") { core.playhead.value.total == 49 && core.active().unsaved }
        report.put("dirtyTicks", core.playhead.value.total).put("dirtyCards", core.editor.value.frames)
        val stopped = SystemClock.elapsedRealtime()
        rule.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
        stoppedWait("background recovery file") {
            File(files, "styk").walkTopDown().any { it.isFile && it.name.startsWith("recovery") && it.extension == "styk" && it.length() > 0 }
        }
        report.put("stopToFileMs", SystemClock.elapsedRealtime() - stopped)
        mark("stopped")
        // A normal instrumentation shutdown is *not* a process death test. The host stops this live PID.
        stoppedWait("host must force-stop this process", 60_000) { false }
    }

    @Test
    fun recover() {
        val core = start()
        val previous = JSONObject(File(dir, "stopped.json").readText())
        check(previous.getInt("pid") != Process.myPid())
        waitFor("recovery offered") { core.recovery.value.copies.isNotEmpty() && !core.recovery.value.busy }
        val copy = core.recovery.value.copies.single()
        core.send { recoveryAnswer(1, "") }
        waitFor("restored unsaved work") {
            core.documents.value.active != 0L && core.playhead.value.total == previous.getInt("dirtyTicks") && core.playhead.value.stageReady && core.active().unsaved
        }
        assertEquals(previous.getInt("dirtyTicks"), core.playhead.value.total)
        check(File(dir, "Walker.styk").readBytes().contentEquals(File(dir, "Edited.styk").readBytes())) { "Recovery overwrote the last saved file" }
        report.put("restoredFrames", core.editor.value.frames).put("restoredTicks", core.playhead.value.total).put("recoveryBytes", copy.size)
        mark("recovered")
    }
}
