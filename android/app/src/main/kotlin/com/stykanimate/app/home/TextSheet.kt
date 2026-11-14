package com.stykanimate.app.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.Segmented
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.SwitchRow
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout

/** The overlay key of the text sheet. */
const val TEXT = "text"

/**
 * What the text sheet asks the core to make: the core's text options (`styk_core::text::TextOptions`) as a person sets
 * them on a phone. Colours are sRGB channels 0 to 1, as the options hold them.
 */
@Immutable
data class TextRequest(val text: String, val size: Double, val bold: Boolean, val italic: Boolean, val alignment: String, val color: List<Double>)

/**
 * Sends a text to make to the core. **Not wired yet:** the core's Add text (`add-text`) has no owner and no message for its
 * options; feature agent F7 builds the text model (block 17, commits titled `Text model:`). Until then this runs the
 * registry's `add-text`, which answers with the core's own reason, and the sheet shows that reason beside its button.
 */
fun sendText(core: CoreConnection, request: TextRequest) {
    if (request.text.isNotBlank()) core.run("add-text")
}

/** The colours offered at once (the colour picker is the panels' own): the mockup's ink, the accents, white. */
private val INKS = listOf(0xFF2B2D36, 0xFF0D99FF, 0xFFFF6A2B, 0xFF12C98A, 0xFF7C5CFF, 0xFFE5484D, 0xFFF5B60B, 0xFFFFFFFF)

/**
 * The text sheet (`Screens.text`): the words, their size, bold and italic, the alignment and a colour, and Add text. The
 * phone's fonts arrive with the core's text model (the font service lists them); until then the app's own font is used.
 */
@Composable
fun TextHost() {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val haptics = LocalHaptics.current
    val add by rememberCommand("add-text")
    var words by rememberSaveable { mutableStateOf("") }
    var size by rememberSaveable { mutableStateOf("48") }
    var bold by rememberSaveable { mutableStateOf(false) }
    var italic by rememberSaveable { mutableStateOf(false) }
    var alignment by rememberSaveable { mutableStateOf("center") }
    var ink by rememberSaveable { mutableIntStateOf(0) }
    val close = { overlays.dismiss(TEXT) }
    StykSheet(overlays.isOpen(TEXT), text("app.text").trimEnd('…', '.'), close, placement = layout.sheetPlacement, veil = true) {
        Column(verticalArrangement = Arrangement.spacedBy(14.dp), modifier = Modifier.padding(top = 4.dp)) {
            TextEntry(words, { words = it }, text("native.text.words"), placeholder = text("native.text.placeholder"), icon = "text", singleLine = false, imeAction = ImeAction.Default, focus = true)
            Segmented(text("native.text.size"), listOf("24" to text("native.text.small"), "48" to text("native.text.medium"), "96" to text("native.text.large"), "160" to text("native.text.huge")), size, { size = it })
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SwitchRow(text("native.text.bold"), bold, { bold = it }, Modifier.weight(1f))
                SwitchRow(text("native.text.italic"), italic, { italic = it }, Modifier.weight(1f))
            }
            Segmented(text("native.text.alignment"), listOf("left" to text("native.text.left"), "center" to text("native.text.center"), "right" to text("native.text.right")), alignment, { alignment = it })
            Text(text("native.text.colour"), style = StykType.chipLabel, color = StykTheme.colors.text3)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                INKS.forEachIndexed { index, argb ->
                    val chosen = index == ink
                    Box(
                        Modifier
                            .size(36.dp)
                            .clip(CircleShape)
                            .background(Color(argb))
                            .border(if (chosen) 3.dp else 1.dp, if (chosen) StykTheme.colors.accentLine else StykTheme.colors.line2, CircleShape)
                            .press({ haptics.tick(); ink = index }, null, true, "#%06X".format(argb and 0xFFFFFF), Role.RadioButton)
                            .semantics { selected = chosen },
                    )
                }
            }
            if (!add.enabled) Text(reasonWords(add.reason), style = StykType.caption, color = StykTheme.colors.text3)
            WordButton(text("native.text.add"), onClick = {
                val argb = INKS[ink]
                val channels = listOf((argb shr 16) and 0xFF, (argb shr 8) and 0xFF, argb and 0xFF).map { it / 255.0 }
                sendText(core, TextRequest(words, size.toDouble(), bold, italic, alignment, channels))
                if (add.enabled) close()
            }, modifier = Modifier.fillMaxWidth(), icon = "plus", ink = true, enabled = words.isNotBlank())
        }
    }
}
