package com.stykanimate.app.timeline

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.shell.LocalOverlays
import kotlin.math.abs

/**
 * A normal drag (in either direction) stays with the two scrollable containers. Only movement
 * after the long-press tick takes ownership, so scrolling never picks up a key. Release without
 * movement still opens the same accessible sheet as a tap on an already selected key.
 */
@Composable
internal fun Modifier.trackGestures(view: StripView, id: String, onSelect: (Int, Boolean) -> Unit): Modifier {
    val core = LocalCore.current
    val haptics = LocalHaptics.current
    val overlays = LocalOverlays.current
    val select by rememberUpdatedState(onSelect)
    return pointerInput(view, id, core, haptics, overlays) {
        awaitEachGesture {
            val down = awaitFirstDown()
            val at = view.tickAt(down.position.x)
            val sheet = core.timeline.value
            val start = TrackDrag.start(sheet, id, at, down.position.x) ?: return@awaitEachGesture
            down.consume()
            val ended = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                while (true) {
                    val event = awaitPointerEvent()
                    val point = event.changes.singleOrNull() ?: break
                    if (point.id != down.id || point.isConsumed) break
                    if ((point.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                    if (!point.pressed) {
                        if (point.changedToUp() && event.type == PointerEventType.Release && start.current(core.timeline.value)) {
                            point.consume()
                            select(at, sheet.selectionStart == at && sheet.selectionEnd == at && sheet.window.any { it.id == id && it.selected })
                        }
                        break
                    }
                }
                true
            }
            if (ended == true || !start.current(core.timeline.value)) return@awaitEachGesture
            haptics.longPress()
            try {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    val point = event.changes.singleOrNull() ?: break
                    if (point.id != down.id || point.isConsumed || !start.current(core.timeline.value)) break
                    val up = point.changedToUp() && event.type == PointerEventType.Release
                    if (!point.pressed && !up) break
                    val delta = point.position - down.position
                    val x = point.position.x
                    val old = view.drag
                    if (old == null && delta.getDistance() <= viewConfiguration.touchSlop) {
                        if (up) {
                            point.consume()
                            select(at, true)
                            break
                        }
                        continue
                    }
                    if (old == null && abs(delta.y) >= abs(delta.x)) break
                    if (core.stage.value.workspace != 0 || core.playhead.value.playing) break
                    if (point.position.y !in -size.height.toFloat()..size.height * 2f) break
                    point.consume()
                    val preview = start.moved(view.seekTick(x), x, view.total)
                    if (up) {
                        if (preview.drop(core, overlays)) haptics.confirm()
                        break
                    }
                    if (preview.through != (old?.through ?: at)) haptics.tick()
                    view.drag = preview
                }
            } finally {
                view.drag = null
            }
        }
    }
}
