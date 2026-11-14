//! The `registry` part's messages: running a command.

use styk_core::commands::{Command, CommandId, Owner};
use styk_core::timeline::{Event, Payload};

use super::{not_wired, unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "Run" => {
            let id = read.str("command")?;
            let number = read.f64("number")?;
            let text = read.str("text")?;
            let Some(command) = CommandId::from_id(id) else {
                turn.host.notify_failure(format!("there is no command {id}"));
                return Ok(());
            };
            if !text.is_empty() {
                return not_wired(turn, "a command with a text");
            }
            let now = turn.host.now();
            if number.is_finite() && command.info().owner == Owner::Timeline {
                // The timeline's commands that take a number (a frame) read it from their payload, as its controls send it.
                turn.host.send(Command::Timeline(Event::Action { id: command, payload: Payload::Number(number), now }));
            } else {
                turn.host.send(Command::Run(command));
            }
        }
        other => return Err(unknown("registry", other)),
    }
    Ok(())
}
