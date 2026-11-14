//! The app's life on the device, as the core answers it ([`crate::lifecycle`]), and recovery kept in step with what the
//! person is doing on every frame ([`Core::drive_recovery`]).

use super::Core;
use crate::commands::{Command, CommandId, Effect};
use crate::lifecycle::{BACKGROUND_BUDGET, Pressure};

/// The routing table's row for [`crate::commands::Owner::Lifecycle`]: it answers before the panels settle (the system may
/// end the app while they would wait).
pub(super) fn route(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    Some(match id {
        CommandId::AppBackground => core.background(),
        CommandId::AppForeground => {
            core.recovery.foregrounded();
            if let Some(stage) = core.stage() { stage.progress().notify(); }
            vec![Effect::RequestFrame, Effect::PollDocuments]
        }
        CommandId::MemoryModerate => core.trim_memory(Pressure::Moderate),
        CommandId::MemoryLow => core.trim_memory(Pressure::Low),
        CommandId::MemoryCritical => core.trim_memory(Pressure::Critical),
        // The device is going: nothing may touch it after this returns.
        CommandId::SurfaceLost => {
            for (_, stage) in core.stages.values() { stage.release_painter(); }
            Vec::new()
        }
        CommandId::SurfaceReady => {
            if let Some(stage) = core.stage() { stage.progress().notify(); }
            vec![Effect::RequestFrame]
        }
        _ => return None,
    })
}

/// What still runs once a quit was accepted and input is fenced: the device's surface and memory are the system's, not the
/// person's, so they are honoured whatever the core is doing.
pub(super) fn fenced(id: CommandId) -> bool {
    matches!(id, CommandId::SurfaceLost | CommandId::MemoryModerate | CommandId::MemoryLow | CommandId::MemoryCritical)
}

impl Core {
    /// Going to the background. A quit or a session end already under way has its own checkpoint: nothing more is asked.
    fn background(&mut self) -> Vec<Effect> {
        if self.session_end_requested() || self.documents.edits_locked() { return Vec::new(); }
        // What the person was doing ends as when the window loses focus: a stroke keeps its ink and is committed, a drag
        // lets go, held keys are released.
        let mut effects = self.dispatch(Command::Blur);
        // Playback and a scrub end; an edit open in a panel is committed, so the copy holds it. A panel that cannot settle
        // now (its document is on a worker) is written as the document is.
        let stage = self.stage();
        if let Err(message) = self.timeline.settle(&mut self.documents, &mut self.session, stage.as_deref()) { effects.push(super::warn(message)); }
        let _ = self.finish_panels(&mut effects);
        // The preferences are written now, not at their next quiet moment.
        effects.extend(self.settings_event(crate::settings::Event::Flush { now: self.now }));
        self.drive_recovery(false);
        let owed = self.documents.checkpoint_all(BACKGROUND_BUDGET);
        self.recovery.backgrounded(owed);
        effects.push(Effect::PollDocuments);
        effects
    }

    /// Memory gives way by [`Pressure`]: frames first, then pictures; the stage in front last.
    fn trim_memory(&mut self, pressure: Pressure) -> Vec<Effect> {
        let front = self.documents.active().map(|document| document.id());
        for (id, (_, stage)) in &self.stages {
            let behind = Some(*id) != front;
            if behind || pressure >= Pressure::Low { stage.trim_frames(); }
            if behind && pressure >= Pressure::Low || pressure == Pressure::Critical { stage.release_painter(); }
        }
        vec![Effect::RequestFrame]
    }

    /// Recovery in step with the person, called once per frame before the documents are polled (`styk_host::Host::frame`):
    /// the autosave interval setting, and whether anything is being played, scrubbed, dragged, drawn, saved or exported
    /// (`exporting`: the host's export job is running). A copy waits for a quiet moment; a copy being written is
    /// interrupted when one begins ([`crate::documents::recovery`]).
    pub fn drive_recovery(&mut self, exporting: bool) {
        use crate::documents::recovery::Activity;
        if let Some(seconds) = self.settings.value(crate::settings::SettingId::AutosaveSeconds).as_f64()
            && self.documents.autosave_seconds().is_some_and(|applied| applied != seconds.clamp(0.0, 300.0)) {
            self.documents.set_autosave_seconds(seconds);
        }
        let active = self.documents.active();
        let saving = self.documents.tabs().iter().any(|document| self.documents.saving(document.id()));
        let playing = self.timeline.playing();
        let activity = Activity {
            playing,
            scrubbing: !playing && self.timeline.steering(),
            gesture: self.tools.as_ref().is_some_and(crate::tools::Tools::dragging) || self.draw.drawing() || self.vfx_drag.is_some() || self.builder.dragging(),
            importing: false,
            saving,
            exporting,
            // A stroke the drawing worker is encoding, a drag's commit on its way, a command out on the session's worker.
            committing: self.draw.busy() || self.tools_pending() || active.is_some_and(|document| document.view().is_err()),
        };
        self.documents.set_recovery_activity(activity);
    }
}
