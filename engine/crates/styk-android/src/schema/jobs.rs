//! Block 8: work in progress.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "jobs",
    block: 8,
    doc: "Work in progress the person may wait for: a file opening, a save, an export.",
    section: Some("Jobs"),
    records: &[
        Record { name: "Jobs", doc: "Work in progress now.", fields: &[f("jobs", List("Job"), "")] },
        Record {
            name: "Job",
            doc: "One piece of work.",
            fields: &[
                f("id", U64, "What `CancelJob` sends."),
                f("kind", U8, "0 opening, 1 saving, 2 exporting, 3 importing."),
                f("label", Str, "In the interface's language."),
                f("progress", F32, "0 to 1, or -1 when it cannot be told."),
                f("cancellable", Bool, ""),
            ],
        },
        Record { name: "CancelJob", doc: "Cancels a job that can be cancelled.", fields: &[f("job", U64, "")] },
    ],
    messages: &["CancelJob"],
};
