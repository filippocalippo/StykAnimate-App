//! What a person is told about their work being kept: a save that landed, was cancelled or saved a copy, a project mended
//! when it opened or saved, a recovery copy that could not be written; and the start and the end of a save, for the band.
//!
//! Today's app says these in `src/app.mjs` (`saveProject`, `openProject`, `writeRestingRecovery`), by these keys. Here they
//! are read from the documents host's effects as they pass [`crate::app::Core::document_effect`]: each is a
//! [`Effect::Notice`] with its key and values, and the band's save state an [`Effect::ShellReady`].

use crate::commands::{Effect, Notice, Severity};
use crate::documents::{DocumentId, Documents, Effect as Doc, JobId, PromptId};
use crate::i18n::Msg;
use crate::shell::Event as Band;

#[derive(Default)]
pub(super) struct Messages {
    /// The save being written: its job and its project (the band shows it saving).
    saving: Option<(JobId, DocumentId)>,
    /// A save's file picker on screen: dismissing it is a cancelled save.
    asked: Option<(PromptId, DocumentId)>,
    /// The failure of a recovery copy was said: it is said once, until a copy lands again.
    copy_failure_said: bool,
}

fn notice(message: Msg, severity: Severity) -> Effect {
    Effect::Notice(Notice { message, severity })
}

impl Messages {
    pub(super) fn tell(&mut self, effect: &Doc, documents: &Documents) -> Vec<Effect> {
        let mut out = Vec::new();
        let ended = |out: &mut Vec<Effect>, document| out.push(Effect::ShellReady(Band::SaveEnded(document)));
        match effect {
            Doc::Started(job) => {
                if let Some((saving, document)) = documents.save_job().filter(|(saving, _)| saving == job) {
                    self.saving = Some((saving, document));
                    self.asked = None;
                    out.push(Effect::ShellReady(Band::SaveStarted(document)));
                }
            }
            Doc::SaveDialog { prompt, document, .. } => self.asked = Some((*prompt, *document)),
            Doc::Saved { current, repairs, .. } => {
                self.saving = None;
                // What the engine's check of the file mended in what was written (what no repair mends refused the save).
                if *repairs > 0 { out.push(notice(Msg::count("app.savedAfterMendingTheProject", *repairs as f64), Severity::Info)); }
                out.push(if *current { notice(Msg::new("app.projectSaved"), Severity::Info) } else { notice(Msg::new("app.savedACopyNewerChangesAreStillUnsaved"), Severity::Warning) });
            }
            Doc::Cancelled(job) if self.saving.is_some_and(|(saving, _)| saving == *job) => {
                if let Some((_, document)) = self.saving.take() { ended(&mut out, document); }
                out.push(notice(Msg::new("app.saveCancelled"), Severity::Info));
            }
            Doc::Stale(job) if self.saving.is_some_and(|(saving, _)| saving == *job) => {
                if let Some((_, document)) = self.saving.take() { ended(&mut out, document); }
                out.push(notice(Msg::new("app.saveCancelledTheProjectChanged"), Severity::Info));
            }
            // A failed save is said where every failure of the documents host is (the host's message slot, with the reason).
            Doc::Failed { job, .. } if self.saving.is_some_and(|(saving, _)| saving == *job) => {
                if let Some((_, document)) = self.saving.take() { ended(&mut out, document); }
            }
            Doc::Opened(id) => {
                let repairs = documents.get(*id).map_or(0, |document| document.repairs());
                if repairs > 0 { out.push(notice(Msg::count("app.openedAfterMendingTheProject", repairs as f64), Severity::Warning)); }
            }
            _ => {}
        }
        // The save's picker was dismissed: the documents host no longer asks where, and no save began.
        if let Some((_, document)) = self.asked && !matches!(effect, Doc::SaveDialog { .. }) && self.saving.is_none() && !documents.saving(document) {
            self.asked = None;
            out.push(notice(Msg::new("app.saveCancelled"), Severity::Info));
        }
        match documents.copy_failure() {
            Some(message) if !self.copy_failure_said => {
                self.copy_failure_said = true;
                out.push(notice(Msg::new("app.recoveryCopyCouldNotBeWritten").with("message", message.to_string()), Severity::Error));
            }
            Some(_) => {}
            None => self.copy_failure_said = false,
        }
        out
    }
}
