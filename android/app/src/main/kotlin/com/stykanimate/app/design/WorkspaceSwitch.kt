package com.stykanimate.app.design

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

data class Workspace(val id: String, val label: String, val icon: String)

/**
 * The active space is named even on a phone; both neighbours retain a full touch target. Large type and narrow windows
 * use the same three glyphs with their full spoken labels. The rail never spends canvas space spelling out every tool.
 */
@Composable
fun WorkspaceSwitch(
    workspaces: List<Workspace>,
    current: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
    vertical: Boolean = false,
    compact: Boolean = false,
    onLongPress: ((String) -> Unit)? = null,
) {
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    val shape = RoundedCornerShape(27.dp)
    BoxWithConstraints(modifier) {
        val scale = LocalDensity.current.fontScale
        val expanded = !vertical && !compact && maxWidth >= 374.dp && scale < 1.3f
        val words = !vertical && maxWidth >= 208.dp && scale <= 1.2f
        val cell = minOf(132.dp, (maxWidth - 10.dp) / workspaces.size.coerceAtLeast(1))
        val active = minOf(120.dp, maxWidth - 106.dp)
        val track = Modifier.elevated(shape).clip(shape).background(colors.raised).padding(3.dp).selectableGroup()
        val tabs: @Composable () -> Unit = {
            for (space in workspaces) {
                val on = current == space.id
                val label = expanded || (words && on)
                val width = when {
                    expanded -> cell
                    label -> active
                    else -> StykSize.touch
                }
                val background by animateColorAsState(if (on) colors.accentSoft else Color.Transparent, tween(StykMotion.QUICK), label = "workspace")
                val tint = if (on) colors.accentText else colors.text2
                Row(
                    Modifier.width(width).height(StykSize.touch).clip(RoundedCornerShape(50)).background(background)
                        .press(
                            { if (!on) { haptics.tick(); onSelect(space.id) } },
                            onLongPress?.let { { it(space.id) } }, true, space.label, Role.Tab,
                        )
                        .semantics { selected = on; if (!label) contentDescription = space.label }
                        .padding(horizontal = if (label) 9.dp else 0.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
                ) {
                    StykIcon(space.icon, tint = tint, size = 22.dp)
                    if (label) Text(space.label, style = StykType.button, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        if (vertical) {
            Column(track, verticalArrangement = Arrangement.spacedBy(2.dp)) { tabs() }
        } else {
            Row(track, horizontalArrangement = Arrangement.spacedBy(2.dp)) { tabs() }
        }
    }
}
