//! What the core's thread keeps of the front end besides the host: the screen's window of the timeline, the file pickers
//! waiting for an answer, the stage's density, the pointers down, the pen queue, and a test core's in-memory stores.

use std::sync::Arc;

use styk_core::commands::DialogRequest;
use styk_services::clock::FixedClock;
use styk_services::files::fake::MemoryFiles;
use styk_services::input::InputQueue;

/// The window of the timeline the screen shows, as `TimelineWindow` set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub first_row: u32,
    pub rows: u32,
    pub first_frame: u32,
    pub frames: u32,
}

impl Default for Window {
    fn default() -> Window {
        Window { first_row: 0, rows: 32, first_frame: 0, frames: 120 }
    }
}

/// What a core started for tests on a computer holds instead of the platform's stores (`Platform.TEST`).
pub struct TestHooks {
    /// The core's files: a file a test opens by path is read from disk into these first; saves stay here.
    pub files: Arc<MemoryFiles>,
    /// The core's clock, moved only by `AdvanceClock`.
    pub clock: FixedClock,
}

/// How Home shows the project list, as `HomeArrange` set it, and the person's time zone (`HomeZone`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HomeView {
    pub query: String,
    pub folder: String,
    pub pinned_only: bool,
    pub sort: styk_core::shell::library::Sort,
    /// Minutes from UTC.
    pub zone: i32,
}

pub struct State {
    pub window: Window,
    pub home: HomeView,
    /// When the export Share started began (`ShareExport`): its elapsed time and time left are measured from it.
    pub share_started: Option<std::time::Instant>,
    pub dialogs: Vec<(u64, DialogRequest)>,
    /// Physical pixels per logical pixel of the stage's surface.
    pub dpr: f64,
    /// Pointers of the motion events still down, for their stage events.
    pub down: Vec<u32>,
    /// The pen queue Draw's strokes read (`Core::set_pen_queue`).
    pub input: InputQueue,
    pub test: Option<TestHooks>,
}

impl State {
    pub fn new(test: Option<TestHooks>) -> State {
        State { window: Window::default(), home: HomeView::default(), share_started: None, dialogs: Vec::new(), dpr: 1.0, down: Vec::new(), input: InputQueue::new(), test }
    }
}
