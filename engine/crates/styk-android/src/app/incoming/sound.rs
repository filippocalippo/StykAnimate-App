//! Address mixer actions to the exact document/selection that produced their button.
use super::{Turn, unknown};
use crate::app::state::Window;
use crate::wire::Read;
use styk_core::commands::Command;
use styk_core::timeline::{Edit, Event, audio::{Edit as Audio, Lane}};

fn send(turn: &mut Turn, edit: Audio) {
    turn.host.send(Command::Timeline(Event::Edit(Edit::Audio(edit))));
}

fn action(lane: &Lane, op: u8, track: String, clip: String, amount: f64, text: &str) -> Option<Audio> {
    if !amount.is_finite() { return None; }
    let valid_track = !track.is_empty() && lane.tracks.iter().any(|row| row.id == track);
    let at = (!clip.is_empty()).then(|| lane.clip(&clip)).flatten();
    let valid_clip = at.is_some_and(|(row, _)| row.id == track);
    let row = |name, gain, mute, solo| Some(Audio::Track { id: track.clone(), name, gain, mute, solo });
    let gain = (0.0..=4.0).contains(&amount);
    let flag = matches!(amount, 0. | 1.);
    Some(match op {
        0 if !lane.importing && (track.is_empty() || valid_track) => Audio::Import {
            path: None, track: valid_track.then_some(track), start: None,
        },
        1 => Audio::AddTrack,
        2 if valid_track && (clip.is_empty() || valid_clip) => Audio::Select {
            clip: (!clip.is_empty()).then_some(clip), track: Some(track),
        },
        3 if valid_track && !text.trim().is_empty() && text.chars().count() <= 100 => return row(Some(text.trim().to_owned()), None, None, None),
        4 if valid_track && gain => return row(None, Some(amount), None, None),
        5 if valid_track && flag => return row(None, None, Some(amount != 0.), None),
        6 if valid_track && flag => return row(None, None, None, Some(amount != 0.)),
        7 if valid_track => Audio::DeleteTrack { id: track },
        8 if valid_clip && (0.0..=86400.).contains(&amount) => Audio::Move { id: clip, start: amount, track: None },
        9 if valid_clip && gain => Audio::Gain { id: clip, gain: amount },
        10 if valid_clip => Audio::Split { id: clip },
        11 if valid_clip => Audio::Duplicate { id: clip },
        12 if valid_clip => Audio::Delete { id: clip },
        13 if lane.end > 0. => Audio::Fit,
        14 if flag => Audio::ScrubSound(amount != 0.),
        15 if valid_clip && text != track && (text.is_empty() || lane.tracks.iter().any(|row| row.id == text)) => Audio::Move {
            id: clip, start: at?.1.start, track: Some(text.to_owned()),
        },
        _ => return None,
    })
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "SoundWindow" => {
            let (first_row, rows) = (read.u32("track_start")?, read.u32("tracks")?.min(12));
            let (first_frame, frames) = (read.u32("clip_start")?, read.u32("clips")?.min(12));
            turn.state.sound = Window { first_row, rows, first_frame, frames };
            send(turn, Audio::Open(rows != 0));
        }
        "SoundAction" => {
            let (document, lineage, revision) = (read.u64("document")?, read.u64("lineage")?, read.u64("revision")?);
            let op = read.u8("action")?;
            let track = read.str("track")?.to_owned();
            let clip = read.str("clip")?.to_owned();
            let amount = read.f64("amount")?;
            let text = read.str("label")?;
            let core = &turn.host.core;
            let timeline = core.timeline();
            if turn.state.sound.rows == 0 || !timeline.projection_current()
                || !timeline.model().identity.is_some_and(|id| id.document.get() == document && id.lineage == lineage && id.revision == revision)
                || !core.documents.active().is_some_and(|doc| doc.id().get() == document && doc.lineage() == lineage && doc.revision() == revision)
            { return Ok(()); }
            if let Some(edit) = action(&timeline.model().audio, op, track, clip, amount, text) { send(turn, edit); }
        }
        _ => return Err(unknown("sound", message)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_core::timeline::audio::{Track, Clip};

    #[test]
    fn clips_cannot_mutate_another_track_or_receive_invalid_levels() {
        let clip = Clip { id: "c".into(), name: "beat".into(), start: 0.75, duration: 2., gain: 1., bars: None };
        let row = Track { id: "a".into(), name: "Music".into(), gain: 1., mute: false, solo: false, clips: vec![clip] };
        let other = Track { id: "b".into(), name: "Cues".into(), clips: vec![], ..row.clone() };
        let lane = Lane { tracks: vec![row, other], end: 2.75, ..Default::default() };
        assert_eq!(action(&lane, 9, "a".into(), "c".into(), 1.5, ""), Some(Audio::Gain { id: "c".into(), gain: 1.5 }));
        assert_eq!(action(&lane, 15, "a".into(), "c".into(), 0., "b"), Some(Audio::Move { id: "c".into(), start: 0.75, track: Some("b".into()) }));
        assert!(action(&lane, 12, "b".into(), "c".into(), 0., "").is_none());
        for value in [-1.,5.,f64::INFINITY,f64::NAN] {
            assert!(action(&lane, 9, "a".into(), "c".into(), value, "").is_none());
        }
    }
}
