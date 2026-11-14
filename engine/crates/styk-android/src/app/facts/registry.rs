//! The `registry` section: every command with its state.

use styk_core::commands::Disabled;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let states = host.core.command_states();
    writer
        .root("Registry")
        .list("commands", states.len(), |i, rec| {
            let state = &states[i];
            let info = state.id.info();
            let reason = match state.availability.disabled {
                None => 0,
                Some(Disabled::NotAvailable) => 1,
                Some(Disabled::Mode(_)) => 2,
                Some(Disabled::Requirement(_)) => 3,
            };
            rec.str("id", state.id.id())
                .str("label", &state.label)
                .str("label_key", info.label)
                .str("category", info.category)
                .str("icon", info.icon.unwrap_or(""))
                .bool("enabled", state.availability.disabled.is_none())
                .u8("reason", reason)
                .bool("hidden", state.availability.hidden)
                .bool("toggle", info.toggle)
                .bool("checked", state.checked == Some(true))
                .bool("danger", info.danger);
        })
        .done();
}
