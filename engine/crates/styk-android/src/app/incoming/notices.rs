//! The `notices` part's messages: dismissing a notice.

use styk_core::commands::Command;
use styk_core::overlay::host::Event;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "SaveCopyAfterFailure" => turn.host.save_copy(read.u64("notice")?),
        "DismissNotice" => {
            let id = read.u64("notice")?;
            let now = turn.host.now();
            turn.host.send(Command::Overlay { event: Event::MessageDismiss(id), now });
        }
        other => return Err(unknown("notices", other)),
    }
    Ok(())
}
