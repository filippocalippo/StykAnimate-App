//! Block 16: Settings and the front-end preferences.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "settings",
    block: 16,
    doc: "Settings: the page (its sections and a section's rows, or a search's), the front-end preferences an interface keeps through the core (the hand, the bar, quick tools, gestures, haptics, hints), and setting any setting.",
    section: Some("Settings"),
    records: &[
        Record {
            name: "Settings",
            doc: "The settings an interface reads. It changes when one of them does (a message of this part, a loaded file).",
            fields: &[f(
                "preferences",
                List("SettingValue"),
                "Every front-end preference, in `Preferences.ALL`'s order, with its value now (its default until the person changes it). Read one with its typed key: `Preferences.HAND.of(facts.settings)`.",
            ),
            f("shown", Bool, "The Settings page is open (`ShowSettings`): `sections` and `rows` are filled only then."),
            f("sections", List("SettingsSection"), "The page's sections on this device, in order (a phone has Gestures and no wheel rows)."),
            f("section", Str, "The section `rows` shows; empty while a search shows."),
            f("query", Str, "The search `rows` shows; empty for a section."),
            f("rows", List("SettingRow"), "The section's rows in order, or the search's best first. A row changes when its value does."),
            f("applied", List("SettingValue"), "The settings the interface applies itself, always: `theme` (`system`, `light`, `dark`), `uiScale` (a percentage) and `uiScaleMode` (`auto`: follow the system, `manual`: `uiScale`), `locale` (the labels already follow it).")],
        },
        Record {
            name: "SettingsSection",
            doc: "A section of Settings.",
            fields: &[f("id", Str, "`interface`, `canvas`, `animation`, `gestures`."), f("title", Str, ""), f("icon", Str, "Its glyph: `StykIcons.drawable(icon)`.")],
        },
        Record {
            name: "SettingRow",
            doc: "One setting's row, in the interface's language. A change sends `SetSetting(key, value)` with an option's value, a slider's number, `true`/`false` or `#rrggbb`.",
            fields: &[
                f("key", Str, "The setting."),
                f("section", Str, "Its section's id (a search's rows come from every section)."),
                f("section_title", Str, ""),
                f("group", Str, "The title of the group it is in: rows of one group follow each other."),
                f("label", Str, ""),
                f("hint", Str, "A line under the label, or empty."),
                f("control", U8, "0 switch, 1 choice (segmented or a list), 2 slider, 3 one of the options (numbers), 4 colour, 5 language."),
                f("value", Str, "Its value now in the text form `SetSetting` takes."),
                f("shown", Str, "The value as the row shows it: `120%`, `5px`, an option's label, a language's name."),
                f("options", List("SettingOption"), "A choice's, the numbers' or the languages' options."),
                f("min", F64, "A slider's range and step (0 otherwise)."),
                f("max", F64, ""),
                f("step", F64, ""),
                f("default", Bool, "It holds its default: a reset would change nothing."),
            ],
        },
        Record { name: "SettingOption", doc: "One option of a row.", fields: &[f("value", Str, "In the text form `SetSetting` takes."), f("label", Str, "")] },
        Record {
            name: "SettingValue",
            doc: "A setting and its value in text form.",
            fields: &[
                f("key", Str, "Its name (`hand`, `theme`)."),
                f("value", Str, "`true` or `false`, a word, a number, `#rrggbb`, a language, or a list's ids joined by commas (empty for none)."),
            ],
        },
        Record {
            name: "SetSetting",
            doc: "Sets a setting (any of Settings, or a front-end preference) to a value in the text form `SettingValue` gives. A value it cannot hold is refused with a notice; the change is saved with the rest of Settings.",
            fields: &[f("key", Str, ""), f("value", Str, "")],
        },
        Record { name: "ResetSetting", doc: "Puts a setting back to its default.", fields: &[f("key", Str, "")] },
        Record {
            name: "AddSettingWord",
            doc: "Adds an id at the end of a list setting (a hint shown: `hintsSeen`): already there, nothing changes; full, the oldest gives way.",
            fields: &[f("key", Str, ""), f("word", Str, "")],
        },
        Record {
            name: "ShowSettings",
            doc: "The Settings page shows a section (`section`, an id of `sections`; empty for the first) or a search (`query` not empty).",
            fields: &[f("section", Str, ""), f("query", Str, "")],
        },
        Record { name: "HideSettings", doc: "The Settings page closed: its rows stop crossing.", fields: &[] },
    ],
    messages: &["SetSetting", "ResetSetting", "AddSettingWord", "ShowSettings", "HideSettings"],
};
