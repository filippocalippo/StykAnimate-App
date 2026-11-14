//! Block 16: Settings and the front-end preferences.

use super::Kind::*;
use super::{f, Part, Record};

pub const PART: Part = Part {
    name: "settings",
    block: 16,
    doc: "Settings: the front-end preferences an interface keeps through the core (the hand, the bar, quick tools, gestures, haptics, hints), and setting any setting.",
    section: Some("Settings"),
    records: &[
        Record {
            name: "Settings",
            doc: "The settings an interface reads. It changes when one of them does (a message of this part, a loaded file).",
            fields: &[f(
                "preferences",
                List("SettingValue"),
                "Every front-end preference, in `Preferences.ALL`'s order, with its value now (its default until the person changes it). Read one with its typed key: `Preferences.HAND.of(facts.settings)`.",
            )],
        },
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
    ],
    messages: &["SetSetting", "ResetSetting", "AddSettingWord"],
};
