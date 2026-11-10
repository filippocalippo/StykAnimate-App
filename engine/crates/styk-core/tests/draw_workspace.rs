//! The Draw workspace's stroke path on a real document: a mouse stroke on a document without a drawing layer creates one
//! and its cel, shows its ink in the turn of each sample, becomes one history entry whose cel the document publishes, and
//! undo and redo bring the cel's pixels back exactly. A second stroke on the same cel changes only what it touched.

use std::sync::Arc;
use std::time::{Duration, Instant};
use styk_core::answers;
use styk_core::drawing::live::Retire;
use styk_core::drawing::{Draw, Stage, cel};
use styk_core::{app::Core, testing};
use styk_doc::Value;
use styk_services::input::{InputEvent, PenButtons, PenSample, Phase, Tool};

struct Threads;
impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.into()).spawn(job).map(|_| ()).map_err(|e| styk_services::SpawnError(e.to_string()))
    }
}

fn core() -> Core {
    testing::core_with_document(include_bytes!("../../../tests/edit/property-sheet.document.json"), "Draw.styk", Arc::new(Threads)).expect("the document opens")
}

fn stage(core: &Core) -> Stage {
    let view = core.documents.active().unwrap().view().unwrap();
    let tick = view.tick;
    Stage {
        viewport: styk_core::stage::Viewport { origin: [0.0, 0.0], size: [960.0, 540.0], dpr: 1.0, ..Default::default() },
        view: styk_core::stage::View::default(),
        canvas: [960, 540],
        space_held: false,
        playing: false,
        tick,
        layer: None,
        fallback: None,
    }
}

fn sample(time_ms: u64, phase: Phase, x: f64, y: f64) -> InputEvent {
    let mut s = PenSample::at(time_ms * 1_000_000, 1, Tool::Mouse, x, y);
    s.phase = phase;
    s.buttons = if phase == Phase::Up { PenButtons::NONE } else { PenButtons::TIP };
    s.pressure = if phase == Phase::Up { 0.0 } else { 1.0 };
    InputEvent::Sample(s)
}

fn stroke(from: (f64, f64), to: (f64, f64), start_ms: u64) -> Vec<InputEvent> {
    let mut events = vec![sample(start_ms, Phase::Down, from.0, from.1)];
    for step in 1..=20 {
        let t = f64::from(step) / 20.0;
        events.push(sample(start_ms + u64::from(step as u32) * 4, Phase::Move, from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
    }
    events.push(sample(start_ms + 100, Phase::Up, to.0, to.1));
    events
}

/// Polls the stroke path until `done`, at most ten seconds.
fn settle(draw: &mut Draw, core: &mut Core, session: &mut answers::Session, done: impl Fn(&Draw, &Core) -> bool) {
    let started = Instant::now();
    while !done(draw, core) {
        assert!(started.elapsed() < Duration::from_secs(10), "the stroke path did not settle");
        let outcome = draw.poll(&mut core.documents, session, None);
        assert!(outcome.notices.is_empty(), "no refusal: {:?}", outcome.notices);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn cel_tiles(core: &Core) -> Option<(String, Arc<[u8]>)> {
    let records = core.documents.active()?.records().ok()?;
    let figures = records.get("figure_types")?.elements()?;
    figures.into_iter().find_map(|figure| {
        let id = figure.path(&["_styk", "drawing", "celId"])?.as_str()?.to_string();
        let blob = figure.get("image_assets")?.item(0)?.get("styk_tiles").and_then(Value::payload_bytes)?;
        Some((id, blob))
    })
}

fn active_layer(core: &Core) -> String {
    core.documents.active().and_then(|d| d.records().ok().and_then(|r| r.path(&["_styk", "layers", "activeId"]).and_then(Value::as_str).map(str::to_string))).unwrap_or_default()
}

fn cel_exists(core: &Core, id: &str) -> bool {
    core.documents.active().and_then(|d| d.records().ok().and_then(|r| cel::figure_of(r, id))).is_some()
}

#[test]
fn a_stroke_creates_its_layer_and_cel_and_undo_and_redo_restore_its_pixels() {
    let mut core = core();
    let mut draw = Draw::default();
    let (wake, _woken) = std::sync::mpsc::channel::<()>();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(move || { let _ = wake.send(()); }));
    let mut session = answers::Session::default();
    let depth = testing::undo_depth(&core);
    assert!(cel_tiles(&core).is_none(), "the document has no drawing yet");

    // The press: there is no drawing layer, so one is made and named.
    let events = stroke((100.0, 100.0), (400.0, 220.0), 1000);
    let outcome = draw.feed(&events[..3], &stage(&core), &mut core.documents, &mut session);
    assert!(outcome.notices.iter().any(|m| m.key == "drawingController.createdLayer"), "{:?}", outcome.notices);
    // The ink of the samples is there in this same turn, before the worker answered anything.
    let ink = draw.ink().expect("ink").strokes.first().expect("a stroke of ink").clone();
    assert_eq!(ink.retire, Retire::Drawing);
    assert_eq!(ink.paths[0].len(), 3, "one point per sample, the press included");
    assert!((ink.paths[0][0].radius - 4.0).abs() < 1e-9, "the Ink preset's 8 px at full pressure");
    let layer = stage(&core);
    let active = active_layer(&core);
    let mut later = layer;
    later.layer = Some((active.to_string(), true));
    draw.feed(&events[3..], &later, &mut core.documents, &mut session);
    assert!(draw.busy(), "the stroke is on its way into the document");

    // The worker's tiles come back, the session records one entry and the cel is published with them.
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(testing::undo_depth(&core), depth + 2, "the new layer, then the stroke with its cel");
    let (cel, first) = cel_tiles(&core).expect("the cel holds the stroke's tiles");
    assert!(first.len() > 100);
    assert!(matches!(draw.ink().unwrap().strokes[0].retire, Retire::Shown(_)), "the ink stays until the picture holds the stroke");
    let poll = draw.poll(&mut core.documents, &mut session, Some(u64::MAX));
    assert!(poll.notices.is_empty());
    assert!(draw.ink().unwrap().strokes.is_empty(), "a picture of the stroke's revision retires its ink");

    // A second stroke on the same cel.
    let mut on_layer = stage(&core);
    on_layer.layer = Some((active.to_string(), true));
    draw.feed(&stroke((120.0, 300.0), (500.0, 320.0), 3000), &on_layer, &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    let (same, second) = cel_tiles(&core).expect("the cel");
    assert_eq!(same, cel, "the same cel");
    assert_ne!(second, first, "the second stroke changed the cel");
    assert_eq!(testing::undo_depth(&core), depth + 3);

    // Undo the second stroke: the cel is the first stroke's again, byte for byte.
    draw.replay(&mut core.documents, false);
    core.documents.undo(core.documents.active().unwrap().id()).expect("undo");
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(cel_tiles(&core).map(|(_, blob)| blob), Some(first.clone()), "undo restores the first stroke's tiles");

    // Redo: the second stroke's tiles again.
    draw.replay(&mut core.documents, true);
    core.documents.redo(core.documents.active().unwrap().id()).expect("redo");
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(cel_tiles(&core).map(|(_, blob)| blob), Some(second.clone()));

    // Undo both strokes: the cel the first one created is gone with it.
    for _ in 0..2 {
        draw.replay(&mut core.documents, false);
        core.documents.undo(core.documents.active().unwrap().id()).expect("undo");
        settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    }
    assert!(!cel_exists(&core, &cel), "undoing the first stroke removes the cel it created");
    assert!(draw.stats().commits == 2 && draw.stats().inked >= 40);
}

#[test]
fn escape_discards_the_stroke_and_leaves_the_document_alone() {
    let mut core = core();
    let mut draw = Draw::default();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(|| {}));
    let mut session = answers::Session::default();
    let events = stroke((100.0, 100.0), (400.0, 220.0), 1000);
    draw.feed(&events[..10], &stage(&core), &mut core.documents, &mut session);
    let depth = testing::undo_depth(&core);
    assert!(draw.drawing());
    assert!(draw.discard());
    assert!(draw.ink().unwrap().strokes.is_empty(), "its ink goes at once");
    let active = active_layer(&core);
    let mut later = stage(&core);
    later.layer = Some((active.to_string(), true));
    draw.feed(&events[10..], &later, &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(testing::undo_depth(&core), depth, "nothing was recorded");
    assert!(cel_tiles(&core).is_none());
}

#[test]
fn a_shape_and_a_fill_are_one_entry_each_and_change_the_cel() {
    use styk_core::drawing::studio::{Event, ShapeKind, Tool as DrawTool};
    let mut core = core();
    let mut draw = Draw::default();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(|| {}));
    let mut session = answers::Session::default();
    // A rectangle dragged out: its ink follows the drag before anything is committed.
    draw.studio_mut().handle(Event::Shape(ShapeKind::Rectangle), 0);
    draw.feed(&[sample(1000, Phase::Down, 200.0, 150.0)], &stage(&core), &mut core.documents, &mut session);
    let active = active_layer(&core);
    let mut on_layer = stage(&core);
    on_layer.layer = Some((active.to_string(), true));
    draw.feed(&[sample(1010, Phase::Move, 400.0, 300.0)], &on_layer, &mut core.documents, &mut session);
    let points = draw.ink().unwrap().strokes[0].paths[0].len();
    assert!(points > 300, "the preview is the rectangle's outline: {points}");
    let depth = testing::undo_depth(&core);
    draw.feed(&[sample(1020, Phase::Up, 400.0, 300.0)], &on_layer, &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(testing::undo_depth(&core), depth + 1, "the shape is one entry");
    let (_, outlined) = cel_tiles(&core).expect("the shape's cel");

    // A fill inside it.
    draw.studio_mut().handle(Event::Tool(DrawTool::Fill), 0);
    draw.feed(&[sample(2000, Phase::Down, 300.0, 220.0), sample(2001, Phase::Up, 300.0, 220.0)], &on_layer, &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(testing::undo_depth(&core), depth + 2, "the fill is one entry");
    let (_, filled) = cel_tiles(&core).expect("the cel");
    assert_ne!(filled, outlined, "the fill changed the cel");
    assert!(filled.len() > outlined.len(), "the inside is painted now");
}
