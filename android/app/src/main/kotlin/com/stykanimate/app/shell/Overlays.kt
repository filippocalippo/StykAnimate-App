package com.stykanimate.app.shell

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.geometry.Offset
import com.stykanimate.app.design.MenuItem

/**
 * What stands over the editor, topmost last: a long-press menu, a sheet, a mode (docs/ANDROID-INTERFACE.md, "Back"). Back
 * closes the topmost first; with nothing open, Back in the editor goes Home. Presentation state only: which overlay is
 * open, never what it does to the document.
 */
sealed interface Overlay {
    /** Back, a tap outside, or the overlay's own close: removes it. */
    val key: String

    /** A long-press menu where the finger pressed. */
    data class Menu(override val key: String, val anchor: Offset, val items: List<MenuItem>, val title: String = "") : Overlay

    /** A sheet or a panel, drawn by the area that opened it: [key] says which ("panels", "values:joint", "number-pad"). */
    data class Sheet(override val key: String, val argument: String = "") : Overlay

    /** A mode with its banner (motion paths, the camera's lens, select several): its area draws it and ends it on Back. */
    data class Mode(override val key: String) : Overlay
}

/** The stack of overlays. One per editor; read it through [LocalOverlays]. */
@Stable
class Overlays {
    private val stack = mutableStateListOf<Overlay>()

    /** Topmost last. */
    val open: List<Overlay> get() = stack

    val top: Overlay? get() = stack.lastOrNull()

    /** Opens [overlay] on top; one with the same key is replaced (a second long press moves the menu). */
    fun show(overlay: Overlay) {
        stack.removeAll { it.key == overlay.key }
        if (overlay is Overlay.Menu) stack.removeAll { it is Overlay.Menu }
        stack.add(overlay)
    }

    fun dismiss(key: String) {
        stack.removeAll { it.key == key }
    }

    /** Closes the topmost overlay; false when nothing was open. */
    fun back(): Boolean {
        if (stack.isEmpty()) return false
        stack.removeAt(stack.lastIndex)
        return true
    }

    fun isOpen(key: String): Boolean = stack.any { it.key == key }

    fun clear() = stack.clear()
}

val LocalOverlays = staticCompositionLocalOf { Overlays() }

/**
 * Back as the mockup says: the topmost menu, sheet or mode first, then [home] (the editor's way back to Home). On Home
 * itself nothing is handled here, so the system takes Back (and shows its predictive back-to-home animation).
 */
@Composable
fun EditorBack(overlays: Overlays, home: () -> Unit) {
    // A screenshot on the computer renders without an activity: nothing to go back from there.
    if (androidx.activity.compose.LocalOnBackPressedDispatcherOwner.current == null) return
    BackHandler(enabled = true) {
        if (!overlays.back()) home()
    }
}
