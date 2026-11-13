//! The sound under the sheet (`audio-timeline.mjs`): its tracks with their names, volume, mute and solo, the clips on
//! them with their waveforms, the clip and track chosen, and what the person does to them.
//!
//! Times are seconds, as the document stores them. The waveform of a clip is drawn from bars the core makes on a worker
//! from the recording's peaks (`audio::waveform`), cached by everything that changes them.

use std::sync::Arc;

/// A track's height in the sheet and the drop row under the tracks (`audio-timeline.mjs` `ROW`, `DROP`), and the lane's
/// own toolbar (`TOOLBAR`).
pub const ROW: f64 = 64.;
pub const DROP: f64 = 38.;
pub const TOOLBAR: f64 = 36.;
/// The lane's height with no track: the empty state's invitation.
pub const EMPTY: f64 = 112.;

/// A clip's waveform: one bar per column, 0 to 1. Equal when it is the same set of bars (`id`), never by the values.
#[derive(Clone, Debug)]
pub struct Bars {
    pub id: u64,
    pub peaks: Arc<[f32]>,
}
impl PartialEq for Bars {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    /// The recording's name.
    pub name: String,
    pub start: f64,
    pub duration: f64,
    /// The clip's own volume (1 is 100 %).
    pub gain: f64,
    /// Its waveform, once made; the last one made stays while a newer one is on its way.
    pub bars: Option<Bars>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub gain: f64,
    pub mute: bool,
    pub solo: bool,
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lane {
    /// Under the sheet, or folded away (the header's Audio toggle).
    pub open: bool,
    pub tracks: Vec<Track>,
    /// The clip chosen, and the track new sound goes on.
    pub clip: Option<String>,
    pub track: Option<String>,
    /// Where the last clip ends, in seconds; the animation's length to fit it.
    pub end: f64,
    /// A recording being read and added.
    pub importing: bool,
    /// Short snippets play while the playhead is scrubbed (Options: Hear audio while scrubbing).
    pub scrub_sound: bool,
}

impl Lane {
    /// The lane's height under the sheet: its toolbar and its tracks with the drop row, or the empty invitation.
    pub fn height(&self) -> f64 {
        if !self.open {
            return 0.;
        }
        TOOLBAR + if self.tracks.is_empty() { EMPTY } else { self.tracks.len() as f64 * ROW + DROP }
    }
    pub fn clip(&self, id: &str) -> Option<(&Track, &Clip)> {
        self.tracks.iter().find_map(|track| track.clips.iter().find(|clip| clip.id == id).map(|clip| (track, clip)))
    }
}

/// What the person does to the sound.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// Show or fold the lane.
    Open(bool),
    /// Choose a recording (a file picker when `path` is `None`) and add it on `track` (a new one when `None`) at `start`
    /// seconds (the playhead when `None`).
    Import { path: Option<styk_services::files::FileTarget>, track: Option<String>, start: Option<f64> },
    AddTrack,
    DeleteTrack { id: String },
    /// A track's name, volume (1 is 100 %), mute or solo; what is `None` stays.
    Track { id: String, name: Option<String>, gain: Option<f64>, mute: Option<bool>, solo: Option<bool> },
    /// Choose a clip (and its track), or a track alone.
    Select { clip: Option<String>, track: Option<String> },
    /// A clip dragged to `start` seconds, onto `track` (a new track when `track` is `Some("")`).
    Move { id: String, start: f64, track: Option<String> },
    /// A clip's own volume.
    Gain { id: String, gain: f64 },
    /// Cut a clip at the playhead.
    Split { id: String },
    Duplicate { id: String },
    Delete { id: String },
    /// Make the animation as long as its sound.
    Fit,
    /// Hear audio while scrubbing.
    ScrubSound(bool),
}
