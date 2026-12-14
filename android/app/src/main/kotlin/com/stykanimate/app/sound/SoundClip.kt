package com.stykanimate.app.sound

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.engine.generated.Sound
import com.stykanimate.engine.generated.SoundClip
import com.stykanimate.engine.generated.SoundTrack
import java.util.Locale
import kotlin.math.max
import kotlin.math.roundToInt

internal fun percent(gain: Double): String = "${(gain * 100).roundToInt()}%"
internal fun seconds(value: Double): String = String.format(Locale.ROOT, "%.3f", value).trimEnd('0').trimEnd('.')

/** Commit only once on release so a volume gesture is one Undo step, not a hundred edits. */
@Composable
internal fun Volume(label: String, gain: Double, enabled: Boolean, commit: (Double) -> Unit) {
    var percentage by remember(gain) { mutableFloatStateOf((gain * 100.0).toFloat().coerceIn(0f, 400f)) }
    val colors = StykTheme.colors
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), style = StykType.caption, color = colors.text2)
        Text("${percentage.roundToInt()}%", style = StykType.number, color = colors.text1)
    }
    Slider(percentage, { percentage = it.roundToInt().toFloat() }, Modifier.fillMaxWidth().semantics { contentDescription = label },
        enabled = enabled, valueRange = 0f..400f,
        onValueChangeFinished = { commit(percentage.toDouble() / 100) },
        colors = SliderDefaults.colors(thumbColor = colors.accentStrong, activeTrackColor = colors.accent, inactiveTrackColor = colors.line2))
}

@Composable
internal fun SoundOverview(view: Sound) {
    val core = LocalCore.current
    val position = core.playhead.value
    val colors = StykTheme.colors
    val label = text("audioTimeline.audioTimelinePosition")
    val fps = position.fps.coerceAtLeast(1.0)
    val stop = (position.total - 1).coerceAtLeast(0)
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Slider(position.tick.toFloat().coerceIn(0f, stop.toFloat()), { core.seek(it.roundToInt().toDouble()) },
            Modifier.weight(1f).semantics { contentDescription = label },
            valueRange = 0f..max(1, stop).toFloat(), enabled = stop > 0 && !position.playing && view.ready,
            colors = SliderDefaults.colors(thumbColor = colors.accentStrong, activeTrackColor = colors.accent, inactiveTrackColor = colors.line2))
        Text(seconds(position.tick / fps) + " / " + seconds(position.total / fps) + " s", style = StykType.number, color = colors.text2)
    }
}

@Composable
internal fun ClipCard(view: Sound, track: SoundTrack, clip: SoundClip, editable: Boolean) {
    val core = LocalCore.current
    val position = core.playhead.value
    val fps = position.fps.coerceAtLeast(1.0)
    val play = position.tick / fps
    val colors = StykTheme.colors
    val chosen = view.clip == clip.id || view.clipCount == 1
    val shape = RoundedCornerShape(StykRadius.md)
    val name = clip.name.ifBlank { text("audioTimeline.clip") }
    val select = {
        core.mix(view, 2, track.id, clip.id)
        if (!position.playing && clip.start * fps < position.total) core.seek((clip.start * fps).roundToInt().toDouble())
    }
    Column(Modifier.fillMaxWidth().clip(shape).background(colors.well).padding(10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        Column(Modifier.fillMaxWidth().press(select, null, view.ready, name).padding(4.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(name, Modifier.weight(1f), style = StykType.button, maxLines = 1, overflow = TextOverflow.Ellipsis, color = colors.text1)
                Text(seconds(clip.start) + " – " + seconds(clip.start + clip.duration) + " s", style = StykType.number, color = colors.text2)
            }
            Canvas(Modifier.fillMaxWidth().height(54.dp).padding(vertical = 6.dp)) {
                val center = size.height / 2f
                drawLine(colors.lineControl, Offset(0f, center), Offset(size.width, center))
                val dx = size.width / clip.peaks.size.coerceAtLeast(1)
                clip.peaks.forEachIndexed { index, peak ->
                    val x = (index + .5f) * dx
                    val amplitude = (center * peak.level / 255f).coerceIn(1f, center)
                    drawLine(if (track.muted) colors.lineControl else colors.sound, Offset(x, center - amplitude),
                        Offset(x, center + amplitude), strokeWidth = (dx * .67f).coerceAtLeast(1f))
                }
                if (clip.duration > 0 && play >= clip.start && play <= clip.start + clip.duration) {
                    val x = ((play - clip.start) / clip.duration).toFloat() * size.width
                    drawLine(colors.accentStrong, Offset(x, 0f), Offset(x, size.height), strokeWidth = 2.dp.toPx())
                }
            }
        }
        if (!chosen) return@Column
        var remove by remember { mutableStateOf(false) }
        var entry by remember(clip.start) { mutableStateOf(seconds(clip.start)) }
        val at = entry.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it.isFinite() && it in 0.0..86400.0 }
        fun act(code: Int, amount: Double = 0.0, destination: String = "") =
            core.mix(view, code, track.id, clip.id, amount, destination)
        fun applyTime() { if (editable && at != null) act(8, at) }
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            IconButton("previous", text("onionControls.previous"), { act(8, (clip.start - 1 / fps).coerceAtLeast(0.0)) },
                enabled = editable && clip.start > 0)
            TextEntry(entry, { entry = it }, text("audioTimeline.startSeconds"), Modifier.weight(1f), maxLength = 12,
                onDone = ::applyTime, trailing = {
                    IconButton("check", text("common.apply"), ::applyTime, enabled = editable && at != null && at != clip.start)
                })
            IconButton("next", text("tutorials.next"), { act(8, clip.start + 1 / fps) },
                enabled = editable && clip.start + 1 / fps <= 86400.0)
        }
        Volume(text("audioTimeline.clipVolume"), clip.gain, editable) { act(9, it) }
        // A nested horizontal scroller here prevented accessibility scroll-to from
        // revealing the split action in the sheet on compact displays. Reflow instead.
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WordButton(text("audioTimeline.splitAtPlayhead"), { act(10) }, icon = "split",
                enabled = editable && play > clip.start && play < clip.start + clip.duration)
            IconButton("duplicate", text("audioTimeline.duplicateAudioClip"), { act(11) }, enabled = editable)
            IconButton("trash", text("audioTimeline.deleteAudioClip"), { remove = !remove }, enabled = editable)
        }
        if (remove) DeleteAudio(name, editable, { remove = false }) { act(12) }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WordButton(text("audioTimeline.moveAudioToNewTrack"), { act(15) }, icon = "plus", enabled = editable)
            view.tracks.filter { it.id != track.id }.forEach { to ->
                WordButton(to.name, { act(15, destination = to.id) }, icon = "arrow-right", enabled = editable)
            }
        }
    }
}
