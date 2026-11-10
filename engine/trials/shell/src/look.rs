//! The design's colours and measures, read by every trial so the three look the same.

pub use styk_design::fonts;
pub use styk_design::tokens::Palette;
pub use styk_design::{Rgba, Theme};

/// The dark theme: the trials show one theme.
pub fn palette() -> &'static Palette {
    Theme::Dark.palette()
}

/// The top band: project tabs, the workspace switch, undo, save and Export.
pub const BAND: f32 = 48.0;
/// The Properties panel, right of the stage.
pub const PROPERTIES: f32 = 320.0;
/// The timeline, under the stage.
pub const TIMELINE: f32 = 264.0;
/// The timeline's transport row and its ruler.
pub const TRANSPORT: f32 = 44.0;
pub const RULER: f32 = 28.0;
/// One layer row, and the width of the layer names.
pub const ROW: f32 = 30.0;
pub const NAMES: f32 = 208.0;
/// One frame of the timeline.
pub const FRAME: f32 = 14.0;
/// The floating tool rail's buttons.
pub const TOOL: f32 = 40.0;
/// The gap between panels, and their corner radius.
pub const GAP: f32 = 8.0;
pub const RADIUS: f32 = 14.0;
/// Controls: their height and corner radius.
pub const CONTROL: f32 = 32.0;
pub const CONTROL_RADIUS: f32 = 9.0;

/// The tools of the floating rail: icon name and label.
pub const TOOLS: [(&str, &str); 4] = [("plus", "Add"), ("cursor", "Select"), ("nodes", "Edit nodes"), ("hand", "Pan")];
/// The workspaces of the band's switch.
pub const WORKSPACES: [&str; 3] = ["Animate", "Draw", "Build"];
/// The tabs of the right panel.
pub const PANELS: [&str; 3] = ["Properties", "VFX", "Library"];
