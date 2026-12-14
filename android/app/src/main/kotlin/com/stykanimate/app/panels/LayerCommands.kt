package com.stykanimate.app.panels

import com.stykanimate.engine.generated.*

// styk_core::timeline::LAYER_COLORS, in storage order, shared by the timeline and layer inspector.
internal val layerPalette = listOf(
    "blue" to 0x3399ee, "violet" to 0x9966dd, "rose" to 0xdf6690,
    "orange" to 0xd99035, "green" to 0x43a878, "teal" to 0x36a8b5,
)

// Match the timeline strip. A range left behind in Animate does not select a paint target in Draw.
internal fun layerMarked(timeline: Timeline, row: TimelineRow, drawing: Boolean): Boolean =
    if (drawing) timeline.activeLayer == row.id
    else row.selected || (timeline.activeLayer == row.id && timeline.window.none { it.selected })

internal fun canEditLayer(kind: Int, action: Int): Boolean = when (action) {
    0, 1, 2 -> kind == 0 || kind == 2 || kind == 3
    4, 5 -> kind == 0 || kind == 1
    6, 7, 10, 11 -> kind == 0
    9 -> kind == 1
    else -> false
}

internal fun layerCommand(timeline: Timeline, row: TimelineRow?, action: Int, value: Int = 0, name: String = ""): (WireMessages.() -> Unit)? {
    if (!timeline.ready || timeline.document == 0L) return null
    if (row == null) {
        if (action !in listOf(3, 8, 12, 13)) return null
    } else {
        if (!canEditLayer(row.kind, action) || row.id.isBlank() || timeline.window.none { it.id == row.id }) return null
        if (action == 5 && name.isBlank()) return null
        if (action == 11 && value !in 2 until timeline.rows) return null
    }
    return {
        timelineLayerAction(timeline.document, timeline.lineage, timeline.revision, row?.id ?: "", action, value, name)
    }
}
