//! The application core's state and its one entry point, [`Core::dispatch`].
//!
//! `Core` owns the open documents (each one's session owns the document, its selection, playhead, history and
//! clipboards), the window's view state, the panels and the derived-facts worker. It routes: a command goes to the
//! module that owns its handler ([`CommandId::info`]), a panel's event to that panel. Every session answer passes the
//! one adapter ([`crate::answers`]), whose record of the dispatch is kept for the consumers of session events.
//!
//! The panels' lifecycle is one, shared ([`Lifecycle`]): before a command runs or another document becomes active,
//! every panel finishes what it has open, as today's `finishCurrentEdit` does; a panel that finds its document no longer
//! active on refresh abandons its open edit on that document. Nothing here blocks or builds geometry (D7): facts that
//! need evaluation come from [`crate::facts`].

use std::collections::HashMap;
use std::sync::Arc;

use crate::answers::Session;
use crate::commands::{Command, CommandId, Effect, Notice, Owner, Severity};
use crate::documents::{DocumentId, Documents};
use crate::facts::Facts;
use crate::focus::FocusState;
use crate::frames::FrameDocument;
use crate::i18n::{Msg, Presentation};
use crate::inspector::Panel;
use crate::stage::Surface;
use crate::view_state::ViewState;

mod lifecycle;

/// What every panel does when a command runs or the active document changes.
pub trait Lifecycle {
    /// Commits what the panel has open (an edit in a field), as today's `finishCurrentEdit`.
    fn finish(&mut self, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>);
}
struct Runtime {
    spawner: Arc<dyn styk_services::Spawner>, clock: Arc<dyn styk_services::Clock>, progress: Arc<crate::stage::Progress>,
    published: Option<(DocumentId, u64, u64)>,
}

/// What the colour picker's model is made from: the picker's version and the active document and its revision.
type PickerKey = (u64, Option<(DocumentId, u64)>);

pub struct Core {
    pub documents: Documents,
    pub(crate) view: ViewState,
    pub(crate) inspector: Panel,
    pub(crate) vfx: crate::vfx::Panel,
    pub(crate) facts: Option<Facts>,
    /// Each document's published generations, which the workers read (K-doc supplies them).
    pub(crate) sources: HashMap<DocumentId, Arc<dyn FrameDocument>>,
    /// Each document's stage, while it is open: the host and the painter (`docs/native/stage.md`).
    /// With the lineage of the document each belongs to: a tab replaced by another document keeps its identity.
    pub(crate) stages: HashMap<DocumentId, (u64, Arc<Surface>)>,
    pub(crate) session: Session,
    pub(crate) focus: FocusState,
    pub(crate) overlays: crate::overlay::host::Host,
    pub(crate) shortcuts: crate::shortcuts::Shortcuts,
    pub(crate) select_commands: Option<(crate::focus::FocusId, Vec<Option<Command>>)>,
    pub(crate) presentation: Presentation,
    pub(crate) timeline: crate::timeline::Panel,
    pub(crate) settings: crate::settings::Settings,
    pub(crate) settings_store: Option<crate::settings::persistence::Persistence>,
    /// Commands that wait their turn behind what is running, in order (never refused for being busy).
    pub(crate) deferred: std::collections::VecDeque<(Option<(DocumentId, u64)>, Command)>,
    /// A terminal quit waits for the existing panel/session lifecycle barrier.
    pub(crate) quit_pending: bool,
    pub(crate) now: u64,
    runtime: Option<Runtime>,
    pub(crate) tools: Option<crate::tools::Tools>,
    pub(crate) pickers: crate::file_actions::Pickers,
    pub(crate) file_waiting: Option<crate::documents::Request>,
    pub(crate) audio_open: Option<styk_services::worker::Worker<(), Result<crate::audio::AudioTransport, String>>>,
    pub(crate) command_queue: crate::command_queue::GestureQueue,
    pub(crate) space_origin: Option<crate::stage::View>,
    pub(crate) alt_graph: bool,
    /// The key that runs the command now held Shift (an arrow nudge of ten).
    pub(crate) shift: bool,
    /// Presses on the stage that wait their turn behind document work, in order (a move replaces the move before it):
    /// Animate's and Build's alike, each routed to its owner when it runs ([`Core::route_pointer`]).
    pub(crate) waiting_pointers: std::collections::VecDeque<crate::stage::input::Pointer>,
    /// The pointer dragging a VFX handle.
    pub(crate) vfx_drag: Option<u32>,
    pub(crate) settings_mode_pending: bool,
    pub(crate) recovery: crate::recovery::Panel,
    /// The docked window's arrangement, gestures and saves (`docs/native/docking-views.md` on the `native-next` branch).
    pub(crate) dock: crate::dock::Dock,
    /// The colour picker's popover and the palettes every picker shares (`styk_core::color_picker`).
    pub(crate) color_picker: crate::color_picker::Picker,
    pub(crate) color_picker_model: Option<(PickerKey, Arc<crate::color_picker::model::Model>)>,
    pub(crate) palette_salt: u64,
    /// The palettes' storage lane, and the store version its newest snapshot holds.
    pub(crate) palette_store: Option<crate::color_picker::persistence::Persistence>,
    /// The effect paint field the colour picker edits, and a paint chosen for it waiting to reach the VFX panel.
    pub(crate) vfx_paint: Option<(u64, crate::vfx::model::Binding)>,
    pub(crate) vfx_commit: Option<(crate::vfx::model::Binding, Arc<str>)>,
    pub(crate) vfx_paint_serial: u64,
    /// The eyedropper's sample on its way: the picker's request and the worker's answer.
    pub(crate) eyedrop: Option<(u64, std::sync::mpsc::Receiver<Result<[u8; 3], String>>)>,
    pub(crate) palette_saved: u64,
    /// The Library panel's My library (`docs/native/plans/L1.md` on the `native-next` branch).
    pub(crate) library: crate::library::Panel,
    /// `QuitReady` waits for the Library's write in flight (`docs/native/recovery.md`).
    pub(crate) library_quit_held: bool,
    /// The Draw workspace: its tools and tips, the stroke in progress and the pen's queue (`styk_core::drawing`).
    pub(crate) draw: crate::drawing::Draw,
    /// The Build workspace's session, tools and Structure model (`styk_core::builder`).
    pub(crate) builder: crate::builder::Builder,
    /// What fingers and pens mean on the stage: the fingers down, the modifier dock, the device (`stage::touch`).
    pub(crate) touch: crate::stage::touch::Touch,
    /// The effect lanes under the timeline's layers (`timeline::effects`).
    pub(crate) lanes: crate::timeline::effects::Lanes,
    /// The movieclip dialog, Extend's count and its jobs (`movieclips`).
    pub(crate) movieclips: crate::movieclips::Movieclips,
}

impl Default for Core {
    fn default() -> Core {
        Core {
            documents: Documents::default(),
            view: ViewState::default(),
            inspector: Panel::default(),
            vfx: crate::vfx::Panel::default(),
            facts: None,
            sources: HashMap::new(),
            stages: HashMap::new(),
            session: Session::default(),
            focus: FocusState::default(),
            overlays: crate::overlay::host::Host::default(),
            shortcuts: crate::shortcuts::Shortcuts::new(crate::shortcuts::Platform::Control, true),
            select_commands: None,
            presentation: Presentation::english(),
            timeline: Default::default(), settings: Default::default(), settings_store: None, deferred: Default::default(), now: 0,
            runtime: None, tools: None, pickers: Default::default(), file_waiting: None, audio_open: None, quit_pending: false,
            command_queue: Default::default(), space_origin: None, alt_graph: false, shift: false, waiting_pointers: Default::default(), vfx_drag: None, settings_mode_pending: false,
            recovery: crate::recovery::Panel::default(),
            dock: crate::dock::Dock::new(crate::layout::Size { w: 1560.0, h: 1000.0 }, 1.0, "unhosted"),
            color_picker: Default::default(), color_picker_model: None, palette_salt: 0, palette_store: None, palette_saved: 0, vfx_paint: None, vfx_commit: None, vfx_paint_serial: 0, eyedrop: None,
            library: crate::library::Panel::default(),
            library_quit_held: false,
            draw: crate::drawing::Draw::default(),
            builder: Default::default(),
            touch: Default::default(),
            lanes: Default::default(),
            movieclips: Default::default(),
        }
    }
}

/// The Library panel's view of the rest of the core while it handles an event.
macro_rules! library_cx {
    ($core:ident) => {
        crate::library::Cx {
            documents: &$core.documents,
            presentation: &$core.presentation,
            now: $core.now,
            building: $core.dock.workspace() == crate::layout::Workspace::Rig,
            visible: $core.dock.solution().visible.contains(&crate::layout::PanelId::new("library")),
            overlay_open: $core.overlays.top().is_some(),
            overlays: $core.overlays.stack().entries().iter().map(|entry| entry.id).collect(),
            revision: $core.documents.active().and_then(|document| document.view().ok().map(|view| (document.id(), view.revision))),
            published: $core.documents.published().map(|(document, revision, _)| (document, revision)),
        }
    };
}

fn warn(message: Msg) -> Effect {
    Effect::Notice(Notice { message, severity: Severity::Warning })
}

// The routing table is a child of this module: its steps call the core's own wiring (the panels' barrier, the deferred
// queue, the Library's view) as `Core::run` did.
#[path = "routes.rs"]
pub(crate) mod routes;

impl Core {
    /// The VFX panel's engine-free view contract.
    pub fn vfx(&self) -> &crate::vfx::Panel { &self.vfx }
    pub fn start_runtime(&mut self, spawner: Arc<dyn styk_services::Spawner>, clock: Arc<dyn styk_services::Clock>, progress: Arc<crate::stage::Progress>) -> Result<(), styk_services::SpawnError> {
        self.tools = Some(crate::tools::Tools::start(spawner.as_ref(), progress.wake())?);
        self.vfx.start(spawner.as_ref(), progress.wake())?;
        self.start_timeline(spawner.as_ref(), progress.wake())?;
        self.timeline.start_thumbnails(spawner.clone(), clock.clone(), progress.wake())?;
        self.set_facts(Facts::start(spawner.as_ref(), progress.wake())?);
        self.draw.start(spawner.clone(), clock.clone(), progress.wake());
        self.runtime = Some(Runtime { spawner, clock, progress, published: None }); Ok(())
    }
    /// Opening an output can wait for a device. The caller supplies the services; the core opens it on its worker.
    pub fn start_audio(&mut self, spawner: &dyn styk_services::Spawner, open: impl FnOnce() -> Result<crate::audio::AudioTransport, String> + Send + 'static, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), styk_services::SpawnError> {
        let mut open = Some(open);
        let worker = styk_services::worker::Worker::start(spawner, "styk audio open", move |()| match open.take() { Some(open) => open(), None => Err("audio already opened".into()) }, wake)?;
        if worker.submit(()).is_err() { return Err(styk_services::SpawnError("audio open lane refused".into())); }
        self.audio_open = Some(worker); Ok(())
    }
    fn sync_stage(&mut self) {
        let published = self.documents.published();
        let Some(runtime) = &self.runtime else { return; };
        if runtime.published == published { return; }
        let Some((id, revision, _)) = published else { return; };
        if let Some(stage) = self.stage_of(id) { stage.revise(revision, self.documents.published_content().map_or(0, |(_, _, epoch)| epoch)); }
        else if let (Some(document), Some(source)) = (self.documents.get(id), self.documents.frame_source(id)) {
            let size = document.records().ok().map(|r| [r.get("canvas_width").and_then(styk_doc::Value::as_f64).unwrap_or(960.) as u32, r.get("canvas_height").and_then(styk_doc::Value::as_f64).unwrap_or(540.) as u32]).unwrap_or([960, 540]);
            if let Ok(frames) = crate::frames::Frames::new(document.lineage(), revision, 0, &source, crate::frames::Config::default(), runtime.spawner.as_ref(), runtime.clock.clone(), runtime.progress.wake()) {
                if let Ok(host) = crate::stage::Host::new(frames, size, crate::stage::Viewport { origin: [0., 0.], size: [960., 540.], dpr: 1., ..Default::default() }) {
                    let stage = Arc::new(Surface::new(host, runtime.spawner.clone(), runtime.clock.clone(), runtime.progress.clone(), crate::stage::PaintLimits::default()));
                    // The stage opens on the document's playhead (a Pivot file opens on its last frame), never on frame 1.
                    if let Ok(view) = document.view() { drop(stage.event(crate::stage::Event::Frame(view.tick))); }
                    self.set_source(id, source); self.set_stage(id, stage);
                }
            }
        }
        if let Some(runtime) = &mut self.runtime { runtime.published = published; }
    }
    pub fn tools_pending(&self) -> bool { self.tools.as_ref().is_some_and(crate::tools::Tools::pending) }
    /// The rail's tool.
    pub fn tool(&self) -> crate::stage::Tool { self.tools.as_ref().map_or(crate::stage::Tool::Select, crate::tools::Tools::tool) }
    /// The Draw workspace: its state, its quick bar and the ink of the strokes in progress.
    pub fn draw(&self) -> &crate::drawing::Draw { &self.draw }
    /// The private cel mask stays in Rust. Mobile needs only the bounded projection on the current stage.
    pub fn drawing_selection(&self) -> Option<crate::drawing::pixels::Overlay> {
        if !self.draw.has_anchor() || self.dock.workspace() != crate::layout::Workspace::Draw { return None; }
        self.draw.selection_overlay(&self.draw_stage()?, &self.documents)
    }
    /// For input sources that may reject a palm after a press: a first layer and its stroke are one edit.
    pub fn defer_first_drawing_layer(&mut self) { self.draw.defer_first_layer(); }
    /// Gives the Draw workspace the platform's pen queue for the window (the front end attaches the source).
    pub fn set_pen_queue(&mut self, queue: styk_services::input::InputQueue) { self.draw.set_queue(queue); }
    /// Draw is the workspace and its tool paints: presses on the stage are strokes.
    pub fn painting(&self) -> bool { self.dock.workspace() == crate::layout::Workspace::Draw && self.draw.paints() }
    /// The Build workspace: its session, tools and the Structure panel's model.
    pub fn builder(&self) -> &crate::builder::Builder { &self.builder }
    pub fn timeline(&self) -> &crate::timeline::Panel { &self.timeline }
    pub fn settings(&self) -> &crate::settings::Settings { &self.settings }
    pub fn start_timeline(&mut self, spawner: &dyn styk_services::Spawner, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), styk_services::SpawnError> {
        self.timeline.start(spawner, wake)
    }
    pub fn start_settings(&mut self, spawner: &dyn styk_services::Spawner, storage: Arc<dyn styk_services::storage::Storage>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), styk_services::SpawnError> {
        self.settings_store = Some(crate::settings::persistence::Persistence::start(spawner, storage, wake)?); Ok(())
    }
    pub fn start_vfx_services(&mut self, spawner: &dyn styk_services::Spawner, random: Arc<dyn styk_services::random::RandomSource>, storage: Option<Arc<dyn styk_services::storage::Storage>>, wall: Arc<dyn styk_services::clock::WallClock>, locale: String, wake: crate::frames::Wake) -> Result<(), styk_services::SpawnError> {
        self.vfx.start_services(spawner, random, storage, wall, locale, wake)
    }
    pub fn vfx_idle(&self) -> bool { self.vfx.idle() }
    pub fn start_vfx(&mut self, spawner: &dyn styk_services::Spawner, wake: crate::frames::Wake) -> Result<(), styk_services::SpawnError> { self.vfx.start(spawner, wake) }
    pub(crate) fn vfx_event(&mut self, event: crate::vfx::Event) -> Vec<Effect> {
        let maintenance = matches!(event, crate::vfx::Event::GizmoEnvironment(_) | crate::vfx::Event::Wake { .. } | crate::vfx::Event::Finish { .. } | crate::vfx::Event::Abandon);
        let mut effects = Vec::new();
        if !maintenance && !self.vfx.call_pending() {
            let stage = self.stage();
            if self.timeline.finish(&mut self.documents, &mut self.session, stage.as_deref()).is_err() {
                return self.defer(Command::Vfx(event));
            }
            self.inspector.finish(&mut self.documents, &mut self.session, &mut effects);
        }
        effects.extend(self.vfx.update(event, &mut self.documents, &mut self.session, &mut self.overlays, &mut self.focus, self.now));
        // A paint field opens the shared colour picker (Solid and Gradient), not a popover of its own.
        if let Some(crate::vfx::model::Popup { body: crate::vfx::model::PopupBody::Paint { binding, paint }, .. }) = self.vfx.model().popup.clone() {
            effects.extend(self.vfx.update(crate::vfx::Event::ClosePopup, &mut self.documents, &mut self.session, &mut self.overlays, &mut self.focus, self.now));
            self.vfx_paint_serial += 1;
            let request = (1 << 44) + self.vfx_paint_serial;
            self.picker_parts().vfx_opened(request, binding, &paint.json, &mut effects);
        }
        if let Some(tick) = self.vfx.seek.take() {
            effects.extend(self.timeline_event(crate::timeline::Event::Action { id: CommandId::TimelineSeek, payload: crate::timeline::Payload::EffectKey(tick), now: self.now }));
        }
        effects
    }
    pub fn set_audio(&mut self, audio: Result<crate::audio::AudioTransport, String>) { self.timeline.set_audio(audio); }
    /// Receipt of the Settings maintenance lane; the app combines it with layout's receipt after QuitReady.
    pub fn settings_idle(&self) -> bool { self.settings_store.as_ref().is_none_or(|store| store.idle()) }
    /// Loads the palettes every picker shares and saves each change (`color_picker::persistence`). The picker keeps its
    /// store; changes made before the load lands are replayed onto it.
    pub fn start_palettes(&mut self, spawner: &dyn styk_services::Spawner, storage: Arc<dyn styk_services::storage::Storage>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), styk_services::SpawnError> {
        self.palette_store = Some(crate::color_picker::persistence::Persistence::start(spawner, storage, wake)?);
        self.color_picker.begin_load();
        Ok(())
    }
    /// Receipt of the palettes' lane, which the app combines with layout's and Settings' after QuitReady.
    pub fn palettes_idle(&self) -> bool { self.palette_store.as_ref().is_none_or(|store| store.idle()) }
    /// When the palettes' lane must wake (a debounce, a retry); `None` while a worker answer is the wake.
    pub fn palettes_deadline(&self) -> Option<u64> { self.palette_store.as_ref().and_then(|s| s.deadline()) }
    fn palettes_event(&mut self, event: crate::color_picker::persistence::Event) {
        use crate::color_picker::persistence::{Completion, Event};
        match event {
            Event::Wake { now } => {
                // Storage failures are silent, as today's (`Palette storage is optional`); the lane retries or settles.
                if let Some(Completion::Loaded(Ok(loaded))) = self.palette_store.as_mut().and_then(|store| store.poll(now)) {
                    if self.color_picker.loaded(loaded.store) {
                        self.sync_palettes();
                        if let Some(store) = &mut self.palette_store { drop(store.poll(now)); }
                    } else {
                        self.palette_saved = self.color_picker.store().version();
                    }
                }
            }
            Event::Finish { now } => {
                if let Some(store) = &mut self.palette_store { store.finish(now); }
                self.palettes_event(Event::Wake { now });
            }
            Event::Abandon => self.palette_store = None,
        }
    }
    /// A palette change since the last snapshot becomes the lane's newest pending write (after the load settled).
    fn sync_palettes(&mut self) {
        let version = self.color_picker.store().version();
        let Some(store) = &mut self.palette_store else { return };
        if store.loaded() && version != self.palette_saved {
            store.changed(self.color_picker.store().to_value(), self.now.max(self.overlays.now()));
            self.palette_saved = version;
        }
    }
    /// The colour picker's popover model while it is open (rebuilt by [`Core::refresh`] when its key changes).
    pub fn color_picker(&self) -> Option<Arc<crate::color_picker::model::Model>> {
        self.color_picker_model.as_ref().map(|(_, model)| model.clone())
    }
    /// The colour picker and its palettes.
    pub fn color_picker_state(&self) -> &crate::color_picker::Picker {
        &self.color_picker
    }
    fn picker_parts(&mut self) -> crate::color_picker::wiring::Parts<'_> {
        crate::color_picker::wiring::Parts {
            picker: &mut self.color_picker,
            inspector: &mut self.inspector,
            documents: &mut self.documents,
            view: &mut self.view,
            session: &mut self.session,
            overlays: &mut self.overlays,
            focus: &mut self.focus,
            presentation: &self.presentation,
            vfx_paint: &mut self.vfx_paint,
            vfx_commit: &mut self.vfx_commit,
        }
    }
    /// The popover's model, rebuilt only when the picker, the active document or its revision changed.
    fn refresh_color_picker(&mut self) -> Vec<Effect> {
        let effects = self.picker_parts().refresh();
        let document = self.documents.active().map(|document| (document.id(), document.revision()));
        let key = (self.color_picker.version(), document);
        if self.color_picker_model.as_ref().is_some_and(|(old, _)| *old == key) {
            return effects;
        }
        let project = crate::color_picker::wiring::project_colors(&self.documents);
        self.color_picker_model = self.color_picker.model(project.as_deref()).map(|model| match self.color_picker_model.take() {
            Some((_, old)) if *old == model => (key, old),
            _ => (key, Arc::new(model)),
        });
        effects
    }
    fn input_fenced(&self) -> bool { self.documents.edits_locked() || self.session_end_expired() }
    pub fn next_deadline(&self) -> Option<u64> {
        if self.input_fenced() { return [self.overlay_deadline(), self.settings_store.as_ref().and_then(|s| s.deadline()), self.palettes_deadline(), self.vfx.deadline()].into_iter().flatten().min(); }
        [self.overlay_deadline(), self.timeline.deadline(), self.inspector.deadline(), self.settings_store.as_ref().and_then(|s| s.deadline()), self.palettes_deadline(), self.vfx.deadline(), self.library.deadline(),
            ((!self.command_queue.is_empty() || self.settings_mode_pending) && !self.activity().operation).then_some(self.now)].into_iter().flatten().min()
    }
    /// Shared barrier used by the document host before save, scope changes, close, quit and session end.
    /// Its caller retains a Busy request, exactly as Documents::dispatch does.
    pub fn dispatch_document(&mut self, request: crate::documents::Request) -> crate::documents::Dispatch {
        if self.input_fenced() { return Err((crate::documents::DocumentsError::Busy.into(), request)); }
        if matches!(request, crate::documents::Request::Publish) { return self.documents.dispatch(request); }
        let mut effects = Vec::new();
        let settled = self.finish_panels(&mut effects);
        self.show_notices(&effects);
        if !settled { return Err((crate::documents::DocumentsError::Busy.into(), request)); }
        let effects = self.settings_event(crate::settings::Event::Flush { now: self.now });
        self.show_notices(&effects);
        self.documents.dispatch(request)
    }
    /// The real document wake adapter. Every completion, including a refusal's session events, is consumed here.
    pub fn poll_document(&mut self) -> Option<crate::documents::Effect> {
        use crate::documents::Effect as DocumentEffect;
        let effect = self.documents.poll()?;
        match effect {
            DocumentEffect::Called { job, answer, .. } if self.movieclips.owns(job) => {
                let result = self.session.take(answer);
                let effects = crate::movieclips::finished(self, job, Some(result));
                self.show_notices(&effects);
                Some(DocumentEffect::None)
            }
            DocumentEffect::Failed { job, error } if self.movieclips.owns(job) => {
                let effects = crate::movieclips::finished(self, job, Some(Err(crate::inspector::host_refusal(&error))));
                self.show_notices(&effects);
                Some(DocumentEffect::None)
            }
            DocumentEffect::Cancelled(job) | DocumentEffect::Stale(job) if self.movieclips.owns(job) => {
                drop(crate::movieclips::finished(self, job, None));
                Some(DocumentEffect::None)
            }
            DocumentEffect::Called { job, answer, .. } if self.inspector.owns(job) => {
                let result = self.session.take(answer);
                let effects = self.inspector.layer_moved(&mut self.documents, &mut self.view, &mut self.session, job, crate::inspector::MoveOutcome::Called(result));
                self.show_notices(&effects);
                Some(DocumentEffect::None)
            }
            DocumentEffect::Failed { job, error } if self.inspector.owns(job) => {
                let effects = self.inspector.layer_moved(&mut self.documents, &mut self.view, &mut self.session, job, crate::inspector::MoveOutcome::Failed(crate::inspector::host_refusal(&error)));
                self.show_notices(&effects);
                Some(DocumentEffect::None)
            }
            DocumentEffect::Cancelled(job) | DocumentEffect::Stale(job) if self.inspector.owns(job) => {
                let outcome = if matches!(effect, DocumentEffect::Cancelled(_)) { crate::inspector::MoveOutcome::Cancelled } else { crate::inspector::MoveOutcome::Stale };
                let effects = self.inspector.layer_moved(&mut self.documents, &mut self.view, &mut self.session, job, outcome);
                self.show_notices(&effects);
                Some(DocumentEffect::None)
            }
            DocumentEffect::Called { answer, .. } => {
                if self.vfx.call_pending() {
                    self.vfx.completed(Ok(answer));
                    return Some(DocumentEffect::None);
                }
                let result = self.session.take(answer);
                let stage = self.stage();
                self.timeline.completed(&self.documents, stage.as_deref(), result.is_ok());
                if let Err(message) = result { self.show_notices(&[warn(message)]); }
                Some(DocumentEffect::None)
            }
            // A Library insert's answer: its events reach the dispatch record whatever the result.
            DocumentEffect::Inserted { token, answer, .. } => {
                let result = self.session.take(*answer).map(|_| ()).map_err(crate::i18n::Label::Msg);
                let now = self.now;
                self.library.insert_done(token, result, now);
                Some(DocumentEffect::None)
            }
            DocumentEffect::LibraryExported { token, result } => {
                let cx = library_cx!(self);
                self.library.exported(token, result, &cx);
                Some(DocumentEffect::None)
            }
            DocumentEffect::InsertFailed { token, error, answer } => {
                let message = match answer { Some(answer) => self.session.take(*answer).err().map(crate::i18n::Label::Msg), None => None };
                let now = self.now;
                self.library.insert_done(token, Err(message.unwrap_or_else(|| crate::library::refusal_label(&error))), now);
                Some(DocumentEffect::None)
            }
            effect @ (DocumentEffect::Failed { .. } | DocumentEffect::Cancelled(_) | DocumentEffect::Stale(_)) => {
                if self.vfx.call_pending() {
                    self.vfx.completed(Err(crate::i18n::Msg::new("native.vfx.operationFailed").with("detail", format!("{effect:?}"))));
                    return Some(effect);
                }
                let stage = self.stage(); self.timeline.completed(&self.documents, stage.as_deref(), false);
                Some(effect)
            }
            effect => Some(effect),
        }
    }
    pub fn new(documents: Documents) -> Core {
        let mut core = Core::default();
        core.documents = documents;
        core
    }

    /// The derived-facts worker. Without one, a fact that needs geometry stays pending.
    pub fn set_facts(&mut self, facts: Facts) {
        if let Some(old) = &mut self.facts { self.inspector.retire_final(old); }
        self.facts = Some(facts);
    }

    pub fn facts(&self) -> Option<&Facts> {
        self.facts.as_ref()
    }

    /// The published generations of a document, which the workers read.
    pub fn set_source(&mut self, document: DocumentId, source: Arc<dyn FrameDocument>) {
        self.sources.insert(document, source);
    }

    /// Gives a document its stage. A stage already attached to it is closed first; a document that is not open has none.
    pub fn set_stage(&mut self, document: DocumentId, stage: Arc<Surface>) {
        let Some(lineage) = self.documents.get(document).map(|open| open.lineage()) else {
            stage.close();
            return;
        };
        if let Some((_, old)) = self.stages.insert(document, (lineage, stage)) {
            old.close();
        }
    }

    fn stage_of(&self, document: DocumentId) -> Option<Arc<Surface>> {
        let (lineage, stage) = self.stages.get(&document)?;
        self.documents.get(document).is_some_and(|open| open.lineage() == *lineage).then(|| stage.clone())
    }

    /// The active document's stage, which the stage widget shows. A closed or replaced document has none.
    pub fn stage(&self) -> Option<Arc<Surface>> {
        self.stage_of(self.documents.active()?.id())
    }

    /// A document closed: its painter and host are closed and dropped (neither joins a worker).
    pub fn close_stage(&mut self, document: DocumentId) {
        if let Some((_, stage)) = self.stages.remove(&document) {
            stage.close();
        }
    }

    /// Drops the stage of every document that was closed or replaced (the documents host closes tabs on its own:
    /// `Effect::Closed`, `ClosedSaved`, the last tab's replacement, quit), so a stage never outlives its document.
    fn prune_stages(&mut self) {
        let gone: Vec<DocumentId> = self.stages.keys().copied().filter(|id| self.stage_of(*id).is_none()).collect();
        for id in gone {
            self.close_stage(id);
            self.sources.remove(&id);
        }
    }

    pub fn view_state(&self) -> &ViewState {
        &self.view
    }

    /// The view state, for the panels that set it (the timeline's frame range, the workspace tab).
    pub fn view_state_mut(&mut self) -> &mut ViewState {
        &mut self.view
    }

    pub fn inspector(&self) -> &Panel {
        &self.inspector
    }

    /// How the interface writes text in the selected language.
    pub fn presentation(&self) -> &Presentation {
        &self.presentation
    }

    /// Selects the interface's language (a catalogue locale: `de`, `pt-BR`); `false` for one the catalogue lacks.
    pub fn set_locale(&mut self, id: &str) -> bool {
        match Presentation::new(id) {
            Some(presentation) => {
                self.presentation = presentation;
                true
            }
            None => false,
        }
    }

    /// Which target holds focus, the scopes and the text-entry gate (`docs/native/text-input.md`).
    pub fn focus(&self) -> &FocusState {
        &self.focus
    }

    pub fn focus_mut(&mut self) -> &mut FocusState {
        &mut self.focus
    }

    /// What the session reported during the last dispatch (events, drawing forks, the clipboard filled).
    pub fn session_report(&self) -> &Session {
        &self.session
    }

    /// The recovery views: the offer, the chooser and the close prompt.
    /// The Library panel: its views read `library().model()`.
    pub fn library(&self) -> &crate::library::Panel { &self.library }
    /// A paged library view has no desktop scroller. A zero count closes its thumbnail window.
    pub fn set_library_page(&mut self, first: usize, count: usize) { self.library.visible_page(first, count); }
    /// Starts the Library's lanes on the platform's store root and services (`styk_platform::shell::library_root`).
    pub fn start_library(&mut self, services: crate::library::lanes::Services) -> Result<(), styk_services::SpawnError> {
        let Some(runtime) = &self.runtime else { return Err(styk_services::SpawnError("the runtime is not started".into())) };
        let (spawner, wake) = (runtime.spawner.clone(), runtime.progress.wake());
        self.library.start(spawner.as_ref(), services, wake)
    }
    fn library_event(&mut self, event: crate::library::Event) -> Vec<Effect> {
        let cx = library_cx!(self);
        let mut effects = self.library.update(event, &cx);
        effects.extend(self.library_asks());
        effects
    }
    /// What the Library asked for: an insert's barrier and stamp, a documents request, a menu, a command, a toast.
    fn library_asks(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        for _ in 0..crate::library::MAX_QUEUED {
            let asks = self.library.take_asks();
            if asks.is_empty() { break; }
            for ask in asks {
                match ask {
                    crate::library::Ask::Insert { path, name, at } => {
                        // `insert`: pause, finish the current edit, then read where it lands.
                        if !self.finish_panels(&mut effects) { effects.push(warn(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))); continue; }
                        self.timeline.pause_playback();
                        let position = at.and_then(|point| self.stage().and_then(|stage| stage.window_to_document(point)));
                        let stamp = self.documents.active().and_then(|document| {
                            let view = document.view().ok()?;
                            let layer = crate::inspector::facts::active_layer(document.records().ok()?);
                            Some(crate::documents::InsertStamp { document: document.id(), revision: view.revision, tick: view.tick, layer })
                        });
                        let cx = library_cx!(self);
                        self.library.begin_insert(path, name, position, stamp, &cx);
                    }
                    crate::library::Ask::Request(request) => match self.dispatch_document(request) {
                        Ok(effect) => effects.extend(self.document_effect(&effect)),
                        Err((error, request)) => self.library.refused(error, request, self.now),
                    },
                    crate::library::Ask::Menu(event) => { let now = self.overlays.now(); effects.extend(self.overlay_event(event, now)); }
                    crate::library::Ask::Run(id) => effects.extend(self.run(id)),
                    crate::library::Ask::Notice(message) => effects.push(warn(message)),
                    crate::library::Ask::Save => {
                        // `save`: pause, finish the current edit, then read what is selected where.
                        if !self.finish_panels(&mut effects) { effects.push(warn(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))); continue; }
                        self.timeline.pause_playback();
                        let stamp = self.documents.active().and_then(|document| {
                            let view = document.view().ok()?;
                            Some(crate::library::SaveStamp { document: document.id(), revision: view.revision, uids: view.selection.uids.iter().map(|uid| f64::from(*uid)).collect(), tick: view.tick })
                        });
                        let cx = library_cx!(self);
                        self.library.begin_save(stamp, &cx);
                    }
                    crate::library::Ask::Dialog { targets, initial } => {
                        use crate::focus::{FocusArea, FocusTarget, TargetKind};
                        let before: Vec<u64> = self.overlays.stack().entries().iter().map(|entry| entry.id).collect();
                        let targets = targets.into_iter().map(|id| if id == crate::library::model::ids::DIALOG_NAME {
                            FocusTarget::new(id.0, FocusArea::Panels, TargetKind::TextEntry)
                        } else { FocusTarget::new(id.0, FocusArea::Panels, TargetKind::Control) }).collect();
                        let now = self.overlays.now();
                        effects.extend(self.overlay_event(crate::overlay::host::Event::OpenOverlay { kind: crate::overlay::Kind::Dialog, guarded: false, targets, initial: Some(initial) }, now));
                        let opened = self.overlays.stack().entries().iter().map(|entry| entry.id).find(|id| !before.contains(id));
                        if let Some(id) = opened { self.library.dialog_opened(id); }
                    }
                    crate::library::Ask::Close(id) => { let now = self.overlays.now(); effects.extend(self.overlay_event(crate::overlay::host::Event::CloseOverlay(id), now)); }
                    crate::library::Ask::Ring(on) => {
                        let kind = on.then_some(crate::overlay::host::Animation::Spinner);
                        let now = self.overlays.now();
                        effects.extend(self.overlay_event(crate::overlay::host::Event::Animate { id: crate::library::LOADING_RING, kind }, now));
                    }
                }
            }
        }
        effects
    }
    pub fn recovery(&self) -> &crate::recovery::Panel {
        &self.recovery
    }

    /// The chooser dialog's overlay and model, while it is open.
    pub fn recovery_chooser(&self) -> Option<(u64, crate::recovery::model::Chooser)> {
        self.recovery.chooser(&self.documents)
    }

    /// The person's UTC offset in minutes (the platform reads it): recovery copies are listed in local time.
    pub fn set_utc_offset(&mut self, minutes: i32) {
        self.recovery.set_utc_offset(minutes);
    }

    /// An effect of the documents host that needs an answer from a person (a close or quit with unsaved work) or shows
    /// something (the recovery lane): the application hands every effect it takes from `Documents::poll` or
    /// `Documents::dispatch` here. What the core does with it comes back as effects, like a command's.
    pub fn document_effect(&mut self, effect: &crate::documents::Effect) -> Vec<Effect> {
        if self.session_end_expired() { return Vec::new(); }
        let mut effects = self.recovery.effect(effect, &self.documents, &mut self.overlays, &mut self.focus);
        use crate::documents::Effect as Doc;
        let picker = match effect {
            Doc::OpenDialog => self.pickers.open(&self.presentation),
            Doc::SaveDialog { prompt, name, .. } => self.pickers.save(*prompt, &self.presentation, name.clone()),
            _ => None,
        };
        if let Some((id, request)) = picker { effects.push(Effect::Dialog { id, request }); }
        else if let Doc::SaveDialog { prompt, .. } = effect {
            // A conflicting dialog must release the documents host's save continuation.
            effects.extend(self.file_request(crate::documents::Request::SaveTarget { prompt: *prompt, target: None }));
        }
        effects.extend(self.refresh());
        self.library_quit(effects)
    }

    /// The Library joins the one quit order: when documents grant `QuitReady` its fence closes (nothing new starts) and
    /// `QuitReady` waits, without a deadline, for the write in flight to answer; at session end the write is cancelled
    /// instead and nothing waits. A held `QuitReady` goes out from the wake that finds the Library idle.
    fn library_quit(&mut self, mut effects: Vec<Effect>) -> Vec<Effect> {
        if effects.contains(&Effect::QuitReady) {
            if self.session_end_requested() { self.library.abandon(); } else { self.library.fence(); }
            if !self.library.idle() { effects.retain(|effect| *effect != Effect::QuitReady); self.library_quit_held = true; }
        }
        if self.library_quit_held && (self.library.idle() || self.session_end_requested()) {
            if self.session_end_requested() { self.library.abandon(); }
            self.library_quit_held = false;
            effects.push(Effect::QuitReady);
        }
        effects
    }

    pub fn request_quit(&mut self) -> Vec<Effect> {
        self.dispatch(Command::Quit)
    }

    /// A bounded OS checkpoint. Time comes from the application's injected clock;
    /// the platform supplies its shutdown budget. Repeated requests coalesce.
    pub fn request_session_end(&mut self, now: std::time::Duration, timeout: std::time::Duration) -> Vec<Effect> {
        self.recovery.session_end(now, timeout);
        self.request_quit()
    }

    pub fn session_end_deadline(&self) -> Option<std::time::Duration> { self.recovery.session_end_deadline() }
    pub fn session_end_expired(&self) -> bool { self.recovery.session_end_expired() }
    pub fn session_end_requested(&self) -> bool { self.recovery.session_end_requested() }

    /// Run before polling worker replies, including replies queued at the deadline.
    pub fn session_end_tick(&mut self, now: std::time::Duration) -> Vec<Effect> {
        let effects = self.recovery.session_end_tick(now, &mut self.documents);
        self.library_quit(effects)
    }

    /// Called once on a host wake, after its bounded poll, never from refresh or view.
    pub fn documents_progress(&mut self) -> Vec<Effect> {
        let mut document_effects = Vec::new();
        let mut effects = self.recovery.progress(&mut self.documents, &mut self.overlays, &mut self.focus, &mut document_effects);
        for effect in document_effects { effects.extend(self.document_effect(&effect)); }
        if let Some(request) = self.file_waiting.take() { effects.extend(self.file_request(request)); }
        self.library_quit(effects)
    }

    /// The shared notice effect reaches the existing bounded stage-message owner.
    pub fn show_notice(&mut self, notice: Notice) -> Vec<Effect> {
        use crate::overlay::messages::{Message, Tone};
        let tone = match notice.severity { Severity::Info => Tone::Info, Severity::Warning => Tone::Warning, Severity::Error => Tone::Error };
        let mut message = Message::new(self.overlays.fresh_id(), "notice", tone, false, Vec::new());
        message.text = self.presentation.text(&notice.message);
        // Today's toast policy for a command's notice (`error_policy::classify`): a routine failure expires after 8 s and can be
        // dismissed, a warning after 6 s. A failure that must stay (an open or a save refused) is the host's own message.
        let policy = match notice.severity {
            Severity::Error => crate::error_policy::classify(crate::error_policy::Kind::Failure, crate::error_policy::Operation::Command),
            Severity::Warning => crate::error_policy::classify(crate::error_policy::Kind::User, crate::error_policy::Operation::Command),
            Severity::Info => None,
        };
        if let Some(policy) = policy {
            message.timeout = match policy.lifetime { crate::error_policy::Lifetime::Timed { milliseconds } => u64::from(milliseconds), crate::error_policy::Lifetime::UntilDismissed => 0 };
            message.dismissible = policy.dismissible;
        }
        self.overlay_event(crate::overlay::host::Event::ShowMessage(message), self.overlays.now())
    }

    /// Rebuilds the view models whose inputs changed since the last call, and places pending fact requests. The effects
    /// are the recovery views' (the offer's message, a dialog closing); the application carries them out like a command's.
    pub fn refresh(&mut self) -> Vec<Effect> {
        if self.input_fenced() { return Vec::new(); }
        self.prune_stages();
        self.sync_stage();
        self.sync_stage_settings();
        // In Draw, Properties shows the tool's options; leaving Draw ends a stroke in progress (it keeps its ink).
        let drawing = (self.dock.workspace() == crate::layout::Workspace::Draw).then(|| self.draw.studio().tool().icon());
        if self.view.drawing() != drawing {
            if drawing.is_none() { self.draw.finish(); self.draw.deselect(); }
            self.view.set_drawing(drawing);
        }
        // The handles over the stage follow the selection; they are made with the frame they are drawn over.
        if let (Some(stage), Some(doc)) = (self.stage(), self.documents.active()) && let Ok(selection) = doc.selection() {
            // Locked layers and the layer focus, as the pick reads them (`tools::query`): no handles where no press lands.
            let locked: Vec<String> = doc.records().ok().and_then(|records| records.path(&["_styk", "layers", "byId"]).and_then(styk_doc::Value::as_obj).map(|layers| {
                layers.iter().filter(|(_, layer)| matches!(layer.get("locked"), Some(styk_doc::Value::Bool(true)))).map(|(id, _)| id.to_string()).collect()
            })).unwrap_or_default();
            let focus = self.view.layer_focus_lock(doc.id(), doc.lineage());
            stage.set_selection(selection.uid, &selection.uids, selection.joint as i32, &locked, focus.as_deref());
        }
        self.timeline.refresh(&self.documents, &mut self.view, &self.settings);
        let _ = self.documents.set_auto_key(self.settings.animation().timeline_mode == crate::settings::TimelineMode::Advanced && self.settings.view().auto_key);
        let selection = self.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.uids.len())).unwrap_or(0);
        let seeking = self.timeline.playing();
        let cx = library_cx!(self);
        self.library.refresh(&cx, selection, seeking);
        let source = self.documents.active().and_then(|document| self.sources.get(&document.id())).cloned();
        self.sync_movieclip_section();
        let mut saved_sections = None;
        if let Some(value) = self.inspector.sync_memory(&self.settings.value(crate::settings::SettingId::InspectorSections)) { saved_sections = Some(value); }
        self.inspector.set_building(self.builder.active());
        self.inspector.refresh(&mut self.documents, &self.view, self.facts.as_mut(), source.clone(), &mut self.session);
        // Build follows the document: a replaced one ends the session, a create session adopts its first figure. Its aids
        // that are settings follow Settings.
        drop(self.builder.sync(&self.documents));
        self.builder.set_saved(self.build_saved());
        self.builder.refresh(&self.documents);
        self.inspector.set_branch_scope(self.builder.branch());
        if let Some(stage) = self.stage() { stage.set_build(self.builder.active().then(|| self.builder.aids().static_handles)); }
        let stage_view = self.stage().and_then(|s| s.view()).unwrap_or_default();
        self.vfx.refresh(&self.documents, source, &self.view, stage_view, self.timeline.playing(), true, self.presentation.locale(), &self.overlays);
        self.refresh_effects();
        let mut effects = self.inspector.sync_dialog(&mut self.documents, &mut self.overlays, &mut self.focus);
        let mut document_effects = Vec::new();
        effects.extend(self.recovery.refresh(&mut self.documents, &mut self.overlays, &mut self.focus, &self.presentation, &mut document_effects));
        for effect in document_effects { effects.extend(self.document_effect(&effect)); }
        effects.extend(self.refresh_color_picker());
        self.sync_palettes();
        // The Properties sections a person opened or closed are saved (`inspectorSections`).
        if let Some(value) = saved_sections { effects.extend(self.settings_event(crate::settings::Event::Set { id: crate::settings::SettingId::InspectorSections, value, now: self.now })); }
        effects.extend(self.library.take_view_effects());
        effects
    }

    /// Toolkit adapters bind command choices; arbitrary owners receive `OverlayChoice` effects.
    pub fn bind_select(&mut self, invoker: crate::focus::FocusId, choices: Vec<Option<Command>>) {
        self.select_commands = Some((invoker, choices));
    }

    pub fn overlays(&self) -> &crate::overlay::host::Host { &self.overlays }
    pub fn shortcuts_mut(&mut self) -> &mut crate::shortcuts::Shortcuts { &mut self.shortcuts }

    /// Replace the window's single wake with this deadline, or cancel it for `None`.
    /// At that wake dispatch `Command::Overlay { event: Event::Tick, now }`.
    pub fn overlay_deadline(&self) -> Option<u64> { self.overlays.next_deadline() }

    /// One window wake for recovery, session end, overlays and an available layout lane.
    /// An occupied lane resumes from its worker receipt, not repeated expired deadlines.
    pub fn wake_deadline(&self, layouts_ready: bool) -> Option<u64> {
        if self.session_end_expired() { return None; }
        self.documents.recovery_deadline().into_iter().chain(self.session_end_deadline())
            .map(|due| due.as_millis().min(u128::from(u64::MAX)) as u64)
            .chain(self.next_deadline()).chain(layouts_ready.then(|| self.dock.deadline()).flatten()).min()
    }

    fn overlay_event(&mut self, event: crate::overlay::host::Event, now: u64) -> Vec<Effect> {
        self.now = now;
        if !self.input_fenced() && let crate::overlay::host::Event::Key { key, ctrl: false, meta: false, alt: false } = &event
            && let Some(effect) = self.vfx.popup_key(key, &self.overlays, &mut self.focus) { return vec![effect]; }
        use crate::overlay::host::Purpose;
        let invoker = self.overlays.menus().iter().find_map(|m| match m.purpose() {
            Purpose::Select { invoker } | Purpose::Pick { invoker } => Some(invoker),
            Purpose::Commands => None,
        });
        let update = self.overlays.event(event, &mut self.focus, now);
        let mut effects = Vec::new();
        let choice = invoker.zip(update.chose);
        let command = choice.and_then(|(invoker, index)| {
            self.select_commands.as_ref().filter(|(id, _)| *id == invoker)
                .and_then(|(_, commands)| commands.get(index)).cloned().flatten()
        });
        if let Some((invoker, index)) = choice {
            // The Tweener's type was chosen: it becomes the type, and the Tweener the tool.
            if invoker == crate::stage::ids::RAIL_TWEENER && let Some(&tween) = crate::tools::TweenType::ALL.get(index) {
                if let Some(tools) = &mut self.tools { tools.set_tween(tween); }
                effects.extend(self.stage_event(crate::stage::Event::Tool(crate::stage::Tool::Tweener)));
            }
            effects.push(Effect::OverlayChoice { invoker, index });
        }
        if self.overlays.menus().is_empty() { self.select_commands = None; }
        if update.effects.contains(&crate::overlay::Effect::ReleaseHeldKeys) {
            let releases: Vec<_> = self.shortcuts.release_all().collect();
            for release in releases { effects.push(Effect::ShortcutReleased(release)); if !self.input_fenced() { effects.extend(self.invoke(crate::command_queue::Invocation::release(release, self.documents.active().map(|d| d.id())))); } }
        }
        let from_host = update.effects.clone();
        effects.extend(update.effects.into_iter().map(Effect::Overlay));
        self.picker_parts().overlay_effects(&from_host, &mut effects);
        if let Some(id) = update.dismissed { effects.push(Effect::MessageDismissed(id)); }
        if let Some(command) = update.run { effects.extend(self.dispatch(Command::Run(command))); }
        if let Some(document) = update.activate { effects.extend(self.dispatch(Command::Activate(document))); }
        if let Some(event) = update.act { effects.extend(self.dispatch(Command::Recovery(event))); }
        if let Some(command) = command { effects.extend(self.dispatch(command)); }
        effects
    }

    /// Runs one command.
    pub fn dispatch(&mut self, command: Command) -> Vec<Effect> {
        // Accepted document quit fences all input. Only preference maintenance and
        // overlay housekeeping may run; a wake must never replay deferred edits.
        if let Command::DialogAnswer { id, result } = command {
            self.session = Session::default();
            return self.dialog_answer(id, result);
        }
        if self.input_fenced() {
            return match command {
                Command::Overlay { event, now } => self.overlay_event(event, now),
                Command::Settings(event @ (crate::settings::Event::Finish { .. } | crate::settings::Event::Wake { .. } | crate::settings::Event::Abandon)) => self.settings_event(event),
                Command::Palettes(event) => { self.palettes_event(event); Vec::new() }
                Command::Run(id) if lifecycle::fenced(id) => self.run(id),
                Command::Vfx(event @ (crate::vfx::Event::Finish { .. } | crate::vfx::Event::Wake { .. } | crate::vfx::Event::Abandon)) => self.vfx.maintenance(event),
                Command::Wake { now } => {
                    self.now = now;
                    self.palettes_event(crate::color_picker::persistence::Event::Wake { now });
                    let mut effects = self.settings_event(crate::settings::Event::Wake { now });
                    effects.extend(self.vfx.maintenance(crate::vfx::Event::Wake { now }));
                    effects.extend(self.overlay_event(crate::overlay::host::Event::Tick, now));
                    // The Library's write in flight is maintenance too: its receipt releases a held QuitReady.
                    self.library.drain();
                    self.library_quit(effects)
                }
                _ => Vec::new(),
            };
        }
        if matches!(&command, Command::Activate(_) | Command::Run(_) | Command::Inspector(_) | Command::Timeline(_) | Command::Quit | Command::Blur | Command::Recovery(_)) {
            if let Some(tools) = &mut self.tools { tools.cancel(); }
        }
        self.session = Session::default();
        let mut document_effects = Vec::new();
        let mut effects = match command {
            Command::DialogAnswer { .. } => Vec::new(), // handled before the quit fence: saves may be completing quit
            #[cfg(feature = "devtools")]
            Command::Developer(event) => self.dev_extension_dispatch(event),
            Command::Quit => {
                self.quit_pending = true;
                let mut effects = Vec::new();
                if self.finish_panels(&mut effects) {
                    self.quit_pending = false;
                    effects.extend(self.recovery.quit(&mut self.documents, &mut self.overlays, &mut self.focus, &mut document_effects));
                }
                effects
            }
            Command::Shell(event) => {
                let mut effects = Vec::new();
                if self.finish_panels(&mut effects) { effects.push(Effect::ShellReady(event)); }
                else { effects.extend(self.defer(Command::Shell(event))); }
                effects
            }
            Command::KeyPressed { chord, repeat, prevented } => self.key_pressed(chord, repeat, prevented),
            Command::KeyReleased { key, cancelled } => self.key_released(&key, cancelled),
            Command::Draw(event) => self.draw_event(event),
            Command::Blur => {
                self.alt_graph = false;
                self.draw.finish();
                let releases: Vec<_> = self.shortcuts.release_all().collect();
                let mut effects = Vec::new();
                self.vfx.finish(&mut self.documents, &mut self.session, &mut effects);
                for release in releases { effects.extend(self.invoke(crate::command_queue::Invocation::release(release, self.documents.active().map(|d| d.id())))); }
                effects
            }
            Command::Wake { now } => self.wake(now),
            Command::Timeline(event) => self.timeline_event(event),
            Command::Vfx(event) => self.vfx_event(event),
            Command::Settings(event) => self.settings_event(event),
            Command::Overlay { event, now } => self.overlay_event(event, now),
            // The layer move's Cancel is a terminal action: it reaches the move while the session is out on the worker
            // (an ordinary edit waits for it instead).
            // Properties' Whole branch switch is Build's scope.
            Command::Inspector(crate::inspector::Event::Toggle(crate::inspector::model::Toggle::BuilderBranch, _)) => self.build_event(crate::builder::Event::Toggle(crate::builder::Aid::Branch)),
            Command::Inspector(event @ crate::inspector::Event::CancelLayerMove) => {
                self.inspector.update(&mut self.documents, &mut self.view, &mut self.session, &self.presentation, event)
            }
            // Releases of the already-open picker join its ordered queue while its session
            // is on the worker. The quit fence above still rejects all edits.
            Command::Inspector(event @ crate::inspector::Event::Paint(_)) if self.inspector.painting() => {
                self.inspector.update(&mut self.documents, &mut self.view, &mut self.session, &self.presentation, event)
            }
            Command::Inspector(event) => {
                let mut effects = Vec::new();
                self.vfx.finish(&mut self.documents, &mut self.session, &mut effects);
                if !self.vfx.settled() { effects.extend(self.defer(Command::Inspector(event))); return effects; }
                let stage = self.stage();
                if self.timeline.finish(&mut self.documents, &mut self.session, stage.as_deref()).is_err() {
                    effects.extend(self.defer(Command::Inspector(event)));
                } else {
                    effects.extend(self.inspector.update(&mut self.documents, &mut self.view, &mut self.session, &self.presentation, event));
                    // A layer move that began now is timed from now (its dialog shows after 150 ms).
                    self.inspector.stamp(self.now, &self.overlays);
                    self.picker_parts().inspector_opened(&mut effects);
                }
                effects
            }
            Command::ColorPicker(event) => {
                // A new personal palette's id: the application clock and a per-window sequence (`Store::fresh_id`
                // keeps it unique in the store).
                self.palette_salt = self.palette_salt.wrapping_add(0x9e37_79b9);
                let (now, salt) = (self.overlays.now(), self.palette_salt);
                let mut effects = self.picker_parts().event(event, now, salt);
                if let Some((binding, json)) = self.vfx_commit.take() {
                    effects.extend(self.vfx_event(crate::vfx::Event::Paint { binding, json }));
                }
                effects
            }
            Command::Palettes(event) => { self.palettes_event(event); Vec::new() }
            Command::Run(id) => self.run(id),
            Command::Recovery(event) => self.recovery.event(event, &mut self.documents, &mut self.overlays, &mut self.focus, &mut document_effects),
            Command::Activate(id) => self.activate(id),
            // Fingers and pens first: what they mean is the touch model's (`stage::touch`), then the stage's.
            Command::Stage(event) => self.touch_stage(event),
            Command::Dock(event) => {
                let now = self.overlays.now();
                // A press on a header does not say which tab it landed on: the tree's last walk measured each tab.
                let event = match event {
                    crate::dock::Event::HeaderPressed { group, tab: None, x, y } => {
                        let tab = self.overlays.target_at(x, y).and_then(crate::dock::ids::group_of).filter(|(g, _)| *g == group).map(|(_, i)| i);
                        crate::dock::Event::HeaderPressed { group, tab, x, y }
                    }
                    other => other,
                };
                let effects = self.dock.handle(event, now);
                self.dock_effects(effects)
            }
            Command::Library(event) => self.library_event(event),
            // A Structure row chosen while the dock's Add (Shift for a finger) is on toggles the part, as Shift and a click do.
            Command::Build(crate::builder::Event::Select { index, toggle: false }) if self.touch.dock().active().contains(&crate::stage::touch::Modifier::Add) => {
                self.build_event(crate::builder::Event::Select { index, toggle: true })
            }
            Command::Build(event) => self.build_event(event),
            Command::Figures(event) => crate::figures::event(self, event),
            Command::Effects(event) => self.effects_event(event),
            Command::Movieclip(event) => crate::movieclips::event(self, event),
        };
        for effect in document_effects { effects.extend(self.document_effect(&effect)); }
        effects.extend(self.refresh());
        self.library_quit(effects)
    }
    pub fn file_pending(&self) -> bool { self.pickers.pending() || self.file_waiting.is_some() || self.documents.operations_pending() }

    pub(crate) fn file_request(&mut self, request: crate::documents::Request) -> Vec<Effect> {
        use crate::documents::{Request, DocumentsError, HostError};
        // A previously accepted save can finish after quit fenced ordinary edits.
        let result = if matches!(request, Request::SaveTarget { .. }) { self.documents.dispatch(request) } else { self.dispatch_document(request) };
        match result {
            Ok(effect) => self.document_effect(&effect).into_iter().chain([Effect::PollDocuments]).collect(),
            Err((HostError::Documents(DocumentsError::Busy), request)) => { self.file_waiting = Some(request); Vec::new() }
            Err((HostError::Documents(error), _)) => vec![warn(Msg::owned(error.message_key().to_owned()))],
            Err(_) => vec![warn(Msg::new("native.operationFailed"))],
        }
    }

    fn dialog_answer(&mut self, id: u64, result: Result<styk_services::dialogs::Choice, String>) -> Vec<Effect> {
        let mut effects = Vec::new();
        let choice = match result { Ok(choice) => Some(choice), Err(_) => { effects.push(warn(Msg::new("native.operationFailed"))); None } };
        match self.pickers.answer(id, choice) {
            Ok(crate::file_actions::Answer::Document(request)) => effects.extend(self.file_request(request)),
            Ok(crate::file_actions::Answer::Audio { owner, path, track, start })
                if self.documents.active().is_some_and(|doc| (doc.id(), doc.lineage()) == owner) => {
                use crate::timeline::{Edit, Event, audio::Edit as Audio};
                effects.extend(self.timeline_event(Event::Edit(Edit::Audio(Audio::Import { path: Some(path), track, start }))));
            }
            Ok(_) => {}
            Err(message) => effects.push(warn(message)),
        }
        effects.extend(self.refresh()); effects
    }

    fn show_notices(&mut self, effects: &[Effect]) {
        for effect in effects { if let Effect::Notice(notice) = effect { drop(self.show_notice(notice.clone())); } }
    }
    fn active_identity(&self) -> Option<(DocumentId, u64)> { self.documents.active().map(|d| (d.id(), d.lineage())) }
    fn wake(&mut self, now: u64) -> Vec<Effect> {
        self.now = now;
        self.inspector.tick(now);
        let mut effects = self.refresh();
        if let Some(answer) = self.audio_open.as_ref().and_then(|worker| worker.take()) { self.audio_open = None; self.set_audio(answer); }
        effects.extend(self.stage_event(crate::stage::Event::Progress));
        // The frame on show became dense: once a stage, the person is told why other figures show their origin only.
        if self.stage().is_some_and(|stage| stage.take_dense_notice()) { effects.push(Effect::Notice(Notice { message: Msg::new("app.denseFrameShowsOrigins"), severity: Severity::Info })); }
        let stage = self.stage();
        if let Some(tools) = &mut self.tools {
            match tools.progress(&mut self.documents, stage.as_deref(), &mut self.session, &self.view) {
                Ok(true) => { self.view.set_context(crate::view_state::InspectorContext::Auto); effects.push(Effect::RequestFrame); }
                Ok(false) => {}
                Err(message) => effects.push(warn(message)),
            }
            if let Some(message) = tools.take_notice() { effects.push(Effect::Notice(Notice { message, severity: Severity::Info })); }
        }
        if let Some((window, hit)) = self.tools.as_mut().and_then(crate::tools::Tools::take_menu) {
            // What applies where the press landed, for a front end that composes its own menu (`crate::actions`).
            if let Some(pressed) = self.tools.as_mut().and_then(crate::tools::Tools::take_pressed) {
                let actions = self.actions_for(pressed);
                self.touch.actions = Some(crate::actions::Actions { at: window, pressed, actions });
            }
            effects.extend(self.open_stage_menu(window, hit));
        }
        // A double click on a movieclip enters it (today's `movieclip-edit` on a double click).
        if let Some(Some((uid, _))) = self.tools.as_mut().and_then(crate::tools::Tools::take_twice)
            && self.movieclip_of(uid).is_some() && let Some(document) = self.documents.active().map(|d| d.id()) {
            let mut options = styk_doc::Obj::new();
            options.set("toggle", styk_doc::Value::Bool(false)); options.set("add", styk_doc::Value::Bool(false));
            match crate::answers::call(&mut self.documents, document, "select", &[styk_doc::Value::Num(f64::from(uid)), styk_doc::Value::Num(-1.0), styk_doc::Value::object(options)], &mut self.session) {
                Ok(_) => effects.extend(self.dispatch(Command::Run(CommandId::MovieclipEdit))),
                Err(message) => effects.push(warn(message)),
            }
        }
        self.palettes_event(crate::color_picker::persistence::Event::Wake { now });
        // The eyedropper is offered wherever there is a stage to sample, and its sample lands when the worker answers.
        let sampler = self.stage().is_some();
        self.color_picker.set_sampler(sampler);
        if let Some((request, answer)) = self.eyedrop.as_ref().and_then(|(request, receiver)| receiver.try_recv().ok().map(|answer| (*request, answer))) {
            self.eyedrop = None;
            let result = answer.map_err(|_| Msg::new("errors.canvasColorSample.chooseAColorInsideTheCanvas"));
            effects.extend(self.picker_parts().sampled(request, result));
        }
        effects.extend(self.settings_event(crate::settings::Event::Wake { now }));
        effects.extend(self.vfx_event(crate::vfx::Event::Wake { now }));
        effects.extend(self.overlay_event(crate::overlay::host::Event::Tick, now));
        let selection = self.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.uids.len())).unwrap_or(0);
        effects.extend(self.library.tick(now, selection));
        effects.extend(self.library_asks());
        let mut effects = self.library_quit(effects);
        // The stage's presses that waited (Animate's and Build's, in the order they came) run before the commands that
        // waited: a gesture stays whole, and a command run first could start new work and split it.
        if !self.waiting_pointers.is_empty() && self.documents.active().is_some_and(|d| d.view().is_ok()) { self.run_waiting_pointers(&mut effects); }
        if self.documents.active().is_none_or(|d| d.view().is_ok()) {
            // Each waiting command gets one try per wake, in order; one that still cannot run waits again at the back.
            for _ in 0..self.deferred.len() {
                let Some((identity, command)) = self.deferred.pop_front() else { break };
                // An edit asked of a project that is no longer in front is dropped quietly; a tab switch, a band event and a file
                // command belong to no project and always run.
                if identity == self.active_identity() || !Self::document_bound(&command) { effects.extend(self.dispatch(command)); }
            }
        }
        // One bounded admission per wake; a preceding command can start another exclusive operation.
        let activity = self.activity();
        match self.command_queue.next(self.documents.active().map(|d| d.id()), activity, crate::command_queue::Settlement::Ready) {
            crate::command_queue::Next::Ready(invocation) => effects.extend(self.invoke(invocation)),
            crate::command_queue::Next::Cancelled(invocation) => {
                if let Some(key) = invocation.key { effects.extend(self.key_released(key, true)); }
            }
            crate::command_queue::Next::Empty | crate::command_queue::Next::Blocked => {}
        }
        if self.quit_pending { effects.extend(self.request_quit()); }
        effects
    }
    fn activity(&self) -> crate::command_queue::Activity {
        crate::command_queue::Activity { operation: self.documents.active().is_some_and(|d| d.view().is_err()), stroke: self.draw.busy(), ..Default::default() }
    }
    fn key_pressed(&mut self, mut chord: crate::text_entry::Chord, repeat: bool, prevented: bool) -> Vec<Effect> {
        if chord.key == "AltRight" && chord.ctrl && chord.alt { self.alt_graph = true; }
        chord.alt_graph |= self.alt_graph;
        use crate::shortcuts::{Scope, Input, Press};
        // Keys in the Library panel never reach the global hotkeys (its container stops them); on the card grid the
        // Library scope answers (Enter, F2, Delete, Shift+F10, the context-menu key).
        let library = self.focus.focused().filter(|id| crate::library::model::ids::owns(*id));
        let scopes = match self.focus.area() {
            _ if library.is_some() => if library == Some(crate::library::model::ids::GRID) { vec![Scope::Library] } else { Vec::new() },
            Some(crate::focus::FocusArea::Timeline) => vec![if self.settings.animation().timeline_mode == crate::settings::TimelineMode::Simple { Scope::Simple } else { Scope::Timeline }],
            Some(crate::focus::FocusArea::Stage) => vec![Scope::Canvas],
            _ => Vec::new(),
        };
        let in_library = library.is_some();
        // The Draw workspace's keys (B, E, G, L, U, [ ], 1–0, Shift+M, X) answer while it is the workspace.
        let scopes = { let mut scopes = scopes; if self.dock.workspace() == crate::layout::Workspace::Draw && !in_library { scopes.insert(0, Scope::Drawing); } scopes };
        // Build's keys (S, B, F9 to F12, Shift+Delete) while a session is open; Enter finishes a polygon draft.
        let building = self.builder.active();
        let scopes = if building { let mut scopes = scopes; if !in_library { scopes.insert(0, Scope::Builder); if self.builder.drafting() { scopes.insert(0, Scope::Polygon); } } scopes } else { scopes };
        #[cfg(feature = "devtools")]
        let scopes = { let mut scopes = scopes; scopes.insert(0, Scope::Developer); scopes };
        // Fit selection (Shift+2) answers everywhere now: in Build it fits the built figure, elsewhere the selection.
        let pressed = self.shortcuts.press(&self.focus, &chord, &scopes, Input { repeat, prevented, composing: self.focus.composing(), blocked_by_overlay: self.overlays.top().is_some(), home: self.documents.active().is_none(), ..Default::default() }, |id| if in_library { id.info().shortcut.is_some_and(|key| key.scope == Scope::Library) } else { id.info().owner != Owner::NotYet || (building && crate::builder::handles(crate::builder::in_build(id))) || crate::drawing::studio::Studio::handles(id) || matches!(id, CommandId::SelectAll | CommandId::Cancel) || Self::stage_command(id, None, None).is_some() || Self::stage_setting(id).is_some() || id == CommandId::ZoomSelection || matches!(id, CommandId::Zoom25 | CommandId::Zoom50 | CommandId::Zoom100 | CommandId::Zoom200) });
        match pressed {
            Press::Run(activation) => {
                let invocation = crate::command_queue::Invocation::press(activation, self.documents.active().map(|d| d.id()));
                match self.command_queue.submit(invocation, self.activity(), self.shortcuts.held()) {
                    crate::command_queue::Submitted::Ready(invocation) => self.invoke(invocation),
                    crate::command_queue::Submitted::Queued => Vec::new(),
                    crate::command_queue::Submitted::Refused { reason, .. } => { self.shortcuts.reject(activation); vec![warn(Msg::new(reason.message_key()))] }
                }
            }
            Press::CancelDrag => self.timeline_event(crate::timeline::Event::Action { id: CommandId::Cancel, payload: crate::timeline::Payload::None, now: self.now }),
            Press::FeatureHistory { .. } => vec![warn(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))],
            Press::Ignored | Press::Consumed => Vec::new(),
        }
    }
    fn key_released(&mut self, key: &str, cancelled: bool) -> Vec<Effect> {
        if key == "AltRight" || key == "AltGraph" { self.alt_graph = false; }
        let Some(mut release) = self.shortcuts.release(key) else { return Vec::new(); };
        release.cancelled |= cancelled;
        let invocation = crate::command_queue::Invocation::release(release, self.documents.active().map(|d| d.id()));
        match self.command_queue.submit(invocation, self.activity(), self.shortcuts.held()) {
            crate::command_queue::Submitted::Ready(invocation) => self.invoke(invocation),
            crate::command_queue::Submitted::Queued => Vec::new(),
            crate::command_queue::Submitted::Refused { reason, .. } => vec![warn(Msg::new(reason.message_key()))],
        }
    }
    fn invoke(&mut self, invocation: crate::command_queue::Invocation) -> Vec<Effect> {
        use crate::command_queue::Phase;
        if invocation.command == CommandId::PlayPan {
            let stage = self.stage();
            match invocation.phase {
                Phase::Press => { self.space_origin = stage.as_ref().and_then(|s| s.view()); if let Some(stage) = stage { drop(stage.event(crate::stage::Event::Space(true))); } Vec::new() }
                Phase::Release { cancelled } => {
                    let same = self.space_origin.take() == stage.as_ref().and_then(|s| s.view());
                    if let Some(stage) = stage { drop(stage.event(crate::stage::Event::Space(false))); }
                    if !cancelled && same { self.run(CommandId::Play) } else { Vec::new() }
                }
                Phase::Invoke => self.run(CommandId::Play),
            }
        } else if let Some(hold) = Self::stage_hold(invocation.command) {
            // R, CapsLock and D are held while a stage drag reads them (today's `handle-edit-hold`, `isolate-hold`, `depth-hold`).
            if let Some(tools) = &mut self.tools { tools.set_hold(hold, matches!(invocation.phase, Phase::Press)); }
            Vec::new()
        } else if matches!(invocation.phase, Phase::Release { .. }) { Vec::new() }
        else if invocation.command.info().owner == Owner::Timeline {
            let payload = if self.focus.area() != Some(crate::focus::FocusArea::Timeline) && matches!(invocation.command, CommandId::FirstFrame | CommandId::PreviousFrame | CommandId::NextFrame | CommandId::LastFrame) {
                crate::timeline::Payload::GlobalNavigation
            } else { crate::timeline::Payload::Modifiers(crate::timeline::Modifiers { extend: invocation.shift, toggle: false }) };
            self.timeline_event(crate::timeline::Event::Action { id: invocation.command, payload, now: self.now })
        } else { self.shift = invocation.shift; let effects = self.run(invocation.command); self.shift = false; effects }
    }
    pub(crate) fn timeline_event(&mut self, event: crate::timeline::Event) -> Vec<Effect> {
        use crate::timeline::{Event, Payload, Phase};
        let mut effects = Vec::new();
        // Import audio with no file chosen yet: the picker first (`file_actions::Pickers::audio`).
        if let Event::Edit(crate::timeline::Edit::Audio(crate::timeline::audio::Edit::Import { path: None, track, start })) = &event {
            // The chooser may stay open through rotation or a new VIEW intent. Pin the destination
            // and time when the musician taps Import, never whichever project happens to be next.
            let model = self.timeline.model();
            let at = start.or(Some(model.tick.max(0.) / model.fps.max(1.)));
            if let Some(doc) = self.documents.active()
                && let Some((id, request)) = self.pickers.audio(&self.presentation, (doc.id(), doc.lineage()), track.clone(), at)
            {
                effects.push(Effect::Dialog { id, request });
            }
            return effects;
        }
        if let Event::Action { id, payload, now } = &event {
            self.now = *now;
            if *id == CommandId::ToggleAutoKey {
                // Auto key is a preference of the view (Settings) that the session applies while the sheet is in use.
                let on = !self.settings.view().auto_key;
                let effects = self.settings_event(crate::settings::Event::Set { id: crate::settings::SettingId::AutoKey, value: styk_doc::Value::Bool(on), now: *now });
                let advanced = self.settings.animation().timeline_mode == crate::settings::TimelineMode::Advanced;
                let _ = self.documents.set_auto_key(advanced && self.settings.view().auto_key);
                return effects;
            }
            if matches!(id, CommandId::TimelineSimple | CommandId::TimelineAdvanced | CommandId::ToggleLoop) {
                let (id, value) = if *id == CommandId::ToggleLoop { (crate::settings::SettingId::LoopPlayback, styk_doc::Value::Bool(!self.settings.animation().loop_playback)) }
                    else { (crate::settings::SettingId::TimelineMode, styk_doc::Value::str(if *id == CommandId::TimelineSimple { "simple" } else { "advanced" })) };
                return self.settings_event(crate::settings::Event::Set { id, value, now: *now });
            }
            let continuing = matches!(payload, Payload::Scrub { phase: Phase::Move | Phase::End | Phase::Cancel, .. });
            // A command that only shows another frame never waits for the document: playback and a scrub end, a field
            // being edited is committed (its call is queued ahead of the one that tells the document the new frame),
            // and the frame is shown in this same turn.
            // The timeline's own edits wait their turn in the timeline while the document is busy (`timeline/panel/edits.rs`),
            // so they settle the panels as a frame change does instead of being refused.
            let shows = matches!(id, CommandId::TimelineSeek | CommandId::TimelineGoToFrame | CommandId::TimelineScrub)
                || matches!(id, CommandId::AddFrame | CommandId::ExtendKeyframe | CommandId::DeleteFrame | CommandId::InsertBlankKey | CommandId::InsertCopiedKey | CommandId::RemoveFrames | CommandId::ClearKeys | CommandId::ToggleOnion | CommandId::TimelineSelectCell | CommandId::TimelineSelectLayer | CommandId::TimelineSelectCard)
                || (matches!(id, CommandId::Play | CommandId::PlayPan) && !self.timeline.playing())
                || (matches!(payload, Payload::GlobalNavigation) && matches!(id, CommandId::FirstFrame | CommandId::PreviousFrame | CommandId::NextFrame | CommandId::LastFrame));
            if shows && !continuing {
                if let Some(tools) = &mut self.tools { tools.cancel(); }
                let stage = self.stage();
                if let Err(message) = self.timeline.settle(&mut self.documents, &mut self.session, stage.as_deref()) { effects.push(warn(message)); }
                Lifecycle::finish(&mut self.inspector, &mut self.documents, &mut self.session, &mut effects);
            } else if *id != CommandId::Cancel && ((!continuing && !matches!(id, CommandId::Play | CommandId::PlayPan)) || (!self.timeline.playing() && matches!(id, CommandId::Play | CommandId::PlayPan))) {
                if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Timeline(event))); return effects; }
            }
        }
        let stage = self.stage();
        effects.extend(self.timeline.update(event, &mut self.documents, &mut self.view, &mut self.session, &self.settings, stage.as_deref()));
        effects
    }
    /// A command the document cannot take yet waits its turn, silently, behind what is running. The queue is bounded: past it
    /// the oldest waiting command gives way (a person does not queue a hundred commands behind one save).
    pub(crate) fn defer(&mut self, command: Command) -> Vec<Effect> {
        const WAITING: usize = 32;
        let identity = self.active_identity();
        if let Some(last) = self.deferred.back_mut().filter(|(_, waiting)| supersedes(waiting, &command)) {
            *last = (identity, command);
            return Vec::new();
        }
        if self.deferred.len() >= WAITING { self.deferred.pop_front(); }
        self.deferred.push_back((identity, command));
        Vec::new()
    }
    fn document_bound(command: &Command) -> bool {
        !matches!(command, Command::Activate(_) | Command::Shell(_)) && !matches!(command, Command::Run(id) if matches!(id.info().owner, Owner::Files | Owner::Shell | Owner::Dock | Owner::Focus | Owner::Menu))
    }
    /// Commands are waiting their turn behind document work.
    pub fn waiting(&self) -> usize { self.deferred.len() }
    fn settings_event(&mut self, event: crate::settings::Event) -> Vec<Effect> {
        use crate::settings::{Event, SettingId};
        let mut effects = Vec::new();
        match event {
            Event::Set { id, value, now } => {
                if self.settings.value(id) == value { return effects; }
                if id == SettingId::TimelineMode && !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Settings(Event::Set { id, value, now }))); return effects; }
                match self.settings.set(id, value) {
                    Ok(change) => {
                        if id == SettingId::TimelineMode {
                            if self.timeline.mode_changed(&mut self.documents, &mut self.view, &mut self.session, &self.settings).is_err() {
                                effects.extend(self.settings_event(Event::Revert { change, now })); return effects;
                            }
                        }
                        if let Some(store) = &mut self.settings_store { store.changed(&change, now); }
                        effects.push(Effect::SettingsChanged(change));
                    }
                    Err(_) => effects.push(warn(Msg::new("native.settings.readOnly"))),
                }
            }
            Event::Revert { change, now } => {
                if change.id == SettingId::TimelineMode && !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Settings(Event::Revert { change, now }))); return effects; }
                if let Ok(reverted) = self.settings.revert(&change) {
                    if reverted.id == SettingId::TimelineMode { let _ = self.timeline.mode_changed(&mut self.documents, &mut self.view, &mut self.session, &self.settings); }
                    if let Some(store) = &mut self.settings_store { store.changed(&reverted, now); }
                    effects.push(Effect::SettingsChanged(reverted));
                }
            }
            Event::Flush { now } => { if let Some(store) = &mut self.settings_store { store.flush(now); } effects.extend(self.settings_event(Event::Wake { now })); }
            Event::Finish { now } => { if let Some(store) = &mut self.settings_store { store.finish(now); } effects.extend(self.settings_event(Event::Wake { now })); }
            Event::Abandon => { self.settings_store = None; }
            Event::Wake { now } => {
                if let Some(answer) = self.settings_store.as_mut().and_then(|store| store.poll(now)) {
                    use crate::settings::persistence::Completion;
                    match answer {
                        Completion::Loaded(Ok(loaded)) => {
                            let changed = self.settings.loaded(loaded.envelope);
                            if self.settings.read_only() { effects.push(warn(Msg::new("native.settings.readOnly"))); }
                            self.settings_mode_pending |= changed.iter().any(|c| c.id == SettingId::TimelineMode);
                            effects.extend(changed.into_iter().map(Effect::SettingsChanged));
                        }
                        Completion::Loaded(Err(_)) | Completion::Saved(Err(_)) => {
                            let read_only = self.settings_store.as_ref().is_some_and(|s| s.read_only());
                            if read_only { self.settings.refuse_writes(); }
                            effects.push(Effect::Notice(Notice { message: Msg::new(if read_only { "native.settings.readOnly" } else { "native.settings.saveFailed" }), severity: Severity::Error }));
                        }
                        Completion::Saved(Ok(())) => {}
                    }
                }
            }
        }
        if !self.input_fenced() && self.settings_mode_pending && self.finish_panels(&mut effects)
            && self.timeline.mode_changed(&mut self.documents, &mut self.view, &mut self.session, &self.settings).is_ok() { self.settings_mode_pending = false; }
        if !self.input_fenced() && effects.iter().any(|e| matches!(e, Effect::SettingsChanged(c) if c.effects.contains(&crate::settings::Effect::PlaybackQuality))) {
            let stage = self.stage(); self.timeline.quality_changed(self.settings.animation().playback_quality, stage.as_deref());
        }
        effects
    }

    /// The docked window: the arrangement, the solution for the window and the gesture in progress.
    pub fn dock(&self) -> &crate::dock::Dock {
        &self.dock
    }

    /// The dock, for the host that starts it (the window's size, the stored arrangements) and runs its writes.
    pub fn dock_mut(&mut self) -> &mut crate::dock::Dock {
        &mut self.dock
    }

    /// What the dock asked of the host, as the core's effects: a refusal is a message over the stage, a focus request
    /// the target of the panel's tab strip (or of its body where it has none).
    pub fn dock_effects(&mut self, asked: Vec<crate::dock::Effect>) -> Vec<Effect> {
        use crate::dock::Effect as Asked;
        self.focus.set_regions(self.dock.regions());
        let mut effects = Vec::new();
        for ask in asked {
            match ask {
                Asked::Message(msg) => {
                    let text = self.presentation.text(&msg);
                    let mut message = crate::overlay::messages::Message::new(self.overlays.fresh_id(), format!("dock:{}", msg.key), crate::overlay::messages::Tone::Warning, false, Vec::new());
                    message.text = text;
                    let now = self.overlays.now();
                    effects.extend(self.overlay_event(crate::overlay::host::Event::ShowMessage(message), now));
                }
                Asked::Focus(panel) => {
                    effects.extend(self.dock.focus_target(&panel).map(Effect::FocusTarget));
                }
            }
        }
        effects
    }

    /// Navigation stays with the stage; unconsumed presses go to the tools owner.
    pub(crate) fn stage_event(&mut self, event: crate::stage::Event) -> Vec<Effect> {
        use crate::stage::{Event as StageEvent, input::PointerPhase};
        let supersedes = match &event {
            StageEvent::Pointer(pointer) => matches!(pointer.phase, PointerPhase::Down),
            StageEvent::Wheel(_) | StageEvent::Pan(_) | StageEvent::Zoom { .. } | StageEvent::FitCanvas | StageEvent::PanTool(_) => true,
            _ => false,
        };
        if supersedes && let Some(tools) = &mut self.tools { tools.cancel(); }
        if matches!(event, crate::stage::Event::Blur) {
            // The waiting presses go (their release may be among them): the gesture they began ends here, Animate's and
            // Build's alike, as a cancelled drag.
            self.waiting_pointers.clear();
            let stage = self.stage();
            if let (Some(tools), Some(stage)) = (&mut self.tools, stage) { tools.abort(&mut self.documents, &stage, &mut self.session); }
            let mut effects = Vec::new();
            if self.builder.dragging() {
                let mut outcome = crate::builder::Outcome::default();
                self.builder.abort(&mut self.documents, &mut self.session, &mut outcome);
                self.build_outcome(Ok(outcome), &mut effects);
            }
            effects.extend(self.dispatch(Command::Blur));
            if let Some(stage) = self.stage() { drop(stage.event(event)); }
            return effects;
        }
        if let crate::stage::Event::Tool(tool) = event && let Some(tools) = &mut self.tools {
            if tools.dragging() { return Vec::new(); }
            tools.set_tool(tool);
        }
        // Build has a menu of its own: what applies to the joint, part or fill under the press (`crate::actions`).
        if let crate::stage::Event::ContextMenu { point, window } = event && self.builder.active() && !self.builder.testing() {
            return self.build_menu(point, window);
        }
        // Animate's canvas menu and its double click into a movieclip are not Build's or a paint tool's (a paint tool takes no
        // right press): there they do nothing.
        if matches!(event, crate::stage::Event::ContextMenu { .. } | crate::stage::Event::DoubleClick { .. }) && (self.builder.active() || self.painting()) {
            return Vec::new();
        }
        // A right press: the pick selects what is under it, then the menu opens (`wake`, when the pick answered).
        if let crate::stage::Event::ContextMenu { point, window } = event {
            let stage = self.stage();
            let mut effects = Vec::new();
            if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Stage(event))); return effects; }
            if let (Some(tools), Some(stage)) = (&mut self.tools, stage) && let Err(message) = tools.context_menu(point, window, &mut self.documents, &stage, &self.view) { effects.push(warn(message)); }
            return effects;
        }
        // A double click: a movieclip under it is entered once its pick answers (`wake`).
        if let crate::stage::Event::DoubleClick { point } = event {
            let stage = self.stage();
            let mut effects = Vec::new();
            if let (Some(tools), Some(stage)) = (&mut self.tools, stage) && let Err(message) = tools.double_click(point, &mut self.documents, &stage, &self.view) { effects.push(warn(message)); }
            return effects;
        }
        // The rail's +: the Add menu opens beside it (today's `showAddMenu`, placed right-start).
        if let crate::stage::Event::AddMenu { at: [x, y, width, height] } = event {
            if let Some(open) = self.overlays.menu_of(crate::stage::ids::RAIL_ADD) { return self.overlay_event(crate::overlay::host::Event::CloseOverlay(open), self.now); }
            let entries = crate::menus::add(&self.menu_facts(), &self.presentation);
            let anchor = crate::overlay::menu::Anchor::Submenu(crate::overlay::placement::Rect { x, y, width, height });
            return self.overlay_event(crate::overlay::host::Event::OpenMenu { entries, anchor, invoker: Some(crate::stage::ids::RAIL_ADD), keyboard: false }, self.now);
        }
        // The Tweener's tick: its types, as a select whose choice is the Tweener's type (`overlay_event`).
        if let crate::stage::Event::TweenMenu { at: [x, y, width, height] } = event {
            let current = self.tools.as_ref().map_or(crate::tools::TweenType::Breakdown, crate::tools::Tools::tween);
            let options = crate::tools::TweenType::ALL.iter().map(|tween| (self.presentation.text(&Msg::new(tween.label())), false)).collect();
            let chosen = crate::tools::TweenType::ALL.iter().position(|tween| *tween == current);
            let anchor = crate::overlay::placement::Rect { x, y, width, height };
            return self.overlay_event(crate::overlay::host::Event::Select { invoker: crate::stage::ids::RAIL_TWEENER, anchor, options, chosen, keyboard: false, press: self.now }, self.now);
        }
        // The header's Joints, Paths and Grid are settings (saved); the stage follows them in `refresh`.
        if let crate::stage::Event::Switch(switch @ (crate::stage::Switch::Joints | crate::stage::Switch::Paths | crate::stage::Switch::Grid), on) = event {
            use crate::settings::SettingId as S;
            let id = match switch { crate::stage::Switch::Joints => S::ShowHandles, crate::stage::Switch::Paths => S::MotionPaths, _ => S::CanvasGrid };
            let now = self.now;
            return self.settings_event(crate::settings::Event::Set { id, value: styk_doc::Value::Bool(on), now });
        }
        if let crate::stage::Event::Space(held) = event {
            return if held { self.key_pressed(crate::text_entry::Chord::new("Space", false, false, false), false, false) } else { self.key_released("Space", false) };
        }
        if let crate::stage::Event::Frame(tick) = event {
            return self.timeline_event(crate::timeline::Event::Action { id: CommandId::TimelineSeek, payload: crate::timeline::Payload::Number(tick), now: self.now });
        }
        let progress = matches!(event, crate::stage::Event::Progress | crate::stage::Event::Tick);
        let mut effects = Vec::new();
        // Draw with a painting tool: presses on the canvas are strokes. The platform's queue carries pen, touch and mouse
        // samples when a source is attached; without one the stage's own pointer is the mouse.
        let painting = self.painting();
        if matches!(event, crate::stage::Event::Progress) {
            let queued = self.draw.take_queued(painting);
            if !queued.is_empty() { effects.extend(self.draw_feed(&queued)); }
            effects.extend(self.draw_poll());
        }
        if painting && let crate::stage::Event::Pointer(pointer) = &event
            && pointer.button == crate::stage::input::Button::Left && self.space_origin.is_none() {
            if !self.draw.has_queue() && let Some(viewport) = self.stage().and_then(|stage| stage.viewport()) {
                let sample = self.draw.pointer_sample(pointer, &viewport);
                effects.extend(self.draw_feed(&[sample]));
            }
            return effects;
        }
        if let Some(stage) = self.stage() && let Ok(outcome) = stage.event(event) {
            for routed in outcome.routed {
                let pointer = match routed {
                    crate::stage::input::InputResult::Route(pointer) => pointer,
                    crate::stage::input::InputResult::Cancel(pointer) => {
                        // A pointer the platform cancelled (a palm, a gesture the system took, a second finger): the
                        // edit its press began is undone, Build's and the tools' alike.
                        if self.builder.dragging() {
                            let mut outcome = crate::builder::Outcome::default();
                            self.builder.abort(&mut self.documents, &mut self.session, &mut outcome);
                            self.build_outcome(Ok(outcome), &mut effects);
                        }
                        if let Some(tools) = &mut self.tools { tools.cancel_gesture(pointer, &mut self.documents, &stage, &mut self.session); }
                        // An effect handle's drag ends as every other drag does.
                        if let Some(id) = self.vfx_drag.filter(|id| pointer.is_none_or(|lost| lost == *id)) {
                            let lost = crate::stage::input::Pointer { id, phase: crate::stage::input::PointerPhase::Cancel, point: [0.0; 2], button: crate::stage::input::Button::Left,
                                modifiers: styk_services::input::Modifiers::NONE, kind: crate::stage::input::PointerKind::Mouse, time: 0 };
                            self.vfx_gizmo_pointer(lost, &mut effects);
                        }
                        continue;
                    }
                    _ => continue,
                };
                // The colour picker's eyedropper is armed: the stage's presses are its own, and a primary press samples the
                // frame on show there.
                if self.color_picker.eyedropper_armed() {
                    if pointer.phase == crate::stage::input::PointerPhase::Down {
                        let at = stage.stage_to_document(pointer.point).unwrap_or([-1.0, -1.0]);
                        if let Some(Some(asked)) = self.color_picker.stage_press(at[0], at[1], pointer.button == crate::stage::input::Button::Left) {
                            let source = self.documents.active().and_then(|document| Some((document.records().ok()?.clone(), document.project_name().to_string(), document.view().ok()?.tick)));
                            if let (Some((tree, name, tick)), Some(runtime)) = (source, &self.runtime) {
                                let receiver = crate::inspector::monitor::sample(tree, name, tick.max(0.0) as u32, [asked.x, asked.y], runtime.progress.wake());
                                self.eyedrop = Some((asked.request, receiver));
                            }
                        }
                    }
                    continue;
                }
                // A press on a VFX handle drags it (the VFX panel's gesture), and what follows the press goes there too.
                // Build's construction tools come first: there no VFX handle takes their presses.
                if !self.builds(pointer) && self.vfx_gizmo_pointer(pointer, &mut effects) { continue; }
                // A press the document cannot take yet (the timeline still telling it the playhead, an edit on its
                // worker) waits its turn silently, and what follows it waits behind it, in order (Build's and Animate's
                // alike, `route_pointer`).
                if !self.waiting_pointers.is_empty() || !self.route_pointer(pointer, &stage, &mut effects) {
                    self.wait_pointer(pointer);
                }
            }
        }
        if progress { effects.extend(self.timeline_event(crate::timeline::Event::Wake { now: self.now })); }
        effects
    }

    /// A view's event of the Draw workspace: a tool, a slider, a colour, a preset.
    fn draw_event(&mut self, event: crate::drawing::studio::Event) -> Vec<Effect> {
        if let crate::drawing::studio::Event::Pixels { token, action } = event {
            if self.dock.workspace() != crate::layout::Workspace::Draw { return Vec::new(); }
            let Some(stage) = self.draw_stage() else { return Vec::new() };
            return match self.draw.select_action(token, action, &stage, &self.documents) {
                Ok(()) => vec![Effect::RequestFrame],
                Err(error) => vec![warn(error)],
            };
        }
        if event == crate::drawing::studio::Event::NewLayer {
            let mut effects = Vec::new();
            if !self.finish_panels(&mut effects) || self.draw.busy() { effects.extend(self.defer(Command::Draw(event))); return effects; }
            let Some(id) = self.documents.active().map(|d| d.id()) else { return effects };
            match crate::answers::call(&mut self.documents, id, "createDrawingLayer", &[styk_doc::Value::Null], &mut self.session) {
                Ok(layer) => {
                    if let Some(layer) = layer.get("id").and_then(styk_doc::Value::as_str) {
                        let _ = crate::answers::call(&mut self.documents, id, "setActiveLayer", &[styk_doc::Value::str(layer)], &mut self.session);
                    }
                    effects.push(Effect::RequestFrame);
                }
                Err(message) => effects.push(warn(message)),
            }
            return effects;
        }
        let tool = matches!(event, crate::drawing::studio::Event::Tool(_) | crate::drawing::studio::Event::Select(_) | crate::drawing::studio::Event::Shape(_));
        if tool { self.draw.finish(); }
        let pan = matches!(event, crate::drawing::studio::Event::Tool(crate::drawing::studio::Tool::Pan));
        self.draw.studio_mut().handle(event, self.now);
        if tool && !matches!(self.draw.studio().tool(), crate::drawing::studio::Tool::Select | crate::drawing::studio::Tool::Transform) {
            self.draw.deselect();
        }
        if tool && let Some(stage) = self.stage() { drop(stage.event(crate::stage::Event::PanTool(pan))); }
        Vec::new()
    }

    /// What a press of the Draw workspace needs of the stage now.
    fn draw_stage(&self) -> Option<crate::drawing::Stage> {
        let stage = self.stage()?;
        let (viewport, view, canvas) = (stage.viewport()?, stage.view()?, stage.canvas()?);
        let model = self.timeline.model();
        let paintable = |layer: &crate::timeline::Layer| layer.drawing && !layer.hidden && !layer.locked;
        let layer = model.layers.iter().find(|layer| layer.id == model.active_layer).map(|layer| (layer.id.clone(), paintable(layer)))
            .or_else(|| (!model.active_layer.is_empty()).then(|| (model.active_layer.clone(), false)));
        let fallback = model.layers.iter().find(|layer| paintable(layer)).map(|layer| (layer.id.clone(), self.presentation.label(&layer.name)));
        let tick = self.documents.active().and_then(|document| document.view().ok().map(|view| view.tick)).unwrap_or(model.tick);
        Some(crate::drawing::Stage { viewport, view, canvas, space_held: self.space_origin.is_some(), playing: self.timeline.playing(), tick, layer, fallback })
    }

    /// Feeds input samples to the stroke in progress (a press resolves its cel then).
    pub fn draw_feed(&mut self, events: &[styk_services::input::InputEvent]) -> Vec<Effect> {
        let Some(stage) = self.draw_stage() else { return Vec::new() };
        let outcome = self.draw.feed(events, &stage, &mut self.documents, &mut self.session);
        let mut effects: Vec<Effect> = outcome.notices.into_iter().map(warn).collect();
        if outcome.committed { effects.push(Effect::RequestFrame); }
        effects
    }

    /// The drawing worker's answers: a finished stroke goes into the document.
    fn draw_poll(&mut self) -> Vec<Effect> {
        let shown = self.stage().and_then(|stage| stage.shown_revision());
        let outcome = self.draw.poll(&mut self.documents, &mut self.session, shown);
        let mut effects: Vec<Effect> = outcome.notices.into_iter().map(warn).collect();
        if outcome.committed { effects.push(Effect::RequestFrame); }
        effects
    }

    /// Whether a pointer event of the stage is Build's: its construction tools answer their own presses, and a drag of
    /// theirs keeps what follows its press.
    fn builds(&self, pointer: crate::stage::input::Pointer) -> bool {
        self.builder.takes_pointer() || self.builder.testing() || (self.builder.dragging() && pointer.phase != crate::stage::input::PointerPhase::Down)
    }

    /// One pointer event of the stage, to its owner: Build's construction tools, else Animate's tools (a VFX handle's
    /// gesture was taken before). False, and nothing done, when the document cannot take it yet: the caller makes it
    /// wait ([`Core::wait_pointer`]), live or from the queue, so Animate's and Build's presses keep one order.
    fn route_pointer(&mut self, pointer: crate::stage::input::Pointer, stage: &Surface, effects: &mut Vec<Effect>) -> bool {
        use crate::stage::input::PointerPhase;
        if self.builds(pointer) {
            // Build's calls go to the session at once: any of its events waits while the document is on its worker.
            let busy = self.documents.active().is_some_and(|document| document.view().is_err());
            if busy || (pointer.phase == PointerPhase::Down && !self.finish_panels(effects)) { return false; }
            self.build_pointer(pointer, stage, effects);
            return true;
        }
        if pointer.phase == PointerPhase::Down && !self.finish_panels(effects) { return false; }
        if let Some(tools) = &mut self.tools && let Err(message) = tools.pointer(pointer, &mut self.documents, stage, &self.view, &mut self.session) { effects.push(warn(message)); }
        true
    }

    /// A press, move or release for Build: in document units, with the bound instance's joints as the picture on show
    /// draws them. The document is free ([`Core::route_pointer`] made it wait otherwise).
    fn build_pointer(&mut self, pointer: crate::stage::input::Pointer, stage: &Surface, effects: &mut Vec<Effect>) {
        use crate::stage::input::PointerPhase;
        let (Some(view), Some(canvas)) = (stage.view(), stage.canvas()) else { return };
        let to_document = |p: [f64; 2]| view.stage_to_document(p, canvas, None);
        let uid = self.builder.bound_uid();
        let joints = stage.marks().into_iter().filter(|mark| Some(mark.uid) == uid)
            .map(|mark| crate::builder::Joint { joint: mark.joint, at: to_document([f64::from(mark.at[0]), f64::from(mark.at[1])]) }).collect();
        let shown = crate::builder::Shown { uid, joints, zoom: view.zoom, reach: pointer.kind.reach() };
        let phase = match pointer.phase {
            PointerPhase::Down => crate::builder::Phase::Down,
            PointerPhase::Move => crate::builder::Phase::Move,
            PointerPhase::Up => crate::builder::Phase::Up,
            PointerPhase::Cancel => crate::builder::Phase::Cancel,
        };
        // A right press (the dock's Bend under a finger) bends with Edit joints; the other buttons do nothing in Build.
        if pointer.phase == PointerPhase::Down && pointer.button == crate::stage::input::Button::Right && !self.builder.testing() {
            let result = self.builder.press_bend(to_document(pointer.point), &shown, &mut self.documents, &mut self.session);
            self.build_outcome(result, effects);
            return;
        }
        if pointer.phase == PointerPhase::Down && pointer.button != crate::stage::input::Button::Left { return; }
        // The Test rig poses its copy: 14 stage points reach a joint (a finger's reach when that is wider), Ctrl stretches.
        if self.builder.testing() {
            let radius = 14.0_f64.max(pointer.kind.reach()) / if view.zoom > 0.0 { view.zoom } else { 1.0 };
            let stretch = pointer.modifiers.contains(styk_services::input::Modifiers::CTRL) || pointer.modifiers.contains(styk_services::input::Modifiers::META);
            let result = self.builder.test_pointer(phase, to_document(pointer.point), radius, stretch);
            self.build_outcome(result, effects);
            return;
        }
        let result = self.builder.pointer(phase, to_document(pointer.point), pointer.modifiers, &shown, &mut self.documents, &mut self.session);
        self.build_outcome(result, effects);
    }

    /// A long press (or a right press) in Build: the joint, part or fill under it is selected and what applies to it becomes
    /// the stage's actions ([`Core::stage_actions`]), Build's lists (`crate::actions`). Answered on the turn of the press from
    /// the bound instance's handles on show, as Build's presses are.
    fn build_menu(&mut self, point: [f64; 2], window: [f64; 2]) -> Vec<Effect> {
        let mut effects = Vec::new();
        if !self.finish_panels(&mut effects) || self.documents.active().is_some_and(|document| document.view().is_err()) {
            effects.extend(self.defer(Command::Stage(crate::stage::Event::ContextMenu { point, window })));
            return effects;
        }
        let Some(stage) = self.stage() else { return effects };
        let (Some(view), Some(canvas)) = (stage.view(), stage.canvas()) else { return effects };
        let uid = self.builder.bound_uid();
        let joints = stage.marks().into_iter().filter(|mark| Some(mark.uid) == uid)
            .map(|mark| crate::builder::Joint { joint: mark.joint, at: view.stage_to_document([f64::from(mark.at[0]), f64::from(mark.at[1])], canvas, None) }).collect();
        let shown = crate::builder::Shown { uid, joints, zoom: view.zoom, reach: crate::stage::input::PointerKind::Finger.reach() };
        let at = view.stage_to_document(point, canvas, None);
        match self.builder.menu_target(at, &shown, &mut self.documents, &mut self.session) {
            Ok(pressed) => {
                let actions = self.actions_for(pressed);
                self.touch.actions = Some(crate::actions::Actions { at: window, pressed, actions });
            }
            Err(message) => effects.push(warn(message)),
        }
        effects.push(Effect::RequestFrame);
        effects
    }

    /// Build's aids as Settings holds them (`builderSmartSnapping`, `builderShowStaticHandles`, `builderHighlightSegment`,
    /// `useBuilderCanvasColor` and `builderCanvasColor`).
    fn build_saved(&self) -> crate::builder::Saved {
        use crate::settings::SettingId as S;
        let on = |id: S| self.settings.value(id).as_bool().unwrap_or(false);
        let color = self.settings.value(S::BuilderCanvasColor).as_str().and_then(|hex| {
            let hex = hex.strip_prefix('#').filter(|hex| hex.len() == 6)?;
            let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
            Some([byte(0)?, byte(2)?, byte(4)?])
        });
        crate::builder::Saved { snap: on(S::BuilderSmartSnapping), static_handles: on(S::BuilderShowStaticHandles), highlight: on(S::BuilderHighlightSegment), construction: on(S::UseBuilderCanvasColor), color }
    }

    /// The setting a Build aid is saved as: switching the aid switches the setting, and the aid follows it.
    fn build_setting(id: CommandId) -> Option<crate::settings::SettingId> {
        use crate::settings::SettingId as S;
        Some(match id {
            CommandId::ToggleBuilderSnap => S::BuilderSmartSnapping,
            CommandId::BuilderStaticHandles => S::BuilderShowStaticHandles,
            CommandId::BuilderHighlight => S::BuilderHighlightSegment,
            CommandId::BuilderCanvasColor => S::UseBuilderCanvasColor,
            _ => return None,
        })
    }

    /// Switches a Build aid's setting (the aid follows on the next refresh).
    fn build_toggle_setting(&mut self, setting: crate::settings::SettingId) -> Vec<Effect> {
        let value = crate::engine::Value::Bool(!self.settings.value(setting).as_bool().unwrap_or(false));
        let now = self.now;
        let mut effects = self.settings_event(crate::settings::Event::Set { id: setting, value, now });
        self.builder.set_saved(self.build_saved());
        effects.push(Effect::RequestFrame);
        effects
    }

    /// A rig command (`rig-*`, the rig route's): Build's, while Build is active.
    pub(crate) fn build_rig(&mut self, id: CommandId) -> Option<Vec<Effect>> {
        let mut effects = Vec::new();
        if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Run(id))); return Some(effects); }
        // Outside Build: Test rig opens on the selected figure (the figure's ⋯ menu today); the other rig commands open Build on
        // it first, as Edit in Build does, then act there.
        if !self.builder.active() && id != CommandId::RigTest {
            effects.extend(self.build_event(crate::builder::Event::Enter));
            if !self.builder.active() { return Some(effects); }
        }
        let result = self.builder.rig_command(id, &mut self.documents, &mut self.session);
        self.build_outcome(result, &mut effects);
        Some(effects)
    }

    /// Frames an extent of the document (its low and high corners) on the stage: the Test rig's Fit.
    fn build_frame(&mut self, low: [f64; 2], high: [f64; 2]) -> Vec<Effect> {
        let Some(stage) = self.stage() else { return Vec::new() };
        let (Some(view), Some(viewport), Some(canvas)) = (stage.view(), stage.viewport(), stage.canvas()) else { return Vec::new() };
        let a = view.document_to_stage(low, canvas, None);
        let b = view.document_to_stage(high, canvas, None);
        let size = [(b[0] - a[0]).abs().max(120.0 * view.zoom), (b[1] - a[1]).abs().max(120.0 * view.zoom)];
        let factor = ((viewport.size[0] / size[0]).min(viewport.size[1] / size[1]).min(2.0 / view.zoom)).clamp(crate::stage::MIN_ZOOM / view.zoom, crate::stage::MAX_ZOOM / view.zoom);
        let centre = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let mut effects = self.stage_event(crate::stage::Event::Zoom { factor, at: centre });
        effects.extend(self.stage_event(crate::stage::Event::Pan([viewport.size[0] / 2.0 - centre[0], viewport.size[1] / 2.0 - centre[1]])));
        effects.push(Effect::RequestFrame);
        effects
    }

    /// The bound figure's handles on show, in stage points, by joint (-1: its origin).
    fn build_marks(&self, stage: &Surface) -> Vec<(i32, [f64; 2])> {
        let uid = self.builder.bound_uid();
        stage.marks().into_iter().filter(|mark| Some(mark.uid) == uid).map(|mark| (mark.joint, [f64::from(mark.at[0]), f64::from(mark.at[1])])).collect()
    }

    /// Highlight part (F12): the guides over the selected part, or its whole branch while the branch scope is on, in
    /// stage points (`drawBuilderHighlight`). Empty when the aid is off or nothing is selected.
    pub fn build_highlight(&self) -> Vec<[[f64; 2]; 2]> {
        if !self.builder.active() || !self.builder.aids().highlight { return Vec::new(); }
        let Some(stage) = self.stage() else { return Vec::new() };
        let joint = self.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.joint)).unwrap_or(-1);
        let marks = self.build_marks(&stage);
        let at = |joint: i32| marks.iter().find(|(j, _)| *j == joint).map(|(_, p)| *p);
        self.builder.highlight(joint).into_iter().filter_map(|(child, parent)| Some([at(parent)?, at(child)?])).collect()
    }

    /// What Build draws over the stage now, in stage points (`crate::builder::Overlay`): empty outside Build or with no stage.
    pub fn build_overlay(&self) -> crate::builder::Overlay {
        let mut overlay = crate::builder::Overlay::default();
        let Some(stage) = self.stage() else { return overlay };
        let (Some(view), Some(canvas)) = (stage.view(), stage.canvas()) else { return overlay };
        let to_stage = |p: [f64; 2]| view.document_to_stage(p, canvas, None);
        let model = self.builder.model();
        // Test rig's handles show in Build and out of it.
        if let Some(test) = &model.test {
            overlay.test = test.handles.iter().map(|handle| (to_stage(handle.at), handle.selected)).collect();
        }
        if !self.builder.active() { return overlay; }
        let preview = &model.preview;
        overlay.path = preview.path.iter().copied().map(to_stage).collect();
        overlay.closed = preview.closed;
        overlay.band = preview.band.map(|(a, b)| [to_stage(a), to_stage(b)]);
        overlay.circle = preview.circle.map(|(centre, radius)| (to_stage(centre), radius * view.zoom));
        overlay.markers = preview.markers.iter().copied().map(to_stage).collect();
        overlay.stroke = preview.stroke.map(|stroke| (stroke.color, stroke.width * view.zoom));
        overlay.snapped = preview.snapped.and_then(|snapped| snapped.kind.map(|kind| (to_stage(snapped.at), kind.words())));
        overlay.highlight = self.build_highlight();
        let marks = self.build_marks(&stage);
        let at = |joint: i32| marks.iter().find(|(j, _)| *j == joint).map(|(_, p)| *p);
        let guides = &model.guides;
        overlay.connector = guides.connector.and_then(|[a, h, b]| Some([at(a)?, at(h)?, at(b)?]));
        overlay.rings = guides.rings.iter().filter_map(|joint| at(*joint)).collect();
        overlay.driven = guides.driven.iter().filter_map(|[from, to]| Some([at(*from)?, at(*to)?])).collect();
        if model.selected_parts.len() > 1 {
            overlay.selected = model.selected_parts.iter().filter(|part| Some(**part) != model.selected).filter_map(|part| at(*part as i32)).collect();
        }
        overlay
    }

    /// Fit figure (Shift+2, Structure's Fit): the bound instance's handles fill the stage with a margin.
    fn build_fit(&mut self) -> Vec<Effect> {
        let Some(stage) = self.stage() else { return Vec::new() };
        let (Some(view), Some(viewport)) = (stage.view(), stage.viewport()) else { return Vec::new() };
        let marks = self.build_marks(&stage);
        if marks.is_empty() { return Vec::new(); }
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for (_, p) in &marks { for axis in 0..2 { low[axis] = low[axis].min(p[axis]); high[axis] = high[axis].max(p[axis]); } }
        // The handles are inside the drawing, not around it: half again as much room, and at least a third of the stage, so a
        // small figure or a single joint does not zoom in without limit.
        let size = [((high[0] - low[0]) * 1.5).max(viewport.size[0] / 3.0), ((high[1] - low[1]) * 1.5).max(viewport.size[1] / 3.0)];
        let factor = ((viewport.size[0] * 0.8 / size[0]).min(viewport.size[1] * 0.8 / size[1])).clamp(crate::stage::MIN_ZOOM / view.zoom, crate::stage::MAX_ZOOM / view.zoom);
        let centre = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
        let mut effects = self.stage_event(crate::stage::Event::Zoom { factor, at: centre });
        effects.extend(self.stage_event(crate::stage::Event::Pan([viewport.size[0] / 2.0 - centre[0], viewport.size[1] / 2.0 - centre[1]])));
        effects.push(Effect::RequestFrame);
        effects
    }

    /// A registry command Build answers: `None` when it is not Build's.
    fn build_run(&mut self, id: CommandId) -> Option<Vec<Effect>> {
        use crate::builder::{Event as B, Tool};
        // Escape closes Test rig, in Build or out of it.
        if id == CommandId::Cancel && self.builder.testing() { return Some(self.build_event(B::Test(crate::builder::rig_test::Event::Close))); }
        if !self.builder.active() {
            if id == CommandId::EditInBuildMode {
                return Some(vec![Effect::ShellReady(crate::shell::Event::Workspace(crate::shell::workspace::Workspace::Build))]);
            }
            return None;
        }
        let id = crate::builder::in_build(id);
        let tool = match id {
            CommandId::ToolSelect | CommandId::ToolPose => Some(Tool::Select),
            CommandId::ToolHand => Some(Tool::Hand),
            _ => None,
        };
        if let Some(tool) = tool { return Some(self.build_event(B::Tool(tool))); }
        if id == CommandId::ZoomSelection { return Some(self.build_fit()); }
        if let Some(setting) = Self::build_setting(id) { return Some(self.build_toggle_setting(setting)); }
        // Escape steps out of a draft, a rig pick or a placement before it reaches anything else.
        if id == CommandId::Cancel && (self.builder.drafting() || self.builder.waiting()) { return Some(self.build_event(B::Cancel)); }
        if !crate::builder::handles(id) { return None; }
        let mut effects = Vec::new();
        let edits = !matches!(id, CommandId::ToggleBuilderBranch | CommandId::ToggleBuilderSnap | CommandId::BuilderHighlight | CommandId::BuilderStaticHandles | CommandId::BuilderCanvasColor | CommandId::ToolLine | CommandId::ToolCircle | CommandId::ToolPolygon | CommandId::ToolRig);
        if edits && !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Run(id))); return Some(effects); }
        let result = self.builder.run(id, false, &mut self.documents, &mut self.session);
        self.build_outcome(result, &mut effects);
        Some(effects)
    }

    /// A Build event: entering and leaving, its tools, Structure's rows, the drafts.
    fn build_event(&mut self, event: crate::builder::Event) -> Vec<Effect> {
        use crate::builder::{Aid, Event as B};
        // The aids that are settings switch their setting (Structure's Snap, the header's switches).
        let saved = match event { B::Toggle(Aid::Snap) => Some(CommandId::ToggleBuilderSnap), B::Toggle(Aid::StaticHandles) => Some(CommandId::BuilderStaticHandles),
            B::Toggle(Aid::Highlight) => Some(CommandId::BuilderHighlight), B::Toggle(Aid::Construction) => Some(CommandId::BuilderCanvasColor), _ => None };
        if let Some(setting) = saved.and_then(Self::build_setting) { return self.build_toggle_setting(setting); }
        let mut effects = Vec::new();
        // What only shows something answers at once; an edit waits for the panels to finish theirs.
        let edits = !matches!(event, B::Tool(_) | B::RigMode(_) | B::Toggle(_) | B::Fold(_) | B::Cancel | B::Back | B::Answer(crate::builder::Exit::KeepEditing));
        if edits && !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Build(event))); return effects; }
        let result = self.builder.event(event, &mut self.documents, &mut self.session);
        self.build_outcome(result, &mut effects);
        effects
    }

    /// What a builder event asks of the stage and the window.
    fn build_outcome(&mut self, result: Result<crate::builder::Outcome, Msg>, effects: &mut Vec<Effect>) {
        use crate::builder::Picture;
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(message) => { effects.push(warn(message)); return; }
        };
        if let Some(stage) = self.stage() {
            match outcome.picture {
                Picture::Session => {
                    if let Some(document) = self.documents.active().map(|document| document.id()) && let Some(shown) = self.documents.shown_scene(document) {
                        let serial = self.builder.next_serial();
                        stage.set_shown(Some(crate::engine::Shown { serial, prepared: shown.prepared.clone(), frame: shown.frame.clone(), scene: shown.scene.clone() }));
                    }
                }
                Picture::Release => stage.release_translations(),
                Picture::Drop => stage.set_shown(None),
                Picture::Test => {
                    if let Some(shown) = self.builder.test_shown() {
                        let serial = self.builder.next_serial();
                        stage.set_shown(Some(crate::engine::Shown { serial, prepared: shown.prepared.clone(), frame: shown.frame.clone(), scene: shown.scene.clone() }));
                    }
                }
                Picture::Keep => {}
            }
            if let Some(tool) = outcome.stage_tool {
                if let Some(tools) = &mut self.tools { tools.set_tool(tool); }
                drop(stage.event(crate::stage::Event::Tool(tool)));
            }
        }
        if let Some(message) = outcome.notice {
            effects.push(Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Info }));
        }
        if let Some((low, high)) = outcome.fit { effects.extend(self.build_frame(low, high)); }
        // A background command (Import as new figure's `importFigure`) runs on the document's worker.
        if let Some((method, args)) = outcome.call && let Some(document) = self.documents.active().map(|document| document.id()) {
            effects.extend(self.file_request(crate::documents::Request::Call { document, method, args, view: crate::engine::Value::Null }));
        }
        if outcome.edited || outcome.picture == Picture::Test { effects.push(Effect::RequestFrame); }
    }

    /// A press within reach of a VFX handle (today's 11 px, `vfx-gizmos.mjs`) begins the VFX panel's handle drag; its
    /// moves and its release follow. True when the pointer event was the VFX handle's.
    fn vfx_gizmo_pointer(&mut self, pointer: crate::stage::input::Pointer, effects: &mut Vec<Effect>) -> bool {
        use crate::stage::input::{Button, PointerPhase};
        use crate::vfx::gizmo::{Event as Gizmo, Point};
        let at = Point { x: pointer.point[0], y: pointer.point[1] };
        let event = match pointer.phase {
            PointerPhase::Down if pointer.button == Button::Left && self.tool() == crate::stage::Tool::Select => {
                let near = self.vfx.model().gizmos.iter()
                    .map(|handle| (handle, (handle.point.x - at.x).powi(2) + (handle.point.y - at.y).powi(2)))
                    .filter(|(_, distance)| *distance < crate::vfx::gizmo::HIT_DISTANCE_SQUARED.max(pointer.kind.reach().powi(2)))
                    .min_by(|a, b| a.1.total_cmp(&b.1)).map(|(handle, _)| (handle.row.clone(), handle.kind));
                let Some((row, kind)) = near else { return false };
                self.vfx_drag = Some(pointer.id);
                Gizmo::Begin { row, kind, point: at }
            }
            _ if self.vfx_drag != Some(pointer.id) => return false,
            PointerPhase::Move => Gizmo::Move(at),
            PointerPhase::Up => { self.vfx_drag = None; Gizmo::End { lock: None } }
            PointerPhase::Cancel => { self.vfx_drag = None; Gizmo::Cancel }
            PointerPhase::Down => return false,
        };
        effects.extend(self.vfx_event(crate::vfx::Event::Gizmo(event)));
        true
    }

    /// A press or move on the stage waits behind document work. A move replaces the move before it; the queue is bounded.
    fn wait_pointer(&mut self, pointer: crate::stage::input::Pointer) {
        use crate::stage::input::PointerPhase;
        if pointer.phase == PointerPhase::Move && let Some(last) = self.waiting_pointers.back_mut().filter(|last| last.phase == PointerPhase::Move && last.id == pointer.id) {
            *last = pointer;
            return;
        }
        if self.waiting_pointers.len() >= 64 { self.waiting_pointers.clear(); }
        self.waiting_pointers.push_back(pointer);
    }

    /// The presses that waited run in order once the document can take them, each to its owner then (Build's or
    /// Animate's, [`Core::route_pointer`]); one that still cannot waits again at the front, the rest behind it.
    fn run_waiting_pointers(&mut self, effects: &mut Vec<Effect>) {
        while let Some(pointer) = self.waiting_pointers.front().copied() {
            let Some(stage) = self.stage() else { self.waiting_pointers.clear(); return; };
            if !self.route_pointer(pointer, &stage, effects) { return; }
            self.waiting_pointers.pop_front();
        }
    }

    /// Presses waiting their turn on the stage.
    pub fn waiting_pointers(&self) -> usize { self.waiting_pointers.len() }

    /// What the stage draws over its picture besides the handles (the grid, the guides, the marquee being drawn), placed
    /// from the picture on show: a front end draws them in the picture's own pass. Nothing while playing.
    pub fn stage_overlay(&self) -> crate::stage::overlay::Overlay {
        use crate::settings::SettingId as S;
        use crate::stage::overlay;
        let Some(stage) = self.stage() else { return overlay::Overlay::default() };
        let (Some(artboard), Some(canvas), Some(viewport)) = (stage.artboard(), stage.canvas(), stage.viewport()) else { return overlay::Overlay::default() };
        if self.timeline.playing() { return overlay::Overlay::default(); }
        let number = |id, default: f64| self.settings.value(id).as_f64().unwrap_or(default);
        let on = |id| self.settings.value(id).as_bool().unwrap_or(false);
        let aids = overlay::Aids {
            grid: stage.switches().grid, spacing: number(S::CanvasGridSpacing, 40.0), opacity: number(S::CanvasGridOpacity, 0.18),
            vertical: on(S::CanvasGuideVertical), horizontal: on(S::CanvasGuideHorizontal), x: number(S::CanvasGuideX, 0.5), y: number(S::CanvasGuideY, 0.75),
        };
        let mut drawn = overlay::Overlay { under: overlay::aids(&aids, artboard, canvas, viewport.size), ..Default::default() };
        // The camera's outline, always in the editor (today's `drawCameraOutline`), under the handles.
        if let Some(corners) = stage.camera_corners() { drawn.under.extend(overlay::camera_outline(corners, viewport.size)); }
        // The VFX panel's handles for the effect it has open (the panel decides when there are some).
        let handles: Vec<_> = self.vfx.model().gizmos.iter().map(|handle| ([handle.origin.x, handle.origin.y], [handle.point.x, handle.point.y], handle.active)).collect();
        overlay::vfx(&handles, &mut drawn);
        drawn.over = self.tools.as_ref().and_then(crate::tools::Tools::marquee).map(overlay::marquee).unwrap_or_default();
        drawn
    }

    /// The figure type of the movieclip this figure on the frame on show is, if it is one (a read of what the session
    /// already holds: never an evaluation).
    pub(crate) fn movieclip_of(&self, uid: u32) -> Option<f64> {
        use styk_doc::Value;
        let doc = self.documents.active()?;
        let frame = doc.frame_records_ready()?;
        let object = frame.get("objects")?.as_arr()?.iter().find(|o| o.get("unique_id").and_then(Value::as_f64) == Some(f64::from(uid)))?.clone();
        let type_id = object.get("figure_type_id")?.as_f64()?;
        doc.figure_ready(type_id as u32)?.movieclip.is_some().then_some(type_id)
    }

    /// The movieclip the stage is inside, by name, while one is entered (the header's scope path "Scene › name").
    pub fn stage_scope(&self) -> Option<String> {
        self.documents.active().filter(|doc| doc.scope_depth() > 0).map(|doc| doc.name().to_string())
    }

    /// The stage's context menu at a window point, for the figure its pick selected (empty canvas when none).
    fn open_stage_menu(&mut self, [x, y]: [f64; 2], hit: Option<(u32, i32)>) -> Vec<Effect> {
        use styk_doc::Value;
        let target = match hit {
            None => crate::menus::CanvasTarget::Empty,
            Some((uid, joint)) => {
                let doc = self.documents.active();
                let count = doc.and_then(|d| d.view().ok().map(|v| v.selection.uids.len())).unwrap_or(1).max(1);
                let object = doc.and_then(|d| d.frame_records_ready()).and_then(|frame| {
                    frame.get("objects")?.as_arr()?.iter().find(|o| o.get("unique_id").and_then(Value::as_f64) == Some(f64::from(uid))).cloned()
                });
                let joined = object.as_ref().is_some_and(|o| o.get("join").is_some_and(Value::is_object));
                let name = object.as_ref().and_then(|o| o.get("figure_type_id")?.as_f64()).and_then(|id| doc?.figure_ready(id as u32)).map(|figure| figure.name.clone());
                crate::menus::CanvasTarget::Figures { name, count, joint: joint >= 0, joined }
            }
        };
        let entries = crate::menus::canvas(&target, &self.menu_facts(), &self.presentation);
        let event = crate::overlay::host::Event::OpenMenu { entries, anchor: crate::overlay::menu::Anchor::Point { x, y }, invoker: None, keyboard: false };
        self.overlay_event(event, self.now)
    }

    /// The registry's toggles that are a canvas setting (today's `editorSettings.commit` actions).
    fn stage_setting(id: CommandId) -> Option<crate::settings::SettingId> {
        use crate::settings::SettingId as S;
        Some(match id {
            CommandId::ToggleHandles => S::ShowHandles,
            CommandId::ToggleUnselectedHandles => S::ShowUnselectedHandles,
            CommandId::ToggleMotionPaths => S::MotionPaths,
            CommandId::ToggleGrid => S::CanvasGrid,
            CommandId::ToggleCamera => S::ShowCamera,
            CommandId::ToggleSelectionOrigins => S::MarqueeSelection,
            _ => return None,
        })
    }

    /// The stage follows the canvas settings: the header's switches, Rectangle selects; and a Fit selection measured.
    fn sync_stage_settings(&mut self) {
        use crate::settings::SettingId as S;
        use crate::stage::Switch;
        let on = |id| self.settings.value(id).as_bool().unwrap_or(false);
        let wanted = [(Switch::Joints, on(S::ShowHandles)), (Switch::Paths, on(S::MotionPaths)), (Switch::Grid, on(S::CanvasGrid))];
        let bounds = self.settings.value(S::MarqueeSelection).as_str() == Some("bounds");
        let unique = self.settings.value(S::AltDragDuplicate).as_str() == Some("unique");
        if let Some(tools) = &mut self.tools { tools.set_marquee_bounds(bounds); tools.set_unique_duplicates(unique); }
        let Some(stage) = self.stage() else { return; };
        // The joints follow Show unselected, Auto size and Handle radius; the wheel follows the zoom gesture and smooth zoom.
        let look = crate::stage::HandleLook {
            show_unselected: on(S::ShowUnselectedHandles),
            auto_size: on(S::AutoSizeHandles),
            size: self.settings.value(S::HandleSize).as_f64().map_or(5, |size| size.round().clamp(3.0, 10.0) as u16),
        };
        if stage.handle_look() != Some(look) { stage.set_handle_look(look); }
        let gestures = crate::stage::Gestures {
            scroll_zooms: self.settings.value(S::CanvasZoomGesture).as_str() == Some("scroll"),
            smooth: self.settings.value(S::SmoothZoom).as_str() != Some("off"),
            ..crate::stage::Gestures::default()
        };
        if stage.gestures() != Some(gestures) { stage.set_gestures(gestures); }
        // When the interface is not steering the playhead (no playback, scrub or seek on its way), the stage shows the
        // document's: an open, an undo or any edit that moved it is on show at once, not when the playhead next moves.
        if !self.timeline.steering() && let Some(tick) = self.documents.active().and_then(|doc| doc.view().ok()).map(|view| view.tick)
            && stage.tick().is_some_and(|shown| shown != tick) {
            drop(stage.event(crate::stage::Event::Frame(tick)));
        }
        // Onion skins around the frame on show: the timeline's Onion switch, its counts and its settings window.
        let onion = self.timeline.model().onion.clone();
        let onions = match stage.tick() {
            Some(tick) if onion.on && !self.timeline.playing() => {
                let keys: Vec<u32> = self.timeline.key_ticks().collect();
                // The Selected scope: every other figure of the frame on show is left out of the ghosts.
                let hidden: Vec<u32> = if onion.selected_only && let Some(doc) = self.documents.active() && let Ok(view) = doc.view() && !view.selection.uids.is_empty() {
                    doc.frame_records_ready().and_then(|frame| frame.get("objects")?.as_arr().map(|objects| objects.iter()
                        .filter_map(|object| object.get("unique_id")?.as_f64()).map(|uid| uid as u32)
                        .filter(|uid| !view.selection.uids.contains(uid)).collect())).unwrap_or_default()
                } else { Vec::new() };
                crate::stage::onion::plan_with(&keys, tick, self.timeline.model().total, &onion, &hidden)
            }
            _ => Vec::new(),
        };
        stage.set_onions(onions);
        let switches = stage.switches();
        for (switch, on) in wanted {
            if switches.get(switch) != on { drop(stage.event(crate::stage::Event::Switch(switch, on))); }
        }
        if let Some(fit) = self.tools.as_mut().and_then(crate::tools::Tools::take_fit) { drop(stage.event(crate::stage::Event::FitSelection(fit))); }
    }

    /// The registry's stage commands (the rail's tools, the zoom), as the stage events they are.
    /// The holds a stage drag reads.
    fn stage_hold(id: CommandId) -> Option<crate::tools::Hold> {
        match id {
            CommandId::HandleEditHold => Some(crate::tools::Hold::HandleEdit),
            CommandId::IsolateHold => Some(crate::tools::Hold::Isolate),
            CommandId::DepthHold => Some(crate::tools::Hold::Depth),
            _ => None,
        }
    }

    fn stage_command(id: CommandId, view: Option<crate::stage::View>, viewport: Option<crate::stage::Viewport>) -> Option<crate::stage::Event> {
        use crate::stage::{Event, Tool};
        let centre = viewport.map_or([0.0; 2], |viewport| [viewport.size[0] / 2.0, viewport.size[1] / 2.0]);
        let to = |percent: f64| view.map(|view| Event::Zoom { factor: percent / 100.0 / view.zoom, at: centre });
        match id {
            CommandId::ToolSelect | CommandId::ToolPose => Some(Event::Tool(Tool::Select)),
            CommandId::ToolHand => Some(Event::Tool(Tool::Hand)),
            CommandId::ZoomIn => Some(Event::Zoom { factor: crate::stage::ZOOM_STEP, at: centre }),
            CommandId::ZoomOut => Some(Event::Zoom { factor: 1.0 / crate::stage::ZOOM_STEP, at: centre }),
            CommandId::ZoomReset => Some(Event::FitCanvas),
            CommandId::Zoom25 => to(25.0),
            CommandId::Zoom50 => to(50.0),
            CommandId::Zoom100 => to(100.0),
            CommandId::Zoom200 => to(200.0),
            _ => None,
        }
    }

    /// Every panel finishes what it has open.
    pub(crate) fn finish_panels(&mut self, effects: &mut Vec<Effect>) -> bool {
        // Shell tab switches use this same barrier, including an A-B-A switch before a worker answers.
        if let Some(tools) = &mut self.tools { tools.cancel(); }
        let stage = self.stage();
        if let Err(message) = self.timeline.finish(&mut self.documents, &mut self.session, stage.as_deref()) {
            // The timeline still telling the document where the playhead is: every caller keeps its command and runs it
            // when the session is free, so the person is not told "Preparing" for it.
            if message != Msg::new("app.preparing") { effects.push(warn(message)); }
            return false;
        }
        let panels: [&mut dyn Lifecycle; 2] = [&mut self.inspector, &mut self.vfx];
        for panel in panels {
            panel.finish(&mut self.documents, &mut self.session, effects);
        }
        self.vfx.settled() && self.documents.active().is_none_or(|document| document.view().is_ok_and(|view| !view.editing))
    }

    /// Makes another tab active: every panel finishes first, then the documents switch, as today's tab switch does.
    fn activate(&mut self, id: DocumentId) -> Vec<Effect> {
        let mut effects = Vec::new();
        if !self.finish_panels(&mut effects) { effects.extend(self.defer(Command::Activate(id))); return effects; }
        match self.documents.activate(id) {
            Ok(_) => effects.push(Effect::RequestFrame),
            // The project in front is on its worker: the switch waits its turn instead of being refused.
            Err(crate::documents::DocumentsError::Busy) => effects.extend(self.defer(Command::Activate(id))),
            Err(error) => effects.push(warn(Msg::owned(error.message_key().to_owned()))),
        }
        effects
    }

    /// Opens the mark's StykAnimate menu under the mark button (the band's walk measured it) with the rows of the state now.
    /// Pressed while it is open, the mark closes it: a pointer press has closed it already, and the host ignores the click that
    /// follows that press.
    fn open_mark_menu(&mut self) -> Vec<Effect> {
        if let Some(open) = self.overlays.menu_of(crate::shell::ids::MARK) {
            return self.overlay_event(crate::overlay::host::Event::CloseOverlay(open), self.now);
        }
        let entries = crate::menus::mark(&self.menu_facts(), &self.presentation);
        let anchor = self.overlays.bound_of(crate::shell::ids::MARK).unwrap_or_default();
        let event = crate::overlay::host::Event::OpenMenu { entries, anchor: crate::overlay::menu::Anchor::Root(anchor), invoker: Some(crate::shell::ids::MARK), keyboard: self.focus.focus_visible() };
        self.overlay_event(event, self.now)
    }

    #[cfg(feature = "devtools")]
    fn dev_extension_dispatch(&mut self,event:crate::dev_extension::Event)->Vec<Effect>{
        let mut effects=Vec::new();
        if let crate::dev_extension::Event::Panel{panel,open}=&event{
            let asked=self.dock.developer_panel(*panel,*open,self.overlays.now());
            effects.extend(self.dock_effects(asked));
        }
        effects.extend(crate::dev_extension::route(event));effects
    }

    /// Routes a registry command: the first step of the routing table that answers it (`routes.rs`).
    fn run(&mut self, id: CommandId) -> Vec<Effect> { routes::run(self, id) }

    /// Shared resolver and field/IME gates for the registered dock/focus commands. Other features
    /// remain with their existing host; an unmodified/extra-modifier chord never starts a layout edit.
    pub fn dock_shortcut(&mut self, chord: &crate::text_entry::Chord, input: crate::shortcuts::Input) -> Option<Vec<Effect>> {
        #[cfg(feature="devtools")]
        let scopes = &[crate::shortcuts::Scope::Developer][..];
        #[cfg(not(feature="devtools"))]
        let scopes = &[][..];
        let activation = self.shortcuts.resolve(chord, scopes)?;
        let accepted = matches!(activation.command.info().owner, Owner::Dock | Owner::Focus);
        #[cfg(feature = "devtools")]
        let accepted = accepted || activation.command.info().owner == Owner::Developer;
        if !accepted { return None; }
        match self.shortcuts.press(&self.focus, chord, scopes, input, |_| true) {
            crate::shortcuts::Press::Run(activation) => Some(self.dispatch(Command::Run(activation.command))),
            crate::shortcuts::Press::Consumed => Some(Vec::new()),
            _ => None,
        }
    }
}

#[cfg(feature = "engine")]
impl Drop for Core {
    fn drop(&mut self) {
        if let Some(facts) = &mut self.facts { self.inspector.retire_final(facts); }
    }
}

#[cfg(test)]
mod merged_notice_tests {
    use super::*;
    #[test]
    fn commands_that_must_wait_are_queued_in_order_and_never_answered_with_a_refusal() {
        let mut core = Core::new(Documents::new());
        let refused = |effects: &[Effect]| effects.iter().any(|effect| matches!(effect, Effect::Notice(notice) if notice.message == Msg::new("errors.editorSessions.finishTheCurrentOperationFirst") || notice.message == Msg::new("app.preparing")));
        for command in [Command::Run(CommandId::Save), Command::Run(CommandId::Undo), Command::Activate(DocumentId::preview(3))] {
            let effects = core.defer(command);
            assert!(!refused(&effects), "{effects:?}");
        }
        assert_eq!(core.waiting(), 3);
        for _ in 0..40 { drop(core.defer(Command::Run(CommandId::Redo))); }
        assert_eq!(core.waiting(), 32, "the queue is bounded");
        let effects = core.dispatch(Command::Wake { now: 1 });
        assert!(!refused(&effects), "{effects:?}");
        assert_eq!(core.waiting(), 0, "with nothing running every waiting command had its turn");
    }
    #[test]
    fn stage_presses_that_must_wait_keep_their_order_and_a_move_replaces_the_move_before() {
        use crate::stage::input::{Button, Pointer, PointerPhase};
        let mut core = Core::new(Documents::new());
        let at = |phase, x: f64| Pointer { id: 0, phase, point: [x, 0.0], button: Button::Left, modifiers: styk_services::input::Modifiers::NONE, kind: crate::stage::input::PointerKind::Mouse, time: 0 };
        for pointer in [at(PointerPhase::Down, 1.0), at(PointerPhase::Move, 2.0), at(PointerPhase::Move, 3.0), at(PointerPhase::Up, 4.0)] { core.wait_pointer(pointer); }
        assert_eq!(core.waiting_pointers.iter().map(|p| (p.phase, p.point[0])).collect::<Vec<_>>(), [(PointerPhase::Down, 1.0), (PointerPhase::Move, 3.0), (PointerPhase::Up, 4.0)]);
        // With no project open nothing can take them: they are dropped quietly, never answered with a refusal.
        let mut effects = Vec::new();
        core.run_waiting_pointers(&mut effects);
        assert!(effects.is_empty(), "{effects:?}");
        assert_eq!(core.waiting_pointers(), 0);
    }
    #[test]
    fn session_quit_clearance_survives_an_unrelated_late_failure() {
        let mut core = Core::new(Documents::new());
        core.recovery.session_end(std::time::Duration::ZERO, std::time::Duration::from_secs(5));
        let effects = core.document_effect(&crate::documents::Effect::QuitReady);
        assert!(effects.contains(&Effect::QuitReady));
        assert!(core.session_end_requested());
        core.document_effect(&crate::documents::Effect::Recovery(crate::documents::recovery::Event::Failed(styk_services::recovery::RecoveryError::Missing)));
        assert!(core.session_end_requested(), "a late failure cannot turn OS quit into an unbounded preferences flush");
    }
    #[test]
    fn dock_and_recovery_notices_share_the_overlay_identity_owner() {
        let mut core = Core::new(Documents::new());
        core.show_notice(Notice { message: Msg::new("native.operationFailed"), severity: Severity::Error });
        let first = core.overlays().messages().current().unwrap().id;
        core.dispatch(Command::Dock(crate::dock::Event::Close(crate::layout::PanelId::new("stage"))));
        core.dispatch(Command::Overlay { event: crate::overlay::host::Event::MessageDismiss(first), now: 0 });
        let next = core.overlays().messages().current().expect("the queued dock refusal");
        assert_ne!(next.id, first, "a stale recovery action must not address a dock notice");
    }
}

/// `newer` replaces `waiting` in the deferred slot: the same setting chosen again, or the same timeline command.
fn supersedes(waiting: &Command, newer: &Command) -> bool {
    use crate::settings::Event as S;
    use crate::timeline::Event as T;
    match (waiting, newer) {
        (Command::Settings(S::Set { id: a, .. }), Command::Settings(S::Set { id: b, .. })) => a == b,
        (Command::Timeline(T::Action { id: a, .. }), Command::Timeline(T::Action { id: b, .. })) => a == b || matches!((a, b), (CommandId::TimelineSimple | CommandId::TimelineAdvanced, CommandId::TimelineSimple | CommandId::TimelineAdvanced)),
        _ => false,
    }
}
