package com.stykanimate.app.design

import androidx.compose.foundation.background
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand

data class QuickTool(val command: String)

/** Reserve space for the actions before measuring the title, even at 200% type. The name remains available to TalkBack. */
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
    val shape = RoundedCornerShape(if (vertical) 26.dp else 30.dp)
    val body = modifier.elevated(shape).clip(shape).background(colors.raised).padding(4.dp)
    val actions = @Composable {
        for (tool in tools) CommandIconButton(tool.command, shape = CircleShape)
        IconButton("more", moreLabel, onMore, shape = CircleShape)
    }
    if (vertical) {
        Column(body, horizontalAlignment = Alignment.CenterHorizontally) {
            IconButton("sliders", name, onName, onLongClick = onLongPress, shape = CircleShape, tint = colors.accentText)
            segments?.invoke()
            actions()
        }
    } else {
        Row(body, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            val interaction = remember { MutableInteractionSource() }
            val pressed by interaction.collectIsPressedAsState()
            Row(
                Modifier.weight(1f, fill = false).height(StykSize.touch).widthIn(min = StykSize.touch, max = 174.dp)
                    .clip(CircleShape).background(if (pressed) colors.pressed else Color.Transparent)
                    .press(onName, onLongPress, true, name, interaction = interaction)
                    .padding(start = 12.dp, end = 5.dp),
                verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (dot != null) Box(Modifier.size(9.dp).clip(CircleShape).background(dot))
                Text(name, style = StykType.pillName, color = colors.text1, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false))
                StykIcon("chevron-right", tint = colors.text3, size = 16.dp)
            }
            segments?.invoke()
            actions()
        }
    }
}

@Composable
fun CommandIconButton(command: String, modifier: Modifier = Modifier, shape: androidx.compose.ui.graphics.Shape = RoundedCornerShape(StykRadius.button), icon: String? = null) {
    val core = LocalCore.current
    val state by rememberCommand(command)
    IconButton(icon ?: state.icon, state.label.ifEmpty { command }, { core.run(command) }, modifier,
        enabled = state.enabled, checked = state.toggle && state.checked, shape = shape,
        tint = if (state.danger) StykTheme.colors.danger else null)
}
