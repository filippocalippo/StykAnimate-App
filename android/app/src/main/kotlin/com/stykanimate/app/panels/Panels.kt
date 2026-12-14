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

import com.stykanimate.app.draw.DrawPanel
import com.stykanimate.app.shell.LocalWindowLayout

/** Overlay keys, shared by the shell, workspace pill and the timeline. */
const val PANELS = "panels"

@Composable
fun panelTabs(): List<PanelTab> {
    val core = LocalCore.current
    val building by remember(core) { derivedStateOf { core.build.value.active } }
    val drawing by remember(core) { derivedStateOf { core.stage.value.workspace == 1 } }
    val result = mutableListOf<PanelTab>()
    if (drawing) result += PanelTab("draw", "brush", text("chrome.draw"))
    if (building) {
        result += PanelTab("build", "ws-build", text("chrome.build"))
        result += PanelTab("structure", "structure", text("chrome.structure"))
    }
    result += PanelTab("properties", "inspector", text("properties.title"))
    if (!building) {
        result += PanelTab("effects", "fx", text("native.phone.effects"))
        result += PanelTab("layers", "layers", text("layers.title"))
        result += PanelTab("camera", "camera", text("layers.camera"))
        result += PanelTab("library", "library", text("native.phone.library"))
    }
    return result
}

@Composable
fun PanelsButton() {
    val overlays = LocalOverlays.current
    val core = LocalCore.current
    IconButton("panel-right", text("native.phone.panels"), onClick = {
        val tab = when (core.stage.value.workspace) { 1 -> "draw"; 2 -> "build"; else -> "properties" }
        if (overlays.isOpen(PANELS)) overlays.dismiss(PANELS) else overlays.show(Overlay.Sheet(PANELS, tab))
    }, checked = overlays.isOpen(PANELS))
}

@Composable
internal fun samplingSceneColor(): Boolean {
    val core = LocalCore.current
    return remember(core) { derivedStateOf(structuralEqualityPolicy()) {
        (core.selection.value.picker.firstOrNull()?.eyedropper ?: 0) >= 2
    } }.value
}

@Composable
fun PanelsHost() {
    val overlays = LocalOverlays.current
    val core = LocalCore.current
    val sheet = overlays.open.lastOrNull { it.key == PANELS } as? Overlay.Sheet
    val sampling = samplingSceneColor()
    val tabs = panelTabs()
    val selected = tabs.firstOrNull { it.id == sheet?.argument } ?: tabs.first()
    val title = if (sheet != null && selected.id == "properties") core.selection.value.name.ifBlank { selected.label } else selected.label
    val closer = { overlays.dismiss(PANELS) }
    key(selected.id) {
        PanelSheet(
            visible = sheet != null && !sampling,
            title = title,
            tabs = tabs,
            selected = selected.id,
            onSelect = { tab -> overlays.show(Overlay.Sheet(PANELS, tab)) },
            onDismiss = closer,
            placement = LocalWindowLayout.current.sheetPlacement,
            actions = { IconButton("close", text("common.close"), closer) },
        ) { tab ->
            if (sheet != null && !sampling) {
                when (tab) {
                    "properties" -> PropertiesPanel()
                    "effects" -> EffectsPanel()
                    "layers" -> LayersPanel()
                    "camera" -> CameraPanel()
                    "library" -> LibraryPanel()
                    "build" -> BuildPanel()
                    "structure" -> StructurePanel()
                    "draw" -> DrawPanel()
                }
            }
        }
    }
    // Core-owned prompts are not nested in a tab. A keyboard shortcut, command search or long-press can open them too.
    PanelPrompts()
}

@Composable
private fun PanelPrompts() {
    val core = LocalCore.current
    // A pressure sample, playhead update or translated guide changes whole sections of facts. Read
    // them only for the lifetime of a prompt, never recompose all the hidden editor panels on a drag.
    val visible by remember(core) {
        derivedStateOf {
            val p = core.properties.value
            val b = core.build.value
            p.dialog.isNotEmpty() || p.background.isNotEmpty() || p.libraryDialog.isNotEmpty() ||
                b.question != 0 || (b.menuOn != 0 && b.menu.isNotEmpty()) ||
                core.selection.value.picker.isNotEmpty() || core.effects.value.catalogueOpen
        }
    }
    if (!visible) return
    val properties = core.properties.value
    val picker = core.selection.value.picker.firstOrNull()
    val build = core.build.value
    val effects = core.effects.value
    when {
        picker != null -> key(picker.id) { PaintEditorDialog(picker) }
        build.question != 0 -> BuildExitPrompt(build)
        properties.dialog.isNotEmpty() -> MovieclipPrompt(properties.dialog.first())
        properties.background.isNotEmpty() -> BackgroundPrompt(properties.background.first())
        properties.libraryDialog.isNotEmpty() -> AssetPrompt(properties.libraryDialog.first())
        effects.catalogueOpen -> EffectBrowser(effects)
        build.menuOn != 0 && build.menu.isNotEmpty() -> BuildContextPrompt(build)
    }
}
