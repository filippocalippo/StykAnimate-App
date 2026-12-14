//! Block 40: Share on a phone: an export into the app's own storage, its progress, and the finished file the interface hands
//! to another app or to the gallery. The export's whole model (types by what the phone encodes, presets, size, range,
//! quality) is the export's own part (block 13, feature agent F7): this part starts what the core can export today and says
//! how it ended.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "share",
    block: 40,
    doc: "Share: an export of the project in front into the app's storage (video, GIF, Pivot), its progress and time left, and the file it made, to share or save.",
    section: Some("Share"),
    records: &[
        Record {
            name: "Share",
            doc: "The export Share started and the last one that ended.",
            fields: &[
                f("running", Bool, "An export runs (`CancelJob` with the export's job id stops it)."),
                f("progress", F32, "0 to 1 while it runs."),
                f("elapsed", U32, "Milliseconds since it started."),
                f("left", U32, "Milliseconds it should still take, from its pace so far; 0 while that cannot be told yet."),
                f("ended", U32, "How many exports ended since the core started: when it grows, the one below just ended."),
                f("outcome", U8, "How the last one ended: 0 done, 1 cancelled, 2 failed."),
                f("kind", U8, "What it was: 0 video, 1 GIF, 2 PNG sequence, 3 Pivot, 4 PNG frame, 5 editable project, 6 native figure."),
                f("file", Str, "The file it made, on the device's own storage (a PNG sequence's first frame); empty unless done."),
                f("mime", Str, "Its type, for the share sheet and the gallery."),
                f("name", Str, "Its file name, as another app shows it."),
                f("message", Str, "Why it failed, in the interface's language; empty otherwise."),
            ],
        },
        Record {
            name: "ShareExport",
            doc: "Exports the project in front into `folder` (a folder of the app's storage the share sheet may read), named after the project. `kind` as in `Share`; `quality` for a video: `small`, `recommended` or `high`; `audio`: a video carries the sound.",
            fields: &[f("kind", U8, ""), f("quality", Str, ""), f("audio", Bool, ""), f("folder", Str, "")],
        },
    ],
    messages: &["ShareExport"],
};
