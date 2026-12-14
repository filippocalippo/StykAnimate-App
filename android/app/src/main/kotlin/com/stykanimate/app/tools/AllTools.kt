package com.stykanimate.app.tools

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.press
import com.stykanimate.app.settings.settingsOverlay
import com.stykanimate.app.shell.LocalDesk
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.timeline.openTimelineTool
import com.stykanimate.engine.generated.Tool
import com.stykanimate.engine.generated.ToolGroup
import com.stykanimate.engine.generated.hideTools
import com.stykanimate.engine.generated.runTool
import com.stykanimate.engine.generated.showTools

const val ALL_TOOLS = "all-tools"

@Composable
fun AllToolsButton() {
    val overlays = LocalOverlays.current
    IconButton("tiles", text("native.phone.allTools"), onClick = { overlays.show(Overlay.Sheet(ALL_TOOLS)) })
}

/** Only delegate a command to the native presentation layer when its entire job is opening an Android surface. */
internal fun destination(id: String): Overlay.Sheet? = when (id) {
    "settings" -> settingsOverlay()
    "panel-toggle-properties", "scene-settings", "segment-values" -> Overlay.Sheet("panels", "properties")
    "panel-toggle-library" -> Overlay.Sheet("panels", "library")
    "panel-toggle-vfx" -> Overlay.Sheet("panels", "effects")
    "panel-toggle-timeline", "timeline-tall" -> Overlay.Sheet("panels", "layers")
    "panel-toggle-structure" -> Overlay.Sheet("panels", "build")
    "export" -> Overlay.Sheet("share")
    else -> null
}

/** Rust owns localized ranking, command availability, recents and the frame numbering convention. No JVM-side search. */
@Composable
fun AllToolsHost() {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val desk = LocalDesk.current
    val open = overlays.isOpen(ALL_TOOLS)
    val close = { overlays.dismiss(ALL_TOOLS) }
    if (open) DisposableEffect(core) { onDispose { core.send { hideTools() } } }
    StykSheet(
        open, text("native.phone.allTools"), close, placement = layout.sheetPlacement, veil = true,
        sideWidth = 398.dp, scrollable = false,
    ) {
        if (!open) return@StykSheet
        val facts = core.tools.value
        val colors = StykTheme.colors
        val focus = LocalFocusManager.current
        var query by remember { mutableStateOf("") }
        var category by remember { mutableStateOf("") }
        val state = rememberLazyListState()
        val search = query.trim()
        LaunchedEffect(search) {
            core.send { showTools(search) }
            state.scrollToItem(0)
        }
        LaunchedEffect(category) { state.scrollToItem(0) }
        val show: (Overlay.Sheet) -> Unit = { target -> focus.clearFocus(); close(); overlays.show(target) }
        val atHome = core.home.value.shown || core.documents.value.active == 0L
        val run: (String) -> Unit = { id ->
            val route = destination(id)
            when {
                route != null && (!atHome || id == "settings") -> show(route)
                id == "layout-focus" && !atHome -> { close(); desk.focused = true }
                else -> {
                    focus.clearFocus()
                    close()
                    if (atHome || !openTimelineTool(core, overlays, id)) core.send { runTool(id) }
                }
            }
        }
        TextEntry(
            query, { query = it; category = "" }, text("common.search"), placeholder = text("overlays.palette.placeholder"),
            icon = "search", maxLength = 100, imeAction = ImeAction.Search, onDone = { focus.clearFocus() },
            trailing = { if (query.isNotBlank()) IconButton("close", text("common.clear"), { query = "" }) },
        )
        val ready = facts.shown && facts.query == search
        if (!ready) {
            Text(text("common.loading"), style = StykType.caption, color = colors.text2, modifier = Modifier.padding(12.dp))
            return@StykSheet
        }
        val groups = facts.groups
        if (search.isEmpty() && groups.isNotEmpty()) {
            Categories(groups, category) { category = it }
        }
        LazyColumn(Modifier.fillMaxWidth(), state = state) {
            if (search.isNotEmpty()) {
                if (facts.results.isEmpty()) item {
                    Text(text("common.noResults"), style = StykType.body, color = colors.text2, modifier = Modifier.padding(16.dp))
                }
                items(facts.results) { result ->
                    when (result.kind) {
                        0 -> result.tool.firstOrNull()?.let { CommandTile(it, atHome, run) }
                        1 -> ToolLine("settings", result.label, result.detail) {
                            show(settingsOverlay(result.section, result.setting))
                        }
                        2 -> if (result.frame > 0) ToolLine("frame", result.label) {
                            focus.clearFocus()
                            close()
                            core.seek((result.frame - 1).toDouble())
                        }
                    }
                }
            } else {
                // The core already sends a recent group, in true usage order. Never synthesise a duplicate.
                for (group in groups) {
                    if (category.isNotEmpty() && category != group.id) continue
                    // Unavailable desktop actions are discoverable from their group or a search, not in the primary list.
                    if (category.isEmpty() && group.id == "absent") continue
                    val entries = group.tools.filterNot { it.id == "layout-focus" && !atHome }
                    if (entries.isEmpty()) continue
                    item { CategoryTitle(group.title) }
                    items(entries) { CommandTile(it, atHome, run) }
                }
            }
        }
    }
}

@Composable
private fun Categories(groups: List<ToolGroup>, current: String, onSelect: (String) -> Unit) {
    val colors = StykTheme.colors
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 5.dp), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        val sections = listOf("" to text("native.phone.allTools")) + groups.map { it.id to it.title }
        for ((id, title) in sections) {
            val active = current == id
            Box(
                Modifier.heightIn(min = 48.dp).clip(RoundedCornerShape(18.dp))
                    .background(if (active) colors.accentSoft else colors.raised)
                    .press({ onSelect(id) }, null, true, title, Role.Tab).semantics { selected = active }
                    .padding(horizontal = 13.dp), contentAlignment = Alignment.Center,
            ) { Text(title, style = StykType.button, color = if (active) colors.accentText else colors.text2) }
        }
    }
}

@Composable
private fun CategoryTitle(name: String) {
    Text(name, style = StykType.row, color = StykTheme.colors.accentText,
        modifier = Modifier.padding(start = 9.dp, top = 14.dp, bottom = 5.dp).semantics { heading() })
}

@Composable
private fun CommandTile(tool: Tool, atHome: Boolean, run: (String) -> Unit) {
    val core = LocalCore.current
    val available = tool.enabled || tool.id == "settings" || (!atHome && tool.id == "layout-focus")
    val detail = when {
        !available -> tool.reason
        tool.id == "undo" || tool.id == "redo" || tool.id == "play" -> tool.how
        else -> ""
    }
    ToolLine(tool.icon.ifEmpty { "tiles" }, tool.label, detail, available, tool.checked, core.command(tool.id).danger) { run(tool.id) }
}

@Composable
private fun ToolLine(
    icon: String, label: String, detail: String = "", enabled: Boolean = true, checked: Int = 0, danger: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = StykTheme.colors
    val tint = when {
        !enabled -> colors.text3
        danger -> colors.danger
        checked == 2 -> colors.accentText
        else -> colors.text1
    }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 55.dp).clip(RoundedCornerShape(14.dp))
            .press(onClick, null, enabled, label, if (checked == 0) Role.Button else Role.Switch)
            .semantics { if (checked != 0) toggleableState = ToggleableState(checked == 2) }
            .padding(vertical = 5.dp, horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(Modifier.size(36.dp).background(if (checked == 2) colors.accentSoft else colors.sunken, CircleShape), contentAlignment = Alignment.Center) {
            StykIcon(icon, tint = tint, size = 20.dp)
        }
        Column(Modifier.weight(1f)) {
            Text(label, style = StykType.body, color = tint)
            if (detail.isNotBlank()) Text(detail, style = StykType.caption, color = colors.text2)
        }
        if (checked == 2) StykIcon("check", tint = colors.accentText, size = 21.dp)
    }
}
