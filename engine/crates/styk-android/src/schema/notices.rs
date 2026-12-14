//! Block 6: what the person is told.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "notices",
    block: 6,
    doc: "The notices a person is shown now: confirmations, warnings, errors, work in progress.",
    section: Some("Notices"),
    records: &[
        Record { name: "Notices", doc: "The notices a person is shown now, the one on show first.", fields: &[f("notices", List("Notice"), "")] },
        Record {
            name: "Notice",
            doc: "One notice.",
            fields: &[
                f("id", U64, "What `DismissNotice` sends."),
                f("title", Str, ""),
                f("text", Str, ""),
                f("tone", U8, "0 information, 1 success, 2 warning, 3 error."),
                f("dismissible", Bool, ""),
                f("task", Bool, "Work in progress (a save, an export)."),
                f("save_copy", Bool, "Offer Save As for the failed write on this project."),
            ],
        },
        Record { name: "SaveCopyAfterFailure", doc: "Use Save As only for this still-current failure and project.", fields: &[f("notice", U64, "")] },
        Record { name: "DismissNotice", doc: "Dismisses a notice.", fields: &[f("notice", U64, "")] },
    ],
    messages: &["DismissNotice", "SaveCopyAfterFailure"],
};
