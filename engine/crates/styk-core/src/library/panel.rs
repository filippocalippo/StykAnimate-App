//! The Library panel's state and rules (see the module's documentation in `library/mod.rs`).

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use styk_services::worker::Worker;
use styk_services::{Cancel, SpawnError, Spawner};

use super::lanes::{self, Drawn, HoverDone, HoverJob, HoverWork, Services, StoreDone, StoreJob, StoreWork, ThumbDone, ThumbJob, ThumbWork};
use super::model::{self, Card, Crumb, Ghost, Matte, Picture, Status, Thumbnail};
use super::store::{Item, Store};
use super::*;
use crate::commands::{CommandId, Effect};
use crate::documents::{DocumentId, Documents, HostError, InsertStamp, Request};
use crate::focus::FocusId;
use crate::i18n::{Arg, Label, Msg, Presentation};
use crate::overlay::menu::{Entry, Item as Row};

/// What the panel needs from the rest of the core while it handles an event.
pub struct Cx<'a> {
    pub documents: &'a Documents,
    pub presentation: &'a Presentation,
    pub now: u64,
    /// The Build workspace is showing: an insert is refused (`builderMode.active`).
    pub building: bool,
    /// The panel is shown in the dock (`panelVisible`).
    pub visible: bool,
    /// A menu or dialog is open on the overlay stack: no hover starts, and one playing stops.
    pub overlay_open: bool,
    /// The overlays on the stack, by id: a dialog the stack closed (Escape, teardown) ends its draft.
    pub overlays: Vec<u64>,
    /// The active document and its session's revision, and the revision the engine published for it.
    pub revision: Option<(DocumentId, u64)>,
    pub published: Option<(DocumentId, u64)>,
}

/// What the panel asks `Core` to do.
pub enum Ask {
    /// Settle the editor for an insert of the asset at `path` (named `name`) (finish the open edits, pause playback), then call
    /// [`Panel::begin_insert`] with the stamp of where it lands; `at` is the drop's window point (none: the centre).
    Insert { path: Arc<str>, name: Arc<str>, at: Option<[f64; 2]> },
    /// Send this to the documents host (`Core::dispatch_document`); a refusal comes back through [`Panel::refused`].
    Request(Request),
    /// Open this menu on the overlay stack.
    Menu(crate::overlay::host::Event),
    /// Run a registry command (the Select tool after an insert, Rig examples from an empty state).
    Run(CommandId),
    /// Show a toast (`toast(...)`): a refusal outside the panel's own status line.
    Notice(Msg),
    /// Settle the editor for Add selection (finish the open edits, pause playback), then call [`Panel::begin_save`] with
    /// what is selected where.
    Save,
    /// Open a modal dialog with these focus targets, `initial` focused; its id comes back through [`Panel::dialog_opened`].
    Dialog { targets: Vec<FocusId>, initial: FocusId },
    /// Close the overlay with this id (a dialog's answer was given).
    Close(u64),
    /// Start (`true`) or stop the loading ring's looping animation, keyed [`LOADING_RING`].
    Ring(bool),
}

/// What Add selection captured after the editor settled: the document, its revision, the figures and the playhead.
#[derive(Clone, Debug)]
pub struct SaveStamp { pub document: DocumentId, pub revision: u64, pub uids: Vec<f64>, pub tick: f64 }

struct Lanes {
    mobile: Arc<std::sync::atomic::AtomicBool>,
    store: Worker<StoreJob, (u64, StoreDone)>,
    thumbs: Worker<ThumbJob, ThumbDone>,
    hover: Worker<HoverJob, (u64, HoverDone)>,
    root: Arc<str>,
}

/// One listed item, with the panel's identity.
#[derive(Clone, Debug)]
struct Entry2 { id: ItemId, item: Item }

/// A store job asked and not answered yet.
enum Purpose {
    List,
    Read { token: u64, name: Arc<str>, position: Option<[f64; 2]>, at: InsertStamp },
    /// A listing for the Move dialog's folder rows.
    Browse,
    Write(Write),
    /// A generated preview kept beside its asset.
    Cache,
    Reveal,
}
/// The write a store answer finishes.
enum Write { Rename, NewFolder, Move { folder: Arc<str>, name: Arc<str>, dialog: bool }, Trash, Save { folder: Arc<str> } }

/// A dialog's draft (the reference's `<dialog>`), with the overlay it is shown in once open.
enum Dialog {
    NewFolder { overlay: Option<u64>, folder: Arc<str>, name: String, error: Option<Label>, busy: bool },
    Move { overlay: Option<u64>, path: Arc<str>, name: Arc<str>, browse: Arc<str>, rows: Vec<(Arc<str>, Arc<str>)>, browsing: Option<u64>, error: Option<Label>, busy: bool },
    Remove { overlay: Option<u64>, path: Arc<str>, name: Arc<str>, folder: bool, error: Option<Label>, busy: bool },
}

/// Add selection in progress (`save`).
struct Saving { token: u64, stamp: SaveStamp, folder: Arc<str>, phase: SavePhase }
enum SavePhase { Published, Exporting, Drawing { bytes: Arc<[u8]>, ext: &'static str, kind: &'static str, name: String }, Writing }

/// The hover preview's state (`LibraryHoverPreview`), on injected time.
enum Hover {
    Idle,
    /// Waiting out the 180 ms delay.
    Waiting { item: ItemId, path: Arc<str>, due: u64 },
    /// The clip is opening or a frame is being drawn; `deadline` is the stall limit.
    Asking { item: ItemId, session: u64, cancel: Cancel, deadline: u64, playing: Option<Playing> },
    /// A frame is shown; the next is asked at `due`.
    Showing { item: ItemId, session: u64, due: u64, playing: Playing },
}
#[derive(Clone)]
struct Playing { fps: f64, duration: f64, matte: Matte, started: Option<u64>, frame: Option<(Arc<Picture>, f64)> }

/// The pointer's press on a card and, past the slop, its drag.
struct Press { item: ItemId, origin: [f64; 2], at: [f64; 2], over: Destination, dragging: bool }

/// The thumbnail cache's key: what changes the picture (`path:modified`), and the size.
type ThumbKey = (Arc<str>, u64, u64);
/// What the thumbnail lane is drawing: a card's preview, or Add selection's poster.
enum ThumbFor { Card(ThumbKey), Poster(u64) }

pub struct Panel {
    lanes: Option<Lanes>,
    serial: u64,
    source: Source,
    search: String,
    filter: Filter,
    folder: Arc<str>,
    entries: Vec<Entry2>,
    ids: HashMap<Arc<str>, ItemId>,
    available: bool,
    selected: Option<ItemId>,
    background: Background,
    viewport: [f64; 5],
    // None uses the desktop grid as before. An explicit page of zero cards closes a paged mobile view.
    page: Option<(usize, usize)>,
    visible: bool,
    status: Option<(Status, Option<u64>)>,
    rename: Option<model::Rename>,
    selection_count: usize,
    selection_due: Option<u64>,
    /// The store lane's job in flight, and the intents waiting for it.
    store_flight: Option<(u64, Purpose)>,
    store_queue: VecDeque<(StoreJob, Purpose)>,
    /// The newest listing asked for: only its answer is adopted.
    listing: Option<u64>,
    thumbs: HashMap<ThumbKey, Option<(Arc<Picture>, Matte)>>,
    thumb_order: VecDeque<ThumbKey>,
    thumb_flight: Option<(u64, ThumbFor, Cancel)>,
    /// Add selection's poster, waiting for the thumbnail lane ahead of the cards.
    poster_wait: Option<ThumbJob>,
    hover: Hover,
    hover_over: Option<ItemId>,
    hover_closing: bool,
    hover_failed: std::collections::HashSet<ItemId>,
    press: Option<Press>,
    /// A drag ended (dropped or cancelled): the click and double-click it would make are swallowed until the next press.
    suppress: bool,
    scroll_due: Option<(u64, f64)>,
    /// An insert in progress: its token, while the store reads or the host imports.
    inserting: Option<(u64, Arc<str>)>,
    /// A documents request the host refused as busy, kept until it is admitted.
    retry: Option<Request>,
    menu_open: bool,
    asks: Vec<Ask>,
    model: Arc<Model>,
    /// A card to scroll into view at the next answer the views take.
    asks_reveal: Option<ItemId>,
    /// A focus move a lane's answer asked for.
    asks_focus: Option<FocusId>,
    /// Item identities: one per path while it is listed, never reused (at most `u32::MAX` per panel).
    next_item: u32,
    /// The store's write in flight (its cancel), what an ordinary quit waits for and session end cancels.
    write_flight: Option<Cancel>,
    dialog: Option<Dialog>,
    /// The card to select (and reveal) when its folder's next listing lands: a new folder, a renamed item, a saved asset.
    select_after: Option<(Arc<str>, bool)>,
    saving: Option<Saving>,
    /// The card a menu opened for (Show in folder reveals its folder; the options menu reveals the open one).
    menu_item: Option<ItemId>,
    /// The quit fence: no new library work is admitted.
    fenced: bool,
    /// The payload bytes of the store queue (saves and kept previews), bounded by `MAX_QUEUED_BYTES`.
    queued_bytes: usize,
    /// A save whose payload does not fit the queue yet: it waits (today accepts it; it never refuses one).
    waiting_save: Option<(StoreWork, Purpose)>,
    /// Stale results (superseded answers, replaced models, evicted posters, old frames) waiting for a lane to free them.
    retired: Vec<Box<dyn Send>>,
    /// The loading ring turns.
    ring: bool,
}

impl Default for Panel {
    fn default() -> Panel {
        let mut panel = Panel {
            lanes: None, serial: 0, source: Source::Mine, search: String::new(), filter: Filter::All, folder: Arc::from(""),
            entries: Vec::new(), ids: HashMap::new(), available: false, selected: None, background: Background::Auto,
            viewport: [0.0; 5], page: None, visible: false, status: None, rename: None, selection_count: 0, selection_due: None,
            store_flight: None, store_queue: VecDeque::new(), listing: None, thumbs: HashMap::new(), thumb_order: VecDeque::new(),
            thumb_flight: None, hover: Hover::Idle, hover_over: None, hover_closing: false, hover_failed: Default::default(),
            press: None, suppress: false, scroll_due: None, inserting: None, retry: None, menu_open: false, asks: Vec::new(),
            model: Arc::new(empty_model()), poster_wait: None, next_item: 0, write_flight: None, dialog: None, select_after: None,
            saving: None, menu_item: None, fenced: false, ring: false, queued_bytes: 0, waiting_save: None, retired: Vec::new(), asks_reveal: None, asks_focus: None,
        };
        panel.rebuild();
        panel
    }
}

fn empty_model() -> Model {
    Model {
        source: Source::Mine, community: false, available: false, search: String::new(), filter: Filter::All, crumbs: Vec::new(),
        count: Msg::count("counts.items", 0.0), cards: Vec::new(), grid: model::Grid::default(), tab_stop: None, empty: None,
        status: None, add: add_button(0, "", false), properties_add: None, background: Background::Auto, rename: None, dialog: None,
        ghost: None, stage_drop: false, busy: false,
    }
}

fn folder_arg(folder: &str) -> Arg {
    match folder.rsplit('/').next().filter(|part| !part.is_empty()) {
        Some(last) => Arg::Text(Arc::from(last)),
        None => Arg::Msg(Msg::new("userLibrary.myLibrary")),
    }
}

fn add_button(count: usize, folder: &str, enabled: bool) -> model::AddButton {
    model::AddButton {
        label: if count > 1 { Msg::count("userLibrary.addFigures", count as f64) } else { Msg::new("userLibrary.addSelection") },
        enabled,
        tooltip: if count > 0 { Msg::new("userLibrary.saveTheSelectionInValue").with("value", folder_arg(folder)) } else { Msg::new("userLibrary.selectFiguresOrAMovieclipToAddThem") },
    }
}

/// A documents host refusal as the status line says it.
pub fn refusal_label(error: &HostError) -> Label { refusal(error) }
fn refusal(error: &HostError) -> Label {
    match error {
        HostError::Edit(error) => Label::Msg(crate::commands::refusal(error)),
        HostError::Documents(error) => Label::Msg(Msg::owned(error.message_key().to_owned())),
        other => Label::plain(other.to_string()),
    }
}

impl Panel {
    /// Starts the lanes on the injected services; the panel lists its folder when it is first shown.
    pub fn start(&mut self, spawner: &dyn Spawner, services: Services, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), SpawnError> {
        let store = Store::new(services.root.clone(), services.files.clone());
        store.mobile.store(self.page.is_some(), std::sync::atomic::Ordering::Relaxed);
        self.lanes = Some(Lanes {
            mobile: store.mobile.clone(),
            store: lanes::store_lane(spawner, store.clone(), services.reveal.clone(), wake.clone())?,
            thumbs: lanes::thumb_lane(spawner, store.clone(), services.images.clone(), wake.clone())?,
            hover: lanes::hover_lane(spawner, store, services.clock, wake)?,
            root: Arc::from(services.root.to_string_lossy().as_ref()),
        });
        self.rebuild();
        Ok(())
    }

    /// The model the views draw.
    pub fn model(&self) -> &Arc<Model> { &self.model }

    /// What the panel asked for since the last call.
    pub fn take_asks(&mut self) -> Vec<Ask> { std::mem::take(&mut self.asks) }

    /// The next time the panel must be woken (the hover's delay and frames, its stall limit, the status line's fade, the
    /// selection debounce, the auto-scroll); `None` while nothing waits on time.
    pub fn deadline(&self) -> Option<u64> {
        let hover = match &self.hover {
            Hover::Idle => None,
            Hover::Waiting { due, .. } | Hover::Showing { due, .. } => Some(*due),
            Hover::Asking { deadline, .. } => Some(*deadline),
        };
        [hover, self.status.as_ref().and_then(|(_, due)| *due), self.selection_due, self.scroll_due.map(|(due, _)| due)].into_iter().flatten().min()
    }

    fn ticket(&mut self) -> u64 { self.serial += 1; self.serial }
    /// A person's operation is running (today's `busy`): an insert, Add selection, or one of their writes. A preview
    /// kept in the background never makes the panel busy.
    fn busy(&self) -> bool {
        self.inserting.is_some() || self.saving.is_some()
            || matches!(self.store_flight, Some((_, Purpose::Write(_)))) || self.store_queue.iter().any(|(_, purpose)| matches!(purpose, Purpose::Write(_)))
    }

    fn say(&mut self, text: Label, error: bool, now: u64) {
        self.status = Some((Status { text, error }, (!error).then_some(now + STATUS_MS)));
    }

    // ---- Lanes --------------------------------------------------------------------------------------------------------

    fn enqueue(&mut self, work: StoreWork, purpose: Purpose, now: u64) -> Option<u64> {
        // After quit's fence nothing new starts (`library.dispose()` ends today's transfers the same way).
        if self.fenced { return None; }
        let ticket = self.ticket();
        if matches!(purpose, Purpose::List) {
            // Only the newest listing matters: a queued older one is replaced, in place.
            self.listing = Some(ticket);
            self.store_queue.retain(|(_, queued)| !matches!(queued, Purpose::List));
        }
        let bytes = payload(&work);
        match admit(self.store_queue.len(), self.queued_bytes, bytes) {
            Admit::Now => {}
            Admit::Full => {
                // Eight jobs wait already: refused visibly, as today's eight-transfer limit refuses.
                self.say(Label::key("errors.editorSessions.finishTheCurrentOperationFirst"), true, now);
                if let Purpose::Read { .. } = purpose { self.inserting = None; }
                if let Purpose::Write(Write::Save { .. }) = purpose { self.saving = None; }
                self.retire(Box::new(work));
                return None;
            }
            Admit::Wait => match purpose {
                // A save waits for the queue to drain (Add selection allows one at a time).
                Purpose::Write(Write::Save { .. }) => { self.waiting_save = Some((work, purpose)); return Some(ticket); }
                // A preview kept beside its asset is best effort: drawn again next time, never queued past the bound.
                _ => { self.retire(Box::new(work)); return None; }
            },
        }
        self.queued_bytes += bytes;
        self.store_queue.push_back((StoreJob { ticket, cancel: Cancel::new(), work }, purpose));
        self.pump_store();
        Some(ticket)
    }

    /// The head of the store queue leaves it (for the lane, or dropped by the fence); a waiting save that now fits
    /// takes its place in line.
    fn dequeue(&mut self) -> Option<(StoreJob, Purpose)> {
        let (job, purpose) = self.store_queue.pop_front()?;
        self.queued_bytes = self.queued_bytes.saturating_sub(payload(&job.work));
        if let Some((work, purpose)) = self.waiting_save.take() {
            let bytes = payload(&work);
            if admit(self.store_queue.len(), self.queued_bytes, bytes) == Admit::Now {
                let ticket = self.ticket();
                self.queued_bytes += bytes;
                self.store_queue.push_back((StoreJob { ticket, cancel: Cancel::new(), work }, purpose));
            } else { self.waiting_save = Some((work, purpose)); }
        }
        Some((job, purpose))
    }

    /// Hands a stale result to a lane, which frees it: nothing large is freed on the interface thread.
    fn retire(&mut self, value: Box<dyn Send>) { self.retired.push(value); }

    /// Gives the retired results to the first lane whose exchange takes them (one batch per lane at a time).
    fn flush_retired(&mut self) {
        if self.retired.is_empty() { return; }
        let Some(lanes) = &self.lanes else { return };
        let mut batch = std::mem::take(&mut self.retired);
        for retire in [&lanes.thumbs as &dyn Retire, &lanes.hover, &lanes.store] {
            match retire.retire(batch) { Ok(()) => return, Err(back) => batch = back }
        }
        self.retired = batch;
    }

    fn pump_store(&mut self) {
        if self.lanes.is_none() || self.store_flight.is_some() { return; }
        let Some((job, purpose)) = self.dequeue() else { return };
        let ticket = job.ticket;
        let (writes, cancel) = (job.work.writes(), job.cancel.clone());
        let Some(lanes) = &self.lanes else { return };
        match lanes.store.submit(job) {
            Ok(()) => { self.store_flight = Some((ticket, purpose)); if writes { self.write_flight = Some(cancel); } }
            // A busy exchange gives the job back: it keeps its place at the head.
            Err(job) => { self.queued_bytes += payload(&job.work); self.store_queue.push_front((job, purpose)); }
        }
    }

    fn list(&mut self, folder: Arc<str>, now: u64) {
        if self.source != Source::Mine || self.lanes.is_none() { return; }
        self.stop_hover();
        let _ = self.enqueue(StoreWork::List(folder), Purpose::List, now);
    }

    /// Takes the lanes' answers. Called on every refresh; cheap when nothing landed.
    fn poll(&mut self, cx: &Cx<'_>) {
        let Some(lanes) = &self.lanes else { return };
        if let Some((ticket, done)) = lanes.store.take() {
            let purpose = match self.store_flight.take() { Some((flight, purpose)) if flight == ticket => { self.write_flight = None; Some(purpose) }, other => { self.store_flight = other; None } };
            match (done, purpose) {
                (StoreDone::Listed(result), Some(Purpose::Browse)) => self.browsed(ticket, result),
                (StoreDone::Wrote(result), Some(Purpose::Write(write))) => self.wrote(write, result, cx.now),
                (StoreDone::Revealed(Err(error)), Some(Purpose::Reveal)) => self.say(error, true, cx.now),
                (StoreDone::Cached(_), Some(Purpose::Cache)) | (StoreDone::Revealed(Ok(())), Some(Purpose::Reveal)) => {}
                (StoreDone::Listed(result), Some(Purpose::List)) => {
                    // A listing answers only if it is still the newest asked (A, B, A: the first A changes nothing).
                    if self.listing == Some(ticket) { self.listing = None; self.adopt(result, cx.now); } else { self.retire(Box::new(result)); }
                }
                (StoreDone::Read(result), Some(Purpose::Read { token, name, position, at })) => match result {
                    Ok(bytes) if self.inserting.as_ref().is_some_and(|(t, _)| *t == token) => {
                        let figure_name = self.inserting.as_ref().map(|(_, n)| n.to_string()).unwrap_or_default();
                        self.send(Request::Insert(Box::new(crate::documents::Insert { bytes, name: name.to_string(), figure_name, position, at, token })));
                    }
                    Ok(bytes) => self.retire(Box::new(bytes)),
                    Err(error) => { self.inserting = None; self.say(error, true, cx.now); }
                },
                (stale, _) => self.retire(Box::new(stale)),
            }
        }
        self.pump_store();
        let Some(lanes) = &self.lanes else { return };
        if let Some((ticket, drawn)) = lanes.thumbs.take() {
            match self.thumb_flight.take() {
                Some((flight, ThumbFor::Card(key), _)) if flight == ticket => self.drawn(key, drawn, cx.now),
                Some((flight, ThumbFor::Poster(token), _)) if flight == ticket => self.poster_drawn(token, drawn, cx.now),
                // Not the job in flight: a late answer, handed to a lane with its picture.
                other => { self.thumb_flight = other; self.retire(Box::new(drawn)); }
            }
        }
        let Some(lanes) = &self.lanes else { return };
        if let Some((session, done)) = lanes.hover.take() { self.hover_answer(session, done, cx.now); }
        self.pump_thumbs();
    }

    fn send(&mut self, request: Request) { self.asks.push(Ask::Request(request)); }

    /// The host refused a request this panel sent: busy keeps it for the next refresh, anything else ends the insert.
    pub fn refused(&mut self, error: HostError, request: Request, now: u64) {
        if matches!(error, HostError::Documents(crate::documents::DocumentsError::Busy)) { self.retry = Some(request); return; }
        if let Request::Insert(insert) = &request && self.inserting.as_ref().is_some_and(|(t, _)| *t == insert.token) {
            self.inserting = None;
            self.say(refusal(&error), true, now);
        }
    }

    fn adopt(&mut self, result: Result<super::store::Listing, Label>, now: u64) {
        match result {
            Ok(listing) => {
                if self.folder != listing.folder { self.selected = None; self.search.clear(); }
                self.folder = listing.folder;
                self.available = true;
                let mut entries = Vec::with_capacity(listing.items.len());
                let mut ids = HashMap::with_capacity(listing.items.len());
                for item in listing.items {
                    let id = match self.ids.get(&item.path) {
                        Some(id) => *id,
                        None => {
                            // Identities are never reused; a panel that ran out (four billion items listed) refuses visibly.
                            let Some(next) = self.next_item.checked_add(1) else { self.say(Label::key("errors.editorSessions.finishTheCurrentOperationFirst"), true, now); return };
                            self.next_item = next;
                            ItemId(u64::from(next))
                        }
                    };
                    ids.insert(item.path.clone(), id);
                    entries.push(Entry2 { id, item });
                }
                // Only what is listed keeps an identity: the map is bounded by the listing.
                self.ids = ids;
                let old = std::mem::replace(&mut self.entries, entries);
                self.retire(Box::new(old));
                if let Some((path, reveal)) = self.select_after.take() {
                    match self.ids.get(&path).copied() {
                        Some(id) => { self.selected = Some(id); if reveal { self.asks_reveal = Some(id); } }
                        None => self.select_after = None,
                    }
                }
                self.hover_failed.clear();
                if self.selected.is_some_and(|id| !self.entries.iter().any(|entry| entry.id == id)) { self.selected = None; }
            }
            Err(error) => self.say(error, true, now),
        }
    }

    // ---- Thumbnails --------------------------------------------------------------------------------------------------

    fn key(item: &Item) -> ThumbKey { (item.path.clone(), item.modified, item.len) }

    /// A card's preview came back: kept, and a generated one is written beside its asset (on the store lane).
    fn drawn(&mut self, key: ThumbKey, drawn: Option<Drawn>, now: u64) {
        let Some(drawn) = drawn else { return self.remember(key, None) };
        if let Some(png) = drawn.png.clone() {
            if drawn.set && let Some(entry) = self.entries.iter_mut().find(|entry| entry.item.path == key.0 && entry.item.kind == Kind::Figure) { entry.item.kind = Kind::Set; }
            self.enqueue(StoreWork::CachePreview { path: key.0.clone(), modified: key.1, png, set: drawn.set }, Purpose::Cache, now);
        }
        self.remember(key, Some((drawn.picture, drawn.matte)));
    }

    fn remember(&mut self, key: ThumbKey, poster: Option<(Arc<Picture>, Matte)>) {
        self.thumb_order.retain(|k| *k != key);
        self.thumb_order.push_back(key.clone());
        self.thumbs.insert(key, poster);
        // At most 160, the least recently shown first; never one on screen.
        let shown: Vec<ThumbKey> = self.visible_cards().into_iter().map(|entry| Self::key(&entry.item)).collect();
        while self.thumb_order.len() > THUMBNAILS {
            let Some(index) = self.thumb_order.iter().position(|k| !shown.contains(k)) else { break };
            if let Some(old) = self.thumb_order.remove(index) && let Some(poster) = self.thumbs.remove(&old) { self.retire(Box::new(poster)); }
        }
    }

    /// A mobile sheet reports card indices directly rather than pretending to be a desktop dock.
    pub(crate) fn visible_page(&mut self, first: usize, count: usize) {
        if self.page.is_none() && let Some(lanes) = &self.lanes {
            lanes.mobile.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.page = Some((first, count.min(48)));
    }

    /// The reserved root is identified by its store-relative identity, never a translated title.
    pub fn is_mobile_bin(&self, id: ItemId) -> bool {
        self.page.is_some() && self.ids.get(store::MOBILE_BIN) == Some(&id)
    }

    /// The current page, or the cards within 150 px of the grid's visible part.
    fn visible_cards(&self) -> Vec<&Entry2> {
        if let Some((first, count)) = self.page {
            if count == 0 { return Vec::new(); }
            let shown = self.shown();
            let start = first.min(shown.len().saturating_sub(1) / count * count);
            return shown.into_iter().skip(start).take(count).collect();
        }
        let [_, _, width, offset, height] = self.viewport;
        let shown = self.shown();
        let grid = grid::layout(width, shown.len());
        shown.into_iter().zip(&grid.rects).filter(|(_, rect)| rect.y + rect.h >= offset - THUMBNAIL_MARGIN && rect.y <= offset + height + THUMBNAIL_MARGIN).map(|(entry, _)| entry).collect()
    }

    fn pump_thumbs(&mut self) {
        if self.thumb_flight.is_some() { return; }
        if let Some(job) = self.poster_wait.take() {
            let (ticket, cancel) = (job.ticket, job.cancel.clone());
            let token = match &job.work { ThumbWork::Poster { .. } => self.saving.as_ref().map_or(0, |saving| saving.token), ThumbWork::Card { .. } => 0 };
            let Some(lanes) = &self.lanes else { return };
            match lanes.thumbs.submit(job) {
                Ok(()) => self.thumb_flight = Some((ticket, ThumbFor::Poster(token), cancel)),
                Err(job) => self.poster_wait = Some(job),
            }
            return;
        }
        if self.fenced || !self.page.map_or(self.visible, |(_, count)| count > 0) { return; }
        let wanted = self.visible_cards().into_iter().filter(|entry| entry.item.kind != Kind::Folder).map(|entry| Self::key(&entry.item)).find(|key| !self.thumbs.contains_key(key));
        let Some(key) = wanted else { return };
        let ticket = self.ticket();
        let cancel = Cancel::new();
        let Some(lanes) = &self.lanes else { return };
        if lanes.thumbs.submit(ThumbJob { ticket, cancel: cancel.clone(), work: ThumbWork::Card { path: key.0.clone(), generate: true } }).is_ok() { self.thumb_flight = Some((ticket, ThumbFor::Card(key), cancel)); }
    }

    // ---- Hover --------------------------------------------------------------------------------------------------------

    fn hover_allowed(&self) -> bool {
        self.press.is_none() && !self.busy() && !self.menu_open && self.rename.is_none() && self.visible
    }

    /// `hoverPreview.stop()`: the animation ends and the card shows its poster again.
    fn stop_hover(&mut self) {
        if let Hover::Asking { cancel, .. } = &self.hover { cancel.cancel(); }
        let open = matches!(self.hover, Hover::Asking { .. } | Hover::Showing { .. });
        let old = std::mem::replace(&mut self.hover, Hover::Idle);
        self.retire(Box::new(old));
        if open { self.hover_closing = true; self.close_hover(); }
    }

    fn close_hover(&mut self) {
        if !self.hover_closing { return; }
        let Some(lanes) = &self.lanes else { return };
        if lanes.hover.submit(HoverJob { session: 0, cancel: Cancel::new(), work: HoverWork::Close }).is_ok() { self.hover_closing = false; }
    }

    fn hover_on(&mut self, item: Option<ItemId>, now: u64) {
        self.hover_over = item;
        let current = match &self.hover { Hover::Idle => None, Hover::Waiting { item, .. } | Hover::Asking { item, .. } | Hover::Showing { item, .. } => Some(*item) };
        if current == item && item.is_some() { return; }
        self.stop_hover();
        let Some(item) = item else { return };
        if !self.hover_allowed() || self.source != Source::Mine { return; }
        let Some(entry) = self.entries.iter().find(|entry| entry.id == item && entry.item.kind == Kind::Movieclip) else { return };
        self.hover = Hover::Waiting { item, path: entry.item.path.clone(), due: now + HOVER_DELAY_MS };
    }

    fn hover_tick(&mut self, now: u64) {
        self.close_hover();
        match std::mem::replace(&mut self.hover, Hover::Idle) {
            Hover::Waiting { item, path, due } if now >= due => {
                if !self.hover_allowed() { return; }
                let session = self.ticket();
                let cancel = Cancel::new();
                let Some(lanes) = &self.lanes else { return };
                match lanes.hover.submit(HoverJob { session, cancel: cancel.clone(), work: HoverWork::Open(path.clone()) }) {
                    Ok(()) => self.hover = Hover::Asking { item, session, cancel, deadline: now + FIRST_FRAME_MS, playing: None },
                    // The lane is still closing the last clip: try again on the next wake.
                    Err(_) => self.hover = Hover::Waiting { item, path, due: now + FRAME_MS },
                }
            }
            Hover::Asking { item, deadline, .. } if now >= deadline => self.fail_hover(item),
            Hover::Showing { item, session, due, playing } if now >= due => self.ask_frame(item, session, playing, now),
            other => self.hover = other,
        }
    }

    fn ask_frame(&mut self, item: ItemId, session: u64, playing: Playing, now: u64) {
        let elapsed = playing.started.map_or(0.0, |started| now.saturating_sub(started) as f64 / 1000.0);
        let cancel = Cancel::new();
        let Some(lanes) = &self.lanes else { return };
        let first = playing.frame.is_none();
        match lanes.hover.submit(HoverJob { session, cancel: cancel.clone(), work: HoverWork::Frame(elapsed) }) {
            Ok(()) => self.hover = Hover::Asking { item, session, cancel, deadline: now + if first { FIRST_FRAME_MS } else { LATER_FRAME_MS }, playing: Some(playing) },
            Err(_) => self.hover = Hover::Showing { item, session, due: now + FRAME_MS, playing },
        }
    }

    fn fail_hover(&mut self, item: ItemId) {
        self.stop_hover();
        // The card's tooltip says the animation is unavailable (`fail`).
        self.hover_failed.insert(item);
    }

    fn hover_answer(&mut self, session: u64, done: HoverDone, now: u64) {
        // Only the session asked for answers; a late answer (or a close's) leaves a newer hover alone, and goes to a lane.
        if !matches!(&self.hover, Hover::Asking { session: asked, .. } if *asked == session) { return self.retire(Box::new(done)); }
        let Hover::Asking { item, playing, .. } = std::mem::replace(&mut self.hover, Hover::Idle) else { return };
        match done {
            HoverDone::Opened { fps, duration, matte } => self.ask_frame(item, session, Playing { fps, duration, matte, started: None, frame: None }, now),
            HoverDone::Frame { picture, tick } => {
                let Some(mut playing) = playing else { return self.fail_hover(item) };
                if playing.started.is_none() { playing.started = Some(now); }
                if let Some(old) = playing.frame.replace((picture, tick)) { self.retire(Box::new(old)); }
                let due = now + (1000.0 / playing.fps.min(24.0)).round() as u64;
                self.hover = Hover::Showing { item, session, due, playing };
            }
            HoverDone::Failed | HoverDone::Closed => self.fail_hover(item),
        }
    }

    // ---- Events -------------------------------------------------------------------------------------------------------

    fn entry(&self, id: ItemId) -> Option<&Entry2> { self.entries.iter().find(|entry| entry.id == id) }

    /// A view's event.
    pub fn update(&mut self, event: Event, cx: &Cx<'_>) -> Vec<Effect> {
        let now = cx.now;
        let mut effects = Vec::new();
        match event {
            Event::Source(source) => {
                // The Community source is L1b; its button is disabled until then.
                if source == Source::Mine && self.source != source { self.source = source; self.search.clear(); self.status = None; }
                self.list(self.folder.clone(), now);
            }
            Event::Search(text) => { self.search = text; self.stop_hover(); }
            Event::Filter(filter) => { self.filter = filter; self.stop_hover(); }
            Event::OpenFolder(folder) => {
                if self.busy() { return effects; }
                if store::parts_for(&folder, self.page.is_some()).is_ok() { self.list(folder, now); }
            }
            // The click a drag ends with is swallowed (`suppressClick`), once, until the next press.
            Event::Select(item) => {
                if std::mem::take(&mut self.suppress) { return effects; }
                if self.entry(item).is_some() { self.selected = Some(item); }
            }
            Event::Activate(item) => { if !std::mem::take(&mut self.suppress) { self.open(item, now); } }
            Event::RestoreFromBin(id) => {
                if self.page.is_some_and(|(_, count)| count > 0) && !self.busy() && !self.fenced
                    && self.dialog.is_none() && self.folder.as_ref() == store::MOBILE_BIN
                    && let Some(entry) = self.target().filter(|entry| entry.id == id).cloned() {
                    let work = StoreWork::MobileBin { path: entry.item.path, restore: true };
                    let report = Write::Move { folder: Arc::from(""), name: entry.item.name, dialog: false };
                    self.enqueue(work, Purpose::Write(report), now);
                }
            }
            Event::Step(step) => {
                let ids: Vec<_> = self.model.cards.iter().map(|card| card.id).collect();
                if let Some(next) = self.model.tab_stop.and_then(|from| grid::neighbour(&ids, &self.model.grid.rects, from, step)) {
                    self.selected = Some(next);
                    effects.push(Effect::Library(ViewRequest::Reveal { item: next, center: false }));
                }
            }
            Event::More { item, anchor } => { self.selected = Some(item); self.menu(Some(item), crate::overlay::menu::Anchor::Root(rect(anchor)), false, cx); }
            Event::ContextMenu { item, at } => {
                if let Some(item) = item { self.selected = Some(item); }
                self.menu(item, crate::overlay::menu::Anchor::Point { x: at[0], y: at[1] }, false, cx);
            }
            Event::Options { anchor } => self.menu(None, crate::overlay::menu::Anchor::Root(rect(anchor)), true, cx),
            Event::EmptyAction(EmptyAction::ClearSearch) => {
                self.search.clear(); self.filter = Filter::All;
                effects.push(Effect::FocusTarget(model::ids::SEARCH));
            }
            Event::EmptyAction(EmptyAction::RigExamples) => self.asks.push(Ask::Run(CommandId::RigExamples)),
            // Community is L1b.
            Event::EmptyAction(EmptyAction::BrowseCommunity) => effects.push(Effect::NotAvailable(CommandId::LibraryRefresh)),
            Event::Viewport { left, top, width, offset, height } => {
                // A scroll stops the hover (`content` scroll listener) and ends the drag's auto-scroll once it stops moving.
                if offset != self.viewport[3] { self.stop_hover(); }
                else if self.scroll_due.is_some_and(|(_, before)| before == offset) { self.scroll_due = None; }
                self.viewport = [left, top, width, offset, height];
            }
            Event::Hover(item) => self.hover_on(item, now),
            Event::Press { item, at } => {
                self.suppress = false;
                if !self.busy() && self.source == Source::Mine && self.entry(item).is_some() {
                    self.press = Some(Press { item, origin: at, at, over: Destination::None, dragging: false });
                }
            }
            Event::Drag { at, over } => self.drag(at, over, now),
            Event::Release { at, over } => {
                let Some(press) = self.press.take() else { return effects };
                self.scroll_due = None;
                if press.dragging {
                    self.suppress = true;
                    match self.destination(press.item, over) {
                        Destination::Stage => if let Some(entry) = self.entry(press.item) { let (path, name) = (entry.item.path.clone(), entry.item.name.clone()); self.asks.push(Ask::Insert { path, name, at: Some(at) }); },
                        // `moveItem`: the item moves into the folder it was dropped on.
                        Destination::Folder(target) => if let (Some(entry), Some(folder)) = (self.entry(press.item).cloned(), self.entry(target).map(|t| t.item.path.clone())) { self.move_item(entry, folder, false, now); },
                        Destination::Crumb(index) => if let (Some(entry), Some(folder)) = (self.entry(press.item).cloned(), self.model.crumbs.get(index).map(|c| c.folder.clone())) { self.move_item(entry, folder, false, now); },
                        Destination::None => {}
                    }
                }
            }
            Event::CancelDrag => {
                if self.press.take().is_some_and(|press| press.dragging) { self.suppress = true; }
                self.scroll_due = None;
            }
            // `readLibraryDrag` then `insert(asset, position)`: the payload names the asset; the store rechecks it on read.
            Event::StageDrop { payload, at } => match read_drag(&payload) {
                Some((path, name)) => self.asks.push(Ask::Insert { path: Arc::from(path), name: Arc::from(name), at: Some(at) }),
                None => self.say(Label::key("errors.libraryDrag.invalidLibraryAsset"), true, now),
            },
            Event::RenameInput(text) => { if let Some(rename) = &mut self.rename { rename.text = text.chars().take(MAX_NAME).collect(); } }
            // A commit with no rename open (blur after Escape) is nothing; one already being written waits for its answer.
            Event::RenameCommit => if let Some(rename) = self.rename.clone() && !self.busy() {
                match (self.entry(rename.item).cloned(), super::store::valid_name(&rename.text, MAX_NAME)) {
                    (Some(entry), Ok(name)) => { let _ = self.enqueue(StoreWork::Change { path: entry.item.path.clone(), name: Some(name), folder: None }, Purpose::Write(Write::Rename), now); }
                    (Some(_), Err(error)) => { self.say(error, true, now); effects.push(Effect::FocusTarget(model::ids::RENAME)); }
                    (None, _) => self.rename = None,
                }
            },
            Event::RenameCancel => {
                if let Some(rename) = self.rename.take() { effects.push(Effect::FocusTarget(model::ids::GRID)); self.selected = Some(rename.item); }
            }
            Event::DialogInput(text) => if let Some(Dialog::NewFolder { name, .. }) = &mut self.dialog { *name = text.chars().take(MAX_NAME).collect(); },
            Event::DialogBrowse(folder) => if let Some(Dialog::Move { busy: false, .. }) = &self.dialog && super::store::parts(&folder).is_ok() { self.browse(folder, now); },
            Event::DialogSubmit => self.submit(now),
            Event::DialogCancel => effects.extend(self.close_dialog()),
            Event::WindowFocus(focused) => {
                if focused {
                    if self.visible && self.source == Source::Mine && !self.busy() && self.rename.is_none() { self.list(self.folder.clone(), now); }
                } else {
                    self.stop_hover();
                    if self.press.take().is_some_and(|press| press.dragging) { self.suppress = true; }
                    self.scroll_due = None;
                }
            }
        }
        self.rebuild();
        effects
    }

    fn destination(&self, item: ItemId, over: Destination) -> Destination {
        let Some(entry) = self.entry(item) else { return Destination::None };
        let folder = entry.item.kind == Kind::Folder;
        match over {
            Destination::Stage if !folder => Destination::Stage,
            Destination::Folder(target) => match self.entry(target) {
                Some(target) if target.item.kind == Kind::Folder && !self.busy() && can_move(&entry.item.path, folder, &target.item.path) => over,
                _ => Destination::None,
            },
            Destination::Crumb(index) => match self.model.crumbs.get(index) {
                Some(crumb) if !self.busy() && can_move(&entry.item.path, folder, &crumb.folder) => over,
                _ => Destination::None,
            },
            _ => Destination::None,
        }
    }

    fn drag(&mut self, at: [f64; 2], over: Destination, now: u64) {
        let Some(press) = &mut self.press else { return };
        press.at = at;
        press.over = over;
        if !press.dragging {
            if (at[0] - press.origin[0]).hypot(at[1] - press.origin[1]) < DRAG_SLOP { return; }
            press.dragging = true;
            let item = press.item;
            // `dragStarted`: the hover stops, the menu closes, the card is selected.
            self.stop_hover();
            self.selected = Some(item);
        }
        let [left, top, width, offset, height] = self.viewport;
        let inside = at[0] >= left && at[0] <= left + width && at[1] >= top && at[1] <= top + height;
        let amount = if !inside { 0.0 } else if at[1] < top + SCROLL_EDGE { -SCROLL_STEP } else if at[1] > top + height - SCROLL_EDGE { SCROLL_STEP } else { 0.0 };
        self.scroll_due = (amount != 0.0).then_some((now, offset));
    }

    /// Each auto-scroll frame scrolls 10 px while the pointer stays in a band and the list still moves.
    fn scroll_tick(&mut self, now: u64) -> Vec<Effect> {
        let Some((due, _)) = self.scroll_due else { return Vec::new() };
        if now < due { return Vec::new(); }
        let Some(press) = self.press.as_ref().filter(|press| press.dragging) else { self.scroll_due = None; return Vec::new() };
        let [_, top, _, offset, height] = self.viewport;
        let amount = if press.at[1] < top + SCROLL_EDGE { -SCROLL_STEP } else if press.at[1] > top + height - SCROLL_EDGE { SCROLL_STEP } else { 0.0 };
        if amount == 0.0 { self.scroll_due = None; return Vec::new(); }
        self.scroll_due = Some((now + FRAME_MS, offset));
        vec![Effect::Library(ViewRequest::ScrollBy(amount as f32))]
    }

    /// Enter, a double-click or the menu's Insert/Open: a folder opens; an asset is inserted at the scene's centre.
    fn open(&mut self, item: ItemId, now: u64) {
        if self.busy() { return; }
        let Some(entry) = self.entry(item) else { return };
        let (path, name) = (entry.item.path.clone(), entry.item.name.clone());
        if entry.item.kind == Kind::Folder { self.list(path, now); return; }
        self.asks.push(Ask::Insert { path, name, at: None });
    }

    /// After `Core` settled the editor: reads the asset on the store lane and sends the insert to the documents host.
    /// `position` is the drop's world point; `at` is where the insert must land, read after the settling.
    pub fn begin_insert(&mut self, path: Arc<str>, name: Arc<str>, position: Option<[f64; 2]>, at: Option<InsertStamp>, cx: &Cx<'_>) {
        if self.busy() { return; }
        if cx.building { self.asks.push(Ask::Notice(Msg::new("app.finishTheFigureOrReturnToAnimateTo2"))); return; }
        let Some(at) = at else { return };
        self.stop_hover();
        let token = self.ticket();
        self.inserting = Some((token, name.clone()));
        self.say(Label::Msg(Msg::new("userLibrary.notice.inserting").with("name", name)), false, cx.now);
        let file = path.rsplit('/').next().map(Arc::from).unwrap_or_else(|| path.clone());
        self.enqueue(StoreWork::Read(path), Purpose::Read { token, name: file, position, at }, cx.now);
        self.rebuild();
    }

    /// The documents host's answer to this panel's insert.
    pub fn insert_done(&mut self, token: u64, result: Result<(), Label>, now: u64) {
        let Some((asked, name)) = self.inserting.clone() else { return };
        if asked != token { return; }
        self.inserting = None;
        match result {
            Ok(()) => {
                self.say(Label::Msg(Msg::new("userLibrary.notice.addedToTheScene").with("name", name)), false, now);
                self.asks.push(Ask::Run(CommandId::ToolSelect));
            }
            Err(message) => self.say(message, true, now),
        }
        self.rebuild();
    }

    /// A registry command the panel owns (`Owner::Library`).
    pub fn run(&mut self, id: CommandId, cx: &Cx<'_>) -> Vec<Effect> {
        let mut effects = Vec::new();
        // Keep the private bin reachable. Its contents can be restored or moved elsewhere,
        // never permanently removed through the registry, even from a command palette.
        if self.page.is_some() && self.source == Source::Mine {
            let bin = store::MOBILE_BIN;
            let reserved = self.target().is_some_and(|entry| entry.item.path.as_ref() == bin);
            let inside = self.folder.split('/').next() == Some(bin);
            if (reserved && matches!(id, CommandId::LibraryRename | CommandId::LibraryMove | CommandId::LibraryRemove))
                || (inside && matches!(id, CommandId::LibraryRemove | CommandId::LibraryNewFolder | CommandId::AddToLibrary)) {
                return effects;
            }
        }
        match id {
            CommandId::LibraryBackgroundAuto => self.background = Background::Auto,
            CommandId::LibraryBackgroundLight => self.background = Background::Light,
            CommandId::LibraryBackgroundDark => self.background = Background::Dark,
            CommandId::LibraryOpen => { if let Some(item) = self.selected.filter(|id| self.entry(*id).is_some()) { self.open(item, cx.now); } }
            CommandId::LibraryRefresh => self.list(self.folder.clone(), cx.now),
            CommandId::LibraryMenu => {
                if let Some(index) = self.selected.and_then(|id| self.model.cards.iter().position(|card| card.id == id)) {
                    let rect = self.model.grid.rects[index];
                    let [left, top, _, offset, _] = self.viewport;
                    let item = self.model.cards[index].id;
                    self.menu(Some(item), crate::overlay::menu::Anchor::Point { x: left + rect.x, y: top + rect.y + rect.h - offset }, false, cx);
                }
            }
            CommandId::LibraryRename => {
                if let Some(entry) = self.selected.and_then(|id| self.entry(id)).filter(|_| !self.busy() && self.source == Source::Mine) {
                    self.rename = Some(model::Rename { item: entry.id, text: entry.item.name.to_string(), max: MAX_NAME });
                    self.stop_hover();
                    effects.push(Effect::FocusTarget(model::ids::RENAME));
                }
            }
            CommandId::LibraryNewFolder => if self.available && !self.busy() && self.dialog.is_none() && !self.fenced {
                let name = cx.presentation.text(&Msg::new("userLibrary.newFolder"));
                self.dialog = Some(Dialog::NewFolder { overlay: None, folder: self.folder.clone(), name, error: None, busy: false });
                self.asks.push(Ask::Dialog { targets: vec![model::ids::DIALOG_NAME, model::ids::DIALOG_CANCEL, model::ids::DIALOG_SUBMIT], initial: model::ids::DIALOG_NAME });
            },
            CommandId::LibraryMove => if let Some(entry) = self.target().cloned() && !self.busy() && self.dialog.is_none() && !self.fenced {
                self.dialog = Some(Dialog::Move { overlay: None, path: entry.item.path.clone(), name: entry.item.name.clone(), browse: Arc::from(""), rows: Vec::new(), browsing: None, error: None, busy: false });
                // The dialog shows once its first folder is listed (`await browse(''); showModal()`).
                self.browse(Arc::from(""), cx.now);
            },
            CommandId::LibraryRemove => if let Some(entry) = self.target().cloned() && !self.busy() && self.dialog.is_none() && !self.fenced {
                self.dialog = Some(Dialog::Remove { overlay: None, path: entry.item.path.clone(), name: entry.item.name.clone(), folder: entry.item.kind == Kind::Folder, error: None, busy: false });
                self.asks.push(Ask::Dialog { targets: vec![model::ids::DIALOG_CANCEL, model::ids::DIALOG_SUBMIT], initial: model::ids::DIALOG_CANCEL });
            },
            CommandId::LibraryReveal => if self.available {
                // A card's menu shows its folder (the folder itself, or the asset's parent); the library's own, the open one.
                let folder = match self.menu_item.and_then(|id| self.entry(id)) {
                    Some(entry) if entry.item.kind == Kind::Folder => entry.item.path.clone(),
                    Some(entry) => Arc::from(entry.item.path.rsplit_once('/').map_or("", |(parent, _)| parent)),
                    None => self.folder.clone(),
                };
                self.enqueue(StoreWork::Reveal(folder), Purpose::Reveal, cx.now);
            },
            CommandId::AddToLibrary => if self.available && self.selection_count > 0 && !self.busy() && !self.fenced { self.asks.push(Ask::Save); },
            other => effects.push(Effect::NotAvailable(other)),
        }
        self.rebuild();
        effects
    }

    /// The card a card command acts on: the one its menu opened for, else the selection (My library only).
    fn target(&self) -> Option<&Entry2> {
        if self.source != Source::Mine { return None; }
        self.menu_item.or(self.selected).and_then(|id| self.entry(id))
    }

    fn move_item(&mut self, entry: Entry2, folder: Arc<str>, dialog: bool, now: u64) {
        if self.busy() || !can_move(&entry.item.path, entry.item.kind == Kind::Folder, &folder) { return; }
        self.stop_hover();
        self.enqueue(StoreWork::Change { path: entry.item.path.clone(), name: None, folder: Some(folder.clone()) }, Purpose::Write(Write::Move { folder, name: entry.item.name.clone(), dialog }), now);
    }

    fn browse(&mut self, folder: Arc<str>, now: u64) {
        let ticket = self.enqueue(StoreWork::List(folder), Purpose::Browse, now);
        if let Some(Dialog::Move { browsing, .. }) = &mut self.dialog { *browsing = ticket; }
    }

    /// The Move dialog's folder listing (`browse`): only the newest asked is shown.
    fn browsed(&mut self, ticket: u64, result: Result<super::store::Listing, Label>) {
        let Some(Dialog::Move { overlay, path, browse, rows, browsing, error, .. }) = &mut self.dialog else { return };
        if *browsing != Some(ticket) { return; }
        *browsing = None;
        match result {
            Ok(listing) => {
                *browse = listing.folder.clone();
                *rows = listing.items.iter().filter(|item| item.kind == Kind::Folder && item.path != *path && item.path.as_ref() != store::MOBILE_BIN).map(|item| (item.path.clone(), item.name.clone())).collect();
                *error = None;
                if overlay.is_none() {
                    let initial = if listing.folder.is_empty() && rows.is_empty() { model::ids::DIALOG_CANCEL } else { model::ids::move_row(0) };
                    let mut targets: Vec<FocusId> = (0..rows.len() + usize::from(!listing.folder.is_empty())).map(model::ids::move_row).collect();
                    targets.extend([model::ids::DIALOG_CANCEL, model::ids::DIALOG_SUBMIT]);
                    self.asks.push(Ask::Dialog { targets, initial });
                }
            }
            Err(failure) => *error = Some(failure),
        }
    }

    /// Create folder, Move here, or the Remove dialog's button.
    fn submit(&mut self, now: u64) {
        let work = match &mut self.dialog {
            Some(Dialog::NewFolder { folder, name, busy: busy @ false, .. }) => { *busy = true; (StoreWork::CreateFolder { folder: folder.clone(), name: name.clone() }, Purpose::Write(Write::NewFolder)) }
            Some(Dialog::Move { path, name, browse, busy: busy @ false, .. }) => {
                *busy = true;
                (StoreWork::Change { path: path.clone(), name: None, folder: Some(browse.clone()) }, Purpose::Write(Write::Move { folder: browse.clone(), name: name.clone(), dialog: true }))
            }
            Some(Dialog::Remove { path, busy: busy @ false, .. }) => {
                *busy = true;
                let work = if self.page.is_some() {
                    StoreWork::MobileBin { path: path.clone(), restore: false }
                } else { StoreWork::Trash(path.clone()) };
                (work, Purpose::Write(Write::Trash))
            }
            _ => return,
        };
        self.enqueue(work.0, work.1, now);
    }

    fn close_dialog(&mut self) -> Vec<Effect> {
        let overlay = match self.dialog.take() {
            Some(Dialog::NewFolder { overlay, .. } | Dialog::Move { overlay, .. } | Dialog::Remove { overlay, .. }) => overlay,
            None => return Vec::new(),
        };
        if let Some(id) = overlay { self.asks.push(Ask::Close(id)); }
        vec![Effect::FocusTarget(model::ids::GRID)]
    }

    /// The overlay stack opened the dialog asked for.
    pub fn dialog_opened(&mut self, id: u64) {
        if let Some(Dialog::NewFolder { overlay, .. } | Dialog::Move { overlay, .. } | Dialog::Remove { overlay, .. }) = &mut self.dialog { *overlay = Some(id); }
        self.rebuild();
    }

    /// A store write's answer.
    fn wrote(&mut self, write: Write, result: Result<super::store::Wrote, Label>, now: u64) {
        let dialog_error = |panel: &mut Panel, error: Label| match &mut panel.dialog {
            Some(Dialog::NewFolder { error: slot, busy, .. } | Dialog::Move { error: slot, busy, .. } | Dialog::Remove { error: slot, busy, .. }) => { *slot = Some(error); *busy = false; }
            None => panel.say(error, true, now),
        };
        match (write, result) {
            (Write::Rename, Ok(wrote)) => {
                self.rename = None;
                if let Some(path) = wrote.path { self.select_after = Some((path, false)); }
                self.asks_focus = Some(model::ids::GRID);
                self.list(self.folder.clone(), now);
            }
            (Write::Rename, Err(error)) => { self.say(error, true, now); self.asks_focus = Some(model::ids::RENAME); }
            (Write::NewFolder, Ok(wrote)) => {
                let effects = self.close_dialog();
                drop(effects);
                if let Some(path) = wrote.path { self.select_after = Some((path, false)); }
                self.list(self.folder.clone(), now);
            }
            (Write::Move { folder, name, dialog }, Ok(_)) => {
                if dialog { drop(self.close_dialog()); }
                self.selected = None;
                let place = if folder.is_empty() { Arg::Msg(Msg::new("userLibrary.library2")) } else { Arg::Text(Arc::from(folder.rsplit('/').next().unwrap_or(""))) };
                let text = if dialog { Msg::new("userLibrary.notice.movedTo2").with("value0", place) } else { Msg::new("userLibrary.notice.movedTo").with("name", name).with("value1", place) };
                self.list(self.folder.clone(), now);
                self.say(Label::Msg(text), false, now);
            }
            (Write::Trash, Ok(_)) => {
                drop(self.close_dialog());
                self.selected = None;
                self.list(self.folder.clone(), now);
                self.say(Label::key("userLibrary.movedToRecycleBin"), false, now);
            }
            (Write::Move { dialog: false, .. }, Err(error)) => self.say(error, true, now),
            (Write::NewFolder | Write::Move { .. } | Write::Trash, Err(error)) => dialog_error(self, error),
            (Write::Save { folder }, Ok(wrote)) => {
                self.saving = None;
                self.search.clear();
                self.filter = Filter::All;
                if let Some(path) = wrote.path { self.select_after = Some((path, true)); }
                self.list(folder.clone(), now);
                self.say(Label::Msg(Msg::new("userLibrary.notice.savedTo").with("value0", folder_arg(&folder))), false, now);
            }
            (Write::Save { .. }, Err(error)) => { self.saving = None; self.say(error, true, now); }
        }
    }

    // ---- Add selection ------------------------------------------------------------------------------------------------

    /// After `Core` settled the editor (`pause`, `finishEdit`): My library shows, and the save waits for the engine to
    /// hold the revision it was asked at (today's drawing barrier).
    pub fn begin_save(&mut self, stamp: Option<SaveStamp>, cx: &Cx<'_>) {
        let Some(stamp) = stamp.filter(|stamp| !stamp.uids.is_empty()) else { return };
        if self.busy() || self.fenced || self.lanes.is_none() { return; }
        if self.source != Source::Mine { self.source = Source::Mine; self.search.clear(); }
        if !cx.visible { self.asks.push(Ask::Run(CommandId::PanelToggleLibrary)); }
        self.stop_hover();
        let token = self.ticket();
        self.saving = Some(Saving { token, stamp, folder: self.folder.clone(), phase: SavePhase::Published });
        self.say(Label::key("userLibrary.notice.savingArtworkAndPreview"), false, cx.now);
        self.status = self.status.take().map(|(status, _)| (status, None));
        self.advance_save(cx);
    }

    fn fail_save(&mut self, error: Label, now: u64) { self.saving = None; self.say(error, true, now); }

    fn advance_save(&mut self, cx: &Cx<'_>) {
        let Some(saving) = &mut self.saving else { return };
        let asked = (saving.stamp.document, saving.stamp.revision);
        // `revision !== editor.revision`: an edit since the click fails the save.
        if !matches!(saving.phase, SavePhase::Writing) && cx.revision != Some(asked) {
            return self.fail_save(Label::key("errors.userLibrary.theSelectionChangedBeforeSavingToTheLibrary"), cx.now);
        }
        if matches!(saving.phase, SavePhase::Published) && cx.published == Some(asked) {
            saving.phase = SavePhase::Exporting;
            let request = Request::LibraryExport { document: asked.0, revision: asked.1, uids: saving.stamp.uids.clone(), tick: saving.stamp.tick, token: saving.token };
            self.send(request);
        }
    }

    /// The documents host's export for Add selection.
    pub fn exported(&mut self, token: u64, result: Result<Box<styk_engine::document_export::LibraryAsset>, HostError>, cx: &Cx<'_>) {
        if !self.saving.as_ref().is_some_and(|saving| saving.token == token) { return; }
        match result {
            // The engine moved on before the export ran: ask again once it holds the revision.
            Err(HostError::Stale) => { if let Some(saving) = &mut self.saving { saving.phase = SavePhase::Published; } }
            Err(error) => return self.fail_save(refusal(&error), cx.now),
            Ok(asset) => {
                let (ext, kind) = if asset.movieclip { ("stykmov", "movieclip") } else { ("stkz", if asset.set { "set" } else { "figure" }) };
                let untitled = cx.presentation.text(&Msg::new("userLibrary.untitledAsset"));
                let name = super::store::safe_name(&asset.name, &untitled);
                let bytes: Arc<[u8]> = Arc::from(asset.bytes);
                let ticket = self.ticket();
                if let Some(saving) = &mut self.saving { saving.phase = SavePhase::Drawing { bytes: bytes.clone(), ext, kind, name }; }
                self.poster_wait = Some(ThumbJob { ticket, cancel: Cancel::new(), work: ThumbWork::Poster { bytes, ext } });
                self.pump_thumbs();
            }
        }
        self.advance_save(cx);
    }

    fn poster_drawn(&mut self, token: u64, drawn: Option<Drawn>, now: u64) {
        let Some(saving) = &mut self.saving else { return };
        if saving.token != token { return; }
        let SavePhase::Drawing { bytes, ext, kind, name } = std::mem::replace(&mut saving.phase, SavePhase::Writing) else { return };
        let Some(png) = drawn.and_then(|drawn| drawn.png) else { return self.fail_save(Label::key("userLibrary.previewUnavailableForThisFile"), now) };
        let folder = saving.folder.clone();
        self.enqueue(StoreWork::Save { folder: folder.clone(), name, ext, kind, bytes, png }, Purpose::Write(Write::Save { folder }), now);
        if self.store_queue.is_empty() && self.store_flight.is_none() { self.fail_save(Label::key("errors.editorSessions.finishTheCurrentOperationFirst"), now); }
    }

    // ---- Quit ---------------------------------------------------------------------------------------------------------

    /// Quit's fence: nothing new starts; queued work and reads are dropped (as `library.dispose()` ends today's), the
    /// hover and thumbnails stop. A write already running is left to finish: [`Panel::idle`] says when.
    pub fn fence(&mut self) {
        if self.fenced { return; }
        self.fenced = true;
        while let Some((job, _)) = self.dequeue() { self.retire(Box::new(job.work)); }
        if let Some((work, _)) = self.waiting_save.take() { self.retire(Box::new(work)); }
        if let Some(job) = self.poster_wait.take() { self.retire(Box::new(job.work)); }
        self.saving = None;
        self.inserting = None;
        self.retry = None;
        if let Some((_, ThumbFor::Card(_) | ThumbFor::Poster(_), cancel)) = &self.thumb_flight { cancel.cancel(); }
        self.stop_hover();
        self.rebuild();
    }

    /// Session end: the fence, and the write in flight cancelled (a stage not committed is abandoned by its job; a
    /// committed write stays). The panel no longer waits for it.
    pub fn abandon(&mut self) {
        self.fence();
        if let Some(cancel) = self.write_flight.take() { cancel.cancel(); }
    }

    /// Under quit's fence: takes the store's receipt (the write in flight landed or failed) and starts nothing after it.
    pub fn drain(&mut self) {
        let Some(lanes) = &self.lanes else { return };
        if let Some((ticket, done)) = lanes.store.take() && self.store_flight.as_ref().is_some_and(|(flight, _)| *flight == ticket) {
            self.store_flight = None;
            self.write_flight = None;
            self.retire(Box::new(done));
            self.flush_retired();
        }
    }

    /// No library write is running: what quit waits for before `QuitReady`.
    pub fn idle(&self) -> bool { self.write_flight.is_none() }

    /// Before a command runs or the document changes (`finishCurrentEdit`): the rename's draft stays open (it commits
    /// on its own blur), the drag ends.
    pub fn finish(&mut self) {
        if self.press.take().is_some_and(|press| press.dragging) { self.suppress = true; }
        self.scroll_due = None;
    }

    /// The menus (`showMenu`): a card's, or the library's own (the options button adds Preview background and Rig
    /// examples).
    fn menu(&mut self, item: Option<ItemId>, anchor: crate::overlay::menu::Anchor, options: bool, cx: &Cx<'_>) {
        self.stop_hover();
        self.menu_item = item;
        let text = |key: &'static str| cx.presentation.text(&Msg::new(key));
        let row = |id: CommandId, key: &'static str, icon: &'static str, disabled: bool| {
            let mut row = Row::new(id, text(key));
            row.icon = Some(icon.into());
            row.disabled = disabled;
            Entry::Item(row)
        };
        let busy = self.busy();
        let entries = match item.and_then(|id| self.entry(id)) {
            Some(entry) => {
                let folder = entry.item.kind == Kind::Folder;
                let mut remove = row(CommandId::LibraryRemove, "userLibrary.moveToRecycleBin", "trash", busy);
                if let Entry::Item(row) = &mut remove { row.danger = true; }
                vec![
                    row(CommandId::LibraryOpen, if folder { "userLibrary.open" } else { "userLibrary.insert" }, if folder { "folder" } else { "plus" }, busy),
                    row(CommandId::LibraryRename, "common.rename", "text", busy),
                    row(CommandId::LibraryMove, "userLibrary.moveTo", "arrow-right", busy),
                    row(CommandId::LibraryReveal, "userLibrary.showInFolder", "folder", false),
                    Entry::Separator,
                    remove,
                ]
            }
            None => {
                let mine = self.available;
                let mut rows = vec![
                    row(CommandId::LibraryNewFolder, "userLibrary.newFolder", "folder-plus", !mine || busy),
                    row(CommandId::AddToLibrary, "userLibrary.addSelection", "plus", !mine || busy || self.selection_count == 0),
                    Entry::Separator,
                    row(CommandId::LibraryRefresh, "userLibrary.refresh", "rotate", !mine),
                    row(CommandId::LibraryReveal, "userLibrary.showInFolder", "folder", !mine),
                ];
                if options {
                    let radio = |id: CommandId, key: &'static str, on: bool| {
                        let mut row = Row::new(id, text(key));
                        row.radio = true;
                        row.checked = Some(on);
                        Entry::Item(row)
                    };
                    let mut background = Row::new(CommandId::LibraryBackgroundAuto, text("userLibrary.previewBackground"));
                    background.icon = Some("image".into());
                    background.submenu = Some(vec![
                        radio(CommandId::LibraryBackgroundAuto, "userLibrary.automatic", self.background == Background::Auto),
                        radio(CommandId::LibraryBackgroundLight, "userLibrary.light", self.background == Background::Light),
                        radio(CommandId::LibraryBackgroundDark, "userLibrary.dark", self.background == Background::Dark),
                    ]);
                    rows.extend([Entry::Separator, Entry::Item(background), row(CommandId::RigExamples, "userLibrary.rigExamples2", "person", false)]);
                }
                rows
            }
        };
        let invoker = Some(if options { model::ids::OPTIONS } else { model::ids::GRID });
        self.asks.push(Ask::Menu(crate::overlay::host::Event::OpenMenu { entries, anchor, invoker, keyboard: false }));
    }

    /// Takes the lanes' answers, follows visibility and the editor's selection, and rebuilds the model. On every refresh.
    pub fn refresh(&mut self, cx: &Cx<'_>, selection_count: usize, seeking: bool) {
        if cx.visible != self.visible {
            self.visible = cx.visible;
            self.stop_hover();
            if self.visible { self.list(self.folder.clone(), cx.now); }
        }
        if selection_count != self.selection_count {
            // A playhead move waits for the playhead to rest (`editorChanged`'s 250 ms); anything else shows at once.
            if seeking { if self.selection_due.is_none() { self.selection_due = Some(cx.now + SEEK_DEBOUNCE_MS); } }
            else { self.selection_count = selection_count; self.selection_due = None; }
        }
        if cx.overlay_open && !self.menu_open { self.stop_hover(); }
        self.menu_open = cx.overlay_open;
        // A dialog the stack closed on its own (Escape, teardown) ends its draft.
        if let Some(Dialog::NewFolder { overlay: Some(id), .. } | Dialog::Move { overlay: Some(id), .. } | Dialog::Remove { overlay: Some(id), .. }) = &self.dialog
            && !cx.overlays.contains(id) { self.dialog = None; }
        self.advance_save(cx);
        if let Some(request) = self.retry.take() { self.send(request); }
        self.poll(cx);
        self.rebuild();
    }

    /// The wake: the hover's timers, the status line's fade, the selection debounce and the auto-scroll.
    pub fn tick(&mut self, now: u64, selection_count: usize) -> Vec<Effect> {
        self.hover_tick(now);
        if self.status.as_ref().is_some_and(|(_, due)| due.is_some_and(|due| now >= due)) { self.status = None; }
        if self.selection_due.is_some_and(|due| now >= due) { self.selection_due = None; self.selection_count = selection_count; }
        let mut effects = self.scroll_tick(now);
        self.rebuild();
        effects.extend(self.take_view_effects());
        effects
    }

    /// Focus moves and reveals a lane's answer asked for (the renamed card, the saved asset scrolled into view).
    pub fn take_view_effects(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(target) = self.asks_focus.take() { effects.push(Effect::FocusTarget(target)); }
        if let Some(item) = self.asks_reveal.take() { effects.push(Effect::Library(ViewRequest::Reveal { item, center: false })); }
        effects
    }

    // ---- The model ----------------------------------------------------------------------------------------------------

    /// The items shown: folders always, assets by the Show filter, then the search (`visibleItems`).
    fn shown(&self) -> Vec<&Entry2> {
        let query = self.search.trim().to_lowercase();
        self.entries.iter().filter(|entry| {
            let kind = match self.filter { Filter::All => true, Filter::Figures => matches!(entry.item.kind, Kind::Figure | Kind::Set), Filter::Movieclips => entry.item.kind == Kind::Movieclip };
            (entry.item.kind == Kind::Folder || kind) && (query.is_empty() || entry.item.name.to_lowercase().contains(&query))
        }).collect()
    }

    fn rebuild(&mut self) {
        let shown = self.shown();
        let grid = grid::layout(self.viewport[2], shown.len());
        let selected = self.selected.filter(|id| shown.iter().any(|entry| entry.id == *id));
        let dragging = self.press.as_ref().filter(|press| press.dragging);
        let destination = dragging.map(|press| self.destination(press.item, press.over)).unwrap_or(Destination::None);
        let (hover_item, playing) = match &self.hover {
            Hover::Showing { item, playing, .. } => (Some(*item), Some(playing.clone())),
            Hover::Asking { item, playing: Some(playing), .. } if playing.frame.is_some() => (Some(*item), Some(playing.clone())),
            _ => (None, None),
        };
        let cards: Vec<Card> = shown.iter().map(|entry| {
            let item = &entry.item;
            let thumbnail = if item.kind == Kind::Folder { Thumbnail::Folder } else {
                match self.thumbs.get(&Self::key(item)) {
                    None => Thumbnail::Loading,
                    Some(None) => Thumbnail::Unavailable,
                    Some(Some((picture, matte))) => Thumbnail::Ready { picture: picture.clone(), matte: self.matte(*matte) },
                }
            };
            let playing = (hover_item == Some(entry.id)).then(|| playing.clone()).flatten().and_then(|playing| {
                let (frame, tick) = playing.frame?;
                Some(model::Playing { frame, matte: self.matte(playing.matte), progress: ((tick + 1.0) / playing.duration.max(1.0)).clamp(0.0, 1.0) as f32 })
            });
            let name = item.name.clone();
            let tooltip = if self.hover_failed.contains(&entry.id) { Msg::new("libraryHoverPreview.animationPreviewUnavailableDoubleClickToInsertThis") } else { match item.kind {
                Kind::Folder => Msg::new("userLibrary.nameDoubleClickToOpenOrDropAssetsHere").with("name", name.clone()),
                Kind::Movieclip => Msg::new("userLibrary.nameDoubleClickToInsertOrDragOntoThe").with("name", name.clone()).with("value1", Msg::new("userLibrary.hoverToPlay2")),
                _ => Msg::new("userLibrary.nameDoubleClickToInsertOrDragOntoThe").with("name", name.clone()).with("value1", ""),
            } };
            Card {
                id: entry.id, focus: model::ids::card(entry.id),
                name: if item.path.as_ref() == store::MOBILE_BIN { Label::key("course.trash") } else { Label::Plain(name.clone()) },
                kind: item.kind,
                badge: match item.kind { Kind::Movieclip => Some(model::Badge::Clip), Kind::Set => Some(model::Badge::Set), _ => None },
                thumbnail,
                hint: (item.kind == Kind::Movieclip).then(|| Label::key(if playing.is_some() { "libraryHoverPreview.playing" } else { "userLibrary.hoverToPlay" })),
                playing, tooltip,
                accessible: Msg::new("userLibrary.assetLabel").with("name", name.clone()).with("kind", item.kind.label()),
                more: Msg::new("userLibrary.actionsFor").with("name", name),
                selected: selected == Some(entry.id),
                drop_target: destination == Destination::Folder(entry.id),
                dragging: dragging.is_some_and(|press| press.item == entry.id),
                renaming: self.rename.as_ref().is_some_and(|rename| rename.item == entry.id),
            }
        }).collect();
        let root_title: Arc<str> = self.lanes.as_ref().map(|lanes| lanes.root.clone()).unwrap_or_else(|| Arc::from(""));
        let mut crumbs = vec![Crumb { folder: Arc::from(""), label: Label::key("userLibrary.library2"), title: Label::Plain(root_title), current: false, drop_target: destination == Destination::Crumb(0) }];
        let mut path = String::new();
        for part in self.folder.split('/').filter(|part| !part.is_empty()).take(MAX_CRUMBS - 1) {
            if !path.is_empty() { path.push('/'); }
            path.push_str(part);
            let index = crumbs.len();
            let label = if path == store::MOBILE_BIN { Label::key("course.trash") } else { Label::Plain(Arc::from(part)) };
            crumbs.push(Crumb { folder: Arc::from(path.as_str()), label: label.clone(), title: label, current: false, drop_target: destination == Destination::Crumb(index) });
        }
        if let Some(last) = crumbs.last_mut() { last.current = true; }
        let busy = self.busy();
        let add = add_button(self.selection_count, &self.folder, !busy && self.selection_count > 0 && self.available);
        let properties_add = (self.selection_count > 0 && self.available).then(|| model::AddButton { label: Msg::new("userLibrary.addToLibrary"), ..add.clone() });
        let empty = cards.is_empty().then(|| self.empty_state());
        let ghost = dragging.and_then(|press| {
            let entry = self.entry(press.item)?;
            let (picture, matte) = match self.thumbs.get(&Self::key(&entry.item)) { Some(Some((picture, matte))) => (Some(picture.clone()), self.matte(*matte)), _ => (None, Matte::Neutral) };
            let hint = match destination {
                Destination::Folder(target) => Msg::new("libraryDrag.moveToName").with("name", self.entry(target).map(|t| t.item.name.clone()).unwrap_or_default()),
                Destination::Crumb(index) => Msg::new("libraryDrag.moveToName").with("name", match self.model.crumbs.get(index).map(|c| c.folder.clone()) {
                    Some(folder) if !folder.is_empty() => Arg::Text(Arc::from(folder.rsplit('/').next().unwrap_or(""))),
                    _ => Arg::Msg(Msg::new("userLibrary.library2")),
                }),
                Destination::Stage => Msg::new("libraryDrag.addToScene"),
                Destination::None if entry.item.kind == Kind::Folder => Msg::new("libraryDrag.dropOnAFolder"),
                Destination::None => Msg::new("libraryDrag.dropOnAFolderOrCanvas"),
            };
            Some(Ghost { item: press.item, name: Label::Plain(entry.item.name.clone()), picture, matte, hint, at: [press.at[0] as f32, press.at[1] as f32], destination })
        });
        let dialog = self.dialog.as_ref().and_then(|dialog| self.dialog_model(dialog));
        // The loading ring turns while a card on screen (not the 150 px margin) is still loading its preview.
        let [_, _, _, offset, height] = self.viewport;
        let ring = cards.iter().zip(&grid.rects).any(|(card, rect)| card.thumbnail == Thumbnail::Loading && rect.y + rect.h > offset && rect.y < offset + height);
        if ring != self.ring { self.ring = ring; self.asks.push(Ask::Ring(ring)); }
        let next = Model {
            source: self.source, community: false, available: self.available, search: self.search.clone(), filter: self.filter,
            crumbs, count: Msg::count("counts.items", cards.len() as f64), tab_stop: selected.or(cards.first().map(|card| card.id)),
            cards, grid, empty, status: self.status.as_ref().map(|(status, _)| status.clone()), add, properties_add,
            background: self.background, rename: self.rename.clone(), dialog, ghost, stage_drop: destination == Destination::Stage, busy,
        };
        if *self.model != next {
            let old = std::mem::replace(&mut self.model, Arc::new(next));
            self.retire(Box::new(old));
        }
        self.flush_retired();
    }

    /// A dialog as its view draws it (shown once the stack opened it).
    fn dialog_model(&self, dialog: &Dialog) -> Option<model::Dialog> {
        Some(match dialog {
            Dialog::NewFolder { overlay, folder, name, error, busy } => model::Dialog::NewFolder {
                overlay: (*overlay)?,
                place: Msg::new("userLibrary.in").with("value", if folder.is_empty() { Arg::Msg(Msg::new("userLibrary.myLibrary")) } else { Arg::Text(Arc::from(folder.split('/').collect::<Vec<_>>().join(" \u{203a} "))) }),
                name: name.clone(), max: MAX_NAME, error: error.clone(), busy: *busy,
            },
            Dialog::Move { overlay, name, browse, rows, error, busy, .. } => {
                let mut list = Vec::new();
                if !browse.is_empty() {
                    let parent: Arc<str> = Arc::from(browse.rsplit_once('/').map_or("", |(parent, _)| parent));
                    let (label, accessible) = if parent.is_empty() { (Label::key("userLibrary.myLibrary"), Label::key("userLibrary.myLibrary")) } else {
                        (Label::Plain(Arc::from(parent.rsplit('/').next().unwrap_or(""))), Label::Msg(Msg::new("userLibrary.folderLocation").with("folder", parent.replace('/', " \u{203a} "))))
                    };
                    list.push(model::MoveRow { folder: parent, label, accessible: Some(accessible), parent: true, focus: model::ids::move_row(0) });
                }
                for (path, folder_name) in rows {
                    let index = list.len();
                    list.push(model::MoveRow { folder: path.clone(), label: Label::Plain(folder_name.clone()), accessible: None, parent: false, focus: model::ids::move_row(index) });
                }
                let empty = list.iter().all(|row| row.parent);
                model::Dialog::Move {
                    overlay: (*overlay)?, title: Msg::new("userLibrary.move").with("name", name.clone()),
                    location: Msg::new("userLibrary.library").with("value", if browse.is_empty() { String::new() } else { format!(" \u{203a} {}", browse.replace('/', " \u{203a} ")) }),
                    rows: list, empty, error: error.clone(), busy: *busy,
                }
            }
            Dialog::Remove { overlay, name, folder, error, busy, .. } => model::Dialog::Remove {
                overlay: (*overlay)?, title: Msg::new("userLibrary.remove").with("name", name.clone()),
                text: Msg::new("userLibrary.copiesAlreadyInYourScenesStayAvailable")
                    .with("value", Msg::new(if *folder { "userLibrary.thisFolderAndItsContents" } else { "userLibrary.thisAssetAndItsPreview" }))
                    .with("dialog", Msg::new("userLibrary.willMoveToTheRecycleBin")),
                button: Label::key("userLibrary.moveToRecycleBin"), error: error.clone(), busy: *busy,
            },
        })
    }

    /// The Preview background override wins over the poster's own matte (`data-background`).
    fn matte(&self, own: Matte) -> Matte {
        match self.background { Background::Auto => own, Background::Light => Matte::Light, Background::Dark => Matte::Dark }
    }

    /// `renderEmpty(filtered)`.
    fn empty_state(&self) -> model::Empty {
        let filtered = (!self.search.trim().is_empty() || self.filter != Filter::All) && !self.entries.is_empty();
        let selection = self.selection_count > 0;
        if filtered {
            model::Empty { title: Label::key("userLibrary.noMatches"), text: None, actions: vec![EmptyAction::ClearSearch] }
        } else if self.lanes.is_none() {
            model::Empty { title: Label::key("userLibrary.libraryIsAvailableInTheDesktopApp"), text: Some(Label::key("userLibrary.saveFiguresAndMovieclipsThereToReuseThem")), actions: vec![EmptyAction::RigExamples] }
        } else if !self.folder.is_empty() {
            model::Empty { title: Label::key("userLibrary.emptyFolder"), text: Some(Label::key("userLibrary.dragAssetsOntoThisFolderSNameAbove")), actions: if selection { vec![] } else { vec![EmptyAction::RigExamples] } }
        } else {
            model::Empty {
                title: Label::key("userLibrary.noSavedAssetsYet"),
                text: Some(Label::key(if selection { "userLibrary.addTheSelectionBelowToReuseItIn" } else { "userLibrary.selectFiguresOrAMovieclipAndChooseAdd" })),
                actions: if selection { vec![EmptyAction::RigExamples] } else { vec![EmptyAction::BrowseCommunity, EmptyAction::RigExamples] },
            }
        }
    }
}

fn rect(anchor: crate::layout::Rect) -> crate::overlay::placement::Rect {
    crate::overlay::placement::Rect { x: anchor.x, y: anchor.y, width: anchor.w, height: anchor.h }
}

/// The payload bytes a store job holds while it waits (a save's file and preview, a kept preview).
fn payload(work: &StoreWork) -> usize {
    match work {
        StoreWork::Save { bytes, png, .. } => bytes.len() + png.len(),
        StoreWork::CachePreview { png, .. } => png.len(),
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Admit { Now, Wait, Full }

/// The store queue's admission: at most `MAX_QUEUED` jobs and `MAX_QUEUED_BYTES` of payload. A payload that does not fit
/// waits; one larger than the whole bound is admitted when no other payload waits (today accepts a 256 MiB asset).
/// Escape, Cancel and the quit fence never pass through here.
fn admit(jobs: usize, queued: usize, bytes: usize) -> Admit {
    if jobs >= MAX_QUEUED { return Admit::Full; }
    if bytes == 0 || queued == 0 || queued + bytes <= MAX_QUEUED_BYTES { Admit::Now } else { Admit::Wait }
}

/// A lane that frees what it is handed.
trait Retire { fn retire(&self, value: Vec<Box<dyn Send>>) -> Result<(), Vec<Box<dyn Send>>>; }
impl<I: Send + 'static, O: Send + 'static> Retire for Worker<I, O> {
    fn retire(&self, value: Vec<Box<dyn Send>>) -> Result<(), Vec<Box<dyn Send>>> { Worker::retire(self, value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(mib: usize) -> StoreWork {
        StoreWork::Save { folder: Arc::from(""), name: "Big".into(), ext: "stkz", kind: "figure", bytes: Arc::from(vec![0u8; mib << 20]), png: Arc::from(vec![0u8; 8]) }
    }

    #[test]
    fn the_store_queue_holds_eight_jobs_and_64_mib_and_a_larger_save_waits_its_turn() {
        assert_eq!(admit(0, 0, 200 << 20), Admit::Now, "one asset larger than the bound runs alone, as today accepts it");
        assert_eq!(admit(1, 40 << 20, 30 << 20), Admit::Wait);
        assert_eq!(admit(1, 40 << 20, 20 << 20), Admit::Now);
        assert_eq!(admit(MAX_QUEUED, 0, 0), Admit::Full);
        // No lanes: what is admitted stays queued, so the accounting shows.
        let mut panel = Panel::default();
        let first = panel.enqueue(save(40), Purpose::Write(Write::Save { folder: Arc::from("") }), 0);
        assert!(first.is_some());
        assert_eq!(panel.queued_bytes, (40 << 20) + 8);
        let second = panel.enqueue(save(100), Purpose::Write(Write::Save { folder: Arc::from("") }), 0);
        assert!(second.is_some(), "a save is never refused for its size");
        assert_eq!(panel.store_queue.len(), 1, "the 100 MiB save waits outside the queue");
        assert!(panel.waiting_save.is_some());
        let cache = StoreWork::CachePreview { path: Arc::from("a.stkz"), modified: 1, png: Arc::from(vec![0u8; 30 << 20]), set: false };
        let retired = panel.retired.len();
        assert_eq!(panel.enqueue(cache, Purpose::Cache, 0), None, "a kept preview past the bound is dropped, to a lane");
        assert_eq!(panel.retired.len(), retired + 1);
        // The first save leaves for the lane: the waiting one takes its place.
        let (job, _) = panel.dequeue().expect("queued");
        assert_eq!(payload(&job.work), (40 << 20) + 8);
        assert!(panel.waiting_save.is_none());
        assert_eq!((panel.store_queue.len(), panel.queued_bytes), (1, (100 << 20) + 8));
        // Eight jobs: the ninth is refused visibly.
        let mut panel = Panel::default();
        for _ in 0..MAX_QUEUED { assert!(panel.enqueue(StoreWork::Reveal(Arc::from("")), Purpose::Reveal, 0).is_some()); }
        assert_eq!(panel.enqueue(StoreWork::Reveal(Arc::from("")), Purpose::Reveal, 0), None);
        assert!(panel.status.as_ref().is_some_and(|(status, _)| status.error));
    }
}
