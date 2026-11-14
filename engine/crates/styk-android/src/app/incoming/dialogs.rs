//! The `dialogs` part's messages: answering a file picker.

use styk_services::files::FileTarget;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "AnswerDialog" => {
            let dialog = read.u64("dialog")?;
            let (path, address, name) = (read.str("path")?, read.str("address")?, read.str("name")?);
            let target = if !address.is_empty() {
                Some(FileTarget::content(address, name))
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
