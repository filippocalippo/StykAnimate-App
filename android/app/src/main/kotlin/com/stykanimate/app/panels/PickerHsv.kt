package com.stykanimate.app.panels

import kotlin.math.abs
import kotlin.math.roundToInt

/** Hue is a closed slider: its two red endpoints are visually distinct positions. Black and
 * achromatic colours retain the user's last hue instead of resetting the next drag to red. */
internal data class PickerHsv(val hue: Float, val saturation: Float, val brightness: Float) {
    fun rgb(): Int {
        val sector = hue.coerceIn(0f, 360f) / 60f
        val v = brightness.coerceIn(0f, 1f)
        val c = v * saturation.coerceIn(0f, 1f)
        val x = c * (1f - abs(sector % 2f - 1f))
        val floor = v - c
        fun byte(channel: Float) = ((channel + floor) * 255f).roundToInt().coerceIn(0, 255)
        fun bytes(r: Float, g: Float, b: Float) = (byte(r) shl 16) or (byte(g) shl 8) or byte(b)
        return when (sector.toInt()) {
            1 -> bytes(x, c, 0f)
            2 -> bytes(0f, c, x)
            3 -> bytes(0f, x, c)
            4 -> bytes(x, 0f, c)
            5 -> bytes(c, 0f, x)
            else -> bytes(c, x, 0f)
        }
    }

    companion object {
        fun from(rgb: Int, hint: PickerHsv? = null): PickerHsv {
            val r = (rgb ushr 16 and 255).toFloat()
            val g = (rgb ushr 8 and 255).toFloat()
            val b = (rgb and 255).toFloat()
            val v = maxOf(r, g, b)
            val delta = v - minOf(r, g, b)
            val hue = when {
                delta == 0f -> hint?.hue ?: 0f
                v == r -> ((g - b) * 60f / delta + 360f) % 360f
                v == g -> (b - r) * 60f / delta + 120f
                else -> (r - g) * 60f / delta + 240f
            }
            return PickerHsv(
                if (hue == 0f && hint?.hue == 360f) 360f else hue,
                if (v == 0f) hint?.saturation ?: 0f else delta / v, v / 255f,
            )
        }
    }
}
