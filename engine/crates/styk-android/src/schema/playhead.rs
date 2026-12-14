//! Block 3: the frame on show and playback.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "playhead",
    block: 3,
    doc: "The frame on show and playback.",
    section: Some("Playhead"),
    records: &[
        Record {
            name: "Playhead",
            doc: "The frame on show and playback.",
            fields: &[
                f("document", U64, "The project the timeline shows, 0 for none."),
                f("tick", F64, "The frame on show (fractional while playing)."),
                f("total", U32, "Frames in the animation."),
                f("fps", F64, "Frames a second."),
                f("playing", Bool, ""),
                f("looping", Bool, ""),
                f("pending", Bool, "The timeline waits for the document."),
                f("shown_tick", F64, "The frame of the picture on the stage, or -1 before one."),
                f("shown_revision", U64, "The document revision that picture was painted from."),
                f("stage_ready", Bool, "The picture on the stage answers the newest demand."),
            ],
        },
        Record { name: "Seek", doc: "Moves the playhead to a frame.", fields: &[f("tick", F64, "")] },
        Record { name: "Play", doc: "Plays, or pauses while playing.", fields: &[] },
        Record { name: "PausePlayback", doc: "Pauses after queued gestures. Redundant system interruptions never resume playback.", fields: &[] },
    ],
    messages: &["Seek", "Play", "PausePlayback"],
};
