//! Reads a media file back with the phone's own extractor: its tracks, their formats, how many samples each holds and
//! over what time. The phone tests check an export with it (the frame count, the duration, the sound track); a tool can
//! report a file a person sent with it.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;

use super::media::{self, key, Extractor};

/// One track of a file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub media_type: String,
    /// The duration the container states, in microseconds.
    pub duration_us: Option<i64>,
    pub samples: u64,
    pub key_frames: u64,
    pub first_us: Option<i64>,
    pub last_us: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    pub color_standard: Option<i32>,
    pub color_range: Option<i32>,
    /// The extractor's whole description of the track.
    pub format: String,
}

impl Track {
    pub fn is_video(&self) -> bool {
        self.media_type.starts_with("video/")
    }

    pub fn is_audio(&self) -> bool {
        self.media_type.starts_with("audio/")
    }
}

/// The tracks of the file at `path`, every sample counted.
pub fn inspect(path: &Path) -> Result<Vec<Track>, String> {
    let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut extractor = Extractor::open(file.as_raw_fd(), length)?;
    let mut tracks: Vec<Track> = (0..extractor.tracks())
        .map(|index| {
            let format = extractor.track_format(index).unwrap_or_default();
            Track {
                media_type: format.string(key::MIME).unwrap_or_default(),
                duration_us: format.i64(key::DURATION),
                width: format.i32(key::WIDTH),
                height: format.i32(key::HEIGHT),
                sample_rate: format.i32(key::SAMPLE_RATE),
                channels: format.i32(key::CHANNEL_COUNT),
                color_standard: format.i32(key::COLOR_STANDARD),
                color_range: format.i32(key::COLOR_RANGE),
                format: format.describe(),
                ..Track::default()
            }
        })
        .collect();
    for index in 0..tracks.len() {
        extractor.select(index)?;
    }
    while let Some((index, time, flags)) = extractor.sample() {
        if let Some(track) = tracks.get_mut(index) {
            track.samples += 1;
            if flags & media::FLAG_KEY_FRAME != 0 {
                track.key_frames += 1;
            }
            track.first_us = Some(track.first_us.map_or(time, |first| first.min(time)));
            track.last_us = Some(track.last_us.map_or(time, |last| last.max(time)));
        }
        if !extractor.advance() {
            break;
        }
    }
    Ok(tracks)
}
