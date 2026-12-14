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
internal fun PaintDot(rgb: Int, label: String, chosen: Boolean = false, enabled: Boolean = true, onUse: () -> Unit) {
    val shape = RoundedCornerShape(StykRadius.md)
    val c = StykTheme.colors
    Box(
        Modifier.size(StykSize.touch).clip(shape).press(onUse, null, enabled, label)
            .semantics { contentDescription = label; selected = chosen }.padding(4.dp)
            .alpha(if (enabled) 1f else .4f).border(if (chosen) 2.dp else 1.dp, if (chosen) c.accent else c.line2, shape)
            .padding(3.dp).clip(RoundedCornerShape(StykRadius.sm)).background(swatchColor(rgb)),
    )
}

@Composable
internal fun editorSliderColors() = androidx.compose.material3.SliderDefaults.colors(
    thumbColor = StykTheme.colors.accent,
    activeTrackColor = StykTheme.colors.accent,
    inactiveTrackColor = StykTheme.colors.line2,
)

/** A continuous plane, RGB sliders and hex entry share one draft. Preview is local until release. */
@Composable
internal fun ColorInput(label: String, rgb: Int, onDone: (Int) -> Unit) {
    var draft by remember(rgb) { mutableStateOf(hex(rgb)) }
    var exact by remember { mutableStateOf(false) }
    var hint by remember { mutableStateOf<PickerHsv?>(null) }
    var transient by remember(rgb) { mutableStateOf<PickerHsv?>(null) }
    val parsed = parseHex(draft)
    val preview = parsed ?: rgb
    val c = StykTheme.colors
    fun accept() { if (parsed != null) onDone(parsed) }
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Swatch(swatchColor(transient?.rgb() ?: preview), Modifier.size(36.dp))
        TextEntry(transient?.let { hex(it.rgb()) } ?: draft, { draft = it }, label, modifier = Modifier.weight(1f), maxLength = 7, onDone = ::accept,
            trailing = { IconButton("check", text("common.apply"), ::accept, enabled = parsed != null) })
        IconButton(if (exact) "palette" else "sliders",
            if (exact) text("colorPicker.saturationAndBrightness") else text("app.exactValues"),
            { exact = !exact }, checked = exact)
    }
    if (parsed == null) Hint(text("errors.colorPalette.useAValidHexColor"), error = true)
    if (!exact) {
        ColorPlane(transient ?: PickerHsv.from(preview, hint), { transient = it }) {
            hint = it
            draft = hex(it.rgb())
            if (it.rgb() != rgb) onDone(it.rgb())
        }
        return
    }
    for ((index, channel) in listOf("R", "G", "B").withIndex()) {
        val shift = 16 - 8 * index
        val byte = (preview ushr shift) and 255
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(channel, color = c.text2, style = StykType.caption, modifier = Modifier.width(15.dp))
            androidx.compose.material3.Slider(
                value = byte.toFloat(), colors = editorSliderColors(),
                onValueChange = { value -> draft = hex((preview and (255 shl shift).inv()) or (value.toInt() shl shift)) },
                valueRange = 0f..255f, onValueChangeFinished = { parseHex(draft)?.let(onDone) },
                modifier = Modifier.weight(1f).semantics { contentDescription = label + " " + channel },
            )
            Text(byte.toString(), color = c.text1, style = StykType.caption, modifier = Modifier.width(32.dp))
        }
    }
}

@Composable
internal fun PaintEditorDialog(model: PaintEditor) {
    val core = LocalCore.current
    fun send(action: Int, value: String = "") { core.send { paintControl(model.id, action, value) } }
    val close = { send(0) }
    if (model.eyedropper >= 2) {
        val busy = model.eyedropper == 3
        val stopSampling = { send(15, "0") }
        if (androidx.activity.compose.LocalOnBackPressedDispatcherOwner.current != null) {
            androidx.activity.compose.BackHandler { if (busy) close() else stopSampling() }
        }
        // No modal window or scrim here: the actual StageHost must receive the press. The
        // swatch changes only when the engine returns the sampled colour of the rendered frame.
        Box(Modifier.fillMaxSize().safeDrawingPadding().padding(12.dp), contentAlignment = Alignment.BottomCenter) {
            androidx.compose.material3.Surface(
                modifier = Modifier.widthIn(max = 394.dp).fillMaxWidth(),
                color = StykTheme.colors.raised, shape = RoundedCornerShape(StykRadius.button), shadowElevation = 6.dp,
            ) {
                Row(Modifier.padding(6.dp), verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Swatch(swatchColor(parseHex(model.hex) ?: 0), Modifier.padding(start = 6.dp).size(28.dp))
                    Column(Modifier.weight(1f)) {
                        Text(model.error.ifBlank { text("colorPicker.pickAColorFromTheCanvas") },
                            color = if (model.error.isBlank()) StykTheme.colors.text1 else StykTheme.colors.danger,
                            style = StykType.caption, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        if (busy) androidx.compose.material3.LinearProgressIndicator(Modifier.fillMaxWidth(), color = StykTheme.colors.accent)
                    }
                    if (busy) IconButton("close", text("common.close"), close)
                    else WordButton(text("common.done"), stopSampling, ink = true)
                }
            }
        }
        return
    }
    val stop = model.stops.indexOfFirst { it.selected }
    EditorDialog(model.title.ifBlank { text("colorPicker.colorPicker") }, close) {
        if (model.hasModes) {
            ChoiceStrip(listOf(text("background.solid"), text("properties.gradient")), if (model.kind == "solid") 0 else 1) {
                send(3, if (it == 0) "solid" else "gradient")
            }
        }
        if (model.stops.isNotEmpty()) {
            val kinds = listOf("linear", "radial", "angular", "diamond")
            ChoiceStrip(kinds.map { text("colorPicker." + it) }, kinds.indexOf(model.kind)) { send(4, kinds[it]) }
            ActionStrip {
                model.stops.forEachIndexed { index, item ->
                    PaintDot(item.color, item.label, item.selected) { send(6, index.toString()) }
                }
                IconButton("plus", text("colorPicker.addGradientStop"), { send(7) }, enabled = model.canAdd)
                IconButton("minus", text("colorPicker.removeGradientStop"), { send(8) }, enabled = model.canRemove)
                IconButton("flip", text("colorPicker.reverseGradient"), { send(9) })
            }
            NumberControl(text("colorPicker.stopPosition"), model.position, 0.0, 100.0, 0, "%") { send(10, decimal(it)) }
            NumberControl(text("colorPicker.gradientAngle"), model.angle, precision = 0, unit = "°") { send(5, decimal(it)) }
        }
        key(model.id, stop) {
            ColorInput(text("colorPicker.hex"), parseHex(model.hex) ?: 0) { send(1, hex(it)) }
            if (model.alpha >= 0) NumberControl(text("colorPicker.opacity"), model.alpha, 0.0, 100.0, 0, "%") { send(2, decimal(it)) }
        }
        if (model.eyedropper == 1) ActionRow(text("colorPicker.pickAColorFromTheCanvas"), icon = "eyedropper") { send(15, "1") }
        Hint(model.error, error = true)
        ChoiceStrip(listOf(text("colorPicker.project"), text("colorPicker.recent")), if (model.recent) 1 else 0) {
            send(if (it == 1) 12 else 11)
        }
        ActionStrip {
            if (model.canSave) IconButton("plus", text("common.save"), { send(13) })
            model.swatches.forEachIndexed { index, item ->
                PaintDot(item.color, item.label, item.selected) { send(14, index.toString()) }
            }
        }
        WordButton(text("common.done"), close, Modifier.fillMaxWidth(), ink = true)
    }
}
