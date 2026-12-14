package com.stykanimate.app.stage

import android.os.SystemClock
import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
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
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.structuralEqualityPolicy
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.elevated
import com.stykanimate.app.shell.LocalDesk
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.engine.DockModifier
import com.stykanimate.engine.Press
import com.stykanimate.engine.generated.DockButton

/** This is the wire's fixed modifier table, not a local guess at which modifiers a tool currently supports. */
internal fun dockModifier(id: Int): DockModifier? = when (id) {
    0 -> DockModifier.BEND
    1 -> DockModifier.STRETCH
    2 -> DockModifier.ADD
    3 -> DockModifier.TRANSFORM
    4 -> DockModifier.HANDLES
    5 -> DockModifier.DEPTH
    6 -> DockModifier.LINE
    7 -> DockModifier.PICK
    8 -> DockModifier.SIZE
    9 -> DockModifier.SUBTRACT
    10 -> DockModifier.SNAP
    else -> null
}

/**
 * The thumb button expands in place *instead* of the selection strip. It never shrinks the stage. Fold the controls
 * while a key is latched and its glyph stays visible. Tool changes, which keys are offered and which are on belong
 * to Rust, not to the view (e.g. Paint offers a picker, a 3D figure can offer Depth).
 */
@Composable
internal fun StageTray(vertical: Boolean = false) {
    val core = LocalCore.current
    val desk = LocalDesk.current
    val left = LocalWindowLayout.current.leftHand
    val colors = StykTheme.colors
    val items by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.stage.value.modifiers } }
    val playing by remember(core) { derivedStateOf(structuralEqualityPolicy()) { core.playhead.value.playing } }
    if (playing) return
    if (items.isEmpty()) {
        Pill(vertical)
        return
    }
    val shape = if (vertical) Modifier.width(60.dp).fillMaxHeight() else Modifier.fillMaxSize()
    BoxWithConstraints(shape, contentAlignment = Alignment.Center) {
        val active = items.firstOrNull { it.active }
        val open = desk.modifiers
        val title = when {
            open -> text("common.close")
            active == null -> text("modifierDock.modifiers")
            else -> text("modifierDock.modifiersValue", "value" to items.filter { it.active }.joinToString { it.label })
        }
        val button = if (vertical) Alignment.BottomCenter else if (left) Alignment.CenterStart else Alignment.CenterEnd
        val inset = if (vertical) Modifier.padding(bottom = 56.dp) else if (left) Modifier.padding(start = 54.dp) else Modifier.padding(end = 54.dp)
        val room = if (vertical) maxHeight >= 212.dp else maxWidth >= 206.dp
        // At tiny split-screen heights the workspace chooser offers the dock instead; do not squash Draw or Build.
        if (room || open) {
            Box(inset.fillMaxSize(), contentAlignment = Alignment.Center) {
                if (open) ExpandedDock(items, vertical) else Pill(vertical)
            }
            Box(Modifier.align(button).padding(if (vertical) 2.dp else 5.dp)) {
                IconButton(
                    if (open) "close" else active?.icon?.ifBlank { "modifiers" } ?: "modifiers",
                    title, { desk.modifiers = !open },
                    Modifier.testTag("stage-modifiers").elevated(CircleShape).background(colors.raised, CircleShape),
                    checked = active != null && !open, shape = CircleShape,
                )
            }
        } else {
            Pill(vertical)
        }
    }
}

@Composable
private fun ExpandedDock(items: List<DockButton>, vertical: Boolean) {
    val shape = RoundedCornerShape(24.dp)
    val rail = Modifier.elevated(shape).clip(shape).background(StykTheme.colors.raised).padding(3.dp)
    val scroll = rememberScrollState()
    val words = !vertical && LocalDensity.current.fontScale <= 1.25f
    val buttons = @Composable {
        for (item in items) key(item.id) { ModifierKey(item, words) }
    }
    if (vertical) {
        Column(rail.verticalScroll(scroll), horizontalAlignment = Alignment.CenterHorizontally) { buttons() }
    } else {
        Row(rail.horizontalScroll(scroll), verticalAlignment = Alignment.CenterVertically) { buttons() }
    }
}

@Composable
private fun ModifierKey(item: DockButton, words: Boolean) {
    val setting = dockModifier(item.id) ?: return
    val core = LocalCore.current
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    val toggle = { core.modifier(setting, Press.TOGGLE, SystemClock.uptimeMillis()); haptics.tick() }
    val tint = if (item.active) colors.accentText else colors.text2
    Column(
        Modifier.testTag("stage-modifier-" + item.id).widthIn(min = 48.dp, max = if (words) 126.dp else 48.dp).height(if (words) 56.dp else 48.dp)
            .clip(RoundedCornerShape(20.dp)).background(if (item.active) colors.accentSoft else Color.Transparent)
            .semantics(mergeDescendants = true) {
                role = Role.Switch
                if (!words) contentDescription = item.label
                toggleableState = ToggleableState(item.active)
                onClick(label = item.hint.ifBlank { item.label }) { toggle(); true }
            }
            .onKeyEvent {
                if (it.type == KeyEventType.KeyUp && (it.key == Key.Enter || it.key == Key.Spacebar || it.key == Key.DirectionCenter)) {
                    toggle()
                    true
                } else false
            }.focusable()
            .pointerInput(core, setting, haptics) {
                // A gesture lost to a parent scroll, app background or changed tool must *cancel*, never latch.
                awaitEachGesture {
                    val down = awaitFirstDown()
                    down.consume()
                    var end = Press.CANCEL
                    var time = down.uptimeMillis
                    core.modifier(setting, Press.DOWN, time)
                    try {
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            time = change.uptimeMillis
                            if (change.isConsumed || (change.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                            if (!change.pressed) {
                                change.consume()
                                end = Press.UP
                                haptics.tick()
                                break
                            }
                        }
                    } finally {
                        core.modifier(setting, end, time)
                    }
                }
            }.padding(horizontal = if (words) 7.dp else 0.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
    ) {
        StykIcon(item.icon.ifBlank { "modifiers" }, tint = tint, size = if (words) 20.dp else 22.dp)
        if (words) Text(item.label, style = StykType.caption, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}
