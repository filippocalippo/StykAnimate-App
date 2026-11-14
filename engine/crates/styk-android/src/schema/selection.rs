//! Block 4: the selection and the Properties panel.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "selection",
    block: 4,
    doc: "What is selected and what the Properties panel shows for it; editing a property.",
    section: Some("Selection"),
    records: &[
        Record {
            name: "Selection",
            doc: "What is selected and what the Properties panel shows for it.",
            fields: &[
                f("figure", U32, "The selected figure's id, or 4294967295 for none."),
                f("figures", U32, "How many figures are selected."),
                f("joint", I32, "The selected joint, or -1."),
                f("kind", Str, "What the panel shows (\"figure\", \"joint\", \"scene\", …)."),
                f("kind_label", Str, "That, in words (\"Figure\")."),
                f("name", Str, "The target's name."),
                f("pending", Bool, "The panel waits for facts of this selection."),
                f("sections", List("PropertySection"), ""),
            ],
        },
        Record {
            name: "PropertySection",
            doc: "One section of the Properties panel.",
            fields: &[f("id", Str, ""), f("title", Str, "Empty for the untitled core section."), f("open", Bool, "Its body shows."), f("rows", List("PropertyRow"), "")],
        },
        Record {
            name: "PropertyRow",
            doc: "One row of a section, flattened: a grid's or a group's rows follow it one level deeper.",
            fields: &[
                f("kind", U8, "1 number, 2 stepper, 3 select, 4 switch, 5 text, 6 colour, 7 actions, 8 segmented, 9 value, 10 meta, 11 item, 12 caption, 13 swatches, 14 pager, 15 group, 16 slot, 17 grid."),
                f("depth", U8, "0 for a section's own rows."),
                f("label", Str, ""),
                f("text", Str, "What the row shows as text (a number as the panel formats it, a choice, a value)."),
                f("number", F64, "A number row's value, or NaN."),
                f("on", Bool, "A switch that is on, or an item that is chosen."),
                f("enabled", Bool, ""),
            ],
        },
        Record {
            name: "EditProperty",
            doc: "Edits a row of the Properties panel: a number dragged or typed (phase 0 begin, 1 preview, 2 commit, 3 cancel), a switch, a choice, a text.",
            fields: &[
                f("section", Str, "The section's id."),
                f("row", U32, "The row's index in the section's flattened rows."),
                f("phase", U8, ""),
                f("number", F64, "NaN for none."),
                f("text", Str, ""),
                f("on", Bool, ""),
            ],
        },
        Record { name: "ToggleSection", doc: "Opens or closes a section of the Properties panel.", fields: &[f("section", Str, "")] },
    ],
    messages: &["EditProperty", "ToggleSection"],
};
