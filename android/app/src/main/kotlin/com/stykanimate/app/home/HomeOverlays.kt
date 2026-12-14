package com.stykanimate.app.home

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.LocalLanguage
import com.stykanimate.app.core.text
import com.stykanimate.app.design.CommandMenu
import com.stykanimate.app.design.CommandMenuList
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.MessageBand
import com.stykanimate.app.design.MessageTone
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.elevated
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.app.tools.AllToolsHost
import com.stykanimate.engine.StykText
import com.stykanimate.engine.generated.Home
import com.stykanimate.engine.generated.HomeAsk
import com.stykanimate.engine.generated.HomeCard
import com.stykanimate.engine.generated.answerAsk
import com.stykanimate.engine.generated.askFolder
import com.stykanimate.engine.generated.fileProject
import com.stykanimate.engine.generated.openProject
import com.stykanimate.engine.generated.pinProject
import com.stykanimate.engine.generated.removeProject
import com.stykanimate.engine.generated.saveCopyAfterFailure
import com.stykanimate.engine.generated.setSetting

/** The overlay keys of Home's sheets and menus. */
internal const val MOVE = "home-move"
private const val MENU = "home-menu"

/** The order words of the `homeSort` setting, by their place in the sort menu. */
private val SORTS = listOf("recent", "name", "modified")

/**
 * The words Home's menus use, read once per language: menus are built outside composition (in a finger's callback), so
 * their labels are resolved here, from the catalogue, never written in Kotlin.
 */
@Immutable
class HomeWords(private val language: String) {
    private fun t(key: String, vararg args: Pair<String, Any>) = StykText.get(key, language, args.toMap())
    val more = t("native.phone.more")
    val open = t("home.project.openIt")
    val pin = t("home.project.pin")
    val unpin = t("home.project.unpin")
    val moveTo = t("home.project.moveTo")
    val remove = t("home.project.remove")
    val noFolder = t("home.folder.none")
    val newFolder = t("home.scope.newFolder")
    val renameIt = t("home.folder.renameIt")
    val deleteFolder = t("home.folder.delete")
    val sortTitle = t("home.projects.sortTitle")
    val sorts = listOf(t("home.sort.recent"), t("home.sort.name"), t("home.sort.modified"))
    val removed: (String) -> String = { name -> t("home.project.removed", "name" to name) }
}

@Composable
fun rememberHomeWords(): HomeWords {
    val language = LocalLanguage.current
    return remember(language) { HomeWords(language) }
}

/** A project's menu where the finger held it (`.menu`): open, pin, file under a folder, take it off the list. */
internal fun Overlays.projectMenu(core: CoreConnection, project: HomeCard, at: Offset, words: HomeWords, state: HomeState? = null) {
    val items = buildList {
        add(MenuItem.Action(words.open, "arrow-right", { core.send { openProject(project.id) } }))
        add(MenuItem.Action(if (project.pinned) words.unpin else words.pin, "pin", { core.send { pinProject(project.id, !project.pinned) } }))
        add(MenuItem.Action(words.moveTo, "folder", { show(Overlay.Sheet(MOVE, project.id)) }))
        add(MenuItem.Separator)
        add(MenuItem.Action(words.remove, "close", {
            core.send { removeProject(project.id) }
            state?.message = words.removed(project.name)
        }, danger = true))
    }
    show(Overlay.Menu(MENU, at, items, project.name))
}

/**
 * Continue's menu for the project in front: go back to it, the project's own commands (save, save as through the system's
 * picker, rename, close: their words and states the registry's), and, when it is listed, its card's pin and folder.
 */
internal fun Overlays.continueMenu(at: Offset, words: HomeWords, go: () -> Unit, card: HomeCard?) {
    val items = buildList {
        add(MenuItem.Action(words.open, "arrow-right", go))
        add(MenuItem.Command("save"))
        add(MenuItem.Command("save-as"))
        add(MenuItem.Command("rename"))
        if (card != null) add(MenuItem.Action(words.moveTo, "folder", { show(Overlay.Sheet(MOVE, card.id)) }))
        add(MenuItem.Separator)
        add(MenuItem.Command("close-project"))
    }
    show(Overlay.Menu(MENU, at, items, card?.name.orEmpty()))
}

/** A menu whose one line opens what was held (a sample). */
internal fun Overlays.openMenu(title: String, at: Offset, words: HomeWords, open: () -> Unit) {
    show(Overlay.Menu(MENU, at, listOf(MenuItem.Action(words.open, "arrow-right", open)), title))
}

/** The three orders of the list (the `homeSort` setting, kept), pinned projects first in each. */
internal fun Overlays.sortMenu(core: CoreConnection, home: Home, at: Offset, words: HomeWords) {
    val items = words.sorts.mapIndexed { index, label ->
        MenuItem.Action(label, if (index == 1) "sort" else "clock", { core.send { setSetting("homeSort", SORTS[index]) } }, checked = sortIndex(home.sort) == index)
    }
    show(Overlay.Menu(MENU, at, items, words.sortTitle))
}

/** A folder's menu (its chip held): rename it, delete it (its projects stay listed, with no folder); the core asks. */
internal fun Overlays.folderMenu(core: CoreConnection, name: String, at: Offset, words: HomeWords) {
    val items = listOf(
        MenuItem.Action(words.renameIt, "text", { core.send { askFolder(1, name) } }),
        MenuItem.Action(words.deleteFolder, "trash", { core.send { askFolder(2, name) } }, danger = true),
    )
    show(Overlay.Menu(MENU, at, items, name))
}

/**
 * What stands over Home: a menu, Move to folder, the core's ask (a folder's name, a deletion to confirm), All tools, a card
 * being moved with the tray it can be dropped on, and the message (the core's notices first, then Home's own).
 */
@Composable
internal fun HomeOverlayLayer() {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val home = core.home.value
    Box(Modifier.fillMaxSize()) {
        MovingCard(home)
        HomeMessage()
        MoveSheet(home)
        AskSheet(home.ask.firstOrNull())
        AllToolsHost()
        com.stykanimate.app.settings.SettingsHost()
        val menu = overlays.open.lastOrNull { it is Overlay.Menu } as Overlay.Menu?
        CommandMenu(menu != null, menu?.anchor ?: Offset.Zero, menu?.items.orEmpty(), { menu?.let { overlays.dismiss(it.key) } }, menu?.title.orEmpty())
    }
}

/** "Move to folder" (`home.project.moveTo`): No folder, each folder, and a new one; the folder it is in is checked. */
@Composable
private fun MoveSheet(home: Home) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val words = rememberHomeWords()
    val open = overlays.open.lastOrNull { it is Overlay.Sheet && it.key == MOVE } as Overlay.Sheet?
    val project = home.projects.firstOrNull { it.id == open?.argument }
    StykSheet(open != null && project != null, words.moveTo, { overlays.dismiss(MOVE) }, placement = layout.sheetPlacement, veil = true) {
        if (project == null) return@StykSheet
        val lines = buildList {
            add(MenuItem.Action(words.noFolder, "close", { core.send { fileProject(project.id, "") } }, checked = project.folder.isEmpty()))
            for (scope in home.scopes.filter { it.scope == 2 }) add(MenuItem.Action(scope.title, "folder", { core.send { fileProject(project.id, scope.folder) } }, checked = project.folder == scope.folder))
        }
        CommandMenuList(lines) { overlays.dismiss(MOVE) }
        // A new folder: the core asks for its name; this sheet stays, and the folder made is offered here at once.
        WordButton(words.newFolder, onClick = { core.send { askFolder(0, "") } }, modifier = Modifier.fillMaxWidth().padding(top = 8.dp), icon = "folder-plus")
    }
}

/**
 * The core's ask (`HomeAsk`): a name to type (a new folder, a folder renamed), its limit and the refusal the core gave
 * under it, or a deletion to confirm. Accepting answers it; the core closes it once it is accepted.
 */
@Composable
private fun AskSheet(ask: HomeAsk?) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    var typed by remember(ask?.id) { mutableStateOf(ask?.value.orEmpty()) }
    val cancel = { if (ask != null) core.send { answerAsk(ask.id, "", false, true) } }
    StykSheet(ask != null, ask?.title.orEmpty(), cancel, placement = layout.sheetPlacement, veil = true) {
        if (ask == null) return@StykSheet
        val accept = { core.send { answerAsk(ask.id, typed, true, false) } }
        Column(verticalArrangement = Arrangement.spacedBy(14.dp), modifier = Modifier.padding(top = 4.dp)) {
            if (ask.kind == 0) {
                TextEntry(typed, { typed = it }, ask.text, placeholder = ask.text, icon = "folder", maxLength = ask.max.coerceAtLeast(1), onDone = accept, focus = true)
            } else {
                Text(ask.text, style = StykType.body, color = StykTheme.colors.text2)
            }
            if (ask.error.isNotEmpty()) Text(ask.error, style = StykType.caption, color = StykTheme.colors.danger)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
                WordButton(ask.cancel, onClick = cancel)
                WordButton(ask.confirm, onClick = accept, icon = if (ask.danger) "trash" else "check", ink = !ask.danger, enabled = ask.kind != 0 || typed.isNotBlank())
            }
        }
    }
}

/**
 * A card held and dragged (`Moving`): it follows the finger with a label that says where it would go, over a tray of where
 * it can land (Pinned, No folder, each folder) at the bottom of Home. Letting go there files it; anywhere else, nothing.
 */
@Composable
private fun MovingCard(home: Home) {
    val state = LocalHomeState.current
    val colors = StykTheme.colors
    val words = rememberHomeWords()
    val moving = state.moving
    val density = LocalDensity.current
    AnimatedVisibility(moving != null, enter = fadeIn(tween(120)) + slideInVertically(tween(160)) { it / 2 }, exit = fadeOut(tween(120)) + slideOutVertically(tween(140)) { it / 2 }, modifier = Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize()) {
            Row(
                Modifier
                    .align(Alignment.BottomCenter)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(12.dp)
                    .elevated(RoundedCornerShape(26.dp))
                    .clip(RoundedCornerShape(26.dp))
                    .background(colors.raised)
                    .horizontalScroll(rememberScrollState())
                    .padding(8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                DropChip("pinned", "pin", words.pin)
                DropChip("none", "close", words.noFolder)
                for (scope in home.scopes.filter { it.scope == 2 }) DropChip("folder:" + scope.folder, "folder", scope.title)
            }
        }
    }
    if (moving != null) {
        val target = state.targetAt(moving.at)
        val label = when {
            target == null -> text("native.home.dropOnFolder")
            target == "pinned" -> words.pin
            target == "none" -> words.noFolder
            else -> text("native.home.fileUnder", "name" to target.removePrefix("folder:"))
        }
        val offset = with(density) { IntOffset((moving.at.x - 120.dp.toPx()).toInt(), (moving.at.y - 84.dp.toPx()).toInt()) }
        Row(
            Modifier.offset { offset }.widthIn(max = 240.dp).elevated(RoundedCornerShape(18.dp)).clip(RoundedCornerShape(18.dp)).background(colors.label).padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            StykIcon("folder", tint = colors.onLabel, size = 18.dp)
            Column {
                Text(moving.project.name, style = StykType.label, color = colors.onLabel, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(label, style = StykType.caption, color = colors.onLabel.copy(alpha = 0.8f), maxLines = 1)
            }
        }
    }
}

/** A place a moved card can be dropped on, in the tray. */
@Composable
private fun DropChip(key: String, icon: String, label: String) {
    val colors = StykTheme.colors
    val state = LocalHomeState.current
    val over = state.moving?.let { state.targetAt(it.at) } == key
    Row(
        Modifier
            .heightIn(min = 52.dp)
            .dropTarget(key)
            .clip(RoundedCornerShape(50))
            .background(if (over) colors.accent else colors.well)
            .padding(horizontal = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        StykIcon(icon, tint = if (over) colors.onAccent else colors.text2, size = 18.dp)
        Text(label, style = StykType.button, color = if (over) colors.onAccent else colors.text1, maxLines = 1)
    }
}

/** Home's message at its foot: the core's first notice (a file gone, a folder refused), else Home's own. */
@Composable
private fun HomeMessage() {
    val core = LocalCore.current
    val state = LocalHomeState.current
    val notice = core.notices.value.notices.firstOrNull()
    val words = notice?.let { listOf(it.title, it.text).filter(String::isNotEmpty).joinToString(" · ") } ?: state.message
    val tone = when (notice?.tone) {
        1 -> MessageTone.SUCCESS
        2 -> MessageTone.WARNING
        3 -> MessageTone.ERROR
        else -> MessageTone.INFORMATION
    }
    Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).padding(16.dp), contentAlignment = Alignment.BottomCenter) {
        MessageBand(
            words, Modifier.widthIn(max = 560.dp), tone = tone,
            action = if (notice?.saveCopy == true) text("common.saveAs") else null,
            onAction = notice?.takeIf { it.saveCopy }?.let { { core.send { saveCopyAfterFailure(it.id) } } },
            onDismiss = { if (notice != null) core.dismissNotice(notice.id) else state.message = null },
        )
    }
}
