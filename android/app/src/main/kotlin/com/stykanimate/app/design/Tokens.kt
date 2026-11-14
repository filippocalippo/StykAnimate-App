package com.stykanimate.app.design

import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * The phone's colours: the mockup's `tokens.css`, which follows the app's "Islands" tokens (`src/styles/tokens.css`,
 * `styk-design`'s tokens): neutral mist and ink surfaces and one Styk blue. Where the phone's mockup differs from the
 * desktop's tokens, the mockup wins on the phone (docs/ANDROID-INTERFACE.md, "Tokens"). Read them through [StykTheme.colors].
 */
@Immutable
data class StykColors(
    val dark: Boolean,
    /** Behind everything: the window. */
    val field: Color,
    /** The timeline, the bar, cards at rest. */
    val surface: Color,
    /** What floats: the pill, sheets, menus. */
    val raised: Color,
    /** A value chip, a text field. */
    val sunken: Color,
    /** A track: the workspace switch, the play button, a pressed toggle. */
    val well: Color,
    val hover: Color,
    val pressed: Color,
    /** A selected row or tab. */
    val selected: Color,
    /** Around the artboard. */
    val stage: Color,
    val stageDot: Color,
    val backdrop: Color,
    val text1: Color,
    val text2: Color,
    val text3: Color,
    val line1: Color,
    val line2: Color,
    val lineControl: Color,
    val accent: Color,
    val accentStrong: Color,
    val accentLine: Color,
    val accentText: Color,
    val accentSoft: Color,
    val onAccent: Color,
    /** The one ink button of a screen (Add frame, Continue). */
    val primary: Color,
    val onPrimary: Color,
    val danger: Color,
    val success: Color,
    /** A frame card's held frames. */
    val hold: Color,
    val card: Color,
    val cardLine: Color,
    val tick: Color,
    val onionBefore: Color,
    val onionAfter: Color,
    val fx: Color,
    val camera: Color,
    val sound: Color,
    val draw: Color,
    /** The gesture label beside the fingers: the same in both themes. */
    val label: Color,
    val onLabel: Color,
    /** A hairline around raised things (the CSS shadows' first ring). */
    val ring: Color,
    /** The soft shadow under raised things. */
    val shadow: Color,
) {
    companion object {
        val Light = StykColors(
            dark = false,
            field = Color(0xFFECEFF4), surface = Color(0xFFFFFFFF), raised = Color(0xFFFFFFFF), sunken = Color(0xFFF3F4F8),
            well = Color(0xFFECEEF3), hover = Color(0xFFF1F3F7), pressed = Color(0xFFE2E5EC), selected = Color(0xFFEAF5FF),
            stage = Color(0xFFF5F6F9), stageDot = Color(0x1F0C0D12), backdrop = Color(0x520C0D12),
            text1 = Color(0xFF0C0D12), text2 = Color(0xFF525868), text3 = Color(0xFF676C7A),
            line1 = Color(0xFFECEEF3), line2 = Color(0xFFE2E5EC), lineControl = Color(0xFF80879A),
            accent = Color(0xFF0D99FF), accentStrong = Color(0xFF006DD1), accentLine = Color(0xFF0A8AE6), accentText = Color(0xFF006DD1),
            accentSoft = Color(0xFFEAF5FF), onAccent = Color(0xFFFFFFFF), primary = Color(0xFF0C0D12), onPrimary = Color(0xFFFFFFFF),
            danger = Color(0xFFB3261E), success = Color(0xFF097E56), hold = Color(0xFFC8CCD6), card = Color(0xFFFFFFFF),
            cardLine = Color(0xFFD9DCE5), tick = Color(0xFFB4BAC7), onionBefore = Color(0xFFE76B70), onionAfter = Color(0xFF549DE7),
            fx = Color(0xFFFF3D5E), camera = Color(0xFF006DD1), sound = Color(0xFF7C5CFF), draw = Color(0xFFFF6A2B),
            label = Color(0xDB10121A), onLabel = Color(0xFFFFFFFF), ring = Color(0x0F0C0D12), shadow = Color(0x2E0C0D12),
        )

        val Dark = StykColors(
            dark = true,
            field = Color(0xFF0A0B0F), surface = Color(0xFF15161C), raised = Color(0xFF1B1C23), sunken = Color(0xFF1E2029),
            well = Color(0xFF22242E), hover = Color(0xFF262833), pressed = Color(0xFF2A2E3A), selected = Color(0xFF132A3E),
            stage = Color(0xFF111217), stageDot = Color(0x0FFFFFFF), backdrop = Color(0x99040508),
            text1 = Color(0xFFECEEF3), text2 = Color(0xFFA9AEBB), text3 = Color(0xFF8F95A4),
            line1 = Color(0xFF22242E), line2 = Color(0xFF2A2E3A), lineControl = Color(0xFF737A8C),
            accent = Color(0xFF0D99FF), accentStrong = Color(0xFF0D99FF), accentLine = Color(0xFF0D99FF), accentText = Color(0xFF45B0FF),
            accentSoft = Color(0xFF132A3E), onAccent = Color(0xFF0C0D12), primary = Color(0xFFF5F6F9), onPrimary = Color(0xFF0C0D12),
            danger = Color(0xFFFF8A80), success = Color(0xFF3DDC9F), hold = Color(0xFF3A3F4F), card = Color(0xFF1E2029),
            cardLine = Color(0xFF2F3341), tick = Color(0xFF525868), onionBefore = Color(0xFFE76B70), onionAfter = Color(0xFF549DE7),
            fx = Color(0xFFFF3D5E), camera = Color(0xFF45B0FF), sound = Color(0xFFA898FF), draw = Color(0xFFFF6A2B),
            label = Color(0xDB10121A), onLabel = Color(0xFFFFFFFF), ring = Color(0x17FFFFFF), shadow = Color(0x99000000),
        )
    }
}

/** Corner radii (`--r-sm` … `--r-xl`) and the round ends of pills. */
object StykRadius {
    val sm: Dp = 10.dp
    val md: Dp = 14.dp
    val button: Dp = 16.dp
    val lg: Dp = 20.dp
    val chip: Dp = 16.dp
    val sheet: Dp = 26.dp
    val xl: Dp = 28.dp
}

/** Sizes every screen shares. A touch target is never smaller than [touch]. */
object StykSize {
    /** The smallest touch target (`--t`): 48 dp, on every control. */
    val touch: Dp = 48.dp
    val icon: Dp = 24.dp
    val iconSmall: Dp = 18.dp
    /** A bar button (`.bb`). */
    val barButtonWidth: Dp = 52.dp
    val playButton: Dp = 56.dp
    val primaryButtonWidth: Dp = 64.dp
    val primaryButtonHeight: Dp = 52.dp
    /** The top bar upright: phone, tablet. */
    val topBarPhone: Dp = 56.dp
    val topBarTablet: Dp = 60.dp
    /** The bottom bar upright: phone, tablet. */
    val barPhone: Dp = 64.dp
    val barTablet: Dp = 72.dp
    /** The rails on a screen on its side: the phone's two, the tablet's tool rail. */
    val railPhone: Dp = 72.dp
    val railTablet: Dp = 84.dp
    /** The band above the artboard (messages) and the one below it (the selection's pill), upright. */
    val messageBand: Dp = 44.dp
    val pillBand: Dp = 76.dp
    /** A timeline row (the frames strip, a layer) upright and on its side, and the ruler over them. */
    val timelineRow: Dp = 52.dp
    val timelineRowCompact: Dp = 44.dp
    val timelineRuler: Dp = 40.dp
    val timelineRulerCompact: Dp = 32.dp
    /** The timeline's head column (the frame box, the layers' names): phone, tablet. */
    val timelineHead: Dp = 124.dp
    val timelineHeadTablet: Dp = 180.dp
    val valueChipHeight: Dp = 62.dp
}

/** Spacing steps. */
object StykSpace {
    val xs: Dp = 4.dp
    val sm: Dp = 8.dp
    val md: Dp = 12.dp
    val lg: Dp = 16.dp
    val xl: Dp = 24.dp
    /** The side gutter of a full screen (Home, Settings). */
    val gutter: Dp = 16.dp
}

/**
 * Motion (docs/ANDROID-INTERFACE.md, "Speed and feel"): everything that is not steered by a finger may animate, briefly and
 * with a purpose; what a finger steers (a drag, a scrub, the stage's pan) follows it in the same frame, never animated.
 */
object StykMotion {
    /** A press's feedback, a toggle's state (`0.12s`). */
    const val QUICK = 120

    /** A label or a message appearing (`0.16s`). */
    const val SHORT = 160

    /** A sheet, a menu, a screen (`0.2s`). */
    const val STANDARD = 200

    /** Leaving is quicker than arriving (`.sheet.out`). */
    const val EXIT = 140

    /** The mockup's sheet curve, `cubic-bezier(0.2, 0.8, 0.2, 1)`. */
    val emphasized: Easing = CubicBezierEasing(0.2f, 0.8f, 0.2f, 1f)

    /** Material's standard curve, for small state changes. */
    val standard: Easing = CubicBezierEasing(0.2f, 0f, 0f, 1f)
}
