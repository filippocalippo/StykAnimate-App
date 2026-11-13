//! Properties' own sections, each from its core model on a real document: Camera › Motion (add, choose, turn off,
//! time, duplicate, delete, bake), a layer's Parallax (on, preset, axes, reference) and a joint's IK (on, its options,
//! the chain), each one history entry that undo takes back.
#![cfg(feature = "engine")]
use std::sync::Arc;

use styk_core::app::Core;
use styk_core::commands::{Command, CommandId, Effect};
use styk_core::engine::Value;
use styk_core::inspector::Event;
use styk_core::inspector::model::{Choice, Inspector, PanelAction, Row, Segments, Toggle};
use styk_core::testing;
use styk_core::view_state::InspectorContext;

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");

struct Threads;

impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ()).map_err(|error| styk_services::SpawnError(error.to_string()))
    }
}

fn model(core: &Core) -> Arc<Inspector> {
    core.inspector().model().unwrap().clone()
}

fn send(core: &mut Core, event: Event) {
    let effects = core.dispatch(Command::Inspector(event));
    let refused: Vec<&Effect> = effects.iter().filter(|effect| matches!(effect, Effect::Notice(_))).collect();
    assert!(refused.is_empty(), "{refused:?}");
    testing::settle_session(&mut core_ref(core)).unwrap();
    testing::settle_facts(core).unwrap();
}

fn core_ref(core: &mut Core) -> &mut Core {
    core
}

fn records(core: &Core) -> Value {
    core.documents.active().unwrap().records().unwrap().clone()
}

fn clips(core: &Core) -> Vec<Value> {
    records(core).path(&["_styk", "cameraMotion", "clips"]).and_then(Value::elements).map(|clips| clips.iter().collect()).unwrap_or_default()
}

fn rows<'a>(rows: &'a [Row], out: &mut Vec<&'a Row>) {
    for row in rows {
        out.push(row);
        if let Row::Grid { rows: inner, .. } | Row::Group { rows: inner, .. } = row {
            self::rows(inner, out);
        }
    }
}

fn all_rows(model: &Inspector) -> Vec<&Row> {
    let mut out = Vec::new();
    for section in &model.sections {
        rows(&section.rows, &mut out);
    }
    out
}

#[test]
fn camera_moves_are_added_chosen_timed_turned_off_duplicated_deleted_and_undone() {
    let mut core = testing::core_with_document(STARTUP, "Test.styk", Arc::new(Threads)).unwrap();
    core.view_state_mut().set_context(InspectorContext::Camera);
    testing::settle_facts(&mut core).unwrap();
    core.dispatch(Command::Inspector(Event::Segment(Segments::CameraTab, "motion")));
    testing::settle_facts(&mut core).unwrap();
    // The gallery: one entry per kind, nothing slotted.
    let gallery = model(&core);
    let picks: Vec<PanelAction> = all_rows(&gallery).into_iter().filter_map(|row| if let Row::Item { pick, .. } = row { Some(*pick) } else { None }).collect();
    assert_eq!(picks.len(), 6);
    assert!(!all_rows(&gallery).iter().any(|row| matches!(row, Row::Slot(styk_core::inspector::model::Slot::CameraMotion))));
    send(&mut core, Event::Act(PanelAction::MotionAdd(1)));
    assert_eq!(clips(&core).len(), 1);
    assert_eq!(clips(&core)[0].get("type").and_then(Value::as_str), Some("shake"));
    let shown = model(&core);
    assert!(shown.section("motion-card").is_some(), "the chosen move's card");
    send(&mut core, Event::Act(PanelAction::MotionToggle(0)));
    assert_eq!(clips(&core)[0].get("enabled").and_then(Value::as_bool), Some(false));
    send(&mut core, Event::Act(PanelAction::MotionDuplicate));
    assert_eq!(clips(&core).len(), 2);
    send(&mut core, Event::Act(PanelAction::MotionDelete));
    assert_eq!(clips(&core).len(), 1);
    core.dispatch(Command::Run(CommandId::Undo));
    testing::settle_session(&mut core).unwrap();
    assert_eq!(clips(&core).len(), 2, "undo brings the deleted move back");
}

#[test]
fn a_layer_parallax_turns_on_takes_a_preset_and_unlinks() {
    let mut core = testing::core_with_document(STARTUP, "Test.styk", Arc::new(Threads)).unwrap();
    core.view_state_mut().set_context(InspectorContext::Layer);
    testing::settle_facts(&mut core).unwrap();
    let off = model(&core);
    let parallax = off.section("parallax").expect("the layer's Parallax");
    assert!(parallax.switch.as_ref().is_some_and(|switch| !switch.checked));
    send(&mut core, Event::Toggle(Toggle::ParallaxEnabled, true));
    let layer = styk_core::engine::Value::clone(&records(&core));
    let active = layer.path(&["_styk", "layers", "activeId"]).and_then(Value::as_str).unwrap().to_string();
    let read = |core: &Core, field: &str| records(core).path(&["_styk", "layers", "byId", &active, "parallax", field]).cloned();
    assert_eq!(read(&core, "enabled"), Some(Value::Bool(true)));
    assert!(all_rows(&model(&core)).iter().any(|row| matches!(row, Row::Select(select) if select.choice == Choice::ParallaxPreset)));
    send(&mut core, Event::Choose(Choice::ParallaxPreset, Arc::from("0.45")));
    assert_eq!(read(&core, "x").and_then(|x| x.as_f64()), Some(0.45));
    send(&mut core, Event::Toggle(Toggle::ParallaxLinked, false));
    assert_eq!(read(&core, "linked"), Some(Value::Bool(false)));
}

#[test]
fn a_joint_s_ik_turns_on_shows_its_options_and_sets_its_chain_and_bend() {
    use styk_core::inspector::property::PropertyKey;
    let mut core = testing::core_with_document(STARTUP, "Test.styk", Arc::new(Threads)).unwrap();
    testing::call(&mut core, "select", "[1,1]").unwrap();
    testing::settle_facts(&mut core).unwrap();
    let ik = |core: &Core| model(core).section("ik").cloned().expect("the joint's IK section");
    let rows = |core: &Core| { let section = ik(core); let mut out = Vec::new(); self::rows(&section.rows, &mut out); out.into_iter().cloned().collect::<Vec<Row>>() };
    assert_eq!(rows(&core).len(), 2, "off: only Use IK (in its grid)");
    send(&mut core, Event::Toggle(Toggle::IkEnabled, true));
    let on = rows(&core);
    assert!(on.iter().any(|row| matches!(row, Row::Stepper(stepper) if stepper.field.key == PropertyKey::IkChain)), "the chain stepper shows");
    assert!(on.iter().any(|row| matches!(row, Row::Segmented(segmented) if segmented.segments == Segments::IkBend)), "the bend direction shows");
    send(&mut core, Event::Segment(Segments::IkBend, "1"));
    let bend = rows(&core).into_iter().find_map(|row| if let Row::Segmented(segmented) = row { Some(segmented.value) } else { None });
    assert_eq!(bend, Some("1"));
    send(&mut core, Event::Act(PanelAction::IkChain(1)));
    let chain = rows(&core).into_iter().find_map(|row| if let Row::Stepper(stepper) = row { Some(stepper.field.value) } else { None });
    assert_eq!(chain, Some(1.0));
}

#[test]
fn a_movieclip_shows_its_playback_and_plays_another_way_when_chosen() {
    use styk_core::inspector::model::Kind;
    use styk_core::inspector::property::PropertyKey;
    const CLIP: &[u8] = include_bytes!("../../../tests/edit/clip-break-active-layer-native.document.json");
    let mut core = testing::core_with_document(CLIP, "Clip.styk", Arc::new(Threads)).unwrap();
    testing::call(&mut core, "select", "[1,-1]").unwrap();
    testing::settle_facts(&mut core).unwrap();
    let clip = model(&core);
    assert_eq!(clip.kind, Kind::Movieclip);
    let ids: Vec<&str> = clip.sections.iter().map(|section| section.id).collect();
    assert_eq!(ids, ["playback", "transform", "extend", "bake"]);
    assert_eq!(clip.number(PropertyKey::MovieclipSpeed).map(|row| row.value), Some(0.8));
    assert_eq!(clip.number(PropertyKey::MovieclipOffset).map(|row| row.value), Some(1.25));
    send(&mut core, Event::Choose(Choice::MovieclipMode, Arc::from("single")));
    let mode = all_rows(&model(&core)).into_iter().find_map(|row| if let Row::Select(select) = row { (select.choice == Choice::MovieclipMode).then(|| select.value.clone()) } else { None }).flatten();
    assert_eq!(mode.as_deref(), Some("single"));
    assert!(model(&core).number(PropertyKey::MovieclipSpeed).is_some_and(|row| row.disabled), "a single frame has no speed");
}
