//! The `dialogs` section: the file pickers the core asked for and that wait for an answer.

use styk_core::commands::DialogRequest;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let dialogs = &sources.state.dialogs;
    writer
        .root("Dialogs")
        .list("dialogs", dialogs.len(), |i, rec| {
            let (id, request) = &dialogs[i];
            let (save, title, name, filters) = match request {
                DialogRequest::Open { title, filters } => (false, title.as_str(), "", filters.iter().collect::<Vec<_>>()),
                DialogRequest::Save { title, name, filter } => (true, title.as_str(), name.as_str(), vec![filter]),
            };
            let extensions = filters.iter().flat_map(|filter| filter.extensions.iter().cloned()).collect::<Vec<_>>().join(",");
            let mut mimes: Vec<String> = Vec::new();
            for mime in filters.iter().flat_map(|filter| filter.mime_types.iter()) {
                if !mimes.contains(mime) {
                    mimes.push(mime.clone());
                }
            }
            rec.u64("id", *id).bool("save", save).str("title", title).str("name", name).str("extensions", &extensions).str("mimes", &mimes.join(","));
        })
        .done();
}
