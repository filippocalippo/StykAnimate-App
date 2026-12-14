//! The `notices` section: what the person is told now.

use styk_core::overlay::messages::Tone;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let messages = sources.host.core.overlays().messages();
    let shown: Vec<_> = messages.current().into_iter().chain(messages.waiting()).collect();
    writer
        .root("Notices")
        .list("notices", shown.len(), |i, rec| {
            let message = shown[i];
            let tone = match message.tone {
                Tone::Info => 0,
                Tone::Success => 1,
                Tone::Warning => 2,
                Tone::Error => 3,
            };
            rec.u64("id", message.id).str("title", &message.title).str("text", &message.text).u8("tone", tone).bool("dismissible", message.dismissible).bool("task", message.task)
                .bool("save_copy", sources.host.can_save_copy(message.id));
        })
        .done();
}
