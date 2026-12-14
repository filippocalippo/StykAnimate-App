package com.stykanimate.app.panels

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.text
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykSize
import kotlin.math.roundToInt

private val spectrum = listOf(Color.Red, Color.Yellow, Color.Green, Color.Cyan, Color.Blue, Color.Magenta, Color.Red)
private val rim = 10.dp

/** Drag previews are local. Only a genuine one-finger release crosses the bridge; cancellation or
 * a second contact discards the preview. Keep the two-dimensional area clear of the vertical scroll gutters. */
private fun Modifier.colorGesture(
    current: State<PickerHsv>, show: State<(PickerHsv?) -> Unit>, save: State<(PickerHsv) -> Unit>, hue: Boolean,
) = pointerInput(hue) {
    awaitEachGesture {
        val first = awaitFirstDown()
        first.consume()
        val initial = current.value
        val edge = rim.toPx()
        val width = (size.width - 2 * edge).coerceAtLeast(1f)
        val height = (size.height - 2 * edge).coerceAtLeast(1f)
        fun at(point: Offset): PickerHsv {
            val x = ((point.x - edge) / width).coerceIn(0f, 1f)
            if (hue) return initial.copy(hue = 360f * x)
            val y = ((point.y - edge) / height).coerceIn(0f, 1f)
            return initial.copy(saturation = x, brightness = 1f - y)
        }
        try {
            show.value(at(first.position))
            while (true) {
                val change = awaitPointerEvent().changes.singleOrNull() ?: break
                if (change.id != first.id || change.isConsumed) break
                change.consume()
                val choice = at(change.position)
                if (!change.pressed) {
                    save.value(choice)
                    break
                }
                show.value(choice)
            }
        } finally {
            show.value(null)
        }
    }
}

private fun DrawScope.marker(at: Offset, value: Int) {
    drawCircle(Color.Black.copy(alpha = 0.6f), 9.dp.toPx(), at)
    drawCircle(swatchColor(value), 8.dp.toPx(), at)
    drawCircle(Color.White, 7.dp.toPx(), at, style = Stroke(2.dp.toPx()))
}

@Composable
internal fun ColorPlane(value: PickerHsv, onPreview: (PickerHsv?) -> Unit, onSave: (PickerHsv) -> Unit) {
    val current = rememberUpdatedState(value)
    val show = rememberUpdatedState(onPreview)
    val save = rememberUpdatedState(onSave)
    val saturation = text("drawingSliders.saturation")
    val brightness = text("drawingSliders.brightness")
    val description = text("colorPicker.saturationAndBrightness")
    val state = text("colorPicker.saturationBrightness",
        "saturation" to (value.saturation * 100).roundToInt(), "brightness" to (value.brightness * 100).roundToInt())
    val hueLabel = text("colorPicker.hue")
    val pure = value.copy(saturation = 1f, brightness = 1f).rgb()
    Canvas(
        Modifier.fillMaxWidth().height(116.dp).clip(RoundedCornerShape(StykRadius.md))
            .semantics {
                contentDescription = description
                stateDescription = state
                customActions = listOf(
                    CustomAccessibilityAction("$saturation +10%") { onSave(value.copy(saturation = (value.saturation + .1f).coerceAtMost(1f))); true },
                    CustomAccessibilityAction("$saturation −10%") { onSave(value.copy(saturation = (value.saturation - .1f).coerceAtLeast(0f))); true },
                    CustomAccessibilityAction("$brightness +10%") { onSave(value.copy(brightness = (value.brightness + .1f).coerceAtMost(1f))); true },
                    CustomAccessibilityAction("$brightness −10%") { onSave(value.copy(brightness = (value.brightness - .1f).coerceAtLeast(0f))); true },
                )
            }.colorGesture(current, show, save, hue = false),
    ) {
        val edge = rim.toPx()
        drawRect(Brush.horizontalGradient(listOf(Color.White, swatchColor(pure)), edge, size.width - edge))
        drawRect(Brush.verticalGradient(listOf(Color.Transparent, Color.Black), edge, size.height - edge))
        marker(Offset(edge + value.saturation * (size.width - 2 * edge), edge + (1f - value.brightness) * (size.height - 2 * edge)), value.rgb())
    }
    Canvas(
        Modifier.fillMaxWidth().height(StykSize.touch)
            .semantics {
                contentDescription = hueLabel
                stateDescription = value.hue.roundToInt().toString() + "°"
                progressBarRangeInfo = ProgressBarRangeInfo(value.hue, 0f..360f)
                setProgress { newHue ->
                    if (newHue.isFinite()) onSave(value.copy(hue = newHue.coerceIn(0f, 360f)))
                    newHue.isFinite()
                }
            }.colorGesture(current, show, save, hue = true),
    ) {
        val edge = rim.toPx()
        val radius = 6.dp.toPx()
        drawRoundRect(Brush.horizontalGradient(spectrum, edge, size.width - edge),
            Offset(0f, center.y - radius), Size(size.width, 2 * radius), CornerRadius(radius))
        marker(Offset(edge + value.hue / 360f * (size.width - 2 * edge), center.y), pure)
    }
}
