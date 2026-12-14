package com.stykanimate.app.timeline

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.ScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.panels.PANELS
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.TimelineRow
import com.stykanimate.engine.generated.timelineLayerAction
import com.stykanimate.engine.generated.timelineRows

/**
 * The overview stays pinned. Beneath it the layer rows scroll vertically, independently of time.
 * Share the bounded projection with Layers: only the foreground owner requests the next row page.
 */
@Composable
internal fun AdvancedTracks(view: StripView, head: Dp, height: Dp, rows: Int, scroll: ScrollableState, modifier: Modifier) {
    val core = LocalCore.current
    val sheet = core.timeline.value
    if (!sheet.advanced || sheet.rows == 0) return
    val overlays = LocalOverlays.current
    val layersOpen = (overlays.open.lastOrNull { it.key == PANELS } as? Overlay.Sheet)?.argument == "layers"
    key(sheet.document, sheet.lineage) {
        // With only one slot, start on the first editable layer, not a system track.
        val list = rememberLazyListState(if (sheet.rows > rows && rows < 3 && sheet.rows > 2) 2 else 0)
        LaunchedEffect(list, layersOpen, sheet.rows) {
            if (!layersOpen) {
                snapshotFlow { (list.firstVisibleItemIndex / 8 * 8 - 4).coerceAtLeast(0) }.collect { first ->
                    core.send { timelineRows(first, 16) }
                }
            }
        }
        TrackEdgeScroll(view)
        val marker = StykTheme.colors.accentLine.copy(alpha = 0.55f)
        Box(modifier) {
            LazyColumn(Modifier.fillMaxSize().testTag("timeline-tracks"), state = list) {
                items(sheet.rows) { index ->
                    val row = sheet.window.getOrNull(index - sheet.firstRow)
                    if (row == null) Box(Modifier.fillMaxWidth().height(height))
                    else TrackRow(row, index, view, head, height, scroll)
                }
            }
            // Playback invalidates one thin marker, not every key on all visible tracks.
            Canvas(Modifier.fillMaxSize().padding(start = head).clipToBounds()) {
                val x = view.x(core.playhead.value.tick.toInt() + 0.5)
                if (x in 0f..size.width) drawLine(marker, Offset(x, 0f), Offset(x, size.height), 1.dp.toPx())
            }
        }
    }
}

@Composable
private fun TrackRow(row: TimelineRow, index: Int, view: StripView, head: Dp, height: Dp, scroll: ScrollableState) {
    val core = LocalCore.current
    val sheet = core.timeline.value
    val overlays = LocalOverlays.current
    val colors = StykTheme.colors
    val folder = row.kind == 1
    val compact = head < 90.dp || head.value / LocalDensity.current.fontScale < 78f
    // Draw paints into the current cel layer, not a lingering range selection from Animate.
    val drawing = core.stage.value.workspace == 1
    val selected = if (drawing) row.id == sheet.activeLayer
        else row.selected || (sheet.window.none { it.selected } && row.id == sheet.activeLayer)
    val menu = text("timeline.menu")
    fun select(tick: Int, open: Boolean) {
        if (tick !in 0 until sheet.total || !sheet.ready || folder) return
        val target = CellTarget(sheet.document, sheet.lineage, sheet.revision, row.id, tick)
        if (!target.current(core.timeline.value)) return
        val within = row.selected && tick in sheet.selectionStart..sheet.selectionEnd
        val current = within && sheet.selectionStart == sheet.selectionEnd && core.playhead.value.tick.toInt() == tick
        if (!current && !(open && within)) target.select(core)
        if (open && core.stage.value.workspace == 0) target.show(overlays)
    }
    Row(
        Modifier.fillMaxWidth().height(height).testTag("timeline-row-$index")
            .background(if (selected) colors.accentSoft else colors.surface),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier.width(head).fillMaxHeight().background(if (selected) colors.accentSoft else colors.raised)
                .clickable(enabled = sheet.ready) {
                    if (folder) core.send { timelineLayerAction(sheet.document, sheet.lineage, sheet.revision, row.id, 9, 0, "") }
                    else select(core.playhead.value.tick.toInt(), open = true)
                }
                .then(if (compact) Modifier.semantics { contentDescription = row.name } else Modifier)
                .padding(start = if (compact) 0.dp else if (row.depth > 0) 16.dp else 9.dp, end = if (compact) 0.dp else 5.dp),
            horizontalArrangement = if (compact) Arrangement.Center else Arrangement.spacedBy(5.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            val icon = when {
                row.locked -> "lock"
                row.hidden -> "eye-off"
                folder -> if (row.collapsed) "chevron-right" else "chevron-down"
                row.kind == 3 -> "camera"
                row.kind == 2 -> "frame"
                row.drawing -> "brush"
                else -> "layers"
            }
            val ink = if (selected) colors.accentText else colors.text2
            StykIcon(icon, tint = ink, size = if (compact) 20.dp else 17.dp)
            if (!compact) Text(row.name, color = ink, style = StykType.row, maxLines = 1, overflow = TextOverflow.Ellipsis)
            else if (row.kind == 0) Text(" ${index - 1}", color = ink, style = StykType.caption, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (folder) return@Row
        val density = LocalDensity.current
        val outline = remember(density) { with(density) { Stroke(1.5.dp.toPx()) } }
        val selection = remember(density) { with(density) { Stroke(2.dp.toPx()) } }
        Canvas(
            Modifier.weight(1f).fillMaxHeight().clipToBounds().testTag("timeline-cells-$index")
                .semantics {
                    contentDescription = row.name
                    onClick(menu) { select(core.playhead.value.tick.toInt(), open = true); true }
                }
                .scrollable(scroll, Orientation.Horizontal)
                .trackGestures(view, row.id, ::select),
        ) {
            val first = view.tickAt(0f).coerceAtLeast(0)
            val last = view.tickAt(size.width).coerceAtMost(view.total)
            val gap = 2.dp.toPx()
            val middle = size.height / 2
            val radius = 4.dp.toPx()
            val dot = if (row.hidden || row.locked) colors.text3 else if (selected) colors.accentLine else colors.text2
            for (at in first..last) {
                val x = view.x(at)
                drawLine(colors.line1, Offset(x, gap), Offset(x, size.height - gap), 1.dp.toPx())
            }
            for (i in row.cells.indices) {
                val cell = row.cells[i]
                if (cell.end <= first || cell.tick > last) continue
                val key = view.x(cell.tick) + view.pixelsPerFrame / 2
                val left = view.x(cell.tick).coerceAtLeast(-view.pixelsPerFrame) + gap
                val right = view.x(cell.end).coerceAtMost(size.width + view.pixelsPerFrame) - gap
                if (right <= left) continue
                drawRoundRect(if (cell.empty) colors.sunken else colors.card, Offset(left, 6.dp.toPx()), Size(right - left, size.height - 12.dp.toPx()), CornerRadius(6.dp.toPx()))
                if (cell.end - cell.tick > 1) {
                    drawLine(dot, Offset((key + radius * 2).coerceAtLeast(0f), middle), Offset(right - 6.dp.toPx(), middle), 1.dp.toPx())
                    if (cell.tween && right < size.width) {
                        val tip = Offset(right - 6.dp.toPx(), middle)
                        drawLine(dot, tip, tip - Offset(radius, radius), 1.dp.toPx())
                        drawLine(dot, tip, tip - Offset(radius, -radius), 1.dp.toPx())
                    }
                }
                if (key in 0f..size.width) {
                    if (cell.empty) drawCircle(dot, radius, Offset(key, middle), style = outline)
                    else drawCircle(dot, radius, Offset(key, middle))
                }
            }
            if (!drawing && row.selected && sheet.selectionStart >= 0) {
                val left = view.x(sheet.selectionStart).coerceAtLeast(-view.pixelsPerFrame) + gap
                val right = view.x(sheet.selectionEnd + 1).coerceAtMost(size.width + view.pixelsPerFrame) - gap
                if (right > left) drawRoundRect(colors.accentLine, Offset(left, 5.dp.toPx()), Size(right - left, size.height - 10.dp.toPx()), CornerRadius(7.dp.toPx()), style = selection)
            }
            val drag = view.drag
            if (drag != null && drag.target.id == row.id) {
                val span = drag.span
                val left = view.x(span.first).coerceAtLeast(-view.pixelsPerFrame) + gap
                val right = view.x(span.last + 1).coerceAtMost(size.width + view.pixelsPerFrame) - gap
                if (right > left) {
                    val top = Offset(left, 4.dp.toPx())
                    val area = Size(right - left, size.height - 8.dp.toPx())
                    val corners = CornerRadius(8.dp.toPx())
                    drawRoundRect(colors.accent.copy(alpha = 0.22f), top, area, corners)
                    drawRoundRect(colors.accentLine, top, area, corners, style = selection)
                    drawCircle(colors.accentLine, radius * 1.4f, Offset(view.x(drag.through + 0.5), middle))
                }
            }
            drawLine(colors.line1, Offset.Zero, Offset(size.width, 0f), 1.dp.toPx())
        }
    }
}
