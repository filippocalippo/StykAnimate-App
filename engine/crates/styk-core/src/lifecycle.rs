//! What the device tells the application about its life: registry commands of [`Owner::Lifecycle`](crate::commands::Owner)
//! that a front end runs (`Command::Run`), never shown in a menu or the palette.
//!
//! On a phone the system decides when the app stops: it goes to the background when the person switches away, and it may
//! be ended there at any moment, without asking, when memory runs short. A front end reports those moments with these
//! commands; the core keeps the person's work safe and gives memory back (`app/lifecycle.rs`, the row of the routing table
//! in `app/routes.rs`, which answers before the panels settle).
//!
//! - `app-background` (Android `onStop`): what the person was doing ends as when the window loses focus (a stroke keeps
//!   its ink, a drag lets go, playback stops), an edit open in a panel is committed, the preferences are written, and
//!   every project with unsaved changes gets its recovery copy now, one after another, until each is written or has
//!   failed once or [`BACKGROUND_BUDGET`] has passed. Nothing quits and nothing is asked: the projects stay open.
//! - `app-foreground` (`onStart`): a checkpoint still running finishes; autosave goes on as before.
//! - `memory-moderate`, `memory-low`, `memory-critical` (`onTrimMemory`, `onLowMemory`): memory given back by
//!   [`Pressure`].
//! - `surface-lost` (`surfaceDestroyed`): the stage lets go of its painter and its pictures without touching the
//!   graphics device again. `surface-ready` (`surfaceCreated`): the stage draws its picture on the next frame, with a
//!   painter made on the device the front end hands to `Surface::prepare`.
//!
//! Each is cheap on the interface thread: what it starts runs on the workers that already own that work, and progress
//! arrives the usual way (`Effect::PollDocuments`, then the host's frames). Nothing waits.

use crate::commands::CommandId;
use std::time::Duration;

/// How long going to the background may take to write the recovery copies. Android gives an app no stated time after
/// `onStop`; this bounds the work so a slow store cannot keep a stopped app busy.
pub const BACKGROUND_BUDGET: Duration = Duration::from_secs(5);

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

impl Pressure {
    /// The command a front end runs for this pressure.
    pub const fn command(self) -> CommandId {
        match self {
            Pressure::Moderate => CommandId::MemoryModerate,
            Pressure::Low => CommandId::MemoryLow,
            Pressure::Critical => CommandId::MemoryCritical,
        }
    }
}

/// What the last background checkpoint did, for a front end that waits on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checkpoint {
    /// Recovery copies written.
    pub written: usize,
    /// Projects whose copy could not be written (the error was said) or was not written before the budget ran out.
    pub failed: usize,
    /// Every project that owed a copy has one: false when one failed or the budget ran out first.
    pub complete: bool,
}
