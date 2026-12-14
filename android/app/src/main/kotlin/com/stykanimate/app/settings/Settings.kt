package com.stykanimate.app.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.PanelTab
import com.stykanimate.app.design.PanelTabs
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.SwitchRow
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.SettingRow
import com.stykanimate.engine.generated.Settings
import com.stykanimate.engine.generated.hideSettings
import com.stykanimate.engine.generated.resetSetting
import com.stykanimate.engine.generated.setSetting
import com.stykanimate.engine.generated.showSettings
import com.stykanimate.engine.generated.Preferences as Keys
import kotlin.math.roundToInt

const val SETTINGS_SHEET = "settings"

/** Only the values the UI itself applies. The Rust settings page owns every option, its label and its validation. */
@Immutable
data class Preferences(
    val dark: Boolean? = null,
    val leftHand: Boolean = false,
    val haptics: Boolean = true,
    val locale: String = "",
    val scale: Float = 1f,
    val dim: Boolean = false,
)

val LocalPreferences = staticCompositionLocalOf { Preferences() }

internal fun Settings.displayPreferences(): Preferences {
    fun setting(key: String) = applied.firstOrNull { it.key == key }?.value.orEmpty()
    val scale = if (setting("uiScaleMode") == "manual") setting("uiScale").toFloatOrNull() ?: 100f else 100f
    return Preferences(
        dark = when (setting("theme")) { "light" -> false; "dark" -> true; else -> null },
        leftHand = Keys.HAND.of(this) == "left",
        haptics = Keys.HAPTICS.of(this),
        locale = setting("locale").takeUnless { it == "system" }.orEmpty(),
        scale = (scale / 100f).coerceIn(0.75f, 2f),
        dim = Keys.DIM_AT_NIGHT.of(this),
    )
}

/** Auto follows the system. Don't show a second, ineffective "UI scale" slider alongside Automatic. */
internal fun Settings.visibleRows(): List<SettingRow> {
    if (applied.any { it.key == "uiScaleMode" && it.value == "manual" }) return rows
    return rows.filterNot { it.key == "uiScale" }
}

/** Deep links from the command finder specify a section and an optional row; no second settings model. */
fun settingsOverlay(section: String = "", setting: String = "") = Overlay.Sheet(SETTINGS_SHEET, section + ":" + setting)

@Composable
fun SettingsHost() {
    val overlays = LocalOverlays.current
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val open = overlays.open.filterIsInstance<Overlay.Sheet>().lastOrNull { it.key == SETTINGS_SHEET }
    val close = { overlays.dismiss(SETTINGS_SHEET) }
    if (open != null) {
        DisposableEffect(core) { onDispose { core.send { hideSettings() } } }
    }
    StykSheet(
        open != null, text("settings.title"), close, placement = layout.sheetPlacement, veil = true,
        sideWidth = 390.dp, scrollable = false,
    ) {
        if (open == null) return@StykSheet
        val facts = core.settings.value
        val focus = LocalFocusManager.current
        var section by remember(open) { mutableStateOf(open.argument.substringBefore(':').ifBlank { "interface" }) }
        var target by remember(open) { mutableStateOf(open.argument.substringAfter(':', "")) }
        var query by remember(open) { mutableStateOf("") }
        val state = rememberLazyListState()
        LaunchedEffect(section, query) {
            core.send { showSettings(section, query) }
            state.scrollToItem(0)
        }
        val rows = remember(facts) { facts.visibleRows() }
        val destination = if (target == "uiScale" && rows.none { it.key == target }) "uiScaleMode" else target
        val index = if (destination.isBlank()) -1 else rows.indexOfFirst { it.key == destination }
        LaunchedEffect(index) { if (index >= 0) state.scrollToItem(index) }
        val colors = StykTheme.colors
        TextEntry(query, { query = it; target = "" }, text("common.search"), placeholder = text("common.search"),
            icon = "search", maxLength = 100, onDone = { focus.clearFocus() },
            trailing = { if (query.isNotEmpty()) IconButton("close", text("common.clear"), { query = "" }) })
        if (query.isBlank() && facts.sections.isNotEmpty()) {
            PanelTabs(facts.sections.map { PanelTab(it.id, it.icon, it.title) }, facts.section, {
                focus.clearFocus(); target = ""; section = it
            }, Modifier.padding(top = 6.dp))
        }
        val ready = facts.shown && facts.query == query.trim() &&
            (query.isNotBlank() || facts.section == section || facts.sections.none { it.id == section })
        LazyColumn(Modifier.fillMaxWidth(), state = state) {
            if (ready && rows.isEmpty()) item {
                Text(text("common.noResults"), style = StykType.body, color = colors.text2, modifier = Modifier.padding(16.dp))
            }
            if (ready) itemsIndexed(rows, key = { _, row -> row.key }) { index, row ->
                if (index == 0 || rows[index - 1].group != row.group) {
                    Text(row.group.ifBlank { row.sectionTitle }, style = StykType.row, color = colors.accentText,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 10.dp).semantics { heading() })
                }
                Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(if (row.key == destination) colors.accentSoft else Color.Transparent)) {
                    PreferenceRow(row)
                }
            }
        }
    }
}

@Composable
private fun PreferenceRow(row: SettingRow) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val write: (String) -> Unit = { value -> if (value != row.value) core.send { setSetting(row.key, value) } }
    if (row.control == 0) {
        SwitchRow(row.label, row.value == "true", { write(it.toString()) }, detail = row.hint)
        return
    }
    var expanded by remember(row.key) { mutableStateOf(false) }
    val choices = row.options.isNotEmpty()
    val clickable = choices || row.control == 4
    Row(
        Modifier.fillMaxWidth().heightIn(min = 60.dp)
            .then(if (clickable) Modifier.press({ expanded = !expanded }, null, true, row.label) else Modifier)
            .padding(start = 10.dp, end = 2.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(row.label, style = StykType.body, color = colors.text1)
            if (row.hint.isNotBlank()) Text(row.hint, style = StykType.caption, color = colors.text2)
            Text(row.shown, style = StykType.row, color = colors.accentText)
        }
        if (row.control == 4) {
            val value = parseSwatch(row.value)
            if (value != null) Box(Modifier.size(24.dp).background(Color(value), CircleShape))
        }
        if (!row.default) IconButton("reset", text("common.reset") + ": " + row.label, { core.send { resetSetting(row.key) } })
        if (clickable) StykIcon(if (expanded) "chevron-up" else "chevron-down", size = 18.dp)
    }
    when {
        row.control == 2 && row.max > row.min -> SettingSlider(row, write)
        expanded && choices -> {
            for (option in row.options) key(option.value) {
                val on = row.value == option.value
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).clip(RoundedCornerShape(12.dp))
                        .background(if (on) colors.accentSoft else colors.sunken)
                        .press({ write(option.value); expanded = false }, null, true, option.label, Role.RadioButton)
                        .semantics { selected = on }.padding(horizontal = 14.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(option.label, color = if (on) colors.accentText else colors.text1, style = StykType.body, modifier = Modifier.weight(1f))
                    if (on) StykIcon("check", tint = colors.accentText)
                }
            }
        }
        expanded && row.control == 4 -> {
            var hex by remember(row.value) { mutableStateOf(row.value) }
            val valid = parseSwatch(hex) != null
            val commit = { if (valid) { write("#" + hex.removePrefix("#")); expanded = false } }
            TextEntry(hex, { hex = it }, row.label, placeholder = "#RRGGBB", maxLength = 7, onDone = commit,
                trailing = { WordButton(text("common.done"), commit, enabled = valid) })
        }
    }
}

internal fun parseSwatch(input: String): Int? {
    val hex = input.removePrefix("#")
    if (hex.length != 6 || hex.any { it.digitToIntOrNull(16) == null }) return null
    return hex.toInt(16) or 0xff000000.toInt()
}

@Composable
private fun SettingSlider(row: SettingRow, write: (String) -> Unit) {
    val range = row.min.toFloat()..row.max.toFloat()
    var current by remember(row.value) { mutableFloatStateOf((row.value.toFloatOrNull() ?: range.start).coerceIn(range)) }
    val steps = if (row.step > 0) (((row.max - row.min) / row.step).roundToInt() - 1).coerceIn(0, 100) else 0
    Slider(
        value = current, onValueChange = { current = it }, valueRange = range, steps = steps,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 10.dp).semantics { contentDescription = row.label },
        onValueChangeFinished = {
            val snapped = if (row.step > 0) row.min + ((current - row.min) / row.step).roundToInt() * row.step else current.toDouble()
            write(snapped.coerceIn(row.min, row.max).toString())
        },
    )
}
