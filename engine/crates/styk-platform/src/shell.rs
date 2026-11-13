//! The program's shell: which instance this is, where the window goes, its chrome, and what later starts ask of it.
//!
//! The contracts are `styk_services::shell`; the Windows implementations are `crate::windows`. This module wires
//! them to the application: it decides at start whether to go on at all (a start that only hands a link to the running
//! program ends here), what frame the window opens at, and keeps the window's frame saved. Unattended runs
//! (`STYK_BACKGROUND_WINDOW`) touch none of it: they take no instance, read no window state and write none.

use std::path::PathBuf;
use std::process::ExitCode;
use styk_services::shell::launch::{LaunchRequest, PendingRequests, launch_requests};
use styk_services::shell::protocol::looks_like_link;
use styk_services::shell::window_state::{SaveDebounce, SetupKey, WindowFrame, WindowStateFile, default_frame, fit_to_monitors};

#[cfg(windows)]
pub use crate::windows::{chrome::Chrome, monitors::Sample};
#[cfg(windows)]
use crate::windows::{
    instance::{self, Primary, Role},
    monitors::{self, FrameTracker},
};
#[cfg(not(windows))]
pub use stub::{Chrome, Sample};

/// What the other platforms have until their shells land: nothing is attached and nothing is saved.
#[cfg(not(windows))]
mod stub {
    use styk_services::shell::chrome::{ChromeRegions, MaxButtonState};

    /// No chrome.
    #[derive(Clone, Debug)]
    pub struct Chrome;

    impl Chrome {
        pub fn publish(&self, _: ChromeRegions) {}
        pub fn set_fullscreen(&self, _: bool) {}
        pub fn max_button(&self) -> MaxButtonState {
            MaxButtonState::Idle
        }
        pub fn take_toggles(&self) -> u32 {
            0
        }
        pub fn on_change(&self, _: impl Fn() + Send + Sync + 'static) {}
        pub fn take_session_end(&self) -> bool { false }
        pub fn finish_session_checkpoint(&self) {}
        pub fn allow_session_end(&self) {}
    }

    /// No sample.
    #[derive(Clone, Copy, Debug)]
    pub struct Sample;
}

/// A reason for the event loop to look at the shell again.
#[derive(Clone, Copy, Debug)]
pub enum Wake {
    /// The window's chrome changed (a hover, a click on maximize).
    Chrome,
    /// A later start queued a request.
    Instance,
    /// The quiet period after a window change may have passed.
    SaveCheck,
    /// A window-state save completed or needs another admission attempt.
    WindowState,
    /// The documents host's workers have something for the core (a finished open, save or recovery job).
    Documents,
    /// The layout storage lane has a completed load or save.
    Layouts,
}

/// The application supplies a bounded, nonblocking notification callback.
#[derive(Clone)]
pub struct Wakes(pub std::sync::Arc<dyn Fn(Wake) + Send + Sync>);
impl Wakes {
    pub fn send(&self, wake: Wake) { (self.0)(wake); }
}

mod save_lane;
use save_lane::SaveLane;

/// The OS's application shutdown budget, sampled when session end is requested.
pub fn session_end_timeout() -> std::time::Duration {
    #[cfg(windows)]
    { crate::windows::chrome::session_end_timeout() }
    #[cfg(not(windows))]
    { std::time::Duration::from_secs(5) }
}

/// The user data folder: `STYK_USER_DATA_DIR`, else the Electron app's own (`%APPDATA%\StykAnimate`), so settings and
/// recovery files carry over.
pub fn profile_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("STYK_USER_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config"))).unwrap_or_else(std::env::temp_dir);
    base.join("StykAnimate")
}

/// The Library's root (`desktop/main.cjs`): `STYK_LIBRARY_DIR`, else `DocumentsStykAnimatelibrary` in the Documents
/// known folder (which follows a redirected Documents). Read once at startup and handed to the core.
pub fn library_root() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("STYK_LIBRARY_DIR").filter(|dir| !dir.is_empty()) { return Some(PathBuf::from(dir)); }
    #[cfg(windows)]
    { crate::windows::known_folders::documents().map(|documents| documents.join("StykAnimate").join("library")) }
    #[cfg(not(windows))]
    { None }
}

/// The command line without our links, which are not files.
pub fn without_links(arguments: &[String]) -> Vec<String> {
    arguments.iter().filter(|argument| !looks_like_link(argument)).cloned().collect()
}

/// How the start went.
pub enum Start {
    /// Go on with this shell.
    Run(Box<Shell>),
    /// End now with this status.
    End(ExitCode),
}

/// The shell of one running program.
pub struct Shell {
    state_path: Option<PathBuf>,
    saves: Option<SaveLane>,
    saving_stopped: bool,
    flushing: bool,
    /// The frame the window opens at, when state is used.
    pub restore: Option<WindowFrame>,
    /// The recovery directory of an independent editor.
    pub workspace: Result<Option<PathBuf>, String>,
    /// What this start itself asked for, then what later starts sent, until the core takes them.
    pub pending: PendingRequests,
    #[cfg(windows)]
    primary: Option<Primary>,
    #[cfg(windows)]
    tracker: FrameTracker,
    debounce: SaveDebounce,
    check_scheduled: bool,
    started: std::time::Instant,
}

/// Decides what this process is and what frame its window opens at.
pub fn start(arguments: &[String], unattended: bool, wakes: &Wakes) -> Start {
    let requests = launch_requests(arguments);
    let mut shell = Shell {
        state_path: None,
        saves: None,
        saving_stopped: false,
        flushing: false,
        restore: None,
        workspace: Ok(None),
        pending: PendingRequests::new(requests.clone()),
        #[cfg(windows)]
        primary: None,
        #[cfg(windows)]
        tracker: FrameTracker::default(),
        debounce: SaveDebounce::default(),
        check_scheduled: false,
        started: std::time::Instant::now(),
    };
    if unattended {
        return Start::Run(Box::new(shell));
    }
    let profile = profile_dir();
    if let Err(error) = std::fs::create_dir_all(&profile) {
        eprintln!("could not create profile: {error}");
        return Start::End(ExitCode::FAILURE);
    }
    #[cfg(windows)]
    {
        use styk_services::shell::instance::ProfileId;
        let id = ProfileId::of(&profile);
        let link = requests.iter().find(|request| matches!(request, LaunchRequest::Protocol(_)));
        let wake = wakes.clone();
        match instance::acquire(&id, link, move || wake.send(Wake::Instance)) {
            Role::Forwarded => return Start::End(ExitCode::SUCCESS),
            Role::Refused => {
                eprintln!("the running program refused the request");
                return Start::End(ExitCode::FAILURE);
            }
            Role::Independent => {
                shell.workspace = workspace_directory(&profile).map(Some);
            }
            Role::Primary(primary) => shell.primary = Some(primary),
        }
        let monitors = monitors::monitors();
        shell.state_path = Some(profile.join("window-state.txt"));
        let file = std::fs::read_to_string(shell.state_path.as_ref().expect("just set")).map(|text| WindowStateFile::parse(&text)).unwrap_or_default();
        let saved = file.frame_for(SetupKey::of(&monitors));
        shell.restore = saved.and_then(|frame| fit_to_monitors(&frame, &monitors)).or_else(|| default_frame(&monitors));
    }
    #[cfg(not(windows))]
    let _ = wakes;
    Start::Run(Box::new(shell))
}

#[cfg(windows)]
fn workspace_directory(profile: &std::path::Path) -> Result<PathBuf, String> {
    crate::recovery::workspace::at_startup(profile).map_err(|error| error.to_string())
}

impl Shell {
    pub fn recovery_directory(&self) -> Option<PathBuf> {
        match &self.workspace {
            Ok(Some(path)) => Some(path.clone()),
            Ok(None) => Some(profile_dir()),
            Err(error) => { eprintln!("recovery is unavailable: independent workspace adoption failed: {error}"); None }
        }
    }
    /// Takes what later starts have sent into `pending`; true if any arrived.
    pub fn collect_requests(&mut self) -> bool {
        #[cfg(windows)]
        if let Some(primary) = &self.primary {
            return self.pending.fill_from(&primary.inbox);
        }
        false
    }

    /// The window changed; a save is due after the quiet period.
    pub fn changed(&mut self, wakes: &Wakes) {
        if !self.saving_stopped && !self.flushing && (self.state_path.is_some() || self.saves.is_some()) {
            self.debounce.changed(self.started.elapsed().as_millis() as u64);
            self.schedule_check(wakes);
        }
    }

    fn schedule_check(&mut self, wakes: &Wakes) {
        if !self.check_scheduled {
            self.check_scheduled = true;
            let wakes = wakes.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(styk_services::shell::window_state::SAVE_DELAY_MS));
                wakes.send(Wake::SaveCheck);
            });
        }
    }

    /// Install an explicitly supplied preference store; this shell owns the one save lane.
    pub fn set_window_state_storage(&mut self, storage: std::sync::Arc<dyn styk_services::storage::Storage>, spawner: &dyn styk_services::Spawner, wakes: &Wakes) -> Result<(), String> {
        self.saves = Some(SaveLane::new(storage, "window-state.txt".into(), spawner, wakes)?);
        Ok(())
    }

    fn queue_snapshot(&mut self, wakes: &Wakes) -> Result<(), String> {
        if self.saving_stopped { return Ok(()); }
        #[cfg(windows)]
        {
            let Some(frame) = self.tracker.frame() else { return Ok(()); };
            if self.saves.is_none() {
                let Some(path) = &self.state_path else { return Ok(()); };
                let directory = path.parent().ok_or("missing profile directory")?;
                let storage = crate::storage::LocalStorage::new(directory, &crate::spawn::ThreadSpawner).map_err(|e| format!("could not save window state: {e}"))?;
                let name = path.file_name().and_then(|s| s.to_str()).ok_or("invalid window state name")?.to_owned();
                self.saves = Some(SaveLane::new(std::sync::Arc::new(storage), name, &crate::spawn::ThreadSpawner, wakes)?);
            }
            if let Some(lane) = &mut self.saves { lane.queue((SetupKey::of(&monitors::monitors()), frame)); }
        }
        #[cfg(not(windows))]
        let _ = wakes;
        Ok(())
    }

    /// A debounce timer elapsed. Storage completion has its own wake and never resets this timer.
    pub fn save_check(&mut self, wakes: &Wakes) {
        self.check_scheduled = false;
        if self.saving_stopped { return; }
        let mut due = self.debounce;
        if due.due(self.started.elapsed().as_millis() as u64) {
            match self.queue_snapshot(wakes) {
                Ok(()) => self.debounce = due,
                Err(error) => eprintln!("{error}"),
            }
        }
        self.window_state_progress(wakes);
        if self.debounce.pending() { self.schedule_check(wakes); }
    }

    pub fn window_state_progress(&mut self, wakes: &Wakes) {
        if let Some(lane) = &mut self.saves { lane.poll(!self.debounce.pending(), wakes); }
    }

    /// Final maintenance after layout flush. True waits for a receipt; false is drained.
    pub fn flush_window_state(&mut self, wakes: &Wakes) -> Result<bool, String> {
        if self.saving_stopped { return Ok(false); }
        self.flushing = true;
        if self.debounce.pending() {
            self.queue_snapshot(wakes)?;
            let _ = self.debounce.due(u64::MAX);
        }
        if let Some(lane) = &mut self.saves {
            lane.poll(true, wakes);
            if lane.busy() { return Ok(true); }
            if let Some(error) = lane.error() { return Err(error); }
        }
        Ok(false)
    }

    /// Cancel on session end; worker destruction never joins on the interface thread.
    pub fn cancel_window_state(&mut self) {
        self.saving_stopped = true;
        self.saves = None;
    }

    /// A sample of the window was taken.
    pub fn observe(&mut self, sample: Sample) {
        #[cfg(windows)]
        self.tracker.observe(sample);
        #[cfg(not(windows))]
        let _ = sample;
    }

    /// The window was put at this frame.
    pub fn assume(&mut self, frame: &WindowFrame) {
        #[cfg(windows)]
        self.tracker.assume(frame);
        #[cfg(not(windows))]
        let _ = frame;
    }
}

/// Save on the shell's background task; K-store owns the complete preference transaction.
#[cfg(test)]
fn write_state(path: &std::path::Path, frame: WindowFrame) -> Result<(), String> {
    #[cfg(windows)]
    return write_state_for_setup(path, SetupKey::of(&monitors::monitors()), frame, &styk_services::Cancel::new());
    #[cfg(not(windows))]
    { let _ = (path, frame); Ok(()) }
}

#[cfg(all(test, windows))]
fn write_state_for_setup(path: &std::path::Path, setup: SetupKey, frame: WindowFrame, cancel: &styk_services::Cancel) -> Result<(), String> {
    use styk_services::{storage::Storage, worker::run_future};
    use styk_services::shell::window_state::MAX_FILE;
    let save = || {
        let directory = path.parent().ok_or_else(|| styk_services::files::FileError::Io("missing profile directory".into()))?;
        let name = path.file_name().and_then(|s| s.to_str()).ok_or_else(|| styk_services::files::FileError::Io("invalid window state name".into()))?;
        let storage = crate::storage::LocalStorage::new(directory, &crate::spawn::ThreadSpawner)?;
        run_future(storage.update(name, MAX_FILE, save_lane::update(setup, frame), cancel))
    };
    save().map_err(|error| format!("could not save window state: {error}"))
}

#[cfg(all(test, windows))]
mod persistence_tests;
/// What attaching the shell to the open window produced.
#[derive(Clone)]
pub struct Attached {
    /// The window's chrome.
    pub chrome: Chrome,
    /// How the window looked right after.
    pub sample: Sample,
    /// The frame it was put at, when one was applied.
    pub applied: Option<WindowFrame>,
}

impl std::fmt::Debug for Attached {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attached").field("sample", &self.sample).field("applied", &self.applied).finish()
    }
}

/// Attaches the chrome to the window; when `show` says this run owns the showing, puts the window at `frame` (else where it is) and shows it.
/// Runs on the window's thread.
#[cfg(windows)]
pub fn attach(window: &dyn raw_window_handle::HasWindowHandle, frame: Option<WindowFrame>, show: bool, shutdown_reason: &str) -> Result<Attached, String> {
    let chrome = crate::windows::chrome::attach(window, shutdown_reason).map_err(|e| e.to_string())?;
    let hwnd = monitors::hwnd_of(window).ok_or("not a Windows window")?;
    let applied = if show {
        match frame {
            Some(frame) => {
                monitors::apply_frame(hwnd, &frame, true);
                Some(frame)
            }
            None => {
                monitors::show_normal(hwnd);
                None
            }
        }
    } else {
        None
    };
    Ok(Attached { chrome, sample: monitors::sample(hwnd), applied })
}

/// No shell on this platform yet.
#[cfg(not(windows))]
pub fn attach(_: &dyn raw_window_handle::HasWindowHandle, _: Option<WindowFrame>, _: bool, _: &str) -> Result<Attached, String> {
    Ok(Attached { chrome: Chrome, sample: Sample, applied: None })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use styk_services::shell::Rect;

    fn frame(x: i32) -> WindowFrame {
        WindowFrame { rect: Rect::new(x, 20, 1234, 777), maximized: false, scale_milli: 1000 }
    }

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("styk-shell-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_saved_frame_comes_back_exactly_for_this_monitor_setup() {
        let dir = temp("roundtrip");
        let path = dir.join("window-state.txt");
        write_state(&path, frame(111)).unwrap();
        let file = WindowStateFile::parse(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(file.frame_for(SetupKey::of(&monitors::monitors())), Some(frame(111)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_starts_saving_at_the_same_time_leave_a_valid_file() {
        let dir = temp("race");
        let path = dir.join("window-state.txt");
        std::thread::scope(|scope| {
            for worker in 0..2 {
                let path = path.clone();
                scope.spawn(move || {
                    for n in 0..40 {
                        write_state(&path, frame(worker * 1000 + n)).unwrap();
                    }
                });
            }
        });
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(WindowStateFile::parse(&text).last.is_some(), "the file is whole: {text:?}");
        let file = WindowStateFile::parse(&text);
        assert_eq!(file.to_text(), text, "the entire file is canonical");
        assert!(matches!(file.last, Some(saved) if saved == frame(39) || saved == frame(1039)));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn closing_saves_on_a_worker_and_says_when_the_file_is_written() {
        let dir = temp("close");
        let path = dir.join("window-state.txt");
        let (send, receive) = std::sync::mpsc::channel();
        let wakes = Wakes(std::sync::Arc::new(move |_| { let _ = send.send(()); }));
        let Start::Run(mut shell) = start(&[], true, &wakes) else { panic!("unattended") };
        shell.state_path = Some(path.clone());
        shell.assume(&frame(321));
        assert!(!shell.flush_window_state(&wakes).unwrap(), "nothing changed");
        shell.flushing = false;
        shell.changed(&wakes);
        while shell.flush_window_state(&wakes).unwrap() { receive.recv_timeout(std::time::Duration::from_secs(60)).unwrap(); }
        let file = WindowStateFile::parse(&std::fs::read_to_string(&path).unwrap());
        assert_eq!(file.last, Some(frame(321)));
        assert!(!shell.flush_window_state(&wakes).unwrap(), "saved once");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn closing_reports_a_failed_state_write() {
        let dir = temp("failed-close");
        let (send, receive) = std::sync::mpsc::channel();
        let wakes = Wakes(std::sync::Arc::new(move |_| { let _ = send.send(()); }));
        let Start::Run(mut shell) = start(&[], true, &wakes) else { panic!("unattended") };
        shell.state_path = Some(dir.clone());
        shell.assume(&frame(123));
        shell.changed(&wakes);
        let error = loop {
            match shell.flush_window_state(&wakes) {
                Ok(true) => { receive.recv_timeout(std::time::Duration::from_secs(60)).unwrap(); }
                Ok(false) => panic!("directory write must fail"),
                Err(error) => break error,
            }
        };
        assert!(error.contains("could not save window state"));
        assert!(dir.is_dir());
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn a_link_is_not_mistaken_for_a_file_on_the_command_line() {
        let arguments = vec!["stykanimate://library/abcdefghij".to_string(), "a.piv".to_string()];
        assert_eq!(without_links(&arguments), vec!["a.piv".to_string()]);
    }
}

/// Window samples and rectangles never expose an OS handle to the application.
pub fn sample(window: &dyn raw_window_handle::HasWindowHandle) -> Option<Sample> {
    #[cfg(windows)]
    return monitors::hwnd_of(window).map(monitors::sample);
    #[cfg(not(windows))]
    { let _ = window; None }
}
pub fn window_rect(window: &dyn raw_window_handle::HasWindowHandle) -> Option<styk_services::shell::Rect> {
    #[cfg(windows)]
    return monitors::hwnd_of(window).and_then(monitors::window_rect);
    #[cfg(not(windows))]
    { let _ = window; None }
}
pub fn foreground() -> isize {
    #[cfg(windows)]
    return crate::windows::probe::foreground();
    #[cfg(not(windows))]
    0
}
pub const fn owns_show() -> bool { cfg!(windows) }

#[cfg(all(test, windows))]
mod recovery_namespace_tests {
    use super::*;
    #[test]
    fn failed_independent_workspace_never_selects_primary_recovery() {
        let root = std::env::temp_dir().join(format!("styk-b3-bad-workspace-{}", std::process::id()));
        std::fs::write(&root, b"not a directory").unwrap();
        let Start::Run(mut shell) = start(&[], true, &Wakes(std::sync::Arc::new(|_| {}))) else { panic!("sandbox shell") };
        shell.workspace = workspace_directory(&root).map(Some);
        std::fs::remove_file(root).unwrap();
        assert!(shell.workspace.is_err(), "adoption failure is retained");
        assert_eq!(shell.recovery_directory(), None, "failure must never select the primary namespace");
    }
}

/// Opens a folder in Explorer (`styk_services::shell::reveal::Reveal`).
#[derive(Default)]
pub struct LocalReveal;
impl styk_services::shell::reveal::Reveal for LocalReveal {
    fn open_folder(&self, folder: &std::path::Path) -> Result<(), String> {
        #[cfg(windows)]
        { crate::windows::library_files::open_folder(folder) }
        #[cfg(not(windows))]
        { let _ = folder; Err("unsupported".into()) }
    }
}
