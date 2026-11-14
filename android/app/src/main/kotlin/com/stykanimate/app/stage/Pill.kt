package com.stykanimate.app.stage

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.QuickTool
import com.stykanimate.app.design.SelectionPill
import com.stykanimate.app.design.StykMotion
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay

/** The quick tools beside a figure's name until the person chooses theirs (the mockup's default four, less one for room). */
private val FIGURE_TOOLS = listOf(QuickTool("toggle-motion-paths"), QuickTool("duplicate"), QuickTool("delete"))

/** What the selection's ⋯ offers: commands of the registry, enabled or not by the core for this selection. */
private val FIGURE_MENU = listOf(
    MenuItem.Command("copy"), MenuItem.Command("paste"), MenuItem.Command("duplicate"), MenuItem.Separator,
    MenuItem.Command("mirror"), MenuItem.Command("reset-pose"), MenuItem.Command("layer-front"), MenuItem.Command("layer-back"), MenuItem.Separator,
    MenuItem.Command("delete"),
)

/**
 * The selection's pill: its name (tap: its properties), its quick tools and ⋯ (the selection's menu). Shown while something
 * is selected; hidden while a finger is on the stage would be the stage task's (the mockup's `body.touching`).
 */
@Composable
fun Pill(vertical: Boolean = false) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val selection = core.selection.value
    val selected = selection.figures > 0 || selection.joint >= 0
    var anchor by remember { mutableStateOf(Offset.Zero) }
    AnimatedVisibility(
        selected,
        enter = fadeIn(tween(StykMotion.SHORT)) + scaleIn(tween(StykMotion.SHORT), 0.96f),
        exit = fadeOut(tween(StykMotion.EXIT)) + scaleOut(tween(StykMotion.EXIT), 0.96f),
    ) {
        SelectionPill(
            name = selection.name.ifEmpty { selection.kindLabel },
            onName = { overlays.show(Overlay.Sheet("panels", "properties")) },
            tools = FIGURE_TOOLS,
            onMore = { overlays.show(Overlay.Menu("selection", anchor, FIGURE_MENU, selection.name)) },
            dot = StykTheme.colors.accent,
            vertical = vertical,
            moreLabel = text("native.phone.more"),
            modifier = Modifier.onGloballyPositioned { anchor = it.boundsInRoot().topCenter },
        )
    }
}
