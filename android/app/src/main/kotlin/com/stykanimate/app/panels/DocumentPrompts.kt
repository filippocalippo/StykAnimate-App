package com.stykanimate.app.panels

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.*

@Composable
internal fun MovieclipPrompt(dialog: MovieclipDialog) {
    val core = LocalCore.current
    val close = { core.send { movieclipDialogCancel() }; Unit }
    EditorDialog(dialog.title, close) {
        var name by remember(dialog.mode) { mutableStateOf(dialog.name) }
        TextEntry(name, { next -> name = next; core.send { movieclipName(next) } }, text("movieclipUi.name"), maxLength = 120)
        if (dialog.mode == 2) {
            NumberControl(text("movieclipUi.fromFrame"), dialog.start.toDouble(), 1.0, dialog.frames.toDouble(), 0) {
                core.send { movieclipStart(it) }
            }
            NumberControl(text("movieclipUi.throughFrame"), dialog.end.toDouble(), 1.0, dialog.frames.toDouble(), 0) {
                core.send { movieclipEnd(it) }
            }
        }
        if (dialog.mode != 0) {
            Heading(text("movieclipUi.contents"))
            ChoiceStrip(listOf(text("movieclipUi.selectedFigures"), text("movieclipUi.allFigures")), dialog.contents,
                enabled = { it != 0 || dialog.selectedAvailable }) { index -> core.send { movieclipContents(index) } }
            SwitchRow(text("movieclipUi.replaceSelection"), dialog.replace, { on -> core.send { movieclipReplace(on) } })
        }
        Hint(dialog.error, error = true)
        WordButton(text("movieclipUi.create"), { core.send { movieclipCreate() } }, Modifier.fillMaxWidth(),
            ink = true, enabled = dialog.canCreate && name == dialog.name)
        WordButton(text("common.cancel"), close, Modifier.fillMaxWidth())
    }
}

@Composable
internal fun BackgroundPrompt(dialog: BackgroundDialog) {
    val core = LocalCore.current
    val close = { core.send { backgroundClose() }; Unit }
    EditorDialog(text("background.title"), close) {
        var query by remember { mutableStateOf(dialog.query) }
        TextEntry(query, { query = it; core.send { backgroundSearch(it) } }, text("backgroundDialog.searchBackgrounds"), icon = "search")
        var count by remember(query) { mutableIntStateOf(8) }
        dialog.choices.take(count).forEach { choice ->
            ActionRow(choice.name, icon = "image", checked = choice.chosen) { core.send { backgroundChoose(choice.id) } }
        }
        if (dialog.choices.size > count) WordButton(text("native.phone.more"), { count += 8 })
        if (dialog.canRename) EditorText(text("backgroundDialog.backgroundName"), dialog.name, limit = 160) { name ->
            core.send { backgroundName(name); backgroundRename() }
        }
        WordButton(text("backgroundDialog.useSelected"), { core.send { backgroundUse() } }, Modifier.fillMaxWidth(), ink = true)
        Heading(text("backgroundDialog.backgroundFill"))
        val first = dialog.stops.firstOrNull()?.color ?: 0xffffff
        val last = dialog.stops.lastOrNull()?.takeIf { dialog.stops.size >= 2 }?.color ?: 0x3399ee
        fun set(kind: Int = dialog.fill, start: Int = first, end: Int = last, angle: Double = dialog.angle) {
            core.send { backgroundPaint(kind, start, end, angle.takeIf { it.isFinite() } ?: 0.0) }
        }
        ChoiceStrip(listOf(text("background.solid"), text("background.linear"), text("background.radial")), dialog.fill - 2) { set(kind = it + 2) }
        if (dialog.fill in 2..4) key(dialog.chosen, dialog.fill) {
            ColorInput(text("backgroundDialog.color"), first) { set(start = it) }
            if (dialog.fill != 2) ColorInput(text("backgroundDialog.secondColor"), last) { set(end = it) }
            if (dialog.fill == 3) NumberControl(text("backgroundDialog.gradientAngle"), dialog.angle, precision = 0, unit = "°") { set(angle = it) }
        }
        Hint(dialog.error, error = true)
        WordButton(text("backgroundDialog.applyFill"), { core.send { backgroundApply() } }, Modifier.fillMaxWidth(), enabled = dialog.canApply)
    }
}
