//! The colour picker (`styk_core::color_picker`): today's colour arithmetic and palette rules, the popover's preview
//! and commit, and its route through the core on a real document (one history entry per commit, undo, Escape,
//! recent colours, the project palette).
//!
//! The expected values of the conversions and of the palette store were computed by today's own code: the verbatim
//! `hsv`/`rgb` of `src/color-picker.mjs` and `src/color-palette.mjs` with a stand-in `localStorage`, run on these
//! inputs with Node 24.
use std::sync::Arc;

use styk_core::app::Core;
use styk_core::color_picker::model::{self, Body, Placement};
use styk_core::color_picker::palette::{Store, View};
use styk_core::color_picker::{color, Arrow, Context, Drag, Event, PaletteEvent, Picker, ProjectEdit, Request};
use styk_core::commands::{Command, CommandId};
use styk_core::i18n::{self, Msg, Presentation};
use styk_core::inspector::model::ColorTarget;
use styk_core::inspector::paint::{PaintSpec, PaintType, Stop};
use styk_core::inspector::{self, PaintEvent};
use styk_core::testing;
use styk_doc::{json, Value};

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");

struct Threads;

impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ()).map_err(|error| styk_services::SpawnError(error.to_string()))
    }
}

// ---- Today's arithmetic ----

#[test]
fn hsv_and_rgb_equal_todays() {
    let hsv: [([f64; 3], (f64, f64, f64)); 9] = [
        ([0.0, 0.0, 0.0], (0.0, 0.0, 0.0)),
        ([255.0, 255.0, 255.0], (0.0, 0.0, 1.0)),
        ([255.0, 0.0, 0.0], (0.0, 1.0, 1.0)),
        ([12.0, 200.0, 77.0], (140.74468085106383, 0.9400000000000001, 0.7843137254901961)),
        ([128.0, 64.0, 255.0], (260.10471204188485, 0.7490196078431373, 1.0)),
        ([200.0, 200.0, 10.0], (60.0, 0.9500000000000001, 0.7843137254901961)),
        ([1.0, 2.0, 3.0], (210.0, 0.6666666666666666, 0.011764705882352941)),
        ([254.6, 0.4, 127.5], (330.0, 0.9984289080911233, 0.9984313725490196)),
        ([90.0, 90.0, 91.0], (240.0, 0.01098901098901095, 0.3568627450980392)),
    ];
    for (input, expected) in hsv {
        assert_eq!(color::hsv(input), expected, "hsv({input:?})");
    }
    let rgb: [([f64; 3], [f64; 3]); 8] = [
        ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ([0.0, 1.0, 1.0], [255.0, 0.0, 0.0]),
        ([359.0, 0.5, 0.5], [128.0, 64.0, 65.0]),
        ([360.0, 1.0, 1.0], [255.0, 0.0, 0.0]),
        ([120.0, 0.25, 0.75], [143.0, 191.0, 143.0]),
        ([200.0, 0.333, 0.9], [153.0, 204.0, 230.0]),
        ([45.5, 0.71, 0.13], [33.0, 27.0, 10.0]),
        ([300.0, 1.0, 0.002], [1.0, 0.0, 1.0]),
    ];
    for ([h, s, v], expected) in rgb {
        assert_eq!(color::rgb(h, s, v), expected, "rgb({h}, {s}, {v})");
    }
}

#[test]
fn the_fields_read_as_todays_inputs() {
    // `Math.round` rounds a half toward positive infinity.
    assert_eq!((color::round(2.5), color::round(-2.5), color::round(0.49999999999999994)), (3.0, -2.0, 0.0));
    // A number input's value is a number or empty, and `Number("")` is 0.
    assert_eq!(color::field_number("42.5"), 42.5);
    assert_eq!(color::field_number(""), 0.0);
    assert_eq!(color::field_number("abc"), 0.0);
    assert_eq!(color::field_number("-1e2"), -100.0);
    // Four or eight digits typed carry alpha; one `#` is removed first.
    assert!(color::typed_alpha("#abcd") && color::typed_alpha("abcdef80") && !color::typed_alpha("#abcdef"));
    assert_eq!(color::hex_field([254.6, 0.4, 10.0]), "FF000A");
    assert!(color::clamp(f64::NAN).is_nan());
}

// ---- The palette store ----

fn saved_store() -> Store {
    let saved = json::parse(
        br##"{"recent":["#ABCDEF","bad","#abcdef","#112233"],"view":"mine","mine":"nope",
        "palettes":[{"id":"p1","name":"  Skin   tones ","colors":["#FF0000","#ff0000","#00ff00"]},{"id":"p1","name":"dup"},{"id":"","name":"x"},{"id":"p2","name":"Two","colors":[]}]}"##,
    )
    .unwrap();
    Store::from_value(&saved, None)
}

fn colors(list: &[Arc<str>]) -> Vec<&str> {
    list.iter().map(|color| &**color).collect()
}

#[test]
fn the_store_loads_and_changes_as_todays() {
    let mut store = saved_store();
    assert_eq!(colors(store.recent()), ["#abcdef", "#112233"]);
    let palettes: Vec<(&str, &str, Vec<&str>)> = store.palettes().iter().map(|p| (&*p.id, &*p.name, colors(&p.colors))).collect();
    assert_eq!(palettes, [("p1", "Skin tones", vec!["#ff0000", "#00ff00"]), ("p2", "Two", vec![])]);
    assert_eq!(store.current().map(|p| &*p.id), Some("p1"), "an unknown chosen palette falls back to the first");
    assert_eq!((store.view(&[]), store.view(&["#010101".into()])), (View::Mine, View::Mine));
    for color in ["#000001", "#000002", "#abcdef", "#000003"] {
        store.remember(color);
    }
    assert_eq!(colors(store.recent()), ["#000003", "#abcdef", "#000002", "#000001", "#112233"]);
    assert_eq!((store.suggest_name("Two"), store.suggest_name("My palette")), ("Two 2".to_owned(), "My palette".to_owned()));
    store.move_personal("p1", "#00ff00", 0.0).unwrap();
    assert_eq!(colors(&store.palettes()[0].colors), ["#00ff00", "#ff0000"]);
    store.delete("p1").unwrap();
    assert_eq!((store.current().map(|p| &*p.id), store.view(&[]), store.save_target(&[])), (Some("p2"), View::Mine, Some(styk_core::color_picker::palette::Target::Mine)));
    store.delete("p2").unwrap();
    let shown = store.shown(&[]);
    assert_eq!((shown.view, shown.target, shown.limit), (View::Recent, Some(styk_core::color_picker::palette::Target::Project), 64));
    assert_eq!(colors(&shown.colors), ["#000003", "#abcdef", "#000002", "#000001", "#112233"]);
    assert_eq!(store.save_target(&["#010101".into()]), Some(styk_core::color_picker::palette::Target::Project));
    store.set_view(View::Recent).unwrap();
    assert_eq!(store.save_target(&[]), None, "a chosen Recent view saves nowhere");
    // Today's saved shape, key for key.
    let expected = json::parse(br##"{"recent":["#000003","#abcdef","#000002","#000001","#112233"],"view":"recent","mine":null,"palettes":[]}"##).unwrap();
    assert_eq!(json::to_string(&store.to_value()), json::to_string(&expected));
}

#[test]
fn personal_palettes_refuse_as_today() {
    let mut store = Store::default();
    assert_eq!(store.create("a".into(), "   ", &[]).unwrap_err().key, "errors.colorPalette.nameThePalette");
    for n in 0..32 {
        store.create(format!("id{n}").into(), "P", &[]).unwrap();
    }
    assert_eq!(store.create("x".into(), "P", &[]).unwrap_err().key, "errors.colorPalette.youCanKeepUpToPalettesDeleteOne");
    assert_eq!(store.rename("missing", "Q").unwrap_err().key, "errors.colorPalette.thatPaletteNoLongerExists");
    assert_eq!(store.add_personal("id0", "red").unwrap_err().key, "errors.colorPalette.useAValidHexColor");
    let fresh = store.fresh_id(1_700_000_000_000, 7);
    assert!(fresh.starts_with("palette-") && !store.palettes().iter().any(|p| p.id == fresh));
    let legacy = json::parse(br##"{"recent":["#0000ff"]}"##).unwrap();
    assert_eq!(colors(Store::from_value(&Value::Null, Some(&legacy)).recent()), ["#0000ff"], "Draw's old recent colours migrate once");
}

#[test]
fn a_late_load_takes_the_stored_palettes_and_replays_earlier_changes_by_event() {
    let mut store = Store::default();
    store.begin_load();
    assert!(store.loading());
    // Before the load: a colour remembered, a palette made under an id the stored ones already use, then edited.
    store.remember("#00ff00");
    store.create("p2".into(), "Fresh", &["#ffffff".into()]).unwrap();
    store.add_personal("p2", "#000000").unwrap();
    store.rename("p2", "Fresher").unwrap();
    // A refused call is not recorded, so it cannot succeed later.
    assert!(store.rename("p1", "Taken over").is_err());
    let version = store.version();
    assert!(store.adopt(saved_store()), "the replay changed the loaded palettes");
    assert!(!store.loading());
    assert!(store.version() > version, "the picker's model key moves on");
    assert_eq!(colors(store.recent()), ["#00ff00", "#abcdef", "#112233"]);
    let palettes: Vec<(&str, &str, Vec<&str>)> = store.palettes().iter().map(|p| (&*p.id, &*p.name, colors(&p.colors))).collect();
    assert_eq!(palettes, [("p1", "Skin tones", vec!["#ff0000", "#00ff00"]), ("p2", "Two", vec![]), ("p2-2", "Fresher", vec!["#ffffff", "#000000"])], "the stored p2 is untouched; the new one follows its fresh id");
    assert_eq!(store.current().map(|p| &*p.id), Some("p2-2"));
    // Nothing made before the load: the stored palettes are taken as they are.
    let mut quiet = Store::default();
    quiet.begin_load();
    assert!(!quiet.adopt(saved_store()));
    assert_eq!(colors(quiet.recent()), ["#abcdef", "#112233"]);
    // Past the journal's limit the stored palettes win (nothing is replayed).
    let mut busy = Store::default();
    busy.begin_load();
    for n in 0..=styk_core::color_picker::palette::JOURNAL_LIMIT {
        busy.remember(if n % 2 == 0 { "#000001" } else { "#000002" });
    }
    assert!(!busy.adopt(saved_store()));
    assert_eq!(colors(busy.recent()), ["#abcdef", "#112233"]);
}

// ---- The popover without a document ----

fn request(paint: PaintSpec, gradients: bool, alpha: bool, live: bool) -> Request {
    Request {
        request: 7,
        target: ColorTarget::Background,
        anchor: None,
        anchor_rect: None,
        paint,
        gradients,
        alpha,
        live,
        title: Msg::new("colorPicker.fill"),
        placement: Placement::Side,
    }
}

fn opened(paint: PaintSpec, gradients: bool, alpha: bool, live: bool) -> Picker {
    let mut picker = Picker::default();
    picker.open(1, request(paint, gradients, alpha, live)).unwrap();
    picker
}

fn context(presentation: &Presentation) -> Context<'_> {
    Context { project: None, now_ms: 1, salt: 2, presentation }
}

fn committed(update: &styk_core::color_picker::Update) -> Option<&PaintSpec> {
    match &update.paint {
        Some(PaintEvent::Commit { request: 7, paint }) => Some(paint),
        _ => None,
    }
}

#[test]
fn a_drag_previews_and_its_release_commits_once() {
    let english = Presentation::english();
    let mut picker = opened(PaintSpec::solid([255, 0, 0], 1.0), true, true, false);
    let ctx = context(&english);
    assert!(committed(&picker.update(Event::Sv(Drag::Begin { x: 0.5, y: 0.5 }), &ctx)).is_none());
    assert!(committed(&picker.update(Event::Sv(Drag::Move { x: 2.0, y: -1.0 }), &ctx)).is_none(), "clamped to the square");
    assert_eq!(&*picker.model(None).unwrap().hex, "FF0000");
    let release = picker.update(Event::Sv(Drag::End), &ctx);
    assert_eq!(committed(&release).unwrap().stops[0].color, [255.0, 0.0, 0.0]);
    // A cancelled drag commits nothing.
    picker.update(Event::Sv(Drag::Begin { x: 0.0, y: 0.0 }), &ctx);
    assert!(committed(&picker.update(Event::Sv(Drag::Cancel), &ctx)).is_none());
    assert_eq!(&*picker.model(None).unwrap().hex, "FFFFFF", "the draft keeps what the cancelled drag did, as today");
    // A live picker commits each step.
    let mut live = opened(PaintSpec::solid([0, 0, 255], 1.0), false, false, true);
    assert!(committed(&live.update(Event::Hue(120.0), &ctx)).is_some());
    let model = live.model(None).unwrap();
    assert_eq!((&*model.hex, model.tabs, model.alpha), ("00FF00", None, None));
}

#[test]
fn fields_keys_and_hue_follow_todays_rules() {
    let english = Presentation::english();
    let ctx = context(&english);
    let mut picker = opened(PaintSpec::solid([10, 20, 30], 0.5), true, true, false);
    // Six digits keep the opacity; four or eight set it; an invalid one shows on the error line and commits nothing.
    let paint = committed(&picker.update(Event::Hex("#00ff00".into()), &ctx)).unwrap().clone();
    assert_eq!((paint.stops[0].color, paint.stops[0].opacity), ([0.0, 255.0, 0.0], 0.5));
    let paint = committed(&picker.update(Event::Hex("f008".into()), &ctx)).unwrap().clone();
    assert_eq!((paint.stops[0].color, paint.stops[0].opacity), ([255.0, 0.0, 0.0], 136.0 / 255.0));
    assert!(committed(&picker.update(Event::Hex("zz".into()), &ctx)).is_none());
    assert_eq!(picker.model(None).unwrap().error.unwrap().key, "errors.paint.useAValidHexColorOptionallyIncludingAlpha");
    // The alpha field clamps; the slider follows.
    let paint = committed(&picker.update(Event::Opacity("150".into()), &ctx)).unwrap().clone();
    assert_eq!(paint.stops[0].opacity, 1.0);
    assert_eq!(picker.model(None).unwrap().alpha.unwrap().percent, 100);
    // Arrow keys step saturation and brightness by 1 % and commit.
    let paint = committed(&picker.update(Event::SvKey(Arrow::Down), &ctx)).unwrap().clone();
    assert_eq!(paint.stops[0].color, color::rgb(0.0, 1.0, 0.99));
    // The hue is the picker's own: kept through a grey.
    picker.update(Event::Hex("808080".into()), &ctx);
    picker.update(Event::Hue(200.0), &ctx);
    assert_eq!(picker.model(None).unwrap().hue, 200.0);
    assert!(committed(&picker.update(Event::HueCommit, &ctx)).is_some());
    // Without alpha, eight digits set only the colour.
    let mut opaque = opened(PaintSpec::solid([0, 0, 0], 1.0), false, false, false);
    let paint = committed(&opaque.update(Event::Hex("11223300".into()), &ctx)).unwrap().clone();
    assert_eq!(paint.stops[0].opacity, 1.0);
}

#[test]
fn the_gradient_editor_drives_b1s_draft() {
    let english = Presentation::english();
    let ctx = context(&english);
    let mut picker = opened(PaintSpec::solid([250, 250, 250], 1.0), true, true, false);
    let paint = committed(&picker.update(Event::Mode { gradient: true }, &ctx)).unwrap().clone();
    assert_eq!(paint.kind, PaintType::Linear);
    assert_eq!(paint.stops[1].color, [32.0; 3], "a light colour fades to dark grey");
    let gradient = picker.model(None).unwrap().gradient.unwrap();
    assert_eq!((gradient.stops.len(), gradient.can_add, gradient.can_remove), (2, true, false));
    // Remove refuses at two stops; a ramp click adds one with the colour sampled there.
    assert!(picker.update(Event::RemoveStop, &ctx).paint.is_none());
    let paint = committed(&picker.update(Event::RampClick(0.5), &ctx)).unwrap().clone();
    assert_eq!(paint.stops.len(), 3);
    assert_eq!(paint.stops[1].color, [141.0; 3]);
    // A stop dragged commits on release only.
    picker.update(Event::StopDrag { index: 0, drag: Drag::Begin { x: 0.25, y: 0.0 } }, &ctx);
    assert!(picker.update(Event::StopDrag { index: 0, drag: Drag::Move { x: 0.3, y: 0.0 } }, &ctx).paint.is_none());
    let paint = committed(&picker.update(Event::StopDrag { index: 0, drag: Drag::End }, &ctx)).unwrap().clone();
    assert_eq!(paint.stops[0].offset, 0.3);
    assert_eq!(picker.model(None).unwrap().gradient.unwrap().position, 30);
    // The angle wraps; Solid then Gradient restores the gradient.
    picker.update(Event::Angle("-90".into()), &ctx);
    assert_eq!(picker.model(None).unwrap().gradient.unwrap().angle, 270.0);
    picker.update(Event::Mode { gradient: false }, &ctx);
    assert!(picker.model(None).unwrap().gradient.is_none());
    let paint = committed(&picker.update(Event::Mode { gradient: true }, &ctx)).unwrap().clone();
    assert_eq!((paint.stops.len(), paint.angle), (3, 270.0));
}

#[test]
fn closing_remembers_a_landed_new_colour_only() {
    let english = Presentation::english();
    let ctx = context(&english);
    let mut picker = opened(PaintSpec::solid([1, 2, 3], 1.0), false, false, false);
    picker.update(Event::Hex("ff0000".into()), &ctx);
    picker.committed(Err(Msg::new("errors.app.selectionChangedReopenTheColorPicker")));
    assert_eq!(picker.closed(1), Some(PaintEvent::Close { request: 7 }));
    assert!(picker.store().recent().is_empty(), "a refused commit is not remembered");
    let mut picker = opened(PaintSpec::solid([1, 2, 3], 1.0), false, false, false);
    picker.update(Event::Hex("ff0000".into()), &ctx);
    picker.committed(Ok(()));
    assert_eq!(picker.closed(2), None, "another overlay's close is not the popover's");
    picker.closed(1);
    assert_eq!(colors(picker.store().recent()), ["#ff0000"]);
}

#[test]
fn escape_closes_the_palettes_menu_first() {
    let english = Presentation::english();
    let ctx = context(&english);
    let mut picker = opened(PaintSpec::solid([1, 2, 3], 1.0), false, false, false);
    picker.update(Event::Palette(PaletteEvent::Menu), &ctx);
    assert!(matches!(picker.model(None).unwrap().palette.body, Body::Menu(_)));
    assert!(!picker.may_close(styk_core::overlay::Reason::Escape));
    assert!(!matches!(picker.model(None).unwrap().palette.body, Body::Menu(_)));
    assert!(picker.may_close(styk_core::overlay::Reason::Escape));
}

#[test]
fn the_palette_strip_follows_todays_rules() {
    let english = Presentation::english();
    let project: Vec<Arc<str>> = vec!["#ff0000".into(), "#00ff00".into()];
    let ctx = Context { project: Some(&project), now_ms: 5, salt: 9, presentation: &english };
    let mut picker = opened(PaintSpec::solid([255, 0, 0], 1.0), false, false, false);
    let model = picker.model(Some(&project)).unwrap();
    let Body::Grid(grid) = &model.palette.body else { panic!("the project's swatches") };
    assert!(grid.editable && grid.swatches[0].pressed && grid.swatches[0].tab_stop && !grid.swatches[1].tab_stop);
    let add = model.palette.add.unwrap();
    assert_eq!((add.enabled, add.tip.key.as_ref()), (false, "colorPicker.colorAlreadyInPalette"));
    // A new palette is named with today's localized words and shown.
    picker.update(Event::Palette(PaletteEvent::Menu), &ctx);
    let update = picker.update(Event::Palette(PaletteEvent::Item(model::MenuItem::New)), &ctx);
    assert_eq!(update.focus, Some(model::ids::NAME));
    let Body::Form(form) = picker.model(Some(&project)).unwrap().palette.body else { panic!("the name form") };
    assert_eq!(&*form.value, "My palette");
    picker.update(Event::Palette(PaletteEvent::Submit), &ctx);
    let model = picker.model(Some(&project)).unwrap();
    assert!(model.palette.mine_pressed);
    assert_eq!(model.palette.mine, i18n::Label::plain("My palette"));
    // + saves to it; Delete on a swatch removes it; the project's swatches go through session commands.
    picker.update(Event::Palette(PaletteEvent::Add), &ctx);
    assert_eq!(colors(&picker.store().palettes()[0].colors), ["#ff0000"]);
    picker.update(Event::Palette(PaletteEvent::SwatchKey { index: 0, key: styk_core::color_picker::GridKey::Delete }), &ctx);
    assert!(picker.store().palettes()[0].colors.is_empty());
    picker.update(Event::Palette(PaletteEvent::View(View::Project)), &ctx);
    let update = picker.update(Event::Palette(PaletteEvent::Remove("#00ff00".into())), &ctx);
    assert_eq!(update.project, Some(ProjectEdit::Remove("#00ff00".into())));
    assert_eq!(update.focus, Some(model::ids::swatch(0)), "focus moves to the previous swatch at the end");
    let update = picker.update(Event::Palette(PaletteEvent::SwatchKey { index: 0, key: styk_core::color_picker::GridKey::End }), &ctx);
    assert_eq!(update.focus, Some(model::ids::swatch(1)));
    // A swatch commits its colour.
    let update = picker.update(Event::Palette(PaletteEvent::Use("#00ff00".into())), &ctx);
    assert_eq!(committed(&update).unwrap().stops[0].color, [0.0, 255.0, 0.0]);
    // The Tab order holds every control once.
    let targets = model::targets(&picker.model(Some(&project)).unwrap());
    let mut ids: Vec<u64> = targets.iter().map(|target| target.id.0).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), targets.len());
}

#[test]
fn the_eyedropper_asks_once_and_ignores_stale_answers() {
    let english = Presentation::english();
    let ctx = context(&english);
    let mut picker = opened(PaintSpec::solid([0, 0, 0], 1.0), false, false, false);
    assert!(picker.model(None).unwrap().eyedropper.is_none(), "hidden without a stage sampler");
    picker.set_sampler(true);
    assert_eq!(picker.stage_press(1.0, 1.0, true), None, "not armed: the press is the stage's");
    picker.update(Event::Eyedropper, &ctx);
    let Some(Some(sample)) = picker.stage_press(4.0, 5.0, true) else { panic!("a sample request") };
    assert_eq!(picker.stage_press(4.0, 5.0, true), Some(None), "one in flight; the press is still consumed");
    assert!(picker.sampled(sample.request + 1, Ok([9, 9, 9])).paint.is_none());
    let update = picker.sampled(sample.request, Ok([10, 20, 30]));
    assert_eq!(committed(&update).unwrap().stops[0].color, [10.0, 20.0, 30.0]);
    let Some(Some(next)) = picker.stage_press(4.0, 5.0, true) else { panic!("the next sample") };
    picker.sampled(next.request, Err(Msg::new("errors.canvasColorSample.chooseAColorInsideTheCanvas")));
    assert_eq!(picker.model(None).unwrap().error.unwrap().key, "errors.canvasColorSample.chooseAColorInsideTheCanvas");
}

#[test]
fn every_message_the_popover_shows_exists() {
    let english = Presentation::english();
    let project: Vec<Arc<str>> = vec!["#ff0000".into()];
    let ctx = Context { project: Some(&project), now_ms: 5, salt: 9, presentation: &english };
    let mut picker = opened(PaintSpec { kind: PaintType::Radial, angle: 0.0, stops: vec![Stop::new(0.0, [0, 0, 0], 1.0), Stop::new(1.0, [9, 9, 9], 1.0)] }, true, true, false);
    let mut keys = Vec::new();
    let model = picker.model(Some(&project)).unwrap();
    keys.push(model.title.key.to_string());
    keys.extend(model.gradient.unwrap().stops.iter().map(|stop| stop.label.key.to_string()));
    keys.push(model.palette.add.unwrap().tip.key.to_string());
    picker.update(Event::Palette(PaletteEvent::Menu), &ctx);
    if let Body::Menu(menu) = picker.model(Some(&project)).unwrap().palette.body {
        keys.extend(menu.empty.map(|msg| msg.key.to_string()));
        keys.extend(menu.actions.iter().map(|action| action.label.key.to_string()));
    }
    for kind in PaintType::GRADIENTS {
        keys.push(format!("colorPicker.{}", kind.id()));
    }
    keys.extend(["colorPicker.mine", "colorPicker.project", "colorPicker.recent", "colorPicker.hex", "colorPicker.alpha", "colorPicker.eyedropper"].map(String::from));
    for key in keys {
        assert!(i18n::has(&key), "{key} is in the catalogue");
    }
}

// ---- Through the core, on a real document ----

fn core() -> Core {
    let mut core = testing::core_with_document(STARTUP, "Test.styk", Arc::new(Threads)).unwrap();
    testing::settle_facts(&mut core).unwrap();
    core
}

fn records(core: &Core) -> String {
    json::to_string(core.documents.active().unwrap().records().unwrap())
}

#[test]
fn a_colour_row_opens_the_popover_and_each_commit_is_one_entry() {
    let mut core = core();
    let before = records(&core);
    let depth = testing::undo_depth(&core);
    core.dispatch(Command::Inspector(inspector::Event::Color(ColorTarget::Background)));
    let model = core.color_picker().expect("the popover opens on the background row");
    assert!(core.overlays().stack().entries().iter().any(|entry| entry.id == model.overlay));
    assert_eq!(core.focus().focused(), Some(model::ids::HEX), "the hex field takes focus on open");
    core.dispatch(Command::ColorPicker(Event::Hex("12ab34".into())));
    assert_eq!(testing::undo_depth(&core), depth + 1, "one commit, one entry");
    assert_ne!(records(&core), before);
    // A drag commits once, on release.
    core.dispatch(Command::ColorPicker(Event::Sv(Drag::Begin { x: 0.2, y: 0.2 })));
    core.dispatch(Command::ColorPicker(Event::Sv(Drag::Move { x: 0.4, y: 0.4 })));
    assert_eq!(testing::undo_depth(&core), depth + 1);
    core.dispatch(Command::ColorPicker(Event::Sv(Drag::End)));
    assert_eq!(testing::undo_depth(&core), depth + 2);
    let hex = core.color_picker().unwrap().hex.to_ascii_lowercase();
    // Escape closes it; the colour it ended on joins the recent colours.
    core.dispatch(Command::Overlay { event: styk_core::overlay::host::Event::Escape, now: 0 });
    assert!(core.color_picker().is_none());
    assert!(core.inspector().picker().is_none(), "the Inspector's request ends with it");
    assert_eq!(core.color_picker_state().store().recent().first().map(|color| color.to_string()), Some(format!("#{hex}")));
    core.dispatch(Command::Run(CommandId::Undo));
    core.dispatch(Command::Run(CommandId::Undo));
    testing::settle_facts(&mut core).unwrap();
    assert_eq!(records(&core), before, "undo restores the document exactly");
}

#[test]
fn the_project_palette_changes_through_the_session() {
    let mut core = core();
    let depth = testing::undo_depth(&core);
    core.dispatch(Command::Inspector(inspector::Event::Color(ColorTarget::Background)));
    let model = core.color_picker().unwrap();
    // No view chosen and no project colours: + saves to the project.
    assert!(model.palette.add.as_ref().is_some_and(|add| add.enabled));
    core.dispatch(Command::ColorPicker(Event::Palette(PaletteEvent::Add)));
    assert_eq!(testing::undo_depth(&core), depth + 1);
    let model = core.color_picker().unwrap();
    let Body::Grid(grid) = &model.palette.body else { panic!("the project's swatch") };
    assert_eq!(grid.swatches.len(), 1);
    assert!(model.palette.views.iter().any(|tab| tab.view == View::Project && tab.pressed));
    core.dispatch(Command::Run(CommandId::Undo));
    testing::settle_facts(&mut core).unwrap();
    assert!(matches!(core.color_picker().unwrap().palette.body, Body::Empty(_)), "undo takes the colour back out");
}

#[test]
fn the_close_button_closes_through_the_host() {
    let mut core = core();
    core.dispatch(Command::Inspector(inspector::Event::Color(ColorTarget::Background)));
    assert!(core.color_picker().is_some());
    core.dispatch(Command::ColorPicker(Event::Close));
    assert!(core.color_picker().is_none());
    assert!(core.overlays().stack().entries().is_empty());
    assert!(core.inspector().picker().is_none());
}
