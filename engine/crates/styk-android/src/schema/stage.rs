//! Block 9: the stage.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "stage",
    block: 9,
    doc: "The stage's view; what fingers, pens and the mouse do on it.",
    section: Some("Stage"),
    records: &[
        Record {
            name: "Stage",
            doc: "The stage's view of the project in front.",
            fields: &[
                f("document", U64, "0 for none."),
                f("zoom", F64, "Canvas pixels to the stage's logical pixels, or 0 before the stage has a size."),
                f("canvas_width", U32, ""),
                f("canvas_height", U32, ""),
                f("ready", Bool, "The picture on the stage answers the newest demand."),
                f("workspace", U8, "0 Animate, 1 Draw, 2 Build."),
                f("handles", List("StageHandle"), "Active figure, in logical stage pixels of the picture actually on show."),
                f("modifiers", List("DockButton"), "The current tool's modifier buttons, in dock order."),
            ],
        },
        Record {
            name: "StageHandle",
            doc: "A pose control projected by the core, respecting the visible layers, camera and Joints switch.",
            fields: &[
                f("x", F64, ""), f("y", F64, ""), f("radius", F64, "Logical pixels."),
                f("color", I32, "RGB, 0xRRGGBB."), f("selected", Bool, "The active joint."), f("root", Bool, ""),
                f("fixed", Bool, ""), f("ik", Bool, ""), f("connector", Bool, ""),
                f("uid", U64, ""), f("joint", I32, "-1 for the figure."),
            ],
        },
        Record {
            name: "DockButton",
            doc: "A physical or latched hold on the modifier dock; the engine owns its meaning.",
            fields: &[
                f("id", U8, "As in Modifier.modifier."), f("label", Str, ""), f("hint", Str, ""),
                f("icon", Str, ""), f("active", Bool, "Held or latched."),
            ],
        },
        Record {
            name: "Pointer",
            doc: "One pointer event on the stage, in the stage's logical pixels: what a gesture recogniser passes on when it does not take the event itself.",
            fields: &[
                f("id", U32, ""),
                f("phase", U8, "0 down, 1 move, 2 up, 3 cancel."),
                f("kind", U8, "0 mouse, 1 pen, 2 finger."),
                f("button", U8, "0 left (a finger, a pen's tip), 1 middle, 2 right (a pen's barrel button)."),
                f("modifiers", U16, "Shift 1, Ctrl 2, Alt 4, Meta 8."),
                f("x", F32, ""),
                f("y", F32, ""),
                f("time_ms", U64, "On the monotonic clock (`MotionEvent.getEventTime`)."),
            ],
        },
        Record { name: "Zoom", doc: "Zooms the stage about a point (a pinch), in logical pixels.", fields: &[f("factor", F32, ""), f("x", F32, ""), f("y", F32, "")] },
        Record { name: "Pan", doc: "Pans the stage (two fingers), in logical pixels.", fields: &[f("dx", F32, ""), f("dy", F32, "")] },
        Record { name: "StagePasteboard", doc: "The theme around the document, never a project or export colour.", fields: &[f("rgb", I32, "0xRRGGBB.")] },
        Record { name: "StageDensity", doc: "Physical pixels per logical pixel of the stage's surface.", fields: &[f("dpr", F32, "")] },
        Record {
            name: "Modifier",
            doc: "A button of the modifier dock (`docs/native/stage.md`, \"Touch\"): held as a one-off, or tapped to latch.",
            fields: &[
                f("modifier", U8, "0 bend (the right button), 1 stretch (Ctrl), 2 add (Shift), 3 transform (Alt), 4 handles (R), 5 depth (D), 6 line, 7 pick, 8 size, 9 subtract, 10 snap (Draw's)."),
                f("press", U8, "0 a finger down on it, 1 that finger up (a quick tap latches), 2 the finger lost, 3 toggled without a pointer (accessibility)."),
                f("time_ms", U64, "When, on the monotonic clock."),
            ],
        },
        Record {
            name: "Device",
            doc: "What the core needs to know of the device: a coarse primary pointer (a phone, a tablet) and the window's size in logical pixels. Sent at start and when the window turns or resizes.",
            fields: &[f("coarse", Bool, ""), f("width", F32, ""), f("height", F32, "")],
        },
        Record {
            name: "MotionSample",
            doc: "One sample of a `MotionEvent`, historical or current (`StykCore.motion`): what reaches Draw's strokes and the stage's pointer events.",
            fields: &[
                f("time_ns", U64, "On the monotonic clock (`MotionEvent.getEventTimeNanos`)."),
                f("pointer", U32, "The pointer's id."),
                f("tool", U8, "0 finger, 1 pen, 2 eraser, 3 mouse."),
                f("phase", U8, "0 hover, 1 down, 2 move, 3 up, 4 cancelled (a rejected palm)."),
                f("buttons", U8, "The pen's barrel button 1, its second button 2."),
                f("x", F32, "In the stage's physical pixels."),
                f("y", F32, ""),
                f("pressure", F32, "0 to 1."),
                f("tilt", F32, "Radians from upright (`AXIS_TILT`)."),
                f("orientation", F32, "Radians (`AXIS_ORIENTATION`)."),
            ],
        },
    ],
    messages: &["Pointer", "Zoom", "Pan", "StageDensity", "Modifier", "Device", "StagePasteboard"],
};
