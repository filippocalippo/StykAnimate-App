package com.stykanimate.app.stage

import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.StykTheme

/**
 * Draw only the marks Rust projected for the *displayed* picture. No Compose nodes per joint, no duplicate hit map,
 * and no pointer modifier on the overlay: even a drag starting on the rim goes directly to the SurfaceView.
 * The engine controls colour, visibility, radius and density culling. Rings keep IK and fixed joints legible even
 * with the same fill on the artwork. A connector is a diamond; the figure origin has a dot at its centre.
 */
@Composable
internal fun HandleOverlay(modifier: Modifier) {
    val core = LocalCore.current
    val accent = StykTheme.colors.accent
    val outlined = core.settings.value.applied.none { it.key == "outlineHandles" && it.value == "false" }
    Canvas(modifier) {
        val marks = core.stage.value.handles
        if (marks.isEmpty() || core.playhead.value.playing) return@Canvas
        val edge = 1.dp.toPx()
        val keyline = Color(0x730C0D12)
        val ring = Stroke(1.5.dp.toPx())
        clipRect {
            for (i in marks.indices) {
                val mark = marks[i]
                val center = Offset(mark.x.toFloat() * density, mark.y.toFloat() * density)
                val radius = mark.radius.toFloat() * density
                if (!radius.isFinite() || radius <= 0f || !center.x.isFinite() || !center.y.isFinite()) continue
                val padding = radius + 5f * edge
                if (center.x < -padding || center.x > size.width + padding ||
                    center.y < -padding || center.y > size.height + padding) continue
                val fill = Color(mark.color or 0xff000000.toInt())
                val dot = if (mark.selected && !outlined) radius + edge else radius
                val halo = if (!outlined) dot else radius + if (mark.selected) 1.5f * edge else .8f * edge
                if (mark.connector) {
                    rotate(45f, center) {
                        if (outlined) drawRect(Color.White, center - Offset(halo, halo), Size(halo * 2, halo * 2))
                        drawRect(fill, center - Offset(dot, dot), Size(dot * 2, dot * 2))
                    }
                } else {
                    if (outlined) {
                        drawCircle(keyline, halo + .65f * edge, center)
                        drawCircle(Color.White, halo, center)
                    }
                    drawCircle(fill, dot, center)
                    if (mark.fixed || mark.root) drawCircle(Color.White, radius * (if (mark.root) .36f else .59f), center)
                }
                if (mark.ik) drawCircle(accent, halo + edge * 2f, center, style = ring)
            }
        }
    }
}
