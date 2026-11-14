package com.stykanimate.app.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.BarButton
import com.stykanimate.app.design.BarButtonStyle
import com.stykanimate.app.design.CommandBarButton
import com.stykanimate.app.design.CommandMenu
import com.stykanimate.app.design.Hint
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.WorkspaceSwitch
import com.stykanimate.app.export.ShareButton
import com.stykanimate.app.panels.PanelsButton
import com.stykanimate.app.panels.PanelsHost
import com.stykanimate.app.stage.StageArea
import com.stykanimate.app.stage.stagePreferredHeight
import com.stykanimate.app.timeline.FramesStrip
import com.stykanimate.app.tools.AllToolsButton
import com.stykanimate.app.tools.AllToolsHost

/**
 * The editor: the shell's arrangement for this window, with each area in its slot (docs/ANDROID-INTERFACE.md, "Layouts").
 * Areas read the facts they show; this file only places them.
 */
@Composable
fun Editor() {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val overlays = remember { Overlays() }
    val hints = remember { Hints() }
    val split = rememberSplit(layout)
    val canvas = core.stage.value
    EditorBack(overlays) { overlays.clear(); core.run("home") }
    CompositionLocalProvider(LocalOverlays provides overlays, LocalHints provides hints) {
        EditorShell(
            layout = layout,
            split = split,
            stagePreferred = { width -> stagePreferredHeight(width, canvas.canvasWidth, canvas.canvasHeight, layout) },
            // The stage is sized to the artboard; the timeline takes all the room it leaves (the layers' rows fill it).
            maxTimelineRows = 64,
            slots = EditorSlots(
                topBar = { TopBar() },
                appRail = { AppRail() },
                bar = { vertical -> ToolBar(vertical) },
                stage = { StageArea() },
                timeline = { height -> FramesStrip(split, height) },
                overlays = { OverlayLayer() },
            ),
        )
    }
}

/** The workspaces of the switch, labelled by the catalogue. Only Animate is wired: Draw and Build are their tasks'. */
@Composable
private fun workspaces() = listOf(
    com.stykanimate.app.design.Workspace("animate", text("overlays.mode.animate"), "ws-animate"),
    com.stykanimate.app.design.Workspace("draw", text("overlays.mode.draw"), "ws-draw"),
    com.stykanimate.app.design.Workspace("build", text("overlays.mode.rig"), "ws-build"),
)

/**
 * The top bar upright (`.top`): ≡ (All tools; hold it for the project), the workspace switch, Panels, + and Share. On a
 * tablet it has words, the project's name and the frame readout.
 */
@Composable
private fun TopBar() {
    val layout = LocalWindowLayout.current
    val colors = StykTheme.colors
    val core = LocalCore.current
    if (layout.phone) {
        Row(Modifier.fillMaxSize().padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            AllToolsButton()
            WorkspaceSwitch(workspaces(), "animate", onSelect = {}, compact = true, modifier = Modifier.padding(start = 4.dp))
            Spacer(Modifier.weight(1f))
            PanelsButton()
            AddButton()
            ShareButton()
        }
    } else if (layout.upright) {
        // A tablet upright: the switch beside the project's name, the buttons as glyphs (no room for words).
        val project = core.documents.value.let { documents -> documents.projects.firstOrNull { it.id == documents.active } }
        Row(Modifier.fillMaxSize().padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            CommandIconBarButton("home")
            Text(project?.let { it.name.ifEmpty { it.title } }.orEmpty(), style = StykType.title, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 6.dp).weight(1f, fill = false))
            WorkspaceSwitch(workspaces(), "animate", onSelect = {}, modifier = Modifier.padding(start = 4.dp))
            Spacer(Modifier.weight(1f))
            AllToolsButton()
            PanelsButton()
            AddButton()
            ShareButton()
        }
    } else {
        val project = core.documents.value.let { documents -> documents.projects.firstOrNull { it.id == documents.active } }
        val title = project?.let { it.name.ifEmpty { it.title } }.orEmpty()
        val playhead = core.playhead.value
        Box(Modifier.fillMaxSize().padding(horizontal = 8.dp)) {
            Row(Modifier.align(Alignment.CenterStart), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
                CommandIconBarButton("home")
                Text(title, style = StykType.title, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(horizontal = 6.dp).width(220.dp))
                Text(
                    text("native.phone.frameReadout", "frame" to (playhead.tick.toInt() + 1), "total" to playhead.total, "fps" to playhead.fps.toInt()),
                    style = StykType.caption, color = colors.text3, maxLines = 1,
                )
            }
            WorkspaceSwitch(workspaces(), "animate", onSelect = {}, modifier = Modifier.align(Alignment.Center))
            Row(Modifier.align(Alignment.CenterEnd), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                AllToolsButton()
                PanelsButton()
                com.stykanimate.app.home.AddButton(words = true)
                ShareButton(words = true)
            }
        }
    }
}

/** A plain icon button of a top bar that runs a registry command. */
@Composable
private fun CommandIconBarButton(command: String) {
    val core = LocalCore.current
    val state by rememberCommand(command)
    IconButton(state.icon, state.label.ifEmpty { command }, { core.run(command) }, enabled = state.enabled)
}

/** **+**: add a figure, text, a picture, a sound (hold it for quick add): the Home and files task's sheet. */
@Composable
private fun AddButton() = com.stykanimate.app.home.AddButton()

/** The app rail of a phone on its side (`.side`): ≡, the switch as a column, Panels, + and Share. */
@Composable
private fun AppRail() {
    val colors = StykTheme.colors
    Column(
        Modifier.fillMaxSize().background(colors.field).padding(top = 10.dp, bottom = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        AllToolsButton()
        WorkspaceSwitch(workspaces(), "animate", onSelect = {}, vertical = true, modifier = Modifier.padding(vertical = 6.dp))
        Spacer(Modifier.weight(1f))
        PanelsButton()
        AddButton()
        ShareButton()
    }
}

/**
 * The bar (`.bar`): time and making. Undo (and Redo when there is something to redo), onion skin, every layer, previous,
 * play, next, and the big Add frame under the right thumb. A rail on a screen on its side; mirrored for the left hand.
 */
@Composable
fun ToolBar(vertical: Boolean) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val colors = StykTheme.colors
    val playing = core.playhead.value.playing
    val history = rememberHistory()
    val buttons: List<@Composable () -> Unit> = buildList {
        // Holding Undo opens the history (the timeline task's; it has no long press until then).
        add { CommandBarButton("undo") }
        if (history.redo) add { CommandBarButton("redo") }
        add { CommandBarButton("toggle-onion", icon = "onion") }
        // Every layer's row: the timeline task wires it (the split's rows and its menu).
        add { BarButton("layers", text("timeline.layers"), onClick = {}) }
        add { CommandBarButton("previous-frame", icon = "previous") }
        add { CommandBarButton("play", style = BarButtonStyle.PLAY, icon = if (playing) "pause" else "play") }
        add { CommandBarButton("next-frame", icon = "next") }
        add { CommandBarButton("add-frame", style = BarButtonStyle.PRIMARY) }
    }
    val ordered = if (layout.leftHand) buttons.reversed() else buttons
    if (vertical) {
        // A phone on its side has about 400 dp for eight 48 dp buttons once Redo is there: they share the height evenly.
        Column(
            Modifier.fillMaxSize().background(colors.surface).padding(vertical = 4.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = if (layout.phone) Arrangement.SpaceEvenly else Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
        ) { ordered.forEach { it() } }
    } else {
        Row(
            Modifier.fillMaxSize().background(colors.surface).padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = if (layout.tablet) Arrangement.spacedBy(22.dp, Alignment.CenterHorizontally) else Arrangement.SpaceBetween,
        ) { ordered.forEach { it() } }
    }
}

/** What Undo and Redo can do now: something to undo, something to redo (the `editor` facts), as the registry allows. */
data class History(val undo: Boolean, val redo: Boolean)

@Composable
fun rememberHistory(): History {
    val core = LocalCore.current
    val editor = core.editor.value
    val undo by rememberCommand("undo")
    val redo by rememberCommand("redo")
    return History(editor.undo && undo.enabled, editor.redo && redo.enabled)
}

/** Everything over the editor: the long-press menu, the panel sheet, All tools, the hint on show. */
@Composable
private fun OverlayLayer() {
    val overlays = LocalOverlays.current
    val hints = LocalHints.current
    Box(Modifier.fillMaxSize()) {
        PanelsHost()
        AllToolsHost()
        com.stykanimate.app.home.AddHost()
        com.stykanimate.app.export.ShareHost()
        val menu = overlays.open.lastOrNull { it is Overlay.Menu } as Overlay.Menu?
        CommandMenu(menu != null, menu?.anchor ?: androidx.compose.ui.geometry.Offset.Zero, menu?.items.orEmpty(), { menu?.let { overlays.dismiss(it.key) } }, menu?.title.orEmpty())
        val hint = hints.shown
        Hint(hint?.text, hint?.at ?: androidx.compose.ui.geometry.Offset.Zero, hint?.side ?: com.stykanimate.app.design.HintSide.ABOVE)
    }
}
