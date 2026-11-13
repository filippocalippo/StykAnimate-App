//! What the device tells the application about its life (`Command::Lifecycle`).
//!
//! On a phone the system decides when the app stops: it goes to the background when the person switches away, and it may
//! be ended there at any moment, without asking, when memory runs short. A front end reports those moments as these
//! events; the core keeps the person's work safe and gives memory back ([`crate::app::Core`], `app/lifecycle.rs`).
//!
//! Each event is cheap on the interface thread: what it starts (the recovery copies, a cache let go) runs on the workers
//! that already own that work, and the core reports progress the usual way (`Effect::PollDocuments`, then the host's
//! frames). Nothing here waits.

use std::time::Duration;

/// One moment of the app's life on the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The app went to the background (Android `onStop`; a desktop window minimised has no need of it). What the person
    /// was doing ends as when the window loses focus (a stroke keeps its ink, a drag lets go, playback stops), an edit open
    /// in a panel is committed, the preferences are written, and every project with unsaved changes gets its recovery copy
    /// now, one after another, until each is written or has failed once or `budget` has passed. Nothing quits and nothing is
    /// asked: the projects stay open as they were.
    Background { budget: Duration },
    /// The app is in front again (Android `onStart`). A checkpoint still running finishes; autosave goes on as before.
    Foreground,
    /// The system asks for memory back (Android `onTrimMemory`, `onLowMemory`).
    TrimMemory(Pressure),
    /// The surface the stage is drawn on is gone (Android `surfaceDestroyed`, before it returns): the stage lets go of its
    /// painter and its pictures without touching the graphics device again.
    SurfaceLost,
    /// A surface to draw on is there again (Android `surfaceCreated`): the stage draws its picture on the next frame,
    /// with a painter made on the device the front end hands to `Surface::prepare`.
    SurfaceReady,
}

/// How hard memory is pressed, from the least to the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    /// The app is running and memory is getting short (`TRIM_MEMORY_RUNNING_MODERATE`), or its interface is hidden
    /// (`TRIM_MEMORY_UI_HIDDEN`): the frames built for projects not in front go.
    Moderate,
    /// Memory is low (`TRIM_MEMORY_RUNNING_LOW`, `TRIM_MEMORY_BACKGROUND`): every frame built ahead goes, the one on show
    /// is built again when it is next needed, and the stages of projects not in front let go of their pictures.
    Low,
    /// The app is next to be ended (`TRIM_MEMORY_RUNNING_CRITICAL`, `TRIM_MEMORY_MODERATE`, `TRIM_MEMORY_COMPLETE`,
    /// `onLowMemory`): everything [`Pressure::Low`] lets go, and the picture on show too (drawn again on the next frame).
    Critical,
}

/// What the last background checkpoint did, for a front end that waits on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    /// Recovery copies written.
    pub written: usize,
    /// Projects whose copy could not be written (the error was said).
    pub failed: usize,
    /// Every project that owed a copy has one: false when the budget ran out first.
    pub complete: bool,
}
