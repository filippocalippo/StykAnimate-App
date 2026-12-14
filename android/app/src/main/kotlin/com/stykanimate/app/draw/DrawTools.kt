package com.stykanimate.app.draw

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

import androidx.compose.material3.Slider
import com.stykanimate.app.panels.*
import com.stykanimate.engine.Workspace

/** Public for the shell's command search; the rail itself is projected from the selected Rust studio. */
val DRAW_TOOLS: List<QuickTool> = listOf("drawing-brush", "drawing-eraser", "drawing-fill", "drawing-lasso", "drawing-shape").map(::QuickTool)

internal data class BuildTool(val label: String, val icon: String)

internal val buildTools = listOf(
    BuildTool("builderContextMenu.rig", "joints"), BuildTool("chrome.select", "cursor"),
    BuildTool("chrome.line", "line"), BuildTool("chrome.chain", "builder-chain"),
    BuildTool("chrome.circle", "circle"), BuildTool("chrome.polygon", "polygon"), BuildTool("drawingView.hand", "hand"),
)

/** Three always-visible actions in either orientation; one thumb can finish or back out of a draft on canvas. */
@Composable
fun WorkspacePill(vertical: Boolean = false) {
    val core = LocalCore.current
    val build = core.build.value
    val bar = core.properties.value.drawBar.firstOrNull()
    val overlays = LocalOverlays.current
    if (!build.active && bar == null) return
    fun panel(tab: String) {
        if ((overlays.top as? Overlay.Sheet)?.argument == tab) overlays.dismiss(PANELS)
        else overlays.show(Overlay.Sheet(PANELS, tab))
    }
    val shape = RoundedCornerShape(StykRadius.lg)
    val c = StykTheme.colors
    val modifier = Modifier.clip(shape).background(c.surface).border(1.dp, c.line1, shape).padding(5.dp)
    val content: @Composable () -> Unit = {
        when {
            build.test -> {
                IconButton("fit", text("rigTestUi.fit"), { core.send { rigTest(4, 0.0) } })
                IconButton("sliders", text("chrome.testRig"), { panel("build") })
                IconButton("check", build.testClose.ifBlank { text("common.done") }, { core.send { rigTest(5, 0.0) } }, checked = true)
            }
            build.draft != 0 -> {
                IconButton("close", text("common.cancel"), { core.send { buildDraft(1) } })
                IconButton("undo", text("builderSurfaceUi.back"), { core.send { buildDraft(2) } })
                IconButton("check", text("chrome.finish") + " " + build.draftCount,
                    { core.send { buildDraft(0) } }, enabled = build.draftCanFinish, checked = build.draftCanFinish)
            }
            build.active -> {
                val tool = buildTools.getOrElse(build.tool) { buildTools.first() }
                IconButton(tool.icon, text(tool.label), { panel("build") }, checked = true)
                IconButton("structure", text("chrome.structure"), { panel("structure") })
                if (build.hintCancel) IconButton("close", text("common.cancel"), { core.send { buildDraft(1) } })
                else IconButton("check", text("common.done"), { core.setWorkspace(Workspace.ANIMATE) })
            }
            bar != null && bar.selection.firstOrNull()?.ready == true && (bar.tool == 3 || bar.tool == 5) -> {
                val mask = bar.selection.first()
                IconButton("close", text("drawingView.deselect"), { core.send { pixelEdit(mask.token, 1, 0.0) } })
                IconButton("sliders", text("drawingView.selection"), { panel("draw") })
                if (bar.tool == 3 && !mask.pasting) {
                    IconButton("transform", text("drawingView.transform"),
                        { core.send { drawControl(bar.tool, 0, 5, 0.0) } }, enabled = !mask.pending, checked = true)
                } else {
                    IconButton("check", text("commands.drawingApply"),
                        { core.send { pixelEdit(mask.token, 12, 0.0) } }, enabled = !mask.pending && mask.moved, checked = mask.moved)
                }
            }
            bar != null -> {
                val tool = bar.tools.getOrNull(bar.tool)
                IconButton(tool?.icon ?: "brush", tool?.label ?: text("chrome.draw"), { panel("draw") }, checked = true)
                if (bar.tool == 0 || bar.tool == 1) {
                    val erasing = bar.tool == 1
                    val next = if (erasing) 0 else 1
                    IconButton(if (erasing) "brush" else "eraser", text(if (erasing) "drawingView.brush" else "drawingView.eraser"),
                        { core.send { drawControl(bar.tool, 0, next, 0.0) } })
                } else IconButton("brush", text("drawingView.brush"), { core.send { drawControl(bar.tool, 0, 0, 0.0) } })
                IconButton("layers", text("layers.title"), { panel("layers") })
            }
        }
    }
    if (vertical) Column(modifier, horizontalAlignment = Alignment.CenterHorizontally) { content() }
    else Row(modifier, verticalAlignment = Alignment.CenterVertically) { content() }
}

@Composable
internal fun DrawPanel() {
    val core = LocalCore.current
    val bar = core.properties.value.drawBar.firstOrNull()
    if (bar == null) {
        ActionRow(text("chrome.draw"), icon = "ws-draw") { core.setWorkspace(Workspace.DRAW) }
        return
    }
    fun set(action: Int, index: Int = 0, value: Double = 0.0) { core.send { drawControl(bar.tool, action, index, value) } }
    val overlays = LocalOverlays.current
    val mask = bar.selection.firstOrNull()
    ToolStrip(bar.tools.size) {
        bar.tools.forEachIndexed { index, tool ->
            IconButton(tool.icon, tool.label, { set(0, index) }, checked = tool.selected,
                enabled = (index != 5 || mask?.ready == true) && (mask?.moved != true || index == 5))
        }
    }
    key(bar.tool) {
        Heading(bar.tools.getOrNull(bar.tool)?.label ?: text("chrome.draw"), bar.preset)
        if (bar.choices.isNotEmpty()) {
            ChoiceStrip(bar.choices.map { it.label }, bar.choices.indexOfFirst { it.selected }) { set(2, it) }
        }
        if (bar.tool == 0 || bar.tool == 2 || bar.tool == 4) {
            var editing by remember { mutableIntStateOf(0) }
            val main = text("drawingView.drawingColor")
            val second = text("drawingView.secondColor")
            ActionStrip {
                PaintDot(bar.color, main, chosen = editing == 4) { editing = if (editing == 4) 0 else 4 }
                PaintDot(bar.second, second, chosen = editing == 5) { editing = if (editing == 5) 0 else 5 }
                IconButton("flip", text("drawingView.swapColors"), { set(6) })
                bar.swatches.forEach { swatch ->
                    PaintDot(swatch.rgb, hex(swatch.rgb), chosen = bar.color == swatch.rgb) { set(4, swatch.rgb) }
                }
            }
            if (editing != 0) PanelGroup {
                ColorInput(if (editing == 4) main else second, if (editing == 4) bar.color else bar.second) { set(editing, it) }
            }
        }
        if (bar.sliders.isNotEmpty()) PanelGroup {
            bar.sliders.forEachIndexed { index, setting ->
                val position = setting.fraction.toFloat().takeIf(Float::isFinite)?.coerceIn(0f, 1f) ?: 0f
                Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(setting.label, color = StykTheme.colors.text2, style = StykType.caption)
                    Text(setting.display, color = StykTheme.colors.accentText, style = StykType.button)
                }
                Slider(value = position, onValueChange = { set(1, index, it.toDouble()) },
                    colors = editorSliderColors(),
                    modifier = Modifier.padding(horizontal = 6.dp).semantics { contentDescription = setting.label })
            }
        }
        if (bar.presets.isNotEmpty()) {
            Heading(text("drawingView.brushPresets"))
            ChoiceStrip(bar.presets.map { it.label }, bar.presets.indexOfFirst { it.selected }) { set(3, it) }
        }
        when (bar.tool) {
            0, 1 -> {
                SwitchRow(text("commands.drawingMirror"), bar.mirrorX, { set(7, value = if (it) 1.0 else 0.0) })
                SwitchRow(text("drawingView.mirrorVertically"), bar.mirrorY, { set(8, value = if (it) 1.0 else 0.0) })
            }
            3, 5 -> SelectionControls(bar)
            4 -> if (bar.choices.firstOrNull()?.selected == false) SwitchRow(text("drawingView.fill"), bar.fill, { set(9, value = if (it) 1.0 else 0.0) })
        }
        if (mask?.moved != true) ActionRow(text("drawingView.newDrawingLayer"), icon = "plus") { set(11) }
        WordButton(text("common.done"), { overlays.dismiss(PANELS) }, Modifier.fillMaxWidth(), ink = true)
    }
}
