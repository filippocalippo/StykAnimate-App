//! What crosses between the application core and Kotlin, written once (docs/ANDROID.md, "Commands in, facts out").
//!
//! Plain data with no dependency: `styk-android` encodes facts and decodes messages by it, and `cargo xtask android
//! generate` reads this same file (through `#[path]`) to write the Kotlin readers and writers
//! (`android/styk/src/main/kotlin/com/stykanimate/engine/generated/Wire.kt`); `cargo xtask android check` fails when that
//! file is stale. [`hash`] is written into the Kotlin file and compared when the library loads, so a Kotlin side generated
//! from another schema fails to load instead of misreading.
//!
//! The layout: a record is its fields one after the other, little-endian, unaligned, with no padding; a string is its
//! UTF-8 bytes elsewhere in the same buffer, a list its records one after the other there, each a `u32` offset and a `u32`
//! count in the record. A *section* is one buffer whose root record starts at offset 0; the core publishes each section
//! anew only when its bytes changed. A *message* is one record Kotlin sends, preceded by its code and length.

/// A field's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    U8,
    U16,
    U32,
    I32,
    U64,
    F32,
    F64,
    /// UTF-8: an offset and a byte length.
    Str,
    /// Records of the named type: an offset and a count.
    List(&'static str),
}

impl Kind {
    /// Bytes the field takes in its record.
    pub const fn size(self) -> usize {
        match self {
            Kind::Bool | Kind::U8 => 1,
            Kind::U16 => 2,
            Kind::U32 | Kind::I32 | Kind::F32 => 4,
            Kind::U64 | Kind::F64 | Kind::Str | Kind::List(_) => 8,
        }
    }
}

pub struct Field {
    pub name: &'static str,
    pub kind: Kind,
    pub doc: &'static str,
}

pub struct Record {
    pub name: &'static str,
    pub doc: &'static str,
    pub fields: &'static [Field],
}

impl Record {
    /// Bytes one record takes.
    pub const fn size(&self) -> usize {
        let mut total = 0;
        let mut i = 0;
        while i < self.fields.len() {
            total += self.fields[i].kind.size();
            i += 1;
        }
        total
    }

    /// Where field `index` starts in the record.
    pub const fn offset(&self, index: usize) -> usize {
        let mut total = 0;
        let mut i = 0;
        while i < index {
            total += self.fields[i].kind.size();
            i += 1;
        }
        total
    }
}

/// A buffer of facts the core publishes: its number and its root record.
pub struct Section {
    pub name: &'static str,
    pub index: u32,
    pub root: &'static str,
    pub doc: &'static str,
}

/// A message Kotlin sends: its code and its record.
pub struct Message {
    pub code: u16,
    pub record: &'static str,
}

const fn f(name: &'static str, kind: Kind, doc: &'static str) -> Field {
    Field { name, kind, doc }
}

use Kind::*;

pub const RECORDS: &[Record] = &[
    // --- Facts ---------------------------------------------------------------------------------------------------------
    Record { name: "Registry", doc: "Every registry command with its state now, in the registry's order.", fields: &[f("commands", List("CommandState"), "")] },
    Record {
        name: "CommandState",
        doc: "One command: what a menu, a sheet or a button shows of it.",
        fields: &[
            f("id", Str, "The registry's id (\"undo\", \"select-all\"): what `Run` sends."),
            f("label", Str, "In the interface's language."),
            f("category", Str, "The registry's group (\"edit\", \"animation\")."),
            f("icon", Str, "The design system's glyph, or empty."),
            f("enabled", Bool, "It can run now."),
            f("reason", U8, "Why not: 0 it can, 1 its feature is not available yet, 2 another workspace, 3 what is selected."),
            f("hidden", Bool, "It belongs to another workspace and is not shown there."),
            f("toggle", Bool, "It turns something on and off."),
            f("checked", Bool, "A toggle that is on."),
            f("danger", Bool, "It deletes or discards."),
        ],
    },
    Record {
        name: "Documents",
        doc: "The open projects and what is being opened.",
        fields: &[
            f("active", U64, "The project in front, 0 for none (Home)."),
            f("opening", Bool, "A file is being opened."),
            f("projects", List("Project"), "In tab order."),
        ],
    },
    Record {
        name: "Project",
        doc: "One open project.",
        fields: &[
            f("id", U64, "What `Activate` sends."),
            f("name", Str, "Its name; empty for an untitled project."),
            f("title", Str, "As a title shows it, marked while it has unsaved work."),
            f("unsaved", Bool, "It has work not saved."),
            f("saving", Bool, "A save of it is running."),
            f("file", Str, "The file it is saved to, or empty."),
        ],
    },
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
    Record {
        name: "Selection",
        doc: "What is selected and what the Properties panel shows for it.",
        fields: &[
            f("figure", U32, "The selected figure's id, or 4294967295 for none."),
            f("figures", U32, "How many figures are selected."),
            f("joint", I32, "The selected joint, or -1."),
            f("kind", Str, "What the panel shows (\"figure\", \"joint\", \"scene\", …)."),
            f("kind_label", Str, "That, in words (\"Figure\")."),
            f("name", Str, "The target's name."),
            f("pending", Bool, "The panel waits for facts of this selection."),
            f("sections", List("PropertySection"), ""),
        ],
    },
    Record {
        name: "PropertySection",
        doc: "One section of the Properties panel.",
        fields: &[f("id", Str, ""), f("title", Str, "Empty for the untitled core section."), f("open", Bool, "Its body shows."), f("rows", List("PropertyRow"), "")],
    },
    Record {
        name: "PropertyRow",
        doc: "One row of a section, flattened: a grid's or a group's rows follow it one level deeper.",
        fields: &[
            f("kind", U8, "1 number, 2 stepper, 3 select, 4 switch, 5 text, 6 colour, 7 actions, 8 segmented, 9 value, 10 meta, 11 item, 12 caption, 13 swatches, 14 pager, 15 group, 16 slot, 17 grid."),
            f("depth", U8, "0 for a section's own rows."),
            f("label", Str, ""),
            f("text", Str, "What the row shows as text (a number as the panel formats it, a choice, a value)."),
            f("number", F64, "A number row's value, or NaN."),
            f("on", Bool, "A switch that is on, or an item that is chosen."),
            f("enabled", Bool, ""),
        ],
    },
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
    Record { name: "Messages", doc: "The messages a person is shown now, newest first.", fields: &[f("messages", List("MessageFact"), "")] },
    Record {
        name: "MessageFact",
        doc: "One message.",
        fields: &[
            f("id", U64, "What `DismissMessage` sends."),
            f("title", Str, ""),
            f("text", Str, ""),
            f("tone", U8, "0 information, 1 success, 2 warning, 3 error."),
            f("dismissible", Bool, ""),
            f("task", Bool, "Work in progress (a save, an export)."),
        ],
    },
    Record { name: "Dialogs", doc: "The file pickers the core asked for, to show and answer with `AnswerDialog`.", fields: &[f("dialogs", List("Dialog"), "")] },
    Record {
        name: "Dialog",
        doc: "One file picker.",
        fields: &[f("id", U64, ""), f("save", Bool, "It chooses where to save, not what to open."), f("title", Str, ""), f("name", Str, "The suggested file name."), f("extensions", Str, "Comma-separated, without dots.")],
    },
    // --- Messages ------------------------------------------------------------------------------------------------------
    Record { name: "Run", doc: "Runs a registry command by its id.", fields: &[f("command", Str, "")] },
    Record { name: "Seek", doc: "Moves the playhead.", fields: &[f("tick", F64, "")] },
    Record { name: "Play", doc: "Plays, or pauses while playing.", fields: &[] },
    Record {
        name: "Pointer",
        doc: "A pointer on the stage, in the stage's logical pixels (a finger, the mouse, a pen as a pointer).",
        fields: &[f("id", U32, ""), f("phase", U8, "0 down, 1 move, 2 up, 3 cancel."), f("button", U8, "0 left (a finger), 1 middle, 2 right."), f("modifiers", U16, "Shift 1, Ctrl 2, Alt 4, Meta 8."), f("x", F32, ""), f("y", F32, "")],
    },
    Record { name: "Zoom", doc: "Zooms the stage about a point (a pinch).", fields: &[f("factor", F32, ""), f("x", F32, ""), f("y", F32, "")] },
    Record { name: "Pan", doc: "Pans the stage (two fingers).", fields: &[f("dx", F32, ""), f("dy", F32, "")] },
    Record { name: "OpenFile", doc: "Opens a project file the app can read.", fields: &[f("path", Str, "")] },
    Record { name: "NewDocument", doc: "Opens a new animation from the startup document.", fields: &[] },
    Record { name: "Activate", doc: "Brings an open project to the front.", fields: &[f("document", U64, "")] },
    Record { name: "AnswerDialog", doc: "Answers a file picker.", fields: &[f("dialog", U64, ""), f("path", Str, "Empty when the person dismissed it.")] },
    Record { name: "DismissMessage", doc: "Dismisses a message.", fields: &[f("message", U64, "")] },
    Record { name: "TimelineWindow", doc: "The rows and frames of the timeline the screen shows.", fields: &[f("first_row", U32, ""), f("rows", U32, ""), f("first_frame", U32, ""), f("frames", U32, "")] },
    Record { name: "StageDensity", doc: "Physical pixels per logical pixel of the stage's surface.", fields: &[f("dpr", F32, "")] },
    Record { name: "Hold", doc: "A test's: the core's thread works for this long, as a slow command would.", fields: &[f("millis", U32, "")] },
    // --- Samples -------------------------------------------------------------------------------------------------------
    Record {
        name: "MotionSample",
        doc: "One sample of a `MotionEvent`, historical or current: what reaches the core's pen queue.",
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
];

pub const SECTIONS: &[Section] = &[
    Section { name: "registry", index: 0, root: "Registry", doc: "The command registry's states." },
    Section { name: "documents", index: 1, root: "Documents", doc: "The open projects." },
    Section { name: "playhead", index: 2, root: "Playhead", doc: "The frame on show and playback." },
    Section { name: "selection", index: 3, root: "Selection", doc: "The selection and its properties." },
    Section { name: "timeline", index: 4, root: "Timeline", doc: "The window of the timeline." },
    Section { name: "messages", index: 5, root: "Messages", doc: "Messages for the person." },
    Section { name: "dialogs", index: 6, root: "Dialogs", doc: "File pickers to show." },
];

pub const MESSAGES: &[Message] = &[
    Message { code: 1, record: "Run" },
    Message { code: 2, record: "Seek" },
    Message { code: 3, record: "Play" },
    Message { code: 4, record: "Pointer" },
    Message { code: 5, record: "Zoom" },
    Message { code: 6, record: "Pan" },
    Message { code: 7, record: "OpenFile" },
    Message { code: 8, record: "NewDocument" },
    Message { code: 9, record: "Activate" },
    Message { code: 10, record: "AnswerDialog" },
    Message { code: 11, record: "DismissMessage" },
    Message { code: 12, record: "TimelineWindow" },
    Message { code: 13, record: "StageDensity" },
    Message { code: 14, record: "Hold" },
];

/// Bytes before a message's record: its code (`u16`), two unused bytes, and the length of record and strings (`u32`).
pub const MESSAGE_HEADER: usize = 8;

pub fn record(name: &str) -> Option<&'static Record> {
    RECORDS.iter().find(|record| record.name == name)
}

/// A digest of everything above that decides the bytes (names, kinds, codes, order): FNV-1a, 64 bits.
pub fn hash() -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for record in RECORDS {
        eat(record.name.as_bytes());
        for field in record.fields {
            eat(field.name.as_bytes());
            let kind = match field.kind {
                Bool => "bool",
                U8 => "u8",
                U16 => "u16",
                U32 => "u32",
                I32 => "i32",
                U64 => "u64",
                F32 => "f32",
                F64 => "f64",
                Str => "str",
                List(of) => of,
            };
            eat(kind.as_bytes());
        }
    }
    for section in SECTIONS {
        eat(section.name.as_bytes());
        eat(&section.index.to_le_bytes());
        eat(section.root.as_bytes());
    }
    for message in MESSAGES {
        eat(&message.code.to_le_bytes());
        eat(message.record.as_bytes());
    }
    hash
}
