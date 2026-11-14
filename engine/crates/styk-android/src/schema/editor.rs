//! Block 20: what the editor shows around the stage that no other part says. No messages.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "editor",
    block: 20,
    doc: "What the editor shows around the stage: whether Undo and Redo have something to do, the label beside the fingers while a drag acts, and the Simple timeline's frame on show.",
    section: Some("Editor"),
    records: &[Record {
        name: "Editor",
        doc: "The editor's chrome for the project in front.",
        fields: &[
            f("undo", Bool, "The project in front has something to undo."),
            f("redo", Bool, "It has something to redo: the phone's bar shows Redo only then."),
            f("gesture", Str, "What the drag under way does and by how much, in the interface's language (\"-44°\", \"Length 112\"); empty when nothing is dragged."),
            f("gesture_kind", U8, "0 none, 1 a joint turned, 2 stretched, 3 bent, 4 figures moved, 5 a figure turned and scaled."),
            f("gesture_x", F32, "Where the dragging pointer is, in the stage's logical pixels."),
            f("gesture_y", F32, ""),
            f("frame", U32, "The Simple timeline's card on show: its place among the cards, from 0."),
            f("frames", U32, "How many cards (the scene's frames) the animation has."),
            f("frame_tick", U32, "The card's first frame."),
            f("frame_end", U32, "The frame after the card's last: it holds `frame_end - frame_tick` frames."),
        ],
    }],
    messages: &[],
};
