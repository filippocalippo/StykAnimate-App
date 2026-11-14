//! VFX panel owner and its plain view messages. The effects themselves: `docs/engine/vfx.md`.
#[cfg(feature = "engine")]
mod contexts;
#[cfg(feature = "engine")]
mod draws;
mod focus;
pub mod gizmo;
pub mod model;
#[cfg(feature = "engine")]
mod panel;
#[cfg(feature = "engine")]
pub mod presets;
#[cfg(feature = "engine")]
mod previews;
#[cfg(feature = "engine")]
mod recipes;
#[cfg(all(feature = "engine", feature = "testing"))]
pub mod testing;
#[cfg(feature = "engine")]
pub use panel::Panel;
/// Every effect of the document by what it is on (the phone's Effects tab).
#[cfg(feature = "engine")]
pub use panel::overview;
/// An effect's name as the panel shows it (its kind's, e.g. "Glow").
#[cfg(feature = "engine")]
pub(crate) use contexts::name as effect_name;

use crate::{commands::CommandId, focus::FocusId, overlay::placement::Rect};
use model::{Binding, CatalogueId, Easing, Filter, Id, RowId, Scope};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Payload {
    #[default]
    None,
    Row(RowId),
    Binding(Binding),
    Catalogue(CatalogueId),
    /// Clip channel descriptor, e.g. `vfx1:blur:<id>:radius`.
    Channel {
        clip: Id,
        property: Id,
    },
    Reorder {
        row: RowId,
        index: usize,
    },
    Name {
        id: Option<Id>,
        text: String,
    },
    Seek(f64),
    /// The legacy stack clipboard is independent of the session's clip clipboard.
    LegacyClipboard,
    Scope(Scope),
    Filter(Filter),
}

#[derive(Clone, Debug, PartialEq)]
pub enum PopupKind {
    Catalogue { combine: Option<Id> },
    RowMenu(RowId),
    PresetMenu(Id),
    Channels(Id),
    SavePreset(Id),
    RenamePreset(Id),
    DeletePreset(Id),
    Paint(Binding),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Visible(bool),
    Scope(Scope),
    Filter(Filter),
    Search(String),
    /// Visible top-level rows plus overscan; the owner caps the requested count.
    Viewport {
        first: usize,
        count: usize,
    },
    Select(RowId),
    Expand {
        row: RowId,
        open: bool,
    },
    Advanced {
        row: RowId,
        open: bool,
    },
    Action {
        id: CommandId,
        payload: Payload,
    },
    /// The exact same number-field protocol as Properties (focus/blur/input/scrub/key/Enter/Escape).
    Field {
        binding: Binding,
        event: crate::inspector::FieldEvent,
    },
    Toggle {
        binding: Binding,
        value: bool,
    },
    Choose {
        binding: Binding,
        value: f64,
    },
    ChooseStep {
        binding: Binding,
        direction: i32,
    },
    Slider {
        binding: Binding,
        event: SliderEvent,
    },
    RowDrag(RowDragEvent),
    Paint {
        binding: Binding,
        json: Id,
    },
    Rename {
        row: RowId,
        event: TextEvent,
    },
    Timing {
        clip: Id,
        whole_animation: bool,
    },
    Easing {
        clip: Id,
        property: Id,
        easing: Easing,
    },
    Channels {
        clip: Id,
        selection: ChannelSelection,
    },
    ChannelSearch(String),
    Open {
        kind: PopupKind,
        anchor: Rect,
        invoker: FocusId,
        keyboard: bool,
    },
    ClosePopup,
    CatalogueMode(model::CatalogueMode),
    CatalogueSearch(String),
    CatalogueCategory(Option<Id>),
    PresetName(TextEvent),
    Aim {
        row: RowId,
        target: AimTarget,
    },
    Gizmo(gizmo::Event),
    GizmoEnvironment(gizmo::Environment),
    /// Host-only maintenance, also accepted behind the document-quit input fence.
    Wake {
        now: u64,
    },
    Finish {
        now: u64,
    },
    Abandon,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextEvent {
    Begin,
    Input(String),
    Enter,
    Blur,
    Escape,
}

/// Values are absolute display-unit values, never typed text or scrub deltas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderEvent {
    Begin,
    Move { value: f64 },
    End,
    Cancel,
}

/// Windows Chromium's HTML drag onset: either axis moves at least four logical pixels.
pub const ROW_DRAG_THRESHOLD: f64 = 4.;
#[derive(Clone, Debug, PartialEq)]
pub enum RowDragEvent {
    Begin { row: RowId, x: f64, y: f64 },
    Move { x: f64, y: f64, over: Option<RowId> },
    End,
    Cancel,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ChannelSelection {
    All,
    Animated,
    Only(Id),
    Toggle(Id),
    Group { effect: Id, selected: bool },
    Clear,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AimTarget {
    Handle { uid: u32, handle: i32 },
    Stage(gizmo::Point),
    Cancel,
}

impl Event {
    /// The registry identity of an input intent. Lifecycle wakes are host maintenance, not commands.
    pub fn command(&self) -> Option<CommandId> {
        use CommandId::*;
        Some(match self {
            Self::Action { id, .. } => *id,
            Self::Visible(_) => PanelToggleVfx,
            Self::Scope(_) => VfxScope,
            Self::Filter(_) | Self::Viewport { .. } => VfxFilter,
            Self::Search(_) => VfxSearch,
            Self::Select(_) => VfxSelect,
            Self::Expand { .. } | Self::Advanced { .. } => VfxDisclosure,
            Self::Field { .. }
            | Self::Toggle { .. }
            | Self::Choose { .. }
            | Self::ChooseStep { .. }
            | Self::Slider { .. } => VfxEdit,
            Self::RowDrag(_) => VfxReorder,
            Self::Paint { .. } => VfxPaint,
            Self::Rename { .. } => VfxRename,
            Self::Timing { .. } => VfxTiming,
            Self::Easing { .. } => VfxEasing,
            Self::Channels { .. } | Self::ChannelSearch(_) => VfxChannels,
            Self::Open { kind, .. } => match kind {
                PopupKind::Catalogue { .. } => VfxCatalogue,
                PopupKind::RowMenu(_) | PopupKind::PresetMenu(_) => VfxMenu,
                PopupKind::Channels(_) => VfxChannels,
                PopupKind::SavePreset(_) => VfxSavePreset,
                PopupKind::RenamePreset(_) => VfxRenamePreset,
                PopupKind::DeletePreset(_) => VfxDeletePreset,
                PopupKind::Paint(_) => VfxPaint,
            },
            Self::ClosePopup => Cancel,
            Self::CatalogueMode(_) | Self::CatalogueSearch(_) | Self::CatalogueCategory(_) => {
                VfxCatalogue
            }
            Self::PresetName(_) => VfxSavePreset,
            Self::Aim { .. } => VfxAimPick,
            Self::Gizmo(_) | Self::GizmoEnvironment(_) => VfxGizmo,
            Self::Wake { .. } | Self::Finish { .. } | Self::Abandon => return None,
        })
    }
}

/// Engine-free view-only panel used by the widget crate's isolated feature build.
#[cfg(not(feature = "engine"))]
#[derive(Default)]
pub struct Panel {
    model: model::Panel,
}
#[cfg(not(feature = "engine"))]
impl Panel {
    pub fn model(&self) -> &model::Panel {
        &self.model
    }
}
