//! The timeline of the native interface: what its rows say, Find layers and folds, the zoom, and the edits the sheet
//! and the cards make, each one session command that waits its turn while the document is busy instead of being refused.
use std::sync::{Arc, mpsc};
use std::time::Duration;
use styk_core::{
    app::Core,
    commands::{Command, CommandId as Id, Effect},
    testing,
    timeline::{Edit, Event, Modifiers, Payload, Phase, RowKind},
};
struct Threads;
impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.into()).spawn(job).map(|_| ()).map_err(|e| styk_services::SpawnError(e.to_string()))
    }
}
struct Rig {
    core: Core,
    wake: mpsc::Receiver<()>,
}
impl Rig {
    fn new() -> Self {
        let mut core = Core::default();
        let (send, wake) = mpsc::channel();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = send.send(());
        });
        core.documents
            .attach_host(styk_core::documents::HostOptions {
                engine: styk_core::engine::Engine::new(|| 0., styk_core::engine::Budgets::for_device(None)),
                spawner: Arc::new(Threads),
                files: Arc::new(styk_services::files::fake::MemoryFiles::default()),
                startup: styk_doc::json::parse(include_bytes!("../../../tests/edit/startup.document.json")).unwrap(),
                clock: Arc::new(|| 0.),
                notify: notify.clone(),
            })
            .unwrap();
        let bytes: &[u8] = include_bytes!("../../../tests/edit/property-sheet.document.json");
        assert!(matches!(
            core.dispatch_document(styk_core::documents::Request::OpenBytes { bytes: Arc::from(bytes), name: "Timeline.styk".into() }),
            Ok(styk_core::documents::Effect::Started(_))
        ));
        while core.documents.active().is_none() {
            if core.poll_document().is_none() {
                wake.recv_timeout(Duration::from_secs(30)).unwrap();
            }
        }
        core.start_timeline(&Threads, notify).unwrap();
        let mut rig = Self { core, wake };
        rig.settle();
        rig
    }
    /// Until the document and the timeline have nothing on their way.
    fn settle(&mut self) {
        let until = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            assert!(std::time::Instant::now() < until, "timeline did not settle");
            while self.core.poll_document().is_some() {}
            self.core.dispatch(Command::Wake { now: 100 });
            self.core.refresh();
            let revision = self.core.documents.active().map(|d| d.revision());
            let model = self.core.timeline().model();
            if !model.pending && model.identity.map(|i| i.revision) == revision {
                return;
            }
            let _ = self.wake.recv_timeout(Duration::from_millis(200));
        }
    }
    fn action(&mut self, id: Id, payload: Payload) -> Vec<Effect> {
        let effects = self.core.dispatch(Command::Timeline(Event::Action { id, payload, now: 100 }));
        self.settle();
        effects
    }
    fn edit(&mut self, edit: Edit) -> Vec<Effect> {
        let effects = self.core.dispatch(Command::Timeline(Event::Edit(edit)));
        self.settle();
        effects
    }
    fn ids(&self) -> Vec<String> {
        self.core.timeline().model().layers.iter().map(|row| row.id.clone()).collect()
    }
    fn keys(&self, id: &str) -> Vec<u32> {
        self.core.timeline().model().layers.iter().find(|row| row.id == id).map(|row| row.exposures.iter().map(|e| e.tick).collect()).unwrap_or_default()
    }
    /// A cell of the sheet in the geometry's points: `row` counts Camera and Scene, `tick` from 0.
    fn cell(&self, row: usize, tick: u32) -> [f64; 2] {
        let g = &self.core.timeline().model().geometry;
        let rows = self.core.timeline().model().row_count;
        [g.label_width + f64::from(tick) * g.tick_width + g.tick_width / 2. - g.scroll_x, g.row_y(row, rows) + g.row_size(row) / 2.]
    }
}
fn warnings(effects: &[Effect]) -> usize {
    effects.iter().filter(|e| matches!(e, Effect::Notice(_))).count()
}

#[test]
fn rows_say_what_they_are_and_change_their_version_when_their_keys_do() {
    let mut rig = Rig::new();
    let model = rig.core.timeline().model();
    assert_eq!(rig.ids(), ["camera", "scene", "layer-2", "layer-1"]);
    assert_eq!(model.layers.iter().map(|row| row.kind).collect::<Vec<_>>(), [RowKind::Camera, RowKind::Scene, RowKind::Layer, RowKind::Layer]);
    // A held pose is not a tween; the last key holds to the end.
    let first = &model.layers[3].exposures;
    assert!(!first[0].tween && !first.last().unwrap().tween);
    let before = model.layers[3].version;
    let point = rig.cell(3, 3);
    rig.action(Id::TimelineSelectCell, Payload::Cell { point, modifiers: Modifiers::default() });
    rig.core.dispatch(Command::Run(Id::AddFrame));
    rig.settle();
    assert!(rig.keys("layer-1").contains(&3), "{:?}", rig.keys("layer-1"));
    assert_ne!(rig.core.timeline().model().layers[3].version, before);
    assert_eq!(testing::undo_depth(&rig.core), 1);
}

#[test]
fn an_edit_made_while_the_document_hears_of_a_selection_waits_its_turn() {
    let mut rig = Rig::new();
    let point = rig.cell(2, 4);
    // The selection's call is on its way to the document's worker; Add frame arrives in the same turn.
    let mut effects = rig.core.dispatch(Command::Timeline(Event::Action { id: Id::TimelineSelectCell, payload: Payload::Cell { point, modifiers: Modifiers::default() }, now: 100 }));
    effects.extend(rig.core.dispatch(Command::Run(Id::AddFrame)));
    assert_eq!(warnings(&effects), 0, "{effects:?}");
    rig.settle();
    assert!(rig.keys("layer-2").contains(&4), "{:?}", rig.keys("layer-2"));
}

#[test]
fn find_layers_and_the_zoom_change_only_what_is_shown() {
    let mut rig = Rig::new();
    rig.edit(Edit::Filter("SEC".into()));
    assert_eq!(rig.ids(), ["camera", "scene", "layer-2"]);
    assert_eq!(rig.core.timeline().model().row_count, 3);
    rig.edit(Edit::Filter(String::new()));
    assert_eq!(rig.ids().len(), 4);
    rig.core.dispatch(Command::Timeline(Event::Zoom { tick_width: 400., anchor: None }));
    assert_eq!(rig.core.timeline().model().geometry.tick_width, 36.);
    rig.core.dispatch(Command::Timeline(Event::Zoom { tick_width: 0.1, anchor: Some(10.) }));
    assert_eq!(rig.core.timeline().model().geometry.tick_width, 1.);
    rig.core.dispatch(Command::Timeline(Event::Viewport { width: 920., height: 240. }));
    rig.core.dispatch(Command::Timeline(Event::Fit));
    let g = &rig.core.timeline().model().geometry;
    let total = f64::from(rig.core.timeline().model().total);
    assert!((g.tick_width - (920. - 220. - 24.) / total).abs() < 1e-9 || g.tick_width == 36., "{}", g.tick_width);
    assert_eq!(testing::undo_depth(&rig.core), 0, "nothing of this is an edit");
}

#[test]
fn layers_are_made_renamed_hidden_locked_moved_and_deleted_by_the_session() {
    let mut rig = Rig::new();
    rig.edit(Edit::NewLayer { drawing: false });
    let made = rig.core.timeline().model().renaming.clone().expect("the new layer opens its name");
    assert_eq!(rig.ids()[2], made, "the new layer is the frontmost row");
    rig.edit(Edit::RenameLayer { id: made.clone(), name: "  Arms ".into() });
    let name = rig.core.timeline().model().layers[2].name.clone();
    assert_eq!(name, styk_core::i18n::Label::plain("Arms"));
    assert!(rig.core.timeline().model().renaming.is_none());
    rig.edit(Edit::Visible { id: "layer-1".into(), visible: false });
    rig.edit(Edit::Locked { id: "layer-1".into(), locked: true });
    let row = rig.core.timeline().model().layers.iter().find(|row| row.id == "layer-1").unwrap().clone();
    assert!(row.hidden && row.locked);
    rig.edit(Edit::Step { id: "layer-1".into(), by: -1 });
    assert_eq!(rig.ids(), ["camera", "scene", made.as_str(), "layer-1", "layer-2"]);
    rig.edit(Edit::Reorder { id: "layer-1".into(), to: 2 });
    assert_eq!(rig.ids(), ["camera", "scene", "layer-1", made.as_str(), "layer-2"]);
    rig.edit(Edit::Color { id: "layer-2".into(), color: Some(3) });
    assert_eq!(rig.core.timeline().model().layers.iter().find(|row| row.id == "layer-2").unwrap().color, Some(3));
    rig.edit(Edit::DeleteLayer { id: made.clone() });
    assert_eq!(rig.ids(), ["camera", "scene", "layer-1", "layer-2"]);
    assert_eq!(testing::undo_depth(&rig.core), 8);
}

#[test]
fn simple_cards_hold_longer_and_are_removed() {
    let mut rig = Rig::new();
    rig.core.dispatch(Command::Timeline(Event::Viewport { width: 500., height: 200. }));
    let last = f64::from(rig.core.timeline().model().total - 1);
    rig.action(Id::TimelineSeek, Payload::Number(last));
    rig.core.dispatch(Command::Run(Id::TimelineSimple));
    rig.settle();
    // The card on show is known wherever the strip is, and the strip brings it into view.
    let model = rig.core.timeline().model();
    let current = model.current_card.clone().expect("the card on show");
    assert!(f64::from(current.tick) <= last && last < f64::from(current.end), "{current:?}");
    assert!(model.cards.iter().any(|card| card.index == current.index), "the card on show is among the cards in view");
    let cards = rig.core.timeline().model().card_count;
    assert!(cards >= 2, "{cards}");
    let total = rig.core.timeline().model().total;
    let first = rig.core.timeline().model().cards[0].clone();
    rig.edit(Edit::Hold { index: 0, frames: first.end - first.tick + 2 });
    assert_eq!(rig.core.timeline().model().total, total + 2);
    rig.edit(Edit::DeleteCard { index: 0 });
    assert_eq!(rig.core.timeline().model().card_count, cards - 1);
}

#[test]
fn play_pause_scrub_step_and_mode_switches_in_quick_succession_never_say_preparing() {
    let mut rig = Rig::new();
    let mut effects = Vec::new();
    let act = |rig: &mut Rig, effects: &mut Vec<Effect>, id: Id, payload: Payload| effects.extend(rig.core.dispatch(Command::Timeline(Event::Action { id, payload, now: 100 })));
    let point = rig.cell(3, 2);
    // Nothing settles between these: each arrives while the one before is still on its way to the document.
    for round in 0..3 {
        act(&mut rig, &mut effects, Id::Play, Payload::None);
        act(&mut rig, &mut effects, Id::Play, Payload::None);
        act(&mut rig, &mut effects, Id::TimelineScrub, Payload::Scrub { phase: Phase::Begin, x: 260. });
        act(&mut rig, &mut effects, Id::TimelineScrub, Payload::Scrub { phase: Phase::Move, x: 300. });
        act(&mut rig, &mut effects, Id::TimelineScrub, Payload::Scrub { phase: Phase::End, x: 320. });
        act(&mut rig, &mut effects, Id::NextFrame, Payload::GlobalNavigation);
        act(&mut rig, &mut effects, Id::PreviousFrame, Payload::GlobalNavigation);
        act(&mut rig, &mut effects, Id::TimelineSelectCell, Payload::Cell { point, modifiers: Modifiers::default() });
        act(&mut rig, &mut effects, Id::Cancel, Payload::None);
        act(&mut rig, &mut effects, if round % 2 == 0 { Id::TimelineSimple } else { Id::TimelineAdvanced }, Payload::None);
        act(&mut rig, &mut effects, Id::NextFrame, Payload::GlobalNavigation);
        while rig.core.poll_document().is_some() {}
        effects.extend(rig.core.dispatch(Command::Wake { now: 100 }));
    }
    rig.settle();
    let notices: Vec<_> = effects.iter().filter_map(|e| if let Effect::Notice(n) = e { Some(n.message.clone()) } else { None }).collect();
    assert!(notices.iter().all(|m| *m != styk_core::i18n::Msg::new("app.preparing")), "{notices:?}");
    assert!(notices.is_empty(), "nothing the timeline does is refused: {notices:?}");
}
