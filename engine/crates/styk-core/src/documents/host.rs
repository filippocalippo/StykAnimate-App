//! Asynchronous document effects. A single bounded lane owns open/save/publication work and reclamation.
use super::*;
use styk_engine::save::{EngineHost, ProjectRequest, SaveError, save_project};
use styk_services::{Cancel, Spawner};
use styk_services::files::{FileError, Files};
use styk_services::worker::{Worker, run_future, run_scheduled};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobId(u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptId(u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseChoice { Save, Discard, Cancel, RetryRecovery }

pub struct HostOptions {
    pub engine: Engine,
    pub spawner: Arc<dyn Spawner>,
    pub files: Arc<dyn Files>,
    /// The application's startup document (the same input used for New and closing the last tab).
    pub startup: Value,
    pub clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Announces a ready job to the host's event loop; no assumption that a channel wakes the interface.
    pub notify: Arc<dyn Fn() + Send + Sync>,
}

pub(super) struct EngineLifetime(Engine);
impl Drop for EngineLifetime { fn drop(&mut self) { self.0.stop(); } }
struct PublishedFrames { lifetime: Arc<EngineLifetime>, lineage: u64 }
impl crate::frames::FrameDocument for PublishedFrames {
    fn snapshot(&self, revision: u64, epoch: u64) -> Option<Arc<styk_engine::Generation>> {
        self.lifetime.0.generation().filter(|g| epoch == 0 && g.lineage == self.lineage && g.revision == revision)
    }
    fn picture_engine(&self) -> Option<Engine> { Some(self.lifetime.0.clone()) }
}

pub enum Request {
    Recovery(recovery::Command),
    OpenDialog,
    OpenFile(FileTarget),
    OpenBytes { bytes: Arc<[u8]>, name: String },
    /// An import decoder's canonical tree, including Stick Nodes imports. Decoding has its own owner.
    OpenDocument { document: Value, name: String },
    New,
    Save { document: DocumentId, save_as: bool },
    SaveAll,
    Rename { document: DocumentId, name: String },
    CloseSaved,
    SaveTarget { prompt: PromptId, target: Option<FileTarget> },
    Publish,
    /// Exclusive worker-session command. `call` names this entry when a command is long work.
    Call { document: DocumentId, method: String, args: Vec<Value>, view: Value },
    EnterMovieclip { document: DocumentId, type_id: f64 },
    LeaveMovieclip { document: DocumentId, save: bool },
    Close(DocumentId),
    Quit,
    Respond { prompt: PromptId, choice: CloseChoice },
    Cancel(JobId),
    /// A Library insert (HO-057): a library file's `bytes`, opened on the host's lane, its sole figure definition named
    /// `figure_name`, then `importFigure(tree, {position})` on the active document's session worker: one undo entry.
    /// Refused (`InsertFailed`) when the document, its revision, the playhead or the active layer differ from `at`, or
    /// that layer is locked. `token` is the caller's identity for the answer.
    Insert(Box<Insert>),
    /// Add selection (HO-064): the asset of the figures `uids` at `tick`, exported on the host's lane from the
    /// published generation of `revision` (refused `Stale` when the engine holds another): `LibraryExported`.
    LibraryExport { document: DocumentId, revision: u64, uids: Vec<f64>, tick: f64, token: u64 },
}

/// A Library insert's payload (boxed: it is the largest request).
#[derive(Debug)]
pub struct Insert { pub bytes: Arc<[u8]>, pub name: String, pub figure_name: String, pub position: Option<[f64; 2]>, pub at: InsertStamp, pub token: u64 }

/// Where a Library insert was asked for: it lands only there.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertStamp { pub document: DocumentId, pub revision: u64, pub tick: f64, pub layer: Arc<str> }

#[derive(Debug)]
pub enum HostError {
    Documents(DocumentsError), Open(Box<OpenError>), Save(Box<SaveError>), File(FileError), Edit(EditError),
    NoHost, ScheduledJobLost, Stale, Spawn(String), Recovery(styk_services::recovery::RecoveryError),
}
impl From<DocumentsError> for HostError { fn from(value: DocumentsError) -> Self { Self::Documents(value) } }
impl From<EditError> for HostError { fn from(value: EditError) -> Self { Self::Edit(value) } }
impl From<OpenError> for HostError { fn from(value: OpenError) -> Self { Self::Open(Box::new(value)) } }
impl From<SaveError> for HostError { fn from(value: SaveError) -> Self { Self::Save(Box::new(value)) } }
impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Documents(e) => e.fmt(f), Self::Open(e) => e.fmt(f), Self::Save(e) => e.fmt(f),
            Self::File(e) => e.fmt(f), Self::Edit(e) => write!(f, "{e}"),
            Self::Recovery(e) => e.fmt(f),
            Self::ScheduledJobLost => f.write_str("scheduled document work ended without a result"),
            Self::NoHost => f.write_str("document services are not attached"), Self::Stale => f.write_str("the document changed"), Self::Spawn(e) => f.write_str(e),
        }
    }
}
impl std::error::Error for HostError {}

#[derive(Debug)]
pub enum Effect {
    Recovery(recovery::Event),
    None, OpenDialog, Started(JobId), Cancelled(JobId),
    Opened(DocumentId), Closed(DocumentId), ClosedSaved(Vec<DocumentId>), Renamed(DocumentId), SavedAll, QuitReady,
    Published { document: DocumentId, revision: u64, generation: u64 },
    /// A worker-session command answered; `job` is its `Started` identity.
    Called { document: DocumentId, job: JobId, answer: CallAnswer },
    Saved { document: DocumentId, current: bool, repairs: usize },
    SaveDialog { prompt: PromptId, document: DocumentId, name: String },
    ConfirmClose { prompt: PromptId, document: DocumentId, name: String, recovery_error: Option<String> },
    ConfirmQuit { prompt: PromptId, names: Vec<String>, recovery_error: Option<String> },
    ScopeChanged(DocumentId), Imported(DocumentId), Failed { job: JobId, error: HostError }, Stale(JobId),
    /// A Library insert landed (its one undo entry made). `answer` carries the session's events for the dispatch record.
    Inserted { token: u64, document: DocumentId, answer: Box<CallAnswer> },
    /// A Library insert was refused, failed, cancelled or overtaken: nothing changed. A session refusal keeps its answer.
    InsertFailed { token: u64, error: HostError, answer: Option<Box<CallAnswer>> },
    /// A Library export's answer: the asset's container, or why not.
    LibraryExported { token: u64, result: Result<Box<styk_engine::document_export::LibraryAsset>, HostError> },
}

/// A request rejected before submission retains its payload, including imported bytes or trees.
pub type Dispatch = Result<Effect, (HostError, Request)>;
pub(super) struct Scope { pub parent: PreparedDocument, pub(super) type_id: f64 }
#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp { id: DocumentId, revision: u64, epoch: u64, depth: usize }
impl Stamp { fn of(tab: &Document) -> Self { Self { id: tab.id, revision: tab.revision(), epoch: tab.epoch, depth: tab.scopes.len() } } }

struct CallWork { session: Box<Session>, method: String, args: Vec<Value>, view: Value, depth: usize }
enum Input {
    Call(Box<CallWork>),
    Bytes(Arc<[u8]>, String), File(FileTarget), Tree(Value, String),
    Save { snapshot: Box<dyn FnOnce() -> Value + Send>, name: String, original_first: bool, to: SaveTo, copies: Option<FileTarget> },
    Publish { lineage: u64, tree: Value, revision: u64, views: Option<Arc<styk_eval::eval::Prepared>> },
    Leave { tree: Value },
    LibraryExport { revision: u64, figure: styk_edit::export::FigureRequest },
}
/// Where a save goes: a file (chosen in a picker, or the tab's own), or a new file in the app's projects folder.
enum SaveTo { File(FileTarget), New { folder: FileTarget, stem: String } }
struct Work { id: JobId, cancel: Cancel, input: Input }
enum Output {
    Called { session: Box<Session>, answer: Result<CallAnswer, EditError>, changed: bool },
    Open(PreparedDocument), Saved { repairs: usize, target: FileTarget },
    Published(u64), Leave { document: Value, duration: f64 },
    LibraryAsset(Box<styk_engine::document_export::LibraryAsset>),
}
struct Reply { id: JobId, result: Result<Output, HostError> }
enum Action {
    Call(Stamp),
    Open { target: Option<FileTarget>, blank: bool, replace: Option<Stamp>, base: Option<Stamp> },
    /// `rename`: a provider's document chosen in a picker gives the project its name (the provider may have renamed it).
    Save { stamp: Stamp, rename: bool }, Publish(Stamp), Enter { stamp: Stamp, type_id: f64 }, Leave(Stamp),
    LastClose(Stamp),
    Import(Stamp),
    /// A Library file opened for its insert.
    Insert { stamp: Stamp, at: InsertStamp, figure_name: String, position: Option<[f64; 2]>, token: u64 },
    /// `importFigure` on the session worker, for a figure file opened over a document or a Library insert.
    ImportCall { stamp: Stamp, origin: ImportOrigin },
    LibraryExport { token: u64 },
}
#[derive(Clone, Copy)]
enum ImportOrigin { Open, Library(u64) }
struct Pending { id: JobId, cancel: Cancel, action: Action }
#[derive(Clone)]
enum Prompt {
    Save { id: PromptId, stamp: Stamp }, Close { id: PromptId, stamp: Stamp }, Quit { id: PromptId, stamps: Vec<Stamp> },
}
enum AfterSave { Close(DocumentId), All { origin: Option<DocumentId>, quit: bool } }

pub(super) struct Host {
    pub(super) options: Arc<HostOptions>,
    pub(super) lifetime: Arc<EngineLifetime>,
    worker: Option<Worker<Work, Reply>>,
    pending: Option<Pending>,
    prompt: Option<Prompt>,
    after_save: Option<AfterSave>,
    save_return: Option<Prompt>,
    pub(super) quit_committed: bool,
    continue_save: Option<(Stamp, bool)>,
    retired: Vec<Box<dyn Send>>,
    startup: Value,
    serial: u64,
    pub(super) publication_needed: bool,
    published: Option<(Stamp, u64)>,
    clock: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Where projects live when the platform keeps them in the app's own storage (Android): a first save lands there
    /// without a picker, and the copy behind every save to a provider's document is kept there.
    projects: Option<FileTarget>,
}

impl Host {
    pub(super) fn recovery_busy(&self) -> bool { self.pending.is_some() || self.prompt.is_some() || self.continue_save.is_some() }
    pub(super) fn retire(&mut self, value: impl Send + 'static) { self.retired.push(Box::new(value)); }
    pub(super) fn retire_clipboard(&mut self, value: Option<Clipboard>) {
        if let Some(value) = value { self.retired.push(Box::new(value)); }
    }
    pub(super) fn retire_value(&mut self, value: Value) { self.retired.push(Box::new(value)); }
    pub(super) fn allow_clipboard(&mut self) -> bool { self.flush_retired() }
    pub(super) fn blocks_switch(&self) -> bool {
        self.prompt.is_some() || self.continue_save.is_some() || self.pending.as_ref().is_some_and(|job| !matches!(job.action, Action::Publish(_)))
    }
    fn next(&mut self) -> Result<u64, HostError> {
        self.serial = self.serial.checked_add(1).ok_or(DocumentsError::IdentityExhausted)?;
        Ok(self.serial)
    }
    fn flush_retired(&mut self) -> bool {
        if self.retired.is_empty() { return true; }
        let Some(worker) = &self.worker else { return false; };
        // One batch, with at most the twelve tabs and one completed operation. Retain it on a busy exchange.
        let batch = std::mem::take(&mut self.retired);
        match worker.retire(batch) {
            Ok(()) => true,
            Err(batch) => { self.retired = batch; false }
        }
    }
    fn start(&mut self, action: Action, input: Input) -> Result<Effect, (HostError, Input)> {
        if self.pending.is_some() || !self.flush_retired() { return Err((DocumentsError::Busy.into(), input)); }
        let id = match self.next() { Ok(id) => JobId(id), Err(error) => return Err((error, input)) };
        let cancel = Cancel::new();
        let work = Work { id, cancel: cancel.clone(), input };
        let Some(worker) = &self.worker else { return Err((HostError::NoHost, work.input)); };
        match worker.submit(work) {
            Ok(()) => { self.pending = Some(Pending { id, cancel, action }); Ok(Effect::Started(id)) }
            Err(work) => Err((DocumentsError::Busy.into(), work.input)),
        }
    }
}

fn import_failed(origin: ImportOrigin, job: JobId, error: HostError) -> Effect {
    match origin { ImportOrigin::Open => Effect::Failed { job, error }, ImportOrigin::Library(token) => Effect::InsertFailed { token, error, answer: None } }
}

fn execute(options: &HostOptions, work: Work) -> Reply {
    // Even cancellation before execution must return the exclusive owner. No error path may
    // discard the only session while its tab remains parked on the interface.
    if let Input::Call(call) = work.input {
        let CallWork { mut session, method, args, mut view, depth } = *call;
        session.set_outer_depth(depth);
        if let Some(fields) = view.make_obj() { fields.set("outerDepth", Value::Num(depth as f64)); }
        let before = session.report().clone(); let revision = session.revision();
        let mut owner = (*session).into_worker();
        let cancelled = || EditError::Invalid("errors.editorSessions.backgroundOperationCancelled".into());
        let answer = owner.call_native_long(&method, &args, &view,
            &mut || {
                // A test can hold the worker at a real checkpoint of its command (compiled out of the app).
                #[cfg(feature = "testing")]
                crate::testing::checkpoint();
                if work.cancel.is_cancelled() { Err(cancelled()) } else { Ok(()) }
            },
            || if work.cancel.begin_commit() { Ok(()) } else { Err(cancelled()) });
        let changed = owner.revision() != revision || !owner.report().same_node(&before);
        let session = Box::new(owner.into_session());
        return Reply { id: work.id, result: Ok(Output::Called { session, answer, changed }) };
    }
    let cancel = &|| work.cancel.is_cancelled();
    let result = (|| {
        if cancel() { return Err(HostError::File(FileError::Cancelled)); }
        match work.input {
            Input::Call(_) => Err(HostError::Stale),
            Input::Bytes(bytes, name) => PreparedDocument::open_application(&options.engine, bytes, &name, cancel).map(Output::Open).map_err(HostError::from),
            Input::File(target) => {
                let name = target.name();
                // The file service holds one Vec and its Arc destination while handing the bytes over.
                // This bounds actual byte buffers (not a tree expansion estimate) before either copy.
                const SCRATCH: usize = 1 << 20;
                let maximum = import_limit(&name).min(styk_alloc::headroom().saturating_sub(SCRATCH) / 2);
                let reservation = styk_alloc::reserve(maximum * 2 + SCRATCH).map_err(|error| HostError::from(OpenError::out_of_memory(error)))?;
                let bytes = run_future(options.files.read(&target, maximum, &work.cancel)).map_err(HostError::File)?;
                drop(reservation);
                let name = crate::file_actions::openable_name(&name, &bytes);
                PreparedDocument::open_application(&options.engine, bytes, &name, cancel).map(Output::Open).map_err(HostError::from)
            }
            Input::Tree(document, name) => {
                let opened = options.engine.open_document(OpenSource::Tree { document, name: &name }, OpenOptions { layer_timeline: true }, cancel).map_err(HostError::from)?;
                PreparedDocument::prepare(opened, true, cancel).map(Output::Open).map_err(HostError::from)
            }
            Input::Save { snapshot, name, original_first, to, copies } => {
                let tree = snapshot();
                // No helper is borrowed until an engine worker pool has explicitly supplied one.
                let host = EngineHost { engine: Some(&options.engine), cancel, clock: || 0.0, helpers: 0, aside: false };
                let written = save_project(&[tree], &[], ProjectRequest { reservation: None, name: Some(name), original_first }, &host).map_err(HostError::from)?;
                let target = write_project(options.files.as_ref(), to, copies.as_ref(), &written.bytes, &work.cancel).map_err(HostError::File)?;
                Ok(Output::Saved { repairs: written.repairs, target })
            }
            Input::Publish { lineage, tree, revision, views } => {
                let committed = options.engine.activate_tree_with(lineage, tree, revision, views).map_err(HostError::from)?;
                Ok(Output::Published(committed.generation))
            }
            Input::LibraryExport { revision, figure } => options.engine.export_library_asset(revision, &figure, cancel)
                .map(|asset| Output::LibraryAsset(Box::new(asset)))
                .map_err(|error| match error {
                    styk_engine::document_export::DocumentExportError::Stale => HostError::Stale,
                    styk_engine::document_export::DocumentExportError::Cancelled => HostError::File(FileError::Cancelled),
                    styk_engine::document_export::DocumentExportError::Refused(key) => HostError::Edit(EditError::Invalid(key)),
                    styk_engine::document_export::DocumentExportError::Unported(feature) => HostError::Edit(EditError::Unported(feature)),
                    styk_engine::document_export::DocumentExportError::Save(error) => HostError::Edit(EditError::Invalid(error.to_string())),
                }),
            Input::Leave { tree } => {
                let (document, duration) = styk_edit::export::movieclip_edit_document(&tree).map_err(HostError::Edit)?;
                if cancel() { return Err(HostError::File(FileError::Cancelled)); }
                Ok(Output::Leave { document, duration })
            }
        }
    })();
    let result = result.map(|mut output| { if let Output::Open(prepared) = &mut output { prepared.set_clock_source(options.clock.clone()); } output });
    Reply { id: work.id, result }
}

/// Writes a saved project where it goes, and answers the file it is in now. A provider's document is written from the
/// copy kept in the projects folder (`file_actions::write_out`), and takes back the name the provider gives it. A new
/// file in the projects folder never replaces another project: `Walk.styk`, else `Walk 2.styk`, and so on.
fn write_project(files: &dyn Files, to: SaveTo, copies: Option<&FileTarget>, bytes: &[u8], cancel: &Cancel) -> Result<FileTarget, FileError> {
    match to {
        SaveTo::File(target) => {
            let copy = copies.and_then(|folder| crate::file_actions::copy_for(folder, &target));
            crate::file_actions::write_out(files, copy.as_ref(), &target, bytes, cancel)?;
            if target.replaceable() { return Ok(target); }
            // The provider says what the document is called now (a provider may rename what it creates).
            let named = run_future(files.entry(&target, &Cancel::new())).ok().flatten().map(|entry| entry.name).filter(|name| !name.is_empty());
            Ok(named.map_or(target.clone(), |name| target.named(&name)))
        }
        SaveTo::New { folder, stem } => {
            let folder_path = folder.path().ok_or(FileError::Unsupported)?;
            crate::file_actions::keep_folder(files, &FileTarget::new(folder_path.join("project.styk")));
            for count in 1..=999 {
                if cancel.is_cancelled() { return Err(FileError::Cancelled); }
                let name = if count == 1 { format!("{stem}.styk") } else { format!("{stem} {count}.styk") };
                let target = FileTarget::new(folder_path.join(name));
                // Each attempt has its own commit: a name found taken is not the save's commit.
                match run_future(files.create_new(&target, bytes, &Cancel::new())) {
                    Ok(()) => return Ok(target),
                    Err(FileError::Exists) => continue,
                    Err(error) => return Err(error),
                }
            }
            Err(FileError::Exists)
        }
    }
}

fn import_limit(name: &str) -> usize {
    if ["styk", "stkz", "stykmov", "json"].iter().any(|extension| name.rsplit('.').next().is_some_and(|value| value.eq_ignore_ascii_case(extension))) { 256 << 20 } else { 128 << 20 }
}

impl Documents {
    /// A publication adapter, never a second store. Only frame workers call snapshot.
    pub fn frame_source(&self, id: DocumentId) -> Option<Arc<dyn crate::frames::FrameDocument>> {
        let host = self.host.as_ref()?;
        let lineage = self.get(id)?.lineage();
        Some(Arc::new(PublishedFrames { lifetime: host.lifetime.clone(), lineage }))
    }
    pub fn engine_now(&self) -> Option<f64> { self.host.as_ref().map(|host| host.options.engine.now()) }
    /// Projects live in `folder` (a folder in the app's own storage, as on Android): a project's first save lands there
    /// without a picker, and every save to a provider's document is backed by a copy kept there. Without it (the
    /// desktop) a first save asks where, and a provider's document cannot be saved to. Needs the host attached.
    pub fn set_projects(&mut self, folder: FileTarget) -> Result<(), HostError> {
        if !folder.replaceable() { return Err(HostError::File(FileError::Unsupported)); }
        self.host()?.projects = Some(folder);
        Ok(())
    }
    /// The files service the documents are read and written through, for the parts that read a person's file of their
    /// own (Import audio).
    pub fn files(&self) -> Option<Arc<dyn Files>> { self.host.as_ref().map(|host| host.options.files.clone()) }

    /// Start the bounded document lane before accepting work; a refused spawn leaves this owner unchanged.
    pub fn attach_host(&mut self, options: HostOptions) -> Result<(), HostError> {
        if self.host.is_some() { return Err(DocumentsError::Busy.into()); }
        let startup = options.startup.clone();
        let spawner = options.spawner.clone();
        let notify = options.notify.clone();
        let engine = options.engine.clone();
        let clock = options.clock.clone();
        let options = Arc::new(options);
        let lifetime = Arc::new(EngineLifetime(engine.clone()));
        let job_lifetime = lifetime.clone();
        let saved_options = options.clone();
        let worker = Worker::start(spawner.as_ref(), "styk-documents", move |work: Work| {
            let _keep = &job_lifetime;
            let id = work.id;
            let job_options = options.clone();
            run_scheduled(|job| options.engine.spawn(move |_| job()), move || execute(&job_options, work))
                .unwrap_or(Reply { id, result: Err(HostError::ScheduledJobLost) })
        }, notify).map_err(|e| HostError::Spawn(e.to_string()))?;
        // The engine's own jobs (decode, publication retirement, frames) have a bounded worker too.
        // Shutdown happens on the document worker, never by joining from the interface.
        for name in ["styk-document-engine", "styk-frame-engine"] {
            let engine = engine.clone();
            if let Err(error) = spawner.spawn(name, Box::new(move || engine.work())) {
                worker.shutdown(Box::new(())); return Err(HostError::Spawn(error.to_string()));
            }
        }
        for tab in &mut self.tabs {
            tab.prepared.set_clock_source(clock.clone());
            for scope in &mut tab.scopes { scope.parent.set_clock_source(clock.clone()); }
        }
        self.host = Some(Host { options: saved_options, lifetime, worker: Some(worker), pending: None, prompt: None, after_save: None, save_return: None, quit_committed: false, continue_save: None, retired: Vec::new(), startup, serial: 0, publication_needed: self.active.is_some(), published: None, clock, projects: None });
        Ok(())
    }

    /// Once a quit answer is accepted, only its save continuation may mutate sessions.
    /// Save failure/cancellation clears `after_save`; cleanup and final window teardown never reopen input.
    pub fn edits_locked(&self) -> bool {
        self.host.as_ref().is_some_and(|host| host.quit_committed || matches!(host.after_save, Some(AfterSave::Close(_) | AfterSave::All { quit: true, .. })) || host.pending.as_ref().is_some_and(|job| matches!(job.action, Action::LastClose(_))))
    }

    /// Work whose completion changes the visible document or finishes a file request.
    pub fn operations_pending(&self) -> bool {
        self.host.as_ref().is_some_and(|host| host.pending.is_some() || host.continue_save.is_some() || host.publication_needed)
    }
    pub fn recency(&self) -> impl Iterator<Item = &Document> { self.recent.iter().filter_map(|id| self.get(*id)) }
    pub fn saving(&self, id: DocumentId) -> bool {
        self.host.as_ref().is_some_and(|host| host.pending.as_ref().is_some_and(|pending| matches!(pending.action, Action::Save { stamp, .. } if stamp.id == id))
            || host.continue_save.is_some_and(|(stamp, _)| stamp.id == id)
            || matches!(host.prompt, Some(Prompt::Save { stamp, .. }) if stamp.id == id))
    }
    /// The save being written now: its job (the identity its `Started` and its answer carry) and its project.
    pub fn save_job(&self) -> Option<(JobId, DocumentId)> {
        let pending = self.host.as_ref()?.pending.as_ref()?;
        match pending.action { Action::Save { stamp, .. } => Some((pending.id, stamp.id)), _ => None }
    }
    /// The stage accepts only this identity. An engine generation prepared for a stale head is never admitted here.
    pub fn published(&self) -> Option<(DocumentId, u64, u64)> {
        let (stamp, generation) = self.host.as_ref()?.published?;
        (self.active == Some(stamp.id) && self.matches(stamp)).then_some((stamp.id, stamp.revision, generation))
    }
    /// The published document's content: its revision and the edit epoch it was published at. A drag edits the records
    /// without a new revision; the epoch tells the stage its frames changed.
    pub fn published_content(&self) -> Option<(DocumentId, u64, u64)> {
        let (stamp, _) = self.host.as_ref()?.published?;
        (self.active == Some(stamp.id) && self.matches(stamp)).then_some((stamp.id, stamp.revision, stamp.epoch))
    }
    pub fn successor(&self, id: DocumentId) -> Option<DocumentId> { self.recent.iter().copied().find(|other| *other != id) }
    pub fn neighbour(&self, step: isize) -> Option<DocumentId> {
        let at = self.tabs.iter().position(|tab| Some(tab.id) == self.active)?;
        if self.tabs.len() < 2 { return None; }
        Some(self.tabs[(at as isize + step.rem_euclid(self.tabs.len() as isize)).rem_euclid(self.tabs.len() as isize) as usize].id)
    }
    pub fn reorder(&mut self, id: DocumentId, index: usize) -> bool {
        if self.edits_locked() { return false; }
        let Some(from) = self.tabs.iter().position(|tab| tab.id == id) else { return false; };
        let to = index.min(self.tabs.len() - 1);
        if from == to { return false; }
        let tab = self.tabs.remove(from); self.tabs.insert(to, tab); true
    }
    pub fn replaceable(&self) -> bool {
        self.active().is_some_and(|tab| tab.blank && !tab.dirty() && tab.view().is_ok_and(|view| view.history.undo == 0 && view.history.redo == 0) && tab.scopes.is_empty())
    }
    fn matches(&self, stamp: Stamp) -> bool { self.get(stamp.id).is_some_and(|tab| Stamp::of(tab) == stamp) }
    fn matches_quiet(&self, stamp: Stamp) -> bool { self.matches(stamp) && self.get(stamp.id).is_some_and(|tab| tab.view().is_ok_and(|view| !view.editing)) }
    fn host(&mut self) -> Result<&mut Host, HostError> { self.host.as_mut().ok_or(HostError::NoHost) }
    fn ready(&mut self) -> Result<(), HostError> {
        let host = self.host()?;
        if host.pending.is_some() || host.prompt.is_some() || host.continue_save.is_some() || !host.flush_retired() { return Err(DocumentsError::Busy.into()); }
        Ok(())
    }

    /// Every heavy operation is queued. Refused input is returned, never decoded or dropped behind the caller's back.
    pub fn dispatch(&mut self, request: Request) -> Dispatch {
        // Save dialog replies and explicit cancellation belong to the accepted continuation.
        // Return every other payload intact: no new session work may race quit cleanup.
        if self.edits_locked() && !matches!(request, Request::Cancel(_) | Request::SaveTarget { .. }) {
            return Err((DocumentsError::Busy.into(), request));
        }
        // Validate before moving payloads. Control replies/cancel are admitted while a prompt/job is outstanding.
        let validation = match &request {
            Request::Cancel(_) | Request::Respond { .. } | Request::SaveTarget { .. } => self.host().map(|_| ()),
            _ => self.ready(),
        };
        if let Err(error) = validation { return Err((error, request)); }
        self.dispatch_ready(request)
    }

    fn dispatch_ready(&mut self, request: Request) -> Dispatch {
        match request {
            Request::Recovery(command) => self.recovery_command(&command).map_err(|error| (error, Request::Recovery(command))),
            Request::OpenDialog => Ok(Effect::OpenDialog),
            request @ (Request::OpenFile(_) | Request::OpenBytes { .. } | Request::OpenDocument { .. } | Request::New) => {
                if let Err(error) = self.can_switch() { return Err((error.into(), request)); }
                let replace = self.replaceable().then(|| self.active().map(Stamp::of)).flatten();
                let incoming_name = match &request { Request::OpenFile(target) => target.name(), Request::OpenBytes { name, .. } => name.clone(), _ => String::new() };
                let figure = ["stk", "stkz", "stykmov"].iter().any(|extension| incoming_name.rsplit('.').next().is_some_and(|value| value.eq_ignore_ascii_case(extension)));
                let importing = figure && self.active.is_some();
                if !importing && replace.is_none() && self.tabs.len() >= MAX_OPEN_PROJECTS { return Err((DocumentsError::TabLimit.into(), request)); }
                let (input, target, blank) = match request {
                    // A project file keeps its file (a provider's document too: its saves go through a kept copy).
                    Request::OpenFile(target) => (Input::File(target.clone()), Some(target).filter(|target| target.has_extension("styk")), false),
                    Request::OpenBytes { bytes, name } => {
                        if bytes.len() > import_limit(&name) { return Err((HostError::File(FileError::TooLarge), Request::OpenBytes { bytes, name })); }
                        (Input::Bytes(bytes, name), None, false)
                    }
                    Request::OpenDocument { document, name } => (Input::Tree(document, name), None, false),
                    Request::New => (Input::Tree(self.host.as_ref().map(|host| host.startup.clone()).unwrap_or(Value::Null), "Untitled animation".into()), None, true),
                    _ => return Err((HostError::Stale, request)),
                };
                let action = if figure && let Some(tab) = self.active() { Action::Import(Stamp::of(tab)) } else { Action::Open { target, blank, replace, base: self.active().map(Stamp::of) } };
                self.start_open(input, action)
            }
            Request::Save { document, save_as } => self.begin_save(document, save_as).map_err(|error| (error, Request::Save { document, save_as })),
            Request::SaveAll => self.save_next_for_all(self.active, false).map_err(|error| (error, Request::SaveAll)),
            Request::Rename { document, name } => self.rename(document, &name).map_err(|error| (error, Request::Rename { document, name })),
            Request::CloseSaved => {
                let ids: Vec<_> = self.tabs.iter().filter(|tab| Some(tab.id) != self.active && !tab.dirty()).map(|tab| tab.id).collect();
                for id in &ids { self.remove_tab(*id); }
                Ok(Effect::ClosedSaved(ids))
            }
            Request::Publish => self.begin_publication().map_err(|error| (error, Request::Publish)),
            Request::Call { document, method, args, view } => self.begin_call(document, method, args, view),
            Request::LibraryExport { document, revision, uids, tick, token } => {
                if self.active != Some(document) { return Err((DocumentsError::NotActive.into(), Request::LibraryExport { document, revision, uids, tick, token })); }
                let figure = styk_edit::export::FigureRequest { figure_type_id: None, figure_uid: None, figure_uids: uids.clone(), tick };
                let Some(host) = self.host.as_mut() else { return Err((HostError::NoHost, Request::LibraryExport { document, revision, uids, tick, token })) };
                host.start(Action::LibraryExport { token }, Input::LibraryExport { revision, figure }).map_err(|(error, _)| (error, Request::LibraryExport { document, revision, uids, tick, token }))
            }
            Request::Insert(insert) => {
                let stamp = match self.active() { Some(tab) if tab.id == insert.at.document => Stamp::of(tab), _ => return Err((DocumentsError::NotActive.into(), Request::Insert(insert))) };
                if insert.bytes.len() > import_limit(&insert.name) { return Err((HostError::File(FileError::TooLarge), Request::Insert(insert))); }
                let Some(host) = self.host.as_mut() else { return Err((HostError::NoHost, Request::Insert(insert))) };
                let Insert { bytes, name, figure_name, position, at, token } = *insert;
                host.start(Action::Insert { stamp, at: at.clone(), figure_name: figure_name.clone(), position, token }, Input::Bytes(bytes, name)).map_err(|(error, input)| match input {
                    Input::Bytes(bytes, name) => (error, Request::Insert(Box::new(Insert { bytes, name, figure_name, position, at, token }))),
                    _ => (error, Request::Publish),
                })
            }
            Request::Cancel(id) => {
                let Some(pending) = self.host.as_ref().and_then(|host| host.pending.as_ref()).filter(|pending| pending.id == id) else { return Err((HostError::Stale, Request::Cancel(id))); };
                if pending.cancel.cancel() { Ok(Effect::Cancelled(id)) } else { Ok(Effect::None) }
            }
            Request::Close(id) => self.recovery_close(recovery::CloseIntent::Close(id)).and_then(|effect| match effect { Some(effect) => Ok(effect), None => self.begin_close(id) }).map_err(|error| (error, Request::Close(id))),
            Request::Quit => self.recovery_close(recovery::CloseIntent::Quit).and_then(|effect| match effect { Some(effect) => Ok(effect), None => self.begin_quit() }).map_err(|error| (error, Request::Quit)),
            Request::Respond { prompt, choice } => self.respond(prompt, choice).map_err(|error| (error, Request::Respond { prompt, choice })),
            Request::SaveTarget { prompt, target } => self.save_target(prompt, target.clone()).map_err(|error| (error, Request::SaveTarget { prompt, target })),
            Request::EnterMovieclip { document, type_id } => self.enter_scope(document, type_id).map_err(|error| (error, Request::EnterMovieclip { document, type_id })),
            Request::LeaveMovieclip { document, save } => self.leave_scope(document, save).map_err(|error| (error, Request::LeaveMovieclip { document, save })),
        }
    }

    fn start_open(&mut self, input: Input, action: Action) -> Dispatch {
        let Some(host) = self.host.as_mut() else { return Err((HostError::NoHost, Request::New)); };
        host.start(action, input).map_err(|(error, input)| (error, match input {
            Input::Bytes(bytes, name) => Request::OpenBytes { bytes, name }, Input::File(target) => Request::OpenFile(target),
            Input::Tree(document, name) => Request::OpenDocument { document, name }, _ => Request::New,
        }))
    }

    fn begin_publication(&mut self) -> Result<Effect, HostError> {
        let Some(tab) = self.active() else { return Ok(Effect::None); };
        let stamp = Stamp::of(tab);
        let input = Input::Publish { lineage: tab.lineage(), tree: tab.records()?.clone(), revision: tab.revision(), views: tab.prepared.session.get()?.views() };
        let host = self.host()?;
        match host.start(Action::Publish(stamp), input) {
            Ok(effect) => { host.publication_needed = false; Ok(effect) }
            Err((error, input)) => { host.retired.push(Box::new(input)); Err(error) }
        }
    }

    fn begin_call(&mut self, id: DocumentId, method: String, mut args: Vec<Value>, view: Value) -> Dispatch {
        let validation = (|| {
            if self.active != Some(id) { return Err(DocumentsError::NotActive); }
            let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
            if tab.view()?.editing && method != "@vfx" { return Err(DocumentsError::FinishEdit); }
            Ok(Stamp::of(tab))
        })();
        let stamp = match validation { Ok(stamp) => stamp, Err(error) => return Err((error.into(), Request::Call { document: id, method, args, view })) };
        if method == "@vfx" && args.first().and_then(|a| a.get("method")).and_then(Value::as_str) == Some("pasteVfxClip") {
            if let Some(clipboard) = self.clipboards.get("vfxClip") {
                if let Some(call) = args.first_mut().and_then(Value::make_obj) {
                    call.set("clipboard", clipboard.value.clone());
                }
            }
        }
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else { return Err((DocumentsError::NotOpen.into(), Request::Call { document: id, method, args, view })); };
        let session = match tab.prepared.session.take() { Ok(session) => session, Err(error) => return Err((error.into(), Request::Call { document: id, method, args, view })) };
        let input = Input::Call(Box::new(CallWork { session, method, args, view, depth: stamp.depth }));
        let started = match self.host.as_mut() { Some(host) => host.start(Action::Call(stamp), input), None => Err((HostError::NoHost, input)) };
        match started {
            Ok(effect) => Ok(effect),
            Err((error, Input::Call(call))) => {
                let CallWork { session, method, args, view, .. } = *call;
                tab.prepared.session = SessionOwner::Ready(session);
                Err((error, Request::Call { document: id, method, args, view }))
            }
            Err((error, input)) => { if let Some(host) = self.host.as_mut() { host.retire(input); } Err((error, Request::Publish)) }
        }
    }

    /// `importFigure` on the session worker (D7): the session moves to the host's lane and comes back with the answer.
    fn start_import_call(&mut self, stamp: Stamp, tree: Value, position: Option<[f64; 2]>, origin: ImportOrigin) -> Result<Effect, HostError> {
        if self.active != Some(stamp.id) { return Err(DocumentsError::NotActive.into()); }
        let mut options = styk_doc::Obj::new();
        if let Some([x, y]) = position { let mut point = styk_doc::Obj::new(); point.set("x", Value::Num(x)); point.set("y", Value::Num(y)); options.set("position", Value::object(point)); }
        let tab = self.tabs.iter_mut().find(|tab| tab.id == stamp.id).ok_or(DocumentsError::NotOpen)?;
        let session = tab.prepared.session.take()?;
        let input = Input::Call(Box::new(CallWork { session, method: "importFigure".into(), args: vec![tree, Value::object(options)], view: Value::Null, depth: stamp.depth }));
        let started = match self.host.as_mut() { Some(host) => host.start(Action::ImportCall { stamp, origin }, input), None => Err((HostError::NoHost, input)) };
        match started {
            Ok(effect) => Ok(effect),
            Err((error, Input::Call(call))) => {
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) { tab.prepared.session = SessionOwner::Ready(call.session); }
                Err(error)
            }
            Err((error, input)) => { if let Some(host) = self.host.as_mut() { host.retire(input); } Err(error) }
        }
    }

    /// A Library file opened: recheck where it lands, name its sole definition, then import it on the worker.
    fn insert_opened(&mut self, stamp: Stamp, at: InsertStamp, figure_name: &str, position: Option<[f64; 2]>, token: u64, output: Output) -> Effect {
        let Output::Open(prepared) = output else {
            if let Some(host) = self.host.as_mut() { host.retired.push(Box::new(output)); }
            return Effect::InsertFailed { token, error: HostError::Stale, answer: None };
        };
        let checked = (|| {
            let tab = self.get(stamp.id).ok_or(HostError::Stale)?;
            let view = tab.view()?;
            let records = tab.records()?;
            let layer = crate::inspector::facts::active_layer(records);
            if !self.matches_quiet(stamp) || view.revision != at.revision || view.tick != at.tick || layer != at.layer {
                return Err(HostError::Edit(EditError::Invalid("errors.userLibrary.theDocumentOrInsertionFrameChangedInsertThe".into())));
            }
            let locked = records.path(&["_styk", "layers", "byId"]).and_then(|layers| layers.get(&layer)).and_then(|record| record.get("locked")).is_some_and(Value::truthy);
            if locked { return Err(HostError::Edit(EditError::Invalid("errors.userLibrary.unlockTheDestinationLayerBeforeInsertingAnAsset".into()))); }
            let mut tree = prepared.session.get().map(|session| session.report().clone())?;
            // A single-figure asset takes the library item's name (`document.figure_types[0].name = item.name`).
            if tree.get("figure_types").and_then(Value::array_len) == Some(1)
                && let Some(figure) = tree.make_obj().and_then(|root| root.get_mut("figure_types")).and_then(Value::make_arr).and_then(|figures| figures.get_mut(0)).and_then(Value::make_obj) {
                figure.set("name", Value::str(figure_name));
            }
            Ok(tree)
        })();
        if let Some(host) = self.host.as_mut() { host.retired.push(Box::new(prepared)); }
        match checked.and_then(|tree| self.start_import_call(stamp, tree, position, ImportOrigin::Library(token))) {
            Ok(effect) => effect,
            Err(error) => Effect::InsertFailed { token, error, answer: None },
        }
    }

    fn begin_save(&mut self, id: DocumentId, save_as: bool) -> Result<Effect, HostError> {
        if let Some(host) = self.host.as_mut() && host.after_save.is_none() { host.save_return = None; }
        self.interrupt_recovery(id);
        if self.recovery_writing(id) { return Err(DocumentsError::Busy.into()); }
        if self.active != Some(id) { return Err(DocumentsError::NotActive.into()); }
        // Desktop Save settles the nested editor first, giving each parent its one undo entry.
        // Changed clips are prepared by the worker; unedited scopes only exchange owners.
        if self.get(id).is_some_and(|tab| !tab.scopes.is_empty()) {
            let effect = self.leave_scope(id, true)?;
            let stamp = Stamp::of(self.get(id).ok_or(DocumentsError::NotOpen)?);
            self.host()?.continue_save = Some((stamp, save_as));
            return Ok(effect);
        }
        let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
        if tab.view()?.editing { return Err(DocumentsError::FinishEdit.into()); }
        let projects = self.host.as_ref().and_then(|host| host.projects.clone());
        if !save_as && tab.target.is_none() && let Some(folder) = projects {
            // Where projects live in the app's own storage, a first save needs no picker: the project's name, in it.
            let stem = styk_services::recovery::display_name(tab.project_name());
            return self.save_to(id, SaveTo::New { folder, stem }, false);
        }
        if save_as || tab.target.as_ref().is_none_or(FileTarget::is_read_only) {
            let (stamp, name) = (Stamp::of(tab), format!("{}.styk", tab.project_name()));
            let host = self.host()?;
            let prompt = PromptId(host.next()?);
            host.prompt = Some(Prompt::Save { id: prompt, stamp });
            return Ok(Effect::SaveDialog { prompt, document: id, name });
        }
        let target = tab.target.clone().ok_or(HostError::Stale)?;
        self.save_to(id, SaveTo::File(target), false)
    }

    fn save_to(&mut self, id: DocumentId, to: SaveTo, rename: bool) -> Result<Effect, HostError> {
        let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
        let stamp = Stamp::of(tab);
        if !tab.scopes.is_empty() || tab.view()?.editing { return Err(DocumentsError::FinishEdit.into()); }
        let copies = self.host.as_ref().and_then(|host| host.projects.clone());
        let input = Input::Save { snapshot: Box::new(tab.prepared.session.get()?.native_save_snapshot()), name: tab.project_name().to_owned(), original_first: tab.original_first(), to, copies };
        let host = self.host()?;
        host.start(Action::Save { stamp, rename }, input).map_err(|(error, input)| { host.retired.push(Box::new(input)); error })
    }

    fn save_target(&mut self, prompt: PromptId, target: Option<FileTarget>) -> Result<Effect, HostError> {
        let stamp = match self.host.as_ref().and_then(|host| host.prompt.as_ref()) { Some(Prompt::Save { id, stamp }) if *id == prompt => *stamp, _ => return Err(HostError::Stale) };
        self.host()?.prompt = None;
        if !self.matches(stamp) { self.host()?.after_save = None; return Err(HostError::Stale); }
        let Some(target) = target else {
            self.host()?.after_save = None;
            let restored = self.host()?.save_return.take();
            return Ok(match restored {
                Some(Prompt::Close { id, stamp }) => {
                    // Save may have settled movieclip scopes since this close was asked.
                    // Keep the question's identity, but answer against the current root.
                    let tab = self.get(stamp.id).ok_or(HostError::Stale)?;
                    let (stamp, name) = (Stamp::of(tab), tab.project_name().to_owned());
                    self.host()?.prompt = Some(Prompt::Close { id, stamp });
                    Effect::ConfirmClose { prompt: id, document: stamp.id, name, recovery_error: None }
                }
                Some(Prompt::Quit { id, .. }) => {
                    // Earlier documents in Save All may already have been saved.
                    let stamps = self.tabs.iter().filter(|tab| tab.dirty()).map(Stamp::of).collect();
                    let names = self.tabs.iter().filter(|tab| tab.dirty()).map(|tab| tab.project_name().to_owned()).collect();
                    self.host()?.prompt = Some(Prompt::Quit { id, stamps });
                    Effect::ConfirmQuit { prompt: id, names, recovery_error: None }
                }
                _ => Effect::None,
            });
        };
        // A file chosen in the picker: a provider's document gives the project its name, as the provider gave it.
        let result = self.save_to(stamp.id, SaveTo::File(target), true);
        if let Err(error) = &result {
            if matches!(error, HostError::Documents(DocumentsError::Busy)) { self.host()?.prompt = Some(Prompt::Save { id: prompt, stamp }); }
            else { self.host()?.after_save = None; }
        }
        result
    }

    /// Process at most one job per interface update. Large rejected results go back to the worker.
    pub fn poll(&mut self) -> Option<Effect> {
        if let Some(effect) = self.poll_recovery() { return Some(effect); }
        let host = self.host.as_mut()?;
        if !host.flush_retired() { return None; }
        let reply = host.worker.as_ref()?.take();
        if reply.is_none() {
            if host.pending.is_none() && let Some((stamp, save_as)) = host.continue_save.take() {
                if !self.matches(stamp) {
                    if let Some(host) = self.host.as_mut() { host.after_save = None; host.save_return = None; }
                    return Some(Effect::Stale(JobId(self.host.as_ref().map_or(0, |host| host.serial))));
                }
                return Some(match self.begin_save(stamp.id, save_as) {
                    Ok(effect) => effect,
                    Err(HostError::Documents(DocumentsError::Busy)) => {
                        if let Some(host) = self.host.as_mut() { host.continue_save = Some((stamp, save_as)); }
                        Effect::None
                    }
                    Err(error) => { if let Some(host) = self.host.as_mut() { host.after_save = None; host.save_return = None; } Effect::Failed { job: JobId(self.host.as_ref().map_or(0, |host| host.serial)), error } }
                });
            }
            if host.pending.is_none() && host.prompt.is_none() && host.publication_needed {
                return Some(match self.begin_publication() { Ok(effect) => effect, Err(_) => Effect::None });
            }
            return None;
        }
        let reply = reply?;
        let pending = host.pending.take()?;
        let id = reply.id;
        let import = match pending.action { Action::ImportCall { origin, .. } => Some(origin), _ => None };
        if let Action::Call(stamp) | Action::ImportCall { stamp, .. } = pending.action {
            // Reattach before reporting cancellation or a command error. The worker rolled back
            // cancelled work before returning, including history, selection and evaluation heads.
            let effect = match reply.result {
                Ok(Output::Called { session, answer, changed }) => {
                    if pending.id != id || !self.matches(stamp) {
                        if let Some(host) = self.host.as_mut() { host.retire((session, answer)); }
                        Effect::Stale(id)
                    } else if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) {
                        tab.prepared.session = SessionOwner::Ready(session);
                        if changed { tab.epoch = tab.epoch.wrapping_add(1); tab.blank = false;
                            if let Some(host) = self.host.as_mut() { host.publication_needed = true; } }
                        if pending.cancel.is_cancelled() {
                            if let Some(host) = self.host.as_mut() { host.retire(answer); }
                            Effect::Cancelled(id)
                        } else { match (answer, import) {
                            (Ok(mut answer), None) => {
                                if let Some(old) = answer.retired_clipboard.take() && let Some(host) = self.host.as_mut() { host.retire(old); }
                                if let Some((kind, _)) = &answer.clipboard && let Ok(session) = tab.prepared.session.get() && let Some(value) = session.clipboard(kind) {
                                    let old = self.clipboards.insert(kind, Clipboard { source: (stamp.id, tab.lineage()), holder: (stamp.id, tab.lineage()), value });
                                    if let Some(host) = self.host.as_mut() { host.retire_clipboard(old); }
                                    let owner = (stamp.id, tab.lineage());
                                    self.retire_old_clipboards(kind, owner);
                                }
                                Effect::Called { document: stamp.id, job: id, answer }
                            }
                            (Ok(answer), Some(ImportOrigin::Library(token))) => match &answer.result {
                                Ok(_) => Effect::Inserted { token, document: stamp.id, answer: Box::new(answer) },
                                Err(error) => Effect::InsertFailed { token, error: HostError::Edit(match error { EditError::Invalid(key) => EditError::Invalid(key.clone()), EditError::Unported(reason) => EditError::Unported(reason.clone()) }), answer: Some(Box::new(answer)) },
                            },
                            (Ok(answer), Some(ImportOrigin::Open)) => match answer.result {
                                Ok(_) => Effect::Imported(stamp.id),
                                Err(error) => Effect::Failed { job: id, error: HostError::Edit(error) },
                            },
                            (Err(error), _) => Effect::Failed { job: id, error: error.into() },
                        } }
                    } else { if let Some(host) = self.host.as_mut() { host.retire((session, answer)); } Effect::Stale(id) }
                }
                Err(error) => Effect::Failed { job: id, error },
                Ok(output) => { if let Some(host) = self.host.as_mut() { host.retire(output); } Effect::Stale(id) }
            };
            return Some(match (effect, import) {
                (Effect::Cancelled(job) | Effect::Stale(job), Some(origin @ ImportOrigin::Library(_))) => import_failed(origin, job, HostError::Stale),
                (Effect::Failed { job, error }, Some(origin)) => import_failed(origin, job, error),
                (effect, _) => effect,
            });
        }
        if let Action::LibraryExport { token } = pending.action {
            let result = match reply.result {
                _ if pending.id != id || pending.cancel.is_cancelled() => Err(HostError::Stale),
                Ok(Output::LibraryAsset(asset)) => Ok(asset),
                Ok(other) => { host.retired.push(Box::new(other)); Err(HostError::Stale) }
                Err(error) => Err(error),
            };
            return Some(Effect::LibraryExported { token, result });
        }
        let token = match pending.action { Action::Insert { token, .. } => Some(token), _ => None };
        if pending.id != id || pending.cancel.is_cancelled() {
            if let Some(token) = token { host.retired.push(Box::new(reply)); return Some(Effect::InsertFailed { token, error: HostError::Stale, answer: None }); }
            if matches!(pending.action, Action::Publish(_)) { host.published = None; host.publication_needed = self.active.is_some(); }
            host.retired.push(Box::new(reply)); host.after_save = None; host.save_return = None; host.continue_save = None;
            return Some(Effect::Cancelled(id));
        }
        let output = match reply.result {
            Ok(output) => output,
            Err(error) if token.is_some() => return token.map(|token| Effect::InsertFailed { token, error, answer: None }),
            Err(error) => { host.after_save = None; host.save_return = None; host.continue_save = None; return Some(Effect::Failed { job: id, error }); }
        };
        // An import continues on the session worker: its start is not an answer (the caller sees one Started, then the result).
        let effect = if let Action::Insert { stamp, at, figure_name, position, token } = pending.action {
            let effect = self.insert_opened(stamp, at, &figure_name, position, token, output);
            if matches!(effect, Effect::Started(_)) { return None; }
            effect
        } else {
            let chained = matches!(pending.action, Action::Import(_));
            let effect = self.complete(id, pending.action, output);
            if chained && matches!(effect, Effect::Started(_)) { return None; }
            effect
        };
        Some(effect)
    }

    fn complete(&mut self, id: JobId, action: Action, output: Output) -> Effect {
        let result = self.accept(action, output);
        match result { Ok(effect) => effect, Err((error, retired)) => {
            if let Some(host) = self.host.as_mut() { host.retired.push(retired); host.after_save = None; host.save_return = None; host.continue_save = None; }
            if matches!(error, HostError::Stale) { Effect::Stale(id) } else { Effect::Failed { job: id, error } }
        } }
    }

    fn accept(&mut self, action: Action, output: Output) -> Result<Effect, (HostError, Box<dyn Send>)> {
        match (action, output) {
            (Action::Open { target, blank, replace, base }, Output::Open(prepared)) => {
                if base.is_some_and(|stamp| !self.matches(stamp) || self.active != Some(stamp.id)) || self.active().is_some_and(|tab| tab.view().map_or(true, |view| view.editing)) { return Err((HostError::Stale, Box::new(prepared))); }
                let id = if let Some(stamp) = replace {
                    if !self.matches(stamp) || !self.replaceable() { return Err((HostError::Stale, Box::new(prepared))); }
                    self.replace_tab(stamp.id, prepared)?;
                    stamp.id
                } else { self.open(prepared).map_err(|(error, prepared)| (error.into(), Box::new(prepared) as Box<dyn Send>))? };
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) { tab.target = target; tab.blank = blank; }
                if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
                Ok(Effect::Opened(id))
            }
            (Action::Save { stamp, rename }, Output::Saved { repairs, target }) => {
                let current = self.matches(stamp) && self.get(stamp.id).is_some_and(|tab| tab.view().is_ok_and(|view| !view.editing));
                let saved_at = self.host.as_ref().map(|host| (host.clock)());
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) {
                    // A provider's document names the project as the provider named it (`Walk (1)`): the person finds it
                    // under that name. A path keeps the project's name, as today's app does after Save as.
                    if rename && target.address().is_some() && !target.stem().is_empty() { tab.prepared.name = target.stem(); }
                    tab.target = Some(target);
                    if current { tab.prepared.session.get_mut().map_err(|error| (error.into(), Box::new(()) as Box<dyn Send>))?.call_native("@markSaved", &[], &Value::Null).result.map_err(|error| (error.into(), Box::new(()) as Box<dyn Send>))?; tab.saved_at = saved_at; }
                }
                if current {
                    if let Some(recovery) = self.recovery.as_mut() && let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) { recovery.saved(tab); }
                    match self.host.as_mut().and_then(|host| host.after_save.take()) {
                        Some(AfterSave::Close(document)) => return self.finish_close(document).map_err(|error| (error, Box::new(()) as Box<dyn Send>)),
                        Some(AfterSave::All { origin, quit }) => return self.save_next_for_all(origin, quit).map_err(|error| (error, Box::new(()) as Box<dyn Send>)),
                        None => {}
                    }
                } else if let Some(host) = self.host.as_mut() { host.after_save = None; host.save_return = None; }
                Ok(Effect::Saved { document: stamp.id, current, repairs })
            }
            (Action::Publish(stamp), Output::Published(generation)) => {
                if !self.matches(stamp) || self.active != Some(stamp.id) { return Err((HostError::Stale, Box::new(()))); }
                if let Some(host) = self.host.as_mut() { host.published = Some((stamp, generation)); }
                Ok(Effect::Published { document: stamp.id, revision: stamp.revision, generation })
            }
            (Action::Import(stamp), Output::Open(prepared)) => {
                if !self.matches_quiet(stamp) { return Err((HostError::Stale, Box::new(prepared))); }
                let tree = prepared.session.get().map(|session| session.report().clone()).map_err(HostError::Documents);
                if let Some(host) = self.host.as_mut() { host.retired.push(Box::new(prepared)); }
                // The import itself runs on the session worker (D7); `Imported` follows its answer.
                tree.and_then(|tree| self.start_import_call(stamp, tree, None, ImportOrigin::Open)).map_err(|error| (error, Box::new(()) as Box<dyn Send>))
            }
            (Action::Enter { stamp, type_id }, Output::Open(mut prepared)) => {
                if !self.matches_quiet(stamp) { return Err((HostError::Stale, Box::new(prepared))); }
                let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) else { return Err((HostError::Stale, Box::new(prepared))); };
                if let Ok(session) = prepared.session.get_mut() { session.set_outer_depth(tab.scopes.len() + 1); }
                let parent = std::mem::replace(&mut tab.prepared, prepared);
                tab.scopes.push(Scope { parent, type_id }); tab.epoch = tab.epoch.wrapping_add(1);
                if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
                Ok(Effect::ScopeChanged(stamp.id))
            }
            (Action::Leave(stamp), Output::Leave { document, duration }) => {
                if !self.matches_quiet(stamp) { return Err((HostError::Stale, Box::new(document))); }
                let result = self.finish_leave(stamp.id, Some((document, duration)));
                let updated = self.get(stamp.id).map(Stamp::of);
                if let Some(host) = self.host.as_mut() && let Some((stamp, _)) = host.continue_save.as_mut() && let Some(updated) = updated { *stamp = updated; }
                result.map_err(|error| (error, Box::new(()) as Box<dyn Send>))
            }
            (Action::LastClose(stamp), Output::Open(prepared)) => {
                if !self.matches_quiet(stamp) { return Err((HostError::Stale, Box::new(prepared))); }
                self.replace_tab(stamp.id, prepared)?;
                if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == stamp.id) { tab.blank = true; }
                if let Some(host) = self.host.as_mut() { host.publication_needed = true; }
                Ok(Effect::Closed(stamp.id))
            }
            (_, output) => Err((HostError::Stale, Box::new(output))),
        }
    }

    pub(super) fn begin_close(&mut self, id: DocumentId) -> Result<Effect, HostError> {
        self.activate(id)?;
        let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
        if tab.view()?.editing { return Err(DocumentsError::FinishEdit.into()); }
        if !tab.dirty() { return self.finish_close(id); }
        let (stamp, name) = (Stamp::of(tab), tab.project_name().to_string());
        let host = self.host()?; let prompt = PromptId(host.next()?);
        host.prompt = Some(Prompt::Close { id: prompt, stamp });
        Ok(Effect::ConfirmClose { prompt, document: id, name, recovery_error: None })
    }
    fn finish_close(&mut self, id: DocumentId) -> Result<Effect, HostError> {
        if self.tabs.len() == 1 {
            let stamp = Stamp::of(self.get(id).ok_or(DocumentsError::NotOpen)?);
            let host = self.host()?;
            let input = Input::Tree(host.startup.clone(), "Untitled animation".into());
            return host.start(Action::LastClose(stamp), input).map_err(|(error, input)| { host.retired.push(Box::new(input)); error });
        }
        self.remove_tab(id);
        Ok(Effect::Closed(id))
    }
    fn remove_tab(&mut self, id: DocumentId) {
        let Some(at) = self.tabs.iter().position(|tab| tab.id == id) else { return; };
        if self.active == Some(id) { self.active = self.successor(id); }
        let mut tab = self.tabs.remove(at); self.recent.retain(|other| *other != id);
        self.interrupt_recovery(id);
        if let Some(recovery) = self.recovery.as_mut() { recovery.release(&mut tab.recovery); }
        if let Some(host) = self.host.as_mut() { host.retired.push(Box::new(tab)); host.publication_needed = self.active.is_some(); }
    }
    fn replace_tab(&mut self, id: DocumentId, prepared: PreparedDocument) -> Result<(), (HostError, Box<dyn Send>)> {
        let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) else { return Err((HostError::Stale, Box::new(prepared))); };
        let old = std::mem::replace(&mut tab.prepared, prepared);
        let scopes = std::mem::take(&mut tab.scopes);
        if let Some(recovery) = self.recovery.as_mut() { recovery.release(&mut tab.recovery); }
        tab.target = None; tab.saved_at = None; tab.blank = false; tab.epoch = tab.epoch.wrapping_add(1);
        if let Some(host) = self.host.as_mut() { host.retired.push(Box::new((old, scopes))); }
        Ok(())
    }
    pub(super) fn begin_quit(&mut self) -> Result<Effect, HostError> {
        self.can_switch()?;
        let stamps: Vec<Stamp> = self.tabs.iter().filter(|tab| tab.dirty()).map(Stamp::of).collect();
        if stamps.is_empty() { return Ok(self.finish_quit()); }
        let names = self.tabs.iter().filter(|tab| tab.dirty()).map(|tab| tab.project_name().to_string()).collect();
        let host = self.host()?; let prompt = PromptId(host.next()?);
        host.prompt = Some(Prompt::Quit { id: prompt, stamps });
        Ok(Effect::ConfirmQuit { prompt, names, recovery_error: None })
    }
    fn respond(&mut self, prompt: PromptId, choice: CloseChoice) -> Result<Effect, HostError> {
        let matched = match self.host.as_ref().and_then(|host| host.prompt.as_ref()) {
            Some(Prompt::Close { id, .. } | Prompt::Quit { id, .. }) => *id == prompt, _ => false,
        };
        if !matched { return Err(HostError::Stale); }
        let question = self.host()?.prompt.take().ok_or(HostError::Stale)?;
        if choice == CloseChoice::Cancel { self.host()?.after_save = None; self.host()?.save_return = None; return Ok(Effect::None); }
        self.host()?.save_return = (choice == CloseChoice::Save).then(|| question.clone());
        match question {
            Prompt::Close { stamp, .. } => {
                if !self.matches(stamp) { return Err(HostError::Stale); }
                if choice == CloseChoice::RetryRecovery {
                    return self.recovery_close(recovery::CloseIntent::Close(stamp.id)).map(|effect| effect.unwrap_or(Effect::None));
                }
                let result = if choice == CloseChoice::Discard { self.finish_close(stamp.id) } else {
                    self.host()?.after_save = Some(AfterSave::Close(stamp.id)); self.begin_save(stamp.id, false)
                };
                if let Err(error) = &result {
                    let host = self.host()?; host.after_save = None; host.save_return = None;
                    if matches!(error, HostError::Documents(DocumentsError::Busy)) { host.prompt = Some(Prompt::Close { id: prompt, stamp }); }
                }
                result
            }
            Prompt::Quit { stamps, .. } => {
                if stamps.iter().any(|stamp| !self.matches(*stamp)) || self.tabs.iter().filter(|tab| tab.dirty()).count() != stamps.len() { return Err(HostError::Stale); }
                if choice == CloseChoice::RetryRecovery {
                    return self.recovery_close(recovery::CloseIntent::Quit).map(|effect| effect.unwrap_or(Effect::None));
                }
                let result = if choice == CloseChoice::Discard { Ok(self.finish_quit()) } else { self.save_next_for_all(self.active, true) };
                if matches!(result, Err(HostError::Documents(DocumentsError::Busy))) { self.host()?.prompt = Some(Prompt::Quit { id: prompt, stamps }); }
                result
            }
            _ => Err(HostError::Stale),
        }
    }
    fn save_next_for_all(&mut self, origin: Option<DocumentId>, quit: bool) -> Result<Effect, HostError> {
        let next = self.tabs.iter().filter(|tab| Some(tab.id) != origin).chain(self.tabs.iter().filter(|tab| Some(tab.id) == origin)).find(|tab| tab.dirty()).map(|tab| tab.id);
        let Some(next) = next else { if let Some(origin) = origin { self.activate(origin)?; } return Ok(if quit { self.finish_quit() } else { Effect::SavedAll }); };
        self.activate(next)?;
        self.host()?.after_save = Some(AfterSave::All { origin, quit });
        let result = self.begin_save(next, false);
        if result.is_err() { self.host()?.after_save = None; }
        result
    }

    fn rename(&mut self, id: DocumentId, name: &str) -> Result<Effect, HostError> {
        self.activate(id)?;
        self.call(id, "@touch", &[], &Value::Null)?.result?;
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id).ok_or(DocumentsError::NotOpen)?;
        tab.prepared.name = if name.trim().is_empty() { "Untitled".to_string() } else { name.trim().to_string() };
        Ok(Effect::Renamed(id))
    }

    fn enter_scope(&mut self, id: DocumentId, type_id: f64) -> Result<Effect, HostError> {
        self.can_switch()?;
        if self.active != Some(id) { return Err(DocumentsError::NotActive.into()); }
        let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
        let stamp = Stamp::of(tab);
        let (document, name) = tab.prepared.session.get()?.movieclip_document(type_id)?;
        let host = self.host()?;
        host.start(Action::Enter { stamp, type_id }, Input::Tree(document, name)).map_err(|(error, input)| { host.retired.push(Box::new(input)); error })
    }
    fn leave_scope(&mut self, id: DocumentId, save: bool) -> Result<Effect, HostError> {
        self.can_switch()?;
        if self.active != Some(id) { return Err(DocumentsError::NotActive.into()); }
        let tab = self.get(id).ok_or(DocumentsError::NotOpen)?;
        if tab.scopes.is_empty() { return Ok(Effect::None); }
        if !save || !tab.view()?.dirty { return self.finish_leave(id, None); }
        let stamp = Stamp::of(tab); let tree = tab.records()?.clone();
        let host = self.host()?;
        host.start(Action::Leave(stamp), Input::Leave { tree }).map_err(|(error, input)| { host.retired.push(Box::new(input)); error })
    }
    fn finish_leave(&mut self, id: DocumentId, edited: Option<(Value, f64)>) -> Result<Effect, HostError> {
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id).ok_or(DocumentsError::NotOpen)?;
        let scope = tab.scopes.last_mut().ok_or(HostError::Stale)?;
        if let Some((document, duration)) = edited {
            scope.parent.session.get_mut()?.call_native("publishMovieclipEdit", &[Value::Num(scope.type_id), document, Value::Num(duration)], &Value::Null).result?;
        }
        let scope = tab.scopes.pop().ok_or(HostError::Stale)?;
        let retired = std::mem::replace(&mut tab.prepared, scope.parent); tab.epoch = tab.epoch.wrapping_add(1);
        if let Some(host) = self.host.as_mut() { host.retired.push(Box::new(retired)); host.publication_needed = true; }
        Ok(Effect::ScopeChanged(id))
    }
}

impl Documents {
    /// Abandon outstanding work on terminal session end, using normal asynchronous
    /// teardown. No cleanup command runs and no worker is joined on this thread.
    pub(crate) fn stop_preserving_recovery(&mut self) {
        if let Some(recovery) = self.recovery.take() { recovery.stop(); }
        if let Some(mut host) = self.host.take() {
            if let Some(pending) = host.pending.take() { pending.cancel.cancel(); }
            if let Some(worker) = host.worker.take() {
                // The options go too: the worker holds the other reference to them, so the services they own (the files service,
                // whose drop may wait on its own work) are let go on the worker whichever of the two finishes last.
                worker.shutdown(Box::new((std::mem::take(&mut self.tabs), std::mem::take(&mut self.clipboards), std::mem::take(&mut host.retired), host.startup, host.options)));
            }
        }
        self.active = None;
    }
}

impl Drop for Documents {
    fn drop(&mut self) { self.stop_preserving_recovery(); }
}

#[cfg(test)]
mod close_wiring_regression {
    use super::*;
    use styk_services::{ManualSpawner, files::fake::MemoryFiles};
    #[test]
    fn refused_save_answer_keeps_the_core_prompt() {
        let startup = include_bytes!("../../../../tests/edit/startup.document.json");
        let engine = Engine::new(|| 0.0, styk_engine::Budgets::for_device(None));
        let prepared = PreparedDocument::open_bytes(&engine, Arc::from(startup.as_slice()), "Project.styk", &|| false).unwrap();
        let mut documents = Documents::new();
        documents.attach_host(HostOptions { engine, spawner: Arc::new(ManualSpawner::default()), files: Arc::new(MemoryFiles::default()), startup: styk_doc::json::parse(startup).unwrap(), clock: Arc::new(|| 0.0), notify: Arc::new(|| {}) }).unwrap();
        let id = documents.open(prepared).map_err(|(e, _)| e).unwrap();
        documents.tabs[0].target = Some(FileTarget::new("Project.styk"));
        documents.call(id, "setFPS", &[Value::Num(30.0)], &Value::Null).unwrap().result.unwrap();
        // Publication does not block the close prompt, but the single document lane refuses Save.
        assert!(matches!(documents.dispatch(Request::Publish), Ok(Effect::Started(_))));
        let prompt = documents.begin_quit().unwrap();
        let mut core = crate::app::Core::new(documents);
        core.document_effect(&prompt);
        core.dispatch(crate::commands::Command::Recovery(crate::recovery::model::Event::Respond(crate::recovery::model::Choice::Save)));
        assert!(core.recovery().closing().is_some(), "Busy must not consume the visible prompt");
        assert!(matches!(core.documents.host.as_ref().unwrap().prompt, Some(Prompt::Quit { .. })));
        assert!(!core.documents.edits_locked(), "a refused answer never acquired the fence");
        core.documents.call(id, "setFPS", &[Value::Num(31.0)], &Value::Null).unwrap().result.unwrap();
    }

    struct Threads;
    impl styk_services::Spawner for Threads {
        fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
            std::thread::Builder::new().name(name.into()).spawn(job).map(|_| ()).map_err(|e| styk_services::SpawnError(e.to_string()))
        }
    }
    fn saving_core(files: Arc<MemoryFiles>, notify: Arc<dyn Fn() + Send + Sync>) -> crate::app::Core {
        let startup = include_bytes!("../../../../tests/edit/startup.document.json");
        let engine = Engine::new(|| 0.0, styk_engine::Budgets::for_device(None));
        let prepared = PreparedDocument::open_bytes(&engine, Arc::from(startup.as_slice()), "Project.styk", &|| false).unwrap();
        let mut documents = Documents::new();
        documents.attach_host(HostOptions { engine, spawner: Arc::new(Threads), files, startup: styk_doc::json::parse(startup).unwrap(), clock: Arc::new(|| 0.0), notify }).unwrap();
        let id = documents.open(prepared).map_err(|(e, _)| e).unwrap();
        documents.tabs[0].target = Some(FileTarget::new("Project.styk"));
        documents.call(id, "setFPS", &[Value::Num(30.0)], &Value::Null).unwrap().result.unwrap();
        crate::app::Core::new(documents)
    }
    #[test]
    fn saving_a_read_only_share_asks_for_a_destination_and_cancel_keeps_the_edit() {
        let files = Arc::new(MemoryFiles::default());
        let mut core = saving_core(files, Arc::new(|| {}));
        let documents = &mut core.documents;
        let id = documents.active().unwrap().id();
        let original = FileTarget::content("content://shared/99", "Project.styk").read_only();
        documents.tabs[0].target = Some(original.clone());
        let Effect::SaveDialog { prompt, document, .. } = documents.begin_save(id, false).unwrap() else { panic!("no Save As prompt") };
        assert_eq!(document, id);
        documents.save_target(prompt, None).unwrap();
        let tab = documents.active().unwrap();
        assert_eq!(tab.target(), Some(&original));
        assert!(tab.dirty() && tab.target().unwrap().is_read_only());
        assert!(documents.host.as_ref().unwrap().pending.is_none());
    }

    #[test]
    fn failed_or_cancelled_save_releases_quit_intent_and_edit_fence_preserving_work() {
        use styk_services::files::fake::Failure;
        for failure in [Failure::ReadOnly, Failure::Full, Failure::CancelBeforeCommit] {
            let files = Arc::new(MemoryFiles::default());
            let target = FileTarget::new("Project.styk");
            files.put(target.clone(), Arc::from(b"previous complete file".as_slice()));
            files.fail(failure);
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            let mut core = saving_core(files.clone(), Arc::new(move || { let _ = send.try_send(()); }));
            core.request_quit();
            core.dispatch(crate::commands::Command::Recovery(crate::recovery::model::Event::Respond(crate::recovery::model::Choice::Save)));
            receive.recv_timeout(std::time::Duration::from_secs(15)).unwrap();
            let answer = core.documents.poll().expect("the real worker notified its answer");
            assert!(matches!(answer, Effect::Cancelled(_) | Effect::Failed { .. }), "{answer:?}");
            core.document_effect(&answer);
            assert!(!core.documents.edits_locked());
            let id = core.documents.active().unwrap().id();
            core.documents.call(id, "setFPS", &[Value::Num(31.0)], &Value::Null).unwrap().result.unwrap();
            assert!(core.documents.active().unwrap().dirty());
            assert_eq!(&*files.get(&target).unwrap(), b"previous complete file");
            core.request_quit();
            assert!(core.recovery().closing().is_some(), "a failed or cancelled save must allow a fresh quit");
        }
    }
    /// A save of a document opening would refuse, where nothing mends what it refuses, fails with the engine's reason and
    /// writes nothing: the file on disk stays as it was (the engine refuses such a save; it never writes it with a warning).
    #[test]
    fn a_save_opening_would_refuse_fails_and_leaves_the_file() {
        // The engine's own case (`styk-engine/tests/save_openable.rs`): a movieclip whose retained scene has a layer timeline
        // with a broken counter.
        fn at<'a>(value: &'a mut Value, key: &str) -> &'a mut Value { value.make_obj().unwrap().get_mut(key).unwrap() }
        let document = styk_doc::json::parse(include_bytes!("../../../../tests/edit/sheet-movieclip.document.json")).unwrap();
        let state = r#"{"layerTimeline":true,"propertyChannels":true,"tick":0,"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"layer-1","nextFrameIdentity":100,"nextUid":60}"#;
        let mut session = styk_edit::session::Session::start(document, state).unwrap();
        let view = r#"{"tick":0,"frameIndex":0,"selectedUid":1,"selectedUids":[1],"selectedJoint":-1,"activeLayerId":"layer-1","draws":[],"drawPool":false}"#;
        let answer = styk_doc::json::parse(session.call("createMovieclip", r#"[{"start":0,"end":3}]"#, view).as_bytes()).unwrap();
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{answer:?}");
        let mut tree = session.report().clone();
        let figures = at(&mut tree, "figure_types").make_arr().unwrap();
        let clip = figures.iter_mut().filter(|figure| figure.path(&["_styk", "movieclip"]).is_some()).last().unwrap();
        let source = at(at(at(at(at(at(clip, "_styk"), "movieclip"), "document"), "_styk"), "movieclipSource"), "document");
        at(at(source, "_styk"), "layerSheet").make_obj().unwrap().set("nextId", Value::Num(0.0));

        let files = Arc::new(MemoryFiles::default());
        let target = FileTarget::new("Project.styk");
        files.put(target.clone(), Arc::from(b"previous complete file".as_slice()));
        let options = HostOptions {
            engine: Engine::new(|| 0.0, styk_engine::Budgets::for_device(None)), spawner: Arc::new(ManualSpawner::default()), files: files.clone(),
            startup: styk_doc::json::parse(include_bytes!("../../../../tests/edit/startup.document.json")).unwrap(), clock: Arc::new(|| 0.0), notify: Arc::new(|| {}),
        };
        let work = Work { id: JobId(1), cancel: Cancel::new(), input: Input::Save { snapshot: Box::new(move || tree), name: "Project".into(), original_first: false, to: SaveTo::File(target.clone()), copies: None } };
        let reply = execute(&options, work);
        assert!(matches!(&reply.result, Err(HostError::Save(error)) if matches!(&**error, SaveError::Refused(key) if key.starts_with("errors.layerSheet."))), "{:?}", reply.result.as_ref().err());
        assert_eq!(&*files.get(&target).unwrap(), b"previous complete file", "nothing replaced the file");
    }

    /// A refused save of an open project (the same document as above, in a tab) is a failed save: the file on disk, the
    /// project's recovery copy (removed only once a save lands) and its unsaved changes stay as they were.
    #[test]
    fn a_refused_save_leaves_the_file_the_recovery_copy_and_the_unsaved_project() {
        use std::sync::Mutex;
        use styk_services::recovery::{Recovery, RecoveryCopy, RecoveryError, RecoveryFuture, Record, Slot};
        #[derive(Default)]
        struct Shelf { copies: Mutex<Vec<(Slot, Vec<u8>)>>, serial: Mutex<u64> }
        struct Store(Arc<Shelf>);
        struct Copy(Arc<Shelf>, Slot);
        impl Recovery for Store {
            fn list<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Vec<Record>> { Box::pin(async { Ok(Vec::new()) }) }
            fn create<'a>(&'a self, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> { Box::pin(async move {
                let mut serial = self.0.serial.lock().unwrap(); *serial += 1;
                Ok(Arc::new(Copy(self.0.clone(), Slot::named(&format!("00000000-0000-4000-8000-{:012x}", *serial)).unwrap())) as Arc<dyn RecoveryCopy>)
            }) }
            fn claim<'a>(&'a self, _: &'a Record, _: &'a Cancel) -> RecoveryFuture<'a, Arc<dyn RecoveryCopy>> { Box::pin(async { Err(RecoveryError::Missing) }) }
        }
        impl RecoveryCopy for Copy {
            fn slot(&self) -> &Slot { &self.1 }
            fn read<'a>(&'a self, _: &'a Record, _: usize, _: &'a Cancel) -> RecoveryFuture<'a, Arc<[u8]>> { Box::pin(async { Err(RecoveryError::Missing) }) }
            fn write<'a>(&'a self, _: Option<&'a Record>, bytes: &'a [u8], name: &'a str, _: &'a Cancel) -> RecoveryFuture<'a, Record> { Box::pin(async move {
                let mut copies = self.0.copies.lock().unwrap(); copies.retain(|(slot, _)| *slot != self.1); copies.push((self.1.clone(), bytes.to_vec()));
                Ok(Record { slot: self.1.clone(), name: name.into(), saved_at: String::new(), size: bytes.len(), version: [0; 32], read_only: false, selection: None })
            }) }
            fn remove<'a>(&'a self, _: &'a Record, _: &'a Cancel) -> RecoveryFuture<'a, ()> { Box::pin(async move { self.0.copies.lock().unwrap().retain(|(slot, _)| *slot != self.1); Ok(()) }) }
        }
        fn at<'a>(value: &'a mut Value, key: &str) -> &'a mut Value { value.make_obj().unwrap().get_mut(key).unwrap() }
        #[track_caller]
        fn until(documents: &mut Documents, wanted: impl Fn(&Effect) -> bool) -> Effect {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                if let Some(effect) = documents.poll() && wanted(&effect) { return effect; }
                assert!(std::time::Instant::now() < deadline, "no answer"); std::thread::yield_now();
            }
        }
        let startup = include_bytes!("../../../../tests/edit/startup.document.json");
        let engine = Engine::new(|| 0.0, styk_engine::Budgets::for_device(None));
        let prepared = PreparedDocument::open_bytes(&engine, Arc::from(startup.as_slice()), "Project.styk", &|| false).unwrap();
        let files = Arc::new(MemoryFiles::default());
        let target = FileTarget::new("Project.styk");
        files.put(target.clone(), Arc::from(b"previous complete file".as_slice()));
        let mut documents = Documents::new();
        documents.attach_host(HostOptions { engine, spawner: Arc::new(Threads), files: files.clone(), startup: styk_doc::json::parse(startup).unwrap(), clock: Arc::new(|| 0.0), notify: Arc::new(|| {}) }).unwrap();
        let id = documents.open(prepared).map_err(|(e, _)| e).unwrap();
        documents.tabs[0].target = Some(target.clone());
        documents.call(id, "setFPS", &[Value::Num(30.0)], &Value::Null).unwrap().result.unwrap();
        let shelf = Arc::new(Shelf::default());
        documents.attach_recovery(Arc::new(Store(shelf.clone())), Arc::new(styk_services::FixedClock::new())).unwrap();
        until(&mut documents, |effect| matches!(effect, Effect::Recovery(recovery::Event::Listed)));
        #[track_caller]
        fn send(documents: &mut Documents, mut request: Request) -> Effect {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                match documents.dispatch(request) {
                    Ok(effect) => return effect,
                    Err((HostError::Documents(DocumentsError::Busy), back)) => { request = back; documents.poll(); std::thread::yield_now(); }
                    Err((error, _)) => panic!("{error}"),
                }
                assert!(std::time::Instant::now() < deadline, "the documents host stayed busy");
            }
        }
        send(&mut documents, Request::Recovery(recovery::Command::Checkpoint));
        until(&mut documents, |effect| matches!(effect, Effect::Recovery(recovery::Event::Written { current: true, .. })));
        let copy = shelf.copies.lock().unwrap().clone();
        assert_eq!(copy.len(), 1, "the project has its copy");

        // The project in the tab becomes one opening would refuse (a movieclip's retained scene with a broken layer counter, the
        // engine's own case), with unsaved changes.
        let document = styk_doc::json::parse(include_bytes!("../../../../tests/edit/sheet-movieclip.document.json")).unwrap();
        let state = r#"{"layerTimeline":true,"propertyChannels":true,"tick":0,"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"layer-1","nextFrameIdentity":100,"nextUid":60}"#;
        let view = r#"{"tick":0,"frameIndex":0,"selectedUid":1,"selectedUids":[1],"selectedJoint":-1,"activeLayerId":"layer-1","draws":[],"drawPool":false}"#;
        let mut session = styk_edit::session::Session::start(document, state).unwrap();
        session.call("createMovieclip", r#"[{"start":0,"end":3}]"#, view);
        let mut tree = session.report().clone();
        let figures = at(&mut tree, "figure_types").make_arr().unwrap();
        let clip = figures.iter_mut().filter(|figure| figure.path(&["_styk", "movieclip"]).is_some()).last().unwrap();
        let source = at(at(at(at(at(at(clip, "_styk"), "movieclip"), "document"), "_styk"), "movieclipSource"), "document");
        at(at(source, "_styk"), "layerSheet").make_obj().unwrap().set("nextId", Value::Num(0.0));
        let mut session = styk_edit::session::Session::start(tree, state).unwrap();
        let answer = styk_doc::json::parse(session.call("setFPS", "[31]", view).as_bytes()).unwrap();
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{answer:?}");
        let parked = std::mem::replace(&mut documents.tabs[0].prepared.session, SessionOwner::Ready(Box::new(session)));
        assert!(documents.active().unwrap().dirty());

        assert!(matches!(send(&mut documents, Request::Save { document: id, save_as: false }), Effect::Started(_)));
        let Effect::Failed { error, .. } = until(&mut documents, |effect| matches!(effect, Effect::Failed { .. } | Effect::Saved { .. })) else { panic!("the save was written") };
        assert!(matches!(&error, HostError::Save(error) if matches!(&**error, SaveError::Refused(key) if key.starts_with("errors.layerSheet."))), "{error:?}");
        assert_eq!(&*files.get(&target).unwrap(), b"previous complete file", "the file on disk is as it was");
        for _ in 0..50 { documents.poll(); std::thread::yield_now(); }
        assert_eq!(*shelf.copies.lock().unwrap(), copy, "the recovery copy is as it was");
        assert!(documents.tabs[0].recovery.holds_copy(), "the project still owns its copy");
        assert!(documents.active().unwrap().dirty(), "the changes are still unsaved");
        assert_eq!(documents.active().unwrap().target(), Some(&target));
        drop(parked);
    }

    #[test]
    fn stale_response_retires_the_invalid_prompt_and_allows_a_fresh_quit() {
        let mut core = saving_core(Arc::new(MemoryFiles::default()), Arc::new(|| {}));
        core.request_quit();
        let id = core.documents.active().unwrap().id();
        core.documents.call(id, "setFPS", &[Value::Num(31.0)], &Value::Null).unwrap().result.unwrap();
        core.dispatch(crate::commands::Command::Recovery(crate::recovery::model::Event::Respond(crate::recovery::model::Choice::Discard)));
        assert!(core.recovery().closing().is_none(), "K-doc consumed the stale prompt; the interface must retire it too");
        assert!(core.documents.active().unwrap().dirty());
        core.request_quit();
        assert!(core.recovery().closing().is_some());
    }

    #[test]
    fn session_end_deadline_is_fixed_while_busy_and_terminal_after_expiry() {
        use std::time::Duration;
        use styk_services::{Clock, FixedClock};
        use crate::commands::Effect as CoreEffect;
        let startup = include_bytes!("../../../../tests/edit/startup.document.json");
        let mut documents = Documents::new();
        documents.attach_host(HostOptions {
            engine: Engine::new(|| 0.0, styk_engine::Budgets::for_device(None)),
            spawner: Arc::new(ManualSpawner::default()), files: Arc::new(MemoryFiles::default()),
            startup: styk_doc::json::parse(startup).unwrap(), clock: Arc::new(|| 0.0), notify: Arc::new(|| {}),
        }).unwrap();
        assert!(matches!(documents.dispatch(Request::New), Ok(Effect::Started(_))));
        let mut core = crate::app::Core::new(documents);
        let clock = FixedClock::new();
        let budget = Duration::from_secs(5); // A supplied platform budget, never a wall-clock sleep.
        core.request_session_end(clock.now(), budget);
        assert_eq!(core.session_end_deadline(), Some(budget));
        clock.advance(budget - Duration::from_millis(1));
        core.request_session_end(clock.now(), budget);
        assert_eq!(core.session_end_deadline(), Some(budget), "Busy and repeated queries cannot extend it");
        assert!(core.session_end_tick(clock.now()).is_empty());
        clock.advance(Duration::from_millis(1));
        assert!(matches!(core.session_end_tick(clock.now()).as_slice(), [CoreEffect::SessionCheckpointFinished, CoreEffect::QuitReady]));
        assert!(core.session_end_expired()); assert_eq!(core.session_end_deadline(), None);
        assert!(core.documents.poll().is_none());
        assert!(core.session_end_tick(clock.now()).is_empty());
        assert!(core.document_effect(&Effect::QuitReady).is_empty());
        assert!(core.request_session_end(clock.now(), budget).is_empty());
        assert!(core.documents_progress().is_empty());
    }
}
