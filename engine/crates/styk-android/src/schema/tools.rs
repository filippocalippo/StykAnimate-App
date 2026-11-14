//! Block 25: All tools, the command palette of a phone.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "tools",
    block: 25,
    doc: "All tools: every command a person can run, grouped as the registry groups them, each with how it is done on a phone, what a phone does not have with the reason, and a search over the commands, Settings and Go to frame; and the menus a long press shows (the selection's, a project tab's).",
    section: Some("Tools"),
    records: &[
        Record {
            name: "Tools",
            doc: "The All tools page while it is open (`ShowTools`). It changes when a command's state does (the selection, the workspace) and as the search changes.",
            fields: &[
                f("shown", Bool, "The page is open: `groups` and `results` are filled only then."),
                f("query", Str, "The search; empty shows the groups."),
                f("groups", List("ToolGroup"), "Without a search: the recent commands (`recent`, when any), then each registry category in today's order, then what a phone does not have (`absent`, its tiles disabled with the reason)."),
                f("results", List("ToolResult"), "With a search: commands, Settings rows and Go to frame, best first."),
                f("menu_kind", U8, "The menu open (`ShowMenu`): 0 none, 1 the selection's, 2 a project tab's."),
                f("menu", List("MenuRow"), "Its rows in order; a submenu's rows follow it with `depth` 1. It changes with the selection."),
            ],
        },
        Record {
            name: "MenuRow",
            doc: "One row of a menu. A command row runs with `RunTool(command)`; a project row (`document` not 0) with `Activate(document)`; the menu then closes (`HideMenu`).",
            fields: &[
                f("kind", U8, "0 a row, 1 a separator, 2 a group's name, 3 a submenu (its rows follow)."),
                f("depth", U8, "0, or 1 inside a submenu."),
                f("command", Str, "The registry command, or empty."),
                f("document", U64, "The project a row brings to the front, or 0."),
                f("label", Str, ""),
                f("icon", Str, "Its glyph, or empty."),
                f("enabled", Bool, ""),
                f("checked", U8, "0 not a toggle, 1 off, 2 on."),
                f("danger", Bool, "It removes something: red."),
            ],
        },
        Record {
            name: "ToolGroup",
            doc: "A group of tiles.",
            fields: &[f("id", Str, "`recent`, a registry category (`file`, `edit`, `animation`, …) or `absent`."), f("title", Str, ""), f("tools", List("Tool"), "")],
        },
        Record {
            name: "Tool",
            doc: "One command as a tile. A tap sends `RunTool(id)` (it is then among the recent commands); a disabled tile stays, greyed, with its reason.",
            fields: &[
                f("id", Str, "The registry command."),
                f("label", Str, ""),
                f("icon", Str, "Its glyph (`StykIcons.drawable(icon)`), or empty."),
                f("enabled", Bool, "It runs now."),
                f("reason", Str, "Why it does not (another workspace, nothing selected, not on a phone), or empty."),
                f("how", Str, "How it is done on a phone besides the tile (a gesture, a place): follows Settings › Gestures; empty when the tile is the way."),
                f("checked", U8, "0 not a toggle, 1 off, 2 on."),
                f("recent", Bool, "Ran lately."),
            ],
        },
        Record {
            name: "ToolResult",
            doc: "One result of a search, of a kind: a command (`tool`: run it with `RunTool`), a Settings row (open Settings with `ShowSettings(section)` at `setting`), or a frame (seek to `frame - 1`).",
            fields: &[
                f("kind", U8, "0 a command, 1 a Settings row, 2 a frame."),
                f("tool", List("Tool"), "The command (one) for kind 0; none otherwise."),
                f("label", Str, "What the result says: the command's label, the row's label, \"Go to frame 12\"."),
                f("detail", Str, "The row's section title for kind 1; empty otherwise."),
                f("setting", Str, "The row's setting for kind 1."),
                f("section", Str, "The row's section for kind 1."),
                f("frame", U32, "The frame, from 1, for kind 2."),
                f("first", U32, "The first matched character of `label` (code points), for a highlight."),
                f("length", U32, "How many characters from `first` matched (0 for none)."),
            ],
        },
        Record { name: "ShowTools", doc: "The All tools page is open, with this search (empty for the groups).", fields: &[f("query", Str, "")] },
        Record { name: "HideTools", doc: "The page closed: its facts stop crossing.", fields: &[] },
        Record { name: "RunTool", doc: "Runs a command from the page and remembers it among the recent commands (saved with Settings).", fields: &[f("id", Str, "")] },
        Record { name: "ShowMenu", doc: "Opens a menu a long press shows: 1 the selection's, 2 the tab of the project `document`.", fields: &[f("kind", U8, ""), f("document", U64, "")] },
        Record { name: "HideMenu", doc: "The menu closed.", fields: &[] },
    ],
    messages: &["ShowTools", "HideTools", "RunTool", "ShowMenu", "HideMenu"],
};
