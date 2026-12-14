package com.stykanimate.app.stage

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.QuickTool
import com.stykanimate.app.design.SelectionPill
import com.stykanimate.app.design.StykMotion
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.draw.WorkspacePill
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.Preferences

private data class Target(val name: String, val multiple: Boolean, val joint: Boolean, val present: Boolean)

/** A selection opens Properties by name and exposes the user's first few tools. Overflow always remains reachable. */
@Composable
fun Pill(vertical: Boolean = false) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val workspace by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.stage.value.workspace } }
    if (workspace != 0) {
        WorkspacePill(vertical)
        return
    }
    val target by remember(core) {
        derivedStateOf(structuralEqualityPolicy()) {
            val selection = core.selection.value
            Target(selection.name.ifEmpty { selection.kindLabel }, selection.figures > 1, selection.joint >= 0,
                selection.figures > 0 || (selection.joint >= 0 && selection.kind.isNotEmpty()))
        }
    }
    val playing by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.playhead.value.playing } }
    var anchor by remember { mutableStateOf(Offset.Zero) }
    AnimatedVisibility(
        target.present && !playing,
        enter = fadeIn(tween(StykMotion.SHORT)) + scaleIn(tween(StykMotion.SHORT), 0.96f),
        exit = fadeOut(tween(StykMotion.EXIT)) + scaleOut(tween(StykMotion.EXIT), 0.96f),
    ) {
        val setting = when {
            target.multiple -> Preferences.QUICK_SEVERAL
            target.joint -> Preferences.QUICK_JOINT
            else -> Preferences.QUICK_FIGURE
        }
        val quick by remember(core, setting) {
            derivedStateOf(structuralEqualityPolicy()) {
                setting.of(core.settings.value).filter { id -> core.command(id).let { !it.hidden && it.label.isNotBlank() } }
            }
        }
        BoxWithConstraints(Modifier.padding(horizontal = if (vertical) 0.dp else 8.dp)) {
            val size = androidx.compose.ui.platform.LocalDensity.current.fontScale
            val nameBudget = 154f + 112f * (size - 1f).coerceIn(0f, .8f)
            val capacity = if (vertical) ((maxHeight.value - 104f) / 48f).toInt() else ((maxWidth.value - nameBudget) / 50f).toInt()
            val shown = quick.take(capacity.coerceIn(0, 4))
            val more = {
                val commands = quick.drop(shown.size) + listOf("copy", "paste", "duplicate", "mirror", "reset-pose", "layer-front", "layer-back", "delete")
                val items = commands.distinct().filter { id -> core.command(id).let { !it.hidden && it.label.isNotBlank() } }
                    .map { MenuItem.Command(it) }
                if (items.isNotEmpty()) overlays.show(Overlay.Menu("selection", anchor, items, target.name))
                else overlays.show(Overlay.Sheet("panels", "properties"))
            }
            SelectionPill(
                name = target.name.ifBlank { text("overlays.palette.figure") },
                onName = { overlays.show(Overlay.Sheet("panels", "properties")) },
                tools = shown.map(::QuickTool), onMore = more, onLongPress = more,
                dot = StykTheme.colors.accent, vertical = vertical, moreLabel = text("native.phone.more"),
                modifier = Modifier.onGloballyPositioned {
                    anchor = if (vertical) it.boundsInRoot().center else it.boundsInRoot().topCenter
                },
            )
        }
    }
}
