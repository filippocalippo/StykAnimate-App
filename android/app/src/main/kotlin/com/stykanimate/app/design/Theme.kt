package com.stykanimate.app.design

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import com.stykanimate.app.R

@OptIn(ExperimentalTextApi::class)
private fun variable(resource: Int, weight: Int) = Font(resource, FontWeight(weight), variationSettings = FontVariation.Settings(FontVariation.weight(weight)))

/** Inter, the interface's text (`--font-ui`). Variable: each weight is the same file at another `wght`. */
val Inter = FontFamily(listOf(400, 500, 600, 650, 700).map { variable(R.font.inter, it) })

/** Inter Tight, for titles and buttons (`--font-display`). */
val InterTight = FontFamily(listOf(500, 600, 650, 700, 760).map { variable(R.font.inter_tight, it) })

private fun style(family: FontFamily, weight: Int, size: Float, height: TextUnit = 1.35.em, spacing: TextUnit = TextUnit.Unspecified) = TextStyle(
    fontFamily = family,
    fontWeight = FontWeight(weight),
    fontSize = size.sp,
    lineHeight = height,
    letterSpacing = spacing,
    lineHeightStyle = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None),
)

/** The type scale, from the mockup's `app.css`: every text of the interface uses one of these. */
object StykType {
    /** A screen's title (Home's brand, a full screen's heading). */
    val screenTitle = style(InterTight, 700, 19f, spacing = (-0.015).em)

    /** A sheet's or a card's title. */
    val title = style(InterTight, 650, 17f, spacing = (-0.01).em)

    /** The frame box's "Frame 3". */
    val frameTitle = style(InterTight, 650, 17f, spacing = (-0.01).em)

    /** A button or a switch's words (`.wsb`, `.pill-btn`). */
    val button = style(InterTight, 650, 14f)

    /** The selection's name in its pill. */
    val pillName = style(InterTight, 650, 15f)

    /** Body text, menu items, rows. */
    val body = style(Inter, 500, 15f)

    /** A layer's name, a row's head. */
    val row = style(Inter, 600, 13.5f)

    /** Secondary lines: "of 8 · 2 f", a caption. */
    val caption = style(Inter, 500, 12.5f)

    /** A value chip's label (`.vl`) and its value (`.vv`). */
    val chipLabel = style(Inter, 500, 12f)
    val chipValue = style(Inter, 500, 18f)

    /** The gesture label beside the fingers (`.hud`). */
    val label = style(Inter, 650, 14f)

    /** A message in the band (`.toast`). */
    val message = style(Inter, 500, 13.5f)

    /** A frame card's number, the ruler's numbers. */
    val number = style(Inter, 600, 12f)

    /** The number pad's value. */
    val padValue = style(InterTight, 700, 30f, spacing = (-0.02).em)
}

private val LocalStykColors = staticCompositionLocalOf { StykColors.Light }

/** The app's theme: its colours (light or dark), Inter, and Material's machinery under them for what it does well. */
object StykTheme {
    val colors: StykColors
        @Composable @ReadOnlyComposable get() = LocalStykColors.current
}

/**
 * Wraps a screen in the app's theme. [dark] follows the system unless the person chose (Settings › Theme). Material 3's
 * colour scheme is set from the same tokens, so the few Material components the interface uses (sheets, text fields,
 * ripple) match; nothing else of Material's look is used.
 */
@Composable
fun StykTheme(dark: Boolean = isSystemInDarkTheme(), dim: Boolean = false, content: @Composable () -> Unit) {
    val colors = androidx.compose.runtime.remember(dark, dim) {
        val base = if (dark) StykColors.Dark else StykColors.Light
        // Dim only the chrome, never the animation, stage colours, export or the device's brightness setting.
        if (dark && dim) base.copy(
            surface = androidx.compose.ui.graphics.lerp(base.surface, base.field, 0.45f),
            raised = androidx.compose.ui.graphics.lerp(base.raised, base.field, 0.32f),
            primary = androidx.compose.ui.graphics.lerp(base.primary, base.field, 0.18f),
            text1 = androidx.compose.ui.graphics.lerp(base.text1, base.field, 0.13f),
        ) else base
    }
    val scheme = if (dark) {
        darkColorScheme(
            primary = colors.accent, onPrimary = colors.onAccent, background = colors.field, onBackground = colors.text1,
            surface = colors.raised, onSurface = colors.text1, surfaceVariant = colors.sunken, onSurfaceVariant = colors.text2,
            outline = colors.lineControl, outlineVariant = colors.line2, error = colors.danger, scrim = colors.backdrop,
            surfaceContainer = colors.raised, surfaceContainerLow = colors.surface, surfaceContainerHigh = colors.raised,
        )
    } else {
        lightColorScheme(
            primary = colors.accentStrong, onPrimary = colors.onAccent, background = colors.field, onBackground = colors.text1,
            surface = colors.raised, onSurface = colors.text1, surfaceVariant = colors.sunken, onSurfaceVariant = colors.text2,
            outline = colors.lineControl, outlineVariant = colors.line2, error = colors.danger, scrim = colors.backdrop,
            surfaceContainer = colors.raised, surfaceContainerLow = colors.surface, surfaceContainerHigh = colors.raised,
        )
    }
    CompositionLocalProvider(LocalStykColors provides colors) {
        MaterialTheme(colorScheme = scheme, typography = MaterialTheme.typography.copy(bodyLarge = StykType.body, bodyMedium = StykType.body, labelLarge = StykType.button), content = content)
    }
}
