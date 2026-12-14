//! Open projects and the narrow editing/read seam used by panel logic.
//!
//! Prepare bytes on a worker, then move the ready session into `Documents::open`.
//! Each tab holds exactly one session; commands and queries use that owner directly.
//! There is no read-view tree, patch application, or second history in the core.

use std::sync::Arc;

use crate::engine::{Value, CallAnswer, DocumentView, EditError, Selection, OpenError, TypedDocument, Engine};

use styk_doc::Obj;
use styk_edit::session::Session;
use styk_engine::document::{OpenOptions, OpenSource, OpenedDocument};

mod host;
pub use crate::identity::drop_index;
pub mod recovery;
pub use host::{CloseChoice, Dispatch, Effect, HostError, HostOptions, Insert, InsertStamp, JobId, PromptId, Request};
use styk_services::files::FileTarget;

/// Today's project-tab limit (`src/project-tabs.mjs`).
pub const MAX_OPEN_PROJECTS: usize = 12;

pub use crate::identity::DocumentId;

/// A fully prepared session. Construct on the open worker; installing it only moves ownership.
pub struct PreparedDocument {
    name: String,
    session: SessionOwner,
    lineage: u64,
    kind: &'static str,
    original_first: bool,
    repairs: usize,
}

/// Only scalar tab chrome survives an exclusive handoff. No document, selection, cache or history
/// is mirrored; borrowed reads refuse until the exact same session returns.
enum SessionOwner { Ready(Box<Session>), Working { revision: u64, dirty: bool } }
impl SessionOwner {
    fn get(&self) -> Result<&Session, DocumentsError> {
        match self { Self::Ready(session) => Ok(session), Self::Working { .. } => Err(DocumentsError::Busy) }
    }
    fn get_mut(&mut self) -> Result<&mut Session, DocumentsError> {
        match self { Self::Ready(session) => Ok(session), Self::Working { .. } => Err(DocumentsError::Busy) }
    }
    fn revision(&self) -> u64 { match self { Self::Ready(session) => session.revision(), Self::Working { revision, .. } => *revision } }
    fn dirty(&self) -> bool { match self { Self::Ready(session) => session.view().dirty, Self::Working { dirty, .. } => *dirty } }
    fn take(&mut self) -> Result<Box<Session>, DocumentsError> {
        let session = self.get()?;
        let parked = Self::Working { revision: session.revision(), dirty: session.view().dirty };
        match std::mem::replace(self, parked) { Self::Ready(session) => Ok(session), Self::Working { .. } => Err(DocumentsError::Busy) }
    }
}

impl PreparedDocument {
    /// Worker-only preparation of a project file, using today's engine open path and normalization.
    /// The file's extension selects the format. A legacy JSON project uses its `.styk` name too.
    /// Pivot originals stay attached to the session's tree, with the engine's source facts and order.
    pub fn open_bytes(engine: &Engine, bytes: Arc<[u8]>, name: &str, cancel: &dyn Fn() -> bool) -> Result<Self, OpenError> {
        let mut opened = engine.open_document(OpenSource::File { bytes: &bytes, name }, OpenOptions { layer_timeline: true }, cancel)?;
        if opened.source.is_some() {
            opened.attach_source(bytes)?;
        }
        Self::from_opened(opened, cancel)
    }

    /// Worker-only adoption of an engine open (also used for new projects and decoded imports).
    /// Index creation in `start_session` stays on this worker, never on tab installation.
    pub fn from_opened(opened: OpenedDocument, cancel: &dyn Fn() -> bool) -> Result<Self, OpenError> {
        Self::prepare(opened, false, cancel)
    }

    fn prepare(opened: OpenedDocument, application_open: bool, cancel: &dyn Fn() -> bool) -> Result<Self, OpenError> {
        check_cancel(cancel)?;
        // The decoded tree and typed views are already live. Observe the remaining session/index
        // construction against the counted ceiling, not against the compressed input's size.
        let memory = styk_alloc::reserve(1).map_err(OpenError::out_of_memory)?;
        let mut state = Obj::new();
        state.set("propertyChannels", Value::Bool(true));
        state.set("layerTimeline", Value::Bool(true));
        state.set("layerRevision", Value::Num(1.0));
        state.set("nextFrameIdentity", Value::Num(opened.indexes.next_frame_identity));
        state.set("nextUid", Value::Num(opened.indexes.next_uid));
        let index = if application_open && opened.kind == "piv" && !opened.indexes.saved_draft { opened.tree.get("keyframes").and_then(Value::array_len).unwrap_or(1).saturating_sub(1) } else { 0 };
        let tick = if index == 0 { 0.0 } else { styk_edit::timeline_rows(&opened.tree).get(index).map_or(0.0, |row| row.0) };
        state.set("frameIndex", Value::Num(index as f64));
        state.set("tick", Value::Num(tick));
        let selected = opened.tree.get("keyframes").and_then(|frames| frames.item(index))
            .and_then(|frame| frame.get("objects").and_then(|objects| objects.item(0)))
            .and_then(|object| object.get("unique_id").cloned()).unwrap_or(Value::Null);
        state.set("selectedUid", selected.clone());
        state.set("selectedUids", Value::array(if selected.is_null() { Vec::new() } else { vec![selected] }));
        state.set("selectedJoint", Value::Num(-1.0));
        let mut session = opened.start_session(&styk_doc::json::to_string(&Value::object(state)))
            .map_err(|message| OpenError::refused(&message))?;
        if let Some(error) = memory.overrun() { return Err(OpenError::out_of_memory(error)); }
        session.set_memory_gate(|bytes| styk_alloc::admit(bytes).is_ok());
        session.call_native("@revisions", &[Value::Num(1.0), Value::Num(1.0), Value::Num(1.0)], &Value::Null)
            .result.map_err(|error| OpenError::refused(&error.to_string()))?;
        if application_open && opened.indexes.repairs > 0 {
            session.call_native("@touch", &[], &Value::Null).result.map_err(|error| OpenError::refused(&error.to_string()))?;
        }
        check_cancel(cancel)?;
        if let Some(error) = memory.overrun() { return Err(OpenError::out_of_memory(error)); }
        // `_publishLoadedReport`: remove only these extensions, then the stored name, then the default.
        let name = opened.name.rsplit_once('.').filter(|(_, extension)| ["piv", "stk", "styk"].iter().any(|known| extension.eq_ignore_ascii_case(known)) || application_open && ["stkz", "stykmov", "json", "nodes", "nodemc", "stknds"].iter().any(|known| extension.eq_ignore_ascii_case(known)))
            .map_or(opened.name.as_str(), |(stem, _)| stem);
        let name = if name.is_empty() { opened.tree.path(&["_styk", "name"]).and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or("Untitled animation") } else { name };
        Ok(Self {
            lineage: opened.lineage(),
            name: name.to_string(),
            session: SessionOwner::Ready(Box::new(session)),
            kind: opened.kind,
            original_first: opened.original_first,
            repairs: opened.indexes.repairs,
        })
    }

    /// The host's injected clock for budgeted reads, in milliseconds; no platform clock in the core.
    pub fn set_clock(&mut self, clock: fn() -> f64) {
        if let SessionOwner::Ready(session) = &mut self.session { session.set_clock(clock); }
    }
    pub fn set_clock_source(&mut self, clock: Arc<dyn Fn() -> f64 + Send + Sync>) {
        if let SessionOwner::Ready(session) = &mut self.session { session.set_clock_source(clock); }
    }


    fn open_application(engine: &Engine, bytes: Arc<[u8]>, name: &str, cancel: &dyn Fn() -> bool) -> Result<Self, OpenError> {
        // The engine's other worker reads, checks and converts beside this one, and computes a Pivot file's fingerprint
        // while the document is prepared instead of after it. The document is the same either way.
        let mut opened = engine.open_document_with(OpenSource::File { bytes: &bytes, name }, OpenOptions { layer_timeline: true }, cancel, 1)?;
        if opened.source.is_some() { opened.attach_source(bytes)?; }
        Self::prepare(opened, true, cancel)
    }
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), OpenError> {
    if !cancel() { return Ok(()); }
    Err(OpenError {
        message: "The import was cancelled.".into(), key: None, params: Vec::new(),
        code: Some("cancelled".into()), status: Some(499), stage: styk_engine::document::OpenStage::Prepare,
    })
}

pub struct Document {
    id: DocumentId,
    prepared: PreparedDocument,
    scopes: Vec<host::Scope>,
    target: Option<FileTarget>,
    blank: bool,
    epoch: u64,
    saved_at: Option<f64>,
    recovery: recovery::CopyState,
}

impl Document {
    #[cfg(feature = "inspect")]
    pub fn inspection(&self) -> Result<crate::inspect::DocumentSnapshot, DocumentsError> { Ok(self.prepared.session.get()?.inspection().into()) }
    #[cfg(feature = "inspect")]
    pub fn inspect_history(&self, offset:usize) -> Result<crate::inspect::Page<crate::inspect::HistoryRow>, DocumentsError> { Ok(self.prepared.session.get()?.inspect_history(offset).into()) }
    pub fn id(&self) -> DocumentId { self.id }
    pub fn name(&self) -> &str { &self.prepared.name }
    pub fn revision(&self) -> u64 { self.prepared.session.revision() }
    pub fn view(&self) -> Result<DocumentView<'_>, DocumentsError> { Ok(self.prepared.session.get()?.view()) }
    pub fn selection(&self) -> Result<&Selection, DocumentsError> { Ok(self.view()?.selection) }
    pub fn lineage(&self) -> u64 { self.prepared.lineage }
    pub fn source_kind(&self) -> &'static str { self.prepared.kind }
    pub fn original_first(&self) -> bool { self.prepared.original_first }
    pub fn repairs(&self) -> usize { self.prepared.repairs }
    pub fn target(&self) -> Option<&FileTarget> { self.target.as_ref() }
    pub fn saved_at(&self) -> Option<f64> { self.saved_at }
    pub fn scope_depth(&self) -> usize { self.scopes.len() }
    /// The movieclips this document is inside, outermost first (today's breadcrumb "A / B"); empty for a project.
    pub fn scope_path(&self) -> Vec<String> {
        if self.scopes.is_empty() { return Vec::new(); }
        self.scopes.iter().skip(1).map(|scope| scope.parent.name.clone()).chain(std::iter::once(self.name().to_string())).collect()
    }
    pub fn project_name(&self) -> &str { self.scopes.first().map_or(self.name(), |scope| &scope.parent.name) }
    pub fn dirty(&self) -> bool { self.prepared.session.dirty() || self.scopes.iter().any(|scope| scope.parent.session.dirty()) }
    pub fn title(&self) -> String { format!("{}{} — StykAnimate", if self.dirty() { "• " } else { "" }, self.project_name()) }

    /// Borrow the canonical store for core logic such as save preparation. Never an editable mirror.
    pub fn records(&self) -> Result<&Value, DocumentsError> { Ok(self.prepared.session.get()?.report()) }

    /// The same save operands as a normal save, but keep the active scope, target, history
    /// and dirty flag untouched. Capture only COW roots here; fold edited clips on the worker.
    pub(crate) fn project_copy(&self) -> Result<impl FnOnce() -> (Vec<Value>, Vec<f64>, bool) + Send + 'static, DocumentsError> {
        let mut snapshots = Vec::with_capacity(self.scopes.len() + 1);
        let mut scopes = Vec::with_capacity(self.scopes.len());
        for scope in &self.scopes {
            snapshots.push(scope.parent.session.get()?.native_save_snapshot());
            scopes.push(scope.type_id);
        }
        snapshots.push(self.prepared.session.get()?.native_save_snapshot());
        let original = self.scopes.first().map_or_else(|| self.original_first(), |scope| scope.parent.original_first);
        Ok(move || (snapshots.into_iter().map(|snapshot| snapshot()).collect(), scopes, original))
    }

    /// Typed figures, keyframes, layers and project properties from the session's existing cache.
    /// Panel logic projects the fields it displays into its own plain-data view model inside `read`.
    pub fn with_document<T>(&self, read: impl FnOnce(&TypedDocument) -> T) -> Result<T, EditError> {
        self.prepared.session.get().map_err(|error| EditError::Invalid(error.to_string()))?.with_document(read)
    }

    /// Current frame records, shared with the session (live drafts and previews included).
    pub fn frame_records(&self) -> Result<Value, EditError> { self.prepared.session.get().map_err(|error| EditError::Invalid(error.to_string()))?.frame_records() }

    /// The reads the interface thread may make for a panel: they answer from what the session holds and never evaluate
    /// or convert (D7). `None` means "not ready": the facts lane makes the frame and views from the published generation
    /// ([`crate::facts`]) and [`Document::adopt_evaluation`] takes them.
    ///
    /// The frame on show (a gesture's draft or preview, the retained frame, or a cached evaluation at the playhead).
    pub fn frame_records_ready(&self) -> Option<Value> { self.prepared.session.get().ok()?.frame_records_ready() }
    /// Whether the active joint is selected as a branch (not a Shift multi-selection).
    pub fn branch_selected(&self) -> bool { self.prepared.session.get().is_ok_and(|session| session.branch_selected()) }
    /// The parts of the selected figure selected together (Build's Shift on the canvas or in Structure): their segment ids.
    pub fn selected_segment_ids(&self) -> Vec<Value> { self.prepared.session.get().map(|session| session.selected_segment_ids()).unwrap_or_default() }
    /// The typed document, when the session holds views of it as it is now.
    pub fn with_document_ready<T>(&self, read: impl FnOnce(&TypedDocument) -> T) -> Option<T> { self.prepared.session.get().ok()?.with_document_ready(read) }
    pub fn figure_ready(&self, id: u32) -> Option<std::sync::Arc<styk_eval::doc::Figure>> { self.prepared.session.get().ok()?.figure_ready(id) }

    /// `animationValue(target, property)` at the playhead, when the frame on show and the views are ready.
    pub fn animation_value_ready(&self, target: &Value, property: &str) -> Option<Result<Option<Value>, EditError>> { self.prepared.session.get().ok()?.animation_value_ready(target, property) }
    /// Takes the views and frame a worker made of revision `revision` at `tick`; a document that changed since keeps
    /// what it has.
    pub fn adopt_evaluation(&self, revision: u64, views: std::sync::Arc<crate::engine::Prepared>, tick: f64, frame: Value) {
        if revision != self.revision() { return; }
        if let Ok(session) = self.prepared.session.get() { session.adopt_evaluation(&session.report().clone(), views, tick, frame); }
    }

    /// A named read of the session (`animationValue`, ...); `None` when the session does not answer that name.
    pub fn read(&self, name: &str, args: &Value) -> Option<Result<Option<Value>, EditError>> {
        match self.prepared.session.get() {
            Ok(session) => session.read(name, args),
            Err(error) => Some(Err(EditError::Invalid(error.to_string()))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentsError {
    NotOpen,
    NotActive,
    FinishEdit,
    TabLimit,
    IdentityExhausted,
    Busy,
    AsyncRequired { entry: &'static str },
    ServicesRequired,
}

impl DocumentsError {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::NotOpen => "errors.editorSessions.thisProjectIsNoLongerOpen",
            Self::FinishEdit => "errors.editorSessions.finishTheCurrentEditFirst",
            Self::TabLimit => "errors.projectTabs.closeAProjectToOpenAnother",
            Self::NotActive => "errors.editorSessions.thisProjectIsNotActive",
            Self::IdentityExhausted => "errors.editorSessions.noProjectIdentityIsAvailable",
            Self::Busy => "errors.editorSessions.finishTheCurrentOperationFirst",
            Self::AsyncRequired { .. } => "errors.editorSessions.runThisOperationInTheBackground",
            Self::ServicesRequired => "errors.editorSessions.documentServicesAreNotAttached",
        }
    }
}

impl std::fmt::Display for DocumentsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.message_key()) }
}
impl std::error::Error for DocumentsError {}

#[derive(Default)]
pub struct Documents {
    tabs: Vec<Document>,
    active: Option<DocumentId>,
    serial: u64,
    recent: Vec<DocumentId>,
    host: Option<host::Host>,
    recovery: Option<recovery::RecoveryHost>,
    clipboards: std::collections::HashMap<&'static str, Clipboard>,
}

struct Clipboard { source: (DocumentId, u64), holder: (DocumentId, u64), value: Value }

impl Documents {
    pub fn set_auto_key(&mut self, enabled: bool) -> Result<(), DocumentsError> {
        let Some(tab) = self.tabs.iter_mut().find(|tab| Some(tab.id) == self.active) else { return Ok(()); };
        tab.prepared.session.get_mut()?.set_auto_key(enabled);
        Ok(())
    }
    #[cfg(feature = "inspect")]
    pub fn inspection_state(&self) -> Result<crate::inspect::State, DocumentsError> {
        let documents = self.tabs.iter().map(|tab| {
            let view = tab.view()?;
            Ok(crate::inspect::DocumentState {
                id: tab.id.0, revision: view.revision, tick: view.tick,
                dirty: view.dirty, undo: view.history.undo, redo: view.history.redo,
            })
        }).collect::<Result<Vec<_>, DocumentsError>>()?;
        Ok(crate::inspect::State { active: self.active.map(|id| id.0), documents })
    }
    pub fn new() -> Self { Self::default() }
    pub fn tabs(&self) -> &[Document] { &self.tabs }
    pub fn get(&self, id: DocumentId) -> Option<&Document> { self.tabs.iter().find(|tab| tab.id == id) }
    pub fn active(&self) -> Option<&Document> { self.active.and_then(|id| self.get(id)) }
    /// Whether the shared clipboard of `kind` (`camera`, `figures`, ...) holds something to paste.
    pub fn has_clipboard(&self, kind: &str) -> bool { self.clipboards.contains_key(kind) }
    /// Borrowed COW copy operands for a command's draw recipe. No second clipboard owner.
    pub(crate) fn clipboard(&self, kind: &str) -> Option<&Value> { self.clipboards.get(kind).map(|c| &c.value) }
    /// The clipboard of `kind` was copied in another document than the active one (the timeline then pastes it as today's
    /// `pasteSheetClipboard` does, making the layers it needs).
    pub(crate) fn clipboard_foreign(&self, kind: &str) -> Option<bool> {
        let active = self.active()?;
        self.clipboards.get(kind).map(|c| c.source != (active.id(), active.lineage()))
    }

    fn can_switch(&self) -> Result<(), DocumentsError> {
        if self.host.as_ref().is_some_and(host::Host::blocks_switch) { return Err(DocumentsError::Busy); }
        if let Some(tab) = self.active() && tab.view()?.editing { return Err(DocumentsError::FinishEdit); }
        Ok(())
    }

    /// Install a worker's ready session beside the active tab. On refusal return it to the caller:
    /// it can retry or dispose of it on a worker, without dropping a large project on the interface thread.
    pub fn open(&mut self, prepared: PreparedDocument) -> Result<DocumentId, (DocumentsError, PreparedDocument)> {
        if self.edits_locked() { return Err((DocumentsError::Busy, prepared)); }
        if let Err(error) = self.can_switch() { return Err((error, prepared)); }
        if self.tabs.len() >= MAX_OPEN_PROJECTS { return Err((DocumentsError::TabLimit, prepared)); }
        let Some(serial) = self.serial.checked_add(1) else {
            return Err((DocumentsError::IdentityExhausted, prepared));
        };
        let id = DocumentId(serial);
        let at = self.active.and_then(|active| self.tabs.iter().position(|tab| tab.id == active)).map_or(self.tabs.len(), |at| at + 1);
        self.tabs.insert(at, Document { id, prepared, scopes: Vec::new(), target: None, blank: false, epoch: 0, saved_at: None, recovery: recovery::CopyState::default() });
        self.serial = serial;
        self.active = Some(id);
        self.recent.insert(0, id);
        if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
        self.sync_recovery();
        Ok(id)
    }

    /// Switch by stable identity; history, selection and playhead stay in their original session.
    pub fn activate(&mut self, id: DocumentId) -> Result<bool, DocumentsError> {
        if self.edits_locked() { return Err(DocumentsError::Busy); }
        if self.get(id).is_none() { return Err(DocumentsError::NotOpen); }
        if self.active == Some(id) { return Ok(false); }
        self.can_switch()?;
        self.active = Some(id);
        self.recent.retain(|other| *other != id);
        self.recent.insert(0, id);
        if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
        self.sync_recovery();
        Ok(true)
    }

    /// Today's command name/arguments and optional view inputs. A session refusal is `answer.result`,
    /// with its original `EditError` and events. A host refusal means no session was called.
    /// The frame the session of `id` shows (a gesture in progress, else the document at the playhead), typed and built.
    /// Only what changed since its last frame is built again, so a drag builds the figure it moves.
    pub fn shown_scene(&mut self, id: DocumentId) -> Option<Arc<styk_edit::ShownScene>> {
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id)?;
        tab.prepared.session.get_mut().ok()?.show("null", false).ok()
    }

    /// `figureDocument`: the figure `uid` alone, posed as at the playhead, as a document of its own (what Test rig poses).
    pub fn figure_document(&mut self, id: DocumentId, uid: u32) -> Result<Value, String> {
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id).ok_or_else(|| DocumentsError::NotOpen.message_key().to_string())?;
        let session = tab.prepared.session.get_mut().map_err(|error| error.message_key().to_string())?;
        let text = session.query("figureDocument", &format!("{{\"figureUid\":{uid}}}"), "{}")?;
        styk_doc::json::parse(text.as_bytes()).map_err(|error| error.to_string())
    }

    pub fn call(&mut self, id: DocumentId, method: &str, args: &[Value], view: &Value) -> Result<CallAnswer, DocumentsError> {
        if self.edits_locked() { return Err(DocumentsError::Busy); }
        if matches!(method, "@setClipboard" | "copySelection" | "cutSelection" | "sheetCopyFrames" | "copyCameraMotion" | "copyCamera" | "copySegmentValues" | "copyVfxClip" | "copyAudioClip" | "cutAudioClip" | "pasteSelection" | "pasteFiguresInFrames" | "sheetPasteFrames" | "pasteCamera" | "pasteCameraMotion" | "pasteSegmentValues" | "pasteAudioClip" | "pasteVfxClip") {
            let host = self.host.as_mut().ok_or(DocumentsError::ServicesRequired)?;
            if !host.allow_clipboard() { return Err(DocumentsError::Busy); }
        }
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id).ok_or(DocumentsError::NotOpen)?;
        if self.active != Some(id) { return Err(DocumentsError::NotActive); }
        if tab.prepared.session.get()?.requires_worker(method, args) {
            return Err(DocumentsError::AsyncRequired { entry: "Documents::dispatch(Request::Call)" });
        }
        let before = tab.revision();
        let before_tree = tab.records()?.clone();
        let paste = match method {
            "pasteSelection" | "pasteFiguresInFrames" => Some("figures"), "sheetPasteFrames" => Some("sheet"), "pasteCamera" => Some("camera"),
            "pasteCameraMotion" => Some("cameraMotion"), "pasteSegmentValues" => Some("segmentValues"),
            "pasteAudioClip" => Some("audio"), "pasteVfxClip" => Some("vfxClip"), _ => None,
        };
        if let Some(kind) = paste && let Some(clipboard) = self.clipboards.get_mut(kind) && clipboard.holder != (id, tab.lineage()) {
            let foreign = clipboard.source != (id, tab.lineage());
            let mut answer = tab.prepared.session.get_mut()?.call_native("@setClipboard", &[Value::str(kind), clipboard.value.clone(), Value::Bool(foreign)], &Value::Null);
            if let Some(old) = answer.retired_clipboard.take() && let Some(host) = self.host.as_mut() { host.retire(old); }
            if answer.result.is_err() { return Ok(answer); }
            clipboard.holder = (id, tab.lineage());
        }
        let mut view = view.clone();
        if let Some(fields) = view.make_obj() { fields.set("outerDepth", Value::Num(tab.scopes.len() as f64)); }
        tab.prepared.session.get_mut()?.set_outer_depth(tab.scopes.len());
        let mut result = tab.prepared.session.get_mut()?.call_native(method, args, &view);
        if let Some(old) = result.retired_clipboard.take() && let Some(host) = self.host.as_mut() { host.retire(old); }
        if tab.revision() != before || !tab.records()?.same_node(&before_tree) {
            tab.epoch = tab.epoch.wrapping_add(1);
            tab.blank = false;
            if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
        }
        let copied = result.clipboard.as_ref().map(|(kind, _)| (*kind, (id, tab.lineage())));
        if let Some((kind, _)) = &result.clipboard && let Some(value) = tab.prepared.session.get()?.clipboard(kind) {
            let old = self.clipboards.insert(kind, Clipboard { source: (id, tab.lineage()), holder: (id, tab.lineage()), value });
            if let Some(host) = self.host.as_mut() { host.retire_clipboard(old); }
        }
        if paste == Some("figures") && result.result.is_ok() && let Some(clipboard) = self.clipboards.get_mut("figures") && let Some(value) = tab.prepared.session.get()?.clipboard("figures") {
            let old = std::mem::replace(&mut clipboard.value, value);
            if let Some(host) = self.host.as_mut() { host.retire_value(old); }
        }
        if let Some((kind, owner)) = copied {
            self.retire_old_clipboards(kind, owner);
        }
        self.sync_recovery();
        Ok(result)
    }

    fn retire_old_clipboards(&mut self, kind: &str, owner: (DocumentId, u64)) {
            // A refused paste can leave a typed clipboard in any tab or parent scope. Once the
            // shared clipboard changes none of those old payloads is current, even if it is not
            // the last holder recorded by the wire handoff.
            for tab in &mut self.tabs {
                for prepared in std::iter::once(&mut tab.prepared).chain(tab.scopes.iter_mut().map(|scope| &mut scope.parent)) {
                    if (tab.id, prepared.lineage) != owner
                        && let Ok(session) = prepared.session.get_mut()
                        && let Some(old) = session.take_clipboard(kind)
                        && let Some(host) = self.host.as_mut() { host.retire(old); }
                }
            }
    }

    pub fn undo(&mut self, id: DocumentId) -> Result<CallAnswer, DocumentsError> { self.call(id, "undo", &[], &Value::Null) }
    pub fn redo(&mut self, id: DocumentId) -> Result<CallAnswer, DocumentsError> { self.call(id, "redo", &[], &Value::Null) }
}

#[cfg(all(test, feature = "inspect"))]
mod inspection_handoff_tests {
    use super::*;

    #[test]
    fn inspection_refuses_a_handed_off_session_and_keeps_prior_tickets_valid() {
        let engine = Engine::new(|| 0.0, styk_engine::Budgets::for_device(None));
        let bytes = include_bytes!("../../../tests/edit/startup.document.json");
        let prepared = PreparedDocument::open_bytes(&engine, bytes.as_slice().into(), "fixture.styk", &|| false).unwrap();
        let mut owner = Documents::new();
        owner.open(prepared).map_err(|(error, _)| error).unwrap();
        let ticket = owner.active().unwrap().inspection().unwrap();
        let revision = ticket.revision;
        // This is the same exclusive handoff the document host uses for worker commands.
        let session = owner.tabs[0].prepared.session.take().unwrap();
        assert!(matches!(owner.active().unwrap().inspection(), Err(DocumentsError::Busy)));
        assert!(matches!(owner.active().unwrap().inspect_history(0), Err(DocumentsError::Busy)));
        assert!(matches!(crate::inspect::state(&owner), Err(DocumentsError::Busy)));
        assert_eq!(ticket.node_raw(&["fps"]).unwrap().value.as_deref(), Some("24"));
        owner.tabs[0].prepared.session = SessionOwner::Ready(session);
        assert_eq!(owner.active().unwrap().inspection().unwrap().revision, revision);
        assert_eq!(crate::inspect::state(&owner).unwrap().documents[0].revision, revision);
        assert!(owner.active().unwrap().inspect_history(0).is_ok());
    }
}
