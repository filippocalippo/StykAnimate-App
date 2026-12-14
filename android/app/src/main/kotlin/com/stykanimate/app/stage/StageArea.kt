package com.stykanimate.app.stage

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.graphics.toArgb
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import com.stykanimate.app.design.MenuItem
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.engine.generated.saveCopyAfterFailure
import com.stykanimate.app.design.CommandIconButton
import com.stykanimate.app.design.GestureLabel
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.MessageBand
import com.stykanimate.app.design.MessageTone
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.Workspace
import com.stykanimate.app.design.WorkspaceSwitch
import com.stykanimate.app.draw.BuildGuides
import com.stykanimate.app.draw.DrawGuides
import com.stykanimate.app.shell.INSPECTOR_WIDTH
import com.stykanimate.app.shell.panelReserve
import com.stykanimate.app.shell.LocalDesk
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.app.shell.WindowLayout
import com.stykanimate.app.shell.observeStageTaps
import com.stykanimate.engine.StageEvent
import com.stykanimate.engine.Workspace as CoreSpace

fun stagePreferredHeight(width: Dp, canvasWidth: Int, canvasHeight: Int, layout: WindowLayout): Dp {
    val aspect = if (canvasWidth > 0 && canvasHeight > 0) canvasHeight.toFloat() / canvasWidth else 9f / 16f
    val artboard = (width - 56.dp) * aspect + 48.dp
    return if (layout.bands) StykSize.messageBand + artboard + StykSize.pillBand else artboard
}

/**
 * A single native surface stays mounted when the user enters focus, changes selection or switches workspace. Neither
 * overlay changes the coordinate system of a gesture or of Build's guides. Keep both bands fixed while editing so the
 * canvas never jumps when a selection appears. In a short rail layout leave the entire height to the surface.
 */
@Composable
fun StageArea(sampling: Boolean = false) {
    val core = LocalCore.current
    val layout = LocalWindowLayout.current
    val desk = LocalDesk.current
    val workspace by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.stage.value.workspace } }
    val focus = desk.focused || sampling
    val colors = StykTheme.colors
    LaunchedEffect(core, colors.stage) { core.setPasteboard(colors.stage.toArgb()) }
    BoxWithConstraints(Modifier.fillMaxSize().background(colors.stage)) {
        val bands = layout.bands && !focus && maxHeight >= 240.dp
        val portrait = layout.bands
        val left = layout.leftHand
        val railStart = if (left) Alignment.CenterEnd else Alignment.CenterStart
        val railEnd = if (left) Alignment.CenterStart else Alignment.CenterEnd
        val returnEdge = if (left) Alignment.TopStart else Alignment.TopEnd
        val stageWidth = maxWidth
        // A sample always belongs to the underlying artwork; keep the confirmation card
        // below it, and do not paint interactive handles or gizmos on top of it.
        Column(Modifier.fillMaxSize().padding(bottom = if (sampling) 80.dp else 0.dp)) {
            if (bands) {
                Box(Modifier.fillMaxWidth().height(StykSize.messageBand), contentAlignment = Alignment.Center) {
                    StageDots(Modifier.fillMaxSize())
                    StageTools(workspace)
                }
            }
            // The core's normal fit leaves 28 dp each side. In landscape, reserve the remainder of the
            // floating rail width even beside an inspector; the outermost joints must still be reachable.
            val safeEdge = if (!portrait && !focus) minOf(38.dp, maxOf(0.dp, (stageWidth - 180.dp) / 2)) else 0.dp
            Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = safeEdge).observeStageTaps()) {
                StageHost(Modifier.fillMaxSize())
                if (!sampling) {
                    if (workspace != 1) HandleOverlay(Modifier.fillMaxSize())
                    when (workspace) {
                        1 -> DrawGuides(Modifier.fillMaxSize())
                        2 -> BuildGuides(Modifier.fillMaxSize())
                    }
                    Gesture()
                }
            }
            if (bands) {
                Box(Modifier.fillMaxWidth().height(StykSize.pillBand), contentAlignment = Alignment.Center) {
                    StageDots(Modifier.fillMaxSize())
                    StageTray()
                }
            }
        }
        if (focus) {
            if (!sampling) Box(Modifier.align(returnEdge).padding(8.dp)) { FocusButton() }
        } else if (!bands && !portrait) {
            Box(Modifier.align(railStart).padding(horizontal = 4.dp)) { StageRail(workspace) }
            Box(Modifier.align(railEnd).padding(horizontal = 4.dp)) { StageTray(vertical = true) }
        } else if (!bands) {
            // Split-screen or an IME leaves little height. Keep the stage rather than collapsing it to zero.
            Box(Modifier.align(Alignment.TopCenter)) { StageTools(workspace) }
        }
        // A non-docked inspector can cover the outer rail and part of the canvas. Keep Build's feedback in
        // the exposed area instead of centring it underneath the inspector.
        val floating = !sampling && !layout.upright && LocalOverlays.current.isOpen("panels") && layout.panelReserve() == 0.dp
        val underPanel = when {
            !floating -> 0.dp
            focus -> INSPECTOR_WIDTH
            layout.phone -> INSPECTOR_WIDTH - StykSize.railPhone
            else -> INSPECTOR_WIDTH - StykSize.railTablet
        }
        val gap = if (focus && !floating) 62.dp else 8.dp
        val top = if (bands) StykSize.messageBand else 4.dp
        if (!sampling) Box(
            Modifier.align(Alignment.TopCenter).padding(
                start = gap + if (left) underPanel else 0.dp,
                end = gap + if (!left) underPanel else 0.dp, top = top,
            ),
        ) { Messages() }
    }
}

@Composable
private fun StageTools(current: Int) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val showFit = maxWidth >= 264.dp
        val compact = maxWidth < 216.dp
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (showFit) CommandIconButton("zoom-reset", icon = "fit")
            Spaces(current, Modifier.weight(1f).widthIn(max = 410.dp), collapse = compact)
            FocusButton()
        }
    }
}

@Composable
private fun StageRail(current: Int) {
    BoxWithConstraints {
        val available = maxHeight
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            if (available >= 258.dp) CommandIconButton("zoom-reset", icon = "fit")
            Spaces(current, vertical = true, collapse = available < 212.dp)
            if (available >= 98.dp) FocusButton()
        }
    }
}

@Composable
private fun Spaces(current: Int, modifier: Modifier = Modifier, vertical: Boolean = false, collapse: Boolean = false) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val items = listOf(
        Workspace("animate", text("overlays.mode.animate"), "ws-animate"),
        Workspace("draw", text("overlays.mode.draw"), "ws-draw"),
        Workspace("build", text("overlays.mode.rig"), "ws-build"),
    )
    val active = items.getOrNull(current) ?: items.first()
    val choose: (String) -> Unit = { id ->
        overlays.dismiss("panels")
        core.setWorkspace(when (id) {
            "draw" -> CoreSpace.DRAW
            "build" -> CoreSpace.BUILD
            else -> CoreSpace.ANIMATE
        })
    }
    Box(modifier, contentAlignment = Alignment.Center) {
        if (collapse) {
            var anchor by remember { mutableStateOf(Offset.Zero) }
            val desk = LocalDesk.current
            val focus = text("commands.layoutFocus")
            val modifiers = text("modifierDock.modifiers")
            IconButton(active.icon, active.label, {
                val choices = items.map { item ->
                    MenuItem.Action(item.label, item.icon, { choose(item.id) }, checked = item.id == active.id)
                } + listOf(MenuItem.Separator, MenuItem.Command("zoom-reset"), MenuItem.Action(focus, "expand", { desk.focused = true }))
                val all = if (core.stage.value.modifiers.isEmpty()) choices
                    else choices + MenuItem.Action(modifiers, "modifiers", { desk.modifiers = true })
                overlays.show(Overlay.Menu("workspaces", anchor, all))
            }, Modifier.onGloballyPositioned { anchor = it.boundsInRoot().center }, checked = true)
        } else {
            WorkspaceSwitch(
                items, active.id, onSelect = choose, vertical = vertical, compact = LocalWindowLayout.current.phone,
                onLongPress = { id ->
                    if (id == active.id) overlays.show(Overlay.Sheet("panels", if (id == "animate") "properties" else id))
                    else choose(id)
                },
            )
        }
    }
}

@Composable
private fun FocusButton() {
    val desk = LocalDesk.current
    val label = text("commands.layoutFocus")
    IconButton(
        if (desk.focused) "collapse" else "expand", label, { desk.focused = !desk.focused },
        modifier = if (desk.focused) Modifier.background(StykTheme.colors.raised, CircleShape) else Modifier,
        checked = desk.focused, shape = CircleShape,
    )
}

@Composable
private fun StageDots(modifier: Modifier) {
    val dot = StykTheme.colors.stageDot
    Canvas(modifier) {
        val step = 24.dp.toPx()
        val radius = 1.dp.toPx()
        var y = step / 2
        while (y < size.height) {
            var x = step / 2
            while (x < size.width) {
                drawCircle(dot, radius, Offset(x, y))
                x += step
            }
            y += step
        }
    }
}

@Composable
private fun Messages() {
    val core = LocalCore.current
    val failure = core.stageEvent.value as? StageEvent.Failed
    if (failure != null) {
        MessageBand(failure.message, tone = MessageTone.ERROR, action = text("commands.home"), onAction = { core.run("home") })
        return
    }
    val notice = core.notices.value.notices.firstOrNull()
    MessageBand(
        text = notice?.let { listOf(it.title, it.text).filter(String::isNotEmpty).joinToString(" · ") },
        tone = MessageTone.of(notice?.tone ?: 0),
        action = if (notice?.saveCopy == true) text("common.saveAs") else null,
        onAction = notice?.takeIf { it.saveCopy }?.let { { core.send { saveCopyAfterFailure(it.id) } } },
        onDismiss = notice?.takeIf { it.dismissible }?.let { { core.dismissNotice(it.id) } },
    )
}

@Composable
private fun Gesture() {
    val core = LocalCore.current
    val editor = core.editor.value
    val density = LocalDensity.current.density
    GestureLabel(editor.gesture.ifEmpty { null }, Offset(editor.gestureX * density, editor.gestureY * density))
}
