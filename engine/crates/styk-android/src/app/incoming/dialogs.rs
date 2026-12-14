//! The `dialogs` part's messages: answering a file picker.

use styk_services::files::FileTarget;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "AnswerDialog" => {
            let dialog = read.u64("dialog")?;
            let (path, address, name) = (read.str("path")?, read.str("address")?, read.str("name")?);
            let read_only = read.bool("read_only")?;
            let target = if !address.is_empty() {
                let target = FileTarget::content(address, name);
                Some(if read_only { target.read_only() } else { target })
            } else if !path.is_empty() {
                Some(FileTarget::new(path))
            } else {
                None
            };
            turn.state.dialogs.retain(|(id, _)| *id != dialog);
            turn.host.answer_dialog(dialog, Ok(target));
        }
        other => return Err(unknown("dialogs", other)),
    }
    Ok(())
}
