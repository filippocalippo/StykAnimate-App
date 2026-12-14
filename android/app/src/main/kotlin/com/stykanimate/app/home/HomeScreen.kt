package com.stykanimate.app.home

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykSpace
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.lifted
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.tools.ALL_TOOLS
import com.stykanimate.engine.generated.Home
import com.stykanimate.engine.generated.HomeCard
import com.stykanimate.engine.generated.openProject
import com.stykanimate.engine.generated.homeWindow
import com.stykanimate.engine.generated.refreshHome
import com.stykanimate.engine.generated.homeShow
import com.stykanimate.engine.generated.homeZone
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.util.TimeZone

/** A sample project Home offers (the app's bundled assets): opened from a copy in the app's own storage. */
data class Sample(val asset: String, val nameKey: String, val detailKey: String, val preview: Int? = null)

/** Keep the original practice scene available by its established name and file. */
const val SAMPLE_ASSET = "samples/sample.json"

/** Start with a finished, editable animation, then offer the simpler practice scene. */
val SAMPLES = listOf(
    Sample("lessons/Sprint.json", "native.phone.sprintName", "native.phone.sprintDetail", com.stykanimate.app.R.drawable.sample_sprint),
    Sample(SAMPLE_ASSET, "native.phone.sampleName", "native.phone.sampleDetail"),
)

/**
 * Copies a sample into the app's own storage (once) and opens it there: the core opens files by their path. Off the main
 * thread: it reads and writes a file.
 */
suspend fun openSample(context: Context, core: CoreConnection, asset: String = SAMPLE_ASSET) {
    val file = withContext(Dispatchers.IO) {
        SampleFiles.materialize(File(context.filesDir, asset)) { context.assets.open(asset) }
    }
    core.open(file)
}

/** A project card being moved by a finger (held, then dragged): where the finger is, in the root's pixels. */
data class Moving(val project: HomeCard, val at: Offset)

/**
 * Home's presentation state: the search as typed, a card being moved and where it may land, a message of Home's own.
 * Nothing here is about a document: the list, its order and its folders are the core's (`home` facts).
 */
@Stable
class HomeState {
    var query by mutableStateOf("")
    var openingSample by mutableStateOf(false)
    var moving by mutableStateOf<Moving?>(null)

    /** Where a moved card may land, by what it does there ("folder:NAME", "pinned", "none"), in the root's pixels. */
    val targets = mutableStateMapOf<String, Rect>()

    /** A message of Home's own (a project taken off the list), shown like the core's notices. */
    var message by mutableStateOf<String?>(null)

    /** The drop target under [at], if any. */
    fun targetAt(at: Offset): String? = targets.entries.firstOrNull { it.value.contains(at) }?.key
}

val LocalHomeState = staticCompositionLocalOf { HomeState() }

/**
 * Home (the mockup's `.home`, round 3): the brand and Settings; the recovery offer when an earlier run left unsaved work;
 * Continue (the project in front, or the last one opened); New animation on Start's canvases and Open a file; the projects
 * as the person arranged them (search, folders, pinned, order) with each card's menu on a hold and a hold-and-drag that
 * files it; the samples; All tools. Everything it lists and every rule of the list is the core's (`home` facts).
 */
@Composable
fun HomeScreen(prepare: (Overlays.(CoreConnection) -> Unit)? = null) {
    val core = LocalCore.current
    // [prepare] opens a menu or a sheet before the first frame: the screenshot tests' way to show one.
    val overlays = remember { Overlays().also { overlays -> prepare?.invoke(overlays, core) } }
    val state = remember { HomeState().also { it.query = core.home.value.query } }
    LaunchedEffect(core) {
        val zone = TimeZone.getDefault().getOffset(System.currentTimeMillis()) / 60_000
        core.send {
            homeZone(zone)
            // The whole list: Home lists at most 200 projects, and only while it shows.
            homeWindow(0, MAX_CARDS)
            refreshHome()
        }
    }
    // Back closes Home's menu or sheet; with none open the system takes Back (Home is the app's root).
    if (LocalOnBackPressedDispatcherOwner.current != null) BackHandler(enabled = overlays.open.isNotEmpty()) { overlays.back() }
    CompositionLocalProvider(LocalOverlays provides overlays, LocalHomeState provides state) {
        Box(Modifier.fillMaxSize().background(StykTheme.colors.field)) {
            HomePage()
            HomeOverlayLayer()
        }
    }
}

@Composable
private fun HomePage() {
    val core = LocalCore.current
    val home = core.home.value
    val direction = LocalLayoutDirection.current
    BoxWithConstraints(Modifier.fillMaxSize()) {
        // A phone upright lists its projects as rows of one card; wider windows lay them out as a grid of cards.
        val wide = maxWidth >= 600.dp
        val columns = if (!wide) 1 else ((maxWidth - 48.dp) / 280.dp).toInt().coerceIn(2, 4)
        val insets = WindowInsets.safeDrawing.asPaddingValues()
        val side = ((maxWidth - 1120.dp) / 2).coerceAtLeast(StykSpace.gutter)
        val listed = home.projects
        val samples = home.query.isEmpty() && home.scope == 0
        LazyVerticalGrid(
            columns = GridCells.Fixed(columns),
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = side + insets.calculateStartPadding(direction),
                end = side + insets.calculateEndPadding(direction),
                top = insets.calculateTopPadding(),
                bottom = insets.calculateBottomPadding() + 32.dp,
            ),
            horizontalArrangement = Arrangement.spacedBy(if (wide) 14.dp else 0.dp),
            verticalArrangement = Arrangement.spacedBy(if (wide) 14.dp else 0.dp),
        ) {
            whole("head") { HomeHead() }
            val recovery = core.recovery.value
            if (recovery.title.isNotEmpty()) whole("recovery") { RecoveryCard(recovery) }
            whole("continue") { ContinueCard(home, wide) }
            whole("new-title") { Heading(text("menu.newAnimation")) }
            whole("new") { NewRow(home) }
            whole("projects-title") { ProjectsHeading(home) }
            whole("arrange") { Arrange(home) }
            // What an empty list says is the core's (no projects yet, an empty folder, nothing matches); on a first run the
            // samples stand in for it.
            if (listed.isEmpty() && home.emptyTitle.isNotEmpty() && !samples) whole("empty") { Quiet(home.emptyTitle, home.emptyText) }
            val count = listed.size + if (samples) SAMPLES.size else 0
            itemsIndexed(listed, key = { _, project -> "project:" + project.id }) { index, project ->
                if (wide) ProjectCard(project) else ProjectRow(project, index == 0, index == count - 1)
            }
            if (samples) itemsIndexed(SAMPLES, key = { _, sample -> "sample:" + sample.asset }) { index, sample ->
                val at = listed.size + index
                SampleProject(sample, wide, at == 0, at == count - 1)
            }
            whole("all-tools") { AllToolsLink() }
        }
    }
}

/** The most cards Home asks for: the project list keeps at most 200. */
const val MAX_CARDS = 200

/**
 * A card's line (`home-view.mjs`'s facts): File not found; else Already open, where it came from, its folder (unless a
 * folder is shown) and when it was opened or, in the order by change, changed. The words are the core's; this only joins
 * them as the desktop's card does.
 */
@Composable
internal fun cardLine(card: HomeCard, home: Home): String {
    if (card.missing) return text("home.project.missing")
    val open = text("home.project.open")
    return listOfNotNull(
        open.takeIf { card.open != 0L },
        card.originLabel.ifEmpty { null },
        card.folder.takeIf { it.isNotEmpty() && home.scope != 2 },
        (if (home.sort == "modified") card.changed.ifEmpty { card.opened } else card.opened).ifEmpty { null },
    ).joinToString(" \u00b7 ")
}

/** An item of the page that spans every column. */
private fun LazyGridScope.whole(key: String, content: @Composable () -> Unit) {
    item(key = key, span = { GridItemSpan(maxLineSpan) }) { content() }
}

/** The brand and Settings (`.home-hero`). */
@Composable
private fun HomeHead() {
    val colors = StykTheme.colors
    val overlays = LocalOverlays.current
    Row(Modifier.fillMaxWidth().height(64.dp), verticalAlignment = Alignment.CenterVertically) {
        StykIcon("person", tint = colors.accentText, size = 26.dp)
        Text(text("app.name"), style = StykType.screenTitle.copy(fontSize = StykType.screenTitle.fontSize * 1.2f), color = colors.text1, modifier = Modifier.padding(start = 8.dp).weight(1f))
        IconButton("settings", text("settings.title"), onClick = { overlays.show(Overlay.Sheet(com.stykanimate.app.settings.SETTINGS_SHEET)) })
    }
}

@Composable
internal fun Heading(label: String, modifier: Modifier = Modifier, trailing: @Composable (() -> Unit)? = null) {
    Row(modifier.fillMaxWidth().padding(start = 2.dp, top = 26.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = StykType.title.copy(fontSize = StykType.title.fontSize * 0.94f), color = StykTheme.colors.text2, modifier = Modifier.weight(1f).semantics { heading() })
        trailing?.invoke()
    }
}

/** A quiet state of the list (reading, empty, nothing matches): its title and a line. */
@Composable
private fun Quiet(title: String, line: String) {
    val colors = StykTheme.colors
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(StykRadius.lg)).background(colors.surface).padding(horizontal = 20.dp, vertical = 22.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(title, style = StykType.title, color = colors.text1)
        if (line.isNotEmpty()) Text(line, style = StykType.body, color = colors.text3)
    }
}

/**
 * Continue (`.continue`): the project in front when one is open (going back to it), else the last one opened (opening it).
 * Nothing to continue on a first run: the lede says what to do instead.
 */
@Composable
private fun ContinueCard(home: Home, wide: Boolean) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    val documents = core.documents.value
    val open = documents.projects.firstOrNull { it.id == documents.active }
    val last = home.projects.firstOrNull { !it.missing && it.open == 0L }
    if (open == null && last == null) {
        Text(text(if ((home.scopes.firstOrNull()?.count ?: 0) == 0) "native.home.ledeFirst" else "native.home.lede"), style = StykType.body, color = colors.text2, modifier = Modifier.padding(start = 2.dp, top = 4.dp, bottom = 4.dp))
        return
    }
    val editor = core.editor.value
    val card = if (open != null) home.projects.firstOrNull { it.open == open.id } else last
    val name = open?.let { it.name.ifEmpty { it.title } } ?: card!!.name
    val meta = if (open != null) {
        listOf(text("native.home.frames", "count" to editor.frames), text("native.home.atFrame", "frame" to editor.frame + 1), text(com.stykanimate.app.shell.saveStatus(open.saving, open.unsaved, open.file))).joinToString(" · ")
    } else cardLine(card!!, home)
    val go = {
        haptics.tick()
        if (open != null) core.send { homeShow(false) } else core.send { openProject(card!!.id) }
    }
    val label = text("native.home.continueName", "name" to name)
    val overlays = LocalOverlays.current
    val words = rememberHomeWords()
    val state = LocalHomeState.current
    val outline = Modifier
        .fillMaxWidth()
        .padding(top = 4.dp)
        .lifted(RoundedCornerShape(StykRadius.xl))
        .clip(RoundedCornerShape(StykRadius.xl))
        .background(colors.surface)
        .holdToMove(label, words.more, onTap = go, onHold = { at -> if (open != null) overlays.continueMenu(at, words, go, card) else if (card != null) overlays.projectMenu(core, card, at, words, state) })
    val details: @Composable (Modifier) -> Unit = { modifier ->
        Row(modifier.padding(start = 20.dp, end = 16.dp, top = 14.dp, bottom = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(text("native.home.continue"), style = StykType.button, color = colors.accentText)
                Text(name, style = StykType.screenTitle, color = colors.text1, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(meta, style = StykType.body, color = colors.text3, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Box(Modifier.size(56.dp).clip(RoundedCornerShape(50)).background(colors.primary), contentAlignment = Alignment.Center) {
                StykIcon("play", tint = colors.onPrimary, size = 26.dp)
            }
        }
    }
    // Upright on a phone the picture leads, full width, as the mockup draws it; a wider window sets it beside the words.
    if (wide) {
        Row(outline.heightIn(max = 260.dp), verticalAlignment = Alignment.CenterVertically) {
            ProjectPicture(card?.picture.orEmpty(), card?.pictureStamp ?: 0L, Modifier.weight(1.1f).aspectRatio(16f / 9f), glyph = "person", glyphSize = 44.dp, radius = 0.dp)
            details(Modifier.weight(1f))
        }
    } else {
        Column(outline) {
            ProjectPicture(card?.picture.orEmpty(), card?.pictureStamp ?: 0L, Modifier.fillMaxWidth().aspectRatio(16f / 9f), glyph = "person", glyphSize = 44.dp, radius = 0.dp)
            details(Modifier.fillMaxWidth())
        }
    }
}

/** The link to every tool of the app at the foot of Home (`.where-link`). */
@Composable
private fun AllToolsLink() {
    val colors = StykTheme.colors
    val overlays = LocalOverlays.current
    val label = text("native.phone.allTools")
    Row(
        Modifier
            .fillMaxWidth()
            .padding(top = 22.dp)
            .heightIn(min = 52.dp)
            .clip(RoundedCornerShape(StykRadius.lg))
            .background(colors.surface)
            .holdToMove(label, label, onTap = { overlays.show(Overlay.Sheet(ALL_TOOLS)) }, onHold = { overlays.show(Overlay.Sheet(ALL_TOOLS)) })
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        StykIcon("search", tint = colors.text2, size = 20.dp)
        Text(label, style = StykType.body.copy(fontWeight = FontWeight(600)), color = colors.text1, modifier = Modifier.weight(1f))
        StykIcon("chevron-right", tint = colors.text3, size = 18.dp)
    }
}

/** The samples' rows: as a project of the list, with the "sample" badge. */
@Composable
private fun SampleProject(sample: Sample, wide: Boolean, first: Boolean, last: Boolean) {
    val core = LocalCore.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = LocalHomeState.current
    val error = text("desktop.main.unableToOpenFile")
    val open = {
        if (!state.openingSample && !core.documents.value.opening) {
            scope.launch {
                state.openingSample = true
                try {
                    openSample(context, core, sample.asset)
                } catch (_: IOException) {
                    state.message = error
                } catch (_: SecurityException) {
                    state.message = error
                } finally {
                    state.openingSample = false
                }
            }
        }
        Unit
    }
    val overlays = LocalOverlays.current
    val words = rememberHomeWords()
    val name = text(sample.nameKey)
    ProjectTile(
        name = name,
        meta = text(sample.detailKey),
        preview = sample.preview,
        badge = text("native.phone.sample"),
        picture = "",
        stamp = 0L,
        missing = false,
        pinned = false,
        wide = wide,
        first = first,
        last = last,
        modifier = Modifier.holdToMove(name, words.more, onTap = open, onHold = { at -> overlays.openMenu(name, at, words, open) }),
    )
}
