package com.stykanimate.app.panels

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.*

@Composable
internal fun PropertiesPanel() {
    val core = LocalCore.current
    val selection = core.selection.value
    val properties = core.properties.value
    if (selection.pending) {
        Hint(text("common.loading"))
        return
    }
    if (selection.kind == "camera") {
        CameraInspector(selection)
        return
    }
    key(core.timeline.value.document, selection.kind, selection.figure, selection.joint, core.timeline.value.activeLayer) {
        if (properties.path.isNotEmpty()) PanelGroup {
            Hint(text("chrome.scene") + " / " + properties.path.joinToString(" / ") { it.name })
            RegistryRow("movieclip-done")
            RegistryRow("movieclip-cancel")
        }
        if (properties.rename) {
            EditorText(selection.kindLabel.ifBlank { text("common.name") }, selection.name,
                limit = properties.renameLimit.takeIf { it > 0 } ?: Int.MAX_VALUE) { name ->
                core.send { renameTarget(0, ""); renameTarget(2, name) }
            }
        }
        if (properties.scope.isNotBlank()) {
            Hint(properties.scope)
            if (properties.scopeStop.isNotBlank()) RegistryRow(properties.scopeStop)
        }
        for (section in selection.sections) key(section.id) { InspectorSection(section) }
        if (selection.sections.isEmpty()) {
            RegistryRow("add-figure", close = true)
            RegistryRow("background-style")
        }
    }
}

@Composable
internal fun InspectorSection(section: PropertySection) {
    val core = LocalCore.current
    fun toggle() { core.send { toggleSection(section.id) } }
    val expandable = section.title.isNotBlank()
    if (expandable) {
        ActionRow(section.title, icon = if (section.open) "chevron-down" else "chevron-right", onClick = ::toggle)
    }
    section.switch.firstOrNull()?.let { row ->
        SwitchRow(row.label.ifBlank { section.title }, row.on, { on -> core.send { switchSection(section.id, on) } }, enabled = row.enabled)
    }
    if (section.actions.isNotEmpty()) InspectorButtons(section.id, -1, section.actions)
    if (!expandable || section.open) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val pair = maxWidth >= 280.dp && LocalDensity.current.fontScale <= 1.3f
            val lines = remember(section.rows, pair) { inspectorLines(section.rows, pair) }
            Column(Modifier.fillMaxWidth()) {
                lines.forEach { line ->
                    val first = section.rows[line.first]
                    if (first.kind == 16 && core.build.value.active) RigSections(core.build.value)
                    else if (first.kind != 16) key(line.first, first.kind, first.label) {
                        Row(
                            Modifier.fillMaxWidth().padding(start = ((first.depth - 1).coerceIn(0, 3) * 7).dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            line.forEach { index ->
                                Column(Modifier.weight(1f)) { InspectorRow(section.id, index, section.rows[index]) }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun InspectorRow(section: String, index: Int, row: PropertyRow) {
    val core = LocalCore.current
    val enabled = row.enabled && !row.pending
    fun apply(number: Double = Double.NaN, value: String = "", on: Boolean = false) {
        if (!enabled) return
        core.send {
            if (row.kind == 1 || row.kind == 2 || row.kind == 5) editProperty(section, index, 0, Double.NaN, "", false)
            editProperty(section, index, 2, number, value, on)
        }
    }
    when (row.kind) {
        1, 2 -> {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                NumberControl(row.label, row.number, row.min, row.max, row.precision, row.unit,
                    enabled = enabled, mixed = row.mixed, modifier = Modifier.weight(1f)) { apply(number = it) }
                if (row.kind == 2) row.buttons.forEachIndexed { button, info ->
                    IconButton(if (button == 0) "minus" else "plus", info.label.ifBlank { info.tip },
                        { core.send { pressButton(section, index, button) } }, enabled = enabled && info.enabled)
                }
            }
        }
        3, 8 -> {
            val current = row.options.indexOfFirst { it.value == row.text }
            if (row.options.size <= 4 && row.options.sumOf { it.label.length } <= 48) {
                Heading(row.label)
                ChoiceStrip(row.options.map { it.label }, current, { enabled && row.options[it].enabled }) {
                    apply(value = row.options[it].value)
                }
            } else {
                var open by remember { mutableStateOf(false) }
                ActionRow(row.label, detail = row.options.getOrNull(current)?.label ?: row.text, enabled = enabled,
                    icon = if (open) "chevron-up" else "chevron-down") { open = !open }
                if (open) PanelGroup {
                    row.options.forEachIndexed { i, option ->
                        ActionRow(option.label, checked = i == current, enabled = enabled && option.enabled) {
                            open = false
                            apply(value = option.value)
                        }
                    }
                }
            }
        }
        4 -> SwitchRow(row.label, row.on, { apply(on = it) }, enabled = enabled)
        5 -> EditorText(row.label, row.text, enabled, Int.MAX_VALUE, allowEmpty = true) { apply(value = it) }
        6 -> ActionRow(row.label, detail = row.text.ifBlank { if (row.color >= 0) hex(row.color) else "—" },
            rgb = row.color, enabled = enabled) { apply() }
        7, 13, 15 -> {
            Heading(row.label)
            InspectorButtons(section, index, row.buttons)
        }
        9, 14 -> {
            Heading(row.label, row.text)
            InspectorButtons(section, index, row.buttons)
        }
        10, 12 -> Hint(row.text)
        11 -> {
            val first = row.buttons.firstOrNull() ?: return
            ActionRow(row.label, row.text, icon = first.icon, checked = row.on, enabled = first.enabled) {
                core.send { pressButton(section, index, 0) }
            }
            InspectorButtons(section, index, row.buttons, 1)
        }
    }
}

@Composable
private fun InspectorButtons(section: String, row: Int, buttons: List<PropertyButton>, start: Int = 0) {
    val core = LocalCore.current
    if (buttons.size <= start) return
    ActionStrip {
        buttons.forEachIndexed { index, button ->
            if (index < start) return@forEachIndexed
            val label = button.label.ifBlank { button.tip }
            val danger = button.icon == "trash" || (button.command.isNotBlank() && core.command(button.command).danger)
            var confirm by remember(button.command, label) { mutableStateOf(false) }
            fun execute() {
                if (button.enabled) core.send { pressButton(section, row, index) }
            }
            val click = { if (danger) confirm = true else execute() }
            when {
                button.color >= 0 -> PaintDot(button.color, label, button.pressed == 2, button.enabled, click)
                button.icon.isNotBlank() && buttons.size - start > 2 -> IconButton(button.icon, label, click, enabled = button.enabled, checked = button.pressed == 2)
                else -> WordButton(label, click, icon = button.icon.ifBlank { null }, ink = button.pressed == 2, enabled = button.enabled)
            }
            if (confirm) Decision(label, core.selection.value.name, label, { confirm = false }) {
                confirm = false
                execute()
            }
        }
    }
}
