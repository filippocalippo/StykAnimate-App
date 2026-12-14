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
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.dismiss
import com.stykanimate.app.core.text
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.text.rememberTextMeasurer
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
    scrollable: Boolean = true,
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
            modifier = Modifier.windowInsetsPadding(WindowInsets.safeDrawing).align(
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
                    // Keep touches on blank sheet areas out of the SurfaceView underneath. Child controls still own
                    // their gestures; in particular this handler never consumes a nested scroll or slider drag.
                    .pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent() } }
                    .semantics {
                        traversalIndex = -1f
                        paneTitle = title
                        dismiss { onDismiss(); true }
                    },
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
                        if (actions != null) actions() else IconButton("close", text("common.close"), onDismiss)
                    }
                }
                tabs?.invoke()
                val body = Modifier.weight(1f, fill = false)
                val viewport = if (scrollable) body.verticalScroll(rememberScrollState()) else body
                Column(viewport.padding(start = 16.dp, end = 16.dp, top = 2.dp, bottom = 18.dp), content = content)
            }
        }
    }
}

/** One tab of the panel sheet: its id, its glyph and its label. */
data class PanelTab(val id: String, val icon: String, val label: String)

/**
 * Keep every normal-size tab visible in the five-tab inspector. Share unused space, not text truncation:
 * Properties can take a little more room than FX. Six tabs, translated labels or accessibility text can
 * scroll instead of squeezing the targets. [available] includes the two gutters and inter-tab gaps.
 */
internal fun inspectorTabs(available: Dp, labels: List<Dp>): List<Dp> {
    if (labels.isEmpty()) return emptyList()
    val content = available - 20.dp - 2.dp * (labels.size - 1)
    val natural = labels.map { maxOf(48.dp, it + 4.dp) }
    val occupied = natural.fold(0.dp) { total, w -> total + w }
    if (occupied > content || labels.size > 5) return natural.map { maxOf(it, 76.dp) }
    // Allocate the same width where possible; take unusually wide labels out of the remaining budget first.
    var budget = content
    var count = labels.size
    var equal = budget / count
    for (width in natural.sortedDescending()) {
        if (width <= equal || count <= 1) break
        budget -= width
        count--
        equal = budget / count
    }
    return natural.map { maxOf(it, minOf(96.dp, equal)) }
}

/** Inspector tabs fit the current sheet, and selecting a command from search scrolls its destination into view. */
@Composable
fun PanelTabs(tabs: List<PanelTab>, selected: String, onSelect: (String) -> Unit, modifier: Modifier = Modifier) {
    val colors = StykTheme.colors
    val scroll = rememberScrollState()
    val density = LocalDensity.current
    val current = tabs.indexOfFirst { it.id == selected }
    val type = StykType.caption.copy(fontSize = StykType.caption.fontSize * 0.92f)
    val measure = rememberTextMeasurer()
    val labels = remember(tabs, type, measure, density) {
        tabs.map { with(density) { measure.measure(it.label, style = type, maxLines = 1).size.width.toDp() } }
    }
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val widths = remember(maxWidth, labels) { inspectorTabs(maxWidth, labels) }
        val visible = maxWidth
        androidx.compose.runtime.LaunchedEffect(current, density, widths, visible) {
            if (current >= 0) {
                val before = widths.take(current).fold(10.dp) { total, width -> total + width + 2.dp }
                val middle = before + widths[current] / 2
                scroll.animateScrollTo(with(density) { (middle - visible / 2).coerceAtLeast(0.dp).roundToPx() })
            }
        }
        Row(
            Modifier.fillMaxWidth().horizontalScroll(scroll).padding(start = 10.dp, end = 10.dp, bottom = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            tabs.forEachIndexed { index, tab ->
                val on = tab.id == selected
                Column(
                    Modifier
                        .width(widths[index])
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
                    Text(tab.label, style = type, color = if (on) colors.accentText else colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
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
