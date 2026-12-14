//! Timeline models and input policy. The session owns the playhead and edits; views only report input.
pub mod audio;
#[cfg(feature = "engine")]
pub mod effects;
pub mod easing;
pub mod geometry;
#[cfg(feature = "engine")]
mod panel;
#[cfg(feature = "engine")]
mod projection;
#[cfg(feature = "engine")]
pub mod thumbnails;
pub mod sync;
pub mod transport;
use crate::{commands::CommandId, i18n::Msg, identity::DocumentId, settings::TimelineMode};
#[cfg(feature = "engine")]
pub use panel::Panel;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub document: DocumentId,
    pub lineage: u64,
    pub revision: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Exposure {
    pub tick: u32,
    pub end: u32,
    pub empty: bool,
    /// The pose eases toward the next key (it is not held and the next key is not blank).
    pub tween: bool,
    /// How the key eases toward the next one (`keyframe-easing.mjs`).
    pub easing: easing::Easing,
}
/// What a row of the sheet is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowKind {
    Camera,
    Scene,
    Folder,
    #[default]
    Layer,
}
/// Today's six layer colours (`src/layers.mjs` `LAYER_COLORS`), in order.
pub const LAYER_COLORS: [(&str, [u8; 3]); 6] = [
    ("blue", [0x33, 0x99, 0xee]),
    ("violet", [0x99, 0x66, 0xdd]),
    ("rose", [0xdf, 0x66, 0x90]),
    ("orange", [0xd9, 0x90, 0x35]),
    ("green", [0x43, 0xa8, 0x78]),
    ("teal", [0x36, 0xa8, 0xb5]),
];
/// Onion skins as the timeline shows them: on or off, and how many frames before and after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Onion {
    pub on: bool,
    pub before: u32,
    pub after: u32,
    /// The onion settings window (`onion-controls.mjs`, `settings.mjs` defaults): how strong (percent), for all figures
    /// or the selected ones, tinted, faded with distance, the range drawn on the ruler, sampled every key or every
    /// `step` frames, drawn over the figures, joined figures together, the camera's outline, and each side's colour.
    pub opacity: u8,
    pub selected_only: bool,
    pub tint: bool,
    pub fade: bool,
    pub markers: bool,
    pub every_frame: bool,
    pub step: u32,
    pub on_top: bool,
    pub joined: bool,
    pub camera: bool,
    pub before_color: [u8; 3],
    pub after_color: [u8; 3],
}
impl Default for Onion {
    fn default() -> Self {
        Self {
            on: false,
            before: 1,
            after: 1,
            opacity: 14,
            selected_only: false,
            tint: true,
            fade: true,
            markers: true,
            every_frame: false,
            step: 1,
            on_top: false,
            joined: true,
            camera: false,
            before_color: [0xe7, 0x6b, 0x70],
            after_color: [0x54, 0x9d, 0xe7],
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub index: usize,
    pub id: String,
    pub name: crate::i18n::Label,
    pub depth: usize,
    pub locked: bool,
    pub hidden: bool,
    pub folder: bool,
    pub kind: RowKind,
    /// An index into `LAYER_COLORS`.
    pub color: Option<usize>,
    pub drawing: bool,
    /// A folder whose layers are folded away.
    pub collapsed: bool,
    /// Changes whenever anything the row shows changes (its keys included), so a view can keep a row it drew.
    pub version: u64,
    pub exposures: Vec<Exposure>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub index: usize,
    pub tick: u32,
    pub end: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub identity: Option<Identity>,
    pub mode: TimelineMode,
    pub pending: bool,
    pub tick: f64,
    pub total: u32,
    pub fps: f64,
    pub active_layer: String,
    pub row_count: usize,
    pub first_row: usize,
    pub layers: Vec<Layer>,
    pub card_count: usize,
    pub first_card: usize,
    pub cards: Vec<Card>,
    pub selected_layers: std::sync::Arc<[String]>,
    pub selected: Selection,
    pub geometry: geometry::Geometry,
    pub transport: transport::Model,
    pub disabled: Option<Msg>,
    pub editor: Option<CommandId>,
    /// Find layers: the rows whose names hold these words (and the folders they are in).
    pub filter: String,
    pub onion: Onion,
    pub auto_key: bool,
    /// The layer being renamed in place.
    pub renaming: Option<String>,
    /// The Simple card that holds the frame on show, wherever the strip is scrolled.
    pub current_card: Option<Card>,
    /// The longest hold among the Simple cards, the scale of their duration bars.
    pub longest_card: u32,
    /// The animation has sound.
    pub audible: bool,
    /// The selected keys' easing, when they share one; `None` when they differ or nothing is chosen.
    pub easing: Option<easing::Easing>,
    /// Copy and Cut have frames to take; Paste has frames to put.
    pub can_copy: bool,
    pub can_paste: bool,
    /// The selected exposure's end, which drags longer or shorter: the layer, its key and where it ends.
    pub grip: Option<Grip>,
    /// The sound under the sheet: its tracks, clips and their waveforms.
    pub audio: audio::Lane,
    /// The pictures of the frames on show (Simple mode's cards).
    pub thumbnails: Thumbnails,
}
/// The end of an exposure, as the sheet draws its grip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grip {
    pub layer: String,
    pub tick: u32,
    pub end: u32,
}
/// One frame's picture, straight RGBA. Equal when it is the same picture (`id`), never by its bytes.
#[derive(Clone, Debug)]
pub struct Thumbnail {
    pub id: u64,
    pub tick: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<[u8]>,
}
impl PartialEq for Thumbnail {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
/// The pictures of the cards in view, in the order of `Model::cards`; `None` until a card's picture is made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thumbnails {
    pub cards: Vec<Option<Thumbnail>>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            identity: None,
            mode: TimelineMode::Advanced,
            pending: true,
            tick: 0.,
            total: 0,
            fps: 24.,
            active_layer: String::new(),
            row_count: 0,
            first_row: 0,
            layers: Vec::new(),
            card_count: 0,
            first_card: 0,
            cards: Vec::new(),
            selected_layers: Default::default(),
            selected: Selection::default(),
            geometry: Default::default(),
            transport: Default::default(),
            disabled: None,
            editor: None,
            filter: String::new(),
            onion: Onion::default(),
            auto_key: false,
            renaming: None,
            current_card: None,
            longest_card: 1,
            audible: false,
            easing: None,
            can_copy: false,
            can_paste: false,
            grip: None,
            audio: audio::Lane { scrub_sound: true, ..Default::default() },
            thumbnails: Thumbnails::default(),
        }
    }
}
/// Compact, ordered timeline selection. Expansion is only at an actual legacy range-edit boundary.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Selection {
    #[default]
    Empty,
    Span {
        first: usize,
        last: usize,
    },
    Items(std::sync::Arc<[usize]>),
}
impl Selection {
    pub fn len(&self) -> usize {
        match self {
            Self::Empty => 0,
            Self::Span { first, last } => last.checked_sub(*first).map_or(0, |length| length.saturating_add(1)),
            Self::Items(items) => items.len(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn contains(&self, at: usize) -> bool {
        match self {
            Self::Empty => false,
            Self::Span { first, last } => (*first..=*last).contains(&at),
            Self::Items(items) => items.contains(&at),
        }
    }
    pub fn first(&self) -> Option<usize> {
        self.iter().next()
    }
    pub fn last(&self) -> Option<usize> {
        match self {
            Self::Empty => None,
            Self::Span { last, .. } => Some(*last),
            Self::Items(items) => items.last().copied(),
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        let (first, len) = match self {
            Self::Span { first, .. } => (*first, self.len()),
            _ => (0, self.len()),
        };
        (0..len).map(move |i| if let Self::Items(items) = self { items[i] } else { first + i })
    }
    pub fn items(items: Vec<usize>) -> Self {
        let mut seen = std::collections::HashSet::new();
        Self::Items(items.into_iter().filter(|i| seen.insert(*i)).collect())
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub extend: bool,
    pub toggle: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Begin,
    Move,
    End,
    Cancel,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    None,
    /// Registry transport navigation outside the timeline's cell context.
    GlobalNavigation,
    Modifiers(Modifiers),
    Number(f64),
    /// VFX key navigation keeps the existing allowBeyondEnd rule in either timeline mode.
    EffectKey(f64),
    Range { first: f64, last: f64 },
    /// Remove an explicit preview range so later additions remain visible in playback.
    EntireRange,
    Layer { id: String, modifiers: Modifiers },
    Cell { point: [f64; 2], modifiers: Modifiers },
    /// A front end with its own timeline geometry identifies a layer and tick directly.
    CellAt { id: String, tick: u32, modifiers: Modifiers },
    Card { index: usize, modifiers: Modifiers },
    Scrub { phase: Phase, x: f64 },
}
/// What the person does to the sheet's layers, keys and cards beyond the registry's commands.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    /// A new layer above the selected one (a drawing layer when `drawing`), named for typing.
    NewLayer { drawing: bool },
    NewFolder,
    DeleteLayer { id: String },
    RenameLayer { id: String, name: String },
    /// Start or stop renaming a row in place.
    Rename(Option<String>),
    Visible { id: String, visible: bool },
    Locked { id: String, locked: bool },
    Color { id: String, color: Option<usize> },
    /// Move a layer one step up (-1) or down (+1) the list.
    Step { id: String, by: i64 },
    /// Move a layer to another display row (a drag).
    Reorder { id: String, to: usize },
    /// Fold or unfold a folder.
    Collapse { id: String },
    /// Find layers.
    Filter(String),
    /// Move the selected keys `by` frames (a drag of the selection), copying them when `copy`.
    MoveKeys { by: i64, copy: bool },
    /// Simple mode: a copy of a card after it, a card's removal, and how many frames a card holds (its bar's drag).
    DuplicateCard { index: usize },
    DeleteCard { index: usize },
    Hold { index: usize, frames: u32 },
    /// Onion skins' frames before and after.
    Onion { before: u32, after: u32 },
    /// Every onion setting at once (the onion settings window).
    OnionSettings(Onion),
    ShowAllLayers,
    UnlockAllLayers,
    /// The selected frames (Simple mode: the selected cards) to the clipboard, and back at the selected cell.
    Copy,
    Cut,
    Paste,
    /// The selected keys' easing (`layer-timeline.mjs` `applyEasing`).
    Easing(easing::Easing),
    /// How many frames an exposure holds: its end dragged (`frames` from its key at `tick`).
    Resize { id: String, tick: u32, frames: u32 },
    /// A copy of a layer and its frames above it, named "… copy" (today's Draw layer menu).
    DuplicateLayer { id: String },
    /// The sound under the sheet (`audio-timeline.mjs`).
    Audio(audio::Edit),
    /// A registry frame command (Add frame, Extend, the blank and copied keys, Remove frames, Clear keys), as the
    /// registry runs it; kept here when it waits for the document.
    Frame(CommandId),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Action { id: CommandId, payload: Payload, now: u64 },
    Viewport { width: f64, height: f64 },
    Scroll { x: f64, y: f64 },
    /// Pixels per frame, keeping the frame under `anchor` (points from the frames' left edge) in place; the playhead
    /// when none.
    Zoom { tick_width: f64, anchor: Option<f64> },
    /// The whole animation in the sheet's width.
    Fit,
    Edit(Edit),
    Wake { now: u64 },
    RasterExport(bool),
    /// The pointer while a range of cells or keys is dragged (points from the sheet's top-left), so the sheet scrolls at
    /// its edges; `None` when the drag ends. `extend` grows the selection to the cell under it as the sheet scrolls.
    EdgeDrag { point: Option<[f64; 2]>, origin: f64, extend: bool, now: u64 },
}
