package com.stykanimate.app.design

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp

/** A quick value the pad offers above its keys (a preset step, "Reset"). */
data class PadPreset(val label: String, val value: Double)

/**
 * The number pad (`.keypad`): a value typed digit by digit, for a chip tapped. It parses what was typed into a number and
 * nothing more; [onDone] hands it to the chip's owner, which sends it to the core (a `ValueEdit.Commit`). [okLabel] and
 * the key labels come from the catalogue through the caller.
 */
@Composable
fun NumberPad(label: String, initial: String, onDone: (Double) -> Unit, okLabel: String, modifier: Modifier = Modifier, unit: String = "", presets: List<PadPreset> = emptyList(), allowNegative: Boolean = true) {
    val colors = StykTheme.colors
    var typed by rememberSaveable { mutableStateOf("") }
    val shown = typed.ifEmpty { initial }
    fun key(k: String) {
        typed = when (k) {
            "⌫" -> typed.dropLast(1)
            "±" -> if (typed.startsWith("-")) typed.drop(1) else "-$typed"
            "." -> if ('.' in typed) typed else typed.ifEmpty { "0" } + "."
            else -> if (typed.length < 12) typed + k else typed
        }
    }
    Column(modifier, verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(label, style = StykType.caption, color = colors.text3, modifier = Modifier.weight(1f))
            Text(shown + unit, style = StykType.padValue, color = colors.text1)
        }
        if (presets.isNotEmpty()) {
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (preset in presets) WordButton(preset.label, { onDone(preset.value) })
            }
        }
        val rows = listOf(listOf("7", "8", "9", "⌫"), listOf("4", "5", "6", if (allowNegative) "±" else ""), listOf("1", "2", "3", "."), listOf("0", "OK"))
        for (row in rows) {
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (k in row) {
                    val ok = k == "OK"
                    val fn = k == "⌫" || k == "±" || k == "."
                    Box(
                        Modifier
                            .weight(if (ok) 3f else 1f)
                            .height(52.dp)
                            .clip(RoundedCornerShape(16.dp))
                            .background(if (ok) colors.primary else if (fn) colors.well else colors.sunken)
                            .then(if (k.isEmpty()) Modifier else Modifier.press({ if (ok) shown.toDoubleOrNull()?.let(onDone) else key(k) }, null, true, if (ok) okLabel else k)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(if (ok) okLabel else k, style = if (ok) StykType.button else StykType.chipValue.copy(fontSize = StykType.chipValue.fontSize * 1.2f), color = if (ok) colors.onPrimary else if (fn) colors.text2 else colors.text1)
                    }
                }
            }
        }
    }
}
