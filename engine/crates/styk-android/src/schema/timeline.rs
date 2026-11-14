//! Block 5: the timeline's window.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "timeline",
    block: 5,
    doc: "The window of the timeline a screen shows: its rows, and their exposures within its frames.",
    section: Some("Timeline"),
    records: &[
        Record {
            name: "Timeline",
            doc: "The window of the timeline the screen asked for (`TimelineWindow`): its rows, and their exposures within its frames.",
            fields: &[
                f("document", U64, "0 for none."),
                f("rows", U32, "Rows in the whole sheet."),
                f("first_row", U32, "The window's first row."),
                f("first_frame", U32, "The window's first frame."),
                f("frames", U32, "The window's frames."),
                f("total", U32, "Frames in the animation."),
                f("active_layer", Str, ""),
                f("window", List("TimelineRow"), "The rows in the window, from `first_row`."),
            ],
        },
        Record {
            name: "TimelineRow",
            doc: "One row of the sheet.",
            fields: &[
                f("id", Str, "The layer's id."),
                f("name", Str, ""),
                f("kind", U8, "0 layer, 1 folder, 2 scene, 3 camera."),
                f("depth", U8, "Folders it is in."),
                f("locked", Bool, ""),
                f("hidden", Bool, ""),
                f("drawing", Bool, "A drawing layer."),
                f("selected", Bool, "One of the selected layers."),
                f("color", I32, "An index into the six layer colours, or -1."),
                f("version", U64, "Changes whenever anything the row shows changes."),
                f("cells", List("Exposure"), "Its exposures that reach into the window's frames."),
            ],
        },
        Record {
            name: "Exposure",
            doc: "A key and the frames it holds.",
            fields: &[f("tick", U32, "Its first frame."), f("end", U32, "The frame after its last."), f("empty", Bool, "A blank key."), f("tween", Bool, "It eases toward the next key.")],
        },
        Record {
            name: "TimelineWindow",
            doc: "The rows and frames of the timeline the screen shows: only those cross.",
            fields: &[f("first_row", U32, ""), f("rows", U32, ""), f("first_frame", U32, ""), f("frames", U32, "")],
        },
    ],
    messages: &["TimelineWindow"],
};
