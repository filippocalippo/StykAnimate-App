package com.stykanimate.app.draw

import android.graphics.Matrix
import android.graphics.Paint
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.panels.swatchColor
import com.stykanimate.app.panels.workerPicture

/** The worker retains the actual mask and tiles. Only the gesture, outline and affine picture placement stream to UI. */
@Composable
fun DrawGuides(modifier: Modifier = Modifier) {
    val core = LocalCore.current
    val accent = StykTheme.colors.accent
    val token by remember(core) {
        derivedStateOf { core.properties.value.drawBar.firstOrNull()?.selection?.firstOrNull()?.preview?.firstOrNull()?.id ?: 0L }
    }
    val ghost = workerPicture(0, token)
    val paint = remember { Paint(Paint.ANTI_ALIAS_FLAG) }
    val matrix = remember { Matrix() }
    val values = remember { FloatArray(9).apply { this[8] = 1f } }
    Canvas(modifier) {
        val bar = core.properties.value.drawBar.firstOrNull() ?: return@Canvas
        val mask = bar.selection.firstOrNull()
        if (bar.ink.isEmpty() && mask == null) return@Canvas
        clipRect {
            // Bounded immediate pressure feedback while the exact brush/shape worker result is still in flight.
            bar.ink.forEach { path ->
                val color = if (path.erase) Color.White else swatchColor(path.color)
                var previous = Offset.Unspecified
                var width = 0f
                path.points.forEachIndexed { index, point ->
                    val at = Offset(point.x * density, point.y * density)
                    val radius = point.radius * density
                    val tint = color.copy(alpha = point.opacity.coerceIn(0f, 1f) * if (path.erase) .64f else 1f)
                    if (index == 0) drawCircle(tint, radius, at)
                    else drawLine(tint, previous, at, width + radius, cap = StrokeCap.Round)
                    previous = at
                    width = radius
                }
            }
            if (mask != null && mask.lines.isNotEmpty()) {
                val image = mask.preview.firstOrNull()
                if (mask.moved && ghost != null && image != null && image.id == token) {
                    values[0] = image.ux.toFloat() * density / ghost.width
                    values[1] = image.vx.toFloat() * density / ghost.height
                    values[2] = image.ox.toFloat() * density
                    values[3] = image.uy.toFloat() * density / ghost.width
                    values[4] = image.vy.toFloat() * density / ghost.height
                    values[5] = image.oy.toFloat() * density
                    matrix.setValues(values)
                    paint.alpha = if (mask.pasting) 230 else 190
                    paint.isFilterBitmap = !mask.nearest
                    drawIntoCanvas { it.nativeCanvas.drawBitmap(ghost.asAndroidBitmap(), matrix, paint) }
                }
                val dash = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx()))
                val color = if (mask.pending) accent else Color.White
                val outline = Color.Black.copy(alpha = .85f)
                mask.lines.forEach { edge ->
                    val from = Offset(edge.x1.toFloat() * density, edge.y1.toFloat() * density)
                    val to = Offset(edge.x2.toFloat() * density, edge.y2.toFloat() * density)
                    drawLine(outline, from, to, 2.5.dp.toPx())
                    drawLine(color, from, to, 1.5.dp.toPx(), pathEffect = dash)
                }
            }
        }
    }
}
