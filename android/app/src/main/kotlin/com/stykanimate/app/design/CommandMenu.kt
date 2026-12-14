package com.stykanimate.app.design

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand

/**
 * One line of a long-press menu. Almost always a registry [Command] (its label, glyph, enabled state, why not and toggle
 * state come from the facts, so the menu, the bar and All tools never disagree); [Action] only for what is the interface's
 * own (open a sheet, select more); [Separator] between groups. [gesture] names the gesture that does the same, beside it
 * (the mockup's "Menus name the gesture beside the action").
 */
sealed interface MenuItem {
    data class Command(val id: String, val gesture: String = "", val number: Double = Double.NaN) : MenuItem

    /** [checked] marks one choice of several (an order, a folder): null for an action that is not a choice. */
    data class Action(val label: String, val icon: String, val onClick: () -> Unit, val gesture: String = "", val danger: Boolean = false, val checked: Boolean? = null) : MenuItem

    data object Separator : MenuItem
}

/**
 * The long-press menu (`.menu`): where the finger pressed ([anchor], in the overlay's pixels), opening upward from it when
 * there is room. Built from a list of command ids, so a rule about what applies here is never written twice. A tap on an
 * item runs it and closes the menu; a tap outside closes it ([onDismiss], also Back through the shell's back stack).
 */
@Composable
fun CommandMenu(visible: Boolean, anchor: Offset, items: List<MenuItem>, onDismiss: () -> Unit, title: String = "") {
    val colors = StykTheme.colors
    // Already shown when it first appears shown (a screen opening with it): no entrance then.
    val state = remember { MutableTransitionState(visible) }
    state.targetState = visible
    val density = LocalDensity.current
    Box(Modifier.fillMaxSize()) {
        if (visible) Box(Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, null, onClick = onDismiss))
        Layout(
            content = {
                AnimatedVisibility(
                    state,
                    enter = fadeIn(tween(StykMotion.QUICK)) + scaleIn(tween(StykMotion.QUICK), 0.96f, TransformOrigin(0.5f, 1f)),
                    exit = fadeOut(tween(StykMotion.EXIT)) + scaleOut(tween(StykMotion.EXIT), 0.96f, TransformOrigin(0.5f, 1f)),
                ) {
                    Column(
                        Modifier
                            .widthIn(min = 220.dp, max = 300.dp)
                            .heightIn(max = 520.dp)
                            .elevated(RoundedCornerShape(20.dp))
                            .clip(RoundedCornerShape(20.dp))
                            .background(colors.raised)
                            .verticalScroll(rememberScrollState())
                            .padding(6.dp),
                    ) {
                        if (title.isNotEmpty()) Text(title, style = StykType.caption.copy(fontWeight = androidx.compose.ui.text.font.FontWeight(600)), color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 12.dp, end = 12.dp, top = 8.dp, bottom = 6.dp))
                        for (item in items) MenuLine(item, onDismiss)
                    }
                }
            },
        ) { measurables, constraints ->
            val margin = with(density) { 8.dp.roundToPx() }
            val placeable = measurables.firstOrNull()?.measure(Constraints(maxWidth = (constraints.maxWidth - 2 * margin).coerceAtLeast(0), maxHeight = (constraints.maxHeight - 2 * margin).coerceAtLeast(0)))
            layout(constraints.maxWidth, constraints.maxHeight) {
                if (placeable != null) {
                    // Centred on the finger, above it when it fits, else below; always inside the screen.
                    val lift = with(density) { 24.dp.roundToPx() }
                    val x = (anchor.x.toInt() - placeable.width / 2).coerceIn(margin, (constraints.maxWidth - placeable.width - margin).coerceAtLeast(margin))
                    val above = anchor.y.toInt() - lift - placeable.height
                    val y = (if (above >= margin) above else anchor.y.toInt() + lift).coerceIn(margin, (constraints.maxHeight - placeable.height - margin).coerceAtLeast(margin))
                    placeable.place(x, y)
                }
            }
        }
    }
}

@Composable
private fun MenuLine(item: MenuItem, close: () -> Unit) {
    val colors = StykTheme.colors
    when (item) {
        MenuItem.Separator -> Box(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp).height(1.dp).background(colors.line1))
        is MenuItem.Command -> {
            val core = LocalCore.current
            val state by rememberCommand(item.id)
            Line(state.icon, state.label.ifEmpty { item.id }, item.gesture, state.enabled, state.danger, if (state.toggle) state.checked else null) {
                if (item.number.isNaN()) core.run(item.id) else core.run(item.id, item.number)
                close()
            }
        }
        is MenuItem.Action -> Line(item.icon, item.label, item.gesture, true, item.danger, item.checked) { item.onClick(); close() }
    }
}

@Composable
private fun Line(icon: String, label: String, gesture: String, enabled: Boolean, danger: Boolean, checked: Boolean?, onClick: () -> Unit) {
    val colors = StykTheme.colors
    val tint = if (danger) colors.danger else colors.text1
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = StykSize.touch)
            .clip(RoundedCornerShape(14.dp))
            .alpha(if (enabled) 1f else 0.35f)
            .press(onClick, null, enabled, label, if (checked != null) Role.Checkbox else Role.Button)
            .semantics { if (checked != null) toggleableState = ToggleableState(checked) }
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        StykIcon(icon, tint = if (danger) colors.danger else colors.text2)
        Text(label, style = StykType.body, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        if (gesture.isNotEmpty()) Text(gesture, style = StykType.caption, color = colors.text3, maxLines = 1)
        if (checked == true) StykIcon("check", tint = colors.accentText, size = 20.dp)
    }
}


/**
 * The lines of a menu without its floating card, for a list in a sheet (All tools, a panel's actions): the same lines,
 * labels, states and gestures as the long-press menu. [onRun] runs after a line ran its command.
 */
@Composable
fun CommandMenuList(items: List<MenuItem>, onRun: () -> Unit) {
    for (item in items) MenuLine(item, onRun)
}
