//! The `home` part's messages: arranging the project list, opening and filing projects, a new animation on a canvas, the
//! recovery offer's answers, and going Home and back.

use styk_core::commands::Command;
use styk_core::recovery::model::Event as Recovery;
use styk_core::shell::library::Sort;
use styk_core::shell::startup::{on_canvas, CANVASES};
use styk_host::library::Change;
use styk_host::Host;
use styk_services::recovery::Slot;

use super::{unknown, Turn};
use crate::wire::Read;

/// A recovery copy by the id the facts gave it.
fn slot(id: &str) -> Option<Slot> {
    if id == Slot::legacy().id() { Some(Slot::legacy()) } else { Slot::named(id) }
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "HomeArrange" => {
            let home = &mut turn.state.home;
            home.query = read.str("query")?.chars().take(200).collect();
            home.folder = read.str("folder")?.to_string();
            home.pinned_only = read.bool("pinned_only")?;
            home.sort = match read.u8("sort")? {
                1 => Sort::Name,
                2 => Sort::Changed,
                _ => Sort::Opened,
            };
        }
        "HomeOpen" => {
            let id = read.str("id")?.to_string();
            turn.host.open_listed(&id);
        }
        "HomePin" => {
            let (id, pinned) = (read.str("id")?.to_string(), read.bool("pinned")?);
            turn.host.library_change(Change::Pin(id, pinned));
        }
        "HomeFile" => {
            let (id, folder) = (read.str("id")?.to_string(), read.str("folder")?.to_string());
            turn.host.library_change(Change::File(id, folder));
        }
        "HomeRemove" => {
            let id = read.str("id")?.to_string();
            turn.host.library_change(Change::Remove(id));
        }
        "HomeCreateFolder" => {
            let name = read.str("name")?.to_string();
            turn.host.library_change(Change::CreateFolder(name));
        }
        "HomeRenameFolder" => {
            let (from, to) = (read.str("from")?.to_string(), read.str("to")?.to_string());
            // A folder shown keeps being shown under its new name.
            if turn.state.home.folder == from {
                turn.state.home.folder = styk_core::shell::library::clean_folder(&to);
            }
            turn.host.library_change(Change::RenameFolder(from, to));
        }
        "HomeDeleteFolder" => {
            let name = read.str("name")?.to_string();
            if turn.state.home.folder == name {
                turn.state.home.folder.clear();
            }
            turn.host.library_change(Change::DeleteFolder(name));
        }
        "HomeNew" => {
            let canvas = read.str("canvas")?;
            let Some(&(_, _, width, height)) = CANVASES.iter().find(|(id, ..)| *id == canvas) else {
                return Err(format!("there is no canvas {canvas}"));
            };
            match Host::startup_document() {
                Ok(startup) => turn.host.open_document(on_canvas(&startup, width, height), String::new()),
                Err(error) => turn.host.notify_failure(error),
            }
        }
        "HomeRefresh" => turn.host.library_change(Change::Refresh),
        "HomeRecovery" => {
            let (act, id) = (read.u8("act")?, read.str("slot")?);
            let events = match act {
                0 => vec![Recovery::NotNow],
                1 => vec![Recovery::Restore],
                2 | 3 => {
                    let Some(slot) = slot(id) else { return Err(format!("there is no recovery copy {id}")) };
                    vec![Recovery::Pick(slot), if act == 2 { Recovery::RestoreChosen } else { Recovery::DiscardChosen }]
                }
                other => return Err(format!("there is no recovery answer {other}")),
            };
            for event in events {
                turn.host.send(Command::Recovery(event));
            }
        }
        "HomeShow" => {
            let shown = read.bool("shown")?;
            // Home over the open projects: the shell's own page, which a project coming to front also ends.
            if turn.host.shell().home() != shown && turn.host.core.documents.active().is_some() {
                turn.host.shell_event(styk_core::shell::Event::Home);
            }
        }
        "HomeZone" => {
            let minutes = read.i32("minutes")?.clamp(-14 * 60, 14 * 60);
            turn.state.home.zone = minutes;
            turn.host.core.set_utc_offset(minutes);
        }
        other => return Err(unknown("home", other)),
    }
    Ok(())
}
