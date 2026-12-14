package com.stykanimate.app.timeline

import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.Overlays
import com.stykanimate.engine.generated.Timeline
import com.stykanimate.engine.generated.seek
import com.stykanimate.engine.generated.timelineLayerAction
import com.stykanimate.engine.generated.timelineCellAction

internal const val CELL_SHEET = "keyframe-actions"

internal enum class CellAction(val code: Int) { Select(0), Extend(1), Resize(2), Move(3), Copy(4), Easing(5) }

/** Only a proposed move onto occupied or unprojected keys needs the second, explicit confirmation. */
internal data class PendingDrop(val source: IntRange, val destination: Int)

/** The row id is opaque, including any punctuation imported from the project. */
internal data class CellTarget(
    val document: Long,
    val lineage: Long,
    val revision: Long,
    val id: String,
    val tick: Int,
    val pending: PendingDrop? = null,
) {
    fun current(sheet: Timeline): Boolean =
        sheet.advanced && sheet.ready && document != 0L && document == sheet.document && lineage == sheet.lineage &&
            revision == sheet.revision && tick in 0 until sheet.total && id.isNotEmpty() &&
            (pending == null || (sheet.selectionStart == pending.source.first && sheet.selectionEnd == pending.source.last &&
                tick in pending.source && sheet.window.any { it.id == id && it.selected && !it.locked }))

    fun show(overlays: Overlays, proposal: PendingDrop? = null) {
        val prefix = if (proposal == null) "" else "move:${proposal.source.first}:${proposal.source.last}:${proposal.destination}:"
        overlays.show(Overlay.Sheet(CELL_SHEET, prefix + "$document:$lineage:$revision:$tick:$id"))
    }

    /** Give a drag an explicit anchor rather than reusing a previous range, possibly on another layer. */
    fun selectSpan(core: CoreConnection, through: Int) {
        val sheet = core.timeline.value
        if (!current(sheet) || through !in 0 until sheet.total || core.stage.value.workspace != 0) return
        core.send {
            timelineCellAction(document, lineage, revision, id, tick, tick, CellAction.Select.code, 0)
            if (tick != through) timelineCellAction(document, lineage, revision, id, through, through, CellAction.Extend.code, 0)
        }
    }

    fun select(core: CoreConnection, extendTo: Int? = null) {
        val sheet = core.timeline.value
        val at = extendTo ?: tick
        if (!current(sheet) || at !in 0 until sheet.total) return
        if (core.stage.value.workspace == 1) {
            // Draw chooses a cel without invoking Animate's range/key tools. Both inputs cross in order.
            val drawing = sheet.window.any { it.id == id && it.drawing }
            core.send {
                if (drawing) timelineLayerAction(document, lineage, revision, id, 0, 0, "")
                seek(at.toDouble())
            }
            return
        }
        val operation = if (extendTo == null) CellAction.Select else CellAction.Extend
        core.send { timelineCellAction(document, lineage, revision, id, at, at, operation.code, 0) }
    }

    fun edit(core: CoreConnection, operation: CellAction, value: Int, key: Int? = null): Boolean {
        val sheet = core.timeline.value
        if (!current(sheet)) return false
        val row = sheet.window.find { it.id == id } ?: return false
        if (!row.selected || row.locked || row.kind == 1 || sheet.selectionStart < 0) return false
        val start = key ?: sheet.selectionStart
        val end = sheet.selectionEnd
        val valid = when (operation) {
            CellAction.Resize -> key != null && value in 1..MAX_HOLD && row.cells.any { it.tick == key }
            CellAction.Move, CellAction.Copy -> value != 0 && start.toLong() + value >= 0L && end.toLong() + value < 10_000_000L
            CellAction.Easing -> value in 0..5 && (!row.drawing || value == 5)
            else -> false
        }
        if (!valid) return false
        core.send { timelineCellAction(document, lineage, revision, id, start, end, operation.code, value) }
        return true
    }

    companion object {
        fun decode(argument: String): CellTarget? {
            val proposal = if (argument.startsWith("move:")) argument.split(':', limit = 5) else null
            val pending = proposal?.let {
                if (it.size != 5) return null
                val first = it[1].toIntOrNull() ?: return null
                val last = it[2].toIntOrNull() ?: return null
                val destination = it[3].toIntOrNull() ?: return null
                if (first < 0 || last < first || destination < 0 || destination.toLong() + last - first >= 10_000_000L) return null
                PendingDrop(first..last, destination)
            }
            val p = (proposal?.get(4) ?: argument).split(':', limit = 5)
            if (p.size != 5) return null
            return CellTarget(
                p[0].toLongOrNull() ?: return null, p[1].toLongOrNull() ?: return null,
                p[2].toLongOrNull() ?: return null, p[4], p[3].toIntOrNull() ?: return null, pending,
            )
        }
    }
}
