//! Block 10: the app's lifecycle. No section.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "lifecycle",
    block: 10,
    doc: "What the system does to the app: the background, the foreground, memory pressure. The stage's surface is the stage's own (`StykCore.surfaceCallback`).",
    section: None,
    records: &[
        Record { name: "Background", doc: "The app went to the background (`onStop`): unsaved work gets its recovery copy now.", fields: &[] },
        Record { name: "Foreground", doc: "The app is in front again (`onStart`).", fields: &[] },
        Record { name: "TrimMemory", doc: "Memory is short (`onTrimMemory`): 0 moderate, 1 low, 2 critical.", fields: &[f("level", U8, "")] },
    ],
    messages: &["Background", "Foreground", "TrimMemory"],
};
