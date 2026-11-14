//! The `properties` part's messages: the movieclip dialog, a Properties row's buttons, a section's switch, renaming the
//! target, the Background dialog. A row is found as the `selection` part's messages find it (`facts::selection::walk`).

use styk_core::commands::Command;
use styk_core::inspector::background::Event as Background;
use styk_core::inspector::model::{Action, Button, Row};
use styk_core::inspector::{Event, RenameEvent};
use styk_core::movieclips::{Contents, Event as Movieclip};

use super::{unknown, Turn};
use crate::app::facts::selection::nth;
use crate::wire::Read;

fn inspector(turn: &mut Turn, event: Event) {
    turn.host.send(Command::Inspector(event));
}

fn movieclip(turn: &mut Turn, event: Movieclip) {
    turn.host.send(Command::Movieclip(event));
}

/// A button's press: its registry command, or the panel's own action.
fn press(turn: &mut Turn, button: &Button) {
    if button.disabled { return; }
    match button.action {
        Action::Command(id) => turn.host.send(Command::Run(id)),
        Action::Panel(action) => inspector(turn, Event::Act(action)),
    }
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let model = turn.host.core.inspector().model().cloned();
    let section_rows = |id: &str| model.as_ref().and_then(|model| model.sections.iter().find(|section| section.id == id).cloned());
    match message {
        "MovieclipName" => { let name = read.str("name")?.to_string(); movieclip(turn, Movieclip::Name(name)); }
        "MovieclipStart" => { let frame = read.f64("frame")?; movieclip(turn, Movieclip::Start(frame)); }
        "MovieclipEnd" => { let frame = read.f64("frame")?; movieclip(turn, Movieclip::End(frame)); }
        "MovieclipContents" => { let all = read.u8("contents")? == 1; movieclip(turn, Movieclip::Contents(if all { Contents::All } else { Contents::Selected })); }
        "MovieclipReplace" => { let on = read.bool("on")?; movieclip(turn, Movieclip::Replace(on)); }
        "MovieclipCreate" => movieclip(turn, Movieclip::Create),
        "MovieclipDialogCancel" => movieclip(turn, Movieclip::Cancel),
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
        other => return Err(unknown("properties", other)),
    }
    Ok(())
}
