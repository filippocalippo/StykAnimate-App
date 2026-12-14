package com.stykanimate.app.draw

import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.panels.*
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.engine.generated.DrawBar
import com.stykanimate.engine.generated.PixelOverlay
import com.stykanimate.engine.generated.drawControl
import com.stykanimate.engine.generated.pixelEdit
import com.stykanimate.engine.generated.pixelFilter

internal val PixelOverlay.moved: Boolean
    get() = pasting || x != 0.0 || y != 0.0 || angle != 0.0 || scale != 100.0 || flipX || flipY

/** Selection and transform are separate tools but share one live, revision-bound mask. */
@Composable
internal fun SelectionControls(bar: DrawBar) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val mask = bar.selection.firstOrNull()
    val transform = bar.tool == 5 || mask?.pasting == true
    fun paste() {
        core.send { pixelEdit(bar.clipToken, 17, 0.0) }
        overlays.dismiss(PANELS)
    }
    fun send(action: Int, value: Double = 0.0) {
        core.send { pixelEdit(mask?.token.orEmpty(), action, value) }
    }
    if (mask == null || !mask.ready) {
        Hint(text(if (mask?.pending == true) "common.loading" else "drawingView.dragOnTheCanvasToSelectPixels"))
        if (bar.clipToken.isNotEmpty()) {
            ActionRow(text("common.paste"), icon = "clipboard", enabled = mask?.pending != true, onClick = ::paste)
        }
        ActionRow(text("drawingView.selectAll"), icon = "lasso", enabled = mask?.pending != true) { send(0) }
        if (transform) ActionRow(text("drawingView.select"), icon = "lasso") { core.send { drawControl(5, 0, 3, 0.0) } }
        return
    }

    val enabled = !mask.pending
    ActionStrip {
        if (transform) {
            WordButton(text("drawingView.apply"), { send(12); overlays.dismiss(PANELS) },
                icon = "check", enabled = enabled && mask.moved, ink = true)
            IconButton("reset", text("common.reset"), { send(11) }, enabled = enabled && mask.moved)
        } else {
            WordButton(text("drawingView.transform"), {
                core.send { drawControl(3, 0, 5, 0.0) }
                overlays.dismiss(PANELS)
            }, icon = "transform", enabled = enabled, ink = true)
            WordButton(text("drawingView.invert"), { send(2) }, enabled = enabled && !mask.moved)
        }
        IconButton("close", text("drawingView.deselect"), { send(1) })
    }

    if (transform) {
        PanelGroup {
            NumberControl(text("cameraMotionUi.moveX"), mask.x, -65536.0, 65536.0, 0, "px", enabled = enabled) { send(5, it) }
            NumberControl(text("cameraMotionUi.moveY"), mask.y, -65536.0, 65536.0, 0, "px", enabled = enabled) { send(6, it) }
            NumberControl(text("drawingView.rotation"), mask.angle, -360.0, 360.0, 1, "°", enabled = enabled) { send(7, it) }
            NumberControl(text("drawingView.scale"), mask.scale, 1.0, 1600.0, 1, "%", enabled = enabled) { send(8, it) }
            ActionStrip {
                IconButton("flip", text("drawingView.flipSelectedPixelsHorizontally"), { send(9) }, checked = mask.flipX, enabled = enabled)
                IconButton("flip-vertical", text("drawingView.flipSelectedPixelsVertically"), { send(10) }, checked = mask.flipY, enabled = enabled)
            }
            SwitchRow(text("drawingView.nearestPixelArt"), mask.nearest, { send(13, if (it) 1.0 else 0.0) }, enabled = enabled)
        }
    } else {
        ActionStrip {
            val occupied = enabled && !mask.moved && mask.preview.isNotEmpty()
            WordButton(text("common.copy"), { send(15) }, enabled = occupied)
            WordButton(text("common.cut"), { send(16) }, enabled = occupied)
            WordButton(text("common.paste"), ::paste, enabled = enabled && !mask.moved && bar.clipToken.isNotEmpty())
        }
        Heading(text("drawingView.selection"))
        ChoiceStrip(listOf(text("vfxPresetUi.replace2"), text("app.add"), text("modifierDock.subtract"), "A ∩ B"),
            mask.combine, enabled = { enabled && !mask.moved }) { send(14, it.toDouble()) }
        var palette by remember(mask.token) { mutableStateOf(false) }
        ActionRow(text("commands.drawingFillSelection"), icon = "paint-bucket", enabled = enabled && !mask.moved,
            trailing = { PaintDot(bar.color, text("drawingView.drawingColor"), chosen = palette) { palette = !palette } }) { send(3) }
        if (palette) ColorInput(text("drawingView.drawingColor"), bar.color) { core.send { drawControl(3, 4, it, 0.0) } }
        if (mask.preview.isNotEmpty() && !mask.moved) PixelFilterControls(mask.token, enabled)
        ActionRow(text("drawingView.selectAll"), icon = "lasso", enabled = enabled && !mask.moved) { send(0) }
    }
    if (mask.moved) return
    var confirm by remember(mask.token) { mutableStateOf(false) }
    val delete = text("drawingController.deleteSelection")
    ActionRow(delete, icon = "trash", enabled = enabled && !mask.moved, destructive = true) { confirm = true }
    if (confirm && enabled && !mask.moved) Decision(delete, text("drawingView.selection"), text("common.delete"), { confirm = false }) {
        confirm = false
        send(4)
    }
}


/** Keep adjustments local until Apply. One worker command, not one undo record per slider change. */
@Composable
private fun PixelFilterControls(token: String, enabled: Boolean) {
    val core = LocalCore.current
    var open by remember(token) { mutableStateOf(false) }
    ActionRow(text("drawingView.filters"), icon = "filter", checked = open, enabled = enabled) { open = !open }
    if (!open) return
    var kind by remember(token) { mutableIntStateOf(0) }
    ChoiceStrip(listOf(text("drawingView.blur"), text("drawingSliders.hue"), text("drawingSliders.brightness"),
        text("drawingView.invertColors")), kind) { kind = it }
    var a by remember(token, kind) { mutableDoubleStateOf(if (kind == 0) 4.0 else 0.0) }
    var b by remember(token, kind) { mutableDoubleStateOf(0.0) }
    var c by remember(token, kind) { mutableDoubleStateOf(0.0) }
    PanelGroup {
        when (kind) {
            0 -> NumberControl(text("native.vfx.radius"), a, 1.0, 64.0, 0, "px") { a = it }
            1 -> {
                NumberControl(text("drawingSliders.hue"), a, -180.0, 180.0, 0, "°") { a = it }
                NumberControl(text("drawingSliders.saturation"), b, -100.0, 100.0, 0, "%") { b = it }
                NumberControl(text("drawingSliders.lightness"), c, -100.0, 100.0, 0, "%") { c = it }
            }
            2 -> {
                NumberControl(text("drawingSliders.brightness"), a, -100.0, 100.0, 0, "%") { a = it }
                NumberControl(text("drawingSliders.contrast"), b, -100.0, 100.0, 0, "%") { b = it }
            }
        }
        WordButton(text("common.apply"), { core.send { pixelFilter(token, kind, a, b, c) } },
            modifier = Modifier.fillMaxWidth(), icon = "check", ink = true,
            enabled = enabled && (kind == 3 || a != 0.0 || b != 0.0 || c != 0.0))
    }
}
