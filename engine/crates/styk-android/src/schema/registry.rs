//! Block 1: the command registry.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "registry",
    block: 1,
    doc: "Every command, with what a menu, a sheet or a button shows of it; running one.",
    section: Some("Registry"),
    records: &[
        Record { name: "Registry", doc: "Every registry command with its state now, in the registry's order.", fields: &[f("commands", List("CommandState"), "")] },
        Record {
            name: "CommandState",
            doc: "One command: what a menu, a sheet or a button shows of it.",
            fields: &[
                f("id", Str, "The registry's id (\"undo\", \"select-all\"): what `Run` sends."),
                f("label", Str, "In the interface's language."),
                f("label_key", Str, "The catalogue key of the label (`StykText.get` gives it in another language or with arguments)."),
                f("category", Str, "The registry's group (\"edit\", \"animation\")."),
                f("icon", Str, "The design system's glyph (`StykIcons`), or empty."),
                f("enabled", Bool, "It can run now."),
                f("reason", U8, "Why not: 0 it can, 1 its feature is not available yet, 2 another workspace, 3 what is selected."),
                f("hidden", Bool, "It belongs to another workspace and is not shown there."),
                f("toggle", Bool, "It turns something on and off."),
                f("checked", Bool, "A toggle that is on."),
                f("danger", Bool, "It deletes or discards."),
            ],
        },
        Record {
            name: "Run",
            doc: "Runs a registry command by its id. A command that takes a number (a frame, an amount) reads `number`, one that takes a text reads `text`; the others ignore both.",
            fields: &[f("command", Str, ""), f("number", F64, "NaN for none."), f("text", Str, "Empty for none.")],
        },
    ],
    messages: &["Run"],
};
