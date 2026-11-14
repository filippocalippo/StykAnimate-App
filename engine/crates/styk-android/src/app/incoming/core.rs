//! The `core` part's messages: the language, the test clock, a held turn.

use std::time::Duration;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "Language" => {
            let locale = read.str("locale")?;
            let locale = if locale.is_empty() { "en" } else { locale };
            if !turn.host.core.set_locale(locale) {
                turn.host.notify_failure(format!("there is no language {locale} in the catalogue"));
            }
        }
        "AdvanceClock" => {
            let millis = read.u32("millis")?;
            match &turn.state.test {
                Some(test) => test.clock.advance(Duration::from_millis(u64::from(millis))),
                None => return Err("only a core started for tests moves its clock".into()),
            }
        }
        "Hold" => std::thread::sleep(Duration::from_millis(u64::from(read.u32("millis")?.min(10_000)))),
        other => return Err(unknown("core", other)),
    }
    Ok(())
}
