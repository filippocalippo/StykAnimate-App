//! The stage's plain events and policies: what the widget (or an automation step) tells the stage, and the values it reads
//! back. No engine type is named here, so the interface builds with the engine off; `Surface` (engine) acts on them.

use super::input::Pointer;
use super::touch::{Device, Modifier, Press};
use styk_services::input::{InputEvent, Modifiers};

/// Pixels a wheel line stands for: Chromium reports one notch of a mouse wheel as 100 pixels at the default scroll
/// setting, and today's gains (`canvas-wheel-zoom.mjs`: a notch is a delta of 100) are tuned to that.
pub const LINE_PIXELS: f64 = 100.0;

/// What the person set for the canvas (`canvasZoomGesture`, `smoothZoom`, reduced motion). Settings land with their
/// own chunk; until then these are today's defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gestures {
    /// "Zoom gesture: scroll to zoom": plain scroll zooms. Otherwise Ctrl or Cmd with the wheel zooms and plain scroll pans.
    pub scroll_zooms: bool,
    /// Notches glide (Smooth zooming on, or automatic on a backend that is not WebGL2).
    pub smooth: bool,
    /// The system asks for reduced motion: notches zoom directly.
    pub reduced_motion: bool,
}

impl Default for Gestures {
    fn default() -> Gestures {
        Gestures { scroll_zooms: false, smooth: true, reduced_motion: false }
    }
}

/// The amount a wheel event reports, in the toolkit's sign: positive is away from the person (content moves down).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WheelDelta {
    Lines([f64; 2]),
    Pixels([f64; 2]),
}

impl WheelDelta {
    /// The browser's `deltaX` and `deltaY` for it (positive scrolls down and right), which today's gains use.
    pub fn browser(self) -> [f64; 2] {
        match self {
            WheelDelta::Lines([x, y]) => [-x * LINE_PIXELS, -y * LINE_PIXELS],
            WheelDelta::Pixels([x, y]) => [-x, -y],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    pub delta: WheelDelta,
    /// Logical stage coordinates.
    pub point: [f64; 2],
    pub modifiers: Modifiers,
}

/// What the widget (or an automation step) tells the stage.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A mouse button or a finger. Points are logical stage coordinates.
    Pointer(Pointer),
    Wheel(Wheel),
    /// Space went down or up over the stage (Space and drag pans).
    Space(bool),
    /// The Pan tool became (or stopped being) the tool.
    PanTool(bool),
    /// What the platform's input queue held: pen samples with their provenance.
    Pen(Vec<InputEvent>),
    /// Pan by a delta (an automation step, the keyboard).
    Pan([f64; 2]),
    /// Zoom by a factor about a stage point.
    Zoom { factor: f64, at: [f64; 2] },
    FitCanvas,
    /// A right press on the stage: `point` in stage pixels picks what the menu is for, `window` places it.
    ContextMenu { point: [f64; 2], window: [f64; 2] },
    /// The rail's + was pressed: the Add menu opens beside it (`at`: the button's rectangle in window pixels).
    AddMenu { at: [f64; 4] },
    /// The Tweener's corner tick: its types, the one in use checked (`at`: the button's rectangle in window pixels).
    TweenMenu { at: [f64; 4] },
    /// The second press of a double click, at this stage point (a movieclip under it is entered).
    DoubleClick { point: [f64; 2] },
    /// Fit selection with the selection's bounds in document units (`None`: nothing measurable, the canvas is fitted).
    FitSelection(Option<[f64; 4]>),
    /// The view eases one frame on: sent on each redraw while [`Surface::moving`] says the view is moving.
    Tick,
    /// The scheduler, the paint worker or the pen queue made progress (the coalesced wake, [`Progress`]): scheduler
    /// results are collected and queued pen samples reach the host. The message that carries it is the one redraw.
    Progress,
    /// The window lost focus: Space is no longer held, no drag stays captured. Whatever the keyboard said before is stale.
    Blur,
    /// Show this tick of the animation.
    Frame(f64),
    /// One of the stage header's switches was turned on or off.
    Switch(Switch, bool),
    /// A button of the modifier dock: the touch interface's right button, Shift, Ctrl and Alt (`stage::touch`).
    Modifier { modifier: Modifier, press: Press },
    /// What the front end knows of the device: whether its primary pointer is coarse, and the window's size (sent again
    /// when the window turns or resizes). The core decides the touch interface and the form factor from it.
    Device(Device),
    /// A rail tool became the tool.
    Tool(Tool),
}

/// The Animate rail's tools (today's `RAIL_TOOLS.animate` after the +): Select and pose, the Tweener, Pan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Tweener,
    Hand,
}

/// The stage header's switches (today's `Joints`, `Paths`, `Grid`, `Effects`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Joints,
    Paths,
    Grid,
    Effects,
}

/// What the switches are: the joint handles, the motion paths, the grid over the canvas and the effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    pub joints: bool,
    pub paths: bool,
    pub grid: bool,
    pub effects: bool,
}

impl Default for Switches {
    fn default() -> Switches {
        Switches { joints: true, paths: false, grid: false, effects: true }
    }
}

impl Switches {
    pub fn get(self, switch: Switch) -> bool {
        match switch {
            Switch::Joints => self.joints,
            Switch::Paths => self.paths,
            Switch::Grid => self.grid,
            Switch::Effects => self.effects,
        }
    }
    pub fn set(&mut self, switch: Switch, on: bool) {
        match switch {
            Switch::Joints => self.joints = on,
            Switch::Paths => self.paths = on,
            Switch::Grid => self.grid = on,
            Switch::Effects => self.effects = on,
        }
    }
}

/// The canvas settings the joints are drawn with (Settings › Canvas: Show unselected, Auto size, Handle radius).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandleLook {
    /// Figures that are not selected show their joints too (else their origin only).
    pub show_unselected: bool,
    /// A joint's size follows its segment's length alone (on), or its thickness too (off).
    pub auto_size: bool,
    /// The Handle radius setting: the largest a joint is drawn, in logical pixels (3 to 10).
    pub size: u16,
}

impl Default for HandleLook {
    fn default() -> HandleLook {
        HandleLook { show_unselected: true, auto_size: true, size: 5 }
    }
}

/// A joint handle over the picture on show, placed at that picture's view (logical stage pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub at: [f32; 2],
    pub radius: f32,
    /// Its colour (today's `PIVOT_HANDLE_COLORS`).
    pub color: [u8; 3],
    /// The joint or figure is selected.
    pub selected: bool,
    /// A fixed joint (non-rotating).
    pub fixed: bool,
    /// A connector, drawn as a diamond.
    pub connector: bool,
    /// An IK joint, drawn with a blue ring.
    pub ik: bool,
    /// The figure and the joint it stands for (-1: the figure itself).
    pub uid: u32,
    pub joint: i32,
}

/// What an event came to, for the owner that routes input the stage does not keep.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// The view or the demanded frame changed: a redraw is due.
    pub changed: bool,
    /// Presses and moves the stage did not take (the tool owner's: none yet).
    pub routed: Vec<super::input::InputResult>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The surface is closed, or its lock was taken (it never is, but the interface never waits for it).
    Unavailable,
    /// The event named something the stage cannot take (a NaN, a size of zero).
    Invalid,
}

/// The identity of a graphics context: the painter belongs to the device it was made on, and a new context (the
/// surface was recreated) needs a new painter.
pub type GpuId = u64;

/// The pointer the stage asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    Default,
    Grab,
    Grabbing,
}

/// Focus identities of the stage's own controls, for the menus they open.
pub mod ids {
    use crate::focus::FocusId;
    /// The rail's + (today's `#open-insert`).
    pub const RAIL_ADD: FocusId = FocusId(1 << 38);
    /// The Tweener's corner tick, which lists its types.
    pub const RAIL_TWEENER: FocusId = FocusId((1 << 38) + 3);
}
