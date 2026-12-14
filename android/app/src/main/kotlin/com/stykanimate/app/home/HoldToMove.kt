package com.stykanimate.app.home

import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import com.stykanimate.app.design.LocalHaptics

/**
 * How one thing of Home answers a finger (the mockup's grammar): a tap runs [onTap]; a hold answers at once with its menu
 * where the finger is ([onHold], in the root's pixels); keeping the finger down and moving past the slop moves the thing
 * ([onMoveStart], [onMove] with the finger in the root's pixels, then [onMoveEnd] or [onMoveCancel]). A hold alone never
 * moves anything. A plain drag scrolls the page, as it does everywhere else. A screen reader gets the same as actions.
 */
internal fun Modifier.holdToMove(
    label: String,
    holdLabel: String,
    onTap: () -> Unit,
    onHold: (Offset) -> Unit,
    onMoveStart: (Offset) -> Unit = {},
    onMove: (Offset) -> Unit = {},
    onMoveEnd: () -> Unit = {},
    onMoveCancel: () -> Unit = {},
): Modifier = composed {
    val haptics = LocalHaptics.current
    // Project data can update while a card keeps its stable grid key. Never send a later tap to the old project.
    val tap by rememberUpdatedState(onTap)
    val hold by rememberUpdatedState(onHold)
    val start by rememberUpdatedState(onMoveStart)
    val drag by rememberUpdatedState(onMove)
    val finish by rememberUpdatedState(onMoveEnd)
    val cancel by rememberUpdatedState(onMoveCancel)
    var origin by remember { mutableStateOf(Offset.Zero) }
    var middle by remember { mutableStateOf(Offset.Zero) }
    this
        .onGloballyPositioned { coordinates ->
            origin = coordinates.positionInRoot()
            middle = Offset(coordinates.size.width / 2f, coordinates.size.height / 2f)
        }
        .pointerInput(Unit) {
            detectTapGestures(onTap = { tap() }, onLongPress = { at -> haptics.longPress(); hold(origin + at) })
        }
        .pointerInput(Unit) {
            var moving = false
            var travelled = Offset.Zero
            detectDragGesturesAfterLongPress(
                onDragStart = {
                    moving = false
                    travelled = Offset.Zero
                },
                onDrag = { change, delta ->
                    change.consume()
                    travelled += delta
                    if (!moving && travelled.getDistance() > viewConfiguration.touchSlop) {
                        moving = true
                        start(origin + change.position)
                    }
                    if (moving) drag(origin + change.position)
                },
                onDragEnd = { if (moving) finish() },
                onDragCancel = { if (moving) cancel() },
            )
        }
        .semantics {
            role = Role.Button
            contentDescription = label
            onClick { tap(); true }
            onLongClick(holdLabel) { hold(origin + middle); true }
        }
}
