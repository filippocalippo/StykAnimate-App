package com.stykanimate.app.design

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalView

/**
 * The one way the interface makes the phone tick (docs/ANDROID-INTERFACE.md, "Haptics"): where the mockup has one (a snap,
 * a long press answering, a flick committing), and never when Settings › Haptics is off. Through the view, so the system's
 * own haptics setting is respected too.
 */
class Haptics internal constructor(private val view: View?, private val enabled: () -> Boolean) {
    private fun perform(constant: Int) {
        if (enabled()) view?.performHapticFeedback(constant)
    }

    /** A long press answered: its menu opened, or a drag from it began. */
    fun longPress() = perform(HapticFeedbackConstants.LONG_PRESS)

    /** A value snapped to a step, a boundary to a row, a second finger latched. */
    fun tick() = perform(if (Build.VERSION.SDK_INT >= 27) HapticFeedbackConstants.TEXT_HANDLE_MOVE else HapticFeedbackConstants.CLOCK_TICK)

    /** A gesture committed (a flick duplicated a frame, a two-finger tap undid). */
    fun confirm() = perform(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY)

    /** A gesture refused (nothing to undo, a drag past an edge). */
    fun reject() = perform(if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)

    companion object {
        /** No haptics at all: previews and screenshots. */
        val None = Haptics(null) { false }
    }
}

val LocalHaptics = staticCompositionLocalOf { Haptics.None }

/** Provides [Haptics] on this view; [enabled] reads Settings › Haptics each time (true until Settings wires it). */
@Composable
fun ProvideHaptics(enabled: () -> Boolean = { true }, content: @Composable () -> Unit) {
    val view = LocalView.current
    val current = androidx.compose.runtime.rememberUpdatedState(enabled)
    val haptics = remember(view) { Haptics(view) { current.value() } }
    CompositionLocalProvider(LocalHaptics provides haptics, content = content)
}
