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

private const val LAYER_PAGE = 16

@Composable
internal fun LayersPanel() {
    val core = LocalCore.current
    val timeline = core.timeline.value
    val drawing by remember(core) { derivedStateOf { core.stage.value.workspace == 1 } }
    fun page(first: Int) { core.send { timelineRows(first, LAYER_PAGE) } }
    LaunchedEffect(timeline.document, timeline.lineage) { page(timeline.firstRow / LAYER_PAGE * LAYER_PAGE) }
    if (timeline.document == 0L) {
        Hint(text("common.loading"))
        return
    }
    key(timeline.document, timeline.lineage) {
        var multi by remember(drawing) { mutableStateOf(false) }
        var expanded by remember { mutableStateOf("") }
        if (!timeline.ready && timeline.window.isEmpty()) Hint(text("common.loading"))
        fun act(action: Int, value: Int = 0) { layerCommand(timeline, null, action, value)?.let { core.send(it) } }
        ActionStrip {
            WordButton(text("layers.newLayer"), { act(3) }, icon = "plus", ink = true, enabled = timeline.ready)
            IconButton("brush", text("layers.drawingLayer"), { act(3, 1) }, enabled = timeline.ready)
            IconButton("folder-plus", text("layerFolders.newFolder"), { act(8) }, enabled = timeline.ready)
            IconButton("eye", text("layerTimeline.showAllLayers"), { act(12) }, enabled = timeline.ready)
            IconButton("unlock", text("layerTimeline.unlockAllLayers"), { act(13) }, enabled = timeline.ready)
        }
        if (!drawing && timeline.window.size > 1) SwitchRow(text("drawingView.selection") + " +", multi, { multi = it }, icon = "layers", enabled = timeline.ready)
        PageBar(timeline.firstRow, LAYER_PAGE, timeline.rows, ::page)
        timeline.window.forEachIndexed { index, row -> key(row.id) {
            fun execute(action: Int, value: Int = 0, name: String = "") {
                layerCommand(timeline, row, action, value, name)?.let { core.send(it) }
            }
            val folder = row.kind == 1
            val icon = when {
                folder -> if (row.collapsed) "chevron-right" else "chevron-down"
                row.kind == 2 -> "scene"
                row.kind == 3 -> "camera"
                row.drawing -> "brush"
                else -> "layers"
            }
            val marked = layerMarked(timeline, row, drawing)
            ActionRow(row.name, icon = icon, indent = row.depth, checked = marked, enabled = timeline.ready,
                rgb = layerPalette.getOrNull(row.color)?.second ?: -1, trailing = {
                    if (!folder) {
                        IconButton(if (row.hidden) "eye-off" else "eye",
                            text(if (row.hidden) "layerTimeline.showName" else "layerTimeline.hideName", "name" to row.name),
                            { execute(1, if (row.hidden) 1 else 0) }, enabled = timeline.ready, checked = row.hidden)
                        IconButton(if (row.locked) "lock" else "unlock",
                            text(if (row.locked) "layerTimeline.unlockName" else "layerTimeline.lockName", "name" to row.name),
                            { execute(2, if (row.locked) 0 else 1) }, enabled = timeline.ready, checked = row.locked)
                    }
                    if (row.kind <= 1) IconButton("more-vertical", text("native.phone.more") + ": " + row.name, {
                        expanded = if (expanded == row.id) "" else row.id
                    }, enabled = timeline.ready, checked = expanded == row.id)
                }) {
                if (folder) execute(9) else execute(0, if (multi) 1 else 0)
            }
            if (expanded == row.id && row.kind <= 1) PanelGroup {
                var confirm by remember(timeline.revision) { mutableStateOf(false) }
                EditorText(text("common.rename"), row.name, enabled = timeline.ready) { execute(5, name = it) }
                if (!folder) {
                    Heading(text("layerTimeline.layerColor"))
                    ActionStrip {
                        IconButton("close", text("layerTimeline.noColor"), { execute(10, -1) }, enabled = timeline.ready, checked = row.color == -1)
                        layerPalette.forEachIndexed { color, (key, rgb) ->
                            PaintDot(rgb, text("layerTimeline.color." + key), chosen = row.color == color, enabled = timeline.ready) { execute(10, color) }
                        }
                    }
                    val position = timeline.firstRow + index
                    ActionStrip {
                        IconButton("arrow-up", text("layerTimeline.moveLayerUp"), { execute(6, -1) }, enabled = timeline.ready && position > 2)
                        IconButton("arrow-down", text("layerTimeline.moveLayerDown"), { execute(6, 1) }, enabled = timeline.ready && position + 1 < timeline.rows)
                        IconButton("duplicate", text("common.duplicate"), { execute(7) }, enabled = timeline.ready)
                    }
                    if (timeline.rows > 3) NumberControl(text("properties.position"), (position - 1).toDouble(), 1.0,
                        (timeline.rows - 2).toDouble(), 0, enabled = timeline.ready) { execute(11, it.toInt() + 1) }
                }
                val remove = if (folder) text("common.delete") + " · " + text("userLibrary.folder") else text("layerTimeline.deleteLayer")
                ActionRow(remove, icon = "trash", destructive = true, enabled = timeline.ready) { confirm = true }
                if (confirm) Decision(remove, row.name, text("common.delete"), { confirm = false }) {
                    confirm = false
                    execute(4)
                }
            }
        } }
        if (timeline.rows > LAYER_PAGE) PageBar(timeline.firstRow, LAYER_PAGE, timeline.rows, ::page)
    }
}
