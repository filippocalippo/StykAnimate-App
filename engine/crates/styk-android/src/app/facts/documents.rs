//! The `documents` section: the open projects.

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let documents = &host.core.documents;
    let tabs = documents.tabs();
    let active = documents.active().map_or(0, |document| document.id().get());
    writer
        .root("Documents")
        .u64("active", active)
        .bool("opening", host.opening())
        .list("projects", tabs.len(), |i, rec| {
            let document = &tabs[i];
            let file = document.target().map(|target| target.name()).unwrap_or_default();
            rec.u64("id", document.id().get())
                .str("name", document.name())
                .str("title", &document.title())
                .bool("unsaved", document.dirty())
                .bool("saving", documents.saving(document.id()))
                .str("file", &file);
        })
        .done();
}
