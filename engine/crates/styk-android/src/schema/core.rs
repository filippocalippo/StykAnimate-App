//! Block 0: the core itself. No section.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "core",
    block: 0,
    doc: "The core itself: its language, the workspace, the test clock, a held turn.",
    section: None,
    records: &[
        Record {
            name: "Language",
            doc: "The interface's language: a catalogue locale (\"en\", \"it\"), or the system's tags (`LocaleList.getDefault().toLanguageTags()`, \"pt-PT,fr-FR\"): the first a pack serves, never across a region or a script (pt-PT is not pt-BR), else English. Labels in the facts follow it.",
            fields: &[f("locale", Str, "")],
        },
        Record {
            name: "AdvanceClock",
            doc: "Tests on a computer only (a core started with `Platform.TEST`): moves the core's clock forward. Refused elsewhere.",
            fields: &[f("millis", U32, "")],
        },
        Record { name: "Hold", doc: "Tests: the core's thread works for this long, as a slow command would.", fields: &[f("millis", U32, "")] },
        Record { name: "Workspace", doc: "Switches the workspace (the `stage` facts say which is on): 0 Animate, 1 Draw, 2 Build.", fields: &[f("workspace", U8, "")] },
    ],
    messages: &["Language", "AdvanceClock", "Hold", "Workspace"],
};
