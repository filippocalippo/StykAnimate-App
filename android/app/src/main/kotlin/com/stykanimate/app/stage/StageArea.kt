package com.stykanimate.app.stage

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.GestureLabel
import com.stykanimate.app.design.MessageBand
import com.stykanimate.app.design.MessageTone
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.shell.Form
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.WindowLayout

/**
 * The height the stage asks for at [width] (the mockup's "the stage is sized to the artboard"): the artboard at the full
 * width with the core's margins, the message band above it and the pill band below it (upright). Presentation geometry of
 * the window, from the canvas's size the facts give.
 */
fun stagePreferredHeight(width: Dp, canvasWidth: Int, canvasHeight: Int, layout: WindowLayout): Dp {
    val aspect = if (canvasWidth > 0 && canvasHeight > 0) canvasHeight.toFloat() / canvasWidth else 9f / 16f
    // The core fits the artboard inside its viewport's margins (stage::view::Viewport::insets: 28 at the sides, 24 above and below).
    val artboard = (width - 56.dp) * aspect + 48.dp
    return if (layout.upright) StykSize.messageBand + artboard + StykSize.pillBand else artboard
}

/**
 * The stage's area: upright, the message band, the stage's surface and the pill band under it (so messages and the
 * selection's tools never cover the animation); on a screen on its side the surface fills it and the pill stands in the
 * artboard's side margin. The gesture label floats beside the fingers.
 */
@Composable
fun StageArea() {
    val layout = LocalWindowLayout.current
    val colors = StykTheme.colors
    Box(Modifier.fillMaxSize().background(colors.stage)) {
        if (layout.upright) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.fillMaxWidth().height(StykSize.messageBand), contentAlignment = Alignment.Center) {
                    StageDots(Modifier.fillMaxSize())
                    Messages()
                }
                StageHost(Modifier.fillMaxWidth().weight(1f))
                Box(Modifier.fillMaxWidth().height(StykSize.pillBand), contentAlignment = Alignment.Center) {
                    StageDots(Modifier.fillMaxSize())
                    Pill()
                }
            }
        } else {
            StageHost(Modifier.fillMaxSize())
            Box(Modifier.align(Alignment.TopCenter).padding(top = 4.dp)) { Messages() }
            Box(Modifier.align(if (layout.leftHand) Alignment.CenterStart else Alignment.CenterEnd).padding(horizontal = 10.dp)) { Pill(vertical = layout.form == Form.PHONE_SIDE) }
        }
        Gesture()
    }
}

/** The dotted ground around the artboard (`--stage-dot`), where the surface does not reach. */
@Composable
private fun StageDots(modifier: Modifier) {
    val dot = StykTheme.colors.stageDot
    Canvas(modifier) {
        val step = 24.dp.toPx()
        val radius = 1.dp.toPx()
        var y = step / 2
        while (y < size.height) {
            var x = step / 2
            while (x < size.width) {
                drawCircle(dot, radius, Offset(x, y))
                x += step
            }
            y += step
        }
    }
}

/** The notice on show (the first of the `notices` facts) in the band above the artboard. */
@Composable
private fun Messages() {
    val core = LocalCore.current
    val notice = core.notices.value.notices.firstOrNull()
    MessageBand(
        text = notice?.let { listOf(it.title, it.text).filter(String::isNotEmpty).joinToString(" · ") },
        tone = MessageTone.of(notice?.tone ?: 0),
        onDismiss = notice?.takeIf { it.dismissible }?.let { { core.dismissNotice(it.id) } },
    )
}

/**
 * The label beside the fingers while the core steers a drag (the `editor` facts: what it does and by how much, where the
 * pointer is in the stage's points). Placed over the stage's surface, which starts under the message band upright.
 */
@Composable
private fun Gesture() {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val editor = core.editor.value
    val density = androidx.compose.ui.platform.LocalDensity.current
    val top = if (layout.upright) with(density) { StykSize.messageBand.toPx() } else 0f
    GestureLabel(editor.gesture.ifEmpty { null }, Offset(editor.gestureX * density.density, editor.gestureY * density.density + top))
}
