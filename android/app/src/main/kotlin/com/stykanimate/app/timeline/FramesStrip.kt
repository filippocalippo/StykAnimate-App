package com.stykanimate.app.timeline

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.rememberScrollableState
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Split
import com.stykanimate.app.shell.boundaryDrag
import com.stykanimate.engine.generated.Exposure
import com.stykanimate.engine.generated.TimelineRow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlin.math.ceil
import kotlin.math.floor

/** The frames strip's test tag: the instrumented tests scroll it. */
const val STRIP_TAG = "frames-strip"

/** Kind of the scene's row in the timeline facts (`TimelineRow.kind`): its exposures are the Simple timeline's frames. */
private const val SCENE_ROW = 2

/**
 * The strip's horizontal view: pixels per frame and how far it is scrolled. Presentation state only; the frames it shows
 * come from the timeline facts for the window it asks the core for.
 */
@Stable
class StripView {
    var scroll by mutableFloatStateOf(0f)
    var pixelsPerFrame by mutableFloatStateOf(0f)

    /** The frames visible at [width] px, with one screen of margin each side: what the core is asked for. */
    fun window(width: Float, total: Int): IntRange {
        if (pixelsPerFrame <= 0f || total <= 0) return 0 until 0
        val first = floor((scroll - width) / pixelsPerFrame).toInt().coerceIn(0, total)
        val last = ceil((scroll + 2 * width) / pixelsPerFrame).toInt().coerceIn(first, total)
        return first until last
    }
}

/**
 * The frames strip (the Simple timeline, round 3 of the mockup): the frame box at its head, the ruler with the playhead,
 * and the scene's frames as cards on the time scale, each as wide as it holds, the current one outlined, a dashed **+**
 * card after the last. At rest the scale fits the whole animation; a longer one scrolls, drawn from the window of frames
 * the core sends (never the whole sheet), and scrolling redraws without recomposing. Tapping, flicking, the hold edge and
 * the menus come with the timeline task.
 */
@Composable
fun FramesStrip(split: Split, height: Dp) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val colors = StykTheme.colors
    val timeline = core.timeline.value
    val total = core.playhead.value.total
    val view = remember { StripView() }
    val head = if (layout.tablet) StykSize.timelineHeadTablet else StykSize.timelineHead
    Row(Modifier.fillMaxSize().background(colors.surface)) {
        Column(Modifier.width(head).fillMaxHeight()) {
            Box(Modifier.fillMaxWidth().height(split.rulerHeight))
            FrameBox(Modifier.fillMaxWidth().height(split.rowHeight))
        }
        BoxWithConstraints(Modifier.weight(1f).fillMaxHeight()) {
            val density = LocalDensity.current
            val width = with(density) { maxWidth.toPx() }
            val plusCard = with(density) { 52.dp.toPx() }
            val minFrame = with(density) { 10.dp.toPx() }
            // At rest the scale fits the whole animation and its + card; it never gets narrower than a finger can hold.
            view.pixelsPerFrame = if (total > 0) maxOf(minFrame, (width - plusCard - with(density) { 12.dp.toPx() }) / total) else minFrame
            val content = view.pixelsPerFrame * total + plusCard
            val scrollState = rememberScrollableState { delta ->
                val before = view.scroll
                view.scroll = (view.scroll - delta).coerceIn(0f, maxOf(0f, content - width))
                before - view.scroll
            }
            LaunchedEffect(core, total) {
                snapshotFlow { view.window(width, total) }.distinctUntilChanged().collect { frames ->
                    core.setTimelineWindow(0, 64, frames.first, (frames.last - frames.first + 1).coerceAtLeast(0))
                }
            }
            val row = timeline.window.firstOrNull { it.kind == SCENE_ROW } ?: timeline.window.firstOrNull()
            val measurer = rememberTextMeasurer()
            Column(Modifier.fillMaxSize()) {
                Ruler(view, total, Modifier.fillMaxWidth().height(split.rulerHeight).boundaryDrag(split, height))
                Cards(row, view, total, measurer, Modifier.fillMaxWidth().height(split.rowHeight).testTag(STRIP_TAG).scrollable(scrollState, Orientation.Horizontal))
            }
            Playhead(view, split.rulerHeight, Modifier.fillMaxSize())
        }
    }
}

/**
 * The frame box: "Frame 3" over "of 8 · 2 f", the Simple timeline's card on show, how many there are and how long it holds
 * (the `editor` facts). Its menu comes with the timeline task.
 */
@Composable
private fun FrameBox(modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val editor = core.editor.value
    Box(modifier.padding(start = 16.dp, end = 8.dp)) {
        Column(Modifier.align(Alignment.CenterStart), verticalArrangement = Arrangement.spacedBy(0.dp)) {
            Text(text("native.phone.frame", "frame" to editor.frame + 1), style = StykType.frameTitle, color = colors.text1, maxLines = 1)
            Text(text("native.phone.frameOf", "frames" to editor.frames, "hold" to editor.frameEnd - editor.frameTick), style = StykType.caption.copy(fontSize = StykType.caption.fontSize * 1.1f), color = colors.text3, maxLines = 1)
        }
        StykIcon("chevron-down", Modifier.align(Alignment.CenterEnd), tint = colors.text3, size = 18.dp)
    }
}

/** The ruler: frame numbers every few frames and a tick on each. Dragging it up or down moves the boundary. */
@Composable
private fun Ruler(view: StripView, total: Int, modifier: Modifier) {
    val colors = StykTheme.colors
    val measurer = rememberTextMeasurer()
    val style = StykType.number.copy(color = colors.text2)
    Canvas(modifier) {
        val ppf = view.pixelsPerFrame
        if (ppf <= 0f) return@Canvas
        val every = listOf(1, 2, 3, 6, 12, 24, 48, 96).first { it * ppf >= 44.dp.toPx() }
        val first = floor(view.scroll / ppf).toInt().coerceAtLeast(0)
        val last = ceil((view.scroll + size.width) / ppf).toInt().coerceAtMost(total)
        for (frame in first..last) {
            val x = frame * ppf - view.scroll + 2.dp.toPx()
            drawLine(colors.tick, Offset(x, size.height - 8.dp.toPx()), Offset(x, size.height - 2.dp.toPx()), 1.dp.toPx())
            if (frame % every == 0 && frame < total) {
                val label = measurer.measure((frame + 1).toString(), style)
                drawText(label, topLeft = Offset(x + ppf / 2 - label.size.width / 2, size.height / 2 - label.size.height / 2 - 2.dp.toPx()))
            }
        }
    }
}

/** The cards of the scene's frames in the window, drawn in one pass, and the dashed + card after the last. */
@Composable
private fun Cards(row: TimelineRow?, view: StripView, total: Int, measurer: TextMeasurer, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val number = StykType.number.copy(color = colors.onPrimary)
    val playhead = core.playhead
    Canvas(modifier) {
        val ppf = view.pixelsPerFrame
        if (ppf <= 0f) return@Canvas
        val top = 4.dp.toPx()
        val height = size.height - 8.dp.toPx()
        val radius = CornerRadius(7.dp.toPx())
        val tick = playhead.value.tick
        row?.cells?.forEachIndexed { index, cell: Exposure ->
            val left = cell.tick * ppf - view.scroll + 2.dp.toPx()
            val right = cell.end * ppf - view.scroll - 2.dp.toPx()
            if (right < 0f || left > size.width) return@forEachIndexed
            val current = tick >= cell.tick && tick < cell.end
            drawRoundRect(colors.card, Offset(left, top), Size(right - left, height), radius)
            drawRoundRect(if (current) colors.accentLine else colors.cardLine, Offset(left, top), Size(right - left, height), radius, style = Stroke(if (current) 2.dp.toPx() else 1.dp.toPx()))
            // The card's number in its badge: its place among the scene's frames.
            val label = measurer.measure(cellNumber(row, index).toString(), number)
            val badge = maxOf(label.size.width + 10.dp.toPx(), 20.dp.toPx())
            // A card narrower than its number shows none (the frame box names the one on show).
            if (right - left >= badge + 8.dp.toPx()) {
                drawRoundRect(if (current) colors.accent else colors.text3, Offset(left + 4.dp.toPx(), top + 4.dp.toPx()), Size(badge, 20.dp.toPx()), CornerRadius(10.dp.toPx()))
                drawText(label, topLeft = Offset(left + 4.dp.toPx() + badge / 2 - label.size.width / 2, top + 4.dp.toPx() + 10.dp.toPx() - label.size.height / 2))
            }
            if (!cell.empty) drawCircle(colors.accent, 4.dp.toPx(), Offset(left + 9.dp.toPx(), top + height - 9.dp.toPx()))
        }
        val end = total * ppf - view.scroll + 2.dp.toPx()
        if (end < size.width) {
            val plus = Size(44.dp.toPx(), height)
            drawRoundRect(colors.cardLine, Offset(end, top), plus, radius, style = Stroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))))
            val c = Offset(end + plus.width / 2, top + height / 2)
            val arm = 7.dp.toPx()
            drawLine(colors.text2, c - Offset(arm, 0f), c + Offset(arm, 0f), 2.dp.toPx())
            drawLine(colors.text2, c - Offset(0f, arm), c + Offset(0f, arm), 2.dp.toPx())
        }
    }
}

/**
 * A card's number: its place in the window plus the cards before the window. The window starts at a frame, not a card, so
 * until the core sends the cards' own numbers (a gap named in docs/ANDROID-INTERFACE.md) the strip asks from frame 0.
 */
private fun cellNumber(row: TimelineRow, index: Int): Int = index + 1

/** The playhead: a line over the strip and its frame number on the ruler, redrawn (not recomposed) as it moves. */
@Composable
private fun Playhead(view: StripView, ruler: Dp, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val measurer = rememberTextMeasurer()
    val style = StykType.number.copy(color = colors.onAccent)
    Box(
        modifier.drawBehind {
            val ppf = view.pixelsPerFrame
            if (ppf <= 0f) return@drawBehind
            val tick = core.playhead.value.tick
            val x = (tick.toFloat() + 0.5f) * ppf - view.scroll + 2.dp.toPx()
            if (x < 0f || x > size.width) return@drawBehind
            drawLine(colors.accentLine, Offset(x, ruler.toPx() / 2), Offset(x, size.height), 2.dp.toPx())
            val label = measurer.measure((tick.toInt() + 1).toString(), style)
            val r = maxOf(14.dp.toPx(), label.size.width / 2 + 6.dp.toPx())
            val cy = ruler.toPx() / 2
            drawCircle(colors.accent, r, Offset(x, cy))
            drawText(label, topLeft = Offset(x - label.size.width / 2, cy - label.size.height / 2))
        },
    )
}
