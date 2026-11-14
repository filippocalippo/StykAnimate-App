//! The `selection` part's messages: the Properties panel's rows, buttons, sections and rename, and the Background dialog.
//! A row is found by its section and its place in the section's walk (`facts::selection::walk`), the order the facts
//! list rows in; what it does is the panel's own event for that row (the desktop's view sends the same).

use std::sync::Arc;

use styk_core::commands::Command;
use styk_core::inspector::background::Event as Background;
use styk_core::inspector::model::{Action, Button, Row};
use styk_core::inspector::{Event, FieldEvent, RenameEvent, TextEvent};

use super::{unknown, Turn};
use crate::app::facts::selection::nth;
use crate::wire::Read;

fn inspector(turn: &mut Turn, event: Event) {
    turn.host.send(Command::Inspector(event));
}

/// A button's press: its registry command, or the panel's own action.
fn press(turn: &mut Turn, button: &Button) {
    if button.disabled { return; }
    match button.action {
        Action::Command(id) => turn.host.send(Command::Run(id)),
        Action::Panel(action) => inspector(turn, Event::Act(action)),
    }
}

/// A number as the panel's field takes it typed.
fn typed(number: f64) -> String { number.to_string() }

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let model = turn.host.core.inspector().model().cloned();
    let section_rows = |id: &str| model.as_ref().and_then(|model| model.sections.iter().find(|section| section.id == id).cloned());
    match message {
        "EditProperty" => {
            let id = read.str("section")?;
            let index = read.u32("row")? as usize;
            let phase = read.u8("phase")?;
            let number = read.f64("number")?;
            let text = read.str("text")?.to_string();
            let on = read.bool("on")?;
            let Some(section) = section_rows(id) else {
                turn.host.notify_failure(format!("the Properties panel has no section {id}"));
                return Ok(());
            };
            let Some(row) = nth(&section.rows, index).cloned() else {
                turn.host.notify_failure(format!("the section {id} has no row {index}"));
                return Ok(());
            };
            match row {
                Row::Number(styk_core::inspector::model::NumberRow { key, .. }) | Row::Stepper(styk_core::inspector::model::StepperRow { field: styk_core::inspector::model::NumberRow { key, .. }, .. }) => {
                    let field = |event| Command::Inspector(Event::Field(key, event));
                    match phase {
                        0 => turn.host.send(field(FieldEvent::Focus)),
                        1 if number.is_finite() => turn.host.send(field(FieldEvent::Input(typed(number)))),
                        2 => {
                            if number.is_finite() { turn.host.send(field(FieldEvent::Input(typed(number)))); }
                            turn.host.send(field(FieldEvent::Enter));
                        }
                        3 => turn.host.send(field(FieldEvent::Escape)),
                        _ => {}
                    }
                }
                Row::Switch(switch) => inspector(turn, Event::Toggle(switch.toggle, on)),
                Row::Select(select) if phase == 2 => {
                    if select.options.iter().any(|option| *option.value == *text && !option.disabled) { inspector(turn, Event::Choose(select.choice, Arc::from(text.as_str()))); }
                }
                Row::Segmented(segmented) if phase == 2 => {
                    if let Some((value, _)) = segmented.options.iter().find(|(value, _)| *value == text) { inspector(turn, Event::Segment(segmented.segments, value)); }
                }
                Row::Text(row) => {
                    let event = match phase {
                        0 => Some(TextEvent::Focus),
                        1 => Some(TextEvent::Input(text.clone())),
                        2 => {
                            inspector(turn, Event::Text(row.key, TextEvent::Input(text.clone())));
                            Some(TextEvent::Enter)
                        }
                        3 => Some(TextEvent::Escape),
                        _ => None,
                    };
                    if let Some(event) = event { inspector(turn, Event::Text(row.key, event)); }
                }
                Row::Color(color) if !color.disabled => inspector(turn, Event::Color(color.target)),
                _ => {}
            }
        }
        "ToggleSection" => {
            let id = read.str("section")?;
            match section_rows(id) {
                Some(section) => turn.host.send(Command::Inspector(Event::Section { id: section.id, open: !section.open })),
                None => turn.host.notify_failure(format!("the Properties panel has no section {id}")),
            }
        }
        "PressButton" => {
            let id = read.str("section")?;
            let index = read.u32("row")?;
            let button = read.u32("button")? as usize;
            let Some(section) = section_rows(id) else {
                turn.host.notify_failure(format!("the Properties panel has no section {id}"));
                return Ok(());
            };
            if index == u32::MAX {
                if let Some(action) = section.actions.get(button) { press(turn, action); }
                return Ok(());
            }
            match nth(&section.rows, index as usize).cloned() {
                Some(Row::Actions(actions)) => if let Some(action) = actions.items.get(button) { press(turn, action) },
                Some(Row::Stepper(stepper)) => press(turn, if button == 0 { &stepper.down } else { &stepper.up }),
                Some(Row::Pager { previous, next, .. }) => press(turn, if button == 0 { &previous } else { &next }),
                Some(Row::Item { row, pick, .. }) => match button {
                    0 => inspector(turn, Event::Act(pick)),
                    n => if let Some(action) = row.actions.get(n - 1) { press(turn, action) },
                },
                Some(Row::Swatches { items, .. }) => if let Some(swatch) = items.get(button).filter(|swatch| !swatch.disabled) { inspector(turn, Event::Color(swatch.target)) },
                Some(Row::Group { head, .. }) => {
                    let swatches = usize::from(head.swatch.is_some());
                    if button < swatches {
                        if let Some(swatch) = head.swatch.as_ref().filter(|swatch| !swatch.disabled) { inspector(turn, Event::Color(swatch.target)); }
                    } else if let Some(action) = head.actions.get(button - swatches) {
                        press(turn, action);
                    }
                }
                Some(Row::Color(color)) if !color.disabled => inspector(turn, Event::Color(color.target)),
                _ => turn.host.notify_failure(format!("the section {id} has no button {button} on row {index}")),
            }
        }
        "SwitchSection" => {
            let id = read.str("section")?;
            let on = read.bool("on")?;
            if let Some(switch) = section_rows(id).and_then(|section| section.switch) { inspector(turn, Event::Toggle(switch.toggle, on)); }
        }
        "RenameTarget" => {
            let phase = read.u8("phase")?;
            let text = read.str("text")?.to_string();
            let event = match phase {
                0 => RenameEvent::Begin,
                1 => RenameEvent::Input(text),
                2 => {
                    if !text.is_empty() {
                        inspector(turn, Event::Rename(RenameEvent::Begin));
                        inspector(turn, Event::Rename(RenameEvent::Input(text)));
                    }
                    RenameEvent::Commit
                }
                _ => RenameEvent::Cancel,
            };
            inspector(turn, Event::Rename(event));
        }
        "BackgroundSearch" => { let text = read.str("text")?.to_string(); inspector(turn, Event::Background(Background::Search(text))); }
        "BackgroundChoose" => { let id = read.u32("id")?; inspector(turn, Event::Background(Background::Choose(id))); }
        "BackgroundName" => { let text = read.str("text")?.to_string(); inspector(turn, Event::Background(Background::Name(text))); }
        "BackgroundRename" => inspector(turn, Event::Background(Background::Rename)),
        "BackgroundUse" => inspector(turn, Event::Background(Background::Use)),
        "BackgroundApply" => inspector(turn, Event::Background(Background::Apply)),
        "BackgroundClose" => inspector(turn, Event::Background(Background::Close)),
        other => return Err(unknown("selection", other)),
    }
    Ok(())
}
