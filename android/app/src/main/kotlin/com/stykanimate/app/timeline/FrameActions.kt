package com.stykanimate.app.timeline

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.NumberPad
import com.stykanimate.app.design.PadPreset
import com.stykanimate.app.design.Segmented
import com.stykanimate.app.design.StykIcon
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykSize
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import kotlin.math.roundToInt

private enum class Page { Menu, Hold, Seek, Fps, Delete, Preview, Select }

/** A single frame sheet above the editor, opened from the full-size frame button or by holding a card. */
@Composable
fun FrameActionsHost() {
    CellActionsHost()
    val overlays = LocalOverlays.current
    val sheet = overlays.open.firstOrNull { it.key == FRAME_SHEET } as? Overlay.Sheet ?: return
    val target = remember(sheet) { FrameTarget.decode(sheet.argument.substringBefore('|')) }
    val core = LocalCore.current
    val timeline = core.timeline.value
    fun close() = overlays.dismiss(FRAME_SHEET)
    if (target == null || !target.current(timeline)) {
        LaunchedEffect(sheet) { close() }
        return
    }
    val haptics = LocalHaptics.current
    var page by remember(sheet) {
        mutableStateOf(when (sheet.argument.substringAfter('|', "")) {
            "delete" -> Page.Delete
            "timeline-go-to-frame" -> Page.Seek
            "timeline-set-fps" -> Page.Fps
            "timeline-playback-range" -> Page.Preview
            else -> Page.Menu
        })
    }
    var hold by remember(target) { mutableIntStateOf(target.hold) }
    val label = text("filmstrip.frameOf", "frame" to (target.index + 1), "total" to core.editor.value.frames)
    val holdLabel = text("inspectorView.duration")
    val fpsLabel = text("playback.frameRate")
    val seekLabel = text("timeline.goToFrame")
    val delete = text("sheetFilmstrip.removeSceneFrames")
    val frameRange = text("layerTimeline.scene") + " · " + previewLabel(target.tick, target.end)
    val colors = StykTheme.colors

    fun commit(op: CardAction) {
        if (target.send(core, op, if (op == CardAction.Hold) hold else 0)) haptics.confirm() else haptics.reject()
        close()
    }

    StykSheet(
        visible = true,
        title = when (page) {
            Page.Menu -> label
            Page.Hold -> holdLabel
            Page.Seek -> seekLabel
            Page.Fps -> fpsLabel
            Page.Delete -> delete
            Page.Preview -> text("timeline.playbackRange")
            Page.Select -> text("export.range")
        },
        onDismiss = ::close,
        modifier = Modifier.testTag(FRAME_SHEET),
        placement = LocalWindowLayout.current.sheetPlacement,
        veil = true,
        actions = { IconButton("x", text("common.close"), ::close) },
    ) {
        key(page) {
            Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (page == Page.Preview) {
                    PlaybackRangeEditor(target, back = { page = Page.Menu }, close = ::close)
                } else if (page == Page.Menu) {
                    val enableHold = core.command(CardAction.Hold.command).enabled
                    Text(frameRange, style = StykType.caption, color = colors.text2)
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(colors.sunken).padding(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        IconButton("minus", text("filmstrip.fewer"), { hold--; haptics.tick() }, Modifier.testTag("hold-minus"), enableHold && hold > 1)
                        Column(
                            Modifier.weight(1f).heightIn(min = StykSize.touch)
                                .clickable(enabled = enableHold, role = Role.Button) { page = Page.Hold },
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                        ) {
                            Text(holdLabel, color = colors.text2, style = StykType.caption)
                            Text(durationLabel(hold), color = colors.text1, style = StykType.chipValue)
                        }
                        IconButton("plus", text("filmstrip.more"), { hold++; haptics.tick() }, Modifier.testTag("hold-plus"), enableHold && hold < MAX_HOLD)
                    }
                    if (hold != target.hold) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            WordButton(text("common.reset"), { hold = target.hold }, Modifier.weight(1f))
                            WordButton(text("common.apply"), { commit(CardAction.Hold) }, Modifier.weight(1f).testTag("hold-apply"), ink = true)
                        }
                    } else {
                        ActionRow("duplicate", text("common.duplicate"), "duplicate-frame", enabled = core.command("add-frame").enabled) {
                            commit(CardAction.Duplicate)
                        }
                        ActionRow("trash", delete, "delete-frame", danger = true, enabled = core.editor.value.frames > 1 && core.command("delete-frame").enabled) {
                            page = Page.Delete
                        }
                        // A landscape phone or a one-row preference hides the layer grid, never its editing tools.
                        if (timeline.advanced && core.stage.value.workspace == 0) {
                            val row = timeline.window.firstOrNull { it.kind != 1 && it.selected }
                                ?: timeline.window.firstOrNull { it.kind == 0 && it.id == timeline.activeLayer }
                            if (row != null) {
                                val name = text("layerTimeline.layerFrames") + " · " + row.name
                                ActionRow("layers", name, "edit-layer-frames") {
                                    val at = core.playhead.value.tick.toInt().coerceIn(target.tick, target.end - 1)
                                    val cell = CellTarget(target.document, target.lineage, target.revision, row.id, at)
                                    if (cell.current(core.timeline.value)) {
                                        cell.select(core)
                                        close()
                                        cell.show(overlays)
                                    }
                                }
                            }
                        }
                        ActionRow("frame", seekLabel, "seek-frame", enabled = core.command("timeline-go-to-frame").enabled) { page = Page.Seek }
                        val fps = text("app.valueFps", "value" to core.playhead.value.fps.roundToInt())
                        ActionRow("play", "$fpsLabel · $fps", "frame-rate", enabled = core.command("timeline-set-fps").enabled) { page = Page.Fps }
                        if (!timeline.advanced && core.editor.value.frames > 1 && core.command("timeline-select-card").enabled) {
                            ActionRow("frame", text("export.range"), "select-card-range") { page = Page.Select }
                        }
                        val rangeTitle = text("timeline.playbackRange") + " · " + previewLabel(timeline.playbackStart, timeline.playbackEnd)
                        ActionRow("loop", rangeTitle, "playback-range", enabled = core.command("timeline-playback-range").enabled) {
                            page = Page.Preview
                        }
                        val currentMode = if (timeline.advanced) "timeline-advanced" else "timeline-simple"
                        Segmented(
                            text("timeline.mode"),
                            listOf("timeline-simple" to text("timeline.simple"), "timeline-advanced" to text("timeline.advanced")),
                            currentMode,
                            onSelect = { mode ->
                                if (mode != currentMode && core.command(mode).enabled) { core.run(mode); close() }
                            },
                        )
                    }
                } else {
                    if (page == Page.Delete) {
                        Text(label, style = StykType.title, color = colors.text1)
                        Text(frameRange, style = StykType.body, color = colors.text2)
                        ActionRow("trash", delete, "confirm-delete", danger = true) { commit(CardAction.Delete) }
                    } else {
                        val max = when (page) {
                            Page.Select -> core.editor.value.frames
                            Page.Seek -> seekLimit(timeline.advanced, timeline.total)
                            Page.Fps -> 1000
                            else -> MAX_HOLD
                        }
                        val initial = when (page) {
                            Page.Select -> target.index + 1
                            Page.Seek -> core.playhead.value.tick.toInt() + 1
                            Page.Fps -> core.playhead.value.fps.roundToInt()
                            else -> hold
                        }
                        val presets = when (page) {
                            Page.Fps -> listOf(12, 24, 30, 60)
                            Page.Hold -> listOf(1, 2, 3, 6, 12)
                            // Never offer the ten-million-tick safety cap as a convenient jump.
                            Page.Seek -> listOf(1, timeline.total,
                                (initial + core.playhead.value.fps.roundToInt()).coerceIn(1, max))
                                .filter { it in 1..max }.distinct()
                            else -> listOf(1, max).distinct()
                        }
                        var invalid by remember { mutableStateOf(false) }
                        if (invalid) Text("1 – $max", color = colors.danger, style = StykType.body)
                        NumberPad(
                            if (page == Page.Select) text("timeline.playbackRangeTo") else label, initial.toString(),
                            onDone = { n ->
                                if (n !in 1.0..max.toDouble() || n != n.toInt().toDouble()) invalid = true
                                else if (target.current(core.timeline.value)) {
                                    when (page) {
                                        Page.Hold -> { hold = n.toInt(); page = Page.Menu }
                                        Page.Select -> {
                                            if (target.send(core, CardAction.SelectRange, n.toInt() - 1)) haptics.confirm() else haptics.reject()
                                            close()
                                        }
                                        Page.Seek -> { core.run("timeline-go-to-frame", n); close() }
                                        Page.Fps -> { core.run("timeline-set-fps", n); close() }
                                        else -> Unit
                                    }
                                }
                            },
                            okLabel = text("common.done"),
                            allowNegative = false,
                            presets = presets.map { PadPreset(it.toString(), it.toDouble()) },
                        )
                    }
                    WordButton(text("common.cancel"), { page = Page.Menu }, Modifier.fillMaxWidth().testTag("frame-cancel"))
                }
            }
        }
    }
}

@Composable
internal fun ActionRow(icon: String, label: String, tag: String, danger: Boolean = false, enabled: Boolean = true, action: () -> Unit) {
    val colors = StykTheme.colors
    val tint = if (danger) colors.danger else colors.text1
    Row(
        Modifier.fillMaxWidth().heightIn(min = StykSize.touch).testTag(tag).clip(RoundedCornerShape(14.dp))
            .alpha(if (enabled) 1f else 0.4f).background(colors.well).clickable(enabled = enabled, role = Role.Button, onClick = action)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        StykIcon(icon, tint = tint, size = 20.dp)
        Text(label, style = StykType.button, color = tint, modifier = Modifier.weight(1f))
    }
}
