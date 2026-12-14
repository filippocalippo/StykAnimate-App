package com.stykanimate.app.design

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.rememberCommand

/** How a bar or rail button looks: plain, the round play button, or the one ink button (Add frame). */
enum class BarButtonStyle { PLAIN, PLAY, PRIMARY }

/**
 * The press feedback every button of the app shares: the pressed colour and a slight shrink, quickly (`.bb:active`). A
 * long press answers with [onLongClick] and a haptic tick (a long press always answers: docs/ANDROID-INTERFACE.md).
 */
@Composable
internal fun Modifier.press(
    onClick: () -> Unit,
    onLongClick: (() -> Unit)?,
    enabled: Boolean,
    label: String,
    role: Role = Role.Button,
    interaction: MutableInteractionSource = remember { MutableInteractionSource() },
): Modifier {
    val haptics = LocalHaptics.current
    return this
        .combinedClickable(
            interactionSource = interaction,
            indication = androidx.compose.foundation.LocalIndication.current,
            hapticFeedbackEnabled = false,
            enabled = enabled,
            onClickLabel = label,
            role = role,
            onLongClick = onLongClick?.let { long -> { haptics.longPress(); long() } },
            onClick = onClick,
        )
}

/**
 * A button of the bar (upright) or of the tool rail (on its side): an icon, labelled for a screen reader by [label]. The
 * same component in both places; the rail stacks them. [checked] marks a toggle that is on (onion skin, layers).
 */
@Composable
fun BarButton(
    icon: String,
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    style: BarButtonStyle = BarButtonStyle.PLAIN,
    enabled: Boolean = true,
    checked: Boolean? = null,
    onLongClick: (() -> Unit)? = null,
) {
    val colors = StykTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val (width, height, shape) = when (style) {
        BarButtonStyle.PLAIN -> Triple(StykSize.barButtonWidth, StykSize.touch, RoundedCornerShape(StykRadius.button))
        BarButtonStyle.PLAY -> Triple(StykSize.playButton, StykSize.playButton, RoundedCornerShape(50))
        BarButtonStyle.PRIMARY -> Triple(StykSize.primaryButtonWidth, StykSize.primaryButtonHeight, RoundedCornerShape(50))
    }
    val rest = when {
        style == BarButtonStyle.PRIMARY -> colors.primary
        style == BarButtonStyle.PLAY -> colors.well
        checked == true -> colors.accentSoft
        else -> Color.Transparent
    }
    val background by animateColorAsState(if (pressed && style == BarButtonStyle.PLAIN) colors.pressed else rest, tween(StykMotion.QUICK), label = "bar button")
    val scale by animateFloatAsState(if (pressed) 0.96f else 1f, tween(StykMotion.QUICK), label = "bar button press")
    val tint = when {
        style == BarButtonStyle.PRIMARY -> colors.onPrimary
        checked == true -> colors.accentText
        style == BarButtonStyle.PLAY -> colors.text1
        else -> colors.text2
    }
    Box(
        modifier
            .size(width, height)
            .scale(scale)
            .clip(shape)
            .alpha(if (enabled) 1f else 0.42f)
            .background(background)
            .press(onClick, onLongClick, enabled, label, if (checked != null) Role.Switch else Role.Button, interaction)
            .semantics {
                contentDescription = label
                if (checked != null) toggleableState = ToggleableState(checked)
            },
        contentAlignment = Alignment.Center,
    ) {
        if (icon == "add-frame") {
            // Differentiate the frame action from the plain + for inserting an object.
            Box(Modifier.size(25.dp, 21.dp).border(1.8.dp, tint, RoundedCornerShape(5.dp)), contentAlignment = Alignment.Center) {
                StykIcon("plus", tint = tint, size = 17.dp)
            }
        } else {
            StykIcon(icon, tint = tint, size = if (style == BarButtonStyle.PLAIN) StykSize.icon else 26.dp)
        }
    }
}

/**
 * A bar button that runs a registry command: its icon, label, enabled and checked state are the command's, so the button
 * and every menu that offers the same command never disagree (docs/ANDROID-INTERFACE.md, "Commands"). [onClick] replaces
 * running the command where the interface does more first (closing a sheet); [icon] replaces the command's glyph where the
 * mockup draws another.
 */
@Composable
fun CommandBarButton(
    command: String,
    modifier: Modifier = Modifier,
    style: BarButtonStyle = BarButtonStyle.PLAIN,
    icon: String? = null,
    onLongClick: (() -> Unit)? = null,
    onClick: (() -> Unit)? = null,
) {
    val core = com.stykanimate.app.core.LocalCore.current
    val state by rememberCommand(command)
    BarButton(
        icon = icon ?: state.icon,
        label = state.label.ifEmpty { command },
        onClick = onClick ?: { core.run(command) },
        modifier = modifier,
        style = style,
        enabled = state.enabled,
        checked = if (state.toggle) state.checked else null,
        onLongClick = onLongClick,
    )
}

/**
 * A round icon button of a top bar, a pill or a sheet's head (`.ib`): 48 dp, an icon, a label for screen readers.
 */
@Composable
fun IconButton(icon: String, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true, checked: Boolean = false, onLongClick: (() -> Unit)? = null, shape: Shape = RoundedCornerShape(StykRadius.button), tint: Color? = null) {
    val colors = StykTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val background by animateColorAsState(
        when {
            pressed -> colors.pressed
            checked -> colors.accentSoft
            else -> Color.Transparent
        },
        tween(StykMotion.QUICK), label = "icon button",
    )
    Box(
        modifier
            .size(StykSize.touch)
            .clip(shape)
            .alpha(if (enabled) 1f else 0.42f)
            .background(background)
            .press(onClick, onLongClick, enabled, label, interaction = interaction)
            .semantics { contentDescription = label; if (checked) selected = true },
        contentAlignment = Alignment.Center,
    ) {
        StykIcon(icon, tint = tint ?: if (checked) colors.accentText else colors.text2)
    }
}

/**
 * A rail button with its word under the icon (the workspace column on a phone on its side, `.ws-col .wsb`).
 */
@Composable
fun RailButton(icon: String, label: String, onClick: () -> Unit, modifier: Modifier = Modifier, selected: Boolean = false, enabled: Boolean = true, onLongClick: (() -> Unit)? = null) {
    val colors = StykTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val background by animateColorAsState(
        when {
            selected -> colors.accentSoft
            pressed -> colors.pressed
            else -> Color.Transparent
        },
        tween(StykMotion.QUICK), label = "rail button",
    )
    Column(
        modifier
            .width(60.dp)
            .defaultMinSize(minHeight = 52.dp)
            .clip(RoundedCornerShape(20.dp))
            .alpha(if (enabled) 1f else 0.42f)
            .background(background)
            .press(onClick, onLongClick, enabled, label, Role.Tab, interaction)
            .semantics { this.selected = selected }
            .padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(1.dp, Alignment.CenterVertically),
    ) {
        StykIcon(icon, tint = if (selected) colors.text1 else colors.text2, size = 22.dp)
        Text(label, style = StykType.caption.copy(fontSize = StykType.caption.fontSize * 0.84f), color = if (selected) colors.text1 else colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/**
 * A wide button with words (`.pill-btn`, `.primary`): a screen's main action (Continue, Done) when [ink], else quiet.
 */
@Composable
fun WordButton(text: String, onClick: () -> Unit, modifier: Modifier = Modifier, icon: String? = null, ink: Boolean = false, enabled: Boolean = true, height: Dp = StykSize.touch) {
    val colors = StykTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.97f else 1f, tween(StykMotion.QUICK), label = "word button press")
    Row(
        modifier
            .height(height)
            .scale(scale)
            .clip(RoundedCornerShape(50))
            .background(if (ink) colors.primary else colors.well)
            .alpha(if (enabled) 1f else 0.35f)
            .press(onClick, null, enabled, text, interaction = interaction)
            .padding(start = if (icon != null) 12.dp else 18.dp, end = 18.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        if (icon != null) StykIcon(icon, tint = if (ink) colors.onPrimary else colors.text1, size = 20.dp)
        Text(text, style = StykType.button, color = if (ink) colors.onPrimary else colors.text1, maxLines = 1)
    }
}
