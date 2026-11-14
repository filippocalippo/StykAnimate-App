package com.stykanimate.app.panels

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.PanelSheet
import com.stykanimate.app.design.PanelTab
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay

/** The overlay key of the panel sheet; its argument is the tab. */
const val PANELS = "panels"

/** The panels' tabs, in the mockup's order. */
@Composable
fun panelTabs(): List<PanelTab> = listOf(
    PanelTab("properties", "inspector", text("properties.title")),
    PanelTab("effects", "fx", text("native.phone.effects")),
    PanelTab("layers", "layers", text("layers.title")),
    PanelTab("camera", "camera", text("layers.camera")),
    PanelTab("library", "library", text("native.phone.library")),
)

/** The top bar's Panels button: opens the panel sheet at the tab last shown (Properties at first). */
@Composable
fun PanelsButton() {
    val overlays = LocalOverlays.current
    IconButton("panel-right", text("native.phone.panels"), onClick = {
        if (overlays.isOpen(PANELS)) overlays.dismiss(PANELS) else overlays.show(Overlay.Sheet(PANELS, "properties"))
    }, checked = overlays.isOpen(PANELS))
}

/**
 * The panel sheet when it is open: tabs for Properties, Effects, Layers, Camera and Library; at the bottom upright, beside
 * the stage elsewhere. Each tab's body is its area's (the Panels task): Properties shows the selection's sections' titles
 * from the facts until then.
 */
@Composable
fun PanelsHost() {
    val overlays = LocalOverlays.current
    val layout = LocalWindowLayout.current
    val core = LocalCore.current
    val sheet = overlays.open.lastOrNull { it.key == PANELS } as Overlay.Sheet?
    PanelSheet(
        visible = sheet != null,
        title = core.selection.value.name.ifEmpty { text("native.phone.panels") },
        tabs = panelTabs(),
        selected = sheet?.argument ?: "properties",
        onSelect = { tab -> overlays.show(Overlay.Sheet(PANELS, tab)) },
        onDismiss = { overlays.dismiss(PANELS) },
        placement = layout.sheetPlacement,
    ) { tab ->
        if (tab == "properties") {
            for (section in core.selection.value.sections) {
                Text(section.title.ifEmpty { core.selection.value.kindLabel }, style = StykType.caption, color = StykTheme.colors.text3, modifier = Modifier.padding(top = 12.dp, bottom = 6.dp))
                for (row in section.rows) Text("${row.label}  ${row.text}", style = StykType.body, color = StykTheme.colors.text1, modifier = Modifier.padding(vertical = 4.dp))
            }
        }
    }
}
