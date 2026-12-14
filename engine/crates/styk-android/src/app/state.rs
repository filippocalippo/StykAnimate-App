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

/// The rows of Build's Structure the screen shows, as `StructureWindow` set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rows {
    pub first_row: u32,
    pub rows: u32,
}

impl Default for Rows {
    fn default() -> Rows {
        Rows { first_row: 0, rows: 64 }
    }
}

/// What a core started for tests on a computer holds instead of the platform's stores (`Platform.TEST`).
pub struct TestHooks {
    /// The core's files: a file a test opens by path is read from disk into these first; saves stay here.
    pub files: Arc<MemoryFiles>,
    /// The core's clock, moved only by `AdvanceClock`.
    pub clock: FixedClock,
}


/// Visibility belongs to the actual inspector view, not the desktop dock. When the sheet closes the host
/// releases its independent CPU worker, document and latest frame. Only one request stays in flight: if
/// playback runs ahead the next request targets the newest tick, not an unbounded queue of old poses.
#[derive(Default)]
pub(super) struct CameraView {
    wanted: u32,
    /// Worker cache keys omit document identity. Drop the whole worker on a tab, lineage or size change.
    owner: Option<(u64, u64, u32)>,
    asked: Option<(u64, u32, std::time::Instant)>,
    serial: u64,
    pub(super) picture: Option<(u64, styk_core::inspector::monitor::Picture)>,
    pub(super) pending: bool,
}

impl CameraView {
    pub(super) fn set_width(&mut self, width: u32) {
        self.wanted = if width == 0 { 0 } else { width.clamp(16, 512) };
    }

    fn release(&mut self, host: &mut styk_host::Host) {
        if self.owner.take().is_some() { host.camera_monitor(None); }
        self.asked = None;
        self.picture = None;
        self.pending = false;
    }

    pub(super) fn update(&mut self, host: &mut styk_host::Host) {
        if self.wanted == 0 {
            if self.owner.is_some() { self.release(host); }
            return;
        }
        let Some(document) = host.core.documents.active().filter(|_| {
            host.core.inspector().model().is_some_and(|m| m.kind == styk_core::inspector::model::Kind::Camera)
        }) else { return self.release(host) };
        let id = (document.id().get(), document.lineage());
        let (Ok(view), Ok(records)) = (document.view(), document.records()) else {
            // The desktop engine may briefly lend out the active session during a seek.
            if self.owner.is_some_and(|(doc, lineage, _)| (doc, lineage) != id) { self.release(host); }
            return;
        };
        let width = records.get("canvas_width").and_then(|v| v.as_f64()).unwrap_or_default();
        let height = records.get("canvas_height").and_then(|v| v.as_f64()).unwrap_or_default();
        let Some(width) = monitor_width(self.wanted, width, height) else { return self.release(host) };
        let frame = (view.revision, view.tick.max(0.) as u32);
        let owner = (id.0, id.1, width);
        if self.owner != Some(owner) {
            self.release(host);
            self.owner = Some(owner);
        }
        if let Some((revision, tick, since)) = self.asked {
            if let Some(picture) = host.camera_picture().filter(|p| p.revision == revision && p.tick == tick
                && (1..=512).contains(&p.width) && (1..=512).contains(&p.height))
            {
                self.asked = None;
                self.serial += 1;
                self.picture = Some((self.serial, picture));
            } else if since.elapsed() < std::time::Duration::from_secs(2) || frame == (revision, tick) {
                return;
            }
        }
        self.pending = !self.picture.as_ref().is_some_and(|(_, p)| (p.revision, p.tick) == frame);
        if self.pending {
            host.camera_monitor(Some(width));
            self.asked = Some((frame.0, frame.1, std::time::Instant::now()));
        }
    }
}

/// Host::camera_monitor clamps widths below 16 up. For extremely tall canvases avoid even asking for a
/// picture when that floor would exceed the 512-pixel height budget.
fn monitor_width(requested: u32, width: f64, height: f64) -> Option<u32> {
    if !width.is_finite() || !height.is_finite() || width < 1. || height < 1. { return None; }
    let bounded = requested.min(512).min((512. * width / height).floor() as u32);
    (bounded >= 16).then_some(bounded)
}

#[test]
fn camera_preview_bounds_portrait_landscape_and_degenerate_documents() {
    assert_eq!(monitor_width(1024, 1920., 1080.), Some(512));
    assert_eq!(monitor_width(420, 1080., 1920.), Some(288));
    assert_eq!(monitor_width(320, 960., 540.), Some(320));
    assert_eq!(monitor_width(128, 1., 1024.), None);
    assert_eq!(monitor_width(128, f64::NAN, 1.), None);
    assert_eq!(monitor_width(128, 1920., 0.), None);
}

pub struct State {
    pub(super) camera: CameraView,
    pub window: Window,
    /// Two separately bounded pages: tracks, and clips in the selected track. Zero when unmounted.
    pub sound: Window,
    /// Build's Structure window.
    pub structure: Rows,
    /// Visible assets only; no library rows cross the bridge when its sheet is closed.
    pub library: Rows,
    pub(super) catalogue: Option<super::incoming::effects::CatalogueIntent>,
    /// When the export Share started began (`ShareExport`): its elapsed time and time left are measured from it.
    pub share_started: Option<std::time::Instant>,
    pub dialogs: Vec<(u64, DialogRequest)>,
    /// Physical pixels per logical pixel of the stage's surface.
    pub dpr: f64,
    /// Outside the project: theme colour in the same encoded RGB space as the render target.
    pub pasteboard: [u8; 3],
    /// Pointers of the motion events still down, for their stage events.
    pub down: Vec<u32>,
    /// The pen queue Draw's strokes read (`Core::set_pen_queue`).
    pub input: InputQueue,
    pub test: Option<TestHooks>,
    /// Settings, All tools and Home: what each shows (`app/screens.rs`).
    pub screens: super::screens::Screens,
}

impl State {
    pub fn new(test: Option<TestHooks>) -> State {
        State { camera: CameraView::default(), window: Window::default(), sound: Window { first_row: 0, rows: 0, first_frame: 0, frames: 0 }, structure: Rows::default(), library: Rows { first_row: 0, rows: 0 }, catalogue: None, share_started: None, dialogs: Vec::new(), dpr: 1.0, pasteboard: [28, 28, 31], down: Vec::new(), input: InputQueue::new(), test, screens: Default::default() }
    }
}
