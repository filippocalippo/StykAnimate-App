package com.stykanimate.app.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import kotlin.math.roundToInt

/**
 * The boundary between the stage and the timeline (the mockup's "drag the ruler up or down"): the timeline's height is its
 * ruler and a whole number of rows. At rest the stage gets the room the artboard needs at the full width with its two bands
 * ([fit]); dragging the ruler moves the boundary with the finger, and letting go snaps it to the nearest whole row.
 */
@Stable
class Split(val rowHeight: Dp, val rulerHeight: Dp, val minRows: Int = 1) {
    /** Rows the person chose by dragging, or null at rest (the stage's fit decides). */
    var chosenRows: Int? by mutableStateOf(null)
        private set

    /** While a finger drags the boundary: the timeline's height under the finger, unsnapped. */
    var dragging: Dp? by mutableStateOf(null)
        private set

    /** The timeline's height in a column of [total] height whose stage would like [stagePreferred]. */
    fun timelineHeight(total: Dp, stagePreferred: Dp, maxRows: Int): Dp {
        // The stage keeps at least a hand's height; the timeline at least its ruler and [minRows].
        val lowest = height(minRows)
        val highest = maxOf(lowest, minOf(height(maxOf(maxRows, minRows)), total - STAGE_MIN))
        dragging?.let { return it.coerceIn(lowest, highest) }
        val rows = chosenRows ?: ((total - stagePreferred - rulerHeight) / rowHeight).toInt()
        return height(rows.coerceAtLeast(minRows)).coerceIn(lowest, highest)
    }

    private companion object {
        val STAGE_MIN = 120.dp
    }

    private fun height(rows: Int): Dp = rulerHeight + rowHeight * rows

    fun dragBy(delta: Dp, current: Dp) {
        dragging = (dragging ?: current) - delta
    }

    /** The finger lifted: the nearest whole row. Returns whether the row count changed (a haptic tick). */
    fun settle(): Boolean {
        val height = dragging ?: return false
        val rows = ((height - rulerHeight) / rowHeight).roundToInt().coerceAtLeast(minRows)
        val changed = rows != chosenRows
        chosenRows = rows
        dragging = null
        return changed
    }

    /** Back to the stage's fit (the timeline's options, a double tap on the ruler's grip). */
    fun reset() {
        chosenRows = null
        dragging = null
    }
}

/**
 * The modifier the timeline puts on its ruler so that dragging it up or down moves the boundary ([Split]). Vertical drags
 * only: a sideways drag on the ruler scrubs, which is the timeline's.
 */
@Composable
fun Modifier.boundaryDrag(split: Split, currentHeight: Dp): Modifier {
    val density = LocalDensity.current
    val haptics = LocalHaptics.current
    return this.draggable(
        rememberDraggableState { delta -> split.dragBy(with(density) { delta.toDp() }, currentHeight) },
        Orientation.Vertical,
        onDragStopped = { if (split.settle()) haptics.tick() },
    )
}

/** The slots of the editor; each area draws its own. [vertical] says a bar is a rail on this layout. */
class EditorSlots(
    val topBar: @Composable () -> Unit,
    val appRail: @Composable () -> Unit,
    val bar: @Composable (vertical: Boolean) -> Unit,
    val stage: @Composable () -> Unit,
    val timeline: @Composable (height: Dp) -> Unit,
    val overlays: @Composable () -> Unit,
)

internal val INSPECTOR_WIDTH = 360.dp

/** A usable stage stays beside a live inspector, including a wide phone rotated to landscape. Do not count
 * the navigation edge or cutout towards the editing area. Narrow windows keep a dismissible overlay. */
internal fun WindowLayout.panelReserve(usableWidth: Dp): Dp = when {
    upright -> 0.dp
    phone && usableWidth >= 760.dp -> INSPECTOR_WIDTH
    tablet && usableWidth >= 792.dp -> INSPECTOR_WIDTH
    else -> 0.dp
}

@Composable
internal fun WindowLayout.panelReserve(): Dp {
    if (upright || !LocalOverlays.current.isOpen("panels")) return 0.dp
    val insets = WindowInsets.systemBars.union(WindowInsets.displayCutout)
    val direction = LocalLayoutDirection.current
    val safe = with(LocalDensity.current) { width - (insets.getLeft(this, direction) + insets.getRight(this, direction)).toDp() }
    return panelReserve(safe)
}

/**
 * The editor's arrangement by [layout] (docs/ANDROID-INTERFACE.md, "Layouts"): time spans the width in every one, the stage
 * holds the artboard, the timeline takes the rest. Edge to edge: the system bars' insets pad the chrome, never the stage's
 * colour. [stagePreferred] is the height the stage asks for at the full width (its two bands and the artboard);
 * [maxTimelineRows] how many rows the timeline has to show.
 */
@Composable
fun EditorShell(layout: WindowLayout, split: Split, stagePreferred: (width: Dp) -> Dp, maxTimelineRows: Int, slots: EditorSlots, focused: Boolean = false, sampling: Boolean = false) {
    val colors = StykTheme.colors
    val reserve = if (sampling) 0.dp else layout.panelReserve()
    Box(Modifier.fillMaxSize().background(colors.field)) {
        // A wide window can host a live inspector alongside the stage. Fit the working area beside it instead of hiding
        // the rightmost joints and transport under a 360 dp panel. Narrow windows retain a dismissible overlay.
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout)).padding(
            start = if (layout.leftHand) reserve else 0.dp,
            end = if (layout.leftHand) 0.dp else reserve,
        )) {
            when (layout.form) {
                Form.PHONE_UPRIGHT, Form.TABLET_UPRIGHT -> Column(Modifier.fillMaxSize()) {
                    if (!focused) Box(Modifier.fillMaxWidth().height(if (layout.phone) StykSize.topBarPhone else StykSize.topBarTablet)) { slots.topBar() }
                    BoxWithConstraints(Modifier.fillMaxWidth().weight(1f)) {
                        val timeline = if (focused) 0.dp else split.timelineHeight(maxHeight, stagePreferred(maxWidth), maxTimelineRows)
                        Column(Modifier.fillMaxSize()) {
                            Box(Modifier.fillMaxWidth().weight(1f)) { slots.stage() }
                            if (!focused) Box(Modifier.fillMaxWidth().height(timeline)) { slots.timeline(timeline) }
                        }
                    }
                    if (!focused) Box(Modifier.fillMaxWidth().height(if (layout.phone) StykSize.barPhone else StykSize.barTablet)) { slots.bar(false) }
                }
                Form.PHONE_SIDE -> Row(Modifier.fillMaxSize()) {
                    val appRail = @Composable { Box(Modifier.width(StykSize.railPhone).fillMaxHeight()) { slots.appRail() } }
                    val toolRail = @Composable { Box(Modifier.width(StykSize.railPhone).fillMaxHeight()) { slots.bar(true) } }
                    if (!focused) { if (layout.leftHand) toolRail() else appRail() }
                    StageAndTimeline(Modifier.weight(1f), split, stagePreferred, maxTimelineRows = 1, slots, focused)
                    if (!focused) { if (layout.leftHand) appRail() else toolRail() }
                }
                Form.TABLET -> Column(Modifier.fillMaxSize()) {
                    if (!focused) Box(Modifier.fillMaxWidth().height(StykSize.topBarTablet)) { slots.topBar() }
                    Row(Modifier.fillMaxWidth().weight(1f)) {
                        val toolRail = @Composable { Box(Modifier.width(StykSize.railTablet).fillMaxHeight()) { slots.bar(true) } }
                        if (!focused && layout.leftHand) toolRail()
                        StageAndTimeline(Modifier.weight(1f), split, stagePreferred, maxTimelineRows, slots, focused)
                        if (!focused && !layout.leftHand) toolRail()
                    }
                }
            }
        }
        slots.overlays()
    }
}

@Composable
private fun StageAndTimeline(modifier: Modifier, split: Split, stagePreferred: (width: Dp) -> Dp, maxTimelineRows: Int, slots: EditorSlots, focused: Boolean) {
    BoxWithConstraints(modifier.fillMaxHeight()) {
        val timeline = if (focused) 0.dp else split.timelineHeight(maxHeight, stagePreferred(maxWidth), maxTimelineRows)
        Column(Modifier.fillMaxSize()) {
            Box(Modifier.fillMaxWidth().weight(1f)) { slots.stage() }
            if (!focused) Box(Modifier.fillMaxWidth().height(timeline)) { slots.timeline(timeline) }
        }
    }
}

/** The [Split] of an editor: the timeline's row height by form (taller rows upright, where there is room). */
@Composable
fun rememberSplit(layout: WindowLayout): Split = remember(layout.form) {
    when (layout.form) {
        Form.PHONE_SIDE -> Split(StykSize.timelineRowCompact, StykSize.timelineRulerCompact)
        else -> Split(StykSize.timelineRow, StykSize.timelineRuler)
    }
}
