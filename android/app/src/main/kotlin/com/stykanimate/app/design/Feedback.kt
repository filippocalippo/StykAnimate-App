package com.stykanimate.app.design

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.layout
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp

/**
 * The label beside the fingers while a gesture acts (`.hud`): what it does and by how much ("−44°", "Stretch 112%", "Let
 * go: duplicate"). [text] comes from the core's facts for what the core steers (posing, a figure's twist), or from the
 * interface for what it steers itself (a value chip, a frame's flick). Placed above and to the left of [at] (the fingers, in
 * the parent's pixels), kept inside the parent; appears and goes quickly, and never takes a touch.
 */
@Composable
fun GestureLabel(text: String?, at: Offset, modifier: Modifier = Modifier) {
    val colors = StykTheme.colors
    val density = LocalDensity.current
    val state = remember { MutableTransitionState(text != null) }
    state.targetState = text != null
    var shown by remember { mutableStateOf("") }
    if (text != null) shown = text
    val gap = with(density) { 56.dp.roundToPx() }
    AnimatedVisibility(
        state,
        modifier = modifier.layout { measurable, bounds ->
            val chip = measurable.measure(bounds.copy(minWidth = 0, minHeight = 0))
            val x = (at.x.toInt() - chip.width / 2).coerceIn(0, (bounds.maxWidth - chip.width).coerceAtLeast(0))
            val top = at.y.toInt() - gap - chip.height
            val y = (if (top >= 0) top else at.y.toInt() + gap).coerceIn(0, (bounds.maxHeight - chip.height).coerceAtLeast(0))
            val width = if (bounds.hasBoundedWidth) bounds.maxWidth else chip.width
            val height = if (bounds.hasBoundedHeight) bounds.maxHeight else chip.height
            layout(width, height) { chip.place(x.coerceAtMost(width - chip.width), y.coerceAtMost(height - chip.height)) }
        },
        enter = fadeIn(tween(StykMotion.QUICK)) + slideInVertically(tween(StykMotion.QUICK)) { it / 8 },
        exit = fadeOut(tween(StykMotion.QUICK)),
    ) {
        Text(
            shown,
            style = StykType.label,
            color = colors.onLabel,
            maxLines = 1,
            modifier = Modifier
                .clip(RoundedCornerShape(14.dp))
                .background(colors.label)
                .padding(horizontal = 12.dp, vertical = 7.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
}

/** How a message reads: the core's notice tones (0 information, 1 success, 2 warning, 3 error). */
enum class MessageTone { INFORMATION, SUCCESS, WARNING, ERROR;

    companion object {
        fun of(code: Int): MessageTone = entries.getOrElse(code) { INFORMATION }
    }
}

/**
 * A message in the band above the artboard (`.toast`), never over the animation: the core's notice ([text]), and when it
 * offers one, an action beside it ([action], "Undo"). It fades in and out; [onDismiss] runs for a tap on it.
 */
@Composable
fun MessageBand(text: String?, modifier: Modifier = Modifier, tone: MessageTone = MessageTone.INFORMATION, action: String? = null, onAction: (() -> Unit)? = null, onDismiss: (() -> Unit)? = null) {
    val colors = StykTheme.colors
    val state = remember { MutableTransitionState(text != null) }
    state.targetState = text != null
    var shown by remember { mutableStateOf("") }
    if (text != null) shown = text
    AnimatedVisibility(
        state,
        modifier = modifier,
        enter = fadeIn(tween(StykMotion.SHORT)) + slideInVertically(tween(StykMotion.SHORT)) { -it / 8 },
        exit = fadeOut(tween(StykMotion.SHORT)) + slideOutVertically(tween(StykMotion.SHORT)) { -it / 8 },
    ) {
        Row(
            Modifier
                .widthIn(max = 520.dp)
                .heightIn(min = if (onDismiss != null) StykSize.touch else 36.dp)
                .lifted(RoundedCornerShape(18.dp))
                .clip(RoundedCornerShape(18.dp))
                .background(colors.raised)
                .then(if (onDismiss != null) Modifier.press(onDismiss, null, true, shown) else Modifier)
                .padding(start = 14.dp, end = if (action != null) 4.dp else 14.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val dot = when (tone) {
                MessageTone.SUCCESS -> colors.success
                MessageTone.WARNING -> colors.draw
                MessageTone.ERROR -> colors.danger
                MessageTone.INFORMATION -> null
            }
            if (dot != null) Box(Modifier.padding(end = 2.dp).clip(RoundedCornerShape(50)).background(dot).padding(4.dp))
            Text(shown, style = StykType.message, color = colors.text1, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(vertical = 8.dp).weight(1f, fill = false))
            if (action != null && onAction != null) {
                Box(
                    Modifier.heightIn(min = StykSize.touch).clip(RoundedCornerShape(50)).press(onAction, null, true, action).padding(horizontal = 12.dp),
                    contentAlignment = Alignment.Center,
                ) { Text(action, style = StykType.button, color = colors.accentText) }
            }
        }
    }
}

/** Which side of its control a hint stands on; its arrow points at the control. */
enum class HintSide { ABOVE, BELOW, START, END }

/**
 * A one-time hint (`.tip`): one idea, small, beside its control, never over the artboard, gone at the next touch (the
 * shell's [com.stykanimate.app.shell.Hints] decides when and keeps which were shown). [at] is the control's edge it points
 * at, in the parent's pixels.
 */
@Composable
fun Hint(text: String?, at: Offset, side: HintSide, modifier: Modifier = Modifier) {
    val colors = StykTheme.colors
    val density = LocalDensity.current
    val state = remember { MutableTransitionState(text != null) }
    state.targetState = text != null
    var shown by remember { mutableStateOf("") }
    if (text != null) shown = text
    val gap = with(density) { 10.dp.roundToPx() }
    AnimatedVisibility(
        state,
        modifier = modifier.layout { measurable, bounds ->
            val tip = measurable.measure(bounds.copy(minWidth = 0, minHeight = 0))
            val width = if (bounds.hasBoundedWidth) bounds.maxWidth else tip.width
            val height = if (bounds.hasBoundedHeight) bounds.maxHeight else tip.height
            val point = when (side) {
                HintSide.ABOVE -> IntOffset(at.x.toInt() - tip.width / 2, at.y.toInt() - gap - tip.height)
                HintSide.BELOW -> IntOffset(at.x.toInt() - tip.width / 2, at.y.toInt() + gap)
                HintSide.START -> IntOffset(at.x.toInt() - gap - tip.width, at.y.toInt() - tip.height / 2)
                HintSide.END -> IntOffset(at.x.toInt() + gap, at.y.toInt() - tip.height / 2)
            }
            val right = (width - tip.width - gap).coerceAtLeast(0)
            val bottom = (height - tip.height - gap).coerceAtLeast(0)
            layout(width, height) {
                tip.place(point.x.coerceIn(minOf(right, gap), right), point.y.coerceIn(minOf(bottom, gap), bottom))
            }
        },
        enter = fadeIn(tween(StykMotion.SHORT)) + slideInVertically(tween(StykMotion.SHORT)) { it / 10 },
        exit = fadeOut(tween(StykMotion.SHORT)),
    ) {
        Text(
            shown,
            style = StykType.caption.copy(fontWeight = androidx.compose.ui.text.font.FontWeight(600), fontSize = StykType.caption.fontSize * 1.04f),
            color = colors.onPrimary,
            modifier = Modifier
                .widthIn(max = 240.dp)
                .elevated(RoundedCornerShape(14.dp))
                .clip(RoundedCornerShape(14.dp))
                .background(colors.primary)
                .padding(horizontal = 13.dp, vertical = 9.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
    }
}
