package com.stykanimate.app.timeline

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameNanos
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.Overlays
import com.stykanimate.engine.generated.Timeline
import kotlin.math.abs
import kotlinx.coroutines.flow.collectLatest

/**
 * Long-press a track, then drag. On an unselected cell this sweeps a range; from inside an
 * already selected key/range it moves the selection. The preview is local, never a document edit.
 */
internal data class TrackDrag(
    val target: CellTarget,
    val original: IntRange?,
    val through: Int,
    val fingerX: Float,
) {
    val span: IntRange get() {
        val source = original ?: return minOf(target.tick, through)..maxOf(target.tick, through)
        val by = through - target.tick
        return source.first + by..source.last + by
    }

    fun moved(tick: Int, x: Float, total: Int): TrackDrag {
        val source = original
        val at = if (source == null) tick.coerceIn(0, total - 1) else {
            // Preserve the point under the finger when a multi-key selection reaches either end.
            tick.coerceIn(target.tick - source.first, total - 1 - (source.last - target.tick))
        }
        return copy(through = at, fingerX = x)
    }

    /** Scroll only for a deliberate drag into the edge band; an idle long press remains a menu. */
    fun edgeSpeed(view: StripView): Float {
        val zone = minOf(view.width * 0.18f, 30f * view.density)
        if (zone <= 0f) return 0f
        val fraction = when {
            fingerX < zone -> (zone - fingerX) / zone
            fingerX > view.width - zone -> (view.width - zone - fingerX) / zone
            else -> 0f
        }
        return fraction.coerceIn(-1f, 1f) * 320f * view.density
    }

    fun current(sheet: Timeline): Boolean {
        if (!target.current(sheet)) return false
        val row = sheet.window.firstOrNull { it.id == target.id } ?: return false
        return original == null || (row.selected && !row.locked &&
            sheet.selectionStart == original.first && sheet.selectionEnd == original.last &&
            sheet.window.none { it.selected && it.id != target.id })
    }

    /**
     * The projection includes the leading hold. A key elsewhere in that hold will not be overwritten:
     * Rust replaces keys only on exact landing ticks. Unknown offscreen spans always need consent.
     */
    fun needsConfirmation(sheet: Timeline): Boolean {
        val source = original ?: return false
        val destination = span
        val end = sheet.firstFrame.toLong() + sheet.frames
        if (minOf(source.first, destination.first) < sheet.firstFrame || maxOf(source.last, destination.last) >= end) return true
        val cells = sheet.window.firstOrNull { it.id == target.id }?.cells ?: return true
        val by = destination.first - source.first
        var sawKey = false
        for (cell in cells) {
            if (cell.tick !in source) continue
            sawKey = true
            val landing = cell.tick + by
            if (landing !in source && cells.binarySearchBy(landing) { it.tick } >= 0) return true
        }
        // If a hold was selected rather than a key, Rust materializes the pose at the first tick.
        return !sawKey && cells.binarySearchBy(destination.first) { it.tick } >= 0
    }

    fun drop(core: CoreConnection, overlays: Overlays): Boolean {
        val sheet = core.timeline.value
        if (!current(sheet) || core.stage.value.workspace != 0 || core.playhead.value.playing) return false
        if (original == null) {
            target.selectSpan(core, through)
            return true
        }
        if (through == target.tick) return false
        if (needsConfirmation(sheet)) {
            target.show(overlays, PendingDrop(original, span.first))
            return true
        }
        return target.edit(core, CellAction.Move, through - target.tick)
    }

    companion object {
        fun start(sheet: Timeline, id: String, tick: Int, x: Float): TrackDrag? {
            val target = CellTarget(sheet.document, sheet.lineage, sheet.revision, id, tick)
            if (!target.current(sheet)) return null
            val row = sheet.window.firstOrNull { it.id == id && it.kind != 1 } ?: return null
            val selected = if (row.selected && !row.locked && sheet.selectionStart >= 0 &&
                sheet.selectionEnd < sheet.total && tick in sheet.selectionStart..sheet.selectionEnd &&
                sheet.window.none { it.selected && it.id != id } &&
                row.cells.any { tick >= it.tick && tick < it.end }
            ) sheet.selectionStart..sheet.selectionEnd else null
            return TrackDrag(target, selected, tick, x)
        }
    }
}

/** Edge reveal continues even when the finger is stationary. Never await the projection on the input thread. */
@Composable
internal fun TrackEdgeScroll(view: StripView) {
    LaunchedEffect(view) {
        snapshotFlow { view.drag?.edgeSpeed(view) ?: 0f }.collectLatest { speed ->
            if (abs(speed) < 1f) return@collectLatest
            var previous = withFrameNanos { it }
            while (true) {
                val now = withFrameNanos { it }
                val drag = view.drag ?: break
                val elapsed = (now - previous).coerceIn(0L, 50_000_000L) / 1_000_000_000f
                if (view.pan(speed * elapsed) == 0f) break
                view.drag = drag.moved(view.seekTick(drag.fingerX), drag.fingerX, view.total)
                previous = now
            }
        }
    }
}
