package com.stykanimate.app.panels

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.rememberCommand
import com.stykanimate.app.core.text
import com.stykanimate.app.design.*
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.*

import kotlin.math.pow

internal fun swatchColor(rgb: Int): Color = Color(0xff000000.toInt() or (rgb and 0xffffff))

@Composable
internal fun Hint(message: String, error: Boolean = false) {
    if (message.isNotBlank()) Text(
        message, style = StykType.caption,
        color = if (error) StykTheme.colors.danger else StykTheme.colors.text2,
        modifier = Modifier.padding(vertical = 5.dp),
    )
}

@Composable
internal fun Heading(label: String, detail: String = "") {
    if (label.isBlank() && detail.isBlank()) return
    Row(Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = StykType.button, color = StykTheme.colors.text1, modifier = Modifier.weight(1f).semantics { heading() })
        if (detail.isNotBlank()) Text(detail, style = StykType.caption, color = StykTheme.colors.text2, maxLines = 1)
    }
}

@Composable
internal fun PanelGroup(content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.fillMaxWidth().padding(vertical = 3.dp).clip(RoundedCornerShape(StykRadius.button))
            .background(StykTheme.colors.well).padding(6.dp),
        verticalArrangement = Arrangement.spacedBy(3.dp), content = content,
    )
}

/** Fit all seven workspace tools on a 360dp phone or side sheet without reducing touch targets.
 * The sheet already has 16dp padding on both edges. Borrow at most 6dp of it and scroll on very small screens. */
@Composable
internal fun ToolStrip(count: Int, content: @Composable RowScope.() -> Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val minimum = StykSize.touch * count
        if (maxWidth + 12.dp < minimum) {
            ActionStrip(content)
        } else {
            val width = (minimum + 4.dp).coerceIn(maxWidth, maxWidth + 12.dp)
            Row(
                Modifier.requiredWidth(width).padding(vertical = 3.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceEvenly,
                content = content,
            )
        }
    }
}

@Composable
internal fun ActionStrip(content: @Composable RowScope.() -> Unit) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(5.dp),
        content = content,
    )
}

/** A row remains intelligible even if the translated label wraps or the icon is missing. */
@Composable
internal fun ActionRow(
    title: String, detail: String = "", icon: String = "", checked: Boolean = false,
    enabled: Boolean = true, destructive: Boolean = false, indent: Int = 0, rgb: Int = -1,
    trailing: @Composable (RowScope.() -> Unit)? = null,
    leading: @Composable (() -> Unit)? = null, onClick: () -> Unit,
) {
    val c = StykTheme.colors
    val tint = when { destructive -> c.danger; checked -> c.accentText; else -> c.text1 }
    Row(
        Modifier.fillMaxWidth().heightIn(min = StykSize.touch)
            .clip(RoundedCornerShape(StykRadius.md))
            .background(if (checked) c.selected else Color.Transparent),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier.weight(1f).heightIn(min = StykSize.touch).alpha(if (enabled) 1f else .5f)
                .press(onClick, null, enabled, title).semantics { if (checked) selected = true }
                .padding(start = (10 + 10 * indent.coerceIn(0, 3)).dp, top = 7.dp, bottom = 7.dp, end = 6.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(9.dp),
        ) {
            if (leading != null) leading() else if (rgb >= 0) Swatch(swatchColor(rgb)) else if (icon.isNotBlank()) StykIcon(icon, tint = tint, size = 20.dp)
            Column(Modifier.weight(1f)) {
                Text(title, style = StykType.row, color = tint, maxLines = 3, overflow = TextOverflow.Ellipsis)
                if (detail.isNotBlank()) Text(detail, style = StykType.caption, color = c.text2)
            }
        }
        trailing?.invoke(this)
    }
}

@Composable
internal fun ChoiceStrip(choices: List<String>, current: Int, enabled: (Int) -> Boolean = { true }, choose: (Int) -> Unit) {
    ActionStrip {
        choices.forEachIndexed { index, label ->
            WordButton(label, { choose(index) }, Modifier.semantics { selected = index == current },
                ink = index == current, enabled = enabled(index))
        }
    }
}

/** Dialog only for a blocking core question or exact input, not navigation. Fits including landscape + IME. */
@Composable
internal fun EditorDialog(title: String, onClose: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    val c = StykTheme.colors
    val body: @Composable () -> Unit = {
        Box(Modifier.fillMaxSize().safeDrawingPadding().imePadding().padding(12.dp), contentAlignment = Alignment.Center) {
            Column(
                Modifier.widthIn(max = 440.dp).fillMaxWidth().heightIn(max = 610.dp)
                    .clip(RoundedCornerShape(StykRadius.sheet)).background(c.surface)
                    .verticalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(title, style = StykType.title, color = c.text1,
                        modifier = Modifier.weight(1f).semantics { heading() })
                    IconButton("close", text("common.close"), onClose)
                }
                content()
            }
        }
    }
    // Compose previews and Layoutlib have no secondary window. Inspect the same body in the
    // current surface; on Android the system owns the modal window, keyboard and back dismissal.
    if (androidx.compose.ui.platform.LocalInspectionMode.current) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .38f))) { body() }
    } else Dialog(onDismissRequest = onClose, properties = DialogProperties(usePlatformDefaultWidth = false), content = body)
}

@Composable
internal fun Decision(title: String, detail: String, action: String, cancel: () -> Unit, confirm: () -> Unit) {
    EditorDialog(title, cancel) {
        Hint(detail)
        ActionRow(action, icon = "trash", destructive = true, onClick = confirm)
        WordButton(text("common.cancel"), cancel, Modifier.fillMaxWidth())
    }
}

@Composable
internal fun EditorText(
    label: String, value: String, enabled: Boolean = true, limit: Int = 120, allowEmpty: Boolean = false,
    onCommit: (String) -> Unit,
) {
    var editing by remember(value) { mutableStateOf(false) }
    if (editing && enabled) {
        var draft by remember { mutableStateOf(value) }
        val allowed = allowEmpty || draft.isNotBlank()
        fun finish() {
            if (!allowed) return
            editing = false
            if (draft != value) onCommit(draft)
        }
        TextEntry(draft, { draft = it }, label, maxLength = limit, onDone = ::finish, focus = true,
            trailing = { IconButton("check", text("common.apply"), ::finish, enabled = allowed) })
        ActionRow(text("common.cancel"), icon = "close") { editing = false }
    } else {
        ActionRow(label, detail = value, enabled = enabled, trailing = {
            if (enabled) IconButton("text", text("common.rename"), { editing = true })
        }) { editing = true }
    }
}

/**
 * A drag keeps a local draft; only the final value reaches the worker. Vertical scroll, interruption, a second
 * pointer, a changed target or closing a sheet can never leave a live document edit behind.
 */
@Composable
internal fun NumberControl(
    label: String, value: Double, min: Double = Double.NaN, max: Double = Double.NaN, precision: Int = 2,
    unit: String = "", step: Double = Double.NaN, enabled: Boolean = true, mixed: Boolean = false,
    modifier: Modifier = Modifier, onCommit: (Double) -> Unit,
) {
    val active = enabled && (value.isFinite() || mixed)
    val base = value.takeIf(Double::isFinite) ?: 0.0
    var entering by remember(value, active) { mutableStateOf(false) }
    var preview by remember(value, active) { mutableStateOf<Double?>(null) }
    fun finish(v: Double) {
        entering = false
        preview = null
        if (!active) return
        val safe = safeValue(v, min, max, precision) ?: return
        if (mixed || value != safe) onCommit(safe)
    }
    val shown = preview ?: safeValue(value, min, max, precision)
    val display = if (shown == null || mixed && preview == null) "—" else decimal(shown) + unit
    ValueChip(
        label, display, base,
        onEdit = { edit ->
            when (edit) {
                ValueEdit.Begin, ValueEdit.Cancel -> preview = null
                is ValueEdit.Preview -> preview = safeValue(edit.value, min, max, precision)
                is ValueEdit.Commit -> finish(edit.value)
            }
        },
        onTap = { if (active) entering = true }, modifier = modifier.fillMaxWidth().padding(vertical = 2.dp),
        step = step.takeIf { it.isFinite() && it > 0.0 }
            ?: if (unit == "px" || unit == "°" || unit == "%") 1.0 else 10.0.pow(-precision.coerceIn(0, 2)),
        enabled = active,
    )
    if (entering) EditorDialog(label, { entering = false }) {
        if (min.isFinite() && max.isFinite()) Hint(decimal(min) + " – " + decimal(max) + unit)
        NumberPad(label, decimal(base), ::finish, text("common.apply"), unit = unit, allowNegative = !min.isFinite() || min < 0)
    }
}

@Composable
internal fun PageBar(first: Int, size: Int, total: Int, page: (Int) -> Unit) {
    if (first == 0 && total <= size) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.SpaceBetween) {
        IconButton("chevron-left", text("onionControls.previous"), { page(pageBefore(first, size)) }, enabled = first > 0)
        Text((first + 1).toString() + "–" + minOf(total, first + size) + " / " + total, style = StykType.caption, color = StykTheme.colors.text2)
        IconButton("chevron-right", text("tutorials.next"), { page(pageAfter(first, size, total)) }, enabled = first + size < total)
    }
}

@Composable
internal fun RegistryRow(id: String, close: Boolean = false, label: String? = null) {
    val core = LocalCore.current
    val overlays = LocalOverlays.current
    val command by rememberCommand(id)
    if (command.hidden || command.label.isEmpty()) return
    var confirm by remember(id) { mutableStateOf(false) }
    fun run() {
        if (!command.enabled) return
        core.run(id)
        if (close) overlays.dismiss(PANELS)
    }
    ActionRow(label ?: command.label, icon = command.icon, enabled = command.enabled,
        checked = command.checked, destructive = command.danger) {
        if (command.danger) confirm = true else run()
    }
    if (confirm) Decision(command.label, core.selection.value.name, command.label, { confirm = false }) {
        confirm = false
        run()
    }
}
