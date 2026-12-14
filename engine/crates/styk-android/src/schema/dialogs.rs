//! Block 7: file pickers.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "dialogs",
    block: 7,
    doc: "The file pickers the core asked for, to show with the system's picker and answer.",
    section: Some("Dialogs"),
    records: &[
        Record { name: "Dialogs", doc: "The file pickers the core asked for, to show and answer with `AnswerDialog`.", fields: &[f("dialogs", List("Dialog"), "")] },
        Record {
            name: "Dialog",
            doc: "One file picker.",
            fields: &[
                f("id", U64, ""),
                f("save", Bool, "It chooses where to save (`ACTION_CREATE_DOCUMENT`), not what to open (`ACTION_OPEN_DOCUMENT`)."),
                f("title", Str, ""),
                f("name", Str, "The suggested file name."),
                f("extensions", Str, "Comma-separated, without dots."),
                f("mimes", Str, "Comma-separated MIME types, for the system's picker."),
            ],
        },
        Record {
            name: "AnswerDialog",
            doc: "Answers a file picker: with a path, or a provider's address and its display name; all empty when the person dismissed it.",
            fields: &[f("dialog", U64, ""), f("path", Str, ""), f("address", Str, ""), f("name", Str, ""), f("read_only", Bool, "Open without permission to replace the source.")],
        },
    ],
    messages: &["AnswerDialog"],
};
