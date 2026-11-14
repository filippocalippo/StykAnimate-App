//! The effect lanes on the timeline (`timeline::effects`, today's `src/vfx-clip-timeline.mjs`): each clip under its layer,
//! the drags that move, trim and fade it and move its keys (one undo step each), and the effects panel's clip commands
//! run on the clip chosen in the lanes.
use super::*;
use styk_core::i18n::Presentation;
use styk_core::timeline::effects::{Event as Lane, Filter, Handle};

const CLIPS: &[u8] = include_bytes!("../../../../tests/edit/vfx-clips.document.json");

fn lanes() -> Harness {
    let mut h = Harness::new(CLIPS, vec![uuid(11), uuid(12), uuid(13), uuid(14), uuid(15), uuid(16)]);
    h.core.start_timeline(&Threads, h.notify.clone()).unwrap();
    h.settle();
    h
}
fn lane(h: &mut Harness, event: Lane) {
    h.dispatch(Command::Effects(event));
    quiet(h);
}
/// Until the panels, the timeline's seek and the document's jobs are done.
fn quiet(h: &mut Harness) {
    for _ in 0..400 {
        h.settle();
        if !h.core.timeline().steering() && !h.core.documents.operations_pending() && h.core.waiting() == 0 { return; }
        let _ = h.wake.recv_timeout(Duration::from_millis(25));
        while h.core.poll_document().is_some() {}
        h.dispatch(Command::Wake { now: 100 });
    }
    panic!("the timeline did not settle");
}
fn press(h: &mut Harness, lane_index: usize, tick: f64, keys: bool, handle: Option<Handle>) {
    lane(h, Lane::Press { layer: "layer-1".into(), lane: lane_index, tick, slop: 0.25, keys, handle });
}
fn clip(h: &Harness, id: &str) -> Option<Value> {
    h.clips().into_iter().find(|c| c.get("id").and_then(Value::as_str) == Some(id))
}
fn field(h: &Harness, id: &str, key: &str) -> f64 {
    clip(h, id).unwrap().get(key).and_then(Value::as_f64).unwrap_or(f64::NAN)
}
fn key_ticks(h: &Harness, id: &str, property: &str) -> Vec<f64> {
    clip(h, id).unwrap().path(&["keys", property]).and_then(Value::elements).map(|keys| keys.iter().filter_map(|k| k.get("tick").and_then(Value::as_f64)).collect()).unwrap_or_default()
}
fn playhead(h: &Harness) -> f64 {
    h.core.documents.active().unwrap().view().unwrap().tick
}
const RADIUS: &str = "vfx1:glow:fx-glow:radius";

#[test]
fn every_clip_sits_under_its_layer_in_lanes_that_do_not_overlap() {
    let h = lanes();
    let model = h.core.effect_lanes();
    let shape: Vec<(String, usize, Vec<String>)> = model.lanes.iter().map(|lane| (lane.layer.to_string(), lane.index, lane.clips.iter().map(|clip| clip.id.to_string()).collect())).collect();
    // `appendVfxRows`: by first frame, each clip in the first lane it fits after; "Always" fills its lane.
    let expected = [("scene", 0, vec!["clip-scene"]), ("layer-1", 0, vec!["clip-tint"]), ("layer-1", 1, vec!["clip-group"]), ("layer-1", 2, vec!["clip-glow"])];
    assert_eq!(shape, expected.map(|(layer, index, clips)| (layer.to_string(), index, clips.into_iter().map(str::to_string).collect())));
    let english = Presentation::english();
    let names: Vec<String> = model.lanes.iter().map(|lane| english.label(&lane.name)).collect();
    assert_eq!(names, ["Effects", "Effects", "Effects 2", "Effects 3"]);
    let glow = model.clip("clip-glow").unwrap();
    assert_eq!((glow.start, glow.end, glow.offset, glow.enabled), (2, Some(8), 0, true));
    assert_eq!(&*glow.keys, [2, 6], "its radius keys at clip frames 0 and 4, in scene frames");
    assert_eq!(english.label(&glow.name), "Glow");
    assert_eq!(model.clip("clip-tint").unwrap().end, None, "an Always clip runs the whole animation");
    assert_eq!(model.clip("clip-group").unwrap().icon, "effects", "a group of effects");
    assert!(model.lanes.iter().all(|lane| !lane.locked));
}

#[test]
fn the_target_filter_shows_only_the_effects_panels_target_as_todays_desktop_does() {
    let mut h = lanes();
    lane(&mut h, Lane::Filter(Filter::Target));
    let layers = |h: &Harness| h.core.effect_lanes().lanes.iter().map(|lane| lane.layer.to_string()).collect::<Vec<_>>();
    assert_eq!(layers(&h), ["scene"], "the panel is on the scene");
    h.session("select", "[null,-1]");
    h.session("select", "[1,-1]");
    assert_eq!(layers(&h), ["layer-1", "layer-1", "layer-1"], "the panel follows the selected figure");
    lane(&mut h, Lane::Filter(Filter::All));
    assert_eq!(layers(&h).len(), 4);
}

#[test]
fn a_drag_moves_trims_and_fades_a_clip_one_undo_step_each() {
    let mut h = lanes();
    let before = h.bytes();
    let depth = h.depth();
    // The block: a drag of two frames moves it two frames, and nothing changes until the finger lifts.
    press(&mut h, 2, 4.5, false, None);
    lane(&mut h, Lane::Drag { tick: 6.4 });
    let preview = h.core.effect_lanes().clip("clip-glow").unwrap().clone();
    assert_eq!((preview.start, preview.end, h.core.effect_lanes().dragging), (4, Some(10), true));
    assert_bytes(h.bytes(), &before);
    lane(&mut h, Lane::Release);
    assert_eq!((field(&h, "clip-glow", "start"), field(&h, "clip-glow", "duration")), (4.0, 6.0));
    assert_eq!(h.depth(), depth + 1);
    assert!(!h.core.effect_lanes().dragging);
    h.dispatch(Command::Run(CommandId::Undo));
    h.settle();
    assert_bytes(h.bytes(), &before);
    // Its start edge: a trim that keeps its end and its keys where they are in time (`trimVfxClipStart`).
    press(&mut h, 2, 2.1, false, None);
    lane(&mut h, Lane::Drag { tick: 4.1 });
    lane(&mut h, Lane::Release);
    assert_eq!((field(&h, "clip-glow", "start"), field(&h, "clip-glow", "duration"), field(&h, "clip-glow", "offset")), (4.0, 4.0, 2.0));
    assert_eq!(&*h.core.effect_lanes().clip("clip-glow").unwrap().keys, [6], "the key before the trim is hidden, the other stays at frame 6");
    // Its end: longer.
    press(&mut h, 2, 7.9, false, None);
    lane(&mut h, Lane::Drag { tick: 9.9 });
    lane(&mut h, Lane::Release);
    assert_eq!(field(&h, "clip-glow", "duration"), 6.0);
    // The selected clip's fade handles, clamped to the clip.
    press(&mut h, 2, 5.0, false, Some(Handle::FadeIn));
    lane(&mut h, Lane::Drag { tick: 8.0 });
    lane(&mut h, Lane::Release);
    press(&mut h, 2, 8.0, false, Some(Handle::FadeOut));
    lane(&mut h, Lane::Drag { tick: 6.0 });
    lane(&mut h, Lane::Release);
    assert_eq!((field(&h, "clip-glow", "fadeIn"), field(&h, "clip-glow", "fadeOut")), (3.0, 2.0));
    assert_eq!(h.depth(), depth + 4, "trim, end, fade in and fade out: one step each");
    // A cancelled drag changes nothing; a press that does not move changes nothing.
    let held = h.bytes();
    press(&mut h, 2, 6.0, false, None);
    lane(&mut h, Lane::Drag { tick: 3.0 });
    lane(&mut h, Lane::Cancel);
    lane(&mut h, Lane::Release);
    press(&mut h, 2, 6.0, false, None);
    lane(&mut h, Lane::Release);
    assert_bytes(h.bytes(), &held);
    assert_eq!(h.depth(), depth + 4);
}

#[test]
fn a_key_moves_with_its_finger_the_playhead_follows_and_delete_takes_the_key_then_the_clip() {
    let mut h = lanes();
    let depth = h.depth();
    // On the key strip, the key at frame 6 (clip frame 4): moved one frame later.
    press(&mut h, 2, 6.5, true, None);
    assert_eq!(h.core.effect_lanes().key.as_ref().map(|key| key.tick), Some(4));
    lane(&mut h, Lane::Drag { tick: 7.5 });
    assert_eq!(&*h.core.effect_lanes().clip("clip-glow").unwrap().keys, [2, 7], "the preview shows where it goes");
    lane(&mut h, Lane::Release);
    assert_eq!(key_ticks(&h, "clip-glow", RADIUS), [0.0, 5.0]);
    assert_eq!(playhead(&h), 7.0);
    assert_eq!(h.depth(), depth + 1);
    // The chosen key a frame later again, then deleted.
    lane(&mut h, Lane::StepKey { direction: 1, shift: false });
    assert_eq!(key_ticks(&h, "clip-glow", RADIUS), [0.0, 6.0]);
    assert_eq!(playhead(&h), 8.0);
    lane(&mut h, Lane::Delete);
    assert_eq!(key_ticks(&h, "clip-glow", RADIUS), [0.0]);
    assert_eq!(h.core.effect_lanes().key, None);
    // With no key chosen, Delete deletes the chosen clip (the effects panel's `vfx-delete`).
    lane(&mut h, Lane::Delete);
    assert!(clip(&h, "clip-glow").is_none());
    assert!(h.core.effect_lanes().clip("clip-glow").is_none());
    assert_eq!(h.core.effect_lanes().selected, None);
    assert_eq!(h.depth(), depth + 4);
}

#[test]
fn a_press_beside_the_clips_moves_the_playhead_there() {
    let mut h = lanes();
    let before = h.bytes();
    press(&mut h, 1, 8.5, false, None);
    assert_eq!(playhead(&h), 8.0);
    assert_eq!(h.core.effect_lanes().selected, None);
    assert_bytes(h.bytes(), &before);
}

#[test]
fn choosing_a_clip_selects_its_figure_and_opens_it_in_the_effects_panel() {
    let mut h = lanes();
    lane(&mut h, Lane::Select("clip-glow".into()));
    h.settle();
    assert_eq!(h.core.documents.active().unwrap().view().unwrap().selection.uid, Some(1));
    assert_eq!(h.core.effect_lanes().selected.as_deref(), Some("clip-glow"));
    let chosen = |h: &Harness| h.core.vfx().overview().groups.iter().flat_map(|g| &g.effects).filter(|item| item.selected).map(|item| item.clip.to_string()).collect::<Vec<_>>();
    assert_eq!(chosen(&h), ["clip-glow"], "the effects panel chose it too (it is projected though it does not play at frame 0)");
    // The scene's clip: the panel goes to the scene.
    lane(&mut h, Lane::Select("clip-scene".into()));
    h.settle();
    assert_eq!(chosen(&h), ["clip-scene"]);
    lane(&mut h, Lane::Deselect);
    assert_eq!(h.core.effect_lanes().selected, None);
}

#[test]
fn the_clip_commands_run_the_effects_panels_own_on_the_chosen_clip() {
    let mut h = lanes();
    let depth = h.depth();
    lane(&mut h, Lane::Select("clip-group".into()));
    lane(&mut h, Lane::Run(CommandId::VfxEnable));
    assert_eq!(clip(&h, "clip-group").unwrap().get("enabled"), Some(&Value::Bool(false)));
    assert!(!h.core.effect_lanes().clip("clip-group").unwrap().enabled);
    assert_eq!(h.depth(), depth + 1);
    lane(&mut h, Lane::Run(CommandId::VfxCopy));
    assert_eq!(h.depth(), depth + 1, "copying is no edit");
    lane(&mut h, Lane::Run(CommandId::VfxPaste));
    assert_eq!(h.clips().len(), 5);
    assert_eq!(h.depth(), depth + 2);
    lane(&mut h, Lane::Select("clip-scene".into()));
    lane(&mut h, Lane::Run(CommandId::VfxDuplicate));
    assert_eq!(h.clips().iter().filter(|c| c.path(&["target", "kind"]).and_then(Value::as_str) == Some("scene")).count(), 2);
    assert_eq!(h.depth(), depth + 3);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}

#[test]
fn the_overview_lists_every_effect_by_what_it_is_on_and_reorders_one_without_choosing_it() {
    use styk_core::vfx::overview::Place;
    let mut h = lanes();
    let shape = |h: &Harness| h.core.vfx().overview().groups.iter().map(|group| (group.place, group.layer.to_string(), group.effects.iter().map(|item| item.clip.to_string()).collect::<Vec<_>>())).collect::<Vec<_>>();
    // The picture first, then the layer, its clips in saved order.
    assert_eq!(shape(&h), [
        (Place::Picture, "scene".to_string(), vec!["clip-scene".to_string()]),
        (Place::Layer, "layer-1".to_string(), vec!["clip-glow".to_string(), "clip-tint".to_string(), "clip-group".to_string()]),
    ]);
    let english = Presentation::english();
    let overview = h.core.vfx().overview();
    let glow = overview.item("clip-glow").unwrap();
    assert_eq!((english.label(&glow.name), english.label(&glow.owner), glow.first, glow.last, glow.enabled), ("Glow".to_string(), "Blue".to_string(), true, false, true));
    assert_eq!(glow.range.as_ref().map(|range| english.label(range)).as_deref(), Some("Plays on frames 3–8"));
    assert_eq!(overview.item("clip-tint").unwrap().range, None, "an effect that plays always");
    assert_eq!(english.label(&overview.groups[0].name), "Scene");
    assert_eq!(overview.total, 4);
    // Move down from the Effects tab's menu: one step, the chosen effect stays as it was.
    let depth = h.depth();
    lane(&mut h, Lane::RunOn("clip-glow".into(), CommandId::VfxMoveDown));
    assert_eq!(shape(&h)[1].2, ["clip-tint", "clip-glow", "clip-group"]);
    assert_eq!(h.depth(), depth + 1);
    assert_eq!(h.core.effect_lanes().selected, None);
    assert!(h.notices.is_empty(), "{:?}", h.notices);
}
