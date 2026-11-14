//! The `settings` part's messages: setting a setting, putting one back, adding to a list.

use styk_core::commands::Command;
use styk_core::settings::{self, Event, SettingId};

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let now = turn.host.now();
    let key = read.str("key")?;
    let Some(id) = SettingId::from_key(key) else {
        turn.host.notify_failure(format!("there is no setting {key}"));
        return Ok(());
    };
    let value = match message {
        "SetSetting" => {
            let text = read.str("value")?;
            let Some(value) = settings::parse(id, text) else {
                turn.host.notify_failure(format!("the setting {key} cannot be {text:?}"));
                return Ok(());
            };
            value
        }
        "ResetSetting" => settings::default_value(id),
        "AddSettingWord" => {
            let word = read.str("word")?;
            match turn.host.core.settings().with_word(id, word) {
                Ok(value) => value,
                Err(_) => {
                    turn.host.notify_failure(format!("the setting {key} is not a list that can hold {word:?}"));
                    return Ok(());
                }
            }
        }
        other => return Err(unknown("settings", other)),
    };
    // The one mutation path: the core checks the value again, applies what acts on it and saves it with Settings.
    turn.host.send(Command::Settings(Event::Set { id, value, now }));
    Ok(())
}
