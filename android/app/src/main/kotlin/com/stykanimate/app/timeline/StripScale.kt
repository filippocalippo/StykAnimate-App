package com.stykanimate.app.timeline

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text

/** Only a genuine two-finger pinch changes scale. Adding a finger to a hold remains a plain cancellation. */
internal fun Modifier.pinchStrip(view: StripView): Modifier = pointerInput(view) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        var span = 0f
        var center = 0f
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            if (view.preview != null || event.changes.size > 2 || event.changes.any { !it.pressed }) break
            if (event.changes.size != 2) continue
            val left = event.changes[0].position
            val right = event.changes[1].position
            val distance = (right - left).getDistance()
            val x = (left.x + right.x) / 2f
            if (distance < 12.dp.toPx()) break
            event.changes.forEach { it.consume() }
            if (span > 0f) view.zoom(distance / span, center, x)
            span = distance
            center = x
        }
    }
}

/** A screen reader can adjust scale without a pinch. Keep the current frame as the pivot if visible. */
@Composable
internal fun Modifier.zoomActions(view: StripView): Modifier {
    val core = LocalCore.current
    val closer = text("app.zoomIn")
    val farther = text("app.zoomOut")
    val reset = text("common.reset") + " · " + text("timeline.zoomTools")
    fun pivot(): Float {
        val x = view.x(core.playhead.value.tick + 0.5)
        return if (x in 0f..view.width) x else view.width / 2f
    }
    return semantics {
        customActions = listOf(
            CustomAccessibilityAction(closer) { view.zoom(1.5f, pivot()) },
            CustomAccessibilityAction(farther) { view.zoom(1f / 1.5f, pivot()) },
            CustomAccessibilityAction(reset) { view.resetZoom(core.playhead.value.tick.toInt()) },
        )
    }
}
