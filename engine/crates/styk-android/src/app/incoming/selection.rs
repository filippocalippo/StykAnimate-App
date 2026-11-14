//! The `selection` part's messages: the Properties panel.

use styk_core::commands::Command;
use styk_core::inspector::Event;

use super::{not_wired, unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "EditProperty" => {
            let _ = (read.str("section")?, read.u32("row")?, read.u8("phase")?, read.f64("number")?, read.str("text")?, read.bool("on")?);
            return not_wired(turn, "editing a property from the phone");
        }
        "ToggleSection" => {
            let id = read.str("section")?;
            let section = turn.host.core.inspector().model().and_then(|model| model.sections.iter().find(|section| section.id == id).map(|section| (section.id, section.open)));
            match section {
                Some((id, open)) => turn.host.send(Command::Inspector(Event::Section { id, open: !open })),
                None => turn.host.notify_failure(format!("the Properties panel has no section {id}")),
            }
        }
        other => return Err(unknown("selection", other)),
    }
    Ok(())
}
