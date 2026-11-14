//! The `home` part's messages: what Home browses, the window it shows, opening a project and arranging the list.

use styk_core::home::Scope;
use styk_core::overlay::dialog::{self, Accepted, Answer, Purpose};
use styk_host::library::Change;
use styk_host::Host;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "HomeView" => {
            let screen = &mut turn.state.screens.home;
            screen.scope = Scope::of(read.u8("scope")?, read.str("folder")?);
            screen.query = read.str("query")?.trim().to_string();
            screen.first = 0;
        }
        "HomeWindow" => {
            let screen = &mut turn.state.screens.home;
            screen.first = read.u32("first")?;
            screen.count = read.u32("count")?.clamp(1, 200);
        }
        "OpenProject" => turn.host.open_listed(read.str("id")?),
        "PinProject" => turn.host.library_change(Change::Pin(read.str("id")?.to_string(), read.bool("pinned")?)),
        "FileProject" => turn.host.library_change(Change::File(read.str("id")?.to_string(), read.str("folder")?.to_string())),
        "RemoveProject" => turn.host.library_change(Change::Remove(read.str("id")?.to_string())),
        "CreateFolder" => turn.host.library_change(Change::CreateFolder(read.str("name")?.to_string())),
        "RenameFolder" => turn.host.library_change(Change::RenameFolder(read.str("from")?.to_string(), read.str("to")?.to_string())),
        "DeleteFolder" => turn.host.library_change(Change::DeleteFolder(read.str("name")?.to_string())),
        "RefreshHome" => turn.host.library_change(Change::Refresh),
        "AskFolder" => {
            // Fields are read in the schema's order.
            let kind = read.u8("kind")?;
            let name = read.str("name")?.to_string();
            let purpose = match kind {
                1 => Purpose::RenameFolder(name),
                2 => Purpose::DeleteFolder(name),
                _ => Purpose::NewFolder,
            };
            let screen = &mut turn.state.screens.home;
            screen.asks += 1;
            screen.ask = Some(dialog::open(screen.asks, purpose, turn.host.core.presentation()));
        }
        "AnswerAsk" => {
            let (id, text, confirmed, cancelled) = (read.u64("id")?, read.str("text")?.to_string(), read.bool("confirmed")?, read.bool("cancelled")?);
            let answer = if cancelled {
                Answer::Cancelled
            } else if confirmed {
                Answer::Confirmed
            } else {
                Answer::Text(text)
            };
            let Some(ask) = turn.state.screens.home.ask.clone().filter(|ask| ask.id == id) else { return Ok(()) };
            let empty = styk_core::shell::library::Library::default();
            let library = turn.host.library().map_or(&empty, |lane| &lane.latest().library);
            match dialog::check(&ask, &answer, library) {
                Ok(accepted) => {
                    turn.state.screens.home.ask = None;
                    match accepted {
                        Accepted::CreateFolder(name) => turn.host.library_change(Change::CreateFolder(name)),
                        Accepted::RenameFolder { from, to } => turn.host.library_change(Change::RenameFolder(from, to)),
                        Accepted::DeleteFolder(name) => turn.host.library_change(Change::DeleteFolder(name)),
                        Accepted::Nothing => {}
                    }
                }
                Err(message) => {
                    let error = turn.host.core.presentation().text(&message);
                    if let Some(open) = &mut turn.state.screens.home.ask {
                        open.error = error;
                    }
                }
            }
        }
        "HomeNew" => {
            let canvas = read.str("canvas")?;
            let Some((_, _, width, height)) = styk_core::shell::startup::CANVASES.iter().find(|(id, ..)| *id == canvas).copied() else {
                turn.host.notify_failure(format!("there is no canvas {canvas}"));
                return Ok(());
            };
            match Host::startup_document() {
                Ok(startup) => turn.host.open_document(styk_core::shell::startup::on_canvas(&startup, width, height), String::new()),
                Err(error) => turn.host.notify_failure(error),
            }
        }
        "HomeShow" => {
            let shown = read.bool("shown")?;
            // With no project open Home is the page itself: there is nothing to leave it for.
            if turn.host.core.documents.active().is_some() && turn.host.shell().home() != shown {
                turn.host.shell_event(styk_core::shell::Event::Home);
            }
        }
        "HomeZone" => turn.host.core.set_utc_offset(read.i32("minutes")?),
        other => return Err(unknown("home", other)),
    }
    Ok(())
}
