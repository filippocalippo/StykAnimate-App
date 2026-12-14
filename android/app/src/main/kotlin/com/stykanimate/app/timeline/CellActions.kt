package com.stykanimate.app.timeline

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.NumberPad
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay

private enum class CellPage { Menu, Range, Resize, Easing, Move, Copy, Replace, Remove }
private val easingKeys = listOf("auto", "bezier", "easeIn", "easeOut", "linear", "constant")

/** The layer menu is intentionally separate from the scene menu. Its edits operate on one named track. */
@Composable
internal fun CellActionsHost() {
    val overlays = LocalOverlays.current
    val overlay = overlays.open.firstOrNull { it.key == CELL_SHEET } as? Overlay.Sheet ?: return
    val target = remember(overlay) { CellTarget.decode(overlay.argument) }
    val core = LocalCore.current
    val sheet = core.timeline.value
    val row = sheet.window.find { it.id == target?.id }
    fun close() = overlays.dismiss(CELL_SHEET)
    if (target == null || !target.current(sheet) || row == null) {
        LaunchedEffect(overlay) { close() }
        return
    }

    val haptics = LocalHaptics.current
    val colors = StykTheme.colors
    val exposure = row.cells.find { target.tick >= it.tick && target.tick < it.end }
    var page by remember(target) { mutableStateOf(if (target.pending != null) CellPage.Replace else CellPage.Menu) }
    var command by remember(target) { mutableStateOf("") }
    var operation by remember(target) { mutableStateOf(CellAction.Move) }
    var destination by remember(target) { mutableIntStateOf(target.pending?.destination ?: 0) }
    val selected = row.selected && sheet.selectionStart >= 0 && target.tick in sheet.selectionStart..sheet.selectionEnd
    val editable = selected && !row.locked
    val first = if (selected) sheet.selectionStart else target.tick
    val last = if (selected) sheet.selectionEnd else target.tick
    val range = previewLabel(first, last + 1)

    fun commit(action: CellAction, value: Int, keyTick: Int? = null) {
        if (target.edit(core, action, value, keyTick)) haptics.confirm() else haptics.reject()
        close()
    }

    fun run(id: String) {
        if (editable && target.current(core.timeline.value) && core.command(id).enabled) core.run(id)
        close()
    }

    StykSheet(
        visible = true, title = row.name, onDismiss = ::close, modifier = Modifier.testTag(CELL_SHEET),
        placement = LocalWindowLayout.current.sheetPlacement, veil = true,
        actions = { IconButton("x", text("common.close"), ::close) },
    ) {
        key(page) {
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(range, style = StykType.row, color = colors.text2)
                when (page) {
                    CellPage.Menu -> {
                        if (row.locked) Text(text("layers.locked"), style = StykType.body, color = colors.danger)
                        ActionRow("frame", text("export.range"), "key-range", enabled = selected) { page = CellPage.Range }
                        for (id in listOf("insert-copied-key", "insert-blank-key", "extend-keyframe")) {
                            val state = core.command(id)
                            ActionRow(state.icon, state.label, id, enabled = editable && state.enabled) { run(id) }
                        }
                        if (exposure != null) {
                            val duration = exposure.end - exposure.tick
                            val title = text("inspectorView.duration") + " · " + durationLabel(duration)
                            ActionRow("stretch-horizontal", title, "key-duration", enabled = editable && first == last) { page = CellPage.Resize }
                            if (!row.drawing) {
                                val easing = text("keyframeEasing." + easingKeys.getOrElse(exposure.easing) { "linear" })
                                ActionRow("frame", text("filmstrip.easing") + " · $easing", "key-easing", enabled = editable) { page = CellPage.Easing }
                            }
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            WordButton(text("app.move"), { page = CellPage.Move }, Modifier.weight(1f), enabled = editable)
                            WordButton(text("common.copy"), { page = CellPage.Copy }, Modifier.weight(1f), enabled = editable)
                        }
                        for (id in listOf("clear-keys", "remove-frames")) {
                            val state = core.command(id)
                            ActionRow("trash", state.label, id, danger = true, enabled = editable && state.enabled && !(id == "clear-keys" && last == 0)) {
                                command = id
                                page = CellPage.Remove
                            }
                        }
                    }
                    CellPage.Easing -> {
                        for ((index, name) in easingKeys.withIndex()) {
                            ActionRow(if (index == exposure?.easing) "check" else "frame", text("keyframeEasing.$name"), "easing-$name", enabled = editable) {
                                commit(CellAction.Easing, index)
                            }
                        }
                    }
                    CellPage.Remove -> {
                        val state = core.command(command)
                        ActionRow("trash", state.label, "confirm-remove-key", danger = true, enabled = editable && state.enabled) { run(command) }
                    }
                    CellPage.Replace -> {
                        val end = destination + (last - first)
                        val to = previewLabel(destination, end + 1)
                        Text("→ $to", style = StykType.body, color = colors.text1)
                        val label = text(if (operation == CellAction.Move) "app.move" else "common.copy") + " · " + text("vfxPresetUi.replace2")
                        ActionRow("frame", label, "confirm-replace-key", danger = true, enabled = editable) {
                            commit(operation, destination - first)
                        }
                    }
                    else -> {
                        val title = when (page) {
                            CellPage.Resize -> text("inspectorView.duration")
                            CellPage.Range -> text("timeline.playbackRangeTo")
                            CellPage.Copy -> text("common.copy") + " → " + text("timeline.goToFrameField")
                            else -> text("app.move") + " → " + text("timeline.goToFrameField")
                        }
                        val initial = when (page) {
                            CellPage.Resize -> if (exposure == null) 1 else exposure.end - exposure.tick
                            CellPage.Range -> last + 1
                            else -> first + 1
                        }
                        val max = if (page == CellPage.Resize) MAX_HOLD else sheet.total
                        var invalid by remember { mutableStateOf(false) }
                        if (invalid) Text("1 – $max", style = StykType.body, color = colors.danger)
                        NumberPad(title, initial.toString(), onDone = { n ->
                            if (n !in 1.0..max.toDouble() || n != n.toInt().toDouble()) invalid = true
                            else when (page) {
                                CellPage.Range -> { target.select(core, n.toInt() - 1); page = CellPage.Menu }
                                CellPage.Resize -> commit(CellAction.Resize, n.toInt(), exposure?.tick)
                                else -> {
                                    destination = n.toInt() - 1
                                    operation = if (page == CellPage.Move) CellAction.Move else CellAction.Copy
                                    page = if (destination == first) CellPage.Menu else CellPage.Replace
                                }
                            }
                        }, okLabel = text("common.done"), allowNegative = false)
                    }
                }
                if (page != CellPage.Menu) {
                    WordButton(text("common.cancel"), { if (target.pending != null) close() else page = CellPage.Menu }, Modifier.fillMaxWidth().testTag("key-cancel"))
                }
            }
        }
    }
}
