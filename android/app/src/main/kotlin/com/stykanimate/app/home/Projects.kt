package com.stykanimate.app.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.lifted
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.engine.generated.Home
import com.stykanimate.engine.generated.HomeCard
import com.stykanimate.engine.generated.askFolder
import com.stykanimate.engine.generated.fileProject
import com.stykanimate.engine.generated.homeView
import com.stykanimate.engine.generated.openProject
import com.stykanimate.engine.generated.pinProject

/** "Projects", with the order the list is in (`home.projects.sortBy`): tap it for the three orders. */
@Composable
internal fun ProjectsHeading(home: Home) {
    val overlays = LocalOverlays.current
    val words = rememberHomeWords()
    val core = LocalCore.current
    var anchor = Offset.Zero
    Heading(
        text("home.projects.title"),
        trailing = {
            if ((home.scopes.firstOrNull()?.count ?: 0) > 0) {
                Box(Modifier.onGloballyPositioned { anchor = it.boundsInRoot().center }) {
                    IconButton("sort", text("home.projects.sortBy", "order" to words.sorts[sortIndex(home.sort)]), onClick = { overlays.sortMenu(core, home, anchor, words) }, onLongClick = { overlays.sortMenu(core, home, anchor, words) })
                }
            }
        },
    )
}

/**
 * The search and the scopes (`.home-tools`): every word of the search must be in a project's name or folder (the core's
 * rule); the scopes are All projects, Pinned when some are, each folder with its count, and New folder. A folder's chip
 * held answers with its menu (rename, delete). Hidden while nothing is listed.
 */
@Composable
internal fun Arrange(home: Home) {
    val core = LocalCore.current
    val state = LocalHomeState.current
    val overlays = LocalOverlays.current
    val words = rememberHomeWords()
    if ((home.scopes.firstOrNull()?.count ?: 0) == 0) return
    val arrange = { query: String, scope: Int, folder: String -> core.send { homeView(scope, folder, query) } }
    Column(Modifier.fillMaxWidth().padding(bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        TextEntry(
            value = state.query,
            onValueChange = { typed -> state.query = typed; arrange(typed, home.scope, home.folder) },
            label = text("home.projects.search"),
            placeholder = text("home.projects.search"),
            icon = "search",
            maxLength = 200,
            trailing = if (state.query.isEmpty()) null else ({ IconButton("close", text("common.close"), onClick = { state.query = ""; arrange("", home.scope, home.folder) }) }),
        )
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            // The core's scopes: every project, the pinned ones when any are, each folder, with their counts.
            for (scope in home.scopes) {
                val chosen = scope.scope == home.scope && (scope.scope != 2 || scope.folder == home.folder)
                val icon = when (scope.scope) {
                    1 -> "pin"
                    2 -> "folder"
                    else -> null
                }
                ScopeChip(scope.title, scope.count, chosen, icon = icon, onTap = { arrange(state.query, scope.scope, scope.folder) }, onHold = if (scope.scope == 2) ({ at -> overlays.folderMenu(core, scope.folder, at, words) }) else null)
            }
            ScopeChip(text("home.scope.newFolder"), -1, false, icon = "folder-plus", onTap = { core.send { askFolder(0, "") } })
        }
    }
}

/** The place of a `homeSort` word among the three orders. */
internal fun sortIndex(sort: String): Int = when (sort) {
    "name" -> 1
    "modified" -> 2
    else -> 0
}

/** One scope (`.chip`): its words, how many it holds, chosen or not; a folder's answers a hold with its menu. */
@Composable
private fun ScopeChip(label: String, count: Int, chosen: Boolean, onTap: () -> Unit, icon: String? = null, onHold: ((Offset) -> Unit)? = null) {
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    Row(
        Modifier
            .heightIn(min = 44.dp)
            .clip(RoundedCornerShape(50))
            .background(if (chosen) colors.primary else colors.surface)
            .border(1.dp, if (chosen) colors.primary else colors.line1, RoundedCornerShape(50))
            .holdToMove(label, label, onTap = { haptics.tick(); onTap() }, onHold = { at -> onHold?.invoke(at) ?: onTap() })
            .padding(horizontal = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (icon != null) StykIcon(icon, tint = if (chosen) colors.onPrimary else colors.text2, size = 18.dp)
        Text(label, style = StykType.button, color = if (chosen) colors.onPrimary else colors.text1, maxLines = 1)
        if (count >= 0) Text(count.toString(), style = StykType.caption, color = if (chosen) colors.onPrimary.copy(alpha = 0.7f) else colors.text3)
    }
}

/** A listed project: tap opens it, hold answers with its menu, hold and drag files it (the drop tray shows where). */
@Composable
private fun Modifier.projectGestures(project: HomeCard): Modifier {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val state = LocalHomeState.current
    val haptics = LocalHaptics.current
    val words = rememberHomeWords()
    return holdToMove(
        label = project.name,
        holdLabel = words.more,
        onTap = { haptics.tick(); core.send { openProject(project.id) } },
        onHold = { at -> overlays.projectMenu(core, project, at, words, state) },
        onMoveStart = { at ->
            overlays.clear()
            state.moving = Moving(project, at)
        },
        onMove = { at -> state.moving = Moving(project, at) },
        onMoveEnd = {
            val target = state.moving?.let { state.targetAt(it.at) }
            state.moving = null
            when {
                target == null -> {}
                target == "pinned" -> { haptics.confirm(); core.send { pinProject(project.id, true) } }
                target == "none" -> { haptics.confirm(); core.send { fileProject(project.id, "") } }
                target.startsWith("folder:") -> { haptics.confirm(); core.send { fileProject(project.id, target.removePrefix("folder:")) } }
            }
        },
        onMoveCancel = { state.moving = null },
    )
}

/** A project as a row of the one card a phone upright lists them in (`.proj`). */
@Composable
internal fun ProjectRow(project: HomeCard, first: Boolean, last: Boolean) {
    val home = LocalCore.current.home.value
    ProjectTile(project.name, cardLine(project, home), "", project.picture, project.pictureStamp, project.missing, project.pinned, wide = false, first = first, last = last, modifier = Modifier.projectGestures(project), origin = project.origin)
}

/** A project as a card of the grid wider windows lay out. */
@Composable
internal fun ProjectCard(project: HomeCard) {
    val home = LocalCore.current.home.value
    ProjectTile(project.name, cardLine(project, home), "", project.picture, project.pictureStamp, project.missing, project.pinned, wide = true, first = true, last = true, modifier = Modifier.projectGestures(project), origin = project.origin)
}

/**
 * The look of a project, listed or sample: its picture, name, line and badge, pinned or missing. A row of one card (the
 * corners of the card's top on the [first], of its bottom on the [last]), or a card of its own in a grid ([wide]).
 */
@Composable
internal fun ProjectTile(
    name: String,
    meta: String,
    badge: String,
    picture: String,
    stamp: Long,
    missing: Boolean,
    pinned: Boolean,
    wide: Boolean,
    first: Boolean,
    last: Boolean,
    modifier: Modifier = Modifier,
    origin: String = "styk",
    preview: Int? = null,
) {
    val colors = StykTheme.colors
    val glyph = if (origin == "styk") "person" else "import"
    if (wide) {
        Column(
            Modifier.fillMaxWidth().lifted(RoundedCornerShape(StykRadius.lg)).clip(RoundedCornerShape(StykRadius.lg)).background(colors.surface).then(modifier).alpha(if (missing) 0.7f else 1f),
        ) {
            ProjectPicture(picture, stamp, Modifier.fillMaxWidth().aspectRatio(16f / 9f), glyph = glyph, preview = preview, missing = missing, radius = 0.dp)
            Row(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                ProjectWords(name, meta, badge, missing, wide = true, Modifier.weight(1f))
                if (pinned) Pin()
            }
        }
        return
    }
    val top = if (first) StykRadius.lg else 0.dp
    val bottom = if (last) StykRadius.lg else 0.dp
    val shape = RoundedCornerShape(top, top, bottom, bottom)
    Row(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(colors.surface)
            .then(modifier)
            .padding(start = 10.dp, end = 14.dp, top = if (first) 10.dp else 5.dp, bottom = if (last) 10.dp else 5.dp)
            .heightIn(min = 64.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        ProjectPicture(picture, stamp, Modifier.size(104.dp, 62.dp).border(1.dp, colors.line1, RoundedCornerShape(12.dp)), glyph = glyph, preview = preview, missing = missing)
        ProjectWords(name, meta, badge, missing, wide = false, Modifier.weight(1f).alpha(if (missing) 0.75f else 1f))
        if (pinned) Pin()
    }
}

/** A trailing badge left only a few letters of the sample name at phone width, particularly outside English.
 * Keep sample metadata underneath the name and allow both to wrap. File rows retain their one-line rhythm. */
@Composable
private fun ProjectWords(name: String, meta: String, badge: String, missing: Boolean, wide: Boolean, modifier: Modifier) {
    val colors = StykTheme.colors
    val sample = badge.isNotEmpty()
    Column(modifier) {
        if (sample) {
            Text(badge.replaceFirstChar { it.titlecase() }, style = StykType.caption.copy(fontWeight = FontWeight(600)),
                color = colors.accentText)
        }
        Text(name, style = StykType.title, color = colors.text1,
            maxLines = if (sample) 2 else 1, overflow = TextOverflow.Ellipsis)
        val style = if (wide) StykType.caption else StykType.body.copy(fontSize = StykType.caption.fontSize * 1.08f)
        Text(meta, style = style, color = if (missing) colors.danger else colors.text3,
            maxLines = if (sample) 3 else 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun Pin() {
    StykIcon("pin", tint = StykTheme.colors.accentText, size = 18.dp, contentDescription = text("home.project.pinned"))
}

/** Where a moved card may land: this composable's bounds, under [key], while it is laid out. */
@Composable
internal fun Modifier.dropTarget(key: String): Modifier {
    val state = LocalHomeState.current
    return onGloballyPositioned { state.targets[key] = it.boundsInRoot() }
}

