package com.stykanimate.app.design

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp

/** One workspace of the switch: its label (from the facts or the catalogue) and its glyph. */
data class Workspace(val id: String, val label: String, val icon: String)

/**
 * The Animate · Draw · Build switch, always on screen (`.ws`): a row of words in the top bar, or a column of glyphs with
 * words on a phone on its side ([vertical]). [onLongPress] answers a hold on a workspace with its options.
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
    val track = modifier
        .clip(RoundedCornerShape(if (vertical) 24.dp else 999.dp))
        .background(colors.well)
        .padding(3.dp)
        .selectableGroup()
    if (vertical) {
        Column(track, verticalArrangement = Arrangement.spacedBy(2.dp)) {
            for (workspace in workspaces) {
                RailButton(workspace.icon, workspace.label, { onSelect(workspace.id) }, selected = workspace.id == current, onLongClick = onLongPress?.let { { it(workspace.id) } })
            }
        }
    } else {
        Row(track, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            for (workspace in workspaces) {
                val selected = workspace.id == current
                val background by animateColorAsState(if (selected) colors.raised else Color.Transparent, tween(StykMotion.QUICK), label = "workspace")
                Row(
                    Modifier
                        .defaultMinSize(minWidth = StykSize.touch)
                        .height(StykSize.touch)
                        .then(if (selected) Modifier.shadow(1.dp, RoundedCornerShape(50), ambientColor = colors.shadow, spotColor = colors.shadow) else Modifier)
                        .clip(RoundedCornerShape(50))
                        .background(background)
                        .press({ onSelect(workspace.id) }, onLongPress?.let { { it(workspace.id) } }, true, workspace.label, Role.Tab)
                        .semantics { this.selected = selected }
                        .padding(horizontal = if (compact) 11.dp else 16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (!compact) StykIcon(workspace.icon, tint = if (selected) colors.text1 else colors.text2, size = 20.dp)
                    Text(workspace.label, style = if (compact) StykType.button.copy(fontSize = StykType.button.fontSize * 0.965f) else StykType.button, color = if (selected) colors.text1 else colors.text2, maxLines = 1)
                }
            }
        }
    }
}
