//! The `recovery` part's message: the answers to the recovery offer, as the core's recovery views send them.

use styk_core::commands::Command;
use styk_core::recovery::model::Event;
use styk_services::recovery::Slot;

use super::{unknown, Turn};
use crate::wire::Read;

/// A recovery copy by the id the facts gave it.
fn slot(id: &str) -> Option<Slot> {
    if id == Slot::legacy().id() { Some(Slot::legacy()) } else { Slot::named(id) }
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "RecoveryAnswer" => {
            let (act, id) = (read.u8("act")?, read.str("slot")?);
            let events = match act {
                0 => vec![Event::NotNow],
                1 => vec![Event::Restore],
                2 | 3 => {
                    let Some(slot) = slot(id) else { return Err(format!("there is no recovery copy {id}")) };
                    // The chooser's two steps without its dialog: pick the copy, then restore or discard what is picked.
                    vec![Event::Pick(slot), if act == 2 { Event::RestoreChosen } else { Event::DiscardChosen }]
                }
                other => return Err(format!("there is no recovery answer {other}")),
            };
            for event in events {
                turn.host.send(Command::Recovery(event));
            }
        }
        other => return Err(unknown("recovery", other)),
    }
    Ok(())
}
