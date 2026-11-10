//! What the VFX panel types into: a parameter's number, the list's search, the catalogue's and the key filter's searches,
//! a preset's name and an effect's new name. The toolkit's editor holds the words; each change reaches the core as the
//! panel's own events.

use crate::State;
use rune::{KeyEvent, TextEdit, Tx};
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::FieldEvent;
use trial_shell::core::number::StepKeys;
use trial_shell::core::vfx::model::{Binding, RowId};
use trial_shell::core::vfx::{Event, TextEvent};

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Field(Binding),
    Search,
    Catalogue,
    Channels,
    PresetName,
    Rename(RowId),
}

pub struct Typing {
    pub target: Target,
    pub edit: TextEdit,
    sent: String,
    held: bool,
}

fn send(s: &mut State, event: Event) {
    s.send(Command::Vfx(event));
}

fn words(s: &mut State, target: &Target, words: String) {
    match target {
        Target::Field(binding) => send(s, Event::Field { binding: binding.clone(), event: FieldEvent::Input(words) }),
        Target::Search => send(s, Event::Search(words)),
        Target::Catalogue => send(s, Event::CatalogueSearch(words)),
        Target::Channels => send(s, Event::ChannelSearch(words)),
        Target::PresetName => send(s, Event::PresetName(TextEvent::Input(words))),
        Target::Rename(row) => send(s, Event::Rename { row: row.clone(), event: TextEvent::Input(words) }),
    }
}

fn ended(s: &mut State, target: &Target, how: TextEvent) {
    match target {
        Target::Field(binding) => {
            let event = match how {
                TextEvent::Enter => FieldEvent::Enter,
                TextEvent::Escape => FieldEvent::Escape,
                _ => FieldEvent::Blur,
            };
            send(s, Event::Field { binding: binding.clone(), event });
        }
        Target::PresetName => send(s, Event::PresetName(how)),
        Target::Rename(row) => send(s, Event::Rename { row: row.clone(), event: how }),
        Target::Search | Target::Catalogue | Target::Channels => {}
    }
}

/// Begins typing in `target`, from `start`: all of it selected for a value or a name, the caret at the end of a search.
pub fn begin(s: &mut State, target: Target, start: String) {
    end(s);
    if let Target::Field(binding) = &target {
        send(s, Event::Field { binding: binding.clone(), event: FieldEvent::Focus });
    }
    let mut edit = TextEdit::new(start.clone());
    let end = edit.text.len();
    if matches!(target, Target::Search | Target::Catalogue | Target::Channels) {
        edit.set_caret(end);
    } else {
        edit.set_selection(0, end);
    }
    edit.focused = true;
    s.vfx_ui.typing = Some(Typing { target, edit, sent: start, held: false });
}

/// Leaving the field commits what changed.
pub fn end(s: &mut State) {
    if let Some(typing) = s.vfx_ui.typing.take() {
        if typing.edit.text != typing.sent {
            words(s, &typing.target, typing.edit.text.clone());
        }
        ended(s, &typing.target, TextEvent::Blur);
    }
}

pub fn edit(s: &mut State) -> &mut TextEdit {
    let local = &mut s.vfx_ui;
    match local.typing.as_mut() {
        Some(typing) => &mut typing.edit,
        None => &mut local.spare,
    }
}

pub fn is(s: &State, target: &Target) -> bool {
    s.vfx_ui.typing.as_ref().is_some_and(|typing| typing.target == *target)
}

pub fn poll(s: &mut State) -> bool {
    let Some(typing) = s.vfx_ui.typing.as_mut() else { return false };
    if typing.edit.focused {
        typing.held = true;
    }
    if typing.edit.text != typing.sent {
        typing.sent = typing.edit.text.clone();
        let (target, text) = (typing.target.clone(), typing.edit.text.clone());
        words(s, &target, text);
        return true;
    }
    if typing.held && !typing.edit.focused {
        end(s);
        return true;
    }
    false
}

/// Enter commits, Escape puts back, the arrows step a number (Shift a tenth, Alt a hundredth).
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(target) = s.vfx_ui.typing.as_ref().map(|typing| typing.target.clone()) else { return false };
    match &event.key {
        rune::Key::Enter => {
            if let Some(typing) = s.vfx_ui.typing.take() {
                if typing.edit.text != typing.sent {
                    words(s, &target, typing.edit.text.clone());
                }
            }
            ended(s, &target, TextEvent::Enter);
            if matches!(target, Target::Field(_)) {
                ended(s, &target, TextEvent::Blur);
            }
            tx.blur();
            true
        }
        rune::Key::Escape => {
            s.vfx_ui.typing = None;
            ended(s, &target, TextEvent::Escape);
            if matches!(target, Target::Search | Target::Catalogue | Target::Channels) {
                words(s, &target, String::new());
            }
            tx.blur();
            true
        }
        rune::Key::Up | rune::Key::Down => {
            let Target::Field(binding) = target else { return false };
            let direction = if matches!(event.key, rune::Key::Up) { 1 } else { -1 };
            send(s, Event::Field { binding: binding.clone(), event: FieldEvent::KeyStep { direction, keys: StepKeys { shift: event.mods.shift, alt: event.mods.alt } } });
            let shown = super::draft(s, &binding);
            if let (Some(shown), Some(typing)) = (shown, s.vfx_ui.typing.as_mut()) {
                typing.edit.replace_text(shown.clone());
                let end = typing.edit.text.len();
                typing.edit.set_selection(0, end);
                typing.sent = shown;
            }
            true
        }
        _ => false,
    }
}

pub fn key_up(s: &mut State, event: &KeyEvent) -> bool {
    let Some(Target::Field(binding)) = s.vfx_ui.typing.as_ref().map(|typing| typing.target.clone()) else { return false };
    if matches!(event.key, rune::Key::Up | rune::Key::Down) {
        send(s, Event::Field { binding, event: FieldEvent::KeyEnd });
        return true;
    }
    false
}
