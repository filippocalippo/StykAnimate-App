package com.stykanimate.app.timeline

import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.engine.generated.Editor
import com.stykanimate.engine.generated.StripCard
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.WireMessages
import com.stykanimate.engine.generated.timelineCardAction
import com.stykanimate.engine.generated.timelinePlaybackRange
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt

internal const val FRAME_SHEET = "frame-actions"
internal const val MAX_HOLD = 65_535
/** Same limit as the shared sheet. An empty Advanced tick is a cursor, never a new key. */
internal fun seekLimit(advanced: Boolean, authoredTotal: Int) =
    if (advanced) 10_000_000 else authoredTotal.coerceAtLeast(1)


internal enum class CardAction(val code: Int, val command: String) {
    Select(0, "timeline-seek"),
    Hold(1, "extend-keyframe"),
    Duplicate(2, "add-frame"),
    Delete(3, "delete-frame"),
    SelectRange(4, "timeline-select-card"),
}

/**
 * A touch refers to a particular scene card in a particular version of the document.
 * Never reinterpret an old sheet or a finger-up as an edit to whatever has since taken its place.
 */
internal data class FrameTarget(
    val document: Long,
    val lineage: Long,
    val revision: Long,
    val index: Int,
    val tick: Int,
    val end: Int,
) {
    val hold get() = end - tick

    fun current(sheet: Timeline): Boolean =
        sheet.ready && document != 0L && document == sheet.document && lineage == sheet.lineage &&
            revision == sheet.revision && tick >= 0 && end > tick && end <= sheet.total && index >= 0

    fun show(overlays: Overlays, confirmDelete: Boolean = false) {
        overlays.show(Overlay.Sheet(FRAME_SHEET, encode() + if (confirmDelete) "|delete" else ""))
    }

    fun encode(): String = listOf(document, lineage, revision, index, tick, end).joinToString(":")

    fun write(wire: WireMessages, action: CardAction, frames: Int = 0) {
        wire.timelineCardAction(document, lineage, revision, index, tick, end, action.code, frames)
    }

    fun send(core: CoreConnection, action: CardAction, frames: Int = 0): Boolean {
        if (!current(core.timeline.value)) return false
        // Drawing cels navigate with the same seek as the ruler; card mutations keep their registry gates.
        if (action == CardAction.Select && core.stage.value.workspace == 1) {
            core.seek(tick.toDouble())
            return true
        }
        if (!core.command(action.command).enabled) return false
        if (action == CardAction.SelectRange && (core.timeline.value.advanced || frames !in 0 until core.editor.value.frames)) return false
        if (action == CardAction.Delete && core.editor.value.frames < 2) return false
        if (action == CardAction.Hold && (frames !in 1..MAX_HOLD || frames == hold)) return false
        core.send { this@FrameTarget.write(this, action, frames) }
        return true
    }

    /** Half-open ticks, regardless of the overview's card count. A stale sheet cannot change another project's playback. */
    fun preview(core: CoreConnection, start: Int, after: Int): Boolean {
        val sheet = core.timeline.value
        if (!current(sheet) || start < 0 || start >= after || after > sheet.total) return false
        if (!core.command("timeline-playback-range").enabled) return false
        core.send { timelinePlaybackRange(document, lineage, revision, start, after) }
        return true
    }

    companion object {
        fun from(sheet: Timeline, card: StripCard) =
            FrameTarget(sheet.document, sheet.lineage, sheet.revision, card.index, card.tick, card.end)

        fun from(sheet: Timeline, editor: Editor) =
            FrameTarget(sheet.document, sheet.lineage, sheet.revision, editor.frame, editor.frameTick, editor.frameEnd)

        fun decode(argument: String): FrameTarget? {
            val p = argument.split(':')
            if (p.size != 6) return null
            return FrameTarget(
                p[0].toLongOrNull() ?: return null, p[1].toLongOrNull() ?: return null,
                p[2].toLongOrNull() ?: return null, p[3].toIntOrNull() ?: return null,
                p[4].toIntOrNull() ?: return null, p[5].toIntOrNull() ?: return null,
            )
        }
    }
}

/** Half-open time spans; the first pose can start before the requested viewport. */
internal fun List<StripCard>.atTick(tick: Int): StripCard? {
    var lo = 0
    var hi = size
    while (lo < hi) {
        val mid = (lo + hi) ushr 1
        val card = this[mid]
        when {
            tick < card.tick -> hi = mid
            tick >= card.end -> lo = mid + 1
            else -> return card
        }
    }
    return null
}

internal data class HoldPreview(val target: FrameTarget, val frames: Int)

/** No message is sent while an edge is moving. A cancelled edit therefore needs no undo. */
internal fun proposedHold(initial: Int, distance: Float, pixelsPerFrame: Float): Int {
    if (pixelsPerFrame <= 0f || !distance.isFinite()) return initial
    val change = (distance / pixelsPerFrame).roundToInt()
    return (initial.toLong() + change).coerceIn(1L, MAX_HOLD.toLong()).toInt()
}

/**
 * Keep time in double precision until projecting into local canvas pixels. At ten million ticks a
 * single-precision absolute position would lose the difference between adjacent grip and cell edges.
 * The focus is deliberately not a Compose read during composition: panning only invalidates drawing.
 */
@Stable
internal class StripView(
    val width: Float,
    val total: Int,
    val density: Float,
    private val zoomDp: MutableState<Float?> = mutableStateOf(null),
) {
    val plusWidth = 52f * density
    private val restingWidth = ((width - plusWidth) / total.coerceAtLeast(1)).coerceIn(38f * density, 96f * density)
    val pixelsPerFrame: Float get() = zoomDp.value?.times(density) ?: restingWidth
    private val lastScroll get() = (total.toDouble() * pixelsPerFrame + plusWidth - width).coerceAtLeast(0.0)
    val scrollLimit: Double get() = lastScroll
    var scroll by mutableDoubleStateOf(0.0)
        private set
    var preview by mutableStateOf<HoldPreview?>(null)
    var drag by mutableStateOf<TrackDrag?>(null)

    fun x(tick: Double): Float = (tick * pixelsPerFrame - scroll).toFloat()
    fun x(tick: Int) = x(tick.toDouble())
    fun tickAt(x: Float): Int = floor((scroll + x) / pixelsPerFrame).toInt()
    fun seekTick(x: Float): Int = tickAt(x).coerceIn(0, (total - 1).coerceAtLeast(0))
    fun onPlus(x: Float): Boolean = total > 0 && x >= this.x(total) && x < this.x(total) + plusWidth

    /** Positive finger movement pans toward earlier frames. Return actual consumption for nested scrolling. */
    fun pan(delta: Float): Float {
        if (!delta.isFinite()) return 0f
        val before = scroll
        scroll = (scroll - delta).coerceIn(0.0, lastScroll)
        return (before - scroll).toFloat()
    }

    /** Keep the frame under the fingers fixed as the strip scales, including a two-finger pan. */
    fun zoom(factor: Float, anchor: Float = width / 2f, center: Float = anchor): Boolean {
        if (total <= 0 || !factor.isFinite() || factor <= 0f || !anchor.isFinite() || !center.isFinite() || preview != null || drag != null) return false
        val time = (scroll + anchor) / pixelsPerFrame
        val oldWidth = pixelsPerFrame
        val oldScroll = scroll
        zoomDp.value = (oldWidth / density * factor).coerceIn(12f, 96f)
        scroll = (time * pixelsPerFrame - center).coerceIn(0.0, lastScroll)
        return oldWidth != pixelsPerFrame || oldScroll != scroll
    }

    fun resetZoom(tick: Int): Boolean {
        if (zoomDp.value == null) return false
        zoomDp.value = null
        scroll = scroll.coerceIn(0.0, lastScroll)
        reveal(tick)
        return true
    }

    /** Follow changed playheads only. A manual pan while the playhead is stationary is left alone. */
    fun reveal(tick: Int) {
        if (width <= 0f || total < 1 || preview != null || drag != null) return
        val left = tick.coerceIn(0, total - 1).toDouble() * pixelsPerFrame
        val right = left + pixelsPerFrame
        val margin = minOf(width * 0.18f, pixelsPerFrame)
        scroll = when {
            left < scroll -> left - margin
            right > scroll + width -> right - width + margin
            else -> scroll
        }.coerceIn(0.0, lastScroll)
    }

    private var lastWindow = IntRange.EMPTY

    /** Bucketed prefetch: reuse the same range until we cross a page or change scale. */
    fun window(): IntRange {
        if (width <= 0f || total <= 0) return IntRange.EMPTY
        val page = ceil(width / pixelsPerFrame).toInt().coerceAtLeast(1)
        val start = tickAt(0f).coerceIn(0, total - 1) / page * page
        val first = (start - page).coerceAtLeast(0)
        val after = minOf(total.toLong(), start.toLong() + 3L * page).toInt()
        if (lastWindow.first != first || lastWindow.last != after - 1) lastWindow = first until after
        return lastWindow
    }
}

/** A deliberate short vertical throw. The downward gesture opens confirmation; it never deletes on its own. */
internal fun flickAction(enabled: Boolean, dxDp: Float, dyDp: Float, millis: Long): CardAction? {
    if (!enabled || millis !in 1L..350L || !dxDp.isFinite() || !dyDp.isFinite()) return null
    if (kotlin.math.abs(dyDp) < maxOf(32f, kotlin.math.abs(dxDp) * 2f)) return null
    return if (dyDp < 0f) CardAction.Duplicate else CardAction.Delete
}
