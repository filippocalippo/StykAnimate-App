package com.stykanimate.app.timeline

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.LocalHaptics
import com.stykanimate.app.design.NumberPad
import com.stykanimate.app.design.PadPreset
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.WordButton
import com.stykanimate.engine.generated.StripCard
import com.stykanimate.engine.generated.Timeline

/** Display ticks to the animator as 1…N. Internally the last bound is always exclusive. */
@Composable
internal fun previewLabel(start: Int, end: Int): String =
    if (end == start + 1) text("filmstrip.card", "frame" to end)
    else text("layerTimeline.framesRange", "first" to start + 1, "last" to end)

/**
 * Simple-mode selections store the ticks at which cards *start*: the last card can hold for seconds.
 * If its endpoint is outside the current prefetch window, don't silently truncate that last hold.
 */
internal fun selectedPreview(sheet: Timeline, cards: List<StripCard>, current: FrameTarget): IntRange? {
    val first = sheet.selectionStart
    val last = sheet.selectionEnd
    if (first < 0 || last < first || last >= sheet.total) return null
    if (sheet.advanced) return first..last
    val end = if (current.tick == last) current.end else cards.atTick(last)?.takeIf { it.tick == last }?.end
    return end?.let { first until it }
}

@Composable
internal fun durationLabel(ticks: Int): String {
    val unit = if (ticks == 1) text("filmstrip.frameBar").lowercase() else text("motionPathControls.frames")
    return "$ticks $unit"
}

private enum class Bound { Start, End }

/** Two lines keep the actual frame number readable in long locales and at large font scales. */
@Composable
private fun Endpoint(label: String, frame: Int, modifier: Modifier, onClick: () -> Unit) {
    val colors = StykTheme.colors
    Column(
        modifier.clip(RoundedCornerShape(14.dp)).background(colors.well)
            .clickable(role = Role.Button, onClick = onClick).padding(horizontal = 8.dp, vertical = 10.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(label, color = colors.text2, style = StykType.caption)
        Text(frame.toString(), color = colors.text1, style = StykType.chipValue)
    }
}

/** Previewing part of a scene changes transport only. Full animation resets, rather than pinning an old end. */
@Composable
internal fun PlaybackRangeEditor(target: FrameTarget, back: () -> Unit, close: () -> Unit) {
    val core = LocalCore.current
    val sheet = core.timeline.value
    val haptics = LocalHaptics.current
    val colors = StykTheme.colors
    var first by remember(target) { mutableIntStateOf(sheet.playbackStart + 1) }
    var last by remember(target) { mutableIntStateOf(sheet.playbackEnd.coerceIn(1, sheet.total)) }
    var input by remember(target) { mutableStateOf<Bound?>(null) }
    val startLabel = text("timeline.playbackRangeFrom")
    val endLabel = text("timeline.playbackRangeTo")
    val active = input
    key(active) {
        if (active == null) {
            val selection = selectedPreview(sheet, core.strip.value.cards, target)
            val loop = core.playhead.value.looping
            val looping = core.command("toggle-loop")
            Text(text("timeline.playbackRangeTotal", "total" to sheet.total), style = StykType.caption, color = colors.text2)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Endpoint(startLabel, first, Modifier.weight(1f).testTag("preview-from")) { input = Bound.Start }
                Endpoint(endLabel, last, Modifier.weight(1f).testTag("preview-to")) { input = Bound.End }
            }
            val cardTitle = text("filmstrip.card", "frame" to (target.index + 1)) + " · " + durationLabel(target.hold)
            ActionRow("frame", cardTitle, "preview-card") {
                first = target.tick + 1
                last = target.end
            }
            if (selection != null && selection != (target.tick until target.end)) {
                val title = text("timeline.playbackRangeSelection") + " · " + previewLabel(selection.first, selection.last + 1)
                ActionRow("frame", title, "preview-selection") {
                    first = selection.first + 1
                    last = selection.last + 1
                }
            }
            ActionRow("frame", text("timeline.playbackRangeEntire"), "preview-entire", enabled = first != 1 || last != sheet.total) {
                first = 1
                last = sheet.total
            }
            ActionRow(if (loop) "check" else "loop", text("timeline.loop"), "preview-loop", enabled = looping.enabled) {
                core.run("toggle-loop")
            }
            WordButton(text("timeline.playbackRangeApply"), {
                if (target.preview(core, first - 1, last)) haptics.confirm() else haptics.reject()
                close()
            }, Modifier.fillMaxWidth().testTag("preview-apply"), ink = true)
            WordButton(text("common.cancel"), back, Modifier.fillMaxWidth())
        } else {
            var invalid by remember { mutableStateOf(false) }
            val current = (core.playhead.value.tick.toInt() + 1).coerceIn(1, sheet.total)
            if (invalid) Text("1 – ${sheet.total}", color = colors.danger, style = StykType.body)
            NumberPad(
                if (active == Bound.Start) startLabel else endLabel,
                (if (active == Bound.Start) first else last).toString(),
                onDone = { n ->
                    if (n !in 1.0..sheet.total.toDouble() || n != n.toInt().toDouble()) invalid = true
                    else {
                        if (active == Bound.Start) {
                            first = n.toInt()
                            last = maxOf(first, last)
                        } else {
                            last = n.toInt()
                            first = minOf(first, last)
                        }
                        input = null
                    }
                },
                okLabel = text("common.done"), allowNegative = false,
                presets = listOf(1, current, sheet.total).distinct().map { PadPreset(it.toString(), it.toDouble()) },
            )
            WordButton(text("common.cancel"), { input = null }, Modifier.fillMaxWidth())
        }
    }
}
