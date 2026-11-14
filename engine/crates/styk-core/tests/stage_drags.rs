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
    let effects = send(core, Command::Stage(Event::Pointer(Pointer { id: 0, phase, point: stage_point, button: Button::Left, modifiers })));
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
