package com.stykanimate.app.design

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.MutableTransitionState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import kotlin.math.roundToInt

/** Where a sheet stands: at the bottom (a phone upright), beside the stage on the thumb side (on its side, a tablet). */
enum class SheetPlacement { BOTTOM, END, START }

/**
 * A sheet (`.sheet`): a [title], optional [actions] in its head, and its body. At the bottom it has a grip and is dragged
 * down to close; beside the stage it is a side panel. [visible] animates it in and out (the mockup's 0.2 s curve, quicker
 * out); [onDismiss] runs for a drag down, a tap on the veil, and Back (the shell's back stack calls it). [veil] dims what is
 * behind, for a sheet that asks for a choice; values and panels leave the stage visible.
 */
@Composable
fun StykSheet(
    visible: Boolean,
    title: String,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
    placement: SheetPlacement = SheetPlacement.BOTTOM,
    veil: Boolean = false,
    height: Dp = Dp.Unspecified,
    sideWidth: Dp = 360.dp,
    actions: @Composable (() -> Unit)? = null,
    tabs: @Composable (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = StykTheme.colors
    // Already shown when it first appears shown (a screen opening with it): no entrance then.
    val state = remember { MutableTransitionState(visible) }
    state.targetState = visible
    Box(Modifier.fillMaxSize()) {
        if (veil) {
            AnimatedVisibility(state, enter = fadeIn(tween(StykMotion.SHORT)), exit = fadeOut(tween(StykMotion.EXIT))) {
                Box(Modifier.fillMaxSize().background(colors.backdrop).clickable(remember { MutableInteractionSource() }, null, onClick = onDismiss))
            }
        }
        val bottom = placement == SheetPlacement.BOTTOM
        val enter = if (bottom) slideInVertically(tween(StykMotion.STANDARD, easing = StykMotion.emphasized)) { it / 8 } else slideInHorizontally(tween(StykMotion.STANDARD, easing = StykMotion.emphasized)) { if (placement == SheetPlacement.END) it / 8 else -it / 8 }
        val exit = if (bottom) slideOutVertically(tween(StykMotion.EXIT)) { it / 8 } else slideOutHorizontally(tween(StykMotion.EXIT)) { if (placement == SheetPlacement.END) it / 8 else -it / 8 }
        AnimatedVisibility(
            state,
            enter = enter + fadeIn(tween(StykMotion.STANDARD)),
            exit = exit + fadeOut(tween(StykMotion.EXIT)),
            modifier = Modifier.align(
                when (placement) {
                    SheetPlacement.BOTTOM -> Alignment.BottomCenter
                    SheetPlacement.END -> Alignment.CenterEnd
                    SheetPlacement.START -> Alignment.CenterStart
                },
            ),
        ) {
            var dragged by remember { mutableFloatStateOf(0f) }
            val density = LocalDensity.current
            val shape = when (placement) {
                SheetPlacement.BOTTOM -> RoundedCornerShape(topStart = StykRadius.sheet, topEnd = StykRadius.sheet)
                else -> RoundedCornerShape(0.dp)
            }
            Column(
                modifier
                    .then(if (bottom) Modifier.fillMaxWidth().then(if (height != Dp.Unspecified) Modifier.height(height) else Modifier.heightIn(max = 560.dp)) else Modifier.width(sideWidth).fillMaxHeight())
                    .offset { IntOffset(0, dragged.roundToInt()) }
                    .elevated(shape)
                    .clip(shape)
                    .background(colors.raised)
                    .semantics { traversalIndex = -1f },
            ) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(58.dp)
                        .then(
                            if (bottom) Modifier.draggable(
                                rememberDraggableState { delta -> dragged = (dragged + delta).coerceAtLeast(0f) },
                                Orientation.Vertical,
                                onDragStopped = { velocity -> if (dragged > with(density) { 96.dp.toPx() } || velocity > 1200f) onDismiss(); dragged = 0f },
                            ) else Modifier,
                        ),
                ) {
                    if (bottom) Box(Modifier.align(Alignment.TopCenter).padding(top = 7.dp).size(36.dp, 4.dp).clip(RoundedCornerShape(4.dp)).background(colors.line2))
                    Row(Modifier.fillMaxSize().padding(start = 18.dp, end = 6.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(title, style = StykType.title, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                        actions?.invoke()
                    }
                }
                tabs?.invoke()
                Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, top = 2.dp, bottom = 18.dp), content = content)
            }
        }
    }
}

/** One tab of the panel sheet: its id, its glyph and its label. */
data class PanelTab(val id: String, val icon: String, val label: String)

/**
 * The tabs under a panel sheet's title (`.ptabs`): Properties, Effects, Layers, Camera, Library. Each is a glyph with its
 * word; the selected one is tinted.
 */
@Composable
fun PanelTabs(tabs: List<PanelTab>, selected: String, onSelect: (String) -> Unit, modifier: Modifier = Modifier) {
    val colors = StykTheme.colors
    Row(
        modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 10.dp, end = 10.dp, bottom = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        for (tab in tabs) {
            val on = tab.id == selected
            Column(
                Modifier
                    .width(68.dp)
                    .heightIn(min = 52.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(if (on) colors.selected else androidx.compose.ui.graphics.Color.Transparent)
                    .press({ onSelect(tab.id) }, null, true, tab.label, Role.Tab)
                    .semantics { this.selected = on }
                    .padding(vertical = 4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
            ) {
                StykIcon(tab.icon, tint = if (on) colors.accentText else colors.text2, size = 20.dp)
                Text(tab.label, style = StykType.caption.copy(fontSize = StykType.caption.fontSize * 0.92f), color = if (on) colors.accentText else colors.text2, maxLines = 1)
            }
        }
    }
}

/**
 * The panel sheet: one sheet with [tabs], at the bottom of a phone upright and beside the stage elsewhere (a side panel the
 * artboard refits beside, on a tablet). The body of each tab is its area's (Properties, Effects, Layers, Camera, Library).
 */
@Composable
fun PanelSheet(
    visible: Boolean,
    title: String,
    tabs: List<PanelTab>,
    selected: String,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
    placement: SheetPlacement,
    modifier: Modifier = Modifier,
    actions: @Composable (() -> Unit)? = null,
    body: @Composable ColumnScope.(String) -> Unit,
) {
    StykSheet(visible, title, onDismiss, modifier, placement, actions = actions, tabs = { PanelTabs(tabs, selected, onSelect) }) { body(selected) }
}
