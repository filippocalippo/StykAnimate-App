//! The `settings` section: the front-end preferences, each with its value now.

use styk_core::settings::SettingId;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let settings = sources.host.core.settings();
    // `SettingId::frontend()` in order, by index: nothing is collected on a turn.
    let first = SettingId::ALL.iter().position(|id| id.section() == styk_core::settings::frontend::SECTION).unwrap_or(SettingId::ALL.len());
    let count = SettingId::frontend().count();
    writer
        .root("Settings")
        .list("preferences", count, |i, rec| {
            let id = SettingId::ALL[first + i];
            let value = settings.value(id);
            // A switch or a word crosses without a copy; only a list is joined.
            rec.str("key", id.key()).str("value", &styk_core::settings::text(&value));
        })
        .done();
}
