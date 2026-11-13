//! The host: the application core started on the platform's services, with the one loop every front end needs.
//!
//! A front end (any toolkit) owns a [`Host`] on its interface thread and does three things:
//!
//! 1. turns input into [`Command`]s and calls [`Host::send`] (the band's own events go to [`Host::shell`]);
//! 2. calls [`Host::frame`] once per drawn frame, and whenever [`Host::progress`] wakes it;
//! 3. reads the core's view models (`host.core.timeline().model()`, `host.core.inspector()`, `host.stage()`,
//!    `host.shell()`, `host.core.overlays()`) and draws them.
//!
//! What the core asks of the window comes back as plain requests the front end carries out without waiting: a file
//! picker ([`Host::take_dialogs`], answered with [`Host::answer_dialog`]), a page or dialog of the shell
//! ([`Host::take_asks`]), the window closing ([`Host::quit`]).
//!
//! Nothing here names a toolkit, and nothing here touches the person's folders unless the front end hands one in:
//! [`Options::from_env`] attaches settings, recovery and the project list under `STYK_USER_DATA_DIR`, and nothing when
//! it is not set.

pub mod library;
pub mod migrate;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use styk_core::app::Core;
use styk_core::commands::{Command, CommandId, DialogRequest, Effect, Notice};
use styk_core::documents::{DocumentId, Documents, DocumentsError, Effect as Opened, HostError, HostOptions, Request};
use styk_core::engine::{Budgets, Engine, json};
use styk_core::shell::band::{Labels, Metrics};
use styk_core::shell::{self, Shell, Window};
use styk_core::stage::{Progress, Surface};
use styk_services::Spawner;
use styk_services::clock::Clock;
use styk_services::dialogs::Choice;
use styk_services::files::FileTarget;

/// The document a new tab starts from, until the native startup document has an owner.
const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");

/// The width of the band's words in Inter at today's sizes, until the front end measures them.
const LABELS: Labels = Labels { animate: 52.140625, draw: 32.8125, build: 31.453125, export: 38.875, cancel: 40.9375, test_rig: 43.375, done: 31.03125 };

/// The platform's preference store in `directory`, or none where the platform has none yet (`FileError::Unsupported`): what it
/// would keep then lives for the run, as without a data folder.
fn local_storage(directory: PathBuf, spawner: &dyn Spawner) -> Result<Option<Arc<dyn styk_services::storage::Storage>>, styk_services::files::FileError> {
    match styk_platform::storage::LocalStorage::new(directory, spawner) {
        Ok(storage) => Ok(Some(Arc::new(storage))),
        Err(styk_services::files::FileError::Unsupported) => Ok(None),
        Err(error) => Err(error),
    }
}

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
    /// The person's data folder: settings (`settings/`), recovery copies and the project list (`project-library/`)
    /// are attached under it unless given above. `None`: none of them.
    pub user_data: Option<PathBuf>,
    /// An Electron data folder to carry over into `user_data` on the first start (`migrate`), and the Electron app's My
    /// library folder. Only ever a folder named explicitly (`STYK_ELECTRON_DIR`, `STYK_ELECTRON_LIBRARY_DIR`).
    pub electron: Option<PathBuf>,
    pub electron_library: Option<PathBuf>,
    /// Play the project's sound on the system's output. Opened on a worker: start-up and the first picture never wait for
    /// it, and a machine with no output device plays silently.
    pub audio: bool,
}

impl Options {
    /// The folder named by `STYK_USER_DATA_DIR`, and nothing when it is not set (as today's app does for a run that
    /// must not touch the person's profile).
    pub fn from_env() -> Options {
        // A run kept off the person's desktop (`STYK_BACKGROUND_WINDOW`) makes no sound either, unless `STYK_AUDIO` asks for it.
        let audio = std::env::var_os("STYK_BACKGROUND_WINDOW").is_none() || std::env::var_os("STYK_AUDIO").is_some();
        let library = std::env::var_os("STYK_LIBRARY_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        let named = |name: &str| std::env::var_os(name).filter(|dir| !dir.is_empty()).map(PathBuf::from);
        Options { library, user_data: named("STYK_USER_DATA_DIR"), electron: named("STYK_ELECTRON_DIR"), electron_library: named("STYK_ELECTRON_LIBRARY_DIR"), audio, ..Options::default() }
    }
}

/// What the core asks of the window that is not a file picker: a page or a dialog of the shell. The front end shows it
/// in the turn it takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// A registry command whose page or dialog belongs to the window (Settings, Export, the command palette, Keyboard
    /// shortcuts, Open recent, …).
    Command(CommandId),
}

/// The running application, without a window.
pub struct Host {
    /// The application core. Read its view models; change it only through [`Host::send`] and [`Host::shell`].
    pub core: Core,
    shell: Shell,
    progress: Arc<Progress>,
    clock: Arc<dyn Clock>,
    requests: VecDeque<Request>,
    busy: bool,
    opened: Vec<DocumentId>,
    tabs: Vec<DocumentId>,
    notices: Vec<Notice>,
    failures: Vec<String>,
    dialogs: VecDeque<(u64, DialogRequest)>,
    asks: Vec<Ask>,
    /// Rows chosen in the parts' own menus (`Purpose::Pick`), for the front end that opened them.
    choices: Vec<(styk_core::focus::FocusId, usize)>,
    quit: bool,
    user_data: Option<PathBuf>,
    library: Option<library::Lane>,
    failure_serial: u64,
    /// The file the open running now was asked for (an imported Pivot file keeps no file of its own).
    opening: Option<PathBuf>,
    export: Option<styk_core::export::jobs::Job>,
    /// The camera monitor's worker, while the camera's Preview section shows.
    monitor: Option<styk_core::inspector::monitor::Monitor>,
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
        let user_data = options.user_data.clone();
        // An Electron user's data, carried over once before any store reads its folder. A failure is said and changes
        // nothing: the next start tries again.
        let carried = match (&options.electron, &user_data) {
            (Some(electron), Some(native)) => migrate::carry_over(electron, native, options.electron_library.as_deref()),
            _ => Ok(migrate::Report::default()),
        };
        let recovery = options.recovery.or_else(|| user_data.as_ref().map(|dir| Arc::new(styk_platform::recovery::LocalRecovery::new(dir.clone())) as Arc<dyn styk_services::recovery::Recovery>));
        let storage = match (options.storage, &user_data) {
            (Some(storage), _) => Some(storage),
            (None, Some(dir)) => local_storage(dir.join("settings"), spawner.as_ref()).map_err(|error| format!("settings storage: {error}"))?,
            (None, None) => None,
        };
        if let Some(store) = recovery {
            documents.attach_recovery(store, clock.clone()).map_err(|error| format!("recovery did not start: {error}"))?;
            // The first listing (the offer of what an earlier run left) is queued by the first poll.
            progress.notify();
        }
        let mut core = Core::new(documents);
        core.start_runtime(spawner.clone(), clock.clone(), progress.clone()).map_err(|error| error.to_string())?;
        // The VFX panel's services: new effect identities and variations, and its presets (kept only where storage is
        // attached; without it the presets live for the run).
        core.start_vfx_services(spawner.as_ref(), Arc::new(styk_platform::random::PlatformRandom), storage.clone(), Arc::new(styk_platform::clock::SystemWallClock::default()), "en".to_string(), progress.wake())
            .map_err(|error| error.to_string())?;
        // My library: the folder named for this run, else the one the Electron app used (recorded by the carry-over).
        if let Some(root) = options.library.clone().or_else(|| user_data.as_deref().and_then(migrate::library_root)) {
            let services = styk_core::library::lanes::Services { root, files: Arc::new(styk_platform::files::LocalFiles), images: Arc::new(styk_platform::images::LocalImages), clock: engine_clock.clone(), reveal: Arc::new(styk_platform::shell::LocalReveal) };
            core.start_library(services).map_err(|error| error.to_string())?;
        }
        // The colour pickers' palettes (My palettes, recent colours): a storage folder of their own beside the settings,
        // so their lane never contends with the settings' for one folder's lock.
        if let Some(dir) = &user_data
            && let Some(palettes) = local_storage(dir.join("palettes"), spawner.as_ref()).map_err(|error| format!("palette storage: {error}"))?
        {
            core.start_palettes(spawner.as_ref(), palettes, progress.wake()).map_err(|error| error.to_string())?;
        }
        if let Some(storage) = storage {
            core.start_settings(spawner.as_ref(), storage, progress.wake()).map_err(|error| error.to_string())?;
        }
        #[cfg(windows)]
        if options.audio {
            let audio_spawner = spawner.clone();
            let audio_wake = progress.wake();
            core.start_audio(spawner.as_ref(), move || {
                let output = styk_platform::audio::WasapiOutput::new().map_err(|error| error.to_string())?;
                let decoder = styk_platform::audio::FfmpegAudioDecoder::native();
                styk_core::audio::AudioTransport::new_notifying(audio_spawner, Box::new(output), Arc::new(styk_platform::audio::QpcClock::new()), Arc::new(decoder), styk_core::audio::CACHE_BYTES, audio_wake).map_err(|error| error.to_string())
            }, progress.wake()).map_err(|error| error.to_string())?;
        }
        let library = match &user_data {
            Some(dir) => Some(library::Lane::start(dir.join("project-library"), progress.wake())?),
            None => None,
        };
        // The Electron app's recent files join the project list, oldest first, so the newest leads it.
        if let (Some(lane), Ok(report)) = (&library, &carried) {
            for path in &report.recent {
                lane.change(library::Change::Remember(path.clone()));
            }
        }
        let shell = Shell::new(Window { width: 1440.0, height: 900.0, ui_scale: 1.0, controls: !cfg!(target_os = "macos") }, Metrics::TODAY, LABELS);
        let mut host = Host {
            core,
            shell,
            progress,
            clock,
            requests: VecDeque::new(),
            busy: false,
            opened: Vec::new(),
            tabs: Vec::new(),
            notices: Vec::new(),
            failures: Vec::new(),
            dialogs: VecDeque::new(),
            asks: Vec::new(),
            choices: Vec::new(),
            quit: false,
            user_data,
            library,
            failure_serial: 0,
            opening: None,
            export: None,
            monitor: None,
        };
        if let Err(error) = carried {
            host.fail(error);
        }
        Ok(host)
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

    /// The person's data folder, when one is attached.
    pub fn user_data(&self) -> Option<&Path> {
        self.user_data.as_deref()
    }

    /// Queues a project file to open. Opens run one at a time, in order.
    pub fn open(&mut self, file: PathBuf) {
        self.requests.push_back(Request::OpenFile(FileTarget::new(file)));
        self.progress.notify();
    }

    /// Queues a new animation from this document tree (Home's Start on a canvas of its own).
    pub fn open_document(&mut self, document: styk_core::engine::Value, name: String) {
        self.requests.push_back(Request::OpenDocument { document, name });
        self.progress.notify();
    }

    /// The startup document, for a front end that starts a new animation on a canvas of its own.
    pub fn startup_document() -> Result<styk_core::engine::Value, String> {
        json::parse(STARTUP).map_err(|error| format!("the startup document: {error:?}"))
    }

    /// Whether a file is being opened or a request waits for the document host.
    pub fn opening(&self) -> bool {
        self.busy || !self.requests.is_empty()
    }

    /// The documents in the order they opened.
    pub fn opened(&self) -> &[DocumentId] {
        &self.opened
    }

    /// Whether the core answered a quit: the front end closes its window.
    pub fn quit(&self) -> bool {
        self.quit
    }

    /// The person asked to close the window: every project is answered for first (save, discard or cancel). The window
    /// closes when [`Host::quit`] says so.
    pub fn request_quit(&mut self) {
        let effects = self.core.request_quit();
        self.absorb(effects);
    }

    /// The messages for the person since the last call. They are shown by the core's message host already
    /// (`core.overlays().messages()`); this is for a measurement that counts them.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// What failed since the last call (an open that was refused), in plain words.
    pub fn take_failures(&mut self) -> Vec<String> {
        std::mem::take(&mut self.failures)
    }

    /// The file pickers the core asked for, in order. Show each without waiting and answer it with
    /// [`Host::answer_dialog`]; a dismissed picker is answered `Ok(None)`.
    pub fn take_dialogs(&mut self) -> Vec<(u64, DialogRequest)> {
        self.dialogs.drain(..).collect()
    }

    /// A picker's answer: the file chosen, `None` when it was dismissed, or why it could not show.
    pub fn answer_dialog(&mut self, id: u64, result: Result<Option<PathBuf>, String>) {
        let result = result.map(|path| Choice::File(path.map(FileTarget::new)));
        self.send(Command::DialogAnswer { id, result });
    }

    /// The pages and dialogs of the shell the core asked for since the last call.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// The band: tabs, Home, the workspace switch and the session buttons, as the shell lays them out.
    /// The rows chosen in menus the front end opened with `overlay::host::Event::OpenPick` since the last call: the
    /// menu's invoker and the choice's number.
    pub fn take_choices(&mut self) -> Vec<(styk_core::focus::FocusId, usize)> {
        std::mem::take(&mut self.choices)
    }

    pub fn shell(&self) -> &Shell {
        &self.shell
    }

    /// The project list, when the person's data folder is attached.
    pub fn library(&self) -> Option<&library::Lane> {
        self.library.as_ref()
    }

    /// A change to the project list (Home's pins, folders, removals). Ignored without a data folder.
    pub fn library_change(&mut self, change: library::Change) {
        if let Some(lane) = &self.library {
            lane.change(change);
        }
    }

    /// What the window's title says: the project in front, marked while it has unsaved work.
    pub fn title(&self) -> String {
        match self.core.documents.active() {
            Some(document) if !self.shell.home() => document.title(),
            _ => "StykAnimate".to_string(),
        }
    }

    /// Runs one command and brings the views in line.
    pub fn send(&mut self, command: Command) {
        let mut effects = self.core.dispatch(command);
        effects.extend(self.core.refresh());
        self.absorb(effects);
        self.follow_build();
    }

    /// Build began or ended inside the core (a deferred entry, the exit question answered, the document closed): the
    /// band's switch and session buttons follow it.
    fn follow_build(&mut self) {
        use shell::session::Session;
        use shell::workspace::Report;
        let active = self.core.builder().active();
        let shown = self.shell.session() == Session::Build;
        if active && !shown {
            self.shell_ready(shell::Event::Report(Report::BuildEntered));
            self.shell_ready(shell::Event::Session(Session::Build));
        } else if !active && shown {
            self.shell_ready(shell::Event::Report(Report::BuildActive(false)));
            self.shell_ready(shell::Event::Session(Session::None));
        }
    }

    /// Gives the band an event and runs what it answers. Events that are commands (a tab's close, Undo, Save, Export, the
    /// workspace switch) pass the panels' settlement first, as every command does.
    pub fn shell_event(&mut self, event: shell::Event) {
        use shell::Event as E;
        if matches!(event, E::Mark) {
            self.send(Command::Run(CommandId::Menu));
            return;
        }
        if matches!(event, E::PointerReleased | E::TabKey(..) | E::TabClose(_) | E::Workspace(_) | E::Undo | E::Redo | E::Save | E::Export | E::Cancel | E::Done(_) | E::CtrlTab { .. } | E::SwitcherKey(_) | E::SwitcherPick(_) | E::ModifierReleased | E::Neighbour(_) | E::Home | E::New) {
            let effects = self.core.dispatch(Command::Shell(event));
            self.absorb(effects);
            return;
        }
        self.shell_ready(event);
    }

    fn shell_ready(&mut self, event: shell::Event) {
        use shell::Effect as S;
        use shell::Event as E;
        let mut queue = vec![event];
        while let Some(event) = queue.pop() {
            let effects = self.shell.handle(&mut self.core.documents, event);
            for effect in effects {
                match effect {
                    // Draw is not here yet: it answers at once that it did what was asked. Build is the core's session: it
                    // enters when there is a document, and on leaving it may ask to keep or discard first (it stays then).
                    S::Workspace(ask) => {
                        use shell::session::Session;
                        use shell::workspace::{Effect as Ask, Report};
                        use styk_core::builder::Event as Build;
                        let answers: Vec<shell::Event> = match ask {
                            Ask::EnterDrawing => vec![E::Report(Report::DrawingEntered)],
                            Ask::ExitDrawing => vec![E::Report(Report::DrawingExited(true))],
                            Ask::EnterBuild => {
                                self.send(Command::Build(Build::Enter));
                                if self.core.builder().active() { vec![E::Report(Report::BuildEntered), E::Session(Session::Build)] } else { vec![E::Report(Report::BuildActive(false))] }
                            }
                            Ask::RequestBuildExit => {
                                self.send(Command::Build(Build::RequestExit));
                                let active = self.core.builder().active();
                                vec![E::Report(Report::BuildActive(active)), E::Session(if active { Session::Build } else { Session::None })]
                            }
                        };
                        queue.extend(answers);
                    }
                    S::Activated(_) | S::Edited => {
                        let effects = self.core.refresh();
                        self.absorb(effects);
                        self.progress.notify();
                    }
                    S::Command(command) => self.send(command),
                    S::DocumentCommand { command, document } => {
                        self.send(Command::Activate(document));
                        self.send(command);
                    }
                    S::Refused(error) => self.fail(error.to_string()),
                    S::FocusTab(_) | S::Moved(..) | S::FinishBuild => {}
                }
            }
        }
        self.follow_workspace();
    }

    /// The workspace the band pressed is the arrangement the dock shows (Build is the layout's `rig`); Home keeps the last.
    fn follow_workspace(&mut self) {
        use shell::workspace::Workspace;
        use styk_core::layout::Workspace as Arrangement;
        let wanted = match self.shell.pressed() {
            Some(Workspace::Animate) => Arrangement::Animate,
            Some(Workspace::Draw) => Arrangement::Draw,
            Some(Workspace::Build) => Arrangement::Rig,
            None => return,
        };
        if self.core.dock().workspace() != wanted {
            self.send(Command::Dock(styk_core::dock::Event::Workspace(wanted)));
        }
    }

    /// The window changed size: the band lays itself out again.
    pub fn resized(&mut self, width: f32, height: f32) {
        let window = Window { width, height, ..*self.shell.window() };
        if window != *self.shell.window() {
            self.shell_ready(shell::Event::Resized(window));
        }
    }

    /// One turn of the loop: finished document work is taken, the next open starts, and every owner gets its wake.
    /// Never blocks.
    pub fn frame(&mut self) {
        if let Some(effect) = self.core.poll_document() {
            if !matches!(effect, Opened::None) {
                // A transition can queue the next stage without a worker of its own: give it one more poll.
                self.progress.notify();
            }
            let effects = self.core.document_effect(&effect);
            self.absorb(effects);
            match effect {
                Opened::Opened(id) => {
                    self.busy = false;
                    self.opened.push(id);
                    self.send(Command::Activate(id));
                    self.shell_ready(shell::Event::Opened(id));
                    let asked = self.opening.take();
                    self.remember(id, asked);
                }
                Opened::Saved { document, .. } => {
                    let now = self.now();
                    self.shell_ready(shell::Event::SaveLanded(document, now));
                    self.remember(document, None);
                }
                Opened::Failed { error, .. } => {
                    self.busy = false;
                    self.fail(error.to_string());
                }
                Opened::Stale(_) | Opened::Cancelled(_) => self.busy = false,
                _ => {}
            }
        }
        let effects = self.core.documents_progress();
        self.absorb(effects);
        if !self.busy
            && let Some(request) = self.requests.pop_front()
        {
            let asked = match &request {
                Request::OpenFile(target) => Some(target.path().to_path_buf()),
                _ => None,
            };
            match self.core.dispatch_document(request) {
                Ok(effect) => {
                    self.busy = matches!(effect, Opened::Started(_));
                    if self.busy {
                        self.opening = asked;
                    }
                    let effects = self.core.document_effect(&effect);
                    self.absorb(effects);
                    self.progress.notify();
                }
                Err((HostError::Documents(DocumentsError::Busy), request)) => self.requests.push_front(request),
                Err((error, _)) => self.fail(error.to_string()),
            }
        }
        // A project that left the tabs (closed, or replaced by its recovered copy) leaves the strip's memory too.
        let tabs: Vec<DocumentId> = self.core.documents.tabs().iter().map(|document| document.id()).collect();
        if tabs != self.tabs {
            let gone: Vec<DocumentId> = self.tabs.iter().copied().filter(|id| !tabs.contains(id)).collect();
            self.tabs = tabs;
            for id in gone {
                self.shell_ready(shell::Event::Closed(id));
            }
            self.shell.sync(&self.core.documents);
        }
        if let Some(lane) = &mut self.library
            && lane.poll()
            && let Some(refusal) = lane.take_refusal()
        {
            let effects = self.core.show_notice(Notice { message: styk_core::i18n::Msg::new(refusal.message_key()), severity: styk_core::commands::Severity::Error });
            self.absorb(effects);
        }
        self.export_ended();
        let now = self.now();
        self.send(Command::Wake { now });
        self.shell_ready(shell::Event::Tick(now));
    }

    /// A project that opened or saved under a file of its own leads the project list.
    fn remember(&mut self, id: DocumentId, asked: Option<PathBuf>) {
        let path = self.core.documents.get(id).and_then(|document| document.target()).map(|target| target.path().to_path_buf()).or(asked);
        if let (Some(lane), Some(path)) = (&self.library, path) {
            lane.change(library::Change::Remember(path.clone()));
            // Home's picture and counts of the project, drawn off the interface thread from the document as it is now.
            if let Some(tree) = self.core.documents.get(id).and_then(|document| document.records().ok().cloned()) {
                let name = self.core.documents.get(id).map(|document| document.project_name().to_string()).unwrap_or_default();
                lane.preview(tree, name, path.clone());
            }
        }
    }

    fn absorb(&mut self, effects: Vec<Effect>) {
        let mut queue: VecDeque<Effect> = effects.into();
        while let Some(effect) = queue.pop_front() {
            match effect {
                Effect::Notice(notice) => {
                    queue.extend(self.core.show_notice(notice.clone()));
                    self.notices.push(notice);
                }
                Effect::QuitReady => self.quit = true,
                Effect::PollDocuments => self.progress.notify(),
                Effect::Dialog { id, request } => self.dialogs.push_back((id, request)),
                // The interface's language follows the setting, from its first load on.
                Effect::SettingsChanged(change) if change.id == styk_core::settings::SettingId::Locale => {
                    if let Some(locale) = change.new.as_str() {
                        self.core.set_locale(locale);
                    }
                }
                Effect::ShellReady(event) => self.shell_ready(event),
                Effect::ShellCommand(id) | Effect::NotAvailable(id) => match id {
                    CommandId::Home => {
                        if !self.shell.home() {
                            self.shell_ready(shell::Event::Home);
                        }
                    }
                    CommandId::Close => self.request_quit(),
                    id => self.asks.push(Ask::Command(id)),
                },
                // The timeline answers every wake with a frame request. A front end draws when a view model changed or
                // a worker woke it, so the request carries nothing new: waking on it would spin the loop at rest.
                Effect::RequestFrame => {}
                Effect::OverlayChoice { invoker, index } => self.choices.push((invoker, index)),
                _ => {}
            }
        }
    }
}

impl Host {
    /// Something the person asked for failed (an open the document host refused): it is said in the message slot, and
    /// stays until dismissed, as today's errors do.
    fn fail(&mut self, words: String) {
        use styk_core::overlay::messages::{Message, Tone};
        self.failure_serial += 1;
        let mut message = Message::new((1 << 50) + self.failure_serial, format!("failure-{}", self.failure_serial), Tone::Error, false, Vec::new());
        message.text = words.clone();
        let now = self.now();
        let effects = self.core.dispatch(Command::Overlay { event: styk_core::overlay::host::Event::ShowMessage(message), now });
        self.absorb(effects);
        self.failures.push(words);
    }
}

/// Exports: one at a time, each a job on its own worker (`styk_core::export::jobs`).
impl Host {
    /// Starts exporting the project in front to `destination`. The document is the one on show, taken as it is now.
    pub fn start_export(&mut self, kind: styk_core::export::jobs::Kind, destination: PathBuf) -> Result<(), String> {
        if self.export.as_ref().is_some_and(|job| job.outcome().is_none()) {
            return Err("an export is running".into());
        }
        let document = self.core.documents.active().ok_or("no project is open")?;
        let name = document.project_name().to_string();
        let tree = document.records().map_err(|error| error.to_string())?.clone();
        self.export = Some(styk_core::export::jobs::Job::start(kind, tree, name, destination, self.progress.wake())?);
        Ok(())
    }

    /// Starts a video export of the project in front (MP4, WebM, AVI or WMV, with its sound) through the bundled
    /// encoder, on a worker. Nothing waits: progress and the ending arrive as with every export.
    #[cfg(windows)]
    pub fn start_video_export(&mut self, video: styk_core::export::jobs::Video, destination: PathBuf) -> Result<(), String> {
        if self.export.as_ref().is_some_and(|job| job.outcome().is_none()) {
            return Err("an export is running".into());
        }
        let document = self.core.documents.active().ok_or("no project is open")?;
        let name = document.project_name().to_string();
        let tree = document.records().map_err(|error| error.to_string())?.clone();
        let service: Arc<dyn styk_services::video::VideoService> = Arc::new(styk_platform::video::FfmpegVideoService::new(encoder()));
        let decoder: Arc<dyn styk_services::audio::AudioDecoder> = Arc::new(styk_platform::audio::FfmpegAudioDecoder::native());
        self.export = Some(styk_core::export::jobs::Job::start_video(video, tree, name, destination, service, Some(decoder), self.progress.wake())?);
        Ok(())
    }

    /// Video export where the platform has no video service yet: it says so and starts nothing.
    #[cfg(not(windows))]
    pub fn start_video_export(&mut self, _video: styk_core::export::jobs::Video, _destination: PathBuf) -> Result<(), String> {
        Err("video export is not available on this platform yet".into())
    }

    /// The export running or just ended.
    pub fn export(&self) -> Option<&styk_core::export::jobs::Job> {
        self.export.as_ref()
    }

    /// An export that ended says so in the message slot, once.
    fn export_ended(&mut self) {
        use styk_core::export::jobs::Outcome;
        use styk_core::overlay::messages::{Message, Tone};
        let Some(outcome) = self.export.as_ref().and_then(|job| job.outcome()) else { return };
        let Some(job) = self.export.take() else { return };
        let (tone, msg) = match outcome {
            Outcome::Done(_) => (Tone::Success, styk_core::i18n::Msg::new("native.export.done").with("name", job.name.clone())),
            Outcome::Cancelled => (Tone::Info, styk_core::i18n::Msg::new("native.export.cancelled")),
            Outcome::Failed(message) => (Tone::Error, styk_core::i18n::Msg::new("native.export.failed").with("message", message)),
        };
        self.failure_serial += 1;
        let mut message = Message::new((1 << 50) + self.failure_serial, format!("export-{}", self.failure_serial), tone, false, Vec::new());
        message.text = self.core.presentation().text(&msg);
        let now = self.now();
        let effects = self.core.dispatch(Command::Overlay { event: styk_core::overlay::host::Event::ShowMessage(message), now });
        self.absorb(effects);
    }
}

impl Host {
    /// The camera monitor follows the frame on show while `width` (pixels) is given, and its worker is let go when it is
    /// `None`. Never waits: the picture arrives on a later frame ([`Host::camera_picture`]).
    pub fn camera_monitor(&mut self, width: Option<u32>) {
        let Some(width) = width else {
            self.monitor = None;
            return;
        };
        let Some(document) = self.core.documents.active() else { return };
        let (Ok(view), Ok(tree)) = (document.view(), document.records()) else { return };
        let (revision, tick, name) = (view.revision, view.tick.max(0.0) as u32, document.project_name().to_string());
        let wake = self.progress.wake();
        self.monitor.get_or_insert_with(|| styk_core::inspector::monitor::Monitor::start(wake)).show(tree, &name, revision, tick, width);
    }

    /// The camera monitor's newest picture.
    pub fn camera_picture(&self) -> Option<styk_core::inspector::monitor::Picture> {
        self.monitor.as_ref().and_then(|monitor| monitor.latest())
    }
}

/// The bundled encoder: `STYK_FFMPEG`, else beside the program or in a development checkout's `build/video-encoder`,
/// else `ffmpeg` on the path. No install or copy.
#[cfg(windows)]
fn encoder() -> PathBuf {
    std::env::var_os("STYK_FFMPEG").map(PathBuf::from).or_else(|| {
        let exe = std::env::current_exe().ok()?;
        exe.ancestors().skip(1).flat_map(|dir| [dir.join("ffmpeg.exe"), dir.join("video-encoder/ffmpeg.exe"), dir.join("build/video-encoder/ffmpeg.exe")]).find(|path| path.is_file())
    }).unwrap_or_else(|| PathBuf::from("ffmpeg.exe"))
}

impl Host {
    /// Something the front end asked for failed: said in the message slot, as the host's own failures are.
    pub fn notify_failure(&mut self, words: String) {
        self.fail(words);
    }
}
