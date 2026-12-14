//! Block 18: the visible sound-mixing window. Audio samples never cross this boundary.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "sound",
    block: 18,
    doc: "Sound: track mixer, editable clips and compact peak envelopes.",
    section: Some("Sound"),
    records: &[
        Record {
            name: "Sound",
            doc: "One window of tracks and one of the chosen track's clips. Times in seconds.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("ready", Bool, "The sound belongs to this exact revision."),
                f("open", Bool, ""), f("importing", Bool, ""), f("scrub", Bool, ""),
                f("track", Str, "Effective track id."), f("clip", Str, "Selected clip id."),
                f("end", F64, "End of the last clip in seconds."),
                f("track_count", U32, ""), f("track_start", U32, ""), f("tracks", List("SoundTrack"), ""),
                f("clip_count", U32, ""), f("clip_start", U32, ""), f("clips", List("SoundClip"), ""),
            ],
        },
        Record {
            name: "SoundTrack", doc: "A row in the mixer.",
            fields: &[
                f("id", Str, ""), f("name", Str, ""), f("gain", F64, "Volume factor 0..4."),
                f("muted", Bool, ""), f("solo", Bool, ""), f("count", U32, "Number of clips."),
            ],
        },
        Record {
            name: "SoundClip", doc: "One recording placed on the timeline.",
            fields: &[
                f("id", Str, ""), f("name", Str, ""), f("gain", F64, ""),
                f("start", F64, ""), f("duration", F64, ""), f("peaks", List("SoundPeak"), "Bounded waveform."),
            ],
        },
        Record {
            name: "SoundPeak", doc: "A peak in the native waveform, zero to one.",
            fields: &[f("level", U8, "0..255")],
        },
        Record {
            name: "SoundWindow", doc: "Set the mixer window. Zero tracks releases it.",
            fields: &[f("track_start", U32, ""), f("tracks", U32, ""), f("clip_start", U32, ""), f("clips", U32, "")],
        },
        Record {
            name: "SoundAction", doc: "An addressed native audio edit; rejected if stale.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("action", U8, "0 import, 1 new track, 2 select, 3 rename, 4 volume, 5 mute, 6 solo, 7 delete track, 8 move, 9 clip volume, 10 split, 11 duplicate, 12 delete clip, 13 fit, 14 scrub, 15 move to another track."),
                f("track", Str, ""), f("clip", Str, ""), f("amount", F64, ""), f("label", Str, ""),
            ],
        },
    ],
    messages: &["SoundWindow", "SoundAction"],
};
