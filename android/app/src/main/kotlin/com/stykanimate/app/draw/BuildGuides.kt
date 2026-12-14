package com.stykanimate.app.draw

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.panels.swatchColor
import com.stykanimate.engine.generated.BuildLine
import com.stykanimate.engine.generated.BuildPoint

/**
 * Rust's stage consumes the pointer. This layer draws only, in logical stage coordinates, once per changed snapshot.
 * It must not project world coordinates a second time when the viewport is panned, zoomed or fitted beside a sheet.
 */
@Composable
fun BuildGuides(modifier: Modifier = Modifier) {
    val core = LocalCore.current
    val c = StykTheme.colors
    val measurer = rememberTextMeasurer()
    val labelStyle = StykType.caption.copy(color = c.onPrimary)
    Canvas(modifier) {
        val b = core.build.value
        if (!b.active) return@Canvas
        fun point(x: Double, y: Double) = Offset(x.toFloat() * density, y.toFloat() * density)
        fun BuildPoint.at() = point(x, y)
        val dash = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx()))
        val thin = 1.5.dp.toPx()
        val stroke = if (b.strokeColor >= 0) swatchColor(b.strokeColor) else c.accent
        val width = (b.strokeWidth.toFloat() * density).coerceAtLeast(thin)
        fun label(at: Offset, value: String) {
            val text = measurer.measure(value, labelStyle)
            val pad = 5.dp.toPx()
            val x = (at.x + pad).coerceIn(0f, (size.width - text.size.width - pad * 2).coerceAtLeast(0f))
            val y = (at.y - text.size.height - 3 * pad).coerceIn(0f, (size.height - text.size.height - pad * 2).coerceAtLeast(0f))
            drawRoundRect(c.primary, Offset(x, y), androidx.compose.ui.geometry.Size(text.size.width + 2 * pad, text.size.height + 2 * pad),
                androidx.compose.ui.geometry.CornerRadius(pad))
            drawText(text, topLeft = Offset(x + pad, y + pad))
        }
        fun dot(at: Offset, active: Boolean) {
            val radius = if (active) 6.dp.toPx() else 4.dp.toPx()
            drawCircle(c.surface, radius + 1.5.dp.toPx(), at)
            drawCircle(if (active) c.accent else c.primary, radius, at)
        }
        fun guide(line: BuildLine, highlight: Boolean) {
            drawLine(if (highlight) c.accent.copy(alpha = .37f) else c.hold.copy(alpha = .65f),
                point(line.x1, line.y1), point(line.x2, line.y2), 5.dp.toPx(), StrokeCap.Round)
        }
        fun path(points: List<BuildPoint>, closed: Boolean, dashed: Boolean = false) {
            if (points.size < 2) return
            for (i in 0 until points.size - if (closed) 0 else 1) {
                val a = points[i].at()
                val z = points[(i + 1) % points.size].at()
                if (dashed || b.strokeWidth <= 0.0) drawLine(c.accent, a, z, thin, pathEffect = dash)
                else drawLine(stroke, a, z, width, StrokeCap.Round)
            }
        }
        clipRect {
            if (b.test) {
                b.testHandles.forEach { dot(point(it.x, it.y), it.selected) }
                return@clipRect
            }
            b.highlightLines.forEach { guide(it, true) }
            b.driven.forEach { guide(it, false) }
            path(b.path, b.closed)
            path(b.band, false)
            if (b.circleR > 0) drawCircle(stroke, b.circleR.toFloat() * density, point(b.circleX, b.circleY),
                style = Stroke(width, pathEffect = if (b.strokeWidth <= 0) dash else null))
            b.markers.forEach { dot(it.at(), it.on) }
            b.marks.forEach { dot(it.at(), true) }
            b.rings.forEach { drawCircle(c.accent, 9.dp.toPx(), it.at(), style = Stroke(thin)) }
            path(b.connector, false, dashed = true)
            if (b.connector.size >= 2) {
                label(b.connector.first().at(), "A")
                label(b.connector.last().at(), "B")
            }
            if (b.snapped.isNotEmpty()) {
                val at = point(b.snappedX, b.snappedY)
                drawCircle(c.accent, 10.dp.toPx(), at, style = Stroke(thin))
                label(at, b.snapped)
            }
        }
    }
}
