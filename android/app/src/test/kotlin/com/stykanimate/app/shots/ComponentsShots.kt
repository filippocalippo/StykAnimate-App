package com.stykanimate.app.shots

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.design.BarButton
import com.stykanimate.app.design.BarButtonStyle
import com.stykanimate.app.design.ColorEntry
import com.stykanimate.app.design.CommandMenu
import com.stykanimate.app.design.GestureLabel
import com.stykanimate.app.design.Hint
import com.stykanimate.app.design.HintSide
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.MessageBand
import com.stykanimate.app.design.MessageTone
import com.stykanimate.app.design.NumberPad
import com.stykanimate.app.design.PadPreset
import com.stykanimate.app.design.PanelSheet
import com.stykanimate.app.design.PanelTab
import com.stykanimate.app.design.QuickTool
import com.stykanimate.app.design.SelectionPill
import com.stykanimate.app.design.SheetPlacement
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.ValueChip
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.Workspace
import com.stykanimate.app.design.WorkspaceSwitch
import com.stykanimate.app.testing.ShotSize
import com.stykanimate.app.testing.TestCore
import com.stykanimate.app.testing.shoot
import com.stykanimate.app.testing.shots
import org.junit.AfterClass
import org.junit.BeforeClass
import org.junit.Rule
import org.junit.Test

/**
 * The design system's components as each area task will use them (docs/ANDROID-INTERFACE.md, "Components"), at a phone,
 * light and dark: the controls, the long-press menu built from the real registry, a sheet, the panel sheet and the number
 * pad. The texts here are a gallery's, not the app's (the app reads every text from the catalogue).
 */
class ComponentsShots {
    @get:Rule
    val paparazzi = shots()

    companion object {
        private var core: CoreConnection? = null

        @BeforeClass
        @JvmStatic
        fun startCore() {
            TestCore.assumeBuilt()
            core = TestCore.start()
            core!!.testing.await { it.registry.commands.isNotEmpty() }
        }

        @AfterClass
        @JvmStatic
        fun closeCore() {
            core?.close()
        }
    }

    private fun gallery(name: String, content: @Composable () -> Unit) {
        for (dark in listOf(false, true)) {
            paparazzi.shoot(name, ShotSize.PHONE, dark, null) {
                CompositionLocalProvider(LocalCore provides core!!) {
                    Box(Modifier.fillMaxSize().background(StykTheme.colors.field)) { content() }
                }
            }
        }
    }

    @Composable
    private fun Caption(text: String) = Text(text, style = StykType.caption, color = StykTheme.colors.text3, modifier = Modifier.padding(top = 14.dp, bottom = 6.dp))

    @Test
    fun controls() = gallery("components-controls") {
        Column(Modifier.fillMaxSize().padding(16.dp)) {
            Caption("BarButton: plain, checked, play, primary")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                BarButton("undo", "Undo", {})
                BarButton("onion", "Onion skin", {}, checked = true)
                BarButton("play", "Play", {}, style = BarButtonStyle.PLAY)
                BarButton("plus", "Add frame", {}, style = BarButtonStyle.PRIMARY)
                BarButton("redo", "Redo", {}, enabled = false)
            }
            Caption("WorkspaceSwitch, WordButton")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                WorkspaceSwitch(listOf(Workspace("a", "Animate", "ws-animate"), Workspace("d", "Draw", "ws-draw"), Workspace("b", "Build", "ws-build")), "a", {}, compact = true)
                WordButton("Share", {}, icon = "export", ink = true)
            }
            Caption("SelectionPill")
            SelectionPill("Left hand", {}, listOf(QuickTool("toggle-motion-paths"), QuickTool("duplicate"), QuickTool("delete")), {}, dot = StykTheme.colors.accent, moreLabel = "More")
            Caption("ValueChip, ColorEntry")
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ValueChip("Angle", "-44°", -44.0, {}, {}, Modifier.weight(1f))
                ValueChip("Length", "112 px", 112.0, {}, {}, Modifier.weight(1f))
                ColorEntry("Colour", Color(0xFF0D99FF), "#0D99FF", {}, Modifier.weight(1f))
            }
            Caption("MessageBand, Hint, GestureLabel")
            MessageBand("Deleted frame 3", tone = MessageTone.INFORMATION, action = "Undo", onAction = {})
            Box(Modifier.fillMaxWidth().height(120.dp)) {
                Hint("Drag a red dot to pose", Offset(300f, 250f), HintSide.ABOVE)
                GestureLabel("Stretch 112%", Offset(820f, 300f))
            }
        }
    }

    @Test
    fun menu() = gallery("components-menu") {
        CommandMenu(
            visible = true,
            anchor = Offset(540f, 1300f),
            items = listOf(MenuItem.Command("copy", "hold, drag"), MenuItem.Command("paste"), MenuItem.Command("duplicate"), MenuItem.Separator, MenuItem.Command("toggle-onion"), MenuItem.Command("toggle-loop"), MenuItem.Separator, MenuItem.Command("delete")),
            onDismiss = {},
            title = "Frame 3",
        )
    }

    @Test
    fun sheets() = gallery("components-panel-sheet") {
        PanelSheet(
            visible = true,
            title = "Left hand",
            tabs = listOf(PanelTab("properties", "inspector", "Properties"), PanelTab("effects", "fx", "Effects"), PanelTab("layers", "layers", "Layers"), PanelTab("camera", "camera", "Camera"), PanelTab("library", "library", "Library")),
            selected = "properties",
            onSelect = {},
            onDismiss = {},
            placement = SheetPlacement.BOTTOM,
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                ValueChip("Angle", "-44°", -44.0, {}, {}, Modifier.weight(1f))
                ValueChip("Length", "112 px", 112.0, {}, {}, Modifier.weight(1f))
            }
        }
    }

    @Test
    fun numberPad() = gallery("components-number-pad") {
        StykSheet(visible = true, title = "Angle", onDismiss = {}) {
            NumberPad("Angle", "-44", {}, okLabel = "Done", unit = "°", presets = listOf(PadPreset("0°", 0.0), PadPreset("90°", 90.0), PadPreset("180°", 180.0)), modifier = Modifier.width(380.dp))
        }
    }
}
