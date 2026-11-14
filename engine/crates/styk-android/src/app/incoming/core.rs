//! The `core` part's messages: the language, the test clock, a held turn.

use std::time::Duration;

use super::{unknown, Turn};
use crate::wire::Read;

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "Language" => {
            let locale = read.str("locale")?;
            // A catalogue locale, or what the system reports (`LocaleList.toLanguageTags()`): the first tag a pack serves.
            let locale = styk_core::i18n::resolve_locale(locale);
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
        "Workspace" => {
            // As the band's switch does: the shell settles the workspace being left, then enters the new one.
            let workspace = match read.u8("workspace")? {
                1 => styk_core::shell::workspace::Workspace::Draw,
                2 => styk_core::shell::workspace::Workspace::Build,
                _ => styk_core::shell::workspace::Workspace::Animate,
            };
            turn.host.shell_event(styk_core::shell::Event::Workspace(workspace));
        }
        "Hold" => std::thread::sleep(Duration::from_millis(u64::from(read.u32("millis")?.min(10_000)))),
        other => return Err(unknown("core", other)),
    }
    Ok(())
}
