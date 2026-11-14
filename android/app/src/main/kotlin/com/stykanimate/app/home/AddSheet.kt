package com.stykanimate.app.home

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay

/** The overlay key of the + sheet. */
const val ADD = "add"

/**
 * What a tile of the + sheet does: a registry command (its words, glyph, enabled state and why not are the core's), a sheet
 * of another area by its overlay key and argument (the Library, the Layers, the Effects and the Camera tabs of the panels),
 * Home's text sheet, or nothing yet with the reason said.
 */
sealed interface AddTile {
    data class Command(val id: String, val labelKey: String = "") : AddTile

    data class Sheet(val key: String, val argument: String, val icon: String, val labelKey: String) : AddTile

    data class Missing(val icon: String, val labelKey: String, val reasonKey: String) : AddTile
}

/**
 * The + sheet's groups (the mockup's Add sheet), from the core's Add menu (`menus::add`: a figure, text, a picture, figures
 * from a file, movieclips, the rig examples) and the places other areas own (the library, layers, effects, the camera's
 * moves). Sound has no command a phone can run yet (feature agent F3's), and a voice is not recorded on this device yet.
 */
private val GROUPS: List<Pair<String, List<AddTile>>> = listOf(
    "native.add.onStage" to listOf(
        AddTile.Command("add-figure"),
        AddTile.Sheet("panels", "library", "library", "native.phone.library"),
        AddTile.Sheet(TEXT, "", "text", "app.text"),
        AddTile.Command("import-sprite"),
    ),
    "native.add.layers" to listOf(
        AddTile.Sheet("panels", "layers", "layers", "layers.title"),
        AddTile.Command("movieclip-new"),
        AddTile.Command("movieclip-create"),
        AddTile.Command("movieclip-range"),
    ),
    "native.add.timeSound" to listOf(
        AddTile.Missing("music", "native.add.sound", "native.notYet"),
        AddTile.Missing("message", "native.add.voice", "native.add.notOnDevice"),
        AddTile.Sheet("panels", "effects", "fx", "native.phone.effects"),
        AddTile.Sheet("panels", "camera", "camera", "layers.camera"),
    ),
    "native.add.fromFile" to listOf(
        AddTile.Command("import"),
        AddTile.Command("open"),
        AddTile.Command("rig-examples"),
    ),
)

/** **+** in the top bar and the app rail: a tap opens the + sheet; held, it offers the quickest adds where it is. */
@Composable
fun AddButton(words: Boolean = false) {
    val overlays = LocalOverlays.current
    val label = text("native.phone.add")
    var anchor by remember { mutableStateOf(Offset.Zero) }
    val quick = {
        overlays.show(Overlay.Menu("add-quick", anchor, listOf(MenuItem.Command("add-figure"), MenuItem.Command("import-sprite"), MenuItem.Command("import")), label))
    }
    Box(Modifier.onGloballyPositioned { anchor = it.boundsInRoot().center }) {
        if (words) WordButton(label, onClick = { overlays.show(Overlay.Sheet(ADD)) }, icon = "plus")
        else IconButton("plus", label, onClick = { overlays.show(Overlay.Sheet(ADD)) }, onLongClick = quick)
    }
}

/** The + sheet: its groups of tiles, each doing its thing at once (the sheet closes) or saying why it cannot. */
@Composable
fun AddHost() {
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    StykSheet(overlays.isOpen(ADD), text("native.phone.add"), { overlays.dismiss(ADD) }, placement = layout.sheetPlacement) {
        AddBody { overlays.dismiss(ADD) }
    }
    TextHost()
}

/** The groups of the + sheet; [done] closes it after a tile did its thing. */
@Composable
fun AddBody(done: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((title, tiles) in GROUPS) {
            Text(text(title), style = StykType.caption, color = StykTheme.colors.text3, modifier = Modifier.padding(start = 2.dp, top = 10.dp, bottom = 4.dp))
            for (row in tiles.chunked(if (LocalWindowLayout.current.tablet) 4 else 2)) {
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    for (tile in row) Tile(tile, Modifier.weight(1f), done)
                    repeat((if (LocalWindowLayout.current.tablet) 4 else 2) - row.size) { Box(Modifier.weight(1f)) }
                }
            }
        }
    }
}

@Composable
private fun Tile(tile: AddTile, modifier: Modifier, done: () -> Unit) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val haptics = LocalHaptics.current
    when (tile) {
        is AddTile.Command -> {
            val state by rememberCommand(tile.id)
            TileLook(state.icon.ifEmpty { "plus" }, state.label.ifEmpty { tile.id }, if (state.enabled) "" else reasonWords(state.reason), state.enabled, modifier) {
                haptics.tick()
                done()
                core.run(tile.id)
            }
        }
        is AddTile.Sheet -> TileLook(tile.icon, text(tile.labelKey), "", true, modifier) {
            haptics.tick()
            done()
            overlays.show(Overlay.Sheet(tile.key, tile.argument))
        }
        is AddTile.Missing -> TileLook(tile.icon, text(tile.labelKey), text(tile.reasonKey), false, modifier) {}
    }
}

/** Why a command cannot run now, in words: its `reason` code (not in this version yet, another workspace, the selection). */
@Composable
internal fun reasonWords(reason: Int): String = when (reason) {
    1 -> text("native.notYet")
    2 -> text("native.reason.workspace")
    3 -> text("native.reason.selection")
    else -> ""
}

/** A tile (`.tile`): its glyph, its words, and why it cannot when it cannot (said, and dimmed). */
@Composable
private fun TileLook(icon: String, label: String, reason: String, enabled: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val colors = StykTheme.colors
    Column(
        modifier
            .heightIn(min = 96.dp)
            .clip(RoundedCornerShape(StykRadius.lg))
            .background(colors.surface)
            .press(onClick, null, enabled, label)
            .semantics { if (reason.isNotEmpty()) stateDescription = reason }
            .padding(horizontal = 8.dp, vertical = 12.dp)
            .alpha(if (enabled) 1f else 0.45f),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
    ) {
        Box(Modifier.size(40.dp).clip(RoundedCornerShape(StykRadius.md)).background(colors.well), contentAlignment = Alignment.Center) {
            StykIcon(icon, tint = colors.text1, size = 22.dp)
        }
        Text(label, style = StykType.button, color = colors.text1, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
        if (reason.isNotEmpty()) Text(reason, style = StykType.caption, color = colors.text3, maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}
