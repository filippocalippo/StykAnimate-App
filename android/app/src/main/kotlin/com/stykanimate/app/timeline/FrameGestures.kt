package com.stykanimate.app.timeline

import androidx.compose.foundation.gestures.ScrollableDefaults
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.semantics.ScrollAxisRange
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.horizontalScrollAxisRange
import androidx.compose.ui.semantics.scrollBy
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.engine.generated.Preferences
import kotlin.math.abs
import kotlin.math.sign
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** Only a horizontal swipe scrubs. Cancel restores the original position. */
@Composable
internal fun Modifier.scrub(view: StripView): Modifier {
    val core = LocalCore.current
    return pointerInput(core, view) {
        awaitEachGesture {
            val down = awaitFirstDown()
            val original = core.playhead.value
            if (view.total <= 0 || view.tickAt(down.position.x) !in 0 until view.total) return@awaitEachGesture
            var moved = false
            var complete = false
            var last = -1
            try {
                while (true) {
                    val event = awaitPointerEvent()
                    val change = event.changes.singleOrNull() ?: break
                    if (change.id != down.id || change.isConsumed) break
                    val delta = change.position - down.position
                    if (!moved && delta.getDistance() > viewConfiguration.touchSlop) {
                        if (abs(delta.y) >= abs(delta.x)) break
                        moved = true
                    }
                    val up = change.changedToUp() && event.type == PointerEventType.Release
                    if (!change.pressed && !up) break
                    if (moved || up) {
                        val tick = view.seekTick(if (moved) change.position.x else down.position.x)
                        change.consume()
                        if (tick != last && core.playhead.value.document == original.document) {
                            core.seek(tick.toDouble())
                            last = tick
                        }
                    }
                    if (up) {
                        complete = true
                        break
                    }
                }
            } finally {
                val now = core.playhead.value
                if (!complete && last >= 0 && !original.playing && now.document == original.document && now.total == original.total) {
                    core.seek(original.tick)
                }
            }
        }
    }
}

private enum class CardMotion { Waiting, Pan, Resize, Flick }

/** Pan and resize share one gesture owner. Only a deliberate, single-finger release can edit. */
@Composable
internal fun Modifier.cardGestures(view: StripView, scroll: ScrollableState): Modifier {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val haptics = LocalHaptics.current
    val fling = ScrollableDefaults.flingBehavior()
    val label = text("sheetFilmstrip.animationFrames")
    val menu = text("timeline.menu")
    return semantics {
        contentDescription = label
        horizontalScrollAxisRange = ScrollAxisRange({ view.scroll.toFloat() }, { view.scrollLimit.toFloat() })
        scrollBy { x, _ -> x.isFinite() && view.preview == null && view.pan(-x) != 0f }
        onClick(menu) {
            val sheet = core.timeline.value
            val target = FrameTarget.from(sheet, core.editor.value)
            if (target.current(sheet)) {
                if (core.playhead.value.playing) core.play()
                target.show(overlays)
                true
            } else false
        }
    }.pointerInput(core, view, overlays, haptics, scroll, fling) {
        coroutineScope {
            var inertia: Job? = null
            awaitEachGesture {
                val down = awaitFirstDown()
                inertia?.cancel()
                val sheet = core.timeline.value
                if (!sheet.ready || view.total <= 0) return@awaitEachGesture
                val x = down.position.x
                val plus = view.onPlus(x)
                val card = core.strip.value.cards.atTick(if (plus) view.total - 1 else view.tickAt(x))
                val target = card?.let { FrameTarget.from(sheet, it) }
                val playing = core.playhead.value.playing
                val grip = !plus && card != null && card.index == core.editor.value.frame && !playing &&
                    core.command(CardAction.Hold.command).enabled &&
                    view.x(card.end) - view.x(card.tick) >= 30.dp.toPx() &&
                    down.position.y >= size.height * 0.43f && view.x(card.end) - x <= 21.dp.toPx()
                val flicks = !plus && !playing && Preferences.GESTURE_FLICK.of(core.settings.value)
                val speed = VelocityTracker()
                speed.addPosition(down.uptimeMillis, down.position)
                var mode = CardMotion.Waiting
                var previous = x
                val deadline = down.uptimeMillis + viewConfiguration.longPressTimeoutMillis
                var remaining = viewConfiguration.longPressTimeoutMillis
                down.consume()
                try {
                    while (true) {
                        val event = if (mode == CardMotion.Waiting) {
                            withTimeoutOrNull(remaining.coerceAtLeast(1L)) { awaitPointerEvent() }
                        } else awaitPointerEvent()
                        if (event == null) {
                            if (!plus && target != null && target.current(core.timeline.value)) {
                                haptics.longPress()
                                target.send(core, CardAction.Select)
                                target.show(overlays)
                            }
                            break
                        }
                        val point = event.changes.singleOrNull() ?: break
                        if (point.id != down.id || point.isConsumed) break
                        val up = point.changedToUp() && event.type == PointerEventType.Release
                        if (!point.pressed && !up) break
                        remaining = deadline - point.uptimeMillis
                        val delta = point.position - down.position
                        val slop = viewConfiguration.touchSlop
                        if (mode == CardMotion.Waiting && delta.getDistance() > slop) {
                            mode = when {
                                grip && abs(delta.x) > abs(delta.y) -> CardMotion.Resize
                                abs(delta.x) > abs(delta.y) -> CardMotion.Pan
                                flicks && abs(delta.y) > 2f * abs(delta.x) -> CardMotion.Flick
                                else -> break
                            }
                            previous += sign(delta.x) * slop
                        }
                        point.consume()
                        if (mode == CardMotion.Pan) {
                            speed.addPosition(point.uptimeMillis, point.position)
                            view.pan(point.position.x - previous)
                            previous = point.position.x
                            if (up) {
                                val velocity = speed.calculateVelocity().x
                                if (velocity.isFinite() && abs(velocity) > 50f * view.density) {
                                    inertia = launch { scroll.scroll { with(fling) { performFling(velocity) } } }
                                }
                                break
                            }
                            continue
                        }
                        if (target == null || !target.current(core.timeline.value)) break
                        if (mode == CardMotion.Resize) {
                            if (point.position.y !in -size.height.toFloat()..size.height * 2f) break
                            val frames = proposedHold(target.hold, delta.x, view.pixelsPerFrame)
                            if (frames != view.preview?.frames) {
                                view.preview = HoldPreview(target, frames)
                                haptics.tick()
                            }
                            if (up) {
                                if (frames != target.hold && target.send(core, CardAction.Hold, frames)) haptics.confirm()
                                break
                            }
                        } else if (up) {
                            val action = when {
                                mode == CardMotion.Flick -> flickAction(flicks, delta.x / view.density, delta.y / view.density, point.uptimeMillis - down.uptimeMillis)
                                plus -> CardAction.Duplicate
                                else -> CardAction.Select
                            }
                            when (action) {
                                CardAction.Select -> target.send(core, action)
                                CardAction.Duplicate -> if (target.send(core, action)) haptics.confirm()
                                CardAction.Delete -> if (core.editor.value.frames > 1 && core.command("delete-frame").enabled) {
                                    haptics.tick()
                                    target.show(overlays, confirmDelete = true)
                                } else haptics.reject()
                                else -> Unit
                            }
                            break
                        }
                    }
                } finally {
                    view.preview = null
                }
            }
        }
    }
}
