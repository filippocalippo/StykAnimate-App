package com.stykanimate.app.settings

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf

/**
 * The interface's own preferences that only change how it looks (Settings › Theme, the hand, haptics, dots), read by every
 * screen through [LocalPreferences]. Settings that change what a feature does are the core's (`styk-core` settings). The
 * Settings task wires these to the core's stored settings; until then they are the defaults.
 */
@Immutable
data class Preferences(
    /** null follows the system. */
    val dark: Boolean? = null,
    val leftHand: Boolean = false,
    val haptics: Boolean = true,
)

val LocalPreferences = staticCompositionLocalOf { Preferences() }
