package com.stykanimate.app.shell

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerType
import androidx.compose.ui.input.pointer.pointerInput
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.engine.generated.Preferences
import com.stykanimate.engine.generated.StageHandle

/** The UI observes only; the engine owns pose, drag, edit steering, undo/redo and every stylus sample. */
internal class TapPair(private val timeout: Long, private val minTime: Long, private val slop: Float) {
    private var previous: Offset? = null
    private var up = 0L

    fun reset() { previous = null }

    fun accept(point: Offset, down: Long, end: Long): Boolean {
        val near = previous?.let { (point - it).getDistance() <= slop } == true
        if (near && down - up in minTime..timeout) {
            reset()
            return true
        }
        previous = point
        up = end
        return false
    }
}

/**
 * Two points farther than the engine's tap slop navigate empty space. The native touch controller ignores Zoom and
 * Pan while the same fingers simultaneously stretch or twist a figure. Keep the first stationary point as anchor
 * until the pair actually moves, then send only per-event deltas. A pair that closes to zero never generates NaN.
 */
internal class ViewPinch(private val slop: Float) {
    var center = Offset.Zero
        private set
    var delta = Offset.Zero
        private set
    var factor = 1f
        private set
    private var startA = Offset.Zero
    private var startB = Offset.Zero
    private var distance = 0f
    private var lastCenter = Offset.Zero
    private var active = false

    fun reset() {
        distance = 0f
        active = false
        delta = Offset.Zero
        factor = 1f
    }

    fun move(a: Offset, b: Offset): Boolean {
        val span = (a - b).getDistance()
        if (!span.isFinite() || span < 1f) { reset(); return false }
        val midpoint = (a + b) * .5f
        if (distance == 0f) {
            startA = a
            startB = b
            distance = span
            lastCenter = midpoint
            return false
        }
        if (!active && maxOf((a - startA).getDistance(), (b - startB).getDistance()) <= slop) return false
        active = true
        center = lastCenter
        delta = midpoint - lastCenter
        factor = (span / distance).coerceIn(.25f, 4f)
        lastCenter = midpoint
        distance = span
        return factor != 1f || delta != Offset.Zero
    }
}

/** Do not also trigger Fit when a repeated tap belongs to one of the visible joint controls. This only
 * reserves their drawn touch surfaces; which joint, if any, to select is the bounded core pick's decision. */
internal fun jointControlAt(marks: List<StageHandle>, x: Float, y: Float): Boolean = marks.any { mark ->
    val dx = x - mark.x
    val dy = y - mark.y
    val touch = maxOf(24.0, mark.radius)
    dx * dx + dy * dy < touch * touch
}

/**
 * Watch down on the initial pass, then handle turns on the final pass: the SurfaceView sends each raw motion first.
 * Never consume, replay, or resample a MotionEvent. Wait for *all* fingers to lift
 * before classifying a tap. Drags never allocate per-move collections or run a command on this path.
 */
@Composable
internal fun Modifier.observeStageTaps(): Modifier {
    val core = LocalCore.current
    val desk = LocalDesk.current
    val haptics = LocalHaptics.current
    val overlays = LocalOverlays.current
    return pointerInput(core, desk, haptics, overlays) {
        val config = viewConfiguration
        val pair = TapPair(config.doubleTapTimeoutMillis, config.doubleTapMinTimeMillis, config.touchSlop * 3f)
        val pinch = ViewPinch(maxOf(15f * density, config.touchSlop))
        val ids = LongArray(4)
        val start = FloatArray(8)
        awaitEachGesture {
            val first = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            pinch.reset()
            ids[0] = first.id.value
            start[0] = first.position.x
            start[1] = first.position.y
            var seen = 1
            var moved = false
            var fingers = 1
            var touchOnly = first.type == PointerType.Touch
            var end = first.uptimeMillis
            do {
                val event = awaitPointerEvent(PointerEventPass.Final)
                var pressed = 0
                for (i in event.changes.indices) {
                    val change = event.changes[i]
                    if (change.pressed) pressed++
                    if (change.type != PointerType.Touch) touchOnly = false
                    if (!moved) {
                        var index = 0
                        while (index < seen && ids[index] != change.id.value) index++
                        if (index == seen) {
                            if (seen == ids.size) moved = true
                            else {
                                ids[seen] = change.id.value
                                start[seen * 2] = change.position.x
                                start[seen * 2 + 1] = change.position.y
                                seen++
                            }
                        } else {
                            val origin = Offset(start[index * 2], start[index * 2 + 1])
                            if ((change.position - origin).getDistance() > config.touchSlop) moved = true
                        }
                    }
                    end = maxOf(end, change.uptimeMillis)
                }
                fingers = maxOf(fingers, pressed)
                if (fingers == 2 && pressed == 2 && touchOnly && event.changes.size == 2) {
                    if (pinch.move(event.changes[0].position, event.changes[1].position)) {
                        moved = true
                        if (pinch.factor != 1f) core.zoom(pinch.factor, pinch.center.x / density, pinch.center.y / density)
                        if (pinch.delta != Offset.Zero) core.pan(pinch.delta.x / density, pinch.delta.y / density)
                    }
                } else pinch.reset()
            } while (pressed > 0)

            val duration = end - first.uptimeMillis
            if (moved || !touchOnly || overlays.top != null) {
                pair.reset()
                return@awaitEachGesture
            }
            val settings = core.settings.value
            val animate = core.stage.value.workspace == 0
            val selected = core.selection.value.figures > 0 || core.selection.value.joint >= 0
            if (fingers == 1 && animate && duration <= 260 && Preferences.GESTURE_DOUBLE_TAP_FIT.of(settings)) {
                if (pair.accept(first.position, first.uptimeMillis, end)) {
                    if (Preferences.GESTURE_TAP_CYCLE.of(settings) &&
                        jointControlAt(core.stage.value.handles, first.position.x / density, first.position.y / density)
                    ) return@awaitEachGesture
                    val fit = if (selected && core.command("zoom-selection").enabled) "zoom-selection" else "zoom-reset"
                    if (core.command(fit).enabled) { core.run(fit); haptics.tick() }
                }
            } else {
                pair.reset()
                when {
                    fingers == 4 && duration <= 360 && Preferences.GESTURE_FOUR_FINGER_TAP.of(settings) -> {
                        desk.focused = !desk.focused
                        haptics.confirm()
                    }
                    fingers == 1 && animate && duration >= config.longPressTimeoutMillis && !core.playhead.value.playing -> {
                        val menu = if (selected) Overlay.Sheet("panels", "properties") else Overlay.Sheet("add")
                        overlays.show(menu)
                        haptics.longPress()
                    }
                }
            }
        }
    }
}
