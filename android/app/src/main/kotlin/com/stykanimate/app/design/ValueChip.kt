package com.stykanimate.app.design

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * What a value chip tells its owner, which turns it into the core's edit (a Properties row's `editProperty` with phases
 * begin 0, preview 1, commit 2, cancel 3). The chip computes no value of the document: it reports how far the finger went,
 * in [ValueChip]'s steps, and the core applies, clamps and records it.
 */
sealed interface ValueEdit {
    /** A drag began: the core remembers the value to go back to. */
    data object Begin : ValueEdit

    /** The drag moved: [value] is the start value plus the steps the finger travelled (finer as it rises). */
    data class Preview(val value: Double) : ValueEdit

    /** The drag ended, or a value was typed on the number pad: one undo step. */
    data class Commit(val value: Double) : ValueEdit

    /** The drag was taken back (a second finger, the system): the value as it was. */
    data object Cancel : ValueEdit
}

private const val PENDING = 0
private const val TAPPED = 1
private const val MOVED = 2
private const val HELD = 3
private const val RELEASE_TO_PARENT = 4

/** A mostly vertical swipe belongs to the surrounding panel; never arm a scrub on that motion. */
internal fun chipShouldScrub(dx: Float, dy: Float): Boolean = kotlin.math.abs(dx) > kotlin.math.abs(dy)

/** How much finer a drag gets as the finger rises above the chip: ×1, ×½, ×⅕, ×1/20 (the mockup's `values.js`). */
internal fun fineness(raisedDp: Float): Double = when {
    raisedDp < 40f -> 1.0
    raisedDp < 100f -> 0.5
    raisedDp < 170f -> 0.2
    else -> 0.05
}

private fun finenessLabel(factor: Double): String = when (factor) {
    1.0 -> ""
    0.5 -> "×½"
    0.2 -> "×⅕"
    else -> "×1/20"
}

/**
 * Every number of the app is a chip (`.vchip`): its [label] and its [text] as the core formats it. **Drag sideways** to
 * change it (one [step] per 8 dp, finer as the finger rises, shown beside it), **tap** for the number pad ([onTap]),
 * **hold** for its menu: reset, copy, paste ([onLongPress]). [value] is the number the drag starts from.
 */
@Composable
fun ValueChip(
    label: String,
    text: String,
    value: Double,
    onEdit: (ValueEdit) -> Unit,
    onTap: () -> Unit,
    modifier: Modifier = Modifier,
    step: Double = 1.0,
    enabled: Boolean = true,
    compact: Boolean = false,
    onLongPress: (() -> Unit)? = null,
    leading: @Composable (() -> Unit)? = null,
) {
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    val density = LocalDensity.current
    val slop = LocalViewConfiguration.current.touchSlop
    val longPressMillis = LocalViewConfiguration.current.longPressTimeoutMillis
    var scrubbing by remember { mutableStateOf(false) }
    var fine by remember { mutableStateOf(1.0) }
    val edit by rememberUpdatedState(onEdit)
    val tap by rememberUpdatedState(onTap)
    val hold by rememberUpdatedState(onLongPress)
    val start by rememberUpdatedState(value)
    val background by animateColorAsState(if (scrubbing) colors.selected else colors.sunken, tween(StykMotion.QUICK), label = "value chip")
    val shape = RoundedCornerShape(if (compact) 24.dp else StykRadius.chip)
    Box(
        modifier
            .defaultMinSize(minWidth = if (compact) 70.dp else 0.dp, minHeight = if (compact) StykSize.touch else StykSize.valueChipHeight)
            .clip(shape)
            .background(background)
            .then(if (scrubbing) Modifier.border(2.dp, colors.accentLine, shape) else Modifier)
            .alpha(if (enabled) 1f else 0.35f)
            .semantics {
                contentDescription = label
                stateDescription = text
                if (enabled) onClick { tap(); true } else disabled()
            }
            .then(
                if (!enabled) Modifier else Modifier.pointerInput(step, label) {
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val origin = down.position
                        // Claim horizontal intent only. A second pointer, a parent that already scrolled or a
                        // vertical swipe must not turn a pass through a long panel into document edits.
                        val outcome = withTimeoutOrNull(longPressMillis) {
                            var result = PENDING
                            while (result == PENDING) {
                                val event = awaitPointerEvent(PointerEventPass.Main)
                                val change = event.changes.firstOrNull { it.id == down.id }
                                result = when {
                                    change == null || change.isConsumed || event.changes.any { it.id != down.id && it.pressed } -> RELEASE_TO_PARENT
                                    !change.pressed -> TAPPED
                                    (change.position - origin).getDistance() <= slop -> PENDING
                                    !chipShouldScrub(change.position.x - origin.x, change.position.y - origin.y) -> RELEASE_TO_PARENT
                                    else -> { change.consume(); MOVED }
                                }
                            }
                            result
                        } ?: HELD
                        if (outcome == RELEASE_TO_PARENT) return@awaitEachGesture
                        if (outcome == TAPPED) { tap(); return@awaitEachGesture }
                        if (outcome == HELD) {
                            if (hold != null) { haptics.longPress(); hold?.invoke() } else tap()
                            return@awaitEachGesture
                        }
                        scrubbing = true
                        val notify = edit
                        var committed = false
                        try {
                            notify(ValueEdit.Begin)
                            val from = start
                            var travelled = 0.0
                            var steps = 0L
                            while (true) {
                                val event = awaitPointerEvent(PointerEventPass.Main)
                                val change = event.changes.firstOrNull { it.id == down.id }
                                if (change == null || change.isConsumed || event.changes.any { it.id != down.id && it.pressed }) break
                                val raised = with(density) { (origin.y - change.position.y).coerceAtLeast(0f).toDp().value }
                                fine = fineness(raised)
                                travelled += with(density) { change.positionChange().x.toDp().value } / 8.0 * fine
                                change.consume()
                                val next = kotlin.math.round(travelled).toLong()
                                if (next != steps) { steps = next; haptics.tick() }
                                val current = from + travelled * step
                                if (!change.pressed) {
                                    committed = true
                                    notify(ValueEdit.Commit(current))
                                    break
                                }
                                notify(ValueEdit.Preview(current))
                            }
                        } finally {
                            if (!committed) notify(ValueEdit.Cancel)
                            scrubbing = false
                            fine = 1.0
                        }
                    }
                },
            )
            .padding(horizontal = if (compact) 12.dp else 14.dp),
        contentAlignment = Alignment.CenterStart,
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically)) {
            Text(label, style = if (compact) StykType.chipLabel.copy(fontSize = StykType.chipLabel.fontSize * 0.875f) else StykType.chipLabel, color = colors.text3, maxLines = 1)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                leading?.invoke()
                Text(text, style = if (compact) StykType.chipValue.copy(fontSize = StykType.chipValue.fontSize * 0.78f) else StykType.chipValue, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (scrubbing && fine < 1.0) {
            Text(
                finenessLabel(fine),
                style = StykType.caption,
                color = colors.onPrimary,
                modifier = Modifier.align(Alignment.TopEnd).padding(top = 4.dp).clip(RoundedCornerShape(50)).background(colors.primary).padding(horizontal = 8.dp, vertical = 2.dp),
            )
        }
    }
}

/** A colour's place in a chip (`.sw`): the swatch the colour picker's entry point shows. */
@Composable
fun Swatch(color: Color, modifier: Modifier = Modifier) {
    val colors = StykTheme.colors
    Box(modifier.size(22.dp).clip(RoundedCornerShape(7.dp)).background(color).border(1.dp, colors.ring, RoundedCornerShape(7.dp)))
}

/**
 * The colour picker's entry point (`.vchip.swatch`): a chip with the colour's swatch and its name or hex as the core gives
 * it; a tap opens the picker ([onOpen]), a hold its menu. The picker itself belongs to the Panels task.
 */
@Composable
fun ColorEntry(label: String, color: Color, text: String, onOpen: () -> Unit, modifier: Modifier = Modifier, onLongPress: (() -> Unit)? = null, compact: Boolean = false) {
    val colors = StykTheme.colors
    Row(
        modifier
            .defaultMinSize(minWidth = if (compact) 70.dp else 0.dp, minHeight = if (compact) StykSize.touch else StykSize.valueChipHeight)
            .clip(RoundedCornerShape(if (compact) 24.dp else StykRadius.chip))
            .background(colors.sunken)
            .press(onOpen, onLongPress, true, label)
            .semantics { stateDescription = text }
            .padding(horizontal = if (compact) 12.dp else 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Swatch(color)
        if (!compact) {
            Column {
                Text(label, style = StykType.chipLabel, color = colors.text3, maxLines = 1)
                Text(text, style = StykType.chipValue.copy(fontSize = StykType.chipValue.fontSize * 0.78f), color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}
