//! Rune's keys as the physical key names of the core's shortcut registry (`KeyZ`, `Digit1`, `ArrowLeft`, `F2`).
//!
//! Rune reports what a key types; the registry names keys by place on a US keyboard, as today's app reads
//! `KeyboardEvent.code`. Rune already gives a Ctrl chord its US letter on other layouts (`Key::Command`), so the map
//! from a typed character back to its place is the US one.

use rune::{Key, KeyEvent};
use trial_shell::core::text_entry::Chord;

/// The registry's name of the key, and whether the character itself implied Shift (`?` is Shift+Slash).
fn code(text: char) -> Option<(String, bool)> {
    let lower = text.to_ascii_lowercase();
    if lower.is_ascii_lowercase() {
        return Some((format!("Key{}", lower.to_ascii_uppercase()), text.is_ascii_uppercase()));
    }
    if text.is_ascii_digit() {
        return Some((format!("Digit{text}"), false));
    }
    let (name, shifted) = match text {
        ' ' => ("Space", false),
        ',' => ("Comma", false),
        '<' => ("Comma", true),
        '.' => ("Period", false),
        '>' => ("Period", true),
        '/' => ("Slash", false),
        '?' => ("Slash", true),
        ';' => ("Semicolon", false),
        ':' => ("Semicolon", true),
        '\'' => ("Quote", false),
        '"' => ("Quote", true),
        '[' => ("BracketLeft", false),
        '{' => ("BracketLeft", true),
        ']' => ("BracketRight", false),
        '}' => ("BracketRight", true),
        '\\' => ("Backslash", false),
        '|' => ("Backslash", true),
        '-' => ("Minus", false),
        '_' => ("Minus", true),
        '=' => ("Equal", false),
        '+' => ("Equal", true),
        '`' => ("Backquote", false),
        '~' => ("Backquote", true),
        '!' => ("Digit1", true),
        '@' => ("Digit2", true),
        '#' => ("Digit3", true),
        '$' => ("Digit4", true),
        '%' => ("Digit5", true),
        '^' => ("Digit6", true),
        '&' => ("Digit7", true),
        '*' => ("Digit8", true),
        '(' => ("Digit9", true),
        ')' => ("Digit0", true),
        _ => return None,
    };
    Some((name.to_string(), shifted))
}

/// The registry's name of a key Rune reports, without modifiers.
pub fn name(key: &Key) -> Option<String> {
    Some(match key {
        Key::Text(text) => return text.chars().next().and_then(code).map(|(name, _)| name),
        Key::Command(c) => return code(*c).map(|(name, _)| name),
        Key::Enter => "Enter".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Left => "ArrowLeft".into(),
        Key::Right => "ArrowRight".into(),
        Key::Up => "ArrowUp".into(),
        Key::Down => "ArrowDown".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::Insert => "Insert".into(),
        Key::Escape => "Escape".into(),
        Key::Tab => "Tab".into(),
        Key::Function(n) => format!("F{n}"),
        Key::ContextMenu => "ContextMenu".into(),
        _ => return None,
    })
}


/// The chord of a key press, as the registry reads it.
pub fn chord(event: &KeyEvent) -> Option<Chord> {
    let mods = event.mods;
    let (key, implied_shift, command) = match &event.key {
        Key::Text(text) => {
            let mut chars = text.chars();
            let first = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            let (name, shifted) = code(first)?;
            (name, shifted, false)
        }
        Key::Command(c) => {
            let (name, shifted) = code(*c)?;
            (name, shifted, true)
        }
        other => (name(other)?, false, false),
    };
    let ctrl = command || mods.ctrl || (!cfg!(target_os = "macos") && mods.cmd);
    let meta = cfg!(target_os = "macos") && mods.cmd;
    Some(Chord { key, ctrl, alt: mods.alt, shift: mods.shift || implied_shift, meta, alt_graph: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_characters_name_their_us_keys() {
        assert_eq!(code('z'), Some(("KeyZ".into(), false)));
        assert_eq!(code('Z'), Some(("KeyZ".into(), true)));
        assert_eq!(code('?'), Some(("Slash".into(), true)));
        assert_eq!(code(','), Some(("Comma".into(), false)));
        assert_eq!(code('1'), Some(("Digit1".into(), false)));
    }
}
