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
internal fun EffectsPanel() {
    val core = LocalCore.current
    DisposableEffect(core) {
        onDispose { core.send { effectCatalogueClose() } }
    }
    val fx = core.effects.value
    val selection = core.selection.value
    val canChoose = selection.figures > 0
    var scope by remember(fx.document, selection.figure) { mutableIntStateOf(if (canChoose) 0 else 1) }
    val picture = !canChoose || scope == 1
    ChoiceStrip(listOf(text("inspectorView.selection"), text("chrome.scene")), if (picture) 1 else 0,
        enabled = { it == 1 || canChoose }) { scope = it }
    if (!canChoose) Hint(text("vfxInspector.selectAFigureToAddEffects"))
    else if (!picture && selection.name.isNotBlank()) Hint(selection.name)
    ActionStrip {
        WordButton(text("vfxInspector.addEffect"), { core.send { effectCatalogue(picture, false) } }, icon = "plus", ink = true)
        WordButton(text("vfxInspector.presets"), { core.send { effectCatalogue(picture, true) } }, icon = "fx")
    }
    if (fx.groups.none { it.items.isNotEmpty() }) {
        Heading(text("vfxInspector.noEffectsYet"))
        return
    }
    for (group in fx.groups) {
        if (group.items.isEmpty()) continue
        Heading(group.name.ifBlank { text(if (group.picture) "chrome.scene" else "inspectorView.selection") }, group.items.size.toString())
        group.items.forEach { item -> key(item.id) {
            val locked = group.locked || item.locked
            val details = listOf(item.owner, item.range).filter { it.isNotBlank() }.joinToString(" · ")
            ActionRow(item.name, details, icon = item.icon.ifBlank { "fx" }, checked = item.chosen, trailing = {
                IconButton(if (locked) "lock" else if (item.enabled) "eye" else "eye-off",
                    text(if (item.enabled) "layers.hide" else "layers.show", "name" to item.name),
                    { core.send { effectRun(item.id, "vfx-enable") } }, enabled = !locked)
            }) { core.send { effectChoose(item.id) } }
            if (item.chosen) {
                val model = fx.open.firstOrNull { it.id == item.id }
                PanelGroup {
                    EffectActions(item, locked)
                    if (model != null) {
                        var more by remember { mutableStateOf(false) }
                        model.fields.forEachIndexed { index, field ->
                            if (!field.advanced) key(index, field.label) { EffectValue(index, field, locked) }
                        }
                        if (model.fields.any { it.advanced }) {
                            ActionRow(text("native.phone.more"), icon = if (more) "chevron-up" else "chevron-down") { more = !more }
                            if (more) model.fields.forEachIndexed { index, field ->
                                // The binding is addressed in the full model, not the filtered More list.
                                if (field.advanced) key(index, field.label) { EffectValue(index, field, locked) }
                            }
                        }
                    }
                }
            }
        } }
    }
}

@Composable
private fun EffectActions(item: EffectItem, locked: Boolean) {
    val core = LocalCore.current
    var confirm by remember { mutableStateOf(false) }
    fun run(command: String) { core.send { effectRun(item.id, command) } }
    ActionStrip {
        IconButton("arrow-up", text("vfxInspector.moveUp"), { run("vfx-move-up") }, enabled = !locked && !item.first)
        IconButton("arrow-down", text("vfxInspector.moveDown"), { run("vfx-move-down") }, enabled = !locked && !item.last)
        IconButton("clipboard", text("vfxInspector.copyEffect"), { run("vfx-copy") })
        IconButton("duplicate", text("common.duplicate"), { run("vfx-duplicate") }, enabled = !locked)
        val paste by rememberCommand("vfx-paste")
        if (paste.enabled) IconButton("import", text("vfxInspector.pasteEffect"), { run("vfx-paste") }, enabled = !locked)
        IconButton("trash", text("common.delete"), { confirm = true }, enabled = !locked, tint = StykTheme.colors.danger)
    }
    if (confirm) Decision(text("common.delete"), item.name, text("common.delete"), { confirm = false }) {
        confirm = false
        if (!locked) run("vfx-delete")
    }
}

@Composable
private fun EffectValue(index: Int, field: EffectField, locked: Boolean) {
    val core = LocalCore.current
    val enabled = !locked && field.enabled
    fun edit(number: Double = Double.NaN, on: Boolean = false, changeKey: Boolean = false) {
        if (!enabled) return
        core.send {
            if (field.kind == 1 && !changeKey) effectEdit(index, 0, Double.NaN, false, false)
            effectEdit(index, 2, number, on, changeKey)
        }
    }
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            when (field.kind) {
                1 -> NumberControl(field.label, field.value, field.min, field.max, field.precision, field.unit,
                    step = field.step, enabled = enabled) { edit(number = it) }
                2 -> SwitchRow(field.label, field.on, { edit(on = it) }, enabled = enabled)
                3 -> {
                    Heading(field.label)
                    ChoiceStrip(field.options.map { it.label }, field.options.indexOfFirst { it.value == field.value },
                        enabled = { enabled && field.options[it].enabled }) { edit(number = field.options[it].value) }
                }
                4 -> ActionRow(field.label, detail = field.text, rgb = field.color, enabled = enabled) { edit() }
            }
        }
        if (field.keyAvailable) IconButton("diamond",
            text(if (field.onKey) "vfxClipInspector.removeKey" else "vfxClipInspector.addKey") + ": " + field.label,
            { edit(changeKey = true) }, enabled = enabled, checked = field.onKey,
            tint = if (field.keyed) StykTheme.colors.accentText else StykTheme.colors.text2)
    }
}

@Composable
internal fun EffectBrowser(effects: Effects) {
    val core = LocalCore.current
    val title = text(if (effects.presets) "vfxInspector.presets" else "vfxInspector.addEffect")
    EditorDialog(title, { core.send { effectCatalogueClose() } }) {
        var query by remember(effects.presets) { mutableStateOf("") }
        TextEntry(query, { query = it }, text(if (effects.presets) "vfxInspector.searchPresets" else "vfxInspector.searchEffects"), icon = "search",
            trailing = { if (query.isNotBlank()) IconButton("close", text("common.clear"), { query = "" }) })
        val groups = remember(effects.catalogue, query) {
            effects.catalogue.filter { choice ->
                query.isBlank() || listOf(choice.name, choice.category, choice.description).any { it.contains(query.trim(), ignoreCase = true) }
            }.groupBy { it.category }
        }
        if (groups.isEmpty()) Hint(text("common.noResults"))
        groups.forEach { (category, choices) ->
            Heading(category)
            choices.forEach { choice ->
                ActionRow(choice.name, if (!choice.enabled && choice.reason.isNotBlank()) choice.reason else choice.description,
                    icon = choice.icon.ifBlank { "fx" }, enabled = choice.enabled) {
                    core.send { effectAdd(choice.id) }
                }
            }
        }
    }
}
