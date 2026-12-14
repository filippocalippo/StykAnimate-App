//! Messages in (docs/ANDROID.md, "The Kotlin API"): Kotlin's batches, decoded by [`crate::schema`] and run on the core's
//! thread in order. One file here per part with messages: its handler, listed in [`HANDLERS`]. The main thread only copies
//! the bytes it wrote; decoding and running happen here.

mod build;
mod core;
mod dialogs;
mod documents;
pub(super) mod effects;
mod home;
mod jobs;
mod lifecycle;
mod notices;
mod playhead;
mod properties;
mod registry;
mod selection;
mod recovery;
mod settings;
mod share;
mod sound;
pub mod stage;
mod timeline;
mod tools;

use styk_host::Host;

use super::state::State;
use crate::schema;
use crate::wire::{self, Read};

/// What a handler acts on: the host and the core's thread's state.
pub struct Turn<'a> {
    pub host: &'a mut Host,
    pub state: &'a mut State,
}

type Handle = fn(&mut Turn, &str, &mut Read) -> Result<(), String>;

/// Each part's handler, by the part's name. A part with messages and no handler fails the tests.
const HANDLERS: &[(&str, Handle)] = &[
    ("core", core::handle),
    ("registry", registry::handle),
    ("documents", documents::handle),
    ("playhead", playhead::handle),
    ("selection", selection::handle),
    ("timeline", timeline::handle),
    ("notices", notices::handle),
    ("dialogs", dialogs::handle),
    ("jobs", jobs::handle),
    ("stage", stage::handle),
    ("lifecycle", lifecycle::handle),
    ("build", build::handle),
    ("effects", effects::handle),
    ("properties", properties::handle),
    ("home", home::handle),
    ("settings", settings::handle),
    ("tools", tools::handle),
    ("share", share::handle),
    ("sound", sound::handle),
    ("recovery", recovery::handle),
];

/// Runs the messages of a batch in order. One that cannot be read or run ends the batch with its reason (the messages
/// before it have run).
pub fn run(turn: &mut Turn, batch: &[u8]) -> Result<(), String> {
    for message in wire::messages(batch) {
        let (code, body) = message?;
        let (part, record) = schema::message(code).ok_or_else(|| format!("there is no message {code}"))?;
        let handle = HANDLERS.iter().find(|(name, _)| *name == part.name).map(|(_, handle)| *handle).ok_or_else(|| format!("the part {} has no handler", part.name))?;
        let mut read = Read::new(body, record)?;
        handle(turn, record.name, &mut read)?;
    }
    Ok(())
}

/// A message its part's handler does not know: the schema and the handler disagree (a test catches it first).
fn unknown(part: &str, message: &str) -> String {
    format!("the part {part} has no handling for {message}")
}

/// A message whose meaning is not wired to the core yet: the person is told, nothing else happens.
fn not_wired(turn: &mut Turn, what: &str) -> Result<(), String> {
    turn.host.notify_failure(format!("not wired yet: {what}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_with_messages_has_its_handler_and_every_handler_its_part() {
        for part in schema::PARTS {
            assert_eq!(HANDLERS.iter().filter(|(name, _)| *name == part.name).count(), usize::from(!part.messages.is_empty()), "{}: one handler exactly when it has messages", part.name);
        }
        for (name, _) in HANDLERS {
            assert!(schema::PARTS.iter().any(|part| part.name == *name), "the handler {name} has a part");
        }
    }
}
