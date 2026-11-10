//! The host: the application core started on the platform's services, with the one loop every front end needs.
//!
//! A front end (any toolkit) owns a [`Host`] on its interface thread and does three things:
//!
//! 1. turns input into [`Command`]s and calls [`Host::send`];
//! 2. calls [`Host::frame`] once per drawn frame, and whenever [`Host::progress`] wakes it;
//! 3. reads the core's view models (`host.core.timeline().model()`, `host.core.inspector()`, `host.stage()`) and
//!    draws them.
//!
//! Nothing here names a toolkit, and nothing here touches the person's folders: recovery and settings storage are
//! attached only when the front end hands them in ([`Options`]).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use styk_core::app::Core;
use styk_core::commands::{Command, Effect, Notice};
use styk_core::documents::{DocumentId, Documents, DocumentsError, Effect as Opened, HostError, HostOptions, Request};
use styk_core::engine::{Budgets, Engine, json};
use styk_core::stage::{Progress, Surface};
use styk_services::Spawner;
use styk_services::clock::Clock;
use styk_services::files::FileTarget;

/// The document a new tab starts from, until the native startup document has an owner.
const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");

/// What a front end may attach. The default attaches nothing that writes outside the documents the person opens.
#[derive(Default)]
pub struct Options {
    /// Where this window keeps its recovery copies. `None`: no recovery.
    pub recovery: Option<Arc<dyn styk_services::recovery::Recovery>>,
    /// Where settings are kept. `None`: settings live for the run only.
    pub storage: Option<Arc<dyn styk_services::storage::Storage>>,
    /// The folder My library keeps its files in. `None`: no library (the Library panel says it is unavailable). A front
    /// end passes the person's folder only when it means to; agents and tests pass a scratch folder.
    pub library: Option<PathBuf>,
}

/// The running application, without a window.
pub struct Host {
    /// The application core. Read its view models; change it only through [`Host::send`].
    pub core: Core,
    progress: Arc<Progress>,
    clock: Arc<dyn Clock>,
    requests: VecDeque<Request>,
    busy: bool,
    opened: Vec<DocumentId>,
    notices: Vec<Notice>,
    failures: Vec<String>,
    quit: bool,
}

impl Host {
    /// Starts the core: the document host and its worker, the frame scheduler, the timeline and the tools.
    pub fn start(options: Options) -> Result<Host, String> {
        let clock: Arc<dyn Clock> = Arc::new(styk_platform::clock::SystemClock::new());
        let spawner: Arc<dyn Spawner> = Arc::new(styk_platform::spawn::ThreadSpawner);
        let source = clock.clone();
        let engine_clock: Arc<dyn Fn() -> f64 + Send + Sync> = Arc::new(move || source.now().as_secs_f64() * 1000.0);
        let progress = Progress::new();
        let mut documents = Documents::new();
        let startup = json::parse(STARTUP).map_err(|error| format!("the startup document: {error:?}"))?;
        documents
            .attach_host(HostOptions {
                engine: Engine::with_clock(engine_clock.clone(), Budgets::for_device(None)),
                spawner: spawner.clone(),
                files: Arc::new(styk_platform::files::LocalFiles),
                startup,
                clock: engine_clock.clone(),
                notify: progress.wake(),
            })
            .map_err(|error| format!("the document host did not start: {error}"))?;
        if let Some(store) = options.recovery {
            documents.attach_recovery(store, clock.clone()).map_err(|error| format!("recovery did not start: {error}"))?;
        }
        let mut core = Core::new(documents);
        core.start_runtime(spawner.clone(), clock.clone(), progress.clone()).map_err(|error| error.to_string())?;
        // The VFX panel's services: new effect identities and variations, and its presets (kept only where storage is
        // attached; without it the presets live for the run).
        core.start_vfx_services(spawner.as_ref(), Arc::new(styk_platform::random::PlatformRandom), options.storage.clone(), Arc::new(styk_platform::clock::SystemWallClock::default()), "en".to_string(), progress.wake())
            .map_err(|error| error.to_string())?;
        if let Some(root) = options.library.clone() {
            let services = styk_core::library::lanes::Services { root, files: Arc::new(styk_platform::files::LocalFiles), images: Arc::new(styk_platform::images::LocalImages), clock: engine_clock.clone(), reveal: Arc::new(styk_platform::shell::LocalReveal) };
            core.start_library(services).map_err(|error| error.to_string())?;
        }
        if let Some(storage) = options.storage {
            core.start_settings(spawner.as_ref(), storage, progress.wake()).map_err(|error| error.to_string())?;
        }
        Ok(Host { core, progress, clock, requests: VecDeque::new(), busy: false, opened: Vec::new(), notices: Vec::new(), failures: Vec::new(), quit: false })
    }

    /// The application clock, in milliseconds.
    pub fn now(&self) -> u64 {
        self.clock.now().as_millis() as u64
    }

    /// Workers wake this when they have something: poll it or wait on it, then call [`Host::frame`].
    pub fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }

    /// The active document's stage, once it has one.
    pub fn stage(&self) -> Option<Arc<Surface>> {
        self.core.stage()
    }

    /// Queues a project file to open. Opens run one at a time, in order.
    pub fn open(&mut self, file: PathBuf) {
        self.requests.push_back(Request::OpenFile(FileTarget::new(file)));
        self.progress.notify();
    }

    /// The documents in the order they opened.
    pub fn opened(&self) -> &[DocumentId] {
        &self.opened
    }

    /// Whether the core answered a quit: the front end closes its window.
    pub fn quit(&self) -> bool {
        self.quit
    }

    /// The messages for the person since the last call.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// What failed since the last call (an open that was refused), in plain words.
    pub fn take_failures(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failures)
    }

    /// Runs one command and brings the views in line.
    pub fn send(&mut self, command: Command) {
        let mut effects = self.core.dispatch(command);
        effects.extend(self.core.refresh());
        self.absorb(effects);
    }

    /// One turn of the loop: finished document work is taken, the next open starts, and every owner gets its wake.
    /// Never blocks.
    pub fn frame(&mut self) {
        if let Some(effect) = self.core.poll_document() {
            let effects = self.core.document_effect(&effect);
            self.absorb(effects);
            match effect {
                Opened::Opened(id) => {
                    self.busy = false;
                    self.opened.push(id);
                    self.send(Command::Activate(id));
                }
                Opened::Failed { error, .. } => {
                    self.busy = false;
                    self.failures.push(error.to_string());
                }
                Opened::Stale(_) | Opened::Cancelled(_) => self.busy = false,
                Opened::None => {}
                _ => self.progress.notify(),
            }
        }
        let effects = self.core.documents_progress();
        self.absorb(effects);
        if !self.busy
            && let Some(request) = self.requests.pop_front()
        {
            match self.core.dispatch_document(request) {
                Ok(effect) => {
                    self.busy = matches!(effect, Opened::Started(_));
                    let effects = self.core.document_effect(&effect);
                    self.absorb(effects);
                    self.progress.notify();
                }
                Err((HostError::Documents(DocumentsError::Busy), request)) => self.requests.push_front(request),
                Err((error, _)) => self.failures.push(error.to_string()),
            }
        }
        let now = self.now();
        self.send(Command::Wake { now });
    }

    fn absorb(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Notice(notice) => self.notices.push(notice),
                Effect::QuitReady => self.quit = true,
                Effect::PollDocuments => self.progress.notify(),
                // The timeline answers every wake with a frame request. A front end draws when a view model changed or
                // a worker woke it, so the request carries nothing new: waking on it would spin the loop at rest.
                Effect::RequestFrame => {}
                _ => {}
            }
        }
    }
}
