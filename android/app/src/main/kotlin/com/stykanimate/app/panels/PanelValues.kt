package com.stykanimate.app.panels

import com.stykanimate.engine.generated.PropertyRow
import java.math.BigDecimal
import java.math.RoundingMode

/** Shared by keypad and scrubbing; NaN in a fact means no bound, never a document value. */
internal fun safeValue(value: Double, min: Double, max: Double, precision: Int): Double? {
    if (!value.isFinite() || min > max) return null
    val rounded = BigDecimal.valueOf(value).setScale(precision.coerceIn(0, 9), RoundingMode.HALF_UP).toDouble()
    return rounded.coerceIn(
        min.takeIf(Double::isFinite) ?: -Double.MAX_VALUE,
        max.takeIf(Double::isFinite) ?: Double.MAX_VALUE,
    )
}

internal fun decimal(value: Double): String =
    if (value.isFinite()) BigDecimal.valueOf(value).stripTrailingZeros().toPlainString() else ""

internal fun hex(rgb: Int): String = "#" + (rgb and 0xffffff).toString(16).padStart(6, '0').uppercase()

internal fun parseHex(value: String): Int? {
    val digits = value.trim().removePrefix("#")
    if (digits.length !in listOf(3, 6) || digits.any { it.digitToIntOrNull(16) == null }) return null
    return (if (digits.length == 3) digits.map { "$it$it" }.joinToString("") else digits).toIntOrNull(16)
}

internal fun pageBefore(first: Int, size: Int) = (first - size).coerceAtLeast(0)
internal fun pageAfter(first: Int, size: Int, total: Int) = (first + size).takeIf { it < total } ?: first

/** Pair short numeric cells only under their original grid. The wire uses unfiltered indices including the grid marker. */
internal fun inspectorLines(rows: List<PropertyRow>, pair: Boolean): List<IntRange> {
    val result = ArrayList<IntRange>(rows.size)
    var gridDepth = -1
    var i = 0
    while (i < rows.size) {
        val row = rows[i]
        if (row.depth <= gridDepth) gridDepth = -1
        if (row.kind == 17) {
            gridDepth = row.depth
            i++
            continue
        }
        val next = rows.getOrNull(i + 1)
        val join = pair && gridDepth >= 0 && row.depth == gridDepth + 1 && row.kind == 1 && row.label.length <= 15 &&
            next != null && next.kind == 1 && next.depth == row.depth && next.label.length <= 15
        result += i..(if (join) i + 1 else i)
        i += if (join) 2 else 1
    }
    return result
}
