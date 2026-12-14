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
                f("sections", List("PropertySection"), "The header's rename and scope line and the Background dialog are the `properties` part's."),
                f("picker", List("PaintEditor"), ""),
                f("camera_picture", U64, "Current small scene camera picture for corePreview(2, token). Zero until ready or after closing."),
                f("camera_pending", Bool, "The visible camera monitor has asked for a newer frame."),
            ],
        },
        Record {
            name: "PropertySection",
            doc: "One section of the Properties panel.",
            fields: &[
                f("id", Str, ""),
                f("title", Str, "Empty for the untitled core section."),
                f("open", Bool, "Its body shows."),
                f("rows", List("PropertyRow"), ""),
                f("actions", List("PropertyButton"), "Its title's buttons (the `properties` part's `PressButton`, row 4294967295)."),
                f("switch", List("PropertyRow"), "Its title's switch (none or one, kind 4): the `properties` part's `SwitchSection`."),
            ],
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
                f("unit", Str, "A number's unit (\"px\", \"%\", \"°\")."),
                f("min", F64, "A number's smallest value, or NaN."),
                f("max", F64, "A number's largest value, or NaN."),
                f("precision", U8, "Decimals a number is typed with."),
                f("mixed", Bool, "Several figures with different values: shown empty with \"Mixed\"."),
                f("pending", Bool, "Its value is still being made: shown empty, not editable yet."),
                f("color", I32, "A colour row's colour (0xRRGGBB, a gradient's first stop), or -1."),
                f("options", List("PropertyOption"), "A select's or a segmented row's options: `EditProperty` commits one by its value."),
                f("buttons", List("PropertyButton"), "Its buttons: an actions row's, a stepper's down and up, a pager's previous and next, an item's pick, a group's, the swatches; the `properties` part's `PressButton` by place."),
            ],
        },
        Record { name: "PropertyOption", doc: "", fields: &[f("value", Str, ""), f("label", Str, ""), f("enabled", Bool, "")] },
        Record {
            name: "PropertyButton",
            doc: "A button of a row or a section's title.",
            fields: &[
                f("label", Str, "Its words (an icon button's accessible name)."),
                f("icon", Str, "Its glyph, or empty."),
                f("command", Str, "The registry command it runs, or empty for the panel's own action."),
                f("enabled", Bool, ""),
                f("pressed", U8, "0 not a toggle, 1 off, 2 on."),
                f("color", I32, "A swatch's colour (0xRRGGBB), or -1."),
                f("tip", Str, ""),
            ],
        },
        Record {
            name: "EditProperty",
            doc: "Edits a row of the Properties panel: a number dragged or typed (phase 0 begin, 1 preview, 2 commit, 3 cancel), \
                  a switch (`on`), a select's or a segmented row's option (phase 2, its value as `text`), a text row (phases as a \
                  number's, the text as `text`). A colour row opens the colour picker.",
            fields: &[
                f("section", Str, "The section's id."),
                f("row", U32, "The row's index in the section's flattened rows."),
                f("phase", U8, ""),
                f("number", F64, "NaN for none."),
                f("text", Str, ""),
                f("on", Bool, ""),
            ],
        },
        Record { name: "ToggleSection", doc: "Opens or closes a section of the Properties panel (remembered per kind, across restarts).", fields: &[f("section", Str, "")] },
        Record {
            name: "PaintEditor",
            doc: "The shared colour editor, including inspector and effect paint targets. Absent when closed.",
            fields: &[
                f("id", Str, ""),
                f("title", Str, ""),
                f("hex", Str, ""),
                f("alpha", F64, ""),
                f("has_modes", Bool, ""),
                f("kind", Str, ""),
                f("angle", F64, ""),
                f("position", F64, ""),
                f("can_add", Bool, ""),
                f("can_remove", Bool, ""),
                f("stops", List("PickerStop"), ""),
                f("swatches", List("PickerStop"), ""),
                f("can_save", Bool, ""),
                f("recent", Bool, ""),
                f("eyedropper", U8, "0 unavailable, 1 ready, 2 armed, 3 sampling."),
                f("error", Str, ""),
            ],
        },
        Record {
            name: "PickerStop",
            doc: "A gradient stop or a palette colour.",
            fields: &[
                f("color", I32, ""),
                f("selected", Bool, ""),
                f("label", Str, ""),
            ],
        },
        Record {
            name: "PaintControl",
            doc: "0 close, 1 hex, 2 alpha, 3 mode, 4 kind, 5 angle, 6 select stop, 7 add, 8 remove, 9 reverse, 10 position, 11 project, 12 recent, 13 save, 14 use swatch, 15 eyedropper (1 arm, 0 disarm). Id guards against stale commits.",
            fields: &[
                f("id", Str, ""),
                f("action", U8, ""),
                f("value", Str, ""),
            ],
        },
        Record {
            name: "CameraMonitor",
            doc: "While a scene camera preview is visible, follow the playhead at the requested width in pixels (at most 512 per side). Zero closes its worker.",
            fields: &[f("width", U32, "")],
        },
    ],
    messages: &[
        "EditProperty", "ToggleSection",
        "PaintControl", "CameraMonitor",
    ],
};
