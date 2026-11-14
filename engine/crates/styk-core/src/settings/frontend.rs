//! Front-end preferences: what a phone's or a tablet's interface adds to Settings and keeps across launches (the hand,
//! the bar, the quick tools per kind of selection, each gesture's switch, haptics, teaching and the hints already seen),
//! stored by the core's settings owner in `settings.json`'s own section ([`SECTION`]) with the same writes, coalescing and
//! recovery as every other setting, so an interface invents no storage of its own.
//!
//! Each key is typed here once, with its default: [`KEYS`]. `settings::SettingId` has a variant per key (its section is
//! [`SECTION`]), so the one mutation path, `Settings::set`, refuses a value the key cannot hold, and the core reads a
//! switch it acts on (the multi-finger taps) the same way it reads any setting. A key the core does not act
//! on (the hand, the bar) is the interface's to apply; the core only keeps it.
//!
//! Plain data with no dependency: `cargo xtask android generate` reads this file (through `#[path]`) to write the typed
//! keys Kotlin uses (`generated/Preferences.kt`).

/// The section of `settings.json` the keys live in.
pub const SECTION: &str = "frontend";

/// What a key holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// On or off, and its default.
    Switch(bool),
    /// One of these words, and the default.
    Choice(&'static [&'static str], &'static str),
    /// An ordered list of short ids (command ids, hint ids): at most `max`, none twice, each [`word_ok`]; `default` until
    /// the person changes it.
    Words { max: usize, default: &'static [&'static str] },
}

/// One front-end preference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    /// Its name in `settings.json`'s section and in what crosses to the interface.
    pub key: &'static str,
    pub kind: Kind,
    /// What it means and who applies it: the interface reads this as its brief.
    pub doc: &'static str,
}

/// The longest id a [`Kind::Words`] list holds.
pub const WORD_MAX: usize = 48;

/// An id a list may hold: 1 to [`WORD_MAX`] ASCII letters, digits, `.`, `_`, `:` or `-` (a command id, a hint's name).
pub fn word_ok(word: &str) -> bool {
    (1..=WORD_MAX).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// Every front-end preference. Add a key at the end, with a variant of `settings::SettingId` of the same name.
pub const KEYS: &[Key] = &[
    Key {
        key: "hand",
        kind: Kind::Choice(&["right", "left"], "right"),
        doc: "The hand the person holds the phone in: with `left` every rail and row mirrors (time still reads forward). The interface applies it.",
    },
    Key {
        key: "bar",
        kind: Kind::Words { max: 9, default: &["undo", "toggle-onion", "timeline-tall", "previous-frame", "play", "next-frame", "add-frame"] },
        doc: "Animate's bar, in order: the registry commands its slots run (Arrange your desk adds Redo, Camera, Loop, Fit, Motion paths and the like). The interface lays it out; a command the registry does not have is skipped.",
    },
    Key {
        key: "quickFigure",
        kind: Kind::Words { max: 4, default: &["toggle-motion-paths", "duplicate", "delete"] },
        doc: "The quick tools beside a selected figure's name in its pill: registry commands, at most four.",
    },
    Key {
        key: "quickJoint",
        kind: Kind::Words { max: 4, default: &["segment-values", "toggle-motion-paths", "reset-pose"] },
        doc: "The quick tools of a selected joint's pill: registry commands, at most four.",
    },
    Key {
        key: "quickSeveral",
        kind: Kind::Words { max: 4, default: &["duplicate", "mirror", "delete"] },
        doc: "The quick tools of several selected figures' pill: registry commands, at most four.",
    },
    Key {
        key: "gestureMultiTap",
        kind: Kind::Switch(true),
        doc: "Two fingers tapped together undo, three redo (Settings › Gestures). The core acts on it: off, such a tap does nothing.",
    },
    Key {
        key: "gestureDoubleTapFit",
        kind: Kind::Switch(true),
        doc: "A double tap on a figure zooms to it, on empty space fits the stage (Settings › Gestures). The interface recognises the double tap and applies it (it runs `zoom-selection` or `zoom-reset`, or nothing when off).",
    },
    Key {
        key: "gestureTapCycle",
        kind: Kind::Switch(true),
        doc: "A second tap in the same place selects the joint underneath (Settings › Gestures). Kept for the stage's pick, which does not cycle yet.",
    },
    Key {
        key: "gestureFourFingerTap",
        kind: Kind::Switch(true),
        doc: "Four fingers tapped together hide everything but the animation, again to bring it back (Settings › Gestures). The interface applies it.",
    },
    Key {
        key: "gestureFlick",
        kind: Kind::Switch(true),
        doc: "A frame card flicked up duplicates it, down deletes it (Settings › Gestures). The interface's frames strip applies it.",
    },
    Key {
        key: "haptics",
        kind: Kind::Switch(true),
        doc: "A light tick when a drag snaps, a gesture commits or a limit is reached. The interface applies it.",
    },
    Key {
        key: "teach",
        kind: Kind::Switch(true),
        doc: "Teaching hints: a gesture is taught once, beside its control, when it would have helped. Off, no hint shows.",
    },
    Key {
        key: "hintsSeen",
        kind: Kind::Words { max: 64, default: &[] },
        doc: "The teaching hints already shown, by name: one never shows twice. Added to with `AddSettingWord`; reset to show them all again.",
    },
    Key {
        key: "timelineRows",
        kind: Kind::Choice(&["fit", "one"], "fit"),
        doc: "What the timeline shows when a project opens: every layer that fits (`fit`) or the frames strip alone (`one`).",
    },
    Key {
        key: "dimAtNight",
        kind: Kind::Switch(false),
        doc: "Dims the interface's chrome at night. The interface applies it.",
    },
];

/// The key named `name`.
pub fn key(name: &str) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.key == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_is_named_once_and_its_default_is_a_value_it_can_hold() {
        for (index, key) in KEYS.iter().enumerate() {
            assert!(KEYS[..index].iter().all(|other| other.key != key.key), "{} is named twice", key.key);
            assert!(!key.doc.is_empty(), "{} says what it is", key.key);
            match key.kind {
                Kind::Switch(_) => {}
                Kind::Choice(words, default) => assert!(words.contains(&default), "{}", key.key),
                Kind::Words { max, default } => {
                    assert!(default.len() <= max && default.iter().all(|word| word_ok(word)), "{}", key.key);
                    assert!(default.iter().enumerate().all(|(i, word)| !default[..i].contains(word)), "{}", key.key);
                }
            }
        }
    }

    #[test]
    fn a_word_is_a_short_id() {
        assert!(word_ok("toggle-onion") && word_ok("dev.export") && word_ok("hint:pose_1"));
        assert!(!word_ok("") && !word_ok("two words") && !word_ok("a,b") && !word_ok(&"x".repeat(WORD_MAX + 1)));
    }
}
