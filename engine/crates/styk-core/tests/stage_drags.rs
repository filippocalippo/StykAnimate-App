//! Stage drags against the Electron app's own calls (`docs/native/stage.md`, "Drags: the contract").
//!
//! Each test drives the production press path (a pointer on the stage, the select worker's pick, the tools owner) with
//! a recorded pointer path on a fixture document, and a second, separate session of the same document with the calls
//! today's editor makes for the same gesture (`src/app.mjs`: `beginFigurePointerDrag`, `moveCanvasPointer`, `endDrag`).
//! The frame records are compared after every move, and the document after the release, bit for bit.
#[path = "../../styk-platform/src/spawn.rs"]
mod platform_spawn;
use std::sync::Arc;
use std::time::{Duration, Instant};
use styk_core::app::Core;
use styk_core::commands::{Command, Effect};
use styk_core::documents::{Documents, HostOptions, PreparedDocument, Request};
use styk_core::engine::{Budgets, Engine, Value, json};
use styk_core::stage::input::{Button, Pointer, PointerPhase};
use styk_core::stage::{Event, Progress};
use styk_services::{FixedClock, input::Modifiers};

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");
const JOINED: &[u8] = include_bytes!("../../../tests/edit/joined-chain.document.json");
const UNPINNED: &[u8] = include_bytes!("../../styk-eval/tests/fixtures/ik/unpinned.json");
const PINNED: &[u8] = include_bytes!("../../styk-eval/tests/fixtures/ik/two-bone-pinned.json");
const FOLLOWERS: &[u8] = include_bytes!("../../styk-eval/tests/fixtures/ik/followers.json");
const IK_JOINED: &[u8] = include_bytes!("../../styk-eval/tests/fixtures/ik/joined.json");
const CAMERA_FIGURES: &[u8] = include_bytes!("../../../tests/edit/camera-follow-figures.document.json");

fn opened(bytes: &[u8]) -> (Core, Arc<Progress>) {
    let spawner = Arc::new(platform_spawn::ThreadSpawner);
    let progress = Progress::new();
    let mut documents = Documents::new();
    documents.attach_host(HostOptions {
        engine: Engine::new(|| 0., Budgets::for_device(None)), spawner: spawner.clone(),
        files: Arc::new(styk_services::files::fake::MemoryFiles::default()),
        startup: json::parse(STARTUP).unwrap(), clock: Arc::new(|| 0.), notify: progress.wake(),
    }).unwrap();
    let mut core = Core::new(documents);
    core.start_runtime(spawner, Arc::new(FixedClock::new()), progress.clone()).unwrap();
    core.dispatch_document(Request::OpenBytes { bytes: bytes.into(), name: "Fixture.json".into() }).map_err(|(e, _)| e).unwrap();
    until(&mut core, &progress, |core| core.stage().is_some() && !core.inspector().pending() && core.inspector().model().is_some());
    (core, progress)
}

fn until(core: &mut Core, progress: &Progress, ready: impl Fn(&Core) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if progress.poll(std::task::Waker::noop()) {
            while let Some(effect) = core.poll_document() { core.document_effect(&effect); }
            send(core, Command::Wake { now: 0 });
        }
        if ready(core) { return; }
        assert!(Instant::now() < deadline, "the stage never reached the state the test waits for");
        std::thread::yield_now();
    }
}

fn send(core: &mut Core, command: Command) -> Vec<Effect> {
    let effects = core.dispatch(command);
    if effects.iter().any(|effect| matches!(effect, Effect::RequestFrame | Effect::PollDocuments)) {
        while let Some(effect) = core.poll_document() { core.document_effect(&effect); }
    }
    effects
}

fn settle(core: &mut Core, progress: &Progress) {
    until(core, progress, |c| !c.inspector().pending() && !c.file_pending() && !c.tools_pending());
}

/// The same document in a session of its own, called as today's editor calls it.
struct Reference { documents: Documents }
impl Reference {
    fn new(bytes: &[u8]) -> Reference {
        let engine = Engine::new(|| 0.0, Budgets::for_device(None));
        let prepared = PreparedDocument::open_bytes(&engine, bytes.into(), "Fixture.json", &|| false).unwrap();
        let mut documents = Documents::new();
        documents.open(prepared).map_err(|(error, _)| error).unwrap();
        Reference { documents }
    }
    fn call(&mut self, method: &str, args: &[Value]) -> Value {
        let id = self.documents.active().unwrap().id();
        let answer = self.documents.call(id, method, args, &Value::Null).unwrap();
        answer.result.unwrap_or_else(|error| panic!("{method}: {error:?}"))
    }
    fn frame(&self) -> Value { self.documents.active().unwrap().frame_records().unwrap() }
    fn records(&self) -> Value { self.documents.active().unwrap().records().unwrap().clone() }
    fn undo_depth(&self) -> usize { self.documents.active().unwrap().view().unwrap().history.undo }
    /// Where the frame on show puts figure `uid`'s joint (`-1`: its origin), in document units.
    fn joint(&mut self, uid: u32, joint: i32) -> [f64; 2] { joint_of(&mut self.documents, uid, joint) }
}

fn joint_of(documents: &mut Documents, uid: u32, joint: i32) -> [f64; 2] {
    let id = documents.active().unwrap().id();
    let shown = documents.shown_scene(id).unwrap();
    let object = shown.scene.objects.iter().find(|object| object.uid == uid).unwrap();
    if joint < 0 { object.root } else { object.ends[joint as usize] }
}

fn object(fields: &[(&str, Value)]) -> Value {
    let mut object = styk_doc::Obj::new();
    for (key, value) in fields { object.set(key, value.clone()); }
    Value::object(object)
}
fn point(p: [f64; 2]) -> Value { object(&[("x", Value::Num(p[0])), ("y", Value::Num(p[1]))]) }
fn num(v: f64) -> Value { Value::Num(v) }

/// One pointer event on the stage at a document point; returns the document point the stage maps it back to (what
/// the tools owner reads), so the reference gets the very same numbers.
fn pointer(core: &mut Core, phase: PointerPhase, at: [f64; 2], modifiers: Modifiers) -> [f64; 2] {
    let stage = core.stage().unwrap();
    let canvas = stage.canvas().unwrap();
    let stage_point = stage.view().unwrap().document_to_stage(at, canvas, None);
    let back = stage.stage_to_document(stage_point).unwrap();
    let effects = send(core, Command::Stage(Event::Pointer(Pointer { id: 0, phase, point: stage_point, button: Button::Left, modifiers, kind: styk_core::stage::input::PointerKind::Mouse, time: 0 })));
    assert!(!effects.iter().any(|effect| matches!(effect, Effect::Notice(_))), "the stage refused the pointer: {effects:?}");
    back
}

fn zoom(core: &Core) -> f64 { core.stage().unwrap().view().unwrap().zoom }
fn frame(core: &Core) -> Value { core.documents.active().unwrap().frame_records().unwrap() }
fn records(core: &Core) -> Value { core.documents.active().unwrap().records().unwrap().clone() }
fn undo_depth(core: &Core) -> usize { core.documents.active().unwrap().view().unwrap().history.undo }

/// `poseJoint`'s options as `moveCanvasPointer` passes them (Ctrl stretches, Shift is the alternate pose).
fn pose_options(zoom: f64, anchor: [f64; 2], modifiers: Modifiers) -> Value {
    object(&[
        ("stretch", Value::Bool(modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META))),
        ("isolate", Value::Bool(false)),
        ("snapTolerance", num(6.0 / zoom)),
        ("alternate", Value::Bool(modifiers.contains(Modifiers::SHIFT))),
        ("depth", Value::Bool(false)),
        ("pixel", num(1.0 / zoom)),
        ("anchor", point(anchor)),
    ])
}


fn select_args(uid: u32, joint: i32, toggle: bool, add: bool) -> [Value; 3] {
    [num(f64::from(uid)), num(f64::from(joint)), object(&[("toggle", Value::Bool(toggle)), ("add", Value::Bool(add))])]
}
fn move_options(shift: bool) -> Value { object(&[("fromStart", Value::Bool(true)), ("movePins", Value::Bool(shift))]) }

fn preselect(core: &mut Core, progress: &Progress, reference: &mut Reference, uids: &[u32]) {
    let id = core.documents.active().unwrap().id();
    let uids = Value::array(uids.iter().map(|&uid| num(f64::from(uid))).collect());
    core.documents.call(id, "selectMany", std::slice::from_ref(&uids), &Value::Null).unwrap().result.unwrap();
    reference.call("selectMany", &[uids]);
    send(core, Command::Wake { now: 0 });
    settle(core, progress);
}

fn selection(core: &Core) -> (Vec<u32>, i64) {
    let selection = core.documents.active().unwrap().selection().unwrap();
    (selection.uids.clone(), selection.joint)
}

/// A press at `at` (document units) and its pick's answer.
fn press(core: &mut Core, progress: &Progress, at: [f64; 2], modifiers: Modifiers) -> [f64; 2] {
    let start = pointer(core, PointerPhase::Down, at, modifiers);
    until(core, progress, |c| !c.tools_pending());
    start
}

/// The release, the core settled, then the document and the history compared with the reference's.
fn release(core: &mut Core, progress: &Progress, reference: &Reference, at: [f64; 2], modifiers: Modifiers, entries: usize, depth: usize) {
    pointer(core, PointerPhase::Up, at, modifiers);
    settle(core, progress);
    assert_eq!(records(core), reference.records(), "the released drag leaves the document today's editor leaves");
    assert_eq!(undo_depth(core), depth + entries, "the gesture adds {entries} history entries");
    assert_eq!(reference.undo_depth(), depth + entries);
}

/// A joint of a selected figure dragged along `path`: pressed with `held` (on the joint, or at `at` on its segment's
/// body), moved with `moving` held. Today's calls: `select(uid, joint, {add: false})`, `beginDrag("Pose joint")`, one
/// `poseJoint(p + offset, options)` a move, `commitDrag`.
fn pose_drag(bytes: &[u8], uid: u32, joint: i32, at: Option<[f64; 2]>, path: &[[f64; 2]], held: Modifiers, moving: Modifiers) -> (Core, Reference) {
    let (mut core, progress) = opened(bytes);
    let mut reference = Reference::new(bytes);
    let handle = reference.joint(uid, joint);
    preselect(&mut core, &progress, &mut reference, &[uid]);
    let depth = undo_depth(&core);
    let start = press(&mut core, &progress, at.unwrap_or(handle), held);
    // Ctrl waits for travel before it selects the joint; a plain press selects it at once.
    let expected = if held.contains(Modifiers::CTRL) { -1 } else { i64::from(joint) };
    assert_eq!(selection(&core), (vec![uid], expected), "the press selects as today's");
    let zoom = zoom(&core);
    // A press on the segment's body poses the joint from where it is (`drag.offset`).
    let offset = at.map(|_| [handle[0] - start[0], handle[1] - start[1]]);
    let anchor = offset.map_or(start, |offset| [start[0] + offset[0], start[1] + offset[1]]);
    let offset = offset.unwrap_or([0.0; 2]);
    for (step, &to) in path.iter().enumerate() {
        let p = pointer(&mut core, PointerPhase::Move, to, moving);
        if step == 0 {
            reference.call("select", &select_args(uid, joint, false, false));
            reference.call("beginDrag", &[Value::str("Pose joint")]);
        }
        reference.call("poseJoint", &[num(p[0] + offset[0]), num(p[1] + offset[1]), pose_options(zoom, anchor, moving)]);
        assert_eq!(frame(&core), reference.frame(), "move {step}: the stage's frame is the session's, as today's editor poses it");
        assert_eq!(joint_of(&mut core.documents, uid, joint), reference.joint(uid, joint), "move {step}: the joint is where today's puts it");
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, *path.last().unwrap(), moving, 1, depth);
    (core, reference)
}

fn arc(center: [f64; 2], radius: f64, from: f64, to: f64, steps: usize) -> Vec<[f64; 2]> {
    (1..=steps).map(|i| {
        let angle = from + (to - from) * i as f64 / steps as f64;
        [center[0] + radius * angle.cos(), center[1] + radius * angle.sin()]
    }).collect()
}
fn line(from: [f64; 2], step: [f64; 2], steps: u32) -> Vec<[f64; 2]> {
    (1..=steps).map(|i| [from[0] + step[0] * f64::from(i), from[1] + step[1] * f64::from(i)]).collect()
}

#[test]
fn an_unpinned_ik_drag_poses_the_chain_and_the_segment_beyond_it_as_today() {
    // Joint 1 (handle 22) ends a two-bone chain; segment 33 hangs beyond it and keeps its world angle.
    let end = Reference::new(UNPINNED).joint(1, 1);
    let path = arc([300.0, 150.0], 130.0, (end[1] - 150.0).atan2(end[0] - 300.0), 2.4, 12);
    let (mut core, mut reference) = pose_drag(UNPINNED, 1, 1, None, &path, Modifiers::NONE, Modifiers::NONE);
    assert_eq!(joint_of(&mut core.documents, 1, 2), reference.joint(1, 2));
}

#[test]
fn a_pinned_ik_drag_moves_the_target_as_today() {
    let end = Reference::new(PINNED).joint(1, 1);
    pose_drag(PINNED, 1, 1, None, &line(end, [-4.0, 3.0], 10), Modifiers::NONE, Modifiers::NONE);
}

#[test]
fn an_ik_drag_with_followers_and_static_parts_beyond_the_chain_matches_today() {
    let end = Reference::new(FOLLOWERS).joint(1, 2);
    pose_drag(FOLLOWERS, 1, 2, None, &line(end, [5.0, -2.0], 10), Modifiers::NONE, Modifiers::NONE);
}

#[test]
fn a_plain_joint_drag_a_ctrl_stretch_and_a_shift_pose_match_today() {
    let end = Reference::new(STARTUP).joint(1, 3);
    let path = line(end, [6.0, 4.0], 8);
    pose_drag(STARTUP, 1, 3, None, &path, Modifiers::NONE, Modifiers::NONE);
    // Ctrl at the press waits for travel, then stretches on every move it is held.
    pose_drag(STARTUP, 1, 3, None, &path, Modifiers::CTRL, Modifiers::CTRL);
    // Shift held after the press is the alternate pose.
    pose_drag(STARTUP, 1, 3, None, &path, Modifiers::NONE, Modifiers::SHIFT);
}

#[test]
fn a_press_on_a_segments_body_poses_its_joint_without_a_jump() {
    let mut probe = Reference::new(STARTUP);
    let (from, to) = (probe.joint(1, 2), probe.joint(1, 3));
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    let (mut core, _) = pose_drag(STARTUP, 1, 3, Some(middle), &[middle], Modifiers::NONE, Modifiers::NONE);
    // A move that does not travel leaves the joint where it was, not under the pointer.
    let shown = joint_of(&mut core.documents, 1, 3);
    assert!((shown[0] - to[0]).abs() < 1e-6 && (shown[1] - to[1]).abs() < 1e-6, "{shown:?} != {to:?}");
    pose_drag(STARTUP, 1, 3, Some(middle), &line(middle, [3.0, -5.0], 6), Modifiers::NONE, Modifiers::NONE);
}

#[test]
fn a_static_joint_only_selects_and_a_drag_from_it_changes_nothing() {
    // Segment 12 (joint 1) of the followers figure is static: its endpoint only selects.
    let (mut core, progress) = opened(FOLLOWERS);
    let mut reference = Reference::new(FOLLOWERS);
    let at = reference.joint(1, 1);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let (before, depth) = (records(&core), undo_depth(&core));
    let still = reference.frame();
    press(&mut core, &progress, at, Modifiers::NONE);
    assert_eq!(selection(&core), (vec![1], 1), "the static joint is selected");
    for to in line(at, [6.0, 6.0], 5) {
        pointer(&mut core, PointerPhase::Move, to, Modifiers::NONE);
        assert_eq!(frame(&core), still, "nothing is posed");
    }
    reference.call("select", &select_args(1, 1, false, false));
    release(&mut core, &progress, &reference, [at[0] + 30.0, at[1] + 30.0], Modifiers::NONE, 0, depth);
    assert_eq!(records(&core), before);
}

#[test]
fn shift_on_a_joint_toggles_the_figure_and_ctrl_click_on_an_origin_toggles_it() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let (joint, origin) = (reference.joint(1, 3), reference.joint(1, -1));
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    // Shift on a joint of the selected figure takes the figure out of the selection, and drags nothing.
    press(&mut core, &progress, joint, Modifiers::SHIFT);
    assert_eq!(selection(&core).0, Vec::<u32>::new());
    for to in line(joint, [5.0, 5.0], 4) { pointer(&mut core, PointerPhase::Move, to, Modifiers::SHIFT); }
    reference.call("select", &select_args(1, -1, true, false));
    release(&mut core, &progress, &reference, [joint[0] + 20.0, joint[1] + 20.0], Modifiers::SHIFT, 0, depth);
    // Ctrl on an origin waits: a release where it was pressed toggles the figure back in.
    press(&mut core, &progress, origin, Modifiers::CTRL);
    assert_eq!(selection(&core).0, Vec::<u32>::new(), "nothing changes until the press is known");
    reference.call("select", &select_args(1, -1, true, false));
    release(&mut core, &progress, &reference, origin, Modifiers::CTRL, 0, depth);
    assert_eq!(selection(&core).0, vec![1]);
}

/// A figure's origin dragged along `path`: today's calls `select(uid, -1, {add: selected})`,
/// `beginTranslationDrag("Move connected figures")`, then on every move `moveSelection(dx, dy, {fromStart, movePins})`
/// (Ctrl at the press locks the first axis travelled), `commitDrag`. Every figure joined to it, and every other figure
/// selected, is where the session puts it on every move.
#[allow(clippy::too_many_arguments)]
fn origin_drag(bytes: &[u8], uid: u32, selected: &[u32], path: &[[f64; 2]], held: Modifiers, moving: Modifiers, follows: &[u32], rigid: bool) -> Core {
    let (mut core, progress) = opened(bytes);
    let mut reference = Reference::new(bytes);
    let at = reference.joint(uid, -1);
    let before: Vec<[f64; 2]> = follows.iter().map(|&uid| reference.joint(uid, -1)).collect();
    if !selected.is_empty() { preselect(&mut core, &progress, &mut reference, selected); }
    let was = selection(&core).0;
    let depth = undo_depth(&core);
    let start = press(&mut core, &progress, at, held);
    let waits = held.contains(Modifiers::CTRL) || held.contains(Modifiers::SHIFT);
    let begin = |reference: &mut Reference| {
        reference.call("select", &select_args(uid, -1, false, was.contains(&uid)));
        reference.call("beginTranslationDrag", &[Value::str("Move connected figures")]);
    };
    if !waits { begin(&mut reference); }
    let mut axis = None;
    for (step, &to) in path.iter().enumerate() {
        let p = pointer(&mut core, PointerPhase::Move, to, moving);
        if waits && step == 0 { begin(&mut reference); }
        let (dx, dy) = (p[0] - start[0], p[1] - start[1]);
        if held.contains(Modifiers::CTRL) && axis.is_none() && dx.hypot(dy) > 0.5 { axis = Some(dx.abs() >= dy.abs()); }
        let delta = [if axis == Some(false) { 0.0 } else { dx }, if axis == Some(true) { 0.0 } else { dy }];
        reference.call("moveSelection", &[num(delta[0]), num(delta[1]), move_options(moving.contains(Modifiers::SHIFT))]);
        assert_eq!(frame(&core), reference.frame(), "move {step}: the stage's frame is the session's moved frame");
        for (&follower, origin) in follows.iter().zip(&before) {
            let shown = joint_of(&mut core.documents, follower, -1);
            assert_eq!(shown, reference.joint(follower, -1), "move {step}: figure {follower} follows on the move");
            assert!(!rigid || (shown[0] - origin[0] - delta[0]).abs() < 1e-9 && (shown[1] - origin[1] - delta[1]).abs() < 1e-9, "move {step}: figure {follower} moved with the root");
        }
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, *path.last().unwrap(), moving, 1, depth);
    core
}

#[test]
fn dragging_the_root_of_a_figure_with_joined_figures_moves_them_all_on_every_move() {
    origin_drag(JOINED, 1, &[], &line([200.0, 170.0], [7.0, 3.0], 8), Modifiers::NONE, Modifiers::NONE, &[2, 3], true);
}

#[test]
fn dragging_the_root_of_a_figure_with_pinned_ik_solves_the_limb_on_every_move() {
    let path = line([300.0, 150.0], [4.0, 2.0], 8);
    origin_drag(PINNED, 1, &[], &path, Modifiers::NONE, Modifiers::NONE, &[], false);
    // Shift carries the pinned targets along.
    origin_drag(PINNED, 1, &[], &path, Modifiers::NONE, Modifiers::SHIFT, &[], false);
}

#[test]
fn dragging_a_root_with_joined_ik_figures_matches_today() {
    // Figure 2 hangs from figure 1 and its pinned limb is solved again as figure 1 moves: it follows, not rigidly.
    origin_drag(IK_JOINED, 1, &[], &line([300.0, 150.0], [-3.0, 5.0], 8), Modifiers::NONE, Modifiers::NONE, &[2], false);
}

#[test]
fn ctrl_locks_a_figure_move_to_its_first_axis() {
    // The first move is past the slop (3 points) at any zoom the fitted stage has.
    let path = [[488.0, 282.0], [490.0, 284.0], [500.0, 300.0], [505.0, 330.0]];
    let core = origin_drag(STARTUP, 1, &[], &path, Modifiers::CTRL, Modifiers::CTRL, &[], true);
    let root = core.documents.active().unwrap().frame_records().unwrap().path(&["objects"]).unwrap().item(0).unwrap().get("root_y").and_then(Value::as_f64);
    assert_eq!(root, Some(280.0), "locked to the horizontal axis it first travelled");
}

#[test]
fn dragging_one_of_several_selected_figures_moves_the_selection() {
    origin_drag(CAMERA_FIGURES, 2, &[1, 2], &line([320.0, 170.0], [5.0, -4.0], 8), Modifiers::NONE, Modifiers::NONE, &[1, 2], true);
}

#[test]
fn alt_on_a_joint_rotates_and_scales_the_figure_about_it() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let at = reference.joint(1, 3);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    let start = press(&mut core, &progress, at, Modifiers::ALT);
    reference.call("select", &select_args(1, 3, false, true));
    reference.call("beginFigureHandleDrag", &[num(start[0]), num(start[1]), object(&[("rotate", Value::Bool(true)), ("scale", Value::Bool(true)), ("joint", num(3.0))])]);
    let held = [Modifiers::ALT, Modifiers::ALT, Modifiers::CTRL, Modifiers::SHIFT];
    for (step, to) in line(at, [4.0, -6.0], 8).into_iter().enumerate() {
        let modifiers = held[step % held.len()];
        let p = pointer(&mut core, PointerPhase::Move, to, modifiers);
        reference.call("transformFigureHandle", &[num(p[0]), num(p[1]), object(&[("ctrlKey", Value::Bool(modifiers.contains(Modifiers::CTRL))), ("shiftKey", Value::Bool(modifiers.contains(Modifiers::SHIFT)))])]);
        assert_eq!(frame(&core), reference.frame(), "move {step}");
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, [at[0] + 32.0, at[1] - 48.0], Modifiers::NONE, 1, depth);
}

#[test]
fn alt_on_an_origin_drags_a_duplicate_once_the_pointer_travels() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let at = reference.joint(1, -1);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    let start = press(&mut core, &progress, at, Modifiers::ALT);
    reference.call("select", &select_args(1, -1, false, true));
    // Inside the slop nothing is inserted.
    pointer(&mut core, PointerPhase::Move, [at[0] + 1.0, at[1] + 1.0], Modifiers::ALT);
    assert_eq!(frame(&core), reference.frame());
    for (step, to) in line(at, [6.0, 2.0], 6).into_iter().enumerate() {
        let p = pointer(&mut core, PointerPhase::Move, to, Modifiers::ALT);
        if step == 0 {
            reference.call("select", &select_args(1, -1, false, true));
            reference.call("beginDuplicateDrag", &[object(&[("pasteMode", Value::str("instance"))])]);
        }
        reference.call("moveSelection", &[num(p[0] - start[0]), num(p[1] - start[1]), move_options(false)]);
        assert_eq!(frame(&core), reference.frame(), "move {step}");
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, [at[0] + 36.0, at[1] + 12.0], Modifiers::ALT, 1, depth);
}

fn key(core: &mut Core, name: &str, down: bool) {
    if down {
        send(core, Command::KeyPressed { chord: styk_core::text_entry::Chord::new(name, false, false, false), repeat: false, prevented: false });
    } else {
        send(core, Command::KeyReleased { key: name.into(), cancelled: false });
    }
}

#[test]
fn holding_capslock_poses_the_joint_alone_and_releasing_it_does_not() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let at = reference.joint(1, 2);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    let start = press(&mut core, &progress, at, Modifiers::NONE);
    let zoom = zoom(&core);
    reference.call("select", &select_args(1, 2, false, false));
    reference.call("beginDrag", &[Value::str("Pose joint")]);
    for (step, to) in line(at, [5.0, 3.0], 6).into_iter().enumerate() {
        // CapsLock goes down after the second move and up after the fourth (`isolate-hold`).
        if step == 2 { key(&mut core, "CapsLock", true); }
        if step == 4 { key(&mut core, "CapsLock", false); }
        let p = pointer(&mut core, PointerPhase::Move, to, Modifiers::NONE);
        let mut options = pose_options(zoom, start, Modifiers::NONE);
        options.make_obj().unwrap().set("isolate", Value::Bool((2..4).contains(&step)));
        reference.call("poseJoint", &[num(p[0]), num(p[1]), options]);
        assert_eq!(frame(&core), reference.frame(), "move {step}");
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, [at[0] + 30.0, at[1] + 18.0], Modifiers::NONE, 1, depth);
}

#[test]
fn holding_r_drags_a_joints_handle_position_instead_of_posing_it() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let at = reference.joint(1, 3);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    key(&mut core, "KeyR", true);
    press(&mut core, &progress, at, Modifiers::NONE);
    reference.call("select", &select_args(1, 3, false, false));
    reference.call("beginHandleEditDrag", &[object(&[("bend", Value::Bool(false))])]);
    for (step, to) in line(at, [-3.0, 4.0], 6).into_iter().enumerate() {
        let p = pointer(&mut core, PointerPhase::Move, to, Modifiers::NONE);
        reference.call("editHandlePosition", &[num(p[0]), num(p[1]), object(&[("bend", Value::Bool(false))])]);
        assert_eq!(frame(&core), reference.frame(), "move {step}");
    }
    reference.call("commitDrag", &[]);
    release(&mut core, &progress, &reference, [at[0] - 18.0, at[1] + 24.0], Modifiers::NONE, 1, depth);
    key(&mut core, "KeyR", false);
}

// ---------------------------------------------------------------------------------------------------------------------
// Fingers and pens (`styk_core::stage::touch`): the same drags from touch input, with no keyboard.

use styk_core::stage::input::PointerKind;
use styk_core::stage::touch::{Device, Modifier, Press as DockPress};

/// The stage point the view on show puts a document point at.
fn on_stage(core: &Core, at: [f64; 2]) -> [f64; 2] {
    let stage = core.stage().unwrap();
    stage.view().unwrap().document_to_stage(at, stage.canvas().unwrap(), None)
}
/// The document point the tools read for a stage point.
fn in_document(core: &Core, at: [f64; 2]) -> [f64; 2] { core.stage().unwrap().stage_to_document(at).unwrap() }

/// One event of a finger or a pen at a stage point, `time` in ms; returns the document point the tools read.
fn touch(core: &mut Core, kind: PointerKind, id: u32, phase: PointerPhase, at: [f64; 2], time: u64) -> [f64; 2] {
    send(core, Command::Stage(Event::Pointer(Pointer { id, phase, point: at, button: Button::Left, modifiers: Modifiers::NONE, kind, time })));
    in_document(core, at)
}
fn finger(core: &mut Core, id: u32, phase: PointerPhase, at: [f64; 2], time: u64) -> [f64; 2] { touch(core, PointerKind::Finger, id, phase, at, time) }
fn plus(a: [f64; 2], d: [f64; 2]) -> [f64; 2] { [a[0] + d[0], a[1] + d[1]] }

/// A tap of two (or three) fingers on empty canvas, lifted together quickly.
fn multi_tap(core: &mut Core, progress: &Progress, fingers: u32, time: u64) {
    for id in 0..fingers { finger(core, 10 + id, PointerPhase::Down, [12.0 + 40.0 * f64::from(id), 12.0], time + u64::from(id) * 10); }
    for id in 0..fingers { finger(core, 10 + id, PointerPhase::Up, [12.0 + 40.0 * f64::from(id), 12.0], time + 100 + u64::from(id) * 10); }
    settle(core, progress);
}

#[test]
fn a_finger_tap_on_a_joint_selects_it_and_moves_nothing_and_a_pen_wobbles_less() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let joint = on_stage(&core, reference.joint(1, 3));
    let (before, depth) = (records(&core), undo_depth(&core));
    finger(&mut core, 1, PointerPhase::Down, joint, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    assert_eq!(selection(&core), (vec![1], 3), "the tap selects the joint");
    // A fingertip wobbles: 6 and 5 points is inside its 10, so the joint stays and the release changes nothing.
    finger(&mut core, 1, PointerPhase::Move, plus(joint, [6.0, 5.0]), 40);
    finger(&mut core, 1, PointerPhase::Up, plus(joint, [6.0, 5.0]), 80);
    settle(&mut core, &progress);
    assert_eq!(records(&core), before, "a finger's tap never nudges a joint");
    assert_eq!(undo_depth(&core), depth, "and makes no history entry");
    // A pen's slop is 5 points: the same travel poses the joint, one entry.
    touch(&mut core, PointerKind::Pen, 2, PointerPhase::Down, joint, 200);
    until(&mut core, &progress, |c| !c.tools_pending());
    touch(&mut core, PointerKind::Pen, 2, PointerPhase::Move, plus(joint, [6.0, 5.0]), 240);
    touch(&mut core, PointerKind::Pen, 2, PointerPhase::Up, plus(joint, [6.0, 5.0]), 280);
    settle(&mut core, &progress);
    assert_ne!(records(&core), before, "past a pen's slop the drag poses");
    assert_eq!(undo_depth(&core), depth + 1);
}

#[test]
fn moving_a_whole_figure_with_a_finger_is_one_entry() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let root = reference.joint(1, -1);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    let origin = on_stage(&core, root);
    let start = finger(&mut core, 1, PointerPhase::Down, origin, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    reference.call("select", &select_args(1, -1, false, true));
    reference.call("beginTranslationDrag", &[Value::str("Move connected figures")]);
    // Inside the slop nothing moves; past it every move is the session's `moveSelection` from the press.
    finger(&mut core, 1, PointerPhase::Move, plus(origin, [4.0, 3.0]), 20);
    assert_eq!(frame(&core), reference.frame(), "inside the fingertip's slop the figure stays");
    for step in 1..=6u32 {
        let p = finger(&mut core, 1, PointerPhase::Move, plus(origin, [10.0 * f64::from(step), 6.0 * f64::from(step)]), 20 + 16 * u64::from(step));
        reference.call("moveSelection", &[num(p[0] - start[0]), num(p[1] - start[1]), move_options(false)]);
        assert_eq!(frame(&core), reference.frame(), "move {step}");
    }
    finger(&mut core, 1, PointerPhase::Up, plus(origin, [60.0, 36.0]), 200);
    reference.call("commitDrag", &[]);
    settle(&mut core, &progress);
    assert_eq!(records(&core), reference.records());
    assert_eq!(undo_depth(&core), depth + 1, "the whole move is one history entry");
}

#[test]
fn stretching_a_segment_with_the_docks_stretch_or_a_second_finger_is_one_entry() {
    for second_finger in [false, true] {
        let (mut core, progress) = opened(STARTUP);
        let mut reference = Reference::new(STARTUP);
        let at = reference.joint(1, 3);
        preselect(&mut core, &progress, &mut reference, &[1]);
        let depth = undo_depth(&core);
        // The visible way: the dock's Stretch, latched by a tap (Ctrl for a finger).
        if !second_finger {
            send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Stretch, press: DockPress::Toggle }));
            assert_eq!(core.touch().dock().active(), [Modifier::Stretch]);
        }
        let joint = on_stage(&core, at);
        let start = finger(&mut core, 1, PointerPhase::Down, joint, 0);
        until(&mut core, &progress, |c| !c.tools_pending());
        let zoom = zoom(&core);
        reference.call("select", &select_args(1, 3, false, false));
        reference.call("beginDrag", &[Value::str("Pose joint")]);
        for step in 1..=8u32 {
            // The fast way: a second finger lands on the canvas after the third move and rests there.
            if second_finger && step == 4 { finger(&mut core, 2, PointerPhase::Down, [12.0, 12.0], 100); }
            let stretching = !second_finger || step >= 4;
            let p = finger(&mut core, 1, PointerPhase::Move, plus(joint, [12.0 * f64::from(step), -5.0 * f64::from(step)]), 20 + 16 * u64::from(step));
            reference.call("poseJoint", &[num(p[0]), num(p[1]), pose_options(zoom, start, if stretching { Modifiers::CTRL } else { Modifiers::NONE })]);
            assert_eq!(frame(&core), reference.frame(), "move {step} (second finger: {second_finger})");
        }
        finger(&mut core, 1, PointerPhase::Up, plus(joint, [96.0, -40.0]), 300);
        if second_finger { finger(&mut core, 2, PointerPhase::Up, [12.0, 12.0], 320); }
        reference.call("commitDrag", &[]);
        settle(&mut core, &progress);
        assert_eq!(records(&core), reference.records(), "the segment's length followed the finger");
        assert_eq!(undo_depth(&core), depth + 1, "the stretch is one history entry");
    }
}

#[test]
fn two_fingers_on_a_figure_turn_and_scale_it_as_one_entry_and_the_pinch_leaves_the_view() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let root = reference.joint(1, -1);
    let hand = reference.joint(1, 3);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let (before, depth) = (records(&core), undo_depth(&core));
    let view = core.stage().unwrap().view();
    // The first finger on the figure's origin, the second 80 points to its right.
    let a = on_stage(&core, root);
    finger(&mut core, 1, PointerPhase::Down, a, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    let b0 = plus(a, [80.0, 0.0]);
    finger(&mut core, 2, PointerPhase::Down, b0, 60);
    // The second finger swings a quarter turn about the first and the line grows by half.
    for step in 1..=6u32 {
        let angle = std::f64::consts::FRAC_PI_2 * f64::from(step) / 6.0;
        let length = 80.0 * (1.0 + 0.5 * f64::from(step) / 6.0);
        finger(&mut core, 2, PointerPhase::Move, plus(a, [length * angle.cos(), length * angle.sin()]), 60 + 20 * u64::from(step));
        // The front end's pinch recognizer sees the same fingers: the view stays.
        send(&mut core, Command::Stage(Event::Zoom { factor: 1.1, at: a }));
    }
    assert_eq!(core.stage().unwrap().view(), view, "the fingers steer the figure, not the view");
    finger(&mut core, 2, PointerPhase::Up, plus(a, [0.0, 120.0]), 300);
    finger(&mut core, 1, PointerPhase::Up, a, 320);
    settle(&mut core, &progress);
    assert_eq!(undo_depth(&core), depth + 1, "the turn is one history entry");
    // The figure turned a quarter about its origin and grew by half: its joint is where the turn and the scale put it.
    let (moved_root, moved_hand) = (joint_of(&mut core.documents, 1, -1), joint_of(&mut core.documents, 1, 3));
    let (was, now) = ([hand[0] - root[0], hand[1] - root[1]], [moved_hand[0] - moved_root[0], moved_hand[1] - moved_root[1]]);
    let turn = now[1].atan2(now[0]) - was[1].atan2(was[0]);
    let turn = turn.sin().atan2(turn.cos());
    let scale = now[0].hypot(now[1]) / was[0].hypot(was[1]);
    assert!((turn - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "turned {turn} radians");
    assert!((scale - 1.5).abs() < 1e-6, "scaled by {scale}");
    // Undo takes the whole turn back.
    send(&mut core, Command::Run(styk_core::commands::CommandId::Undo));
    settle(&mut core, &progress);
    assert_eq!(records(&core), before);
}

#[test]
fn two_fingers_undo_and_three_redo_but_never_during_a_stroke() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let (before, depth) = (records(&core), undo_depth(&core));
    // An edit to undo: a finger moves the figure.
    let origin = on_stage(&core, reference.joint(1, -1));
    finger(&mut core, 1, PointerPhase::Down, origin, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    finger(&mut core, 1, PointerPhase::Move, plus(origin, [40.0, 0.0]), 40);
    finger(&mut core, 1, PointerPhase::Up, plus(origin, [40.0, 0.0]), 60);
    settle(&mut core, &progress);
    let moved = records(&core);
    assert_eq!(undo_depth(&core), depth + 1);
    multi_tap(&mut core, &progress, 2, 1000);
    assert_eq!((records(&core), undo_depth(&core)), (before.clone(), depth), "two fingers undo");
    multi_tap(&mut core, &progress, 3, 2000);
    assert_eq!((records(&core), undo_depth(&core)), (moved.clone(), depth + 1), "three fingers redo");
    // Fingers that wander are no tap.
    finger(&mut core, 10, PointerPhase::Down, [12.0, 12.0], 3000);
    finger(&mut core, 11, PointerPhase::Down, [52.0, 12.0], 3010);
    finger(&mut core, 11, PointerPhase::Move, [120.0, 12.0], 3050);
    finger(&mut core, 10, PointerPhase::Up, [12.0, 12.0], 3100);
    finger(&mut core, 11, PointerPhase::Up, [120.0, 12.0], 3110);
    settle(&mut core, &progress);
    assert_eq!(undo_depth(&core), depth + 1, "a pinch is not a tap");
    // In Draw, a pen's stroke is down: the fingers' tap neither undoes nor takes the pen's stroke back.
    send(&mut core, Command::Dock(styk_core::dock::Event::Workspace(styk_core::layout::Workspace::Draw)));
    let centre = on_stage(&core, [480.0, 270.0]);
    touch(&mut core, PointerKind::Pen, 5, PointerPhase::Down, centre, 4000);
    touch(&mut core, PointerKind::Pen, 5, PointerPhase::Move, plus(centre, [30.0, 10.0]), 4020);
    assert!(core.draw().busy(), "the pen's stroke is down");
    let drawing = undo_depth(&core);
    multi_tap(&mut core, &progress, 2, 4100);
    assert_eq!(undo_depth(&core), drawing, "no undo during a stroke");
    assert!(core.draw().busy(), "and the pen's stroke goes on");
    touch(&mut core, PointerKind::Pen, 5, PointerPhase::Up, plus(centre, [60.0, 20.0]), 4300);
    until(&mut core, &progress, |c| !c.draw().busy());
    send(&mut core, Command::Wake { now: 0 });
    settle(&mut core, &progress);
    let drawn = undo_depth(&core);
    assert_eq!(drawn, drawing + 1, "the stroke is one entry");
    multi_tap(&mut core, &progress, 2, 5000);
    assert_eq!(undo_depth(&core), drawn - 1, "after the stroke two fingers undo it");
    // Settings › Gestures turns the taps off (a front-end preference the core acts on): two fingers then do nothing.
    let gesture = |on| Command::Settings(styk_core::settings::Event::Set { id: styk_core::settings::SettingId::GestureMultiTap, value: Value::Bool(on), now: 0 });
    send(&mut core, gesture(false));
    multi_tap(&mut core, &progress, 2, 6000);
    assert_eq!(undo_depth(&core), drawn - 1, "the taps are off");
    send(&mut core, gesture(true));
    multi_tap(&mut core, &progress, 2, 7000);
    assert_eq!(undo_depth(&core), drawn - 2, "and on again");
}

#[test]
fn the_docks_add_reaches_a_press_as_shift_and_a_held_finger_adds_one_touch_at_a_time() {
    let (mut core, progress) = opened(CAMERA_FIGURES);
    let mut reference = Reference::new(CAMERA_FIGURES);
    let (one, two) = (on_stage(&core, reference.joint(1, -1)), on_stage(&core, reference.joint(2, -1)));
    preselect(&mut core, &progress, &mut reference, &[1]);
    // The dock's Add is Shift: a tap on another figure adds it to the selection, as Shift and a click do.
    send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Add, press: DockPress::Down(0) }));
    send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Add, press: DockPress::Up(100) }));
    assert!(core.touch().dock().latched(Modifier::Add));
    finger(&mut core, 1, PointerPhase::Down, two, 200);
    until(&mut core, &progress, |c| !c.tools_pending());
    finger(&mut core, 1, PointerPhase::Up, two, 240);
    settle(&mut core, &progress);
    let mut chosen = selection(&core).0; chosen.sort_unstable();
    assert_eq!(chosen, [1, 2], "the dock's Add added the figure");
    // Shift on a press of a joint toggles its figure at once, as the keyboard's Shift does: the drag reads the dock's key.
    let records_before = records(&core);
    let joint = on_stage(&core, reference.joint(2, 0));
    finger(&mut core, 1, PointerPhase::Down, joint, 400);
    until(&mut core, &progress, |c| !c.tools_pending());
    finger(&mut core, 1, PointerPhase::Move, plus(joint, [30.0, 0.0]), 420);
    finger(&mut core, 1, PointerPhase::Up, plus(joint, [30.0, 0.0]), 440);
    settle(&mut core, &progress);
    assert_eq!(selection(&core).0, [1], "Shift on a joint took its figure out of the selection instead of posing it");
    assert_eq!(records(&core), records_before);
    send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Add, press: DockPress::Toggle }));
    // Without the dock: a finger held on a figure, and a tap of another finger on a second figure adds it.
    finger(&mut core, 1, PointerPhase::Down, one, 1000);
    until(&mut core, &progress, |c| !c.tools_pending());
    finger(&mut core, 2, PointerPhase::Down, two, 1500);
    finger(&mut core, 2, PointerPhase::Up, two, 1540);
    settle(&mut core, &progress);
    finger(&mut core, 1, PointerPhase::Up, one, 1800);
    settle(&mut core, &progress);
    let mut chosen = selection(&core).0; chosen.sort_unstable();
    assert_eq!(chosen, [1, 2], "the held finger's selection gained the tapped figure");
    assert_eq!(records(&core), records_before, "selecting changed nothing in the document");
}

#[test]
fn empty_canvas_pinch_keeps_the_selection_even_if_picking_beats_the_second_finger() {
    for fast_pick in [true, false] {
        let (mut core, progress) = opened(STARTUP);
        let mut reference = Reference::new(STARTUP);
        preselect(&mut core, &progress, &mut reference, &[1]);
        let (selected, history) = (selection(&core), undo_depth(&core));
        let a = [12.0, 12.0];
        let b = [76.0, 12.0];
        finger(&mut core, 1, PointerPhase::Down, a, 0);
        if fast_pick { until(&mut core, &progress, |c| !c.tools_pending()); }
        finger(&mut core, 2, PointerPhase::Down, b, 48);
        finger(&mut core, 2, PointerPhase::Move, [146.0, 12.0], 80);
        finger(&mut core, 2, PointerPhase::Up, [146.0, 12.0], 110);
        finger(&mut core, 1, PointerPhase::Up, a, 120);
        settle(&mut core, &progress);
        assert_eq!(selection(&core), selected, "the first touch of a pinch cannot erase the selected figure");
        assert_eq!(undo_depth(&core), history);
        // The same press released alone is still an intentional deselection.
        finger(&mut core, 3, PointerPhase::Down, a, 600);
        if fast_pick { until(&mut core, &progress, |c| !c.tools_pending()); }
        finger(&mut core, 3, PointerPhase::Up, a, 670);
        settle(&mut core, &progress);
        assert!(selection(&core).0.is_empty(), "a plain empty tap clears the figure");
        assert_eq!(undo_depth(&core), history);
    }
}

#[test]
fn a_finger_drags_a_box_that_selects_the_figures_in_it() {
    let (mut core, progress) = opened(CAMERA_FIGURES);
    let mut reference = Reference::new(CAMERA_FIGURES);
    let (one, two) = (on_stage(&core, reference.joint(1, -1)), on_stage(&core, reference.joint(2, -1)));
    let depth = undo_depth(&core);
    let corner = [2.0, 2.0];
    let far = [one[0].max(two[0]) + 30.0, one[1].max(two[1]) + 30.0];
    finger(&mut core, 1, PointerPhase::Down, corner, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    for step in 1..=5u32 {
        let t = f64::from(step) / 5.0;
        finger(&mut core, 1, PointerPhase::Move, [corner[0] + (far[0] - corner[0]) * t, corner[1] + (far[1] - corner[1]) * t], 20 * u64::from(step));
    }
    finger(&mut core, 1, PointerPhase::Up, far, 140);
    settle(&mut core, &progress);
    let mut chosen = selection(&core).0; chosen.sort_unstable();
    assert_eq!(chosen, [1, 2], "the box took both figures");
    assert_eq!(undo_depth(&core), depth, "selecting is no history entry");
}

#[test]
fn a_long_press_undoes_what_its_press_began_then_opens_the_menu() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let (before, depth) = (records(&core), undo_depth(&core));
    let joint = on_stage(&core, reference.joint(1, 3));
    finger(&mut core, 1, PointerPhase::Down, joint, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    // The finger drifted past its slop before the hold fired: the joint moved a little.
    finger(&mut core, 1, PointerPhase::Move, plus(joint, [12.0, 0.0]), 100);
    assert_ne!(frame(&core), Reference::new(STARTUP).frame(), "the drag posed the joint");
    send(&mut core, Command::Stage(Event::ContextMenu { point: plus(joint, [12.0, 0.0]), window: plus(joint, [12.0, 0.0]) }));
    until(&mut core, &progress, |c| !c.tools_pending() && !c.overlays().menus().is_empty());
    finger(&mut core, 1, PointerPhase::Move, plus(joint, [60.0, 0.0]), 600);
    finger(&mut core, 1, PointerPhase::Up, plus(joint, [60.0, 0.0]), 700);
    settle(&mut core, &progress);
    assert_eq!(records(&core), before, "the hold undid the drag, and the finger after it moves nothing");
    assert_eq!(undo_depth(&core), depth);
}

#[test]
fn a_finger_in_draw_follows_draw_with_a_finger_and_pans_when_it_does_not_draw() {
    use styk_core::settings::{Event as Set, SettingId};
    let (mut core, progress) = opened(STARTUP);
    send(&mut core, Command::Stage(Event::Device(Device { coarse: true, width: 844.0, height: 390.0 })));
    assert!(core.touch_active(), "a coarse pointer turns the touch interface on");
    assert_eq!(core.form_factor().form, styk_core::stage::touch::Form::Phone);
    send(&mut core, Command::Dock(styk_core::dock::Event::Workspace(styk_core::layout::Workspace::Draw)));
    send(&mut core, Command::Settings(Set::Set { id: SettingId::FingerDraw, value: Value::str("never"), now: 0 }));
    let (before, depth) = (records(&core), undo_depth(&core));
    let view = core.stage().unwrap().view().unwrap();
    let centre = on_stage(&core, [480.0, 270.0]);
    finger(&mut core, 1, PointerPhase::Down, centre, 0);
    finger(&mut core, 1, PointerPhase::Move, plus(centre, [40.0, 20.0]), 20);
    assert!(!core.draw().busy(), "Draw with a finger: Never ignores a finger");
    finger(&mut core, 1, PointerPhase::Up, plus(centre, [40.0, 20.0]), 40);
    settle(&mut core, &progress);
    assert_eq!((records(&core), undo_depth(&core)), (before, depth), "nothing was drawn");
    let pan = core.stage().unwrap().view().unwrap().pan;
    assert!((pan[0] - view.pan[0] - 40.0).abs() < 1e-9 && (pan[1] - view.pan[1] - 20.0).abs() < 1e-9, "the finger panned the view: {pan:?}");
    // Always: the finger draws.
    send(&mut core, Command::Settings(Set::Set { id: SettingId::FingerDraw, value: Value::str("always"), now: 0 }));
    let centre = on_stage(&core, [480.0, 270.0]);
    finger(&mut core, 2, PointerPhase::Down, centre, 1000);
    finger(&mut core, 2, PointerPhase::Move, plus(centre, [40.0, 20.0]), 1020);
    assert!(core.draw().busy(), "Always draws with a finger");
    finger(&mut core, 2, PointerPhase::Up, plus(centre, [40.0, 20.0]), 1040);
    until(&mut core, &progress, |c| !c.draw().busy());
}

/// A finger's tap at a stage point: down, the pick's answer, up.
fn finger_tap(core: &mut Core, progress: &Progress, at: [f64; 2], time: u64) {
    finger(core, 1, PointerPhase::Down, at, time);
    until(core, progress, |c| !c.tools_pending());
    finger(core, 1, PointerPhase::Up, at, time + 40);
    settle(core, progress);
}
fn between(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] { [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t] }
fn apart(a: [f64; 2], b: [f64; 2]) -> f64 { (b[0] - a[0]).hypot(b[1] - a[1]) }

#[test]
fn a_finger_takes_a_joint_from_a_few_millimetres_off_and_the_nearer_of_two_close_joints() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let joints: Vec<(i32, [f64; 2])> = (0..10).map(|joint| (joint, on_stage(&core, reference.joint(1, joint)))).collect();
    // The two joints nearest each other on the stage, closer than two fingertips' reach.
    let (a, b) = joints.iter().flat_map(|a| joints.iter().map(move |b| (*a, *b)))
        .filter(|(a, b)| a.0 < b.0 && apart(a.1, b.1) > 4.0)
        .min_by(|x, y| apart(x.0.1, x.1.1).total_cmp(&apart(y.0.1, y.1.1))).unwrap();
    assert!(apart(a.1, b.1) < 48.0, "the fixture has two joints within a finger's reach of each other");
    finger_tap(&mut core, &progress, between(a.1, b.1, 0.3), 0);
    assert_eq!(selection(&core).1, i64::from(a.0), "the nearer joint wins");
    finger_tap(&mut core, &progress, between(a.1, b.1, 0.7), 500);
    assert_eq!(selection(&core).1, i64::from(b.0), "the nearer joint wins");
    // The joint farthest from every other, pressed 17 points off (about 2.7 mm at Android's 160 dp an inch), away from its
    // nearest neighbour: a fingertip still takes it.
    let (joint, at, nearest) = joints.iter().map(|&(joint, at)| {
        let nearest = joints.iter().filter(|other| other.0 != joint).map(|other| other.1).min_by(|x, y| apart(at, *x).total_cmp(&apart(at, *y))).unwrap();
        (joint, at, nearest)
    }).max_by(|x, y| apart(x.1, x.2).total_cmp(&apart(y.1, y.2))).unwrap();
    let away = [at[0] - nearest[0], at[1] - nearest[1]];
    let length = away[0].hypot(away[1]);
    let off = [at[0] + away[0] / length * 17.0, at[1] + away[1] / length * 17.0];
    finger_tap(&mut core, &progress, off, 1000);
    assert_eq!(selection(&core).1, i64::from(joint), "a fingertip 17 points off still takes the joint");
}

#[test]
fn the_dock_offers_depth_while_the_selected_figure_has_3d_parts() {
    const SPATIAL: &[u8] = include_bytes!("../../../tests/edit/ik-spatial-free.document.json");
    for (bytes, spatial) in [(SPATIAL, true), (STARTUP, false)] {
        let (mut core, progress) = opened(bytes);
        let mut reference = Reference::new(bytes);
        preselect(&mut core, &progress, &mut reference, &[1]);
        // Any stage event brings the dock up to date.
        send(&mut core, Command::Stage(Event::Device(Device { coarse: true, width: 844.0, height: 390.0 })));
        assert_eq!(core.touch().dock().offered().contains(&Modifier::Depth), spatial, "Depth with 3D parts only");
        if spatial {
            send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Depth, press: DockPress::Toggle }));
            assert!(core.touch().dock().active().contains(&Modifier::Depth), "and it latches like the others");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The stage's editing commands (`styk_core::figures`, `styk_core::actions`) and bend.

use styk_core::actions::Pressed;
use styk_core::commands::CommandId;

fn run(core: &mut Core, progress: &Progress, id: CommandId) -> Vec<Effect> {
    let effects = send(core, Command::Run(id));
    settle(core, progress);
    effects
}
fn objects(core: &Core) -> Vec<Value> { frame(core).get("objects").and_then(Value::as_arr).map(<[Value]>::to_vec).unwrap_or_default() }
fn figure_record(core: &Core, uid: u32) -> Value { objects(core).into_iter().find(|o| o.get("unique_id").and_then(Value::as_f64) == Some(f64::from(uid))).unwrap() }
fn joined_to(core: &Core, uid: u32) -> Option<f64> {
    figure_record(core, uid).get("join").filter(|join| join.truthy()).and_then(|join| join.get("target_object_slot")).and_then(Value::as_f64)
}
fn select_joint(core: &mut Core, progress: &Progress, reference: &mut Reference, uid: u32, joint: i32) {
    let id = core.documents.active().unwrap().id();
    core.documents.call(id, "select", &select_args(uid, joint, false, false), &Value::Null).unwrap().result.unwrap();
    reference.call("select", &select_args(uid, joint, false, false));
    send(core, Command::Wake { now: 0 });
    settle(core, progress);
}
fn undo(core: &mut Core, progress: &Progress) { run(core, progress, CommandId::Undo); }

#[test]
fn join_unjoins_a_joined_figure_and_joins_one_to_the_joint_a_finger_picks_each_one_entry() {
    let (mut core, progress) = opened(JOINED);
    let mut reference = Reference::new(JOINED);
    preselect(&mut core, &progress, &mut reference, &[2]);
    let (before, depth) = (records(&core), undo_depth(&core));
    assert!(joined_to(&core, 2).is_some(), "the fixture's figure 2 hangs from figure 1");
    // Unjoin: Join on a joined figure detaches it at once.
    run(&mut core, &progress, CommandId::JoinFigure);
    assert_eq!(joined_to(&core, 2), None, "figure 2 is on its own");
    assert_eq!(undo_depth(&core), depth + 1, "one history entry");
    undo(&mut core, &progress);
    assert_eq!(records(&core), before, "undo joins it again");
    run(&mut core, &progress, CommandId::JoinFigure);
    // Join: the attach pick begins; Escape ends it, Join again begins it.
    run(&mut core, &progress, CommandId::JoinFigure);
    assert_eq!(core.attaching(), Some(2), "the attach pick is on for figure 2");
    run(&mut core, &progress, CommandId::Cancel);
    assert_eq!(core.attaching(), None, "Escape ends the pick");
    run(&mut core, &progress, CommandId::JoinFigure);
    let detached = undo_depth(&core);
    // A fingertip a little off figure 1's joint 3 picks it.
    let joint = on_stage(&core, reference.joint(1, 3));
    finger(&mut core, 5, PointerPhase::Down, plus(joint, [8.0, 6.0]), 0);
    until(&mut core, &progress, |c| !c.tools_pending() && c.attaching().is_none());
    finger(&mut core, 5, PointerPhase::Up, plus(joint, [8.0, 6.0]), 40);
    settle(&mut core, &progress);
    assert_eq!(joined_to(&core, 2), Some(0.0), "figure 2 hangs from figure 1 (slot 0) again");
    assert!(figure_record(&core, 2).get("join").and_then(|join| join.get("target_handle_id")).and_then(Value::as_f64).is_some(), "at the joint picked");
    assert_eq!(undo_depth(&core), detached + 1, "the join is one history entry");
}

#[test]
fn combine_makes_a_joined_group_one_figure_and_disconnect_makes_a_branch_its_own_each_one_entry() {
    let (mut core, progress) = opened(JOINED);
    let mut reference = Reference::new(JOINED);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let (before, depth) = (records(&core), undo_depth(&core));
    assert_eq!(objects(&core).len(), 3);
    run(&mut core, &progress, CommandId::CombineFigures);
    assert_eq!(objects(&core).len(), 1, "the joined chain is one figure");
    assert_eq!(undo_depth(&core), depth + 1);
    undo(&mut core, &progress);
    assert_eq!(records(&core), before);
    // Disconnect: the selected segment and what hangs from it become a figure of their own.
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    select_joint(&mut core, &progress, &mut reference, 1, 3);
    let (before, depth) = (records(&core), undo_depth(&core));
    run(&mut core, &progress, CommandId::DisconnectSegment);
    assert_eq!(objects(&core).len(), 2, "a new figure");
    assert_eq!(undo_depth(&core), depth + 1);
    undo(&mut core, &progress);
    assert_eq!(records(&core), before);
}

/// One pointer event of the right button (or a finger with the dock's Bend) at a document point.
fn right(core: &mut Core, phase: PointerPhase, at: [f64; 2], modifiers: Modifiers) -> [f64; 2] {
    let stage = core.stage().unwrap();
    let stage_point = stage.view().unwrap().document_to_stage(at, stage.canvas().unwrap(), None);
    let back = stage.stage_to_document(stage_point).unwrap();
    send(core, Command::Stage(Event::Pointer(Pointer { id: 0, phase, point: stage_point, button: Button::Right, modifiers, kind: PointerKind::Mouse, time: 0 })));
    back
}

#[test]
fn a_right_drag_bends_a_joint_as_today_and_a_finger_bends_with_the_docks_bend() {
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    let at = reference.joint(1, 3);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let depth = undo_depth(&core);
    let before = records(&core);
    right(&mut core, PointerPhase::Down, at, Modifiers::NONE);
    until(&mut core, &progress, |c| !c.tools_pending());
    // Inside 4 points nothing changes, not even the selection (a still right press is the menu's).
    right(&mut core, PointerPhase::Move, [at[0] + 0.5, at[1] + 0.5], Modifiers::NONE);
    assert_eq!(records(&core), before);
    let zoom = zoom(&core);
    for (step, to) in line(at, [5.0, -3.0], 6).into_iter().enumerate() {
        let p = right(&mut core, PointerPhase::Move, to, Modifiers::NONE);
        if step == 0 {
            reference.call("select", &select_args(1, 3, false, false));
            reference.call("beginDrag", &[Value::str("Pose joint")]);
        }
        reference.call("bendJoint", &[num(p[0]), num(p[1]), object_of(&[("stretch", Value::Bool(false)), ("isolate", Value::Bool(false)), ("snapTolerance", num(6.0 / zoom)), ("pixel", num(1.0 / zoom))])]);
        assert_eq!(frame(&core), reference.frame(), "move {step}: the bend is today's");
    }
    right(&mut core, PointerPhase::Up, [at[0] + 30.0, at[1] - 18.0], Modifiers::NONE);
    reference.call("commitDrag", &[]);
    settle(&mut core, &progress);
    assert_eq!(records(&core), reference.records());
    assert_eq!(undo_depth(&core), depth + 1, "one history entry");
    // A finger with the dock's Bend latched bends too.
    send(&mut core, Command::Stage(Event::Device(Device { coarse: true, width: 844.0, height: 390.0 })));
    assert!(core.touch().dock().offered().contains(&Modifier::Bend), "Select and pose offers Bend");
    send(&mut core, Command::Stage(Event::Modifier { modifier: Modifier::Bend, press: DockPress::Toggle }));
    let bent = records(&core);
    let joint = on_stage(&core, reference.joint(1, 2));
    finger(&mut core, 1, PointerPhase::Down, joint, 0);
    until(&mut core, &progress, |c| !c.tools_pending());
    for step in 1..=5u32 { finger(&mut core, 1, PointerPhase::Move, plus(joint, [0.0, 8.0 * f64::from(step)]), u64::from(step) * 20); }
    finger(&mut core, 1, PointerPhase::Up, plus(joint, [0.0, 40.0]), 200);
    settle(&mut core, &progress);
    assert_ne!(records(&core), bent, "the finger bent the joint");
    assert_eq!(undo_depth(&core), depth + 2, "one more history entry");
}
fn object_of(fields: &[(&str, Value)]) -> Value { object(fields) }

#[test]
fn segment_values_show_apply_copy_and_paste_with_one_entry_each() {
    use styk_core::figures::Event as Figures;
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    // Without a joint the sheet does not open.
    preselect(&mut core, &progress, &mut reference, &[1]);
    let effects = run(&mut core, &progress, CommandId::SegmentValues);
    assert!(!effects.contains(&Effect::ShellCommand(CommandId::SegmentValues)), "{effects:?}");
    select_joint(&mut core, &progress, &mut reference, 1, 3);
    let effects = run(&mut core, &progress, CommandId::SegmentValues);
    assert!(effects.contains(&Effect::ShellCommand(CommandId::SegmentValues)), "the front end shows its sheet: {effects:?}");
    let values = core.segment_values(false).expect("joint 3's values");
    let depth = undo_depth(&core);
    send(&mut core, Command::Figures(Figures::SetSegmentValues { angle: None, bend: None, length: Some(values.length * 1.5), relative: false }));
    settle(&mut core, &progress);
    let changed = core.segment_values(false).unwrap();
    assert!((changed.length - values.length * 1.5).abs() < 1e-9, "{changed:?}");
    assert_eq!(undo_depth(&core), depth + 1, "one history entry");
    // Copy joint 3's values and paste them on joint 4.
    send(&mut core, Command::Figures(Figures::CopySegmentValues));
    select_joint(&mut core, &progress, &mut reference, 1, 4);
    send(&mut core, Command::Figures(Figures::PasteSegmentValues(None)));
    settle(&mut core, &progress);
    let pasted = core.segment_values(false).unwrap();
    assert!((pasted.length - changed.length).abs() < 1e-9 && (pasted.bend - changed.bend).abs() < 1e-9, "{pasted:?} {changed:?}");
    assert_eq!(undo_depth(&core), depth + 2);
}

#[test]
fn locate_puts_the_joint_where_the_neighbouring_key_has_it_in_one_entry() {
    let (mut core, progress) = opened(JOINED);
    let mut reference = Reference::new(JOINED);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let first = joint_of(&mut core.documents, 1, 3);
    // The second key, its joint 3 posed elsewhere.
    send(&mut core, Command::Stage(Event::Frame(6.0)));
    until(&mut core, &progress, |c| c.documents.active().unwrap().view().is_ok_and(|v| v.tick == 6.0));
    let shown = joint_of(&mut core.documents, 1, 3);
    let joint = on_stage(&core, shown);
    let at = |core: &Core, offset: f64| core.stage().unwrap().stage_to_document(plus(joint, [offset, 0.0])).unwrap();
    let start = at(&core, 0.0);
    pointer(&mut core, PointerPhase::Down, start, Modifiers::NONE);
    until(&mut core, &progress, |c| !c.tools_pending());
    for step in 1..=4 { let to = at(&core, 12.0 * f64::from(step)); pointer(&mut core, PointerPhase::Move, to, Modifiers::NONE); }
    let end = at(&core, 48.0);
    pointer(&mut core, PointerPhase::Up, end, Modifiers::NONE);
    settle(&mut core, &progress);
    assert_ne!(joint_of(&mut core.documents, 1, 3), first, "posed away from the first key's place");
    let depth = undo_depth(&core);
    run(&mut core, &progress, CommandId::LocatePrevious);
    let located = joint_of(&mut core.documents, 1, 3);
    assert!((located[0] - first[0]).abs() < 1e-6 && (located[1] - first[1]).abs() < 1e-6, "the joint is where the first key has it: {located:?} {first:?}");
    assert_eq!(undo_depth(&core), depth + 1, "one history entry");
}

#[test]
fn what_applies_lists_each_kind_of_target_in_the_registrys_order_with_its_enabled_state() {
    let ids = |actions: &[styk_core::actions::Action]| actions.iter().map(|action| action.id).collect::<Vec<_>>();
    let enabled = |actions: &[styk_core::actions::Action], id| actions.iter().find(|action| action.id == id).is_some_and(|action| action.enabled);
    let position = |id: &CommandId| CommandId::ALL.iter().position(|other| other == id).unwrap();
    let (mut core, progress) = opened(JOINED);
    let mut reference = Reference::new(JOINED);
    // A long press on empty canvas: the paste kinds, Select all, the scene's properties, Fit canvas.
    let corner = [6.0, 6.0];
    finger(&mut core, 1, PointerPhase::Down, corner, 0);
    send(&mut core, Command::Stage(Event::ContextMenu { point: corner, window: corner }));
    until(&mut core, &progress, |c| c.stage_actions().is_some());
    finger(&mut core, 1, PointerPhase::Up, corner, 600);
    let actions = core.stage_actions().unwrap().clone();
    assert_eq!(actions.pressed, Pressed::Empty);
    assert!(ids(&actions.actions).contains(&CommandId::SelectAll) && ids(&actions.actions).contains(&CommandId::SceneSettings));
    assert!(!ids(&actions.actions).contains(&CommandId::Delete), "nothing to delete there");
    // Every list is in the registry's order.
    for pressed in [Pressed::Empty, Pressed::Figure { uid: 1 }, Pressed::Joint { uid: 1, joint: 3 }, Pressed::Part { uid: 1, joint: 3 }, Pressed::Several] {
        let list = ids(&core.actions_for(pressed));
        let mut sorted = list.clone();
        sorted.sort_by_key(position);
        assert_eq!(list, sorted, "{pressed:?}");
    }
    // A long press on a joint of figure 2 (joined): it is selected, and the joint's own commands apply.
    let joint = on_stage(&core, reference.joint(2, 1));
    finger(&mut core, 2, PointerPhase::Down, joint, 1000);
    until(&mut core, &progress, |c| !c.tools_pending());
    send(&mut core, Command::Stage(Event::ContextMenu { point: joint, window: joint }));
    until(&mut core, &progress, |c| c.stage_actions().is_some_and(|a| a.pressed != Pressed::Empty));
    finger(&mut core, 2, PointerPhase::Up, joint, 1600);
    let actions = core.stage_actions().unwrap().clone();
    assert_eq!(actions.pressed, Pressed::Joint { uid: 2, joint: 1 });
    let join = actions.actions.iter().find(|action| action.id == CommandId::JoinFigure).unwrap();
    assert_eq!((join.label, join.enabled), ("app.unjoinFigure", true), "a joined figure offers Unjoin");
    for id in [CommandId::DisconnectSegment, CommandId::SegmentValues, CommandId::Copy, CommandId::Delete, CommandId::Mirror, CommandId::CombineFigures] {
        assert!(enabled(&actions.actions, id), "{} applies to a joint of a joined figure", id.id());
    }
    // A figure on its own (selected by its origin): no joint's commands, nothing to combine, Join enabled.
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let figure = core.actions_for(Pressed::Figure { uid: 1 });
    assert!(!ids(&figure).contains(&CommandId::DisconnectSegment) && !ids(&figure).contains(&CommandId::SegmentValues));
    assert!(!enabled(&figure, CommandId::CombineFigures), "nothing joined to combine");
    assert!(!enabled(&figure, CommandId::JoinFigure), "no other figure to join to in this document");
    assert!(enabled(&figure, CommandId::Duplicate) && enabled(&figure, CommandId::EditInBuildMode));
    // Several selected figures: Build edits one figure, so it is shown but not enabled.
    let (mut core, progress) = opened(CAMERA_FIGURES);
    let mut reference = Reference::new(CAMERA_FIGURES);
    preselect(&mut core, &progress, &mut reference, &[1, 2]);
    let several = core.actions_for(Pressed::Several);
    assert!(ids(&several).contains(&CommandId::EditInBuildMode) && !enabled(&several, CommandId::EditInBuildMode));
    assert!(enabled(&several, CommandId::Delete) && enabled(&several, CommandId::Copy));
}

/// The value of the selected joint's Properties row `key` (the number the panel shows).
fn joint_row(core: &Core, key: styk_core::inspector::property::PropertyKey) -> f64 {
    use styk_core::inspector::model::Row;
    fn find(rows: &[Row], key: styk_core::inspector::property::PropertyKey) -> Option<f64> {
        rows.iter().find_map(|row| match row {
            Row::Number(number) if number.key == key => Some(number.value),
            Row::Grid { rows, .. } | Row::Group { rows, .. } => find(rows, key),
            _ => None,
        })
    }
    let model = core.inspector().model().expect("the panel has a model");
    model.sections.iter().find_map(|section| find(&section.rows, key)).expect("the joint's row")
}

#[test]
fn a_joint_drag_names_its_turn_beside_the_finger_with_the_angle_its_properties_show() {
    use styk_core::inspector::property::PropertyKey;
    use styk_core::tools::DragReadout;
    // The phone's gesture label (docs/ANDROID-INTERFACE.md): what the drag under way does and by how much, where the finger is.
    let (mut core, progress) = opened(STARTUP);
    let mut reference = Reference::new(STARTUP);
    preselect(&mut core, &progress, &mut reference, &[1]);
    let handle = reference.joint(1, 3);
    press(&mut core, &progress, handle, Modifiers::NONE);
    assert_eq!(core.readout(), None, "a press that has not left its slop names nothing");
    let mut last = [0.0; 2];
    for to in line(handle, [6.0, 4.0], 8) {
        pointer(&mut core, PointerPhase::Move, to, Modifiers::NONE);
        last = to;
    }
    settle(&mut core, &progress);
    let readout = core.readout().expect("a joint being dragged names its turn");
    assert_eq!(readout.kind, DragReadout::Rotate);
    let angle = joint_row(&core, PropertyKey::JointAngle);
    assert!((readout.value.unwrap() - angle).abs() < 1e-9, "the label's angle {:?} is the Angle row's {angle}", readout.value);
    let stage = core.stage().unwrap();
    let finger = stage.view().unwrap().document_to_stage(last, stage.canvas().unwrap(), None);
    assert!((readout.at[0] - finger[0]).abs() < 1e-6 && (readout.at[1] - finger[1]).abs() < 1e-6, "the label stands at the finger: {:?} != {finger:?}", readout.at);
    // Ctrl held stretches: the label names the joint's length, as its Length row does.
    pointer(&mut core, PointerPhase::Move, [last[0] + 3.0, last[1] + 2.0], Modifiers::CTRL);
    settle(&mut core, &progress);
    let stretch = core.readout().expect("still dragging");
    assert_eq!(stretch.kind, DragReadout::Stretch);
    assert!((stretch.value.unwrap() - joint_row(&core, PropertyKey::JointLength)).abs() < 1e-9);
    pointer(&mut core, PointerPhase::Up, [last[0] + 3.0, last[1] + 2.0], Modifiers::CTRL);
    settle(&mut core, &progress);
    assert_eq!(core.readout(), None, "a released drag names nothing");
}

/// Coincident wrists exercise real picking in both worker orderings: a tap may finish before the pick arrives.
fn overlapping_wrists() -> Vec<u8> {
    let mut scene = json::parse(STARTUP).unwrap();
    let figure = scene.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap()[0]
        .make_obj().unwrap().get_mut("objects").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
    figure.remove("_stykIK");
    let angles = figure.get_mut("angles").unwrap().make_arr().unwrap();
    angles[4] = angles[2].clone();
    angles[5] = angles[3].clone();
    let mut doc = Vec::new();
    json::write(&scene, &mut doc);
    doc
}

#[test]
fn tap_cycle_reaches_the_lower_wrist_without_history_or_pose_changes() {
    use styk_core::settings::{Event as Setting, SettingId};
    for delayed in [false, true] {
        let bytes = overlapping_wrists();
        let (mut core, progress) = opened(&bytes);
        send(&mut core, Command::Stage(Event::Device(Device { coarse: true, width: 390., height: 844. })));
        let mut reference = Reference::new(&bytes);
        let at = on_stage(&core, reference.joint(1, 3));
        assert_eq!(at, on_stage(&core, reference.joint(1, 5)));
        let (before, depth) = (records(&core), undo_depth(&core));
        let tap = |core: &mut Core, time: u64| {
            finger(core, 1, PointerPhase::Down, at, time);
            if !delayed { until(core, &progress, |c| !c.tools_pending()); }
            finger(core, 1, PointerPhase::Up, at, time + 50);
            settle(core, &progress);
            selection(core).1
        };
        let front = tap(&mut core, 0);
        assert!(front == 3 || front == 5);
        let back = if front == 5 { 3 } else { 5 };
        assert_eq!(tap(&mut core, 220), back, "tap through, delayed={delayed}");
        assert_eq!(tap(&mut core, 460), front, "wrap");
        assert_eq!(tap(&mut core, 1700), front, "a later tap starts over");
        send(&mut core, Command::Settings(Setting::Set { id: SettingId::GestureTapCycle, value: Value::Bool(false), now: 0 }));
        assert_eq!(tap(&mut core, 1900), front, "preference off");
        assert_eq!(records(&core), before);
        assert_eq!(undo_depth(&core), depth);
    }
}

#[test]
fn tap_cycle_preserves_the_active_wrist_for_a_drag_and_never_uses_a_pen() {
    let bytes = overlapping_wrists();
    let (mut core, progress) = opened(&bytes);
    send(&mut core, Command::Stage(Event::Device(Device { coarse: true, width: 390., height: 844. })));
    let at = on_stage(&core, Reference::new(&bytes).joint(1, 3));
    let depth = undo_depth(&core);
    let tap = |core: &mut Core, kind, time| {
        touch(core, kind, 1, PointerPhase::Down, at, time);
        until(core, &progress, |c| !c.tools_pending());
        touch(core, kind, 1, PointerPhase::Up, at, time + 40);
        settle(core, &progress);
        selection(core).1
    };
    let front = tap(&mut core, PointerKind::Finger, 0);
    assert_eq!(tap(&mut core, PointerKind::Pen, 150), front);
    assert_eq!(tap(&mut core, PointerKind::Finger, 300), front);
    let selected = tap(&mut core, PointerKind::Finger, 450);
    assert_ne!(selected, front);
    finger(&mut core, 1, PointerPhase::Down, at, 640);
    until(&mut core, &progress, |c| !c.tools_pending());
    assert_eq!(selection(&core).1, selected);
    let moved = plus(at, [36., -24.]);
    finger(&mut core, 1, PointerPhase::Move, moved, 700);
    finger(&mut core, 1, PointerPhase::Up, moved, 780);
    settle(&mut core, &progress);
    assert_eq!(selection(&core).1, selected, "a drag is never a cycle");
    assert_eq!(undo_depth(&core), depth + 1);
}
