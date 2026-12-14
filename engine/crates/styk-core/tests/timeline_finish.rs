//! The timeline's second wave: the frame clipboard, easing, an exposure's end, a layer's copy, the edge scroll of a drag,
//! the sound under the sheet, and no word of Preparing or of a busy document under any rapid input, a save running too.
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
    /// The files the documents host reads and writes through (Import audio reads a recording from them).
    files: Arc<styk_services::files::fake::MemoryFiles>,
}
#[test]
fn advanced_add_after_undo_uses_the_restored_cursor_not_a_stale_held_pose() {
    let mut rig = Rig::open(include_bytes!("../../../tests/edit/motion-path.document.json"));
    rig.core.dispatch(Command::Run(Id::TimelineAdvanced));
    rig.settle();
    let initial = rig.core.timeline().model().total;
    assert_eq!(initial, 21);
    for _ in 0..2 {
        rig.core.dispatch(Command::Run(Id::AddFrame));
        rig.settle();
        let model = rig.core.timeline().model();
        assert_eq!(model.total, initial + 1, "the current key must be duplicated");
        assert_eq!(model.tick, 1.);
        assert_eq!(model.selected.first(), Some(1));
        rig.core.dispatch(Command::Run(Id::Undo));
        rig.settle();
        let model = rig.core.timeline().model();
        assert_eq!(model.total, initial);
        assert_eq!(model.tick, 0.);
        assert_ne!(model.selected.first(), Some(1), "the edit cursor cannot point at a held pose after undo");
    }
    rig.core.dispatch(Command::Run(Id::Redo));
    rig.settle();
    assert_eq!(rig.core.timeline().model().tick, 1.);
    assert_eq!(rig.core.timeline().model().total, initial + 1);
}

impl Rig {
    fn new() -> Self {
        Self::open(include_bytes!("../../../tests/edit/property-sheet.document.json"))
    }
    fn open(bytes: &[u8]) -> Self {
        let mut core = Core::default();
        let files = Arc::new(styk_services::files::fake::MemoryFiles::default());
        let (send, wake) = mpsc::channel();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = send.send(());
        });
        core.documents
            .attach_host(styk_core::documents::HostOptions {
                engine: styk_core::engine::Engine::new(|| 0., styk_core::engine::Budgets::for_device(None)),
                spawner: Arc::new(Threads),
                files: files.clone(),
                startup: styk_doc::json::parse(include_bytes!("../../../tests/edit/startup.document.json")).unwrap(),
                clock: Arc::new(|| 0.),
                notify: notify.clone(),
            })
            .unwrap();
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
        let mut rig = Self { core, wake, files };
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

fn notices(effects: &[Effect]) -> Vec<String> {
    effects.iter().filter_map(|e| if let Effect::Notice(n) = e { Some(n.message.key.to_string()) } else { None }).collect()
}
fn select(rig: &mut Rig, row: usize, tick: u32) {
    let point = rig.cell(row, tick);
    rig.action(Id::TimelineSelectCell, Payload::Cell { point, modifiers: Modifiers::default() });
}
/// A mono 16-bit recording at 48 kHz: a click (a short burst) at the start of every second.
fn click_track(seconds: u32) -> Vec<u8> {
    let rate = 48_000u32;
    let frames = rate * seconds;
    let mut data = Vec::with_capacity(frames as usize * 2);
    for frame in 0..frames {
        let at = frame % rate;
        let sample: i16 = if at < 480 { if (at / 12) % 2 == 0 { 12_000 } else { -12_000 } } else { 0 };
        data.extend_from_slice(&sample.to_le_bytes());
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[test]
fn frames_are_copied_cut_and_pasted_through_the_shared_clipboard() {
    let mut rig = Rig::new();
    select(&mut rig, 3, 0);
    assert!(!rig.core.timeline().model().can_paste);
    assert!(rig.core.timeline().model().can_copy);
    assert!(notices(&rig.edit(Edit::Copy)).is_empty());
    assert!(rig.core.timeline().model().can_paste, "the copied frames can be pasted");
    let total = rig.core.timeline().model().total;
    select(&mut rig, 3, total + 3);
    let effects = rig.edit(Edit::Paste);
    assert!(notices(&effects).is_empty(), "{effects:?}");
    assert!(rig.keys("layer-1").contains(&(total + 3)), "{:?}", rig.keys("layer-1"));
    assert_eq!(testing::undo_depth(&rig.core), 1, "Copy is no edit, Paste is one");
    let grown = rig.core.timeline().model().total;
    assert!(grown > total);
    // Cut takes the frames out, and they can go back.
    select(&mut rig, 3, total + 3);
    rig.edit(Edit::Cut);
    assert!(rig.core.timeline().model().total < grown || !rig.keys("layer-1").contains(&(total + 3)));
    assert!(rig.core.timeline().model().can_paste);
}

#[test]
fn easing_changes_the_chosen_keys_in_one_step_and_reads_back() {
    use styk_core::timeline::easing::{Easing, Mode};
    let mut rig = Rig::new();
    select(&mut rig, 3, 0);
    let easing = Easing::mode(Mode::EaseIn);
    assert!(notices(&rig.edit(Edit::Easing(easing))).is_empty());
    assert_eq!(rig.core.timeline().model().easing, Some(easing));
    let first = rig.core.timeline().model().layers.iter().find(|row| row.id == "layer-1").unwrap().exposures[0].easing;
    assert_eq!(first.mode, Mode::EaseIn);
    let bezier = Easing { mode: Mode::Bezier, bezier: [0.1, 0.2, 0.3, 0.9] };
    rig.edit(Edit::Easing(bezier));
    assert_eq!(rig.core.timeline().model().easing, Some(bezier), "the Bezier's points are kept");
    assert_eq!(testing::undo_depth(&rig.core), 2);
}

#[test]
fn an_exposure_is_resized_by_its_end_and_a_layer_is_duplicated_with_its_frames() {
    let mut rig = Rig::new();
    select(&mut rig, 3, 0);
    let grip = rig.core.timeline().model().grip.clone().expect("the chosen exposure has an end to drag");
    assert_eq!(grip.layer, "layer-1");
    let frames = grip.end - grip.tick + 3;
    rig.edit(Edit::Resize { id: grip.layer.clone(), tick: grip.tick, frames });
    let grip2 = rig.core.timeline().model().grip.clone().unwrap();
    assert_eq!(grip2.end - grip2.tick, frames);
    let keys = rig.keys("layer-1");
    rig.edit(Edit::DuplicateLayer { id: "layer-1".into() });
    let ids = rig.ids();
    assert_eq!(ids.len(), 5, "{ids:?}");
    let copy = ids.iter().find(|id| !["camera", "scene", "layer-1", "layer-2"].contains(&id.as_str())).unwrap().clone();
    let name = rig.core.timeline().model().layers.iter().find(|row| row.id == copy).unwrap().name.clone();
    assert!(matches!(&name, styk_core::i18n::Label::Plain(text) if text.ends_with(" copy")), "{name:?}");
    assert_eq!(rig.keys(&copy), keys, "the copy holds the same keys");
    let at = |rig: &Rig, id: &str| rig.ids().iter().position(|other| other == id).unwrap();
    assert_eq!(at(&rig, &copy) + 1, at(&rig, "layer-1"), "the copy is just above its layer");
    assert_eq!(testing::undo_depth(&rig.core), 2, "the copy is one history entry");
}

#[test]
fn a_drag_at_the_sheets_edge_scrolls_it_and_grows_the_range() {
    let mut rig = Rig::new();
    rig.core.dispatch(Command::Timeline(Event::Viewport { width: 500., height: 240. }));
    rig.core.dispatch(Command::Timeline(Event::Zoom { tick_width: 36., anchor: None }));
    rig.settle();
    select(&mut rig, 3, 0);
    let y = rig.cell(3, 0)[1];
    rig.core.dispatch(Command::Timeline(Event::EdgeDrag { point: Some([495., y]), origin: 300., extend: true, now: 1000 }));
    assert!(rig.core.timeline().deadline().is_some(), "the edge asks for a turn");
    for step in 1..=20 {
        rig.core.dispatch(Command::Timeline(Event::Wake { now: 1000 + step * 16 }));
    }
    let model = rig.core.timeline().model();
    assert!(model.geometry.scroll_x > 0., "the sheet scrolled");
    assert!(model.selected.last().unwrap_or(0) > 6, "the range followed the pointer: {:?}", model.selected);
    rig.core.dispatch(Command::Timeline(Event::EdgeDrag { point: None, origin: 0., extend: true, now: 2000 }));
    assert!(rig.core.timeline().deadline().is_none());
}

#[test]
fn sound_is_imported_shown_with_its_waveform_and_changed_by_the_session() {
    use styk_core::timeline::audio::Edit as A;
    let mut rig = Rig::new();
    // The recording is read through the documents' files, as a picked file would be.
    let path = styk_services::files::FileTarget::new(std::path::Path::new("/recordings").join("clicks.wav"));
    rig.files.put(path.clone(), Arc::from(click_track(3)));
    let effects = rig.edit(Edit::Audio(A::Import { path: Some(path), track: None, start: Some(0.5) }));
    assert!(notices(&effects).is_empty(), "{effects:?}");
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while rig.core.timeline().model().audio.tracks.is_empty() {
        assert!(std::time::Instant::now() < until, "the recording was not added");
        let _ = rig.wake.recv_timeout(Duration::from_millis(50));
        let effects = rig.core.dispatch(Command::Wake { now: 100 });
        assert!(notices(&effects).is_empty(), "{effects:?}");
        rig.settle();
    }
    let lane = rig.core.timeline().model().audio.clone();
    assert!(lane.open, "the lane opens on its new sound");
    assert_eq!(lane.tracks.len(), 1);
    let clip = lane.tracks[0].clips[0].clone();
    assert_eq!(clip.name, "clicks.wav");
    assert!((clip.start - 0.5).abs() < 1e-9 && (clip.duration - 3.).abs() < 1e-3, "{clip:?}");
    assert!(rig.core.timeline().model().audible);
    // The waveform's bars are made on their worker; the clicks are loud, the gaps silent.
    while rig.core.timeline().model().audio.tracks[0].clips[0].bars.is_none() {
        assert!(std::time::Instant::now() < until, "no waveform");
        let _ = rig.wake.recv_timeout(Duration::from_millis(50));
        rig.core.dispatch(Command::Wake { now: 100 });
        rig.core.refresh();
    }
    let bars = rig.core.timeline().model().audio.tracks[0].clips[0].bars.clone().unwrap();
    assert!(bars.peaks.iter().any(|p| *p > 0.2) && bars.peaks.iter().any(|p| *p == 0.), "{:?}", &bars.peaks[..8.min(bars.peaks.len())]);
    let track = lane.tracks[0].id.clone();
    rig.edit(Edit::Audio(A::Track { id: track.clone(), name: None, gain: Some(0.5), mute: Some(true), solo: None }));
    let row = rig.core.timeline().model().audio.tracks[0].clone();
    assert!(row.mute && (row.gain - 0.5).abs() < 1e-9);
    assert!(!rig.core.timeline().model().audible, "a muted track is silent");
    rig.edit(Edit::Audio(A::Track { id: track.clone(), name: None, gain: None, mute: Some(false), solo: None }));
    rig.edit(Edit::Audio(A::Move { id: clip.id.clone(), start: 1.25, track: None }));
    rig.edit(Edit::Audio(A::Gain { id: clip.id.clone(), gain: 2. }));
    let moved = rig.core.timeline().model().audio.tracks[0].clips[0].clone();
    assert!((moved.start - 1.25).abs() < 1e-9 && (moved.gain - 2.).abs() < 1e-9, "{moved:?}");
    rig.edit(Edit::Audio(A::Duplicate { id: clip.id.clone() }));
    assert_eq!(rig.core.timeline().model().audio.tracks[0].clips.len(), 2);
    let copy = rig.core.timeline().model().audio.clip.clone().unwrap();
    rig.edit(Edit::Audio(A::Delete { id: copy }));
    assert_eq!(rig.core.timeline().model().audio.tracks[0].clips.len(), 1);
    rig.edit(Edit::Audio(A::AddTrack));
    assert_eq!(rig.core.timeline().model().audio.tracks.len(), 2);
    rig.edit(Edit::Audio(A::DeleteTrack { id: track }));
    assert_eq!(rig.core.timeline().model().audio.tracks.len(), 1);
}

enum Step {
    Timeline(Event),
    Run(Id),
}

fn fire(rig: &mut Rig, all: &mut Vec<Effect>, round: u32) {
    use styk_core::timeline::easing::{Easing, Mode};
    let point = rig.cell(2 + (round as usize % 2), round % 7);
    let now = 100 + u64::from(round);
    let steps = [
        Step::Timeline(Event::Action { id: Id::TimelineSelectCell, payload: Payload::Cell { point, modifiers: Modifiers::default() }, now }),
        Step::Timeline(Event::Edit(Edit::Copy)),
        Step::Timeline(Event::Action { id: Id::Play, payload: Payload::None, now }),
        Step::Timeline(Event::Action { id: Id::TimelineScrub, payload: Payload::Scrub { phase: Phase::Begin, x: 300. }, now }),
        Step::Timeline(Event::Action { id: Id::TimelineScrub, payload: Payload::Scrub { phase: Phase::Move, x: 340. }, now }),
        Step::Timeline(Event::Edit(Edit::Paste)),
        Step::Timeline(Event::Action { id: Id::TimelineScrub, payload: Payload::Scrub { phase: Phase::End, x: 360. }, now }),
        Step::Timeline(Event::Edit(Edit::Easing(Easing::mode(if round % 2 == 0 { Mode::EaseOut } else { Mode::Linear })))),
        Step::Run(Id::AddFrame),
        Step::Timeline(Event::Action { id: Id::NextFrame, payload: Payload::GlobalNavigation, now }),
        // A press past every row and frame lands on nothing, silently.
        Step::Timeline(Event::Action { id: Id::TimelineSelectCell, payload: Payload::Cell { point: [5000., 5000.], modifiers: Modifiers::default() }, now }),
        Step::Run(Id::Undo),
        Step::Timeline(Event::Edit(Edit::Resize { id: "layer-1".into(), tick: 0, frames: 2 + round % 3 })),
        Step::Timeline(Event::Action { id: Id::Cancel, payload: Payload::None, now }),
        Step::Run(Id::Redo),
        Step::Timeline(Event::Edit(Edit::DuplicateCard { index: 0 })),
    ];
    for step in steps {
        all.extend(match step {
            Step::Timeline(event) => rig.core.dispatch(Command::Timeline(event)),
            Step::Run(id) => rig.core.dispatch(Command::Run(id)),
        });
    }
}

#[test]
fn no_rapid_input_says_preparing_or_busy_even_while_a_save_runs() {
    use styk_core::documents::{Effect as Doc, Request};
    let mut rig = Rig::new();
    let id = rig.core.documents.active().unwrap().id();
    let mut all = Vec::new();
    for round in 0..6 {
        fire(&mut rig, &mut all, round);
    }
    // A save on its way: the same inputs again while it runs.
    let asked = std::time::Instant::now() + Duration::from_secs(20);
    let mut effect = loop {
        assert!(std::time::Instant::now() < asked, "the save was never taken");
        match rig.core.dispatch_document(Request::Save { document: id, save_as: true }) {
            Ok(effect) => break effect,
            Err(_) => {
                while rig.core.poll_document().is_some() {}
                all.extend(rig.core.dispatch(Command::Wake { now: 200 }));
                let _ = rig.wake.recv_timeout(Duration::from_millis(20));
            }
        }
    };
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !matches!(effect, Doc::SaveDialog { .. }) {
        assert!(std::time::Instant::now() < until, "{effect:?}");
        let _ = rig.wake.recv_timeout(Duration::from_millis(20));
        all.extend(rig.core.dispatch(Command::Wake { now: 200 }));
        effect = rig.core.poll_document().unwrap_or(Doc::None);
    }
    let Doc::SaveDialog { prompt, .. } = effect else { unreachable!() };
    assert!(rig.core.dispatch_document(Request::SaveTarget { prompt, target: Some(styk_services::files::FileTarget::new("rapid.styk")) }).is_ok());
    let mut during = 0;
    for round in 6..30 {
        if rig.core.documents.operations_pending() {
            during += 1;
        }
        fire(&mut rig, &mut all, round);
    }
    // And while an export runs (the timeline hears of it as today's raster export does).
    all.extend(rig.core.dispatch(Command::Timeline(Event::RasterExport(true))));
    for round in 30..40 {
        fire(&mut rig, &mut all, round);
    }
    all.extend(rig.core.dispatch(Command::Timeline(Event::RasterExport(false))));
    rig.settle();
    assert!(during > 0, "inputs arrived while the save ran");
    let said = notices(&all);
    let busy = ["app.preparing", "errors.editorSessions.finishTheCurrentOperationFirst"];
    assert!(said.iter().all(|key| !busy.contains(&key.as_str())), "{said:?}");
}
