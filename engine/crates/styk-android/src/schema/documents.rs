//! Block 2: open projects.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "documents",
    block: 2,
    doc: "The open projects; opening, creating and switching.",
    section: Some("Documents"),
    records: &[
        Record {
            name: "Documents",
            doc: "The open projects and what is being opened.",
            fields: &[f("active", U64, "The project in front, 0 for none (Home)."), f("opening", Bool, "A file is being opened."), f("projects", List("Project"), "In tab order.")],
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
                f("file", Str, "Where it is saved, as the person knows it (a file name, a provider's document name), or empty."),
            ],
        },
        Record { name: "OpenFile", doc: "Opens a project file by its path (the app's own storage, a test's folder).", fields: &[f("path", Str, "")] },
        Record {
            name: "OpenAddress",
            doc: "Opens a provider's document (a `content://` address the system's picker gave).",
            fields: &[f("address", Str, ""), f("name", Str, "Its display name."), f("mime", Str, "Its type, or empty."), f("read_only", Bool, "Shared attachment or read-only provider: Save must ask where.")],
        },
        Record { name: "NewDocument", doc: "Opens a new animation from the startup document.", fields: &[] },
        Record { name: "Activate", doc: "Brings an open project to the front.", fields: &[f("document", U64, "")] },
    ],
    messages: &["OpenFile", "OpenAddress", "NewDocument", "Activate"],
};
