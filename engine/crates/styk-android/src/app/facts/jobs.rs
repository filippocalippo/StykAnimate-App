//! The `jobs` section: work in progress the person may wait for.
//!
//! Today's jobs: a file opening (no measure of how far: -1), a save (the project marked saving), the export the host
//! runs (its own progress, and the one job that can be cancelled). Ids are fixed per kind (an opening 1, a save 2 + the
//! project's id, the export 3): one of each runs at a time, and `CancelJob` names the export by 3.

use styk_core::i18n::Msg;

use super::{label, Sources};
use crate::wire::Writer;

/// The export's id in the `jobs` facts: what `CancelJob` sends to stop it.
pub const EXPORT: u64 = 3;

struct Job {
    id: u64,
    kind: u8,
    label: String,
    progress: f32,
    cancellable: bool,
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let mut jobs = Vec::new();
    if host.opening() {
        jobs.push(Job { id: 1, kind: 0, label: label(host, "app.openingFile"), progress: -1.0, cancellable: false });
    }
    for document in host.core.documents.tabs() {
        if host.core.documents.saving(document.id()) {
            jobs.push(Job { id: 2 + (document.id().get() << 8), kind: 1, label: document.title(), progress: -1.0, cancellable: false });
        }
    }
    if let Some(export) = host.export() {
        jobs.push(Job { id: EXPORT, kind: 2, label: host.core.presentation().text(&Msg::new("native.export.running").with("name", host.core.documents.active().map(|document| document.title()).unwrap_or_default())), progress: export.progress().clamp(0.0, 1.0), cancellable: true });
    }
    writer
        .root("Jobs")
        .list("jobs", jobs.len(), |i, rec| {
            let job = &jobs[i];
            rec.u64("id", job.id).u8("kind", job.kind).str("label", &job.label).f32("progress", job.progress).bool("cancellable", job.cancellable);
        })
        .done();
}
