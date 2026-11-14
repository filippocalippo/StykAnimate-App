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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.lifted
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.Home
import com.stykanimate.engine.generated.homeNew
import com.stykanimate.engine.generated.Recovery
import com.stykanimate.engine.generated.recoveryAnswer

/**
 * New animation (`.new-row`): one tile per canvas Start offers (Landscape, Vertical, Square: the startup animation on that
 * canvas, at once), and Open a file (the system's picker, through the core's `open`). A tile held says its size and offers
 * the same; Open held also offers importing figures into the project in front.
 */
@Composable
internal fun NewRow(home: Home) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val haptics = LocalHaptics.current
    val open = text("home.start.open")
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        for (canvas in home.canvases) {
            val size = text("home.start.size", "width" to canvas.width, "height" to canvas.height)
            val start = { haptics.tick(); core.send { homeNew(canvas.id) } }
            NewTile(canvas.label, size, Modifier.weight(1f), onTap = start, onHold = { at -> overlays.show(Overlay.Menu("home-menu", at, listOf(MenuItem.Action(canvas.label, "plus", start, gesture = size)), canvas.label)) }) {
                CanvasShape(canvas.width, canvas.height, Modifier.size(44.dp))
            }
        }
        NewTile(open, "", Modifier.weight(1f), onTap = { core.run("open") }, onHold = { at -> overlays.show(Overlay.Menu("home-menu", at, listOf(MenuItem.Command("open"), MenuItem.Command("import")), open)) }) {
            StykIcon("import", tint = StykTheme.colors.text2, size = 26.dp)
        }
    }
}

/** A tile of New animation (`.new-tile`): its picture and its words; [detail] is its size, said to a screen reader. */
@Composable
private fun NewTile(label: String, detail: String, modifier: Modifier, onTap: () -> Unit, onHold: (androidx.compose.ui.geometry.Offset) -> Unit, picture: @Composable () -> Unit) {
    val colors = StykTheme.colors
    Column(
        modifier
            .heightIn(min = 104.dp)
            .lifted(RoundedCornerShape(StykRadius.lg))
            .clip(RoundedCornerShape(StykRadius.lg))
            .background(colors.surface)
            .holdToMove(if (detail.isEmpty()) label else "$label, $detail", label, onTap = onTap, onHold = onHold)
            .padding(horizontal = 4.dp, vertical = 12.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterVertically),
    ) {
        Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) { picture() }
        Text(label, style = StykType.button.copy(fontWeight = FontWeight(600)), color = colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
    }
}

/**
 * Unsaved work an earlier run left (the app was closed or ended by the system before it saved): what the core's recovery
 * offers, as a card at the top of Home. One copy: Not now and Restore. Several: each with Restore and, when it may be
 * removed, Discard. Restoring opens it as an edited project.
 */
@Composable
internal fun RecoveryCard(recovery: Recovery) {
    val core = LocalCore.current
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    val busy = recovery.busy
    Column(
        Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 8.dp).lifted(RoundedCornerShape(StykRadius.xl)).clip(RoundedCornerShape(StykRadius.xl)).background(colors.surface).padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(50)).background(colors.accentSoft), contentAlignment = Alignment.Center) {
                StykIcon("clock", tint = colors.accentText, size = 22.dp)
            }
            Column(Modifier.weight(1f)) {
                Text(recovery.title, style = StykType.title, color = colors.text1)
                Text(recovery.text, style = StykType.body, color = colors.text2)
            }
        }
        if (recovery.copies.size > 1) {
            for (copy in recovery.copies) {
                Row(Modifier.fillMaxWidth().clip(RoundedCornerShape(StykRadius.md)).background(colors.sunken).padding(start = 14.dp, end = 4.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(copy.name, style = StykType.body, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(copy.time, style = StykType.caption, color = colors.text3)
                    }
                    if (copy.discardable) WordButton(text("appDialogs.discardCopy"), onClick = { haptics.tick(); core.send { recoveryAnswer(3, copy.slot) } }, enabled = !busy)
                    WordButton(text("app.restore"), onClick = { haptics.confirm(); core.send { recoveryAnswer(2, copy.slot) } }, icon = "check", enabled = !busy)
                }
            }
        }
        if (recovery.error.isNotEmpty()) Text(recovery.error, style = StykType.caption, color = colors.danger)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            WordButton(text("app.notNow"), onClick = { core.send { recoveryAnswer(0, "") } }, enabled = !busy)
            if (recovery.copies.size <= 1) WordButton(text("app.restore"), onClick = { haptics.confirm(); core.send { recoveryAnswer(1, "") } }, icon = "check", ink = true, enabled = !busy)
        }
    }
}
