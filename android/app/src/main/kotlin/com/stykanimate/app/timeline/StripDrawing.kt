package com.stykanimate.app.timeline

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.engine.generated.StripCard
import kotlin.math.ceil
import kotlin.math.floor

/**
 * Shape the ten numeral glyphs once per density/font configuration. Scrolling and playback should not
 * format or measure a string for every visible card or allocate a fresh layout on every new tick.
 */
internal class StripNumbers(private val digits: Array<TextLayoutResult>) {
    val height = digits.maxOf { it.size.height }
    private val widest = digits.maxOf { it.size.width }

    fun width(value: Int, maximum: Boolean = false): Float {
        var n = value
        var width = 0
        do {
            width += if (maximum) widest else digits[n % 10].size.width
            n /= 10
        } while (n > 0)
        return width.toFloat()
    }

    fun draw(scope: DrawScope, value: Int, ink: Color, right: Float, cy: Float) {
        var n = value
        var x = right
        do {
            val digit = digits[n % 10]
            x -= digit.size.width
            scope.drawText(digit, color = ink, topLeft = Offset(x, cy - digit.size.height / 2f))
            n /= 10
        } while (n > 0)
    }
}

@Composable
internal fun rememberStripNumbers(): StripNumbers {
    val measurer = rememberTextMeasurer(cacheSize = 10)
    return remember(measurer) { StripNumbers(Array(10) { measurer.measure(it.toString(), StykType.number) }) }
}

@Composable
internal fun Ruler(view: StripView, numbers: StripNumbers, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val widest = numbers.width(view.total, maximum = true)
    Canvas(modifier) {
        val ppf = view.pixelsPerFrame
        val sheet = core.timeline.value
        if (sheet.playbackEnd > sheet.playbackStart && (sheet.playbackStart > 0 || sheet.playbackEnd < sheet.total)) {
            val left = view.x(sheet.playbackStart).coerceIn(0f, size.width)
            val right = view.x(sheet.playbackEnd).coerceIn(0f, size.width)
            if (right > left) {
                drawRect(colors.accentSoft, Offset(left, 0f), Size(right - left, size.height))
                drawLine(colors.accentLine, Offset(left, 1.dp.toPx()), Offset(right, 1.dp.toPx()), 2.dp.toPx())
            }
        }
        val every = ceil((widest + 20.dp.toPx()) / ppf).toInt().coerceAtLeast(1)
        val first = view.tickAt(0f).coerceAtLeast(0)
        val last = view.tickAt(size.width).coerceAtMost(view.total)
        for (frame in first..last) {
            val x = view.x(frame)
            val h = if (frame % every == 0) 7.dp.toPx() else 4.dp.toPx()
            drawLine(colors.tick, Offset(x, size.height - h), Offset(x, size.height), 1.dp.toPx())
            if (frame < view.total && frame % every == 0) {
                val half = numbers.width(frame + 1) / 2
                val center = x + ppf / 2
                if (center - half >= 0f && center + half <= size.width) {
                    numbers.draw(this, frame + 1, colors.text2, center + half, size.height / 2 - 1.dp.toPx())
                }
            }
        }
        drawLine(colors.line1, Offset(0f, size.height), Offset(size.width, size.height), 1.dp.toPx())
    }
}

/** Draw only intersecting cards and visible subdivisions, even for a 65,535-tick hold. */
@Composable
internal fun Cards(cards: List<StripCard>, view: StripView, numbers: StripNumbers, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val current by remember(core) { derivedStateOf { core.editor.value.frame } }
    val playing by remember(core) { derivedStateOf { core.playhead.value.playing } }
    val durationEnabled by remember(core) { derivedStateOf { core.command(CardAction.Hold.command).enabled } }
    val density = LocalDensity.current
    val outline = remember(density) { with(density) { Stroke(1.dp.toPx()) } }
    val plusStroke = remember(density) {
        with(density) { Stroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))) }
    }
    Canvas(modifier) {
        val top = 4.dp.toPx()
        val height = size.height - top * 2
        if (height <= 0f) return@Canvas
        val radius = CornerRadius(8.dp.toPx())
        val preview = view.preview
        val sheet = core.timeline.value
        val selectedRange = !sheet.advanced && sheet.selectionStart >= 0 && sheet.selectionEnd > sheet.selectionStart
        val gap = 2.dp.toPx()
        val cy = size.height / 2f
        val ppf = view.pixelsPerFrame
        val shift = if (preview == null) 0 else preview.frames - preview.target.hold
        val firstVisible = view.tickAt(0f)
        val lastVisible = view.tickAt(size.width)
        for (i in cards.indices) {
            val cell = cards[i]
            val active = cell.index == current
            val offset = if (preview != null && cell.index > preview.target.index) shift else 0
            val start = cell.tick + offset
            val end = cell.end + if (preview != null && cell.index >= preview.target.index) shift else 0
            if (end <= firstVisible || start > lastVisible) continue
            val left = view.x(start) + gap
            val right = view.x(end) - gap
            // Keep path coordinates local instead of drawing million-pixel rectangles for long exposures.
            val safeLeft = left.coerceAtLeast(-ppf)
            val safeRight = right.coerceAtMost(size.width + ppf)
            val rect = Size(safeRight - safeLeft, height)
            val origin = Offset(safeLeft, top)
            val marked = selectedRange && cell.tick in sheet.selectionStart..sheet.selectionEnd
            val fill = when {
                active -> colors.accent
                marked -> colors.accentSoft
                else -> colors.card
            }
            drawRoundRect(fill, origin, rect, radius)
            if (!active) drawRoundRect(if (marked) colors.accentLine else colors.cardLine, origin, rect, radius, style = outline)
            val ink = if (active) colors.onAccent else colors.text2
            val half = numbers.width(cell.index + 1) / 2
            val center = maxOf(left + ppf / 2 - gap, left + half + gap, half + 6.dp.toPx())
            val numbered = center + half <= right - gap && numbers.height < height
            val first = maxOf(start + 1, firstVisible)
            val last = minOf(end - 1, lastVisible)
            for (at in first..last) {
                val x = view.x(at)
                if (numbered && x > center - half - gap && x < center + half + gap) continue
                drawLine(ink.copy(alpha = 0.4f), Offset(x, cy - gap), Offset(x, cy + gap), 1.5.dp.toPx(), StrokeCap.Round)
            }
            if (numbered) numbers.draw(this, cell.index + 1, ink, center + half, cy)
            if (active && right - left + 2 * gap >= 30.dp.toPx() && right in 0f..size.width && !playing && durationEnabled) {
                val low = top + height - 6.dp.toPx()
                val high = low - 9.dp.toPx()
                val x = right - 5.dp.toPx()
                drawLine(ink, Offset(x, high), Offset(x, low), 1.8.dp.toPx(), StrokeCap.Round)
                drawLine(ink, Offset(x - 4.dp.toPx(), high), Offset(x - 4.dp.toPx(), low), 1.8.dp.toPx(), StrokeCap.Round)
            }
        }
        val end = view.x(view.total + shift) + gap
        if (view.total > 0 && end < size.width && end + view.plusWidth > 0) {
            val plus = Size(view.plusWidth - gap * 2, height)
            drawRoundRect(colors.cardLine, Offset(end, top), plus, radius, style = plusStroke)
            val c = Offset(end + plus.width / 2, cy)
            val arm = 7.dp.toPx()
            drawLine(colors.text2, c - Offset(arm, 0f), c + Offset(arm, 0f), gap, StrokeCap.Round)
            drawLine(colors.text2, c - Offset(0f, arm), c + Offset(0f, arm), gap, StrokeCap.Round)
        }
    }
}

/** A rounded readout stays fully in bounds; the line follows the exact tick, not its clamped label. */
@Composable
internal fun Playhead(view: StripView, ruler: Dp, numbers: StripNumbers, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    Canvas(modifier) {
        val tick = floor(core.playhead.value.tick).toInt()
        if (tick !in 0 until view.total) return@Canvas
        val x = view.x(tick + 0.5)
        if (x !in 0f..size.width) return@Canvas
        val half = numbers.width(tick + 1) / 2
        val cy = ruler.toPx() / 2
        val radius = minOf(cy - 2.dp.toPx(), 14.dp.toPx())
        val halfWidth = maxOf(radius, half + 6.dp.toPx()).coerceAtMost(size.width / 2)
        val cx = x.coerceIn(halfWidth, maxOf(halfWidth, size.width - halfWidth))
        drawLine(colors.accentLine, Offset(x, cy), Offset(x, ruler.toPx() + 4.dp.toPx()), 2.dp.toPx())
        drawRoundRect(colors.accent, Offset(cx - halfWidth, cy - radius), Size(halfWidth * 2, radius * 2), CornerRadius(radius))
        numbers.draw(this, tick + 1, colors.onAccent, cx + half, cy)
    }
}
