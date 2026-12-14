package com.stykanimate.app.sound

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.stykanimate.app.core.CoreConnection
import com.stykanimate.app.core.LocalCore
import com.stykanimate.app.core.text
import com.stykanimate.app.design.CommandIconButton
import com.stykanimate.app.design.IconButton
import com.stykanimate.app.design.StykRadius
import com.stykanimate.app.design.StykSheet
import com.stykanimate.app.design.StykTheme
import com.stykanimate.app.design.StykType
import com.stykanimate.app.design.SwitchRow
import com.stykanimate.app.design.TextEntry
import com.stykanimate.app.design.WordButton
import com.stykanimate.app.design.press
import com.stykanimate.app.shell.LocalOverlays
import com.stykanimate.app.shell.LocalWindowLayout
import com.stykanimate.app.shell.Overlay
import com.stykanimate.engine.generated.Sound
import com.stykanimate.engine.generated.SoundTrack
import com.stykanimate.engine.generated.soundAction
import com.stykanimate.engine.generated.soundWindow

internal const val SOUND = "sound"
private const val PAGE = 6

/** Address the command to the revision that actually drew the tapped track. */
internal fun CoreConnection.mix(
    view: Sound,
    action: Int,
    track: String = view.track,
    clip: String = "",
    amount: Double = 0.0,
    label: String = "",
) {
    if (!view.ready || !view.open || view.document == 0L) return
    send { soundAction(view.document, view.lineage, view.revision, action, track, clip, amount, label) }
}

@Composable
fun SoundHost() {
    val overlays = LocalOverlays.current
    val current = overlays.open.lastOrNull { it is Overlay.Sheet && it.key == SOUND } as Overlay.Sheet?
    StykSheet(
        visible = current != null,
        title = text("audioTimeline.audioTimeline"),
        onDismiss = { overlays.dismiss(SOUND) },
        placement = LocalWindowLayout.current.sheetPlacement,
        actions = { CommandIconButton("undo"); CommandIconButton("play") },
    ) {
        if (current != null) Mixer(current.argument == "import")
    }
}

@Composable
internal fun Mixer(askForFile: Boolean = false) {
    val core = LocalCore.current
    val document = core.documents.value.active
    var tracks by rememberSaveable(document) { mutableIntStateOf(0) }
    var clips by rememberSaveable(document) { mutableIntStateOf(0) }
    var requested by rememberSaveable { mutableStateOf(false) }
    DisposableEffect(core) { onDispose { core.send { soundWindow(0, 0, 0, 0) } } }
    LaunchedEffect(core, document, tracks, clips) {
        core.send { soundWindow(tracks, PAGE, clips, PAGE) }
    }
    val view = core.sound.value
    if (!view.open || view.document != document || document == 0L) return
    LaunchedEffect(view.ready, view.document, askForFile) {
        if (askForFile && view.ready && !requested && !view.importing) {
            requested = true
            core.mix(view, 0)
        }
    }
    val colors = StykTheme.colors
    val editable = view.ready && !view.importing && !core.playhead.value.playing
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (view.trackCount == 0 && !view.importing) {
            Text(text("audioTimeline.addMusicDialogueOrSoundEffects"), color = colors.text2, style = StykType.body)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WordButton(
                text(if (view.importing) "audioTimeline.importing" else "audioTimeline.importAudio"),
                { core.mix(view, 0) }, Modifier.weight(1f), icon = "music", ink = true, enabled = editable,
            )
            WordButton(text("audioTimeline.newTrack"), {
                val nextPage = view.trackCount / PAGE * PAGE
                core.mix(view, 1)
                tracks = nextPage
                clips = 0
            }, Modifier.weight(1f), icon = "plus", enabled = editable)
        }
        if (view.trackCount != 0) {
            SoundOverview(view)
            PageHeader(text("audioTimeline.track"), view.trackStart, view.trackCount) { tracks = it; clips = 0 }
            view.tracks.forEach { track ->
                key(track.id) {
                    val chosen = view.track == track.id
                    val shape = RoundedCornerShape(StykRadius.md)
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 52.dp).clip(shape)
                            .background(if (chosen) colors.accentSoft else colors.well)
                            .semantics { selected = chosen }.press({ core.mix(view, 2, track.id); clips = 0 }, null, editable, track.name)
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Box(Modifier.background(if (track.muted) colors.lineControl else colors.sound, RoundedCornerShape(6.dp))
                            .padding(horizontal = 8.dp, vertical = 5.dp)) {
                            Text(if (track.muted) text("audioTimeline.m") else if (track.solo) text("audioTimeline.s") else track.count.toString(),
                                style = StykType.button, color = colors.surface)
                        }
                        Text(track.name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis,
                            style = StykType.button, color = if (chosen) colors.accentText else colors.text1)
                        Text(percent(track.gain), style = StykType.body, color = colors.text2)
                    }
                    if (chosen) {
                        TrackTools(view, track, editable)
                        PageHeader(text("audioTimeline.clip"), view.clipStart, view.clipCount) { clips = it }
                        view.clips.forEach { clip ->
                            key(clip.id) { ClipCard(view, track, clip, editable) }
                        }
                    }
                }
            }
        }
        if (view.end > 0) {
            WordButton(text("audioTimeline.extendAnimationToAudio"), { core.mix(view, 13) },
                Modifier.fillMaxWidth(), icon = "frame", enabled = editable)
        }
        SwitchRow(text("audioTimeline.hearAudioWhileScrubbing"), view.scrub,
            { core.mix(view, 14, amount = if (it) 1.0 else 0.0) }, enabled = view.ready)
    }
}

@Composable
private fun TrackTools(view: Sound, track: SoundTrack, editable: Boolean) {
    val core = LocalCore.current
    var rename by rememberSaveable { mutableStateOf(false) }
    var name by rememberSaveable(track.name) { mutableStateOf(track.name) }
    var remove by rememberSaveable { mutableStateOf(false) }
    val change = {
        if (name.isNotBlank() && editable) {
            core.mix(view, 3, label = name)
            rename = false
        }
    }
    Column(Modifier.padding(horizontal = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (rename) {
            TextEntry(name, { name = it }, text("audioTimeline.audioTrackName"), maxLength = 100,
                onDone = change, focus = true, trailing = {
                    IconButton("check", text("common.apply"), change, enabled = name.isNotBlank() && editable)
                })
        }
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(5.dp)) {
            WordButton(text("audioTimeline.mute"), { core.mix(view, 5, amount = if (track.muted) 0.0 else 1.0) },
                ink = track.muted, enabled = editable)
            WordButton(text("audioTimeline.solo"), { core.mix(view, 6, amount = if (track.solo) 0.0 else 1.0) },
                ink = track.solo, enabled = editable)
            WordButton(text("common.rename"), { rename = !rename }, enabled = editable)
            IconButton("trash", text("audioTimeline.deleteAudioTrack"), { remove = !remove }, enabled = editable)
        }
        if (remove) DeleteAudio(track.name, editable, { remove = false }) { core.mix(view, 7) }
        Volume(text("audioTimeline.trackVolume"), track.gain, editable) { core.mix(view, 4, amount = it) }
    }
}

@Composable
internal fun DeleteAudio(name: String, editable: Boolean, cancel: () -> Unit, remove: () -> Unit) {
    Column(Modifier.fillMaxWidth()) {
        Text(text("common.delete") + " “" + name + "”?", style = StykType.body, color = StykTheme.colors.danger)
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            WordButton(text("common.cancel"), cancel, Modifier.weight(1f))
            WordButton(text("common.delete"), { cancel(); remove() }, Modifier.weight(1f), icon = "trash", enabled = editable)
        }
    }
}

@Composable
private fun PageHeader(name: String, start: Int, count: Int, move: (Int) -> Unit) {
    if (count < 1) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(if (count > PAGE) "$name  ${start + 1}–${minOf(start + PAGE, count)} / $count" else "$name · $count",
            Modifier.weight(1f), style = StykType.button, color = StykTheme.colors.text2)
        if (count > PAGE) {
            IconButton("chevron-left", text("onionControls.previous"), { move((start - PAGE).coerceAtLeast(0)) }, enabled = start > 0)
            IconButton("chevron-right", text("tutorials.next"), { move(start + PAGE) }, enabled = start + PAGE < count)
        }
    }
}
