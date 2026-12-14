package com.stykanimate.app.timeline

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.rememberScrollableState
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
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Split
import com.stykanimate.app.shell.boundaryDrag
import com.stykanimate.engine.generated.timelineFrames
import kotlin.math.roundToInt

const val STRIP_TAG = "frames-strip"
const val RULER_TAG = "frames-ruler"
const val FRAME_BUTTON_TAG = "frame-options"

/** The overview is in scene time in both modes. Layer-specific keys stay separate from scene actions. */
@Composable
fun FramesStrip(split: Split, height: Dp) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val colors = StykTheme.colors
    val density = LocalDensity.current.density
    val numbers = rememberStripNumbers()
    val total by remember(core) { derivedStateOf { core.playhead.value.total } }
    val document by remember(core) { derivedStateOf { core.timeline.value.document } }
    val lineage by remember(core) { derivedStateOf { core.timeline.value.lineage } }
    val head = if (layout.tablet) StykSize.timelineHeadTablet else StykSize.timelineHead
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.surface)) {
        // Keep enough room for both the playhead and a neighbouring pose at narrow split-screen widths.
        val headWidth = minOf(head, maxWidth * 0.42f)
        val width = (constraints.maxWidth - with(LocalDensity.current) { headWidth.roundToPx() }).coerceAtLeast(1)
        val zoomDp = remember(document, lineage) { mutableStateOf<Float?>(null) }
        val view = remember(document, lineage, total, width, density) { StripView(width.toFloat(), total, density, zoomDp) }
        val scroll = rememberScrollableState(view::pan)
        LaunchedEffect(core, view) {
            snapshotFlow { core.playhead.value.tick.toInt() }.collect { view.reveal(it) }
        }
        LaunchedEffect(core, view) {
            snapshotFlow { view.window() }.collect { frames ->
                if (!frames.isEmpty()) core.send { timelineFrames(frames.first, frames.last - frames.first + 1) }
            }
        }
        val overview = split.rulerHeight + split.rowHeight
        Column(Modifier.fillMaxSize()) {
            Row(Modifier.fillMaxWidth().height(overview)) {
                FrameBox(view, headWidth, Modifier.width(headWidth).fillMaxHeight())
                Box(Modifier.weight(1f).fillMaxHeight().clipToBounds().pinchStrip(view)) {
                    Column(Modifier.fillMaxSize()) {
                        Ruler(
                            view, numbers,
                            Modifier.fillMaxWidth().height(split.rulerHeight).testTag(RULER_TAG)
                                .boundaryDrag(split, height).scrub(view).accessibleTime(view).zoomActions(view),
                        )
                        Cards(
                            core.strip.value.cards, view, numbers,
                            Modifier.fillMaxWidth().height(split.rowHeight).testTag(STRIP_TAG)
                                .cardGestures(view, scroll),
                        )
                    }
                    Playhead(view, split.rulerHeight, numbers, Modifier.fillMaxSize())
                }
            }
            if (height > overview) {
                val visibleRows = ((height - overview) / split.rowHeight).roundToInt().coerceAtLeast(1)
                AdvancedTracks(view, headWidth, split.rowHeight, visibleRows, scroll, Modifier.fillMaxWidth().weight(1f))
            }
        }
    }
}

/** TalkBack's slider and the full-height menu are equivalent to precision gestures on a small cell. */
@Composable
private fun Modifier.accessibleTime(view: StripView): Modifier {
    val core = LocalCore.current
    val label = text("timeline.goToFrame")
    val total = view.total
    if (total <= 0) return this
    return semantics {
        contentDescription = label
        val current = (core.playhead.value.tick.toInt() + 1).coerceIn(1, total)
        progressBarRangeInfo = ProgressBarRangeInfo(current.toFloat(), 1f..total.toFloat(), (total - 2).coerceAtLeast(0))
        stateDescription = "$current / $total"
        setProgress { requested ->
            if (!requested.isFinite()) return@setProgress false
            val tick = requested.roundToInt().coerceIn(1, total) - 1
            if (tick + 1 == current) return@setProgress false
            // TimelineSeek ends playback in the Rust session. A second Play toggle can restart a finished clip.
            core.seek(tick.toDouble())
            true
        }
    }
}

@Composable
private fun FrameBox(view: StripView, width: Dp, modifier: Modifier) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val overlays = LocalOverlays.current
    val title = text("timeline.menu")
    val editor = core.editor.value
    val preview = view.preview
    val hold = preview?.frames ?: editor.frameEnd - editor.frameTick
    val label = text("native.phone.frame", "frame" to editor.frame + 1)
    val dragging = view.drag
    val details = text("native.phone.frameOf", "frames" to editor.frames, "hold" to hold)
    val available = width.value / LocalDensity.current.fontScale
    val compact = available < 90f || label.length * 8 + 34 > available
    val tiny = available < 72f
    val summary = text("filmstrip.frameOf", "frame" to editor.frame + 1, "total" to editor.frames)
    val canOpen by remember(core) { derivedStateOf { core.timeline.value.ready && core.editor.value.frames > 0 } }
    Row(
        modifier
            .testTag(FRAME_BUTTON_TAG)
            .semantics { contentDescription = summary; stateDescription = details }
            .background(colors.raised)
            .clickable(enabled = canOpen, role = Role.Button, onClickLabel = title) {
                if (core.playhead.value.playing) core.play()
                val sheet = core.timeline.value
                FrameTarget.from(sheet, core.editor.value).takeIf { it.current(sheet) }?.show(overlays)
            }
            .padding(start = 11.dp, end = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            val heading = when {
                dragging?.original != null -> text("app.move")
                dragging != null -> text("export.range")
                compact -> (editor.frame + 1).toString()
                else -> label
            }
            val hint = when {
                dragging != null -> dragging.span.let { if (it.first == it.last) (it.first + 1).toString() else "${it.first + 1}–${it.last + 1}" }
                compact -> "× $hold"
                else -> details
            }
            Text(heading, style = StykType.frameTitle, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(hint, style = StykType.caption, color = if (preview == null && dragging == null) colors.text2 else colors.accentText, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (!tiny) StykIcon("chevron-down", tint = colors.text2, size = 17.dp)
    }
}
