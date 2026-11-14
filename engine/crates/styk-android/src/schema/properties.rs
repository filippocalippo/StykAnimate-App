//! Block 24: movieclips and what Properties adds to the `selection` part: the movieclip dialog and the scope path while
//! one is edited; the Properties header's rename and scope line, its buttons, its sections' switches, and the Background
//! dialog.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "properties",
    block: 24,
    doc: "Movieclips (the dialog that makes one, the scope path) and what Properties adds to `selection`: the header's rename and scope line, pressing a row's buttons, a section's switch, the Background dialog.",
    section: Some("Properties"),
    records: &[
        Record {
            name: "Properties",
            doc: "The movieclip dialog and the Background dialog while they are open, where the stage is, and the Properties header's \
                  rename and scope line (the panel's rows are the `selection` part's).",
            fields: &[
                f("path", List("MovieclipScope"), "The movieclips the stage is inside, outermost first; empty on the scene. Shown as \"Scene / A / B\" with Cancel and Done (the registry's `movieclip-cancel`, `movieclip-done`)."),
                f("dialog", List("MovieclipDialog"), "The movieclip dialog (none or one), opened by the registry's `movieclip-new`, `movieclip-create`, `movieclip-range`."),
                f("rename", Bool, "The Properties target's name renames in place (`RenameTarget`): a figure, a layer, a movieclip."),
                f("rename_limit", U32, "The longest name it takes, or 0 for no limit."),
                f("scope", Str, "The scope line under the Properties header (\"Editing frames 22–28\"), or empty; `scope_stop` ends it."),
                f("scope_stop", Str, "The registry command of the scope line's Stop, or empty."),
                f("background", List("BackgroundDialog"), "The Background dialog (`background-style`) while it is open: none or one."),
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
        Record {
            name: "BackgroundDialog",
            doc: "The Background dialog: the document's backgrounds (searched), the chosen one's name, its fill and what the person \
                  can do: Use selected, Rename, Apply fill.",
            fields: &[
                f("query", Str, ""),
                f("choices", List("BackgroundChoice"), "White first, then the backgrounds the search keeps (the chosen one always)."),
                f("chosen", U32, "The chosen background's id (0 White)."),
                f("name", Str, "The name field."),
                f("can_rename", Bool, ""),
                f("fill", U8, "1 an image, 2 solid, 3 linear gradient, 4 radial gradient."),
                f("can_apply", Bool, "Apply fill can be pressed (not for an image)."),
                f("angle", F64, "The fill's angle in degrees (a linear gradient)."),
                f("stops", List("PaintStop"), "The fill's colours for its swatch: one for a solid fill."),
                f("error", Str, "Why the last action was refused, or empty."),
            ],
        },
        Record { name: "BackgroundChoice", doc: "", fields: &[f("id", U32, ""), f("name", Str, ""), f("chosen", Bool, "")] },
        Record { name: "PaintStop", doc: "", fields: &[f("offset", F64, "0 to 1."), f("color", U32, "0xRRGGBB."), f("opacity", F64, "0 to 1.")] },
        Record { name: "MovieclipName", doc: "The name typed so far.", fields: &[f("name", Str, "")] },
        Record { name: "MovieclipStart", doc: "The range's first frame, from 1.", fields: &[f("frame", F64, "")] },
        Record { name: "MovieclipEnd", doc: "The range's last frame, from 1.", fields: &[f("frame", F64, "")] },
        Record { name: "MovieclipContents", doc: "0 the selected figures, 1 every figure.", fields: &[f("contents", U8, "")] },
        Record { name: "MovieclipReplace", doc: "", fields: &[f("on", Bool, "")] },
        Record { name: "MovieclipCreate", doc: "Makes the movieclip, one undo step; a refusal stays in the dialog (`error`).", fields: &[] },
        Record { name: "MovieclipDialogCancel", doc: "Closes the dialog, nothing made.", fields: &[] },
        Record {
            name: "PressButton",
            doc: "Presses a button of the Properties panel: of row `row` of the section (its place in `PropertyRow.buttons`), or of \
                  the section's title (row 4294967295, `PropertySection.actions`).",
            fields: &[f("section", Str, ""), f("row", U32, ""), f("button", U32, "")],
        },
        Record { name: "SwitchSection", doc: "Turns a Properties section's title switch on or off.", fields: &[f("section", Str, ""), f("on", Bool, "")] },
        Record {
            name: "RenameTarget",
            doc: "Renames the Properties target in place: phase 0 begin, 1 the text typed, 2 commit (a blank or unchanged name keeps the old), 3 cancel.",
            fields: &[f("phase", U8, ""), f("text", Str, "")],
        },
        Record { name: "BackgroundSearch", doc: "", fields: &[f("text", Str, "")] },
        Record { name: "BackgroundChoose", doc: "", fields: &[f("id", U32, "")] },
        Record { name: "BackgroundName", doc: "", fields: &[f("text", Str, "")] },
        Record { name: "BackgroundRename", doc: "Renames the chosen background to the name typed, one undo step; the dialog stays.", fields: &[] },
        Record { name: "BackgroundUse", doc: "The chosen background on the scene's frames, one undo step; the dialog closes.", fields: &[] },
        Record { name: "BackgroundApply", doc: "A new background from the fill, one undo step; the dialog closes.", fields: &[] },
        Record { name: "BackgroundClose", doc: "", fields: &[] },
    ],
    messages: &[
        "MovieclipName",
        "MovieclipStart",
        "MovieclipEnd",
        "MovieclipContents",
        "MovieclipReplace",
        "MovieclipCreate",
        "MovieclipDialogCancel",
        "PressButton",
        "SwitchSection",
        "RenameTarget",
        "BackgroundSearch",
        "BackgroundChoose",
        "BackgroundName",
        "BackgroundRename",
        "BackgroundUse",
        "BackgroundApply",
        "BackgroundClose",
    ],
};
