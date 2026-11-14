//! The `tools` part's messages: All tools opening with a search, closing, and running a command from it.

use styk_core::commands::CommandId;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "ShowTools" => {
            turn.state.screens.tools.shown = true;
            turn.state.screens.tools.query = read.str("query")?.trim().to_string();
        }
        "HideTools" => {
            turn.state.screens.tools.shown = false;
            turn.state.screens.tools.query.clear();
        }
        "ShowMenu" => {
            turn.state.screens.tools.menu = read.u8("kind")?.min(2);
            turn.state.screens.tools.menu_document = read.u64("document")?;
        }
        "HideMenu" => turn.state.screens.tools.menu = 0,
        "RunTool" => {
            let id = read.str("id")?;
            let Some(command) = CommandId::from_id(id) else {
                turn.host.notify_failure(format!("there is no command {id}"));
                return Ok(());
            };
            turn.host.run_tool(command);
        }
        other => return Err(unknown("tools", other)),
    }
    Ok(())
}
