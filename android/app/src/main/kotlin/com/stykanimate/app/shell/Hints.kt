package com.stykanimate.app.shell

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.geometry.Offset
import com.stykanimate.app.design.HintSide

/** Which hints a person has seen, so that none is shown twice. Settings › Teaching owns it (its task wires the core's). */
interface HintMemory {
    fun seen(id: String): Boolean

    fun remember(id: String)

    /** Kept for this run of the app only, until the settings task keeps it in the core's settings. */
    class InMemory : HintMemory {
        private val ids = mutableSetOf<String>()

        override fun seen(id: String) = id in ids

        override fun remember(id: String) {
            ids += id
        }
    }
}

/** A hint on show: its id, its text (from the catalogue), and the control's edge it points at. */
data class ShownHint(val id: String, val text: String, val at: Offset, val side: HintSide)

/**
 * The one-time hints (the mockup's "taught once, when it would have helped"): one at a time, gone at the next touch, never
 * two in a row (the next waits for a touch in between), never twice. An area asks with [offer]; the shell draws [shown]
 * and calls [touched] on every touch anywhere.
 */
@Stable
class Hints(private val memory: HintMemory = HintMemory.InMemory()) {
    var shown: ShownHint? by mutableStateOf(null)
        private set

    private var touchedSinceLast = true

    /** Shows [hint] unless it was seen, another is on show, or no touch came since the last one. */
    fun offer(hint: ShownHint): Boolean {
        if (memory.seen(hint.id) || shown != null || !touchedSinceLast) return false
        memory.remember(hint.id)
        shown = hint
        touchedSinceLast = false
        return true
    }

    /** A touch anywhere: the hint on show goes. */
    fun touched() {
        shown = null
        touchedSinceLast = true
    }
}

val LocalHints = staticCompositionLocalOf { Hints() }
