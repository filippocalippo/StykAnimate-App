//! Block 21: the frames strip (the Simple timeline's cards) in the window of frames the screen shows. No messages: the
//! window is the timeline's (`TimelineWindow`).

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "strip",
    block: 21,
    doc: "The frames strip: the Simple timeline's cards (the scene's frames) that reach into the timeline window's frames.",
    section: Some("Strip"),
    records: &[
        Record {
            name: "Strip",
            doc: "The cards in the timeline window's frames, in order.",
            fields: &[
                f("count", U32, "Cards in the whole animation."),
                f("cards", List("StripCard"), "The cards that reach into the window's frames."),
            ],
        },
        Record {
            name: "StripCard",
            doc: "One card: a frame of the scene and the frames it holds.",
            fields: &[
                f("index", U32, "Its place among all the cards, from 0 (the number it shows is one more)."),
                f("tick", U32, "Its first frame."),
                f("end", U32, "The frame after its last."),
            ],
        },
    ],
    messages: &[],
};
