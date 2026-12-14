//! The `documents` part's messages: opening, creating and switching projects.

use std::sync::Arc;

use styk_host::Host;
use styk_services::files::FileTarget;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "OpenFile" => {
            let path = read.str("path")?;
            let target = FileTarget::new(path);
            // A test core's files are in memory: the file is read from disk into them first, and stays there.
            if let Some(test) = &turn.state.test {
                match std::fs::read(path) {
                    Ok(bytes) => test.files.put(target.clone(), Arc::from(bytes)),
                    Err(error) => {
                        turn.host.notify_failure(format!("{path}: {error}"));
                        return Ok(());
                    }
                }
            }
            turn.host.open(target);
        }
        "OpenAddress" => {
            let (address, name, mime) = (read.str("address")?, read.str("name")?, read.str("mime")?);
            let read_only = read.bool("read_only")?;
            let target = FileTarget::content(address, name);
            let target = if read_only { target.read_only() } else { target };
            turn.host.open(if mime.is_empty() { target } else { target.with_mime(mime) });
        }
        "NewDocument" => match Host::startup_document() {
            Ok(document) => turn.host.open_document(document, String::new()),
            Err(error) => turn.host.notify_failure(error),
        },
        "Activate" => {
            let document = read.u64("document")?;
            turn.host.send(styk_core::commands::Command::Activate(styk_core::identity::DocumentId::preview(document)));
        }
        other => return Err(unknown("documents", other)),
    }
    Ok(())
}
