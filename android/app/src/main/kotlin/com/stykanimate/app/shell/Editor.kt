package com.stykanimate.app.shell

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.BarButton
import com.stykanimate.app.design.BarButtonStyle
import com.stykanimate.app.design.CommandBarButton
import com.stykanimate.app.design.CommandMenu
import com.stykanimate.app.design.CommandMenuList
import com.stykanimate.app.design.Hint
import com.stykanimate.app.design.HintSide
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.MenuItem
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.press
import com.stykanimate.app.export.ShareButton
import com.stykanimate.app.home.AddButton
import com.stykanimate.app.panels.PanelsButton
import com.stykanimate.app.panels.PanelsHost
import com.stykanimate.app.settings.SETTINGS_SHEET
import com.stykanimate.app.settings.SettingsHost
import com.stykanimate.app.stage.StageArea
import com.stykanimate.app.stage.stagePreferredHeight
import com.stykanimate.app.timeline.FrameActionsHost
import com.stykanimate.app.timeline.FramesStrip
import com.stykanimate.app.tools.AllToolsButton
import com.stykanimate.app.tools.AllToolsHost
import com.stykanimate.engine.Workspace
import com.stykanimate.engine.generated.Preferences
import com.stykanimate.engine.generated.addWord

private const val PROJECT_MENU = "project-menu"

/** Window placement subscribes only to changes in canvas dimensions, never to the playback or drag clock. */
@Composable
fun Editor(prepare: (Overlays.() -> Unit)? = null) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val overlays = remember(core) { Overlays().also { prepare?.invoke(it) } }
    val desk = remember(core) { Desk() }
    // Sample the frame, not the editor chrome. Do not lose the person's focus or sheet state.
    val sampling = com.stykanimate.app.panels.samplingSceneColor()
    val hints = remember(core) {
        Hints(object : HintMemory {
            override fun seen(id: String): Boolean {
                val settings = core.settings.value
                return !Preferences.TEACH.of(settings) || id in Preferences.HINTS_SEEN.of(settings)
            }
            override fun remember(id: String) {
                core.send { addWord(Preferences.HINTS_SEEN, id) }
            }
        })
    }
    val split = rememberSplit(layout)
    val size by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.stage.value.let { it.canvasWidth to it.canvasHeight } } }
    val rows by remember(core) {
        derivedStateOf(structuralEqualityPolicy()) {
            val sheet = core.timeline.value
            if (sheet.advanced && Preferences.TIMELINE_ROWS.of(core.settings.value) == "fit") minOf(5, 1 + sheet.rows) else 1
        }
    }
    EditorBack(overlays) {
        when {
            desk.focused -> desk.focused = false
            desk.modifiers && core.stage.value.modifiers.isNotEmpty() -> desk.modifiers = false
            core.stage.value.workspace != 0 -> core.setWorkspace(Workspace.ANIMATE)
            else -> core.run("home")
        }
    }
    CompositionLocalProvider(LocalOverlays provides overlays, LocalHints provides hints, LocalDesk provides desk) {
        Box(Modifier.fillMaxSize().pointerInput(hints) {
            // Observe touches without ever taking them away from the core or the frame strip.
            awaitEachGesture {
                awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                hints.touched()
            }
        }) {
            EditorShell(
                layout = layout, split = split, focused = desk.focused || sampling, sampling = sampling,
                stagePreferred = { width -> stagePreferredHeight(width, size.first, size.second, layout) },
                maxTimelineRows = rows,
                slots = EditorSlots(
                    topBar = { TopBar() },
                    appRail = { AppRail() },
                    bar = { vertical -> ToolBar(vertical) },
                    stage = { StageArea(sampling) },
                    timeline = { height -> FramesStrip(split, height) },
                    overlays = { OverlayLayer() },
                ),
            )
        }
    }
}

@Composable
private fun TopBar() {
    val colors = StykTheme.colors
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.surface)) {
        val tiny = maxWidth < 252.dp
        val scale = androidx.compose.ui.platform.LocalDensity.current.fontScale
        val cramped = maxWidth < 336.dp && scale > 1.3f
        val words = maxWidth >= 740.dp && scale <= 1.15f
        Row(
            Modifier.fillMaxSize().then(if (tiny) Modifier.horizontalScroll(rememberScrollState()) else Modifier)
                .padding(horizontal = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            when {
                tiny -> ProjectButton(compact = true)
                cramped -> Box(Modifier.weight(1f)) { ProjectButton(compact = true) }
                else -> ProjectButton(Modifier.weight(1f))
            }
            if (words) TimeReadout()
            AllToolsButton()
            PanelsButton()
            AddButton(words = words)
            ShareButton(words = words)
        }
    }
}

@Composable
private fun TimeReadout() {
    val clock = LocalCore.current.playhead.value
    Text(text("native.phone.frameReadout", "frame" to (clock.tick.toInt() + 1), "total" to clock.total, "fps" to clock.fps.toInt()),
        style = StykType.caption, color = StykTheme.colors.text2, maxLines = 1, modifier = Modifier.padding(horizontal = 12.dp))
}

@Composable
private fun AppRail() {
    val colors = StykTheme.colors
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.surface)) {
        Column(
            Modifier.fillMaxSize().then(if (maxHeight < 240.dp) Modifier.verticalScroll(rememberScrollState()) else Modifier),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.SpaceEvenly,
        ) {
            ProjectButton(compact = true)
            AllToolsButton()
            PanelsButton()
            AddButton()
            ShareButton()
        }
    }
}

/** Tap the project, not a mystery long press. Unsaved, saving, saved are distinct even without colour. */
@Composable
private fun ProjectButton(modifier: Modifier = Modifier, compact: Boolean = false) {
    val overlays = LocalOverlays.current
    val docs = LocalCore.current.documents.value
    val project = docs.projects.firstOrNull { it.id == docs.active }
    val title = project?.let { it.name.ifEmpty { it.title } }.orEmpty().ifEmpty { text("native.phone.projects") }
    val status = text(saveStatus(project?.saving == true, project?.unsaved == true, project?.file.orEmpty()))
    val colors = StykTheme.colors
    val show = { overlays.show(Overlay.Sheet(PROJECT_MENU)) }
    if (compact) {
        Box(modifier) {
            IconButton("folder", title, show, Modifier.semantics { stateDescription = status })
            if (project?.unsaved == true || project?.file.isNullOrBlank()) {
                Box(Modifier.align(Alignment.TopEnd).padding(top = 7.dp, end = 5.dp).size(8.dp).background(colors.accent, CircleShape))
            }
        }
    } else {
        Row(
            modifier.height(48.dp).clip(RoundedCornerShape(14.dp)).press(show, null, true, title)
                .semantics { contentDescription = title; stateDescription = status }.padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            val large = androidx.compose.ui.platform.LocalDensity.current.fontScale > 1.3f
            Column(Modifier.weight(1f, fill = false)) {
                Text(title, style = StykType.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = colors.text1)
                if (!large) Text(status, style = StykType.caption, maxLines = 1, overflow = TextOverflow.Ellipsis, color = colors.text2)
            }
            if (large && (project?.unsaved == true || project?.file.isNullOrBlank())) {
                Box(Modifier.size(8.dp).background(colors.accent, CircleShape))
            }
            StykIcon("chevron-down", tint = colors.text2, size = 16.dp)
        }
    }
}

@Composable
private fun ProjectHost() {
    val overlays = LocalOverlays.current
    val close = { overlays.dismiss(PROJECT_MENU) }
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    StykSheet(
        overlays.isOpen(PROJECT_MENU), text("native.phone.projects"), close, placement = layout.sheetPlacement, veil = true,
    ) {
        val docs = core.documents.value
        val current = docs.projects.firstOrNull { it.id == docs.active }
        val colors = StykTheme.colors
        if (current != null) {
            Text(current.name.ifEmpty { current.title }, style = StykType.title, color = colors.text1, modifier = Modifier.padding(horizontal = 12.dp))
            Text(text(saveStatus(current.saving, current.unsaved, current.file)), style = StykType.caption, color = colors.text2,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp))
        }
        val settings = text("settings.title")
        val tools = text("native.phone.allTools")
        val layers = text("timeline.layers")
        val items = buildList {
            add(MenuItem.Command("save"))
            add(MenuItem.Command("save-as"))
            add(MenuItem.Separator)
            add(MenuItem.Command("home"))
            docs.projects.filter { it.id != docs.active }.forEach { project ->
                add(MenuItem.Action(project.name.ifEmpty { project.title }, "file", { core.activate(project.id) }))
            }
            add(MenuItem.Separator)
            add(MenuItem.Action(layers, "layers", { overlays.show(Overlay.Sheet("panels", "layers")) }))
            add(MenuItem.Action(tools, "tiles", { overlays.show(Overlay.Sheet(com.stykanimate.app.tools.ALL_TOOLS)) }))
            add(MenuItem.Action(settings, "settings", { overlays.show(Overlay.Sheet(SETTINGS_SHEET)) }))
        }
        CommandMenuList(items, close)
    }
}

/** Components never change position on an undo, a selection change, or a pause. */
@Composable
fun ToolBar(vertical: Boolean) {
    val colors = StykTheme.colors
    val layout = LocalWindowLayout.current
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val playing by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.playhead.value.playing } }
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.surface)) {
        val edge = (if (vertical) maxHeight else maxWidth) - 8.dp
        val bar = remember(edge, vertical, layout.leftHand) { transport(edge, vertical, layout.leftHand) }
        val controls: @Composable () -> Unit = {
            for (id in bar.ids) {
                when (id) {
                    "undo", "redo" -> HistoryButton(id, vertical)
                    "play" -> CommandBarButton(id, Modifier.size(bar.play), BarButtonStyle.PLAY, if (playing) "pause" else "play")
                    "add-frame" -> AddFrameButton(if (vertical) Modifier.size(56.dp, bar.add) else Modifier.size(bar.add, 48.dp))
                    "layers" -> BarButton("layers", text("timeline.layers"), { overlays.show(Overlay.Sheet("panels", "layers")) }, Modifier.size(48.dp))
                    else -> CommandBarButton(id, Modifier.size(48.dp), icon = when (id) {
                        "previous-frame" -> "previous"
                        "next-frame" -> "next"
                        "toggle-onion" -> "onion"
                        else -> null
                    })
                }
            }
        }
        if (vertical) {
            Column(
                Modifier.fillMaxHeight().fillMaxWidth().padding(vertical = 4.dp)
                    .then(if (bar.length > edge) Modifier.verticalScroll(rememberScrollState()) else Modifier),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = if (layout.phone) Arrangement.SpaceEvenly else Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
            ) { controls() }
        } else {
            Row(
                Modifier.fillMaxSize().padding(horizontal = 4.dp)
                    .then(if (bar.length > edge) Modifier.horizontalScroll(rememberScrollState()) else Modifier),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = if (layout.tablet) Arrangement.spacedBy(12.dp, Alignment.CenterHorizontally) else Arrangement.SpaceEvenly,
            ) { controls() }
        }
    }
}

/** The same action adds to the selected layer in the layer sheet, to the scene in Simple. */
@Composable
private fun AddFrameButton(modifier: Modifier) {
    val core = LocalCore.current
    val target by remember(core) {
        derivedStateOf(structuralEqualityPolicy()) {
            val sheet = core.timeline.value
            if (sheet.advanced) sheet.window.firstOrNull { it.id == sheet.activeLayer }?.name.orEmpty() else null
        }
    }
    val scope = if (target == null) text("layerTimeline.scene") else target.orEmpty()
    CommandBarButton("add-frame", modifier.semantics { if (scope.isNotBlank()) stateDescription = scope },
        BarButtonStyle.PRIMARY, icon = "add-frame")
}

/** Offer the gesture once, after a real Undo or Redo, never before the user has done anything. */
@Composable
private fun HistoryButton(command: String, vertical: Boolean) {
    val core = LocalCore.current
    val hints = LocalHints.current
    val layout = LocalWindowLayout.current
    val words = text("native.settings.gesture.multiTap")
    var anchor by remember { mutableStateOf(Offset.Zero) }
    val side = if (!vertical) HintSide.ABOVE else if (layout.leftHand) HintSide.END else HintSide.START
    CommandBarButton(
        command, Modifier.size(48.dp).onGloballyPositioned {
            val bounds = it.boundsInRoot()
            anchor = when (side) {
                HintSide.ABOVE -> bounds.topCenter
                HintSide.START -> bounds.centerLeft
                else -> bounds.centerRight
            }
        },
        onClick = {
            core.run(command)
            if (Preferences.GESTURE_MULTI_TAP.of(core.settings.value)) hints.offer(ShownHint("history", words, anchor, side))
        },
    )
}

data class History(val undo: Boolean, val redo: Boolean)

@Composable
fun rememberHistory(): History {
    val core = LocalCore.current
    val undo by rememberCommand("undo")
    val redo by rememberCommand("redo")
    return History(core.editor.value.undo && undo.enabled, core.editor.value.redo && redo.enabled)
}

@Composable
private fun OverlayLayer() {
    val overlays = LocalOverlays.current
    val hints = LocalHints.current
    Box(Modifier.fillMaxSize()) {
        PanelsHost()
        ProjectHost()
        AllToolsHost()
        com.stykanimate.app.home.AddHost()
        com.stykanimate.app.sound.SoundHost()
        com.stykanimate.app.export.ShareHost()
        FrameActionsHost()
        SettingsHost()
        val menu = overlays.open.lastOrNull { it is Overlay.Menu } as Overlay.Menu?
        CommandMenu(menu != null, menu?.anchor ?: Offset.Zero, menu?.items.orEmpty(), { menu?.let { overlays.dismiss(it.key) } }, menu?.title.orEmpty())
        val hint = hints.shown
        LaunchedEffect(hint) {
            if (hint != null) {
                kotlinx.coroutines.delay(3600)
                if (hints.shown === hint) hints.touched()
            }
        }
        Hint(hint?.text, hint?.at ?: Offset.Zero, hint?.side ?: HintSide.ABOVE)
    }
}
