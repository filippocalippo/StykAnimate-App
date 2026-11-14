package com.stykanimate.app.export

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalInspectionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.CommandIconButton
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.Segmented
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.SwitchRow
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.AndroidExportShare
import com.stykanimate.engine.ExportService
import com.stykanimate.engine.MediaStoreGallery
import com.stykanimate.engine.generated.Share
import com.stykanimate.engine.generated.shareExport
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

/** The overlay key of the Share sheet; its argument is the way chosen when a held Share's menu opened it. */
const val SHARE = "share"

/**
 * The ways Share offers (`.share-fmts`), in the mockup's order. [kind] is what the core exports for it today (the `share`
 * part's `ShareExport` kind), or -1 while the core has no export of it yet: until the export's own model (feature agent
 * F7's, block 13) says what each type can do on this device, Share offers a video, a GIF and a Pivot file, and the rest say
 * so. [shortKey] names it on the button ("Share MP4"); [gallery] is whether the file it makes can go to the gallery as
 * well as to another app.
 */
enum class ShareWay(val id: String, val icon: String, val nameKey: String, val detailKey: String, val shortKey: String, val kind: Int, val gallery: Boolean) {
    VIDEO("mp4", "export-youtube", "native.share.video", "native.share.videoDetail", "native.share.videoDetail", 0, true),
    GIF("gif", "export-gif", "native.share.gif", "native.share.gifDetail", "native.share.gif", 1, true),
    FRAME("png", "image", "native.share.frame", "native.share.frameDetail", "native.share.frameDetail", -1, true),
    FRAMES("frames", "tiles", "native.share.frames", "native.share.framesDetail", "native.share.frames", -1, false),
    PROJECT("styk", "file", "native.share.project", "native.share.projectDetail", "native.share.projectDetail", -1, false),
    PIVOT("piv", "export", "native.share.pivot", "native.share.pivotDetail", "native.share.pivotDetail", 3, false),
    FIGURE("stk", "person", "native.share.figure", "native.share.figureDetail", "native.share.figureDetail", -1, false);

    val ready: Boolean get() = kind >= 0

    companion object {
        fun of(id: String): ShareWay = entries.firstOrNull { it.id == id } ?: VIDEO
    }
}

/** Whether a finished export opens the share sheet by itself (the device tests turn it off: they touch no other app). */
object ShareBehaviour {
    @Volatile
    var openShareSheetWhenReady: Boolean = true
}

/** Where Share's exports go: the app's `exports` folder, which the app's share provider serves to the app chosen. */
private fun exportsFolder(context: Context): File = File(context.filesDir, "exports")

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

/**
 * Share in the top bar (`.share`): a tap opens the Share sheet; held, it offers the ways straight away (the mockup's
 * "hold Share for the formats"), each opening the sheet with it chosen.
 */
@Composable
fun ShareButton(words: Boolean = false) {
    val overlays = LocalOverlays.current
    val label = text("native.phone.share")
    var anchor by remember { mutableStateOf(Offset.Zero) }
    val names = ShareWay.entries.map { it to text(it.nameKey) }
    val hold = {
        overlays.show(Overlay.Menu("share-ways", anchor, names.map { (way, name) -> MenuItem.Action(name, way.icon, { overlays.show(Overlay.Sheet(SHARE, way.id)) }) }, label))
    }
    Box(Modifier.onGloballyPositioned { anchor = it.boundsInRoot().center }) {
        if (words) WordButton(label, onClick = { overlays.show(Overlay.Sheet(SHARE)) }, icon = "export", ink = true)
        else IconButton("export", label, onClick = { overlays.show(Overlay.Sheet(SHARE)) }, onLongClick = hold)
    }
}

/**
 * The Share sheet (the mockup's Share screen, as a sheet so the animation stays in view above it and plays there: its Play
 * button plays the stage behind). The ways, their few choices, the summary, then the export: progress with time left and
 * Cancel (a long export keeps going with the app in the background, through the export service's notification), and the
 * finished file to send to another app (the share sheet opens by itself) or save to the gallery.
 */
@Composable
fun ShareHost() {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val open = overlays.open.lastOrNull { it is Overlay.Sheet && it.key == SHARE } as Overlay.Sheet?
    val share = core.share.value
    ExportServiceWhileRunning(share)
    StykSheet(
        visible = open != null,
        title = text("native.phone.share"),
        onDismiss = { overlays.dismiss(SHARE) },
        placement = layout.sheetPlacement,
        actions = { CommandIconButton("play") },
    ) {
        ShareBody(open?.argument.orEmpty(), share)
    }
}

/** The sheet's content: the ways, their choices, the summary and the export's state (`Share` facts). */
@Composable
fun ShareBody(asked: String, share: Share) {
    val core = LocalCore.current
    val context = LocalContext.current
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    var chosen by rememberSaveable { mutableStateOf(ShareWay.VIDEO.id) }
    LaunchedEffect(asked) { if (asked.isNotEmpty()) chosen = asked }
    var quality by rememberSaveable { mutableStateOf("recommended") }
    var sound by rememberSaveable { mutableStateOf(true) }
    // The ending this sheet asked for: the `ended` count when it started (an ending before it is not this sheet's).
    var started by remember { mutableIntStateOf(-1) }
    val way = ShareWay.of(chosen)
    val documents = core.documents.value
    val project = documents.projects.firstOrNull { it.id == documents.active }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        WayGrid(way) { picked -> haptics.tick(); chosen = picked.id }
        Options(way, quality, { quality = it }, sound, { sound = it })
        Summary(way)
        val ours = started >= 0
        val mine = ours && share.ended > started
        when {
            share.running -> Progress(share, onCancel = { core.jobs.value.jobs.firstOrNull { it.kind == 2 }?.let { core.cancelJob(it.id) } })
            mine && share.outcome == 0 -> Ready(share, way)
            mine && share.outcome == 2 -> Text(share.message, style = StykType.body, color = StykTheme.colors.danger)
            else -> {}
        }
        if (!share.running) {
            val go = {
                haptics.confirm()
                started = share.ended
                scope.launch {
                    val folder = withContext(Dispatchers.IO) { exportsFolder(context).apply { mkdirs() }.path }
                    core.send { shareExport(way.kind, quality, sound, folder) }
                }
                Unit
            }
            WordButton(
                if (way.ready) text("native.share.go", "way" to text(way.shortKey)) else text("native.notYet"),
                onClick = go,
                modifier = Modifier.fillMaxWidth(),
                icon = "export",
                ink = true,
                enabled = way.ready && project != null,
                height = 56.dp,
            )
        }
    }
    // The file this sheet made goes to the share sheet by itself, once (Save to the gallery stays offered).
    val ready = started >= 0 && share.ended > started && share.outcome == 0 && share.file.isNotEmpty()
    LaunchedEffect(ready, share.ended) {
        if (ready && ShareBehaviour.openShareSheetWhenReady) context.activity()?.let { activity -> runCatching { AndroidExportShare(activity).share(activity, File(share.file), share.mime, share.name) } }
    }
}

/** The ways as cards of two columns (`.share-fmts`): each its glyph, name and what it makes; one chosen. */
@Composable
private fun WayGrid(chosen: ShareWay, onPick: (ShareWay) -> Unit) {
    val ways = ShareWay.entries
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        for (pair in ways.chunked(2)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (way in pair) WayCard(way, way == chosen, Modifier.weight(1f)) { onPick(way) }
                if (pair.size == 1) Box(Modifier.weight(1f))
            }
        }
    }
}

@Composable
private fun WayCard(way: ShareWay, chosen: Boolean, modifier: Modifier, onPick: () -> Unit) {
    val colors = StykTheme.colors
    val name = text(way.nameKey)
    val detail = if (way.ready) text(way.detailKey) else text("native.notYet")
    Row(
        modifier
            .heightIn(min = 56.dp)
            .clip(RoundedCornerShape(StykRadius.lg))
            .background(if (chosen) colors.accentSoft else colors.surface)
            .border(if (chosen) 2.dp else 1.dp, if (chosen) colors.accentLine else colors.line1, RoundedCornerShape(StykRadius.lg))
            .press(onPick, null, true, name, Role.RadioButton)
            .semantics { selected = chosen; stateDescription = detail }
            .padding(horizontal = 12.dp, vertical = 7.dp)
            .alpha(if (way.ready) 1f else 0.5f),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        StykIcon(way.icon, tint = if (chosen) colors.accentText else colors.text2)
        Column(Modifier.weight(1f)) {
            Text(name, style = StykType.title.copy(fontSize = StykType.body.fontSize), color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, style = StykType.caption, color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A way's few choices: a video's quality and sound; a Pivot file's note on what it cannot carry. */
@Composable
private fun Options(way: ShareWay, quality: String, onQuality: (String) -> Unit, sound: Boolean, onSound: (Boolean) -> Unit) {
    when (way) {
        ShareWay.VIDEO -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Segmented(text("native.share.quality"), listOf("small" to text("native.share.small"), "recommended" to text("native.share.great"), "high" to text("native.share.best")), quality, onQuality)
            SwitchRow(text("native.share.sound"), sound, onSound, icon = "music")
        }
        ShareWay.PIVOT -> Text(text("native.share.pivotNote"), style = StykType.caption, color = StykTheme.colors.text3)
        else -> {}
    }
}

/** The summary line (`.share-sum`): the size it makes and how long it plays, from the stage's and the playhead's facts. */
@Composable
private fun Summary(way: ShareWay) {
    val core = LocalCore.current
    val stage = core.stage.value
    val playhead = core.playhead.value
    val seconds = if (playhead.fps > 0) playhead.total / playhead.fps else 0.0
    val line = when (way) {
        ShareWay.PIVOT, ShareWay.PROJECT -> text("native.share.summaryFrames", "frames" to core.editor.value.frames, "seconds" to Math.round(seconds * 10) / 10.0)
        else -> text("native.share.summary", "width" to stage.canvasWidth, "height" to stage.canvasHeight, "seconds" to Math.round(seconds * 10) / 10.0)
    }
    Text(line, style = StykType.body, color = StykTheme.colors.text3, modifier = Modifier.fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
}

/** An export running: how far, how long it should still take, and Cancel. */
@Composable
fun Progress(share: Share, onCancel: () -> Unit) {
    val colors = StykTheme.colors
    val percent = (share.progress * 100).toInt().coerceIn(0, 100)
    val left = share.left / 1000
    val words = when {
        left <= 0 -> text("native.share.percent", "percent" to percent)
        left < 60 -> text("native.share.leftSeconds", "percent" to percent, "count" to left)
        else -> text("native.share.leftMinutes", "percent" to percent, "count" to (left + 30) / 60)
    }
    Column(Modifier.fillMaxWidth().semantics { contentDescription = words }, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.fillMaxWidth().heightIn(min = 8.dp).clip(RoundedCornerShape(50)).background(colors.well)) {
            Box(Modifier.fillMaxWidth(share.progress.coerceIn(0.02f, 1f)).heightIn(min = 8.dp).fillMaxHeight().clip(RoundedCornerShape(50)).background(colors.accent))
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(words, style = StykType.body, color = colors.text2, modifier = Modifier.weight(1f))
            WordButton(text("common.cancel"), onClick = onCancel, icon = "close")
        }
    }
}

/** The file made: its name, Share it again, and Save to the gallery for a picture or a video. */
@Composable
fun Ready(share: Share, way: ShareWay) {
    val colors = StykTheme.colors
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var saved by remember(share.ended) { mutableStateOf<String?>(null) }
    val savedWords = text("native.share.saved")
    val failedWords = text("native.share.galleryFailed")
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(StykRadius.lg)).background(colors.surface).padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            StykIcon("check-circle", tint = colors.success)
            Text(text("native.share.ready", "name" to share.name), style = StykType.body, color = colors.text1, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            WordButton(text("native.phone.share"), onClick = {
                context.activity()?.let { activity -> runCatching { AndroidExportShare(activity).share(activity, File(share.file), share.mime, share.name) } }
            }, icon = "export")
            if (way.gallery && share.kind != 3) WordButton(text("native.share.gallery"), onClick = {
                scope.launch {
                    val ok = withContext(Dispatchers.IO) { runCatching { MediaStoreGallery(context).save(File(share.file), share.mime, share.name) }.isSuccess }
                    saved = if (ok) savedWords else failedWords
                }
            }, icon = "image")
        }
        saved?.let { Text(it, style = StykType.caption, color = colors.text3) }
    }
}

/**
 * While an export runs, the export service holds the app in the foreground with a notification (its progress and Cancel),
 * so a long export finishes with the person in another app. Started only while the app is in front (Android refuses it
 * otherwise, and the export runs on regardless), stopped when the export ends.
 */
@Composable
private fun ExportServiceWhileRunning(share: Share) {
    if (LocalInspectionMode.current) return
    val core = LocalCore.current
    val context = LocalContext.current
    val title = text("native.share.notification")
    val cancel = text("common.cancel")
    val channel = text("native.share.channel")
    LaunchedEffect(share.running) {
        if (share.running) {
            ExportService.onCancel = { core.jobs.value.jobs.firstOrNull { it.kind == 2 }?.let { core.cancelJob(it.id) } }
            ExportService.start(context, ExportService.Notice(channel, title, cancel))
        } else if (ExportService.running) {
            ExportService.stop(context)
        }
    }
    // The notification follows in steps of 2 %: never once per frame.
    val step = (share.progress * 50).toInt()
    LaunchedEffect(step, share.running) { if (share.running) ExportService.progress(context, share.progress) }
}
