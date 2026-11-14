package com.stykanimate.app.tools

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.design.CommandMenuList

/** The overlay key of All tools. */
const val ALL_TOOLS = "all-tools"

/** ≡: All tools (hold it for the project's things, the All tools task's). */
@Composable
fun AllToolsButton() {
    val overlays = LocalOverlays.current
    // ≡ on a phone, the grid of tiles on a tablet (the mockup's two glyphs for the same page).
    IconButton(if (LocalWindowLayout.current.tablet) "tiles" else "list", text("native.phone.allTools"), onClick = { overlays.show(Overlay.Sheet(ALL_TOOLS)) })
}

/**
 * All tools: every command of the registry that is not hidden in this workspace, grouped by its category, each line running
 * it. The searchable page with its Stick Nodes groups and tiles is the All tools task's; this lists what the core offers.
 */
@Composable
fun AllToolsHost() {
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val core = LocalCore.current
    val registry = core.registry.value
    val groups = remember(registry) { registry.commands.filter { !it.hidden }.groupBy { it.category } }
    StykSheet(overlays.isOpen(ALL_TOOLS), text("native.phone.allTools"), { overlays.dismiss(ALL_TOOLS) }, placement = layout.sheetPlacement) {
        for ((category, commands) in groups) {
            Text(category, style = StykType.caption, color = StykTheme.colors.text3, modifier = Modifier.padding(top = 14.dp, bottom = 4.dp))
            Column(verticalArrangement = Arrangement.spacedBy(0.dp)) {
                CommandMenuList(commands.map { MenuItem.Command(it.id) }) { overlays.dismiss(ALL_TOOLS) }
            }
        }
    }
}
