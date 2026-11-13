//! VFX handle contract. B2 owns geometry and edits; A1 owns shared hit arbitration and pointer routing.
use super::model::RowId;
#[cfg(feature = "engine")]
mod logic;
#[cfg(feature = "engine")]
pub(crate) use logic::*;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}
/// Shared-stage inputs supplied by A1's routing owner, never inferred by a panel view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Environment {
    pub effects_enabled: bool,
    pub camera_enabled: bool,
    pub other_drag: bool,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            effects_enabled: true,
            camera_enabled: true,
            other_drag: false,
        }
    }
}
/// A1's shared picker consumes this policy: declaration order resolves equal VFX distances.
pub const HIT_DISTANCE_SQUARED: f64 = 121.;
pub const HIT_BOUNDARY_IS_STRICT: bool = true;
pub const NATIVE_HANDLE_WINS_TIES: bool = true;
pub const FIRST_VFX_HANDLE_WINS_TIES: bool = true;
pub const AIM_PICK_PRECEDES_HANDLES: bool = true;
pub const LEFT_BUTTON_ONLY: bool = true;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Center,
    Radius,
    Width,
    Offset,
    Blur,
    Direction,
    Wavelength,
    Strength,
    Grid,
    Cell,
    Grain,
    Amount,
    Progress,
    Sweep,
    Curvature,
    Spray,
    Emitter,
    Blast,
    Aim,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Handle {
    pub row: RowId,
    pub kind: Kind,
    pub point: Point,
    pub origin: Point,
    pub label: crate::i18n::Msg,
    /// The VFX gesture owns this handle; draw its active marker and label.
    pub active: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Begin {
        row: RowId,
        kind: Kind,
        point: Point,
    },
    Move(Point),
    /// Beam target locking, when present, settles before the gesture's commit.
    End {
        lock: Option<(u32, i32)>,
    },
    Cancel,
}
