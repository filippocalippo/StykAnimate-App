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

/// A stroke on a version 1 drawing (today's dense PNG cel, as older projects hold it) migrates it to a version 2 cel in
/// the stroke's one history entry, and the old picture is under the new stroke, pixel for pixel; undo gives the old cel back.
#[test]
fn a_stroke_on_a_version_1_drawing_keeps_its_pixels_under_the_new_stroke() {
    let mut core = core();
    let mut draw = Draw::default();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(|| {}));
    let mut session = answers::Session::default();
    // A cel made by a short first stroke, then made the version 1 cel an older project holds: a 96×64 PNG whose pixel (0, 0)
    // is the drawing's pixel (64, 32).
    draw.feed(&stroke((100.0, 100.0), (104.0, 102.0), 1000), &stage(&core), &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    let layer = active_layer(&core);
    let (old, _) = cel_tiles(&core).expect("a cel");
    let id = core.documents.active().unwrap().id();
    let records = core.documents.active().unwrap().records().unwrap().clone();
    let mut v1 = cel::figure_of(&records, &old).unwrap();
    let ppu = v1.path(&["_styk", "drawing", "pixelsPerUnit"]).and_then(Value::as_f64).unwrap();
    let (width, height, crop) = (96usize, 64usize, (64i64, 32i64));
    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            if (x * 7 + y * 11) % 13 < 3 { pixels[(y * width + x) * 4..][..4].copy_from_slice(&[x as u8, y as u8, (x + y) as u8, 255]); }
        }
    }
    let mut url = b"data:image/png;base64,".to_vec();
    styk_doc::json::base64_into(&styk_drawing::png::encode_rgba_png(&pixels, width, height), &mut url);
    let figure = v1.make_obj().unwrap();
    let drawing = format!(r#"{{"version":1,"celId":"{old}","width":200,"height":120,"pixelsPerUnit":{ppu},"origin":{{"x":0,"y":0}},"crop":{{"x":{},"y":{},"width":{width},"height":{height}}},"revision":0,"empty":false}}"#, crop.0, crop.1);
    figure.get_mut("_styk").unwrap().make_obj().unwrap().set("drawing", styk_doc::json::parse(drawing.as_bytes()).unwrap());
    let asset = figure.get_mut("image_assets").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
    asset.remove("styk_tiles");
    asset.remove("drawing_anchor");
    asset.set("data_url", Value::str(std::str::from_utf8(&url).unwrap()));
    for (key, size) in [("width", width), ("height", height), ("display_width", width), ("display_height", height)] { asset.set(key, Value::Num(size as f64)); }
    answers::call(&mut core.documents, id, "@publishCel", &[Value::str(&old), v1], &mut session).unwrap();
    let depth = testing::undo_depth(&core);

    // A new Draw (the worker that held the first stroke's cel is gone, as after reopening the project), and a stroke far
    // from the old picture.
    let mut draw = Draw::default();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(|| {}));
    let mut on_layer = stage(&core);
    on_layer.layer = Some((layer.clone(), true));
    draw.feed(&stroke((700.0, 400.0), (800.0, 420.0), 3000), &on_layer, &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    assert_eq!(testing::undo_depth(&core), depth + 1, "the migration and the stroke are one entry");
    let records = core.documents.active().unwrap().records().unwrap().clone();
    let shown = core.documents.active().unwrap().read("drawingTarget", &Value::array(vec![Value::str(&layer), Value::Num(0.0)])).unwrap().unwrap().unwrap();
    let migrated = shown.get("celId").and_then(Value::as_str).expect("the exposure shows a cel").to_string();
    assert_ne!(migrated, old, "a new cel");
    let figure = cel::figure_of(&records, &migrated).unwrap();
    assert_eq!(figure.path(&["_styk", "drawing", "version"]).and_then(Value::as_f64), Some(2.0));
    let blob = figure.get("image_assets").and_then(|a| a.item(0)).and_then(|a| a.get("styk_tiles").and_then(Value::payload_bytes)).expect("its tiles");
    let mut store = styk_drawing::tiles::TileStore::new();
    for tile in styk_drawing::codec::decode_tile_blob(&blob, None, 1e12).unwrap() { store.set(i64::from(tile.tx), i64::from(tile.ty), Some(&tile.pixels[..])).unwrap(); }
    assert_eq!(store.read_rect(crop.0, crop.1, width as i64, height as i64), pixels, "the old picture, pixel for pixel, where it was");
    let bounds = store.bounds().unwrap();
    assert!(bounds.x + bounds.width > 600 && bounds.y + bounds.height > 380, "and the new stroke: {bounds:?}");

    // Undo: the exposure shows the version 1 cel again, as it was.
    draw.replay(&mut core.documents, false);
    core.documents.undo(id).expect("undo");
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    let shown = core.documents.active().unwrap().read("drawingTarget", &Value::array(vec![Value::str(&layer), Value::Num(0.0)])).unwrap().unwrap().unwrap();
    assert_eq!(shown.get("celId").and_then(Value::as_str), Some(old.as_str()));
    let records = core.documents.active().unwrap().records().unwrap().clone();
    assert_eq!(cel::figure_of(&records, &old).unwrap().path(&["_styk", "drawing", "version"]).and_then(Value::as_f64), Some(1.0));
}

/// A document with a drawing layer exported to a Pivot file and opened again shows the drawing: Pivot cannot carry tile
/// blobs, so the cel is written as a picture of its artwork (`styk_edit::export::drawings`, today's `src/drawing-flatten.mjs`).
#[test]
fn a_drawing_exported_to_a_pivot_file_and_opened_again_shows_the_drawing() {
    use styk_core::export::jobs::{Job, Kind, Outcome, Place};
    use styk_services::files::{FileTarget, fake::MemoryFiles};
    let mut core = core();
    let mut draw = Draw::default();
    draw.start(Arc::new(Threads), Arc::new(styk_services::SystemClock::new()), Arc::new(|| {}));
    let mut session = answers::Session::default();
    draw.feed(&stroke((100.0, 100.0), (400.0, 220.0), 1000), &stage(&core), &mut core.documents, &mut session);
    settle(&mut draw, &mut core, &mut session, |draw, _| !draw.busy());
    let (_, blob) = cel_tiles(&core).expect("the cel holds the stroke");
    let mut store = styk_drawing::tiles::TileStore::new();
    for tile in styk_drawing::codec::decode_tile_blob(&blob, None, 1e12).unwrap() { store.set(i64::from(tile.tx), i64::from(tile.ty), Some(&tile.pixels[..])).unwrap(); }
    let bounds = store.bounds().unwrap();
    let artwork = store.read_rect(bounds.x, bounds.y, bounds.width, bounds.height);

    let records = core.documents.active().unwrap().records().unwrap().clone();
    let files = Arc::new(MemoryFiles::default());
    let target = FileTarget::new("Drawn.piv");
    let job = Job::start(Kind::Pivot, records, "Drawn".into(), target.clone(), Place { spawner: Arc::new(Threads), files: files.clone(), stage: None }, Arc::new(|| {})).unwrap();
    let started = Instant::now();
    let outcome = loop {
        if let Some(outcome) = job.outcome() { break outcome; }
        assert!(started.elapsed() < Duration::from_secs(60), "the export ends");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    let bytes = files.get(&target).expect("the file is written");

    let engine = styk_core::engine::Engine::new(|| 0.0, styk_engine::Budgets::for_device(None));
    let reopened = styk_core::documents::PreparedDocument::open_bytes(&engine, bytes, "Drawn.piv", &|| false).expect("the Pivot file opens");
    let mut documents = styk_core::documents::Documents::new();
    documents.open(reopened).map_err(|(error, _)| error).unwrap();
    let records = documents.active().unwrap().records().unwrap().clone();
    let figures = records.get("figure_types").and_then(Value::elements).unwrap();
    let picture = figures.iter().find_map(|figure| {
        let asset = figure.get("image_assets")?.item(0)?;
        let png = styk_drawing::png::decode_png(&asset.get("data_url")?.payload_bytes()?, None).ok()?;
        (png.width as i64 == bounds.width && png.height as i64 == bounds.height).then(|| (figure.get("figure_type_id").and_then(Value::as_f64), png.pixels))
    });
    let (figure, pixels) = picture.expect("a picture of the cel's size");
    assert_eq!(pixels, artwork, "the drawing's pixels, exactly");
    let shown = documents.active().unwrap().frame_records().unwrap();
    assert!(shown.get("objects").and_then(Value::elements).unwrap().iter().any(|object| object.get("figure_type_id").and_then(Value::as_f64) == figure), "the frame shows it");
}
