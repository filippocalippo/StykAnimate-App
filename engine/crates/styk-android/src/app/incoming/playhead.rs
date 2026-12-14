//! The `playhead` part's messages: seeking and playing.

use styk_core::commands::{Command, CommandId};
use styk_core::timeline::{Event, Payload};

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let now = turn.host.now();
    match message {
        "Seek" => {
            let tick = read.f64("tick")?;
            turn.host.send(Command::Timeline(Event::Action { id: CommandId::TimelineSeek, payload: Payload::Number(tick), now }));
        }
        // The system can send a focus loss and a headset disconnect together, while a play gesture
        // is still queued. Decide on this thread, in sequence, not against an older published frame.
        "Play" | "PausePlayback" => {
            if message == "Play" || turn.host.core.timeline().playing() {
                turn.host.send(Command::Timeline(Event::Action { id: CommandId::Play, payload: Payload::None, now }));
            }
        }
        other => return Err(unknown("playhead", other)),
    }
    Ok(())
}
