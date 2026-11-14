//! Block 41 (U5's, until the safety agent's part at block 33 offers the same): the unsaved work an earlier run left (the
//! app closed or ended by the system before it saved), as the core's recovery views word it: the offer, its copies, and
//! the answers.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "recovery",
    block: 41,
    doc: "Unsaved work an earlier run left: the recovery offer, its copies, restoring or discarding one.",
    section: Some("Recovery"),
    records: &[
        Record {
            name: "Recovery",
            doc: "The recovery offer while it stands (until it is answered or nothing is left to offer).",
            fields: &[
                f("title", Str, "\"Restore unsaved work\", or empty when nothing is offered."),
                f("text", Str, "Its line: the project and the time, or how many copies there are."),
                f("busy", Bool, "A restore or a discard is running: the answers wait."),
                f("error", Str, "What the last restore or discard reported, or empty."),
                f("copies", List("RecoveryCopy"), "The copies, newest first."),
            ],
        },
        Record {
            name: "RecoveryCopy",
            doc: "A recovery copy.",
            fields: &[
                f("slot", Str, "What `RecoveryAnswer` sends."),
                f("name", Str, "The project's name, or Untitled."),
                f("time", Str, "When it was kept, in the person's time zone (\"11/8/26, 2:03 PM\")."),
                f("size", U64, "Its size in bytes."),
                f("discardable", Bool, "It may be discarded (a copy another process could still own may only be restored)."),
            ],
        },
        Record {
            name: "RecoveryAnswer",
            doc: "Answers the offer: 0 not now (hidden until the next start), 1 restore (the one copy offered, or the chooser for several), 2 restore the copy `slot`, 3 discard the copy `slot`. A restored copy opens as an edited project.",
            fields: &[f("act", U8, ""), f("slot", Str, "")],
        },
    ],
    messages: &["RecoveryAnswer"],
};
