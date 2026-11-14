//! What the Library panel's views show: plain data, no engine type, no finished text (`docs/native/plans/L1.md` on the `native-next` branch).
//!
//! The core builds a [`Model`] from the panel's state; `styk-ui` draws it and sends [`super::Event`]s and registry
//! commands. Every rule a view would otherwise apply (which cards show, the tab stop, the hint under a card, which
//! menu rows are enabled, where each card sits) is decided here. Text is a [`Label`] or a [`Msg`] with today's keys.

use std::sync::Arc;

use crate::focus::FocusId;
use crate::i18n::{Label, Msg};

/// One item of a listing, by the panel's identity: stable across refreshes for the same store-relative path, never
/// reused for another path while the panel lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u64);

/// The library a person browses (the source switch). Community is L1b: its button shows, disabled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source { #[default] Mine, Community }

/// The `Show` select (`all`, `figure`, `movieclip`). Figures include sets; folders always show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter { #[default] All, Figures, Movieclips }
impl Filter {
    pub const ALL: [Filter; 3] = [Filter::All, Filter::Figures, Filter::Movieclips];
    pub fn label(self) -> Label {
        Label::key(match self { Filter::All => "userLibrary.all", Filter::Figures => "userLibrary.figures", Filter::Movieclips => "userLibrary.movieclips" })
    }
}

/// What an item is (`figure`, `set`, `movieclip`, `folder`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Figure, Set, Movieclip, Folder }
impl Kind {
    /// The kind line under the name and the badge's title (`KIND_KEYS`).
    pub fn label(self) -> Label {
        Label::key(match self { Kind::Folder => "userLibrary.folder", Kind::Movieclip => "userLibrary.movieclip", Kind::Set => "userLibrary.figureSet", Kind::Figure => "userLibrary.figure" })
    }
}

/// The Preview background override (Library options › Preview background), session only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background { #[default] Auto, Light, Dark }

/// The backdrop behind transparent artwork (`LIBRARY_MATTES`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Matte { Light, #[default] Neutral, Dark }
impl Matte {
    /// `#edf0f4`, `#858b94`, `#343b47` as RGB.
    pub const fn rgb(self) -> [u8; 3] {
        match self { Matte::Light => [0xed, 0xf0, 0xf4], Matte::Neutral => [0x85, 0x8b, 0x94], Matte::Dark => [0x34, 0x3b, 0x47] }
    }
}

/// Decoded pixels: straight-alpha RGBA8, row-major. `id` is unique per decoded picture (a view caches its texture by it).
#[derive(Debug, PartialEq, Eq)]
pub struct Picture { pub id: u64, pub width: u32, pub height: u32, pub rgba: Arc<[u8]> }

/// A card's picture area.
#[derive(Clone, Debug, PartialEq)]
pub enum Thumbnail {
    /// A folder's glyph on the library tint.
    Folder,
    /// Not loaded yet (the loading shimmer).
    Loading,
    /// The poster on its matte (the matte already honours the Preview background override).
    Ready { picture: Arc<Picture>, matte: Matte },
    /// The person glyph; tooltip `userLibrary.previewUnavailableForThisFile`.
    Unavailable,
}

/// The hover animation playing on a movieclip card: the newest frame and the progress line.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing { pub frame: Arc<Picture>, pub matte: Matte, /** `(tick + 1) / duration`, 0 to 1. */ pub progress: f32 }

/// A card's badge (movieclip `play`, set `duplicate`), titled by the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge { Clip, Set }

/// One card of the grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: ItemId,
    /// The card's own focus target (`ids::card`): where the tooltip host measures it.
    pub focus: FocusId,
    pub name: Label,
    pub kind: Kind,
    pub badge: Option<Badge>,
    pub thumbnail: Thumbnail,
    /// Movieclips: `libraryHoverPreview.hoverToPlay`, or `libraryHoverPreview.playing` while it plays.
    pub hint: Option<Label>,
    pub playing: Option<Playing>,
    /// The card's tooltip (by kind; `libraryHoverPreview.animationPreviewUnavailable...` after a failed hover).
    pub tooltip: Msg,
    /// `userLibrary.assetLabel` {name, kind}: the option's accessible name.
    pub accessible: Msg,
    /// `userLibrary.actionsFor` {name}: the More button's accessible name.
    pub more: Msg,
    pub selected: bool,
    /// A folder under a dragged item that may move into it.
    pub drop_target: bool,
    /// The card being dragged.
    pub dragging: bool,
    /// The card's name is an input (inline rename): draw [`Model::rename`] in its place.
    pub renaming: bool,
}

/// Where each card sits, from today's `.library-grid` rule (`repeat(auto-fill, minmax(112px, 1fr))`, gaps 12 x 10) on
/// the content width the dock gives the panel. Rectangles are relative to the grid's top-left, in logical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub card_width: f64,
    pub card_height: f64,
    /// One per card of [`Model::cards`], in order.
    pub rects: Vec<crate::layout::Rect>,
    /// The grid's whole height (the scrolled content).
    pub height: f64,
}

/// One part of the location row's breadcrumb (`Library › folder › ...`).
#[derive(Clone, Debug, PartialEq)]
pub struct Crumb {
    /// The store-relative folder it opens (`""` is the root).
    pub folder: Arc<str>,
    pub label: Label,
    /// The root's title is the library's path on disk; a folder's is its name.
    pub title: Label,
    /// The last part (`aria-current="location"`).
    pub current: bool,
    /// A dragged item may move here.
    pub drop_target: bool,
}

/// What the empty grid says, and the actions it offers (`renderEmpty`).
#[derive(Clone, Debug, PartialEq)]
pub struct Empty { pub title: Label, pub text: Option<Label>, pub actions: Vec<EmptyAction> }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyAction {
    /// `userLibrary.clearSearch`: clears the search and the filter, then focuses the search.
    ClearSearch,
    /// `userLibrary.browseTheCommunityLibrary`.
    BrowseCommunity,
    /// `userLibrary.rigExamples`: runs `CommandId::RigExamples`.
    RigExamples,
}
impl EmptyAction {
    pub fn label(self) -> Label {
        Label::key(match self { EmptyAction::ClearSearch => "userLibrary.clearSearch", EmptyAction::BrowseCommunity => "userLibrary.browseTheCommunityLibrary", EmptyAction::RigExamples => "userLibrary.rigExamples" })
    }
}

/// The status line: success fades after 6 s (the core clears it), an error stays until the next action.
#[derive(Clone, Debug, PartialEq)]
pub struct Status { pub text: Label, pub error: bool }

/// Add selection (the panel's foot) and Add to library (Properties' foot).
#[derive(Clone, Debug, PartialEq)]
pub struct AddButton {
    /// `userLibrary.addSelection`, `userLibrary.addFigures` {count}, or `userLibrary.addToLibrary` in Properties.
    pub label: Msg,
    pub enabled: bool,
    /// `userLibrary.saveTheSelectionInValue` {value} or `userLibrary.selectFiguresOrAMovieclipToAddThem`.
    pub tooltip: Msg,
}

/// The inline rename's input.
#[derive(Clone, Debug, PartialEq)]
pub struct Rename { pub item: ItemId, pub text: String, /** At most 120 characters (`maxLength`). */ pub max: usize }

/// One row of the Move dialog's folder list.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveRow {
    /// The folder the row browses to (`""` is the root).
    pub folder: Arc<str>,
    pub label: Label,
    /// The back row's accessible name (`userLibrary.folderLocation` or `userLibrary.myLibrary`).
    pub accessible: Option<Label>,
    /// The first row, a back chevron to the parent; the others show a folder glyph.
    pub parent: bool,
    pub focus: FocusId,
}

/// A modal dialog of the panel; its overlay id is the stack's (close it through the overlay host).
#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// `userLibrary.newFolder`: "In {path}", the name field (default "New folder", max 120), the error line,
    /// Cancel and Create folder.
    NewFolder { overlay: u64, place: Msg, name: String, max: usize, error: Option<Label>, busy: bool },
    /// `userLibrary.move` {name}: the location, the folder rows (or `userLibrary.noFoldersHere`), Cancel, Move here.
    Move { overlay: u64, title: Msg, location: Msg, rows: Vec<MoveRow>, empty: bool, error: Option<Label>, busy: bool },
    /// `userLibrary.remove` {name}: the explanation, the error line, Cancel (focused first) and the danger button.
    Remove { overlay: u64, title: Msg, text: Msg, button: Label, error: Option<Label>, busy: bool },
}

/// Where a dragged item would land, and what the ghost's hint says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination { None, Folder(ItemId), Crumb(usize), Stage }

/// The drag ghost: it follows the pointer at (+14, +14).
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub item: ItemId,
    pub name: Label,
    pub picture: Option<Arc<Picture>>,
    pub matte: Matte,
    /// `libraryDrag.dropOnAFolderOrCanvas`, `libraryDrag.dropOnAFolder`, `libraryDrag.addToScene`, `libraryDrag.moveToName`.
    pub hint: Msg,
    /// The pointer, in window coordinates.
    pub at: [f32; 2],
    pub destination: Destination,
}

/// The whole panel, as its views draw it.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub source: Source,
    /// The Community button's enabled state (false until L1b).
    pub community: bool,
    /// The store answered at least once; `false` shows the unavailable empty state.
    pub available: bool,
    pub search: String,
    pub filter: Filter,
    pub crumbs: Vec<Crumb>,
    /// `counts.items` {count}.
    pub count: Msg,
    pub cards: Vec<Card>,
    pub grid: Grid,
    /// The grid's one tab stop: the selected card, else the first.
    pub tab_stop: Option<ItemId>,
    pub empty: Option<Empty>,
    pub status: Option<Status>,
    pub add: AddButton,
    /// Properties' foot: shown only with a selection and an available library.
    pub properties_add: Option<AddButton>,
    pub background: Background,
    pub rename: Option<Rename>,
    pub dialog: Option<Dialog>,
    pub ghost: Option<Ghost>,
    /// The stage is outlined as the drop target.
    pub stage_drop: bool,
    /// A store operation is running (controls the reference disables while `busy`).
    pub busy: bool,
}

/// Requests the views carry out on their own widget state (a scroll offset); the core never reads it back except as
/// [`super::Event::Viewport`].
#[derive(Clone, Debug, PartialEq)]
pub enum ViewRequest {
    /// `scrollIntoView({block: 'nearest'})`, or `'center'` (the grid's scroller).
    Reveal { item: ItemId, center: bool },
    /// The drag's edge auto-scroll: `±10` px this frame.
    ScrollBy(f32),
}

/// The panel's focus targets: `1 << 44` and up, apart from every other owner's range. Ranges are sized to the model's
/// own limits ([`super::MAX_CRUMBS`], [`super::MAX_ENTRIES`]), so no two controls share an id.
pub mod ids {
    use super::FocusId;
    const BASE: u64 = 1 << 44;
    /// One past the panel's last id (the cards' range ends there).
    const END: u64 = CARD + u32::MAX as u64 + 1;
    /// The panel owns this focus target.
    pub fn owns(id: FocusId) -> bool { (BASE..END).contains(&id.0) }
    pub const SOURCE_MINE: FocusId = FocusId(BASE);
    pub const SOURCE_COMMUNITY: FocusId = FocusId(BASE + 1);
    pub const SEARCH: FocusId = FocusId(BASE + 2);
    pub const FILTER: FocusId = FocusId(BASE + 3);
    pub const OPTIONS: FocusId = FocusId(BASE + 4);
    pub const NEW_FOLDER: FocusId = FocusId(BASE + 5);
    /// The card grid: one listbox, one tab stop; the selected card is its active option.
    pub const GRID: FocusId = FocusId(BASE + 6);
    pub const RENAME: FocusId = FocusId(BASE + 7);
    pub const ADD: FocusId = FocusId(BASE + 8);
    pub const PROPERTIES_ADD: FocusId = FocusId(BASE + 9);
    pub const DIALOG_NAME: FocusId = FocusId(BASE + 10);
    pub const DIALOG_CANCEL: FocusId = FocusId(BASE + 11);
    pub const DIALOG_SUBMIT: FocusId = FocusId(BASE + 12);
    const EMPTY: u64 = BASE + 0x10;
    /// The cards: one id per [`super::ItemId`] (at most `u32::MAX`, the panel's own limit), after every other range.
    const CARD: u64 = BASE + 0x40_0000;
    const CRUMB: u64 = BASE + 0x1000;
    const MOVE_ROW: u64 = BASE + 0x10_0000;
    /// An empty state's action button.
    pub fn empty(index: usize) -> FocusId { FocusId(EMPTY + index.min(3) as u64) }
    /// A breadcrumb part (at most [`super::super::MAX_CRUMBS`]).
    pub fn crumb(index: usize) -> FocusId { FocusId(CRUMB + index.min(super::super::MAX_CRUMBS - 1) as u64) }
    /// A card's own target. Item identities never pass `u32::MAX` (the panel refuses more), so two cards never share one.
    pub fn card(item: super::ItemId) -> FocusId { FocusId(CARD + item.0.min(u64::from(u32::MAX))) }
    /// A Move dialog row (at most [`super::super::MAX_ENTRIES`] + 1 rows).
    pub fn move_row(index: usize) -> FocusId { FocusId(MOVE_ROW + index.min(super::super::MAX_ENTRIES) as u64) }
}
