//! Engine-free VFX view contract. Rows are projected by the owner; views never read a document.

use crate::{
    commands::CommandId,
    field::Role,
    focus::{FocusId, HistoryOwner, InputRole},
    i18n::{Label, Msg},
    identity::DocumentId,
};
use std::sync::Arc;
pub mod ids;

pub type Id = Arc<str>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Scene,
    Figure(u32),
    Segment {
        uid: u32,
        handle: u32,
        figure_type: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    #[default]
    Selection,
    Figure,
    Connected,
    Scene,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    Playhead,
    Selected,
    All,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CatalogueMode {
    #[default]
    Effects,
    Presets,
}

/// Identity includes the owner: legacy ids need not be unique across figures.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RowId {
    Clip(Id),
    Legacy { target: Target, effect: Id },
    Member { clip: Id, effect: Id },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Property {
    Parameter(Id),
    Strength,
    Start,
    Duration,
    FadeIn,
    FadeOut,
    Offset,
    ShadowAngle,
    ShadowDistance,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub row: RowId,
    pub property: Property,
}

/// A read projection is usable only for this complete identity. Pending projections expose no stale controls.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    pub document: DocumentId,
    pub lineage: u64,
    pub revision: u64,
    pub tick: f64,
    pub targets: Vec<Target>,
    pub scope: Scope,
    pub view_generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Focus {
    pub id: FocusId,
    pub role: InputRole,
    pub history: HistoryOwner,
    pub field: Option<Role>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub command: CommandId,
    pub payload: super::Payload,
    pub label: Msg,
    pub icon: Option<&'static str>,
    pub disabled: bool,
    pub pressed: Option<bool>,
    pub focus: Focus,
    pub separator_before: bool,
    /// The opener's exact destination. Views only add their measured anchor.
    pub popup: Option<super::PopupKind>,
    pub danger: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub first: usize,
    pub count: usize,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            first: 0,
            count: 128,
        }
    }
}

/// The reference outlines the whole hovered row; it does not choose a before/after half.
#[derive(Clone, Debug, PartialEq)]
pub struct RowDrag {
    pub source: RowId,
    pub active: bool,
    pub drop_target: Option<RowId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionRow<T> {
    pub value: T,
    pub label: Label,
    pub disabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub identity: Option<Identity>,
    pub visible: bool,
    pub pending: bool,
    pub target: Label,
    pub target_icon: &'static str,
    pub scope: Scope,
    pub scopes: Vec<OptionRow<Scope>>,
    pub filter: Filter,
    pub filters: Vec<OptionRow<Filter>>,
    pub query: String,
    pub total: usize,
    pub locked: bool,
    pub warnings: Vec<Msg>,
    pub actions: Vec<Action>,
    pub rows: Vec<EffectRow>,
    pub rows_offset: usize,
    pub rows_total: usize,
    pub empty: Option<Msg>,
    pub empty_text: Option<Msg>,
    pub empty_actions: Vec<Action>,
    pub viewport: Viewport,
    pub row_drag: Option<RowDrag>,
    pub suggestions: Vec<CatalogueItem>,
    pub keys: Option<KeyNavigation>,
    pub popup: Option<Popup>,
    pub presets: PresetStatus,
    pub aim: Option<Aim>,
    pub gizmos: Vec<super::gizmo::Handle>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            identity: None,
            visible: false,
            pending: true,
            target: Label::key("vfxInspector.effects"),
            target_icon: "effects",
            scope: Scope::Selection,
            scopes: Vec::new(),
            filter: Filter::Playhead,
            filters: Vec::new(),
            query: String::new(),
            total: 0,
            locked: true,
            warnings: Vec::new(),
            actions: Vec::new(),
            rows: Vec::new(),
            rows_offset: 0,
            rows_total: 0,
            empty: None,
            empty_text: None,
            empty_actions: Vec::new(),
            viewport: Viewport::default(),
            row_drag: None,
            suggestions: Vec::new(),
            keys: None,
            popup: None,
            presets: PresetStatus::Loading,
            aim: None,
            gizmos: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectRow {
    pub id: RowId,
    pub name: Label,
    pub icon: &'static str,
    pub category: Label,
    pub owner: Label,
    pub enabled: bool,
    pub selected: bool,
    pub expanded: bool,
    pub locked: bool,
    pub range: Option<Label>,
    pub actions: Vec<Action>,
    pub fields: Vec<Field>,
    pub advanced_open: bool,
    pub members: Vec<EffectRow>,
    pub timing: Option<Timing>,
    pub rename: Option<TextDraft>,
    pub aim: Option<Aim>,
    pub focus: Focus,
    pub rename_focus: Focus,
    pub drag_focus: Focus,
    pub can_reorder: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub binding: Binding,
    pub label: Label,
    pub description: Option<Msg>,
    pub advanced: bool,
    pub disabled: bool,
    pub control: Control,
    pub key: Option<KeyState>,
    pub focus: Focus,
    pub scrub_focus: Focus,
    pub slider_focus: Focus,
    pub key_focus: Focus,
    pub popup: Option<super::PopupKind>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Number(Number),
    Toggle(bool),
    Choice {
        value: f64,
        options: Vec<OptionRow<f64>>,
    },
    Paint(Paint),
}

/// Values and limits are already in display units. The core reverses percentage/start offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct Number {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub precision: usize,
    pub unit: &'static str,
    pub slider: bool,
    pub draft: Option<TextDraft>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TextDraft {
    pub text: String,
    pub invalid: Option<Msg>,
    pub max_utf16: Option<usize>,
}

/// Opaque lossless paint JSON is returned unchanged unless the picker edits it. Swatch data is display-only.
/// This preserves gradients, alpha and future fields that the old Inspector's RGB-only Paint cannot express.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub json: Id,
    pub kind: Id,
    pub stops: Vec<PaintStop>,
    pub caption: Label,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PaintStop {
    pub offset: f64,
    pub color: [u8; 3],
    pub opacity: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub whole_animation: bool,
    pub start: Option<Field>,
    pub duration: Option<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyState {
    pub property: Id,
    pub animated: bool,
    pub on_key: bool,
    pub selected: bool,
    pub disabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    Auto,
    EaseIn,
    EaseOut,
    Constant,
}
#[derive(Clone, Debug, PartialEq)]
pub struct KeyNavigation {
    pub clip: Id,
    pub label: Label,
    pub previous: Option<f64>,
    pub next: Option<f64>,
    pub selected: Option<KeyState>,
    pub easing: Option<Easing>,
    pub easings: Vec<OptionRow<Easing>>,
    pub disabled: bool,
    pub popup: super::PopupKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub property: Id,
    pub label: Label,
    pub group: Label,
    pub selected: bool,
    pub animated: bool,
    pub enabled: bool,
    pub group_id: Id,
    pub visible: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelGroup {
    pub id: Id,
    pub label: Label,
    pub icon: &'static str,
    pub show_heading: bool,
    pub selected: bool,
    pub indeterminate: bool,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum CatalogueId {
    Effect(Id),
    Builtin(Id),
    User(Id),
}
#[derive(Clone, Debug, PartialEq)]
pub struct CatalogueItem {
    pub id: CatalogueId,
    pub name: Label,
    pub description: Label,
    /// Empty-state caption (category, Generated, Look or My preset summary).
    pub suggestion_meta: Option<Label>,
    pub category: Label,
    /// Tile tint can differ from the catalogue section (a single-effect My preset).
    pub tile_category: Label,
    pub icon: &'static str,
    pub disabled: bool,
    pub reason: Option<Msg>,
    pub preview: Option<Preview>,
    pub actions: Vec<Action>,
    pub effect_count: usize,
}
/// An engine-produced, bounded still. The view only uploads these pixels; it never generates a preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PresetStatus {
    Loading,
    Ready,
    Writing,
    Saved { until: u64 },
    Failed(Msg),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Aim {
    pub row: RowId,
    pub label: Label,
    pub picking: bool,
    pub can_clear: bool,
    pub disabled: bool,
    pub pick_focus: Focus,
    pub clear_focus: Focus,
}

/// The shared overlay host owns geometry, dismissal, entry phase, hotkeys and focus return.
#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub anchor: crate::overlay::placement::Rect,
    pub overlay: u64,
    pub invoker: FocusId,
    pub body: PopupBody,
}
#[derive(Clone, Debug, PartialEq)]
pub enum PopupBody {
    Catalogue {
        mode: CatalogueMode,
        query: String,
        category: Option<Id>,
        categories: Vec<OptionRow<Id>>,
        items: Vec<CatalogueItem>,
        combine: Option<Id>,
    },
    Menu {
        title: Label,
        actions: Vec<Action>,
    },
    Channels {
        clip: Id,
        channels: Vec<Channel>,
        groups: Vec<ChannelGroup>,
        query: String,
        searchable: bool,
        all: bool,
        animated: bool,
    },
    PresetName {
        title: Msg,
        draft: TextDraft,
        confirm: Action,
    },
    Confirm {
        title: Msg,
        description: Msg,
        confirm: Action,
    },
    Paint {
        binding: Binding,
        paint: Paint,
    },
}
