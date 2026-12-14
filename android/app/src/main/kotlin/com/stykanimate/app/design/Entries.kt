package com.stykanimate.app.design

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp

/**
 * A text the person types (`.tinput`): a name, a search, the words of a text figure. Only what a field needs to be typed in
 * is checked here ([maxLength]); what the text means is the core's. [icon] stands at its start (a search's glass); [onDone]
 * runs for the keyboard's action key; [focus] asks for the keyboard when it first shows (a prompt's one field).
 */
@Composable
fun TextEntry(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    icon: String? = null,
    singleLine: Boolean = true,
    maxLength: Int = Int.MAX_VALUE,
    imeAction: ImeAction = ImeAction.Done,
    onDone: () -> Unit = {},
    focus: Boolean = false,
    trailing: @Composable (() -> Unit)? = null,
) {
    val colors = StykTheme.colors
    val requester = remember { FocusRequester() }
    if (focus) LaunchedEffect(Unit) { runCatching { requester.requestFocus() } }
    BasicTextField(
        value = value,
        onValueChange = { next -> onValueChange(if (next.length > maxLength) next.take(maxLength) else next) },
        modifier = modifier.fillMaxWidth().focusRequester(requester).semantics { contentDescription = label },
        singleLine = singleLine,
        minLines = if (singleLine) 1 else 2,
        textStyle = StykType.body.copy(color = colors.text1),
        cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(imeAction = imeAction),
        keyboardActions = KeyboardActions(onAny = { onDone() }),
        decorationBox = { field ->
            Row(
                Modifier.fillMaxWidth().heightIn(min = StykSize.touch).clip(RoundedCornerShape(StykRadius.md)).background(colors.sunken).padding(start = if (icon != null) 12.dp else 14.dp, end = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (icon != null) StykIcon(icon, tint = colors.text3, size = 20.dp)
                Box(Modifier.weight(1f).padding(vertical = 12.dp)) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) Text(placeholder, style = StykType.body, color = colors.text3, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    field()
                }
                trailing?.invoke()
            }
        },
    )
}

/**
 * One choice of several, side by side (`.seg`): a quality, a size, a font. [options] are id and words; the chosen one
 * stands raised on the well. Every option is a 48 dp target.
 */
@Composable
fun Segmented(label: String, options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    Column(modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.4f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (label.isNotEmpty()) Text(label, style = StykType.chipLabel, color = colors.text3, modifier = Modifier.padding(start = 2.dp))
        Row(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(StykRadius.md)).background(colors.well).padding(3.dp).semantics { role = Role.DropdownList; contentDescription = label },
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            for ((id, words) in options) {
                val on = id == selected
                val background by animateColorAsState(if (on) colors.raised else colors.well, tween(StykMotion.QUICK), label = "segment")
                Box(
                    Modifier
                        .weight(1f)
                        .heightIn(min = StykSize.touch)
                        .clip(RoundedCornerShape(StykRadius.md - 3.dp))
                        .background(background)
                        .press({ if (!on) { haptics.tick(); onSelect(id) } }, null, enabled, words, Role.RadioButton)
                        .semantics { this.selected = on },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(words, style = StykType.button, color = if (on) colors.text1 else colors.text2, maxLines = 1, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center, modifier = Modifier.padding(horizontal = 6.dp))
                }
            }
        }
    }
}

/** A row with a switch (`.vtoggle`): its glyph, its words, and the switch at the end; the whole row is the target. */
@Composable
fun SwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit, modifier: Modifier = Modifier, icon: String? = null, enabled: Boolean = true, detail: String = "") {
    val colors = StykTheme.colors
    val haptics = LocalHaptics.current
    Row(
        modifier
            .fillMaxWidth()
            .heightIn(min = StykSize.touch + 8.dp)
            .clip(RoundedCornerShape(StykRadius.md))
            .alpha(if (enabled) 1f else 0.4f)
            .press({ haptics.tick(); onChange(!checked) }, null, enabled, label, Role.Switch)
            .semantics { toggleableState = ToggleableState(checked) }
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (icon != null) StykIcon(icon, tint = colors.text2)
        Column(Modifier.weight(1f)) {
            Text(label, style = StykType.body, color = colors.text1)
            if (detail.isNotEmpty()) Text(detail, style = StykType.caption, color = colors.text3)
        }
        val track by animateColorAsState(if (checked) colors.accent else colors.well, tween(StykMotion.QUICK), label = "switch")
        val knob by animateDpAsState(if (checked) 20.dp else 0.dp, tween(StykMotion.QUICK), label = "switch knob")
        Box(Modifier.size(48.dp, 28.dp).clip(RoundedCornerShape(50)).background(track).border(1.dp, if (checked) track else colors.lineControl, RoundedCornerShape(50)).padding(3.dp)) {
            Box(Modifier.offset(x = knob).size(22.dp).clip(RoundedCornerShape(50)).background(if (checked) colors.onAccent else colors.raised))
        }
    }
}
