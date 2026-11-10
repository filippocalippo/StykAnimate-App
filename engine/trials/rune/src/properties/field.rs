//! What Properties types into: a number field, the header's rename and a text row. The words being typed live in a
//! Rune `TextEdit` here (a cursor, a selection: the toolkit's own state); every change reaches the core as the
//! inspector's events, which own the value, its gesture and its undo entry. Nothing here computes a value.

use crate::State;
use rune::{KeyEvent, TextEdit, Tx};
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::model::{Row, TextKey};
use trial_shell::core::inspector::property::PropertyKey;
use trial_shell::core::inspector::{Event, FieldEvent, RenameEvent, TextEvent};
use trial_shell::core::number::StepKeys;

/// What is being typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Number(PropertyKey),
    Rename,
    Text(TextKey),
}

/// The field being typed in: its words as the toolkit edits them, and the words the core last heard.
pub struct Typing {
    pub target: Target,
    pub edit: TextEdit,
    sent: String,
    /// The toolkit has given it focus once: a later loss of focus is a blur.
    held: bool,
}

impl Typing {
    fn new(target: Target, words: String) -> Typing {
        let mut edit = TextEdit::new(words.clone());
        let end = edit.text.len();
        edit.set_selection(0, end);
        edit.focused = true;
        Typing { target, edit, sent: words, held: false }
    }
}

pub fn keys(event: &KeyEvent) -> StepKeys {
    StepKeys { shift: event.mods.shift, alt: event.mods.alt }
}

fn send(s: &mut State, target: Target, words: Option<String>, what: Words) {
    let event = match (target, what) {
        (Target::Number(key), Words::Focus) => Event::Field(key, FieldEvent::Focus),
        (Target::Number(key), Words::Input) => Event::Field(key, FieldEvent::Input(words.unwrap_or_default())),
        (Target::Number(key), Words::Enter) => Event::Field(key, FieldEvent::Enter),
        (Target::Number(key), Words::Escape) => Event::Field(key, FieldEvent::Escape),
        (Target::Number(key), Words::Blur) => Event::Field(key, FieldEvent::Blur),
        (Target::Rename, Words::Focus) => Event::Rename(RenameEvent::Begin),
        (Target::Rename, Words::Input) => Event::Rename(RenameEvent::Input(words.unwrap_or_default())),
        (Target::Rename, Words::Enter | Words::Blur) => Event::Rename(RenameEvent::Commit),
        (Target::Rename, Words::Escape) => Event::Rename(RenameEvent::Cancel),
        (Target::Text(key), Words::Focus) => Event::Text(key, TextEvent::Focus),
        (Target::Text(key), Words::Input) => Event::Text(key, TextEvent::Input(words.unwrap_or_default())),
        (Target::Text(key), Words::Enter) => Event::Text(key, TextEvent::Enter),
        (Target::Text(key), Words::Escape) => Event::Text(key, TextEvent::Escape),
        (Target::Text(key), Words::Blur) => Event::Text(key, TextEvent::Blur),
    };
    s.send(Command::Inspector(event));
}

#[derive(Clone, Copy)]
enum Words {
    Focus,
    Input,
    Enter,
    Escape,
    Blur,
}

/// Begins typing in `target`, starting from `words`, all of them selected (select all on focus, as today's fields do).
pub fn begin(s: &mut State, target: Target, words: String) {
    end(s);
    send(s, target, None, Words::Focus);
    // A number field shows what the core's field model holds once it has focus (the value at its edit precision).
    let words = match target {
        Target::Number(key) => s.session.core().inspector().field().filter(|field| field.key == key).map(|field| field.text).unwrap_or(words),
        _ => words,
    };
    s.properties_ui.typing = Some(Typing::new(target, words));
}

/// Ends what is being typed: leaving the field commits what changed (an input's `change` on blur).
pub fn end(s: &mut State) {
    if let Some(typing) = s.properties_ui.typing.take() {
        flush(s, &typing);
        send(s, typing.target, None, Words::Blur);
    }
}

/// The words typed since the core last heard them.
fn flush(s: &mut State, typing: &Typing) {
    if typing.edit.text != typing.sent {
        send(s, typing.target, Some(typing.edit.text.clone()), Words::Input);
    }
}

/// The text editor the view binds: the field being typed in, else a spare one nobody shows.
pub fn edit(s: &mut State) -> &mut TextEdit {
    let local = &mut s.properties_ui;
    match local.typing.as_mut() {
        Some(typing) => &mut typing.edit,
        None => &mut local.spare,
    }
}

/// This part's turn: words typed reach the core; a field the toolkit took focus from is left.
pub fn poll(s: &mut State) -> bool {
    let Some(typing) = s.properties_ui.typing.as_mut() else { return false };
    if typing.edit.focused {
        typing.held = true;
    }
    if typing.edit.text != typing.sent {
        let (target, words) = (typing.target, typing.edit.text.clone());
        typing.sent = words.clone();
        send(s, target, Some(words), Words::Input);
        return true;
    }
    if typing.held && !typing.edit.focused {
        end(s);
        return true;
    }
    false
}

/// A key while a field has focus, before its editor: Enter commits, Escape puts the value back, Tab moves on, the
/// arrows step a number (Shift a tenth, Alt a hundredth).
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(typing) = s.properties_ui.typing.as_ref() else { return false };
    let target = typing.target;
    match (&event.key, target) {
        (rune::Key::Enter, _) => {
            let typing = s.properties_ui.typing.take().expect("a field is being typed in");
            flush(s, &typing);
            send(s, target, None, Words::Enter);
            send(s, target, None, Words::Blur);
            tx.blur();
            true
        }
        (rune::Key::Escape, _) => {
            s.properties_ui.typing = None;
            send(s, target, None, Words::Escape);
            send(s, target, None, Words::Blur);
            tx.blur();
            true
        }
        (rune::Key::Tab, Target::Number(key)) => {
            let next = neighbour(s, key, if event.mods.shift { -1 } else { 1 });
            end(s);
            match next {
                Some((next, words)) => begin(s, Target::Number(next), words),
                None => tx.blur(),
            }
            true
        }
        (rune::Key::Up | rune::Key::Down, Target::Number(key)) => {
            let direction = if matches!(event.key, rune::Key::Up) { 1 } else { -1 };
            if let Some(typing) = s.properties_ui.typing.take() {
                flush(s, &typing);
                s.properties_ui.typing = Some(typing);
            }
            s.send(Command::Inspector(Event::Field(key, FieldEvent::KeyStep { direction, keys: keys(event) })));
            let shown = s.session.core().inspector().field().filter(|field| field.key == key).map(|field| field.text);
            if let (Some(words), Some(typing)) = (shown, s.properties_ui.typing.as_mut()) {
                typing.edit.replace_text(words.clone());
                let end = typing.edit.text.len();
                typing.edit.set_selection(0, end);
                typing.sent = words;
            }
            true
        }
        _ => false,
    }
}

/// An arrow released: a held step ends its gesture, one undo entry.
pub fn key_up(s: &mut State, event: &KeyEvent) -> bool {
    let Some(Target::Number(key)) = s.properties_ui.typing.as_ref().map(|typing| typing.target) else { return false };
    if matches!(event.key, rune::Key::Up | rune::Key::Down) {
        s.send(Command::Inspector(Event::Field(key, FieldEvent::KeyEnd)));
        return true;
    }
    false
}

/// The number field before or after `key` that takes typing, in the panel's order, with the words it shows.
fn neighbour(s: &State, key: PropertyKey, step: isize) -> Option<(PropertyKey, String)> {
    let model = s.inspector()?;
    let numbers: Vec<_> = model.numbers().into_iter().filter(|number| !number.disabled && !number.pending).collect();
    let at = numbers.iter().position(|number| number.key == key)?;
    let next = numbers.get(at.checked_add_signed(step)?)?;
    Some((next.key, super::number_words(next)))
}

/// Whether a row (a text row of the panel) is being typed in.
pub fn typing_text(s: &State, row: &Row) -> bool {
    matches!((row, s.properties_ui.typing.as_ref().map(|typing| typing.target)), (Row::Text(text), Some(Target::Text(key))) if text.key == key)
}
