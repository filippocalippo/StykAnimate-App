//! Block 22: movieclips. The dialog that makes one, and the movieclips the stage is inside while one is edited.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "movieclips",
    block: 22,
    doc: "Movieclips: the dialog that makes one (opened by `movieclip-new`, `movieclip-create`, `movieclip-range`), and the scope path while one is edited (left by `movieclip-done` and `movieclip-cancel`).",
    section: Some("Movieclips"),
    records: &[
        Record {
            name: "Movieclips",
            doc: "The movieclip dialog while it is open, and where the stage is.",
            fields: &[
                f("path", List("MovieclipScope"), "The movieclips the stage is inside, outermost first; empty on the scene. Shown as \"Scene / A / B\" with Cancel and Done."),
                f("dialog", List("MovieclipDialog"), "The movieclip dialog (none or one)."),
            ],
        },
        Record { name: "MovieclipScope", doc: "", fields: &[f("name", Str, "")] },
        Record {
            name: "MovieclipDialog",
            doc: "The dialog that makes a movieclip, with today's defaults: the name \"<figure> clip\" (or Movieclip), the selected \
                  figures when there are any, Replace on. Create stays off until it can be pressed.",
            fields: &[
                f("mode", U8, "0 New movieclip (empty, entered at once), 1 Create movieclip (from the frame on show), 2 from a range of frames."),
                f("title", Str, ""),
                f("name", Str, "As typed, at most 120 characters."),
                f("start", U32, "The range's first frame, from 1 (mode 2)."),
                f("end", U32, "The range's last frame, from 1 (mode 2)."),
                f("frames", U32, "The animation's frames: the largest a frame field takes."),
                f("contents", U8, "0 the selected figures, 1 every figure (modes 1 and 2)."),
                f("selected_available", Bool, "Selected figures can be chosen (something is selected)."),
                f("replace", Bool, "The figures it takes are replaced by the new movieclip."),
                f("error", Str, "Why the last Create was refused, or empty."),
                f("can_create", Bool, ""),
            ],
        },
        Record { name: "MovieclipName", doc: "The name typed so far.", fields: &[f("name", Str, "")] },
        Record { name: "MovieclipStart", doc: "The range's first frame, from 1.", fields: &[f("frame", F64, "")] },
        Record { name: "MovieclipEnd", doc: "The range's last frame, from 1.", fields: &[f("frame", F64, "")] },
        Record { name: "MovieclipContents", doc: "0 the selected figures, 1 every figure.", fields: &[f("contents", U8, "")] },
        Record { name: "MovieclipReplace", doc: "", fields: &[f("on", Bool, "")] },
        Record { name: "MovieclipCreate", doc: "Makes the movieclip, one undo step; a refusal stays in the dialog (`error`).", fields: &[] },
        Record { name: "MovieclipDialogCancel", doc: "Closes the dialog, nothing made.", fields: &[] },
    ],
    messages: &["MovieclipName", "MovieclipStart", "MovieclipEnd", "MovieclipContents", "MovieclipReplace", "MovieclipCreate", "MovieclipDialogCancel"],
};
