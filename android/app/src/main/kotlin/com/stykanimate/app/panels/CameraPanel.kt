package com.stykanimate.app.panels

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.engine.generated.*
import kotlinx.coroutines.delay

/**
 * Choosing a tab does not silently replace the person's active figure. The two large targets explicitly select
 * the real Camera track. Only after its inspector has arrived may we resolve and activate its Transform/Motion row.
 */
@Composable
internal fun CameraPanel() {
    val core = LocalCore.current
    val timeline = core.timeline.value
    val camera = timeline.window.firstOrNull { it.kind == 3 }
    val inspector = core.selection.value
    var intent by remember(timeline.document, timeline.lineage) { mutableStateOf("") }
    LaunchedEffect(timeline.document, timeline.lineage) {
        if (timeline.firstRow > 0 || camera == null) core.send { timelineRows(0, 16) }
    }
    val live = inspector.kind == "camera" && !inspector.pending
    val tab = inspector.sections.firstOrNull { it.id == "tabs" }?.rows?.firstOrNull()
    LaunchedEffect(live, intent, tab?.text) {
        if (live && intent.isNotEmpty() && tab != null) {
            val value = intent
            intent = ""
            if (value != tab.text && tab.options.any { it.value == value && it.enabled }) {
                core.send { editProperty("tabs", 0, 2, Double.NaN, value, false) }
            }
        }
    }
    if (camera == null || !timeline.ready && !live) {
        Hint(text("common.loading"))
        return
    }
    fun activate(mode: String) {
        val message = layerCommand(timeline, camera, 0) ?: return
        intent = mode
        core.send(message)
    }
    if (camera.locked || camera.hidden) {
        PanelGroup {
            if (camera.locked) ActionRow(text("layerTimeline.unlockName", "name" to camera.name), icon = "unlock",
                enabled = timeline.ready) { layerCommand(timeline, camera, 2, 0)?.let { core.send(it) } }
            if (camera.hidden) ActionRow(text("layerTimeline.showName", "name" to camera.name), icon = "eye",
                enabled = timeline.ready) { layerCommand(timeline, camera, 1, 1)?.let { core.send(it) } }
        }
        if (camera.locked) return
    }
    when {
        live -> CameraInspector(inspector)
        inspector.pending && timeline.activeLayer == camera.id -> Hint(text("common.loading"))
        else -> {
            Heading(text("layerTimeline.selectCamera"))
            PanelGroup {
                ActionRow(text("inspectorView.transform"), text("properties.position") + " · " +
                    text("inspectorView.zoom") + " · " + text("drawingView.rotation"), icon = "sliders",
                    checked = intent == "transform") { activate("transform") }
                ActionRow(text("inspectorView.motion"), text("cameraMotionUi.presetFollow") + " · " +
                    text("cameraMotionUi.presetShake") + " · " + text("cameraMotionUi.presetHandheld"),
                    icon = "activity", checked = intent == "motion") { activate("motion") }
            }
            if (core.command("camera-center").enabled) {
                Heading(text("inspectorView.centreOnSelection"), inspector.name)
                PanelGroup {
                    RegistryRow("camera-center")
                    RegistryRow("camera-center-x")
                    RegistryRow("camera-center-y")
                }
            }
            Heading(text("chrome.edit"))
            PanelGroup {
                RegistryRow("camera-copy")
                if (core.command("camera-paste").enabled) RegistryRow("camera-paste")
                RegistryRow("camera-level")
                RegistryRow("camera-reset")
            }
        }
    }
}

/** Shared with Properties. Transform edits and camera moves use the same Rust inspector rows and commands. */
@Composable
internal fun CameraInspector(inspector: Selection) {
    val core = LocalCore.current
    val preview = inspector.sections.firstOrNull { it.id == "preview" }
    if (preview != null) {
        var grid by remember { mutableStateOf(false) }
        val caption = preview.rows.firstOrNull { it.kind == 12 }?.text.orEmpty()
        ActionRow(preview.title, caption, icon = if (preview.open) "chevron-down" else "chevron-right", trailing = {
            if (preview.open) IconButton("grid", text("inspectorView.showCompositionGuides"), { grid = !grid }, checked = grid)
        }) { core.send { toggleSection("preview") } }
        if (preview.open) CameraMonitor(inspector, grid)
    }
    for (section in inspector.sections) key(section.id) {
        when (section.id) {
            "preview" -> Unit
            "tabs" -> section.rows.firstOrNull()?.let { row ->
                ChoiceStrip(row.options.map { it.label }, row.options.indexOfFirst { it.value == row.text },
                    { row.options[it].enabled }) { index ->
                    core.send { editProperty(section.id, 0, 2, Double.NaN, row.options[index].value, false) }
                }
            }
            // Only present actions the shared command registry can execute on this platform.
            "framing" -> {
                Heading(text("inspectorView.framing"))
                PanelGroup {
                    listOf("camera-center", "camera-center-x", "camera-center-y", "camera-align-view", "camera-level",
                        "camera-locate-previous", "camera-locate-next", "camera-apply-figures", "camera-reset")
                        .forEach { if (core.command(it).enabled) RegistryRow(it) }
                }
            }
            else -> InspectorSection(section)
        }
    }
}

/**
 * The preview follows the scene camera, not the editor viewport. Reuse the last picture only within a single
 * document + lineage while Rust renders the next one. Closing, collapsing or leaving this sheet releases the worker.
 */
@Composable
private fun CameraMonitor(selection: Selection, grid: Boolean) {
    val core = LocalCore.current
    val doc = core.timeline.value.document
    val lineage = core.timeline.value.lineage
    val stage = core.stage.value
    val ratio = if (stage.canvasWidth > 0 && stage.canvasHeight > 0)
        stage.canvasWidth.toFloat() / stage.canvasHeight else 16f / 9f
    DisposableEffect(core, doc, lineage) {
        core.send { cameraMonitor(384) }
        onDispose { core.send { cameraMonitor(0) } }
    }
    var previous by remember(core, doc, lineage) { mutableStateOf<ImageBitmap?>(null) }
    val next = workerPicture(2, selection.cameraPicture)
    if (next != null && previous !== next) SideEffect { previous = next }
    val picture = next ?: previous
    var timeout by remember(doc, lineage, picture != null) { mutableStateOf(false) }
    LaunchedEffect(doc, lineage, picture != null) {
        if (picture == null) { delay(5_000); timeout = true }
    }
    val maxHeight = (LocalWindowLayout.current.height * .22f).coerceIn(72.dp, 158.dp)
    val frame = if (picture == null) ratio else picture.width.toFloat() / picture.height
    Box(
        Modifier.fillMaxWidth().padding(vertical = 4.dp).clip(RoundedCornerShape(StykRadius.md))
            .background(StykTheme.colors.well),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.heightIn(max = maxHeight).aspectRatio(frame.coerceIn(.125f, 8f)), contentAlignment = Alignment.Center) {
            if (picture != null) {
                Image(picture, contentDescription = text("inspectorView.preview"), modifier = Modifier.fillMaxSize())
                if (grid) CameraGuides()
            } else Hint(text(if (timeout) "assetLibrary.previewUnavailable" else "common.loading"))
        }
        if (!timeout && selection.cameraPending && picture == null) {
            LinearProgressIndicator(modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(2.dp),
                color = StykTheme.colors.accent, trackColor = Color.Transparent)
        }
    }
}

@Composable
private fun CameraGuides() {
    Canvas(Modifier.fillMaxSize()) {
        for (division in 1..2) {
            val x = size.width * division / 3f
            val y = size.height * division / 3f
            val hairline = 1.dp.toPx()
            val dark = Color.Black.copy(alpha = .46f)
            val light = Color.White.copy(alpha = .68f)
            drawLine(dark, Offset(x, 0f), Offset(x, size.height), hairline)
            drawLine(dark, Offset(0f, y), Offset(size.width, y), hairline)
            drawLine(light, Offset(x + hairline, 0f), Offset(x + hairline, size.height), hairline)
            drawLine(light, Offset(0f, y + hairline), Offset(size.width, y + hairline), hairline)
        }
    }
}
