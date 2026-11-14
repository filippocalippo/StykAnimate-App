//! The Library panel's read paths through the real `Core::dispatch`, the documents host and the panel's lanes, on an
//! in-memory library root (nothing on disk is read or written).

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use styk_core::app::Core;
use styk_core::commands::{Command, CommandId, Effect};
use styk_core::documents::{Documents, DocumentsError, Effect as DocEffect, HostOptions, Request};
use styk_core::focus::{FocusArea, FocusTarget, ScopeId, TargetKind};
use styk_core::i18n::Label;
use styk_core::library::model::{ids, Thumbnail};
use styk_core::library::{Destination, Event, ItemId, Kind};
use styk_doc::{json, Value};
use styk_engine::{Budgets, Engine};
use styk_services::files::fake::MemoryFiles;
use styk_services::files::{DirEntry, FileFuture, FileTarget, Files};
use styk_services::images::fake::{encode, RawImages};
use styk_services::{Cancel, FixedClock, Job, SpawnError, Spawner};

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");
const FIGURE: &[u8] = include_bytes!("../../../tests/containers/figure.stkz");
const CLIP: &[u8] = include_bytes!("../../../tests/containers/movieclip-motion.stykmov");

/// The interface thread (a test opts in) records the largest block it frees: stale results must be freed on a lane.
struct TrackDrops;
thread_local! {
    static WATCH_DROPS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LARGEST_DROP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
// SAFETY: forwards to the system allocator; the bookkeeping touches only this thread's cells.
unsafe impl std::alloc::GlobalAlloc for TrackDrops {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 { unsafe { std::alloc::System.alloc(layout) } }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        let _ = WATCH_DROPS.try_with(|watch| if watch.get() { let _ = LARGEST_DROP.try_with(|largest| largest.set(largest.get().max(layout.size()))); });
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: TrackDrops = TrackDrops;

struct Threads;
impl Spawner for Threads {
    fn spawn(&self, name: &str, job: Job) -> Result<(), SpawnError> {
        std::thread::Builder::new().name(name.into()).spawn(job).map(|_| ()).map_err(|error| SpawnError(error.to_string()))
    }
}

/// The in-memory files, with gates a test closes to hold a listing or a read on the lane until it opens them.
#[derive(Default)]
struct Gated { files: MemoryFiles, gate: Mutex<Gates>, opened: Condvar }
#[derive(Default)]
struct Gates { lists: bool, reads: bool, writes: bool, held: usize }
impl Gated {
    fn hold(&self, lists: bool, reads: bool) { let mut gate = self.gate.lock().unwrap(); gate.lists = lists; gate.reads = reads; self.opened.notify_all(); }
    fn held(&self) -> usize { self.gate.lock().unwrap().held }
    fn hold_writes(&self, on: bool) { self.gate.lock().unwrap().writes = on; self.opened.notify_all(); }
    fn wait_write(&self) {
        let mut gate = self.gate.lock().unwrap();
        if gate.writes { gate.held += 1; }
        while gate.writes { gate = self.opened.wait(gate).unwrap(); }
    }
    fn wait(&self, list: bool) {
        let mut gate = self.gate.lock().unwrap();
        if (list && gate.lists) || (!list && gate.reads) { gate.held += 1; }
        while (list && gate.lists) || (!list && gate.reads) { gate = self.opened.wait(gate).unwrap(); }
    }
}
impl Files for Gated {
    fn read<'a>(&'a self, target: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Arc<[u8]>> {
        let asset = target.path().extension().is_some_and(|e| e == "stkz" || e == "stykmov");
        Box::pin(async move { if asset { self.wait(false); } self.files.read(target, maximum, cancel).await })
    }
    fn replace<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> { self.files.replace(target, bytes, cancel) }
    fn list<'a>(&'a self, dir: &'a FileTarget, maximum: usize, cancel: &'a Cancel) -> FileFuture<'a, Vec<DirEntry>> {
        Box::pin(async move { self.wait(true); self.files.list(dir, maximum, cancel).await })
    }
    fn entry<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, Option<DirEntry>> { self.files.entry(target, cancel) }
    fn create_dir_new<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> { Box::pin(async move { self.wait_write(); self.files.create_dir_new(target, cancel).await }) }
    fn move_new<'a>(&'a self, from: &'a FileTarget, to: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> { Box::pin(async move { self.wait_write(); self.files.move_new(from, to, cancel).await }) }
    fn create_new<'a>(&'a self, target: &'a FileTarget, bytes: &'a [u8], cancel: &'a Cancel) -> FileFuture<'a, ()> { Box::pin(async move { self.wait_write(); self.files.create_new(target, bytes, cancel).await }) }
    fn recycle<'a>(&'a self, target: &'a FileTarget, cancel: &'a Cancel) -> FileFuture<'a, ()> { Box::pin(async move { self.wait_write(); self.files.recycle(target, cancel).await }) }
    fn remove_own<'a>(&'a self, target: &'a FileTarget) -> FileFuture<'a, ()> { self.files.remove_own(target) }
}

fn root() -> PathBuf { PathBuf::from("memory-library-root") }
fn at(path: &str) -> FileTarget { FileTarget::new(root().join(path)) }

struct Rig { core: Core, files: Arc<Gated>, now: u64 }

impl Rig {
    fn new() -> Rig {
        let files = Arc::new(Gated::default());
        files.files.mkdir(root().join("Props"));
        files.files.mkdir(root().join("Props").join("Small"));
        files.files.put(at("Hero.stkz"), Arc::from(FIGURE));
        files.files.put(at("Hero.stkz.png"), Arc::from(encode(4, 4, [255, 255, 255, 255])));
        files.files.put(at("Pair.stkz"), Arc::from(FIGURE));
        files.files.put(at("Pair.stkz.json"), Arc::from(&br#"{"version":1,"kind":"set"}"#[..]));
        files.files.put(at("Clip.stykmov"), Arc::from(CLIP));
        files.files.put(at(".hidden.stkz"), Arc::from(FIGURE));
        files.files.put(at("notes.txt"), Arc::from(&b"x"[..]));
        files.files.link(root().join("Linked"));
        files.files.put(at("Props/Box.stkz"), Arc::from(FIGURE));
        let (send, receive) = std::sync::mpsc::channel::<()>();
        drop(receive);
        let mut documents = Documents::new();
        documents.attach_host(HostOptions {
            engine: Engine::new(|| 0.0, Budgets::for_device(None)), spawner: Arc::new(Threads), files: Arc::new(MemoryFiles::default()),
            startup: json::parse(STARTUP).unwrap(), clock: Arc::new(|| 0.0), notify: Arc::new(move || { let _ = send.send(()); }),
        }).unwrap();
        let mut core = Core::new(documents);
        core.start_runtime(Arc::new(Threads), Arc::new(FixedClock::new()), styk_core::stage::Progress::new()).unwrap();
        let mut rig = Rig { core, files: files.clone(), now: 1 };
        let opened = rig.core.dispatch_document(Request::OpenBytes { bytes: Arc::from(STARTUP), name: "Base.styk".into() });
        assert!(opened.is_ok());
        rig.until("the document opens", |core| core.documents.active().is_some_and(|d| d.view().is_ok()));
        rig.core.start_library(styk_core::library::lanes::Services { root: root(), files, images: Arc::new(RawImages), clock: Arc::new(|| 0.0), reveal: Arc::new(styk_services::shell::reveal::Recorded::default()) }).unwrap();
        // The Library is a background tab of the Properties group: it lists when it is shown, as Mod+3 shows it.
        rig.dispatch(Command::Run(CommandId::PanelToggleLibrary));
        assert!(rig.core.dock().solution().visible.contains(&styk_core::layout::PanelId::new("library")));
        rig.viewport(0.0);
        rig.until("the root is listed", |core| core.library().model().cards.len() == 4);
        // A card without a preview gets one drawn and written beside its asset, in the background (`CachePreview` on the store
        // lane). The tests compare the library's files before and after a step, so they start once those are written.
        let written = rig.files.clone();
        rig.until("the generated previews are written", |_| ["Pair.stkz.png", "Clip.stykmov.png"].iter().all(|name| written.files.get(&at(name)).is_some()));
        rig
    }
    fn dispatch(&mut self, command: Command) -> Vec<Effect> { self.core.dispatch(command) }
    fn library(&mut self, event: Event) -> Vec<Effect> { self.dispatch(Command::Library(event)) }
    fn viewport(&mut self, offset: f64) { self.library(Event::Viewport { left: 0.0, top: 100.0, width: 360.0, offset, height: 400.0 }); }
    /// The frame loop: documents answers, then a wake at the current time, until `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&Core) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            while let Some(effect) = self.core.poll_document() { self.core.document_effect(&effect); }
            self.core.dispatch(Command::Wake { now: self.now });
            if done(&self.core) { return; }
            assert!(Instant::now() < deadline, "{what}: not in 20 s");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn card(&self, name: &str) -> ItemId {
        self.core.library().model().cards.iter().find(|card| card.name == Label::plain(name)).unwrap_or_else(|| panic!("no card {name}")).id
    }
    fn records(&self) -> String { json::to_string(self.core.documents.active().unwrap().records().unwrap()) }
    fn status(&self) -> Option<String> {
        self.core.library().model().status.as_ref().map(|status| match &status.text { Label::Msg(msg) => msg.key.to_string(), Label::Plain(text) => text.to_string() })
    }
    fn undo_depth(&self) -> usize { self.core.documents.active().unwrap().view().unwrap().history.undo }
}

#[test]
fn the_root_lists_folders_first_kinds_from_the_store_and_hides_dotfiles_links_and_other_files() {
    let rig = Rig::new();
    let model = rig.core.library().model();
    let cards: Vec<_> = model.cards.iter().map(|card| (card.name.clone(), card.kind)).collect();
    assert_eq!(cards, [(Label::plain("Props"), Kind::Folder), (Label::plain("Clip"), Kind::Movieclip), (Label::plain("Hero"), Kind::Figure), (Label::plain("Pair"), Kind::Set)]);
    assert!(model.cards.iter().all(|card| card.name != Label::plain(".hidden") && card.name != Label::plain("notes") && card.name != Label::plain("Linked")));
    assert_eq!(model.crumbs.len(), 1);
    assert_eq!(model.tab_stop, Some(model.cards[0].id), "the first card is the grid's tab stop");
    assert_eq!(model.count.params.first().map(|(_, value)| value.clone()), Some(styk_core::i18n::Arg::Num(4.0)));
}

#[test]
fn thumbnails_load_from_their_sidecars_and_a_missing_one_is_drawn_and_kept_beside_its_asset() {
    let mut rig = Rig::new();
    rig.until("the posters land", |core| core.library().model().cards.iter().filter(|card| card.kind != Kind::Folder).all(|card| card.thumbnail != Thumbnail::Loading));
    rig.until("the drawn previews are kept", |_| true);
    let deadline = Instant::now() + Duration::from_secs(20);
    while rig.files.files.get(&at("Pair.stkz.png")).is_none() || rig.files.files.get(&at("Clip.stykmov.png")).is_none() { assert!(Instant::now() < deadline, "cache-back"); rig.until("tick", |_| true); }
    let hero = rig.card("Hero");
    let model = rig.core.library().model().clone();
    let card = |id: ItemId| model.cards.iter().find(|card| card.id == id).unwrap().thumbnail.clone();
    match card(hero) {
        Thumbnail::Ready { picture, matte } => {
            assert_eq!((picture.width, picture.height), (4, 4));
            assert_eq!(matte, styk_core::library::model::Matte::Dark, "white artwork on the dark matte");
        }
        other => panic!("Hero has a sidecar: {other:?}"),
    }
    assert!(matches!(card(rig.card("Pair")), Thumbnail::Ready { ref picture, .. } if picture.width == 320), "no sidecar: the engine drew its poster");
    assert_eq!(rig.files.files.get(&at("Hero.stkz.png")).map(|b| b.len()), Some(encode(4, 4, [255, 255, 255, 255]).len()), "an existing preview is kept as it was");
    rig.dispatch(Command::Run(CommandId::LibraryBackgroundLight));
    assert!(matches!(rig.core.library().model().cards.iter().find(|c| c.id == hero).unwrap().thumbnail, Thumbnail::Ready { matte: styk_core::library::model::Matte::Light, .. }), "the override wins over the poster's matte");
}

#[test]
fn identity_is_by_id_across_refreshes_and_a_stale_listing_answer_changes_nothing() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    // A refresh keeps the same identity and the selection.
    rig.dispatch(Command::Run(CommandId::LibraryRefresh));
    rig.until("refreshed", |core| core.library().model().cards.len() == 4);
    assert_eq!(rig.card("Hero"), hero);
    assert_eq!(rig.core.library().model().cards.iter().find(|card| card.selected).map(|card| card.id), Some(hero));
    // A, B, A: the lane holds the first listing of Props; the root, then Props again are asked meanwhile.
    rig.files.hold(true, false);
    rig.library(Event::OpenFolder(Arc::from("Props")));
    wait_held(&mut rig);
    rig.library(Event::OpenFolder(Arc::from("")));
    rig.library(Event::OpenFolder(Arc::from("Props")));
    // Props changes after the first listing read it: only the newest listing may show.
    rig.files.files.put(at("Props/Late.stkz"), Arc::from(FIGURE));
    rig.files.hold(false, false);
    rig.until("the newest listing lands", |core| core.library().model().crumbs.len() == 2 && core.library().model().cards.len() == 3);
    let names: Vec<_> = rig.core.library().model().cards.iter().map(|card| card.name.clone()).collect();
    assert_eq!(names, [Label::plain("Small"), Label::plain("Box"), Label::plain("Late")], "the late answer of the first Props listing was not adopted");
    // The selection was cleared when the folder changed; the old identity is not reused.
    assert!(rig.core.library().model().cards.iter().all(|card| !card.selected && card.id != hero));
}

#[test]
fn the_first_listing_of_the_same_folder_is_dropped_by_its_ticket_not_its_value() {
    let mut rig = Rig::new();
    rig.files.hold(true, false);
    rig.library(Event::OpenFolder(Arc::from("Props")));
    wait_held(&mut rig);
    rig.library(Event::OpenFolder(Arc::from("Props")));
    rig.files.files.put(at("Props/Late.stkz"), Arc::from(FIGURE));
    rig.files.hold(false, false);
    // Had the first answer been adopted by its folder's value, the grid would show Props without Late for a while.
    rig.until("Props", |core| core.library().model().crumbs.len() == 2);
    assert_eq!(rig.core.library().model().cards.len(), 3, "the first Props answer, without Late, never showed");
}

#[test]
fn an_insert_is_one_undo_entry_named_after_the_item_and_undoes_and_redoes_exactly() {
    let mut rig = Rig::new();
    let before = rig.records();
    let depth = rig.undo_depth();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryOpen));
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.inserting"));
    assert!(rig.core.library().model().busy);
    rig.until("inserted", |core| !core.library().model().busy);
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.addedToTheScene"));
    assert_eq!(rig.undo_depth(), depth + 1, "one undo entry");
    let after = rig.records();
    assert_ne!(before, after);
    let records = json::parse(after.as_bytes()).unwrap();
    let names: Vec<_> = records.get("figure_types").unwrap().elements().unwrap().iter().filter_map(|f| f.get("name").and_then(Value::as_str).map(str::to_string)).collect();
    assert!(names.iter().any(|name| name == "Hero"), "a single-figure asset takes the item's name: {names:?}");
    rig.dispatch(Command::Run(CommandId::Undo));
    rig.until("undone", |core| core.documents.active().unwrap().view().is_ok_and(|v| v.history.undo == depth));
    assert_eq!(rig.records(), before);
    rig.dispatch(Command::Run(CommandId::Redo));
    rig.until("redone", |core| core.documents.active().unwrap().view().is_ok_and(|v| v.history.undo == depth + 1));
    assert_eq!(rig.records(), after);
}

#[test]
fn an_insert_whose_document_changed_during_the_read_is_refused_and_changes_nothing() {
    let mut rig = Rig::new();
    rig.files.hold(false, true);
    let hero = rig.card("Hero");
    rig.library(Event::Activate(hero));
    wait_held(&mut rig);
    // The person edits while the asset is read: the insert must not land on a different document.
    let id = rig.core.documents.active().unwrap().id();
    rig.core.documents.call(id, "setFPS", &[Value::Num(30.0)], &Value::Null).unwrap().result.unwrap();
    let before = rig.records();
    let depth = rig.undo_depth();
    rig.files.hold(false, false);
    rig.until("refused", |core| !core.library().model().busy);
    assert_eq!(rig.status().as_deref(), Some("errors.userLibrary.theDocumentOrInsertionFrameChangedInsertThe"));
    assert!(rig.core.library().model().status.as_ref().unwrap().error);
    assert_eq!(rig.records(), before);
    assert_eq!(rig.undo_depth(), depth, "no history entry");
}

#[test]
fn no_import_runs_on_the_interface_thread() {
    let mut rig = Rig::new();
    let id = rig.core.documents.active().unwrap().id();
    let tree = json::parse(STARTUP).unwrap();
    assert!(matches!(rig.core.documents.call(id, "importFigure", &[tree, Value::Null], &Value::Null), Err(DocumentsError::AsyncRequired { .. })),
        "a synchronous importFigure is refused: it runs on the session worker");
    // A figure file opened over a document still imports, through the worker, as one entry.
    let depth = rig.undo_depth();
    assert!(rig.core.dispatch_document(Request::OpenBytes { bytes: Arc::from(FIGURE), name: "figure.stkz".into() }).is_ok());
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(effect) = rig.core.poll_document() {
            assert!(!matches!(effect, DocEffect::Started(_)), "one Started only: the worker phase is not an answer");
            if matches!(effect, DocEffect::Imported(_)) { break; }
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(rig.undo_depth(), depth + 1);
}

#[test]
fn a_drag_past_the_slop_onto_the_stage_inserts_and_swallows_its_click_and_a_cancelled_one_drops_nothing() {
    let mut rig = Rig::new();
    let (hero, clip) = (rig.card("Hero"), rig.card("Clip"));
    rig.library(Event::Select(clip));
    rig.library(Event::Press { item: hero, at: [10.0, 110.0] });
    rig.library(Event::Drag { at: [13.0, 112.0], over: Destination::Stage });
    assert!(rig.core.library().model().ghost.is_none(), "under 5 px it is a press, not a drag");
    rig.library(Event::Drag { at: [40.0, 160.0], over: Destination::Stage });
    let ghost = rig.core.library().model().ghost.clone().expect("a drag shows its ghost");
    assert_eq!(ghost.hint.key, "libraryDrag.addToScene");
    assert!(rig.core.library().model().stage_drop, "the stage is outlined");
    // A folder card it may move into says so.
    rig.library(Event::Drag { at: [40.0, 160.0], over: Destination::Folder(rig.card("Props")) });
    assert_eq!(rig.core.library().model().ghost.as_ref().unwrap().hint.key, "libraryDrag.moveToName");
    rig.library(Event::Drag { at: [40.0, 160.0], over: Destination::Stage });
    rig.library(Event::Release { at: [40.0, 160.0], over: Destination::Stage });
    // The click a drag ends with is swallowed: this Select changes nothing; the drag had selected its own card.
    rig.library(Event::Select(clip));
    assert_eq!(rig.core.library().model().cards.iter().find(|c| c.selected).map(|c| c.id), Some(hero), "the drag selected its card and its click was swallowed");
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.inserting"), "the drop inserts");
    rig.until("inserted", |core| !core.library().model().busy);
    // Only that one click: a later click selects.
    rig.library(Event::Select(clip));
    assert_eq!(rig.core.library().model().cards.iter().find(|c| c.selected).map(|c| c.id), Some(clip));
    // A cancelled drag drops nothing, even if a release follows, and swallows its click.
    let depth = rig.undo_depth();
    rig.library(Event::Press { item: hero, at: [10.0, 110.0] });
    rig.library(Event::Drag { at: [60.0, 160.0], over: Destination::Stage });
    rig.library(Event::CancelDrag);
    assert!(rig.core.library().model().ghost.is_none());
    rig.library(Event::Release { at: [60.0, 160.0], over: Destination::Stage });
    rig.library(Event::Select(clip));
    assert!(!rig.core.library().model().busy, "nothing was inserted");
    assert_eq!(rig.undo_depth(), depth);
    assert_eq!(rig.core.library().model().cards.iter().find(|c| c.selected).map(|c| c.id), Some(hero), "its click was swallowed too");
}

#[test]
fn a_rename_commit_after_its_cancel_is_nothing() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryRename));
    assert_eq!(rig.core.library().model().rename.as_ref().map(|r| r.text.as_str()), Some("Hero"));
    rig.library(Event::RenameCancel);
    assert!(rig.library(Event::RenameCommit).iter().all(|effect| !matches!(effect, Effect::NotAvailable(_))), "a blur after Escape commits nothing");
    assert!(rig.core.library().model().rename.is_none());
}

#[test]
fn keys_on_the_grid_resolve_in_the_library_scope_and_never_reach_global_hotkeys() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.core.focus_mut().register(ScopeId::ROOT, vec![FocusTarget::new(ids::GRID.0, FocusArea::Panels, TargetKind::Control), FocusTarget::new(ids::OPTIONS.0, FocusArea::Panels, TargetKind::Control)]);
    rig.core.focus_mut().reconcile(Some(ids::GRID));
    let depth = rig.undo_depth();
    // Enter is library-open there: the selected asset is inserted.
    rig.dispatch(Command::KeyPressed { chord: styk_core::text_entry::Chord::new("Enter", false, false, false), repeat: false, prevented: false });
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.inserting"));
    rig.until("inserted", |core| !core.library().model().busy);
    // Ctrl+Z is a global hotkey: inside the panel it does nothing.
    rig.dispatch(Command::KeyPressed { chord: styk_core::text_entry::Chord::new("KeyZ", true, false, false), repeat: false, prevented: false });
    rig.until("settled", |core| core.documents.active().unwrap().view().is_ok());
    assert_eq!(rig.undo_depth(), depth + 1, "the panel's keys never reach undo");
    // On another control of the panel Enter is not library-open.
    rig.core.focus_mut().reconcile(Some(ids::OPTIONS));
    rig.dispatch(Command::KeyPressed { chord: styk_core::text_entry::Chord::new("Enter", false, false, false), repeat: false, prevented: false });
    assert!(!rig.core.library().model().busy);
}

#[test]
fn a_hovered_movieclip_plays_after_its_delay_and_stops_on_scroll() {
    let mut rig = Rig::new();
    let clip = rig.card("Clip");
    rig.library(Event::Hover(Some(clip)));
    rig.until("still waiting", |_| true);
    assert!(rig.core.library().model().cards.iter().all(|card| card.playing.is_none()), "nothing before 180 ms");
    rig.now += styk_core::library::HOVER_DELAY_MS;
    rig.until("playing", |core| core.library().model().cards.iter().any(|card| card.playing.is_some()));
    let card = rig.core.library().model().cards.iter().find(|card| card.id == clip).unwrap().clone();
    assert_eq!(card.hint, Some(Label::key("libraryHoverPreview.playing")));
    let frame = card.playing.unwrap().frame;
    assert_eq!((frame.width, frame.height), (320, 320));
    rig.viewport(40.0);
    assert!(rig.core.library().model().cards.iter().all(|card| card.playing.is_none()), "a scroll stops it");
    assert_eq!(rig.core.library().model().cards.iter().find(|c| c.id == clip).unwrap().hint, Some(Label::key("userLibrary.hoverToPlay")));
}

#[test]
fn a_stage_drop_payload_is_validated() {
    let mut rig = Rig::new();
    rig.library(Event::StageDrop { payload: r#"{"version":1,"path":"../Hero.stkz","name":"Hero"}"#.into(), at: [0.0, 0.0] });
    assert_eq!(rig.status().as_deref(), Some("errors.libraryDrag.invalidLibraryAsset"));
    rig.library(Event::StageDrop { payload: r#"{"version":1,"path":"Props/Box.stkz","name":"Box"}"#.into(), at: [0.0, 0.0] });
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.inserting"));
    rig.until("inserted", |core| !core.library().model().busy);
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.addedToTheScene"));
}

#[test]
fn a_vanished_folder_falls_back_to_the_root() {
    let mut rig = Rig::new();
    rig.library(Event::OpenFolder(Arc::from("Gone")));
    rig.until("listed", |core| core.library().model().cards.len() == 4);
    assert_eq!(rig.core.library().model().crumbs.len(), 1);
}

// ---- Writes -----------------------------------------------------------------------------------------------------------

use styk_core::library::model::Dialog as DialogModel;
use styk_services::files::fake::Op;
use styk_services::files::FileError;

impl Rig {
    fn snapshot(&self) -> Vec<(PathBuf, Option<Arc<[u8]>>)> { self.files.files.snapshot(&root()) }
    fn dialog(&self) -> Option<DialogModel> { self.core.library().model().dialog.clone() }
    fn dialog_error(&self) -> Option<Label> {
        match self.dialog()? { DialogModel::NewFolder { error, .. } | DialogModel::Move { error, .. } | DialogModel::Remove { error, .. } => error }
    }
    fn selected_name(&self) -> Option<Label> { self.core.library().model().cards.iter().find(|card| card.selected).map(|card| card.name.clone()) }
}
fn key(label: &Option<Label>) -> String { match label { Some(Label::Msg(msg)) => msg.key.to_string(), Some(Label::Plain(text)) => text.to_string(), None => String::new() } }
/// Drives the frame loop until a lane waits at a closed gate (a job queued behind another is submitted by a refresh).
fn wait_held(rig: &mut Rig) {
    let files = rig.files.clone();
    rig.until("the lane reaches the gate", move |_| files.held() > 0);
}

#[test]
fn new_folder_creates_selects_and_a_taken_name_is_refused_in_the_dialog_with_nothing_written() {
    let mut rig = Rig::new();
    rig.dispatch(Command::Run(CommandId::LibraryNewFolder));
    let Some(DialogModel::NewFolder { name, .. }) = rig.dialog() else { panic!("the dialog opens: {:?}", rig.dialog()) };
    assert_eq!(name, "New folder");
    assert_eq!(rig.core.focus().focused(), Some(ids::DIALOG_NAME), "its name field has focus");
    rig.library(Event::DialogInput("Props".into()));
    let before = rig.snapshot();
    rig.library(Event::DialogSubmit);
    rig.until("refused", |core| matches!(&core.library().model().dialog, Some(DialogModel::NewFolder { error: Some(_), busy: false, .. })));
    assert_eq!(key(&rig.dialog_error()), "desktop.libraryStore.errors.anItemWithThisNameAlreadyExists");
    assert_eq!(rig.snapshot(), before, "nothing written");
    rig.library(Event::DialogInput("Rigs".into()));
    rig.library(Event::DialogSubmit);
    rig.until("created", |core| core.library().model().dialog.is_none() && core.library().model().cards.len() == 5);
    assert_eq!(rig.selected_name(), Some(Label::plain("Rigs")), "the new folder is selected");
    assert!(rig.snapshot().iter().any(|(path, bytes)| path == &root().join("Rigs") && bytes.is_none()));
}

#[test]
fn rename_moves_the_asset_with_its_sidecars_and_a_sidecar_failure_rolls_everything_back() {
    let mut rig = Rig::new();
    // A failure on the .json after the asset moved: the asset comes back; the files are as they were.
    let pair = rig.card("Pair");
    rig.library(Event::Select(pair));
    rig.dispatch(Command::Run(CommandId::LibraryRename));
    rig.library(Event::RenameInput("Duo".into()));
    rig.files.files.fail_at(Op::Move, root().join("Pair.stkz.json"), FileError::ReadOnly);
    let before = rig.snapshot();
    rig.library(Event::RenameCommit);
    rig.until("refused", |core| core.library().model().status.as_ref().is_some_and(|status| status.error));
    assert_eq!(rig.snapshot(), before, "the asset moved back: nothing changed");
    assert!(rig.core.library().model().rename.is_some(), "the input stays open to try again");
    // An invalid name never reaches the store.
    rig.library(Event::RenameInput("bad:name".into()));
    rig.library(Event::RenameCommit);
    assert_eq!(rig.status().as_deref(), Some("desktop.libraryStore.errors.useANameOf1120CharactersWithoutReservedFilenameCharacters"));
    // A rename that succeeds: the asset and its preview.
    let hero = rig.card("Hero");
    rig.library(Event::RenameCancel);
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryRename));
    rig.library(Event::RenameInput("Champion".into()));
    rig.library(Event::RenameCommit);
    rig.until("renamed", |core| core.library().model().rename.is_none() && core.library().model().cards.iter().any(|card| card.name == Label::plain("Champion")));
    assert!(rig.files.files.get(&at("Champion.stkz")).is_some() && rig.files.files.get(&at("Champion.stkz.png")).is_some());
    assert!(rig.files.files.get(&at("Hero.stkz")).is_none() && rig.files.files.get(&at("Hero.stkz.png")).is_none());
    assert_eq!(rig.selected_name(), Some(Label::plain("Champion")), "the renamed card stays selected");
}

#[test]
fn move_browses_folders_moves_the_pair_and_a_failure_leaves_the_files_and_shows_in_the_dialog() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryMove));
    rig.until("the dialog opens on its listing", |core| matches!(core.library().model().dialog, Some(DialogModel::Move { .. })));
    let Some(DialogModel::Move { rows, .. }) = rig.dialog() else { unreachable!() };
    assert_eq!(rows.iter().map(|row| row.label.clone()).collect::<Vec<_>>(), [Label::plain("Props")]);
    assert_eq!(rig.core.focus().focused(), Some(ids::move_row(0)), "its first row has focus");
    rig.library(Event::DialogBrowse(Arc::from("Props")));
    rig.until("browsed", |core| matches!(&core.library().model().dialog, Some(DialogModel::Move { rows, .. }) if rows.len() == 2 && rows[0].parent));
    // The preview fails to move: the asset is moved back.
    rig.files.files.fail_at(Op::Move, root().join("Hero.stkz.png"), FileError::Io("held by another program".into()));
    let before = rig.snapshot();
    rig.library(Event::DialogSubmit);
    rig.until("refused", |core| matches!(&core.library().model().dialog, Some(DialogModel::Move { error: Some(_), busy: false, .. })));
    assert_eq!(rig.snapshot(), before, "nothing changed");
    rig.library(Event::DialogSubmit);
    rig.until("moved", |core| core.library().model().dialog.is_none() && core.library().model().cards.len() == 3);
    assert!(rig.files.files.get(&at("Props/Hero.stkz")).is_some() && rig.files.files.get(&at("Props/Hero.stkz.png")).is_some());
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.movedTo2"));
}

#[test]
fn remove_sends_the_asset_and_its_preview_to_the_bin_and_a_refused_bin_changes_nothing() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryRemove));
    assert!(matches!(rig.dialog(), Some(DialogModel::Remove { .. })));
    assert_eq!(rig.core.focus().focused(), Some(ids::DIALOG_CANCEL), "Cancel is focused first");
    rig.files.files.fail_at(Op::Recycle, root().join("Hero.stkz"), FileError::Io("no Recycle Bin".into()));
    let before = rig.snapshot();
    rig.library(Event::DialogSubmit);
    rig.until("refused", |core| matches!(&core.library().model().dialog, Some(DialogModel::Remove { error: Some(_), busy: false, .. })));
    assert_eq!(rig.snapshot(), before, "never deleted, nothing moved");
    assert!(rig.files.files.recycled().is_empty());
    rig.library(Event::DialogSubmit);
    rig.until("removed", |core| core.library().model().dialog.is_none() && core.library().model().cards.len() == 3);
    assert_eq!(rig.files.files.recycled(), [root().join("Hero.stkz"), root().join("Hero.stkz.png")]);
    assert_eq!(rig.status().as_deref(), Some("userLibrary.movedToRecycleBin"));
}

#[test]
fn add_selection_saves_the_selected_figure_with_its_preview_and_selects_the_new_card() {
    let mut rig = Rig::new();
    let id = rig.core.documents.active().unwrap().id();
    rig.core.documents.call(id, "select", &[Value::Num(1.0), Value::Num(-1.0)], &Value::Null).unwrap().result.unwrap();
    rig.until("the selection shows", |core| core.library().model().add.enabled);
    let depth = rig.undo_depth();
    rig.dispatch(Command::Run(CommandId::AddToLibrary));
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.savingArtworkAndPreview"));
    rig.until("saved", |core| !core.library().model().busy && core.library().model().cards.len() == 5);
    assert_eq!(rig.status().as_deref(), Some("userLibrary.notice.savedTo"));
    let Some(Label::Plain(name)) = rig.selected_name() else { panic!("the new card is selected") };
    for suffix in ["stkz", "stkz.png", "stkz.json"] { assert!(rig.files.files.get(&at(&format!("{name}.{suffix}"))).is_some(), "{name}.{suffix}"); }
    assert_eq!(rig.undo_depth(), depth, "saving to the library makes no history entry");
}

#[test]
fn add_selection_after_an_edit_since_the_click_fails_and_writes_no_asset() {
    let mut rig = Rig::new();
    let id = rig.core.documents.active().unwrap().id();
    rig.core.documents.call(id, "select", &[Value::Num(1.0), Value::Num(-1.0)], &Value::Null).unwrap().result.unwrap();
    rig.until("the selection shows", |core| core.library().model().add.enabled);
    let assets = |rig: &Rig| rig.snapshot().into_iter().filter(|(path, _)| path.extension().is_some_and(|e| e == "stkz" || e == "stykmov")).count();
    let before = assets(&rig);
    rig.dispatch(Command::Run(CommandId::AddToLibrary));
    rig.core.documents.call(id, "setFPS", &[Value::Num(30.0)], &Value::Null).unwrap().result.unwrap();
    rig.until("failed", |core| !core.library().model().busy);
    assert_eq!(rig.status().as_deref(), Some("errors.userLibrary.theSelectionChangedBeforeSavingToTheLibrary"));
    assert_eq!(assets(&rig), before, "no asset written");
}

#[test]
fn an_ordinary_quit_waits_for_the_write_in_flight_then_admits_nothing_new() {
    let mut rig = Rig::new();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryRename));
    rig.library(Event::RenameInput("Kept".into()));
    rig.files.hold_writes(true);
    rig.library(Event::RenameCommit);
    wait_held(&mut rig);
    // Documents grant exit: the Library holds QuitReady while its rename runs.
    let effects = rig.core.document_effect(&DocEffect::QuitReady);
    assert!(!effects.contains(&Effect::QuitReady), "QuitReady waits for the library write");
    rig.dispatch(Command::Run(CommandId::LibraryNewFolder));
    assert!(rig.dialog().is_none(), "the fence admits nothing new");
    rig.files.hold_writes(false);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut ready = false;
    while !ready {
        assert!(Instant::now() < deadline, "QuitReady after the receipt of the write");
        ready = rig.dispatch(Command::Wake { now: rig.now }).contains(&Effect::QuitReady);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(rig.files.files.get(&at("Kept.stkz")).is_some(), "the write in flight finished");
}

#[test]
fn session_end_cancels_the_write_in_flight_without_waiting_and_leaves_the_files() {
    let mut rig = Rig::new();
    let before = rig.snapshot();
    let hero = rig.card("Hero");
    rig.library(Event::Select(hero));
    rig.dispatch(Command::Run(CommandId::LibraryRename));
    rig.library(Event::RenameInput("Gone".into()));
    rig.files.hold_writes(true);
    rig.library(Event::RenameCommit);
    wait_held(&mut rig);
    let _ = rig.core.request_session_end(Duration::from_millis(1), Duration::from_secs(5));
    let effects = rig.core.document_effect(&DocEffect::QuitReady);
    assert!(effects.contains(&Effect::QuitReady), "session end never waits for the library");
    rig.files.hold_writes(false);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.snapshot(), before, "the cancelled move never ran");
}

#[test]
fn every_card_has_its_own_focus_id_and_the_ring_turns_only_while_a_card_on_screen_loads() {
    let mut rig = Rig::new();
    let model = rig.core.library().model().clone();
    let focus: std::collections::BTreeSet<_> = model.cards.iter().map(|card| card.focus).collect();
    assert_eq!(focus.len(), model.cards.len(), "unique per card");
    assert!(model.cards.iter().all(|card| card.focus == ids::card(card.id) && ids::owns(card.focus)));
    // A preview drawn from its asset waits on the read: the ring turns while that card is on screen.
    rig.until("the first posters land", |core| core.library().model().cards.iter().all(|card| card.thumbnail != Thumbnail::Loading));
    rig.files.hold(false, true);
    rig.files.files.put(at("Fresh.stkz"), Arc::from(FIGURE));
    rig.dispatch(Command::Run(CommandId::LibraryRefresh));
    rig.until("a card is loading", |core| core.library().model().cards.iter().any(|card| card.thumbnail == Thumbnail::Loading));
    rig.until("the ring turns", |core| core.overlays().animating(styk_core::library::LOADING_RING));
    rig.files.hold(false, false);
    rig.until("the posters land", |core| core.library().model().cards.iter().all(|card| card.thumbnail != Thumbnail::Loading));
    rig.until("the ring stops", |core| !core.overlays().animating(styk_core::library::LOADING_RING));
}

#[test]
fn stale_frames_models_and_listings_are_freed_on_a_lane_never_on_the_interface_thread() {
    let mut rig = Rig::new();
    let clip = rig.card("Clip");
    // A gate holds the store lane on a listing: what is retired meanwhile goes to a lane that is free, or waits.
    rig.files.hold(true, false);
    rig.dispatch(Command::Run(CommandId::LibraryRefresh));
    wait_held(&mut rig);
    WATCH_DROPS.with(|watch| watch.set(true));
    LARGEST_DROP.with(|largest| largest.set(0));
    rig.library(Event::Hover(Some(clip)));
    rig.now += styk_core::library::HOVER_DELAY_MS;
    // Several frames: each new one replaces the last (a 320 x 320 picture).
    for _ in 0..4 {
        let before = rig.core.library().model().cards.iter().find(|card| card.id == clip).and_then(|card| card.playing.as_ref().map(|playing| playing.frame.id));
        rig.until("a new frame", move |core| core.library().model().cards.iter().find(|card| card.id == clip).and_then(|card| card.playing.as_ref().map(|playing| playing.frame.id)).is_some_and(|id| Some(id) != before));
        rig.now += 50;
    }
    rig.viewport(40.0);
    rig.until("stopped", |core| core.library().model().cards.iter().all(|card| card.playing.is_none()));
    rig.until("settled", |_| true);
    WATCH_DROPS.with(|watch| watch.set(false));
    let largest = LARGEST_DROP.with(|largest| largest.get());
    assert!(largest < 320 * 320 * 4, "a frame was freed on the interface thread ({largest} bytes)");
    rig.files.hold(false, false);
}
