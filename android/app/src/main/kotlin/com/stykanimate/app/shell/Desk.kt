package com.stykanimate.app.shell

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** The only presentation state shared by the chrome and the stage. A focus toggle never recreates the native surface. */
@Stable
class Desk {
    var focused by mutableStateOf(false)
    var modifiers by mutableStateOf(false)
}

val LocalDesk = staticCompositionLocalOf { Desk() }

/**
 * Never squeeze a target below 48 dp to fit another button. The order and sizes depend on the *usable* edge, not the
 * screen diagonal, document or Undo state. On wide devices a spare slot can expose Layers directly. In the compact
 * layouts the same control lives in Panels. When a freeform window is tiny the bar scrolls instead of clipping.
 *
 * A left thumb moves the primary action, not the direction of playback. On its side the entire rail changes sides.
 */
internal data class Transport(val ids: List<String>, val play: Dp, val add: Dp) {
    val length: Dp get() = 48.dp * (ids.size - 2) + play + add
}

internal fun transport(edge: Dp, vertical: Boolean, left: Boolean): Transport {
    val history = listOf("undo", "redo")
    val time = listOf("previous-frame", "play", "next-frame")
    val extras = buildList {
        if (edge >= 336.dp) add("toggle-onion")
        if (edge >= 384.dp) add("layers")
    }
    val ids = if (!vertical && left) listOf("add-frame") + time + extras.asReversed() + history.asReversed()
        else history + extras + time + "add-frame"
    val surplus = maxOf(0.dp, edge - 48.dp * ids.size)
    val play = minOf(8.dp, surplus / 3)
    val add = minOf(if (vertical) 8.dp else 16.dp, surplus - play)
    return Transport(ids, 48.dp + play, 48.dp + add)
}

/** A file that has never been written is not "saved", even if still pristine. */
internal fun saveStatus(saving: Boolean, unsaved: Boolean, file: String) = when {
    saving -> "common.saving"
    unsaved || file.isBlank() -> "native.home.unsaved"
    else -> "native.home.saved"
}
