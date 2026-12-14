//! Android asks for compact windows. Never transfer raw recordings, whole songs or unbounded waveforms.
use super::Sources;
use crate::wire::Writer;

const PEAKS: usize = 96;

fn bucket(peaks: &[f32], index: usize, count: usize) -> u8 {
    // At most eight samples per displayed bar; the core's worker already reduced the audio to display columns.
    let first = index * peaks.len() / count;
    let last = (index + 1) * peaks.len() / count;
    let stride = (last - first).div_ceil(8).max(1);
    let held = peaks[first..last].iter().step_by(stride).copied().fold(0.0, f32::max);
    (held.clamp(0., 1.) * 255.).round() as u8
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let timeline = sources.host.core.timeline();
    let model = timeline.model();
    let sound = &model.audio;
    let window = sources.state.sound;
    let open = window.rows > 0;
    let tracks = if open { &sound.tracks[..] } else { &[][..] };
    let selected = sound.clip.as_deref().and_then(|id| if open { sound.clip(id).map(|(track, _)| track) } else { None })
        .or_else(|| tracks.iter().find(|row| Some(row.id.as_str()) == sound.track.as_deref()))
        .or_else(|| tracks.first());
    let clips = selected.map_or(&[][..], |track| track.clips.as_slice());
    let track_start = (window.first_row as usize).min(tracks.len().saturating_sub(1));
    let clip_start = (window.first_frame as usize).min(clips.len().saturating_sub(1));
    let shown_tracks = &tracks[track_start..(track_start + window.rows as usize).min(tracks.len())];
    let shown_clips = &clips[clip_start..(clip_start + window.frames as usize).min(clips.len())];
    let identity = model.identity.filter(|_| open);
    writer.root("Sound")
        .u64("document", identity.map_or(0, |id| id.document.get()))
        .u64("lineage", identity.map_or(0, |id| id.lineage))
        .u64("revision", identity.map_or(0, |id| id.revision))
        .bool("ready", open && timeline.projection_current())
        .bool("open", open).bool("importing", sound.importing).bool("scrub", open && sound.scrub_sound)
        .str("track", selected.map_or("", |row| row.id.as_str()))
        .str("clip", sound.clip.as_deref().filter(|_| open).unwrap_or_default())
        .f64("end", if open { sound.end } else { 0. })
        .u32("track_count", tracks.len() as u32).u32("track_start", track_start as u32)
        .list("tracks", shown_tracks.len(), |index, rec| {
            let track = &shown_tracks[index];
            rec.str("id", &track.id).str("name", &track.name).f64("gain", track.gain)
                .bool("muted", track.mute).bool("solo", track.solo).u32("count", track.clips.len() as u32);
        })
        .u32("clip_count", clips.len() as u32).u32("clip_start", clip_start as u32)
        .list("clips", shown_clips.len(), |index, rec| {
            let clip = &shown_clips[index];
            let peaks = clip.bars.as_ref().map_or(&[][..], |bars| bars.peaks.as_ref());
            let count = PEAKS.min(peaks.len());
            rec.str("id", &clip.id).str("name", &clip.name).f64("gain", clip.gain)
                .f64("start", clip.start).f64("duration", clip.duration)
                .list("peaks", count, |i, bar| { bar.u8("level", bucket(peaks, i, count)); });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn waveform_work_is_bounded_and_handles_short_clips() {
        assert_eq!(bucket(&[0.5], 0, 1), 128);
        assert_eq!(bucket(&[-2., 0.6, 2.], 0, 1), 255);
        let recording = vec![1.; 10_000_000];
        for i in 0..PEAKS { assert_eq!(bucket(&recording, i, PEAKS), 255); }
    }
}
