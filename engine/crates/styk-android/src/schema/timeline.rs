//! Block 5: timeline windows and addressed frame and layer actions.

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
                f("lineage", U64, "The active document incarnation."),
                f("revision", U64, "The document revision at publication."),
                f("ready", Bool, "The rows and cards belong to this exact revision."),
                f("advanced", Bool, "The layer sheet is the current timeline mode."),
                f("rows", U32, "Rows in the whole sheet."),
                f("first_row", U32, "The window's first row."),
                f("first_frame", U32, "The window's first frame."),
                f("frames", U32, "The window's frames."),
                f("total", U32, "Frames in the animation."),
                f("active_layer", Str, ""),
                f("selection_start", I32, "First selected tick or -1."),
                f("selection_end", I32, "Last selected tick, inclusive, or -1."),
                f("playback_start", U32, "First tick to play, zero-based."),
                f("playback_end", U32, "Exclusive end of playback; the total for an unrestricted project."),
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
                f("collapsed", Bool, "A folded folder."),
                f("selected", Bool, "One of the selected layers."),
                f("color", I32, "An index into the six layer colours, or -1."),
                f("version", U64, "Changes whenever anything the row shows changes."),
                f("cells", List("Exposure"), "Its exposures that reach into the window's frames."),
            ],
        },
        Record {
            name: "Exposure",
            doc: "A key and the frames it holds.",
            fields: &[f("tick", U32, "Its first frame."), f("end", U32, "The frame after its last."), f("empty", Bool, "A blank key."), f("tween", Bool, "It eases toward the next key."), f("easing", U8, "0 auto, 1 Bezier, 2 ease in, 3 ease out, 4 linear, 5 constant.")],
        },
        Record {
            name: "TimelineWindow",
            doc: "The rows and frames of the timeline the screen shows: only those cross.",
            fields: &[f("first_row", U32, ""), f("rows", U32, ""), f("first_frame", U32, ""), f("frames", U32, "")],
        },
        Record {
            name: "TimelineRows",
            doc: "Page layers without resetting the strip's horizontal scroll.",
            fields: &[f("first_row", U32, ""), f("rows", U32, "")],
        },
        Record {
            name: "TimelineFrames",
            doc: "Scroll the strip without disturbing the layer list.",
            fields: &[f("first_frame", U32, ""), f("frames", U32, "")],
        },
        Record {
            name: "TimelineCardAction",
            doc: "A scene card, addressed by the version and span actually touched.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("index", U32, ""), f("tick", U32, ""), f("end", U32, ""),
                f("action", U8, "0 select, 1 set hold, 2 duplicate, 3 delete, 4 select a Simple-mode range."),
                f("frames", U32, "1 to 65535 on a hold, last card index on a range."),
            ],
        },
        Record {
            name: "TimelinePlaybackRange",
            doc: "Preview just a span without changing the document. Sending the full span removes a previous restriction.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("start", U32, "First tick, inclusive."), f("end", U32, "Tick after the last, exclusive."),
            ],
        },
        Record {
            name: "TimelineLayerAction",
            doc: "An action on the identified row of this version of the active project, not the current selection.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("id", Str, "Empty to create a row or act on all rows."),
                f("action", U8, "0 select, 1 visible, 2 locked, 3 create, 4 delete, 5 rename, 6 step, 7 duplicate, 8 create folder, 9 fold, 10 color, 11 reorder, 12 show all, 13 unlock all."),
                f("value", I32, "Select: 1 toggle, 2 extend. Visible, locked, drawing: 0/1. Step: -1/+1. Colour: -1 or 0..5. Reorder: absolute row."),
                f("name", Str, "For rename only."),
            ],
        },
        Record {
            name: "TimelineCellAction",
            doc: "A cell on the layer sheet. Move and easing apply to the selected span, resize to an exact key.",
            fields: &[
                f("document", U64, ""), f("lineage", U64, ""), f("revision", U64, ""),
                f("id", Str, "Layer id, independent of desktop geometry."),
                f("tick", U32, "Target tick or first selected tick."),
                f("through", U32, "Last selected tick, inclusive, for move and easing."),
                f("action", U8, "0 select, 1 extend, 2 resize key, 3 move, 4 copy, 5 ease."),
                f("value", I32, "Hold duration, signed move, or easing index."),
            ],
        },
    ],
    messages: &["TimelineWindow", "TimelineRows", "TimelineFrames", "TimelineCardAction", "TimelineLayerAction", "TimelineCellAction", "TimelinePlaybackRange"],
};
