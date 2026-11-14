package com.stykanimate.app.design

import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/** One of the pill's quick tools: a registry command, shown by its glyph and labelled by its label. */
data class QuickTool(val command: String)

/**
 * The selection's pill (`.pill`): under the artboard upright, in the artboard's side margin on a phone on its side
 * ([vertical]). Its [name] (with the layer's [dot] colour) opens the selection's properties; [segments] sits beside it when
 * the selection has modes (a joint's Rotate · Stretch · Bend); then the quick tools, then ⋯ for the selection's whole
 * menu. A long press on the pill answers with [onLongPress] (the quick tools' choice). Every tool is a command id, so the
 * pill and the menus offer the same things the same way.
 */
@Composable
fun SelectionPill(
    name: String,
    onName: () -> Unit,
    tools: List<QuickTool>,
    onMore: () -> Unit,
    modifier: Modifier = Modifier,
    dot: Color? = null,
    vertical: Boolean = false,
    moreLabel: String = "",
    segments: @Composable (() -> Unit)? = null,
    onLongPress: (() -> Unit)? = null,
) {
    val colors = StykTheme.colors
    val shape = RoundedCornerShape(if (vertical) 24.dp else 30.dp)
    val body = modifier
        .elevated(shape)
        .clip(shape)
        .background(colors.raised)
        .padding(4.dp)
    val nameChip = @Composable {
        val interaction = remember { MutableInteractionSource() }
        val pressed by interaction.collectIsPressedAsState()
        Row(
            Modifier
                .height(StykSize.touch)
                .widthIn(max = 168.dp)
                .clip(RoundedCornerShape(24.dp))
                .background(if (pressed) colors.pressed else Color.Transparent)
                .press(onName, onLongPress, true, name, interaction = interaction)
                .padding(start = 14.dp, end = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(7.dp),
        ) {
            if (dot != null) Box(Modifier.size(9.dp).clip(CircleShape).background(dot))
            Text(name, style = StykType.pillName, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            StykIcon("chevron-right", tint = colors.text3, size = 16.dp)
        }
    }
    val toolButtons = @Composable {
        for (tool in tools) CommandIconButton(tool.command, shape = CircleShape)
        IconButton("more", moreLabel, onMore, shape = CircleShape)
    }
    if (vertical) {
        Column(body.widthIn(max = 124.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            nameChip()
            segments?.invoke()
            FlowRow(horizontalArrangement = Arrangement.SpaceAround, maxItemsInEachRow = 2) { toolButtons() }
        }
    } else {
        Row(body, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            nameChip()
            segments?.invoke()
            toolButtons()
        }
    }
}

/** A round icon button that runs a registry command (a quick tool, a sheet's action). */
@Composable
fun CommandIconButton(command: String, modifier: Modifier = Modifier, shape: androidx.compose.ui.graphics.Shape = RoundedCornerShape(StykRadius.button), icon: String? = null) {
    val core = com.stykanimate.app.core.LocalCore.current
    val state by com.stykanimate.app.core.rememberCommand(command)
    IconButton(icon ?: state.icon, state.label.ifEmpty { command }, { core.run(command) }, modifier, enabled = state.enabled, checked = state.toggle && state.checked, shape = shape)
}
