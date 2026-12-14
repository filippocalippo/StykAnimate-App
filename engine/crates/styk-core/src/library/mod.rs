//! The Library panel's My library (HO-049 to HO-073; the plan: `docs/native/plans/L1.md` on the `native-next` branch).
//!
//! [`Panel`] owns what the panel shows and what it has asked for: the folder and its listing, search, the Show filter,
//! the selection (an [`ItemId`]), the inline rename, the dialogs' drafts, the status line, the Preview background, the
//! drag and the hover preview. Files are the store's (`styk_services::files`, on the panel's [`lanes`]); the document
//! and the insert's undo entry are the session's, through `Documents`. The views read [`Panel::model`] and send
//! [`Event`]s (`Command::Library`) and registry commands (`library-open`, `library-rename`, `library-menu`,
//! `library-remove`, `library-move`, `library-new-folder`, `library-refresh`, `library-reveal`,
//! `library-background-*`, `add-to-library`).
//!
//! What the panel cannot do itself it asks [`crate::app::Core`] for ([`Ask`]): an insert's barrier and stamp (finish
//! the open edits, pause playback, read where it lands), a documents request, a menu, the Select tool.

pub mod grid;
#[cfg(feature = "engine")]
pub mod lanes;
#[cfg(feature = "engine")]
pub mod matte;
pub mod model;
#[cfg(feature = "engine")]
pub mod store;

#[cfg(feature = "engine")]
mod panel;
#[cfg(feature = "engine")]
pub use panel::{refusal_label, Ask, Cx, Panel, SaveStamp};

pub use grid::Step;
pub use model::{Background, Destination, EmptyAction, Filter, ItemId, Kind, Model, Source, ViewRequest};

use std::sync::Arc;

use crate::layout::Rect;

/// Breadcrumb parts the location row can hold: a store path is at most 2000 characters (`resolve`), so at most 1000
/// parts plus the root.
pub const MAX_CRUMBS: usize = 1024;
/// Entries one listing may hold; a larger folder is refused visibly instead of truncated.
pub const MAX_ENTRIES: usize = 1 << 20;
/// A name typed in the rename input or the New folder dialog (`maxLength`).
pub const MAX_NAME: usize = 120;
/// The pointer travel that starts a drag (`library-drag.mjs`).
pub const DRAG_SLOP: f64 = 5.0;
/// How long a success message stays (`say`).
pub const STATUS_MS: u64 = 6000;
/// A hover waits this long before reading the clip (`LibraryHoverPreview.start`).
pub const HOVER_DELAY_MS: u64 = 180;
/// The hover gives up when its first frame takes longer than this, or a later one (`play`).
pub const FIRST_FRAME_MS: u64 = 60_000;
pub const LATER_FRAME_MS: u64 = 15_000;
/// Thumbnails load this far outside the visible part of the grid (`rootMargin: '150px'`).
pub const THUMBNAIL_MARGIN: f64 = 150.0;
/// Decoded posters kept (`thumbnails.size > 160`).
pub const THUMBNAILS: usize = 160;
/// The selection's save state waits for the playhead to rest this long (`editorChanged`).
pub const SEEK_DEBOUNCE_MS: u64 = 250;
/// The drag's edge auto-scroll: within this of the list's top or bottom, this far per frame.
pub const SCROLL_EDGE: f64 = 28.0;
pub const SCROLL_STEP: f64 = 10.0;
/// One frame of the auto-scroll (`requestAnimationFrame`).
pub const FRAME_MS: u64 = 16;
/// Store intents waiting for the lane (a listing, an insert's read).
pub const MAX_QUEUED: usize = 8;
/// The payload the store queue holds while it waits (saves and kept previews).
pub const MAX_QUEUED_BYTES: usize = 64 << 20;
/// The overlay host's key for the loading ring's looping animation (apart from the overlays' and messages' keys).
pub const LOADING_RING: u64 = (1 << 61) | 1;

/// What a Library view can say. `Core::dispatch(Command::Library(event))` is where each lands.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The source switch.
    Source(Source),
    /// The search input's text.
    Search(String),
    /// The Show select.
    Filter(Filter),
    /// A breadcrumb part (`""` is the root).
    OpenFolder(Arc<str>),
    /// A click on a card, or focus reaching it.
    Select(ItemId),
    /// A double-click on a card: opens a folder, inserts an asset at the scene centre.
    Activate(ItemId),
    /// Restore one currently selected item from the private mobile Recycle Bin to the library root.
    RestoreFromBin(ItemId),
    /// An arrow, Home or End on the grid.
    Step(Step),
    /// The card's More button, under it.
    More { item: ItemId, anchor: Rect },
    /// A right-click on a card or (no item) on empty space, at the pointer.
    ContextMenu { item: Option<ItemId>, at: [f64; 2] },
    /// The Library options button (`...`).
    Options { anchor: Rect },
    /// An empty state's button.
    EmptyAction(EmptyAction),
    /// The grid's scroller, in window coordinates: its left and top edges, content width, scroll offset and visible
    /// height. A changed offset is a scroll (it stops the hover); the core asks for the thumbnails within 150 px of the
    /// visible part and places the drag's auto-scroll bands from `top` and `height`.
    Viewport { left: f64, top: f64, width: f64, offset: f64, height: f64 },
    /// The pointer entered a card, or left every card (`None`).
    Hover(Option<ItemId>),
    /// The primary button went down on a card (not on its More button or the rename input), in window coordinates.
    Press { item: ItemId, at: [f64; 2] },
    /// The pointer moved while a press is held: where it is and what it is over (a folder card, a crumb, the stage).
    Drag { at: [f64; 2], over: Destination },
    /// The primary button came up: a drop on what it is over (after a drag), else nothing.
    Release { at: [f64; 2], over: Destination },
    /// Escape, blur, pointer capture lost or the pointer cancelled: the drag ends without a drop.
    CancelDrag,
    /// The stage received a library drop of `application/x-stykanimate-library-asset` (its text, unparsed) at this
    /// window point.
    StageDrop { payload: String, at: [f64; 2] },
    /// The inline rename's text.
    RenameInput(String),
    /// Enter or blur in the rename input.
    RenameCommit,
    /// Escape in the rename input.
    RenameCancel,
    /// A dialog's name field.
    DialogInput(String),
    /// A Move dialog row: browse to this folder.
    DialogBrowse(Arc<str>),
    /// Create folder, Move here, or the Remove dialog's danger button.
    DialogSubmit,
    /// Cancel, or the dialog's Escape.
    DialogCancel,
    /// The window gained (`true`) or lost focus.
    WindowFocus(bool),
}

/// `canMoveLibraryItem(item, folder)`: not to its own parent, and a folder never into itself or below itself.
pub fn can_move(path: &str, folder_kind: bool, destination: &str) -> bool {
    let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
    if destination == parent || path.is_empty() { return false; }
    !folder_kind || (destination != path && !destination.starts_with(&format!("{path}/")))
}

/// `readLibraryDrag`: `{version: 1, path, name}` in at most 8 KiB, the path free of empty, `.` and `..` parts, `:` and
/// control characters. Answers the path and the name.
pub fn read_drag(payload: &str) -> Option<(String, String)> {
    if payload.is_empty() || payload.encode_utf16().count() > 8192 { return None; }
    let value = styk_doc::json::parse(payload.as_bytes()).ok()?;
    if value.get("version").and_then(styk_doc::Value::as_f64) != Some(1.0) { return None; }
    let path = value.get("path").and_then(styk_doc::Value::as_str)?;
    let name = value.get("name").and_then(styk_doc::Value::as_str)?;
    if path.is_empty() || path.split(['/', '\\']).any(|part| part.is_empty() || part == "." || part == "..") || path.chars().any(|c| c == ':' || (c as u32) < 0x20) { return None; }
    Some((path.to_string(), name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_follow_can_move_library_item() {
        assert!(!can_move("a/b.stkz", false, "a"), "not to its own folder");
        assert!(can_move("a/b.stkz", false, ""));
        assert!(!can_move("a", true, "a"), "a folder never into itself");
        assert!(!can_move("a", true, "a/c"), "nor below itself");
        assert!(can_move("a", true, "ab"), "a sibling with a longer name is not below it");
    }

    #[test]
    fn drag_payloads_are_validated() {
        assert_eq!(read_drag(r#"{"version":1,"path":"a/b.stkz","name":"B"}"#), Some(("a/b.stkz".into(), "B".into())));
        for bad in [r#"{"version":2,"path":"b.stkz","name":"B"}"#, r#"{"version":1,"path":"../b.stkz","name":"B"}"#, r#"{"version":1,"path":"a//b","name":"B"}"#, r#"{"version":1,"path":"C:/b","name":"B"}"#, r#"{"version":1,"path":"b"}"#, "not json"] {
            assert_eq!(read_drag(bad), None, "{bad}");
        }
        assert_eq!(read_drag(&format!(r#"{{"version":1,"path":"{}","name":"B"}}"#, "x".repeat(8200))), None, "8 KiB at most");
    }
}
