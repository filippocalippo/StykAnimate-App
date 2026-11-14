//! Rig setup and Test rig against a real editing session: every rig command and control is one history entry on the
//! selected part, a pick answers the next press on a joint, and Test rig poses a copy that never reaches the project.

use super::*;
use crate::documents::{Documents, PreparedDocument};
use crate::engine::{Budgets, Engine};

const STARTUP: &[u8] = include_bytes!("../../../../tests/edit/startup.document.json");

fn documents() -> Documents {
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    let prepared = PreparedDocument::open_bytes(&engine, STARTUP.into(), "fixture.styk", &|| false).unwrap();
    let mut documents = Documents::new();
    documents.open(prepared).map_err(|(error, _)| error).unwrap();
    documents
}

fn call(documents: &mut Documents, method: &str, args: &str) {
    let id = documents.active().unwrap().id();
    let args = styk_doc::json::parse(args.as_bytes()).unwrap();
    let args: Vec<Value> = args.elements().map(|items| items.iter().collect()).unwrap_or_default();
    answers::call(documents, id, method, &args, &mut answers::Session::default()).unwrap();
}

fn undo_depth(documents: &Documents) -> usize {
    documents.active().unwrap().view().unwrap().history.undo
}

fn segments(documents: &Documents) -> Vec<Value> {
    documents.active().unwrap().records().unwrap().path(&["figure_types"]).unwrap().item(0).unwrap().get("segments").unwrap().elements().unwrap().iter().collect()
}

fn rig_of(documents: &Documents, index: usize) -> Value {
    segments(documents)[index].get("_stykRig").cloned().unwrap_or(Value::Null)
}

/// The bound figure's joints as the stage would hand them: its parts' ends laid out on a line.
fn shown(count: usize) -> Shown {
    let mut joints = vec![Joint { joint: -1, at: [480.0, 280.0] }];
    joints.extend((0..count).map(|index| Joint { joint: index as i32, at: [480.0 + 40.0 * (index as f64 + 1.0), 280.0] }));
    Shown { uid: Some(1), joints, zoom: 1.0, reach: 8.0 }
}

fn at(joint: usize) -> [f64; 2] {
    [480.0 + 40.0 * (joint as f64 + 1.0), 281.0]
}

fn entered() -> (Builder, Documents, answers::Session) {
    let mut documents = documents();
    call(&mut documents, "select", "[1,-1,{}]");
    let mut builder = Builder::default();
    let mut session = answers::Session::default();
    builder.event(Event::Enter, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    (builder, documents, session)
}

fn select(builder: &mut Builder, documents: &mut Documents, session: &mut answers::Session, index: usize) {
    builder.event(Event::Select { index, toggle: false }, documents, session).unwrap();
    builder.refresh(documents);
}

fn change(builder: &mut Builder, documents: &mut Documents, session: &mut answers::Session, id: &str, change: rig::Change) {
    builder.event(Event::Rig { id: Arc::from(id), change }, documents, session).unwrap();
    builder.refresh(documents);
}

fn row<'a>(builder: &'a Builder, id: &str) -> Option<&'a rig::Row> {
    builder.model().rig.as_ref().and_then(|panel| panel.find(id))
}

#[test]
fn connect_picks_the_second_joint_on_the_canvas_and_is_one_entry() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    let outcome = builder.rig_command(CommandId::RigConnect, &mut documents, &mut session).unwrap();
    assert!(!outcome.edited, "one joint selected: Connect waits for the second");
    builder.refresh(&documents);
    assert_eq!(builder.model().pick, Some(rig::Pick::Connect));
    let hint = builder.model().hint.clone().expect("the pick says what to do");
    assert_eq!((hint.title.key.as_ref(), hint.message.key.as_ref(), hint.cancel), ("app.clickTheSecondJoint", "app.toConnectIt", true));
    assert!(builder.takes_pointer(), "the next press is the pick's, whatever the tool");

    // A press beside every joint says so and keeps the pick.
    let depth = undo_depth(&documents);
    let missed = builder.pointer(Phase::Down, [480.0, 600.0], Modifiers::NONE, &shown(10), &mut documents, &mut session).unwrap_err();
    assert_eq!(missed.key, "app.chooseAJointOnThisFigureEscapeCancels");
    assert!(builder.picking().is_some());

    let outcome = builder.pointer(Phase::Down, at(4), Modifiers::NONE, &shown(10), &mut documents, &mut session).unwrap();
    assert_eq!(outcome.notice.map(|notice| notice.key), Some("app.connectorAddedDragItsMiddleJointToSlide".into()));
    assert_eq!(undo_depth(&documents), depth + 1, "the connector is one history entry");
    assert!(builder.picking().is_none());
    let connectors: Vec<Value> = segments(&documents).into_iter().filter_map(|segment| segment.path(&["_stykRig", "connector"]).cloned()).collect();
    assert_eq!(connectors.len(), 1);
    assert_eq!((connectors[0].get("start").and_then(Value::as_f64), connectors[0].get("end").and_then(Value::as_f64)), (Some(3.0), Some(5.0)));
}

#[test]
fn cancel_ends_a_pick_and_two_selected_joints_connect_at_once() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    builder.rig_command(CommandId::RigPickDriver, &mut documents, &mut session).unwrap();
    assert_eq!(builder.picking(), Some(rig::Pick::Driver));
    builder.event(Event::Cancel, &mut documents, &mut session).unwrap();
    assert!(builder.picking().is_none());

    builder.event(Event::Select { index: 4, toggle: true }, &mut documents, &mut session).unwrap();
    let depth = undo_depth(&documents);
    let outcome = builder.rig_command(CommandId::RigConnect, &mut documents, &mut session).unwrap();
    assert!(outcome.edited && builder.picking().is_none());
    assert_eq!(undo_depth(&documents), depth + 1);
}

#[test]
fn a_pick_needs_a_selected_joint() {
    let (mut builder, mut documents, mut session) = entered();
    let refused = builder.rig_command(CommandId::RigPickStart, &mut documents, &mut session).unwrap_err();
    assert_eq!(refused.key, "app.selectAJointFirst");
}

#[test]
fn the_rig_section_follows_the_part_and_each_control_is_one_entry() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    let panel = builder.model().rig.clone().expect("a selected part has a rig section");
    let ids: Vec<&str> = panel.sections.iter().map(|section| section.id).collect();
    assert_eq!(ids, ["rig-controls", "rig-attachment", "rig-path-keys"], "always three, in this order");
    assert!(!panel.sections[0].open, "no rig yet: closed");
    assert!(matches!(&panel.sections[0].rows[0], rig::Row::Actions { items, .. } if items.iter().map(|item| item.id).collect::<Vec<_>>() == [CommandId::RigConnect, CommandId::RigWeighted]));
    assert!(matches!(row(&builder, "rig-stretch-enabled"), Some(rig::Row::Switch { on: false, .. })));
    assert!(row(&builder, "rig-rest").is_none(), "Smart Stretch's settings show only while it is on");

    let depth = undo_depth(&documents);
    change(&mut builder, &mut documents, &mut session, "rig-stretch-enabled", rig::Change::Switch(true));
    assert_eq!(undo_depth(&documents), depth + 1);
    assert!(rig_of(&documents, 2).get("stretch").is_some_and(Value::truthy));
    assert!(builder.model().rig.as_ref().unwrap().sections[0].open, "a part with a rig opens its section");
    assert!(matches!(row(&builder, "rig-rest"), Some(rig::Row::Number { unit: "px", .. })));

    change(&mut builder, &mut documents, &mut session, "rig-rest", rig::Change::Number(50.0));
    change(&mut builder, &mut documents, &mut session, "rig-max", rig::Change::Number(250.0));
    change(&mut builder, &mut documents, &mut session, "rig-width", rig::Change::Choice(Arc::from("scale")));
    assert_eq!(undo_depth(&documents), depth + 4);
    let stretch = rig_of(&documents, 2).get("stretch").cloned().unwrap();
    assert_eq!(stretch.get("restLength").and_then(Value::as_f64), Some(50.0));
    assert_eq!(stretch.get("max").and_then(Value::as_f64), Some(2.5));
    assert_eq!(stretch.get("width").and_then(Value::as_str), Some("scale"));
    assert!(matches!(row(&builder, "rig-max"), Some(rig::Row::Number { value, .. }) if *value == 250.0));
}

#[test]
fn an_angle_lock_stores_radians_and_shows_degrees() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 1);
    change(&mut builder, &mut documents, &mut session, "rig-angle-lock", rig::Change::Choice(Arc::from("figure")));
    assert_eq!(rig_of(&documents, 1).path(&["angleLock", "mode"]).and_then(Value::as_str), Some("figure"));
    change(&mut builder, &mut documents, &mut session, "rig-lock-angle", rig::Change::Number(45.0));
    assert_eq!(rig_of(&documents, 1).path(&["angleLock", "angle"]).and_then(Value::as_f64), Some(45.0 * std::f64::consts::PI / 180.0));
    assert!(matches!(row(&builder, "rig-lock-angle"), Some(rig::Row::Number { value, unit: "°", .. }) if *value == 45.0));
    assert!(row(&builder, "rig-lock-multiplier").is_none(), "a rotation multiplier is a movable parent's");
}

#[test]
fn a_driver_picked_on_the_canvas_binds_the_stretch() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    change(&mut builder, &mut documents, &mut session, "rig-stretch-enabled", rig::Change::Switch(true));
    select(&mut builder, &mut documents, &mut session, 3);
    builder.rig_command(CommandId::RigPickDriver, &mut documents, &mut session).unwrap();
    let depth = undo_depth(&documents);
    let outcome = builder.pointer(Phase::Down, at(2), Modifiers::NONE, &shown(10), &mut documents, &mut session).unwrap();
    assert_eq!(outcome.notice.map(|notice| notice.key), Some("app.stretchDriverConnected".into()));
    assert_eq!(undo_depth(&documents), depth + 1);
    builder.refresh(&documents);
    // The attachment names the driver, and the driver's guides draw the part it drives.
    let panel = builder.model().rig.clone().unwrap();
    assert!(panel.sections[1].rows.iter().any(|row| matches!(row, rig::Row::Item { pick: CommandId::RigPickDriver, value, .. } if *value != Label::key("rigControls.automatic"))), "{panel:?}");
    select(&mut builder, &mut documents, &mut session, 2);
    assert!(builder.model().guides.driven.contains(&[2, 3]), "{:?}", builder.model().guides);
}

#[test]
fn weighted_and_bind_branch_are_one_entry_each() {
    let (mut builder, mut documents, mut session) = entered();
    // Bind branch: the parts below a Smart Stretch part stretch with it.
    select(&mut builder, &mut documents, &mut session, 6);
    change(&mut builder, &mut documents, &mut session, "rig-stretch-enabled", rig::Change::Switch(true));
    let depth = undo_depth(&documents);
    builder.rig_command(CommandId::RigBindBranch, &mut documents, &mut session).unwrap();
    assert_eq!(undo_depth(&documents), depth + 1);

    select(&mut builder, &mut documents, &mut session, 3);
    let (depth, count) = (undo_depth(&documents), segments(&documents).len());
    builder.rig_command(CommandId::RigWeighted, &mut documents, &mut session).unwrap();
    assert_eq!((undo_depth(&documents), segments(&documents).len()), (depth + 1, count + 1), "a weighted joint is a new part");
    let weighted = segments(&documents).into_iter().position(|segment| segment.path(&["_stykRig", "weighted"]).is_some()).expect("the new part is weighted");
    select(&mut builder, &mut documents, &mut session, weighted);
    let panel = builder.model().rig.clone().unwrap();
    assert_eq!(panel.sections[0].title, Msg::new("rigControls.weightedJoint"));
    assert!(panel.sections[1].hidden && panel.sections[2].hidden);
    change(&mut builder, &mut documents, &mut session, "rig-weighted-count", rig::Change::Number(2.0));
    assert_eq!(rig_of(&documents, weighted).path(&["weighted", "anchors"]).and_then(Value::array_len), Some(2));
    let refused = builder.event(Event::Rig { id: Arc::from("rig-weighted-count"), change: rig::Change::Number(17.0) }, &mut documents, &mut session).unwrap_err();
    assert_eq!(refused.key, "errors.rigControls.choose116Anchors");

}

#[test]
fn test_rig_poses_a_copy_and_leaves_the_project_alone() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    let (depth, before) = (undo_depth(&documents), documents.active().unwrap().records().unwrap().clone());
    let outcome = builder.rig_command(CommandId::RigTest, &mut documents, &mut session).unwrap();
    assert_eq!(outcome.picture, Picture::Test, "the stage draws the copy");
    assert!(outcome.fit.is_some(), "and frames it");
    builder.refresh(&documents);
    let test = builder.model().test.clone().expect("the test is open");
    assert_eq!(test.selected, 3.0, "the selected part is the test's joint");
    assert_eq!(test.joints.len(), 10);
    assert_eq!(test.close, Msg::new("rigTestUi.returnToBuilder"));
    let handle = test.handles.iter().find(|handle| handle.id == 4.0).copied().expect("every joint has a handle");

    // Drag the forearm's joint: the copy moves, the project does not.
    builder.test_pointer(Phase::Down, handle.at, 14.0, false).unwrap();
    builder.test_pointer(Phase::Move, [handle.at[0] + 30.0, handle.at[1] + 40.0], 14.0, false).unwrap();
    let outcome = builder.test_pointer(Phase::Up, [handle.at[0] + 30.0, handle.at[1] + 40.0], 14.0, false).unwrap();
    assert_eq!(outcome.picture, Picture::Test);
    builder.refresh(&documents);
    let posed = builder.model().test.clone().unwrap();
    assert_eq!(posed.selected, 4.0, "the joint pressed is chosen");
    assert_ne!(posed.handles.iter().find(|h| h.id == 4.0).unwrap().at, handle.at, "the copy follows the drag");
    builder.event(Event::Test(rig_test::Event::Value(80.0)), &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().test.as_ref().unwrap().value, 80.0);
    assert_eq!(undo_depth(&documents), depth, "nothing reached the project's history");
    assert!(documents.active().unwrap().records().unwrap().same_data(&before), "nor the project");

    builder.event(Event::Test(rig_test::Event::Reset), &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().test.as_ref().unwrap().handles, test.handles, "Reset takes the copy back to how it opened");
    let outcome = builder.event(Event::Test(rig_test::Event::Close), &mut documents, &mut session).unwrap();
    assert_eq!(outcome.picture, Picture::Drop);
    builder.refresh(&documents);
    assert!(builder.model().test.is_none());
}

#[test]
fn connector_guides_join_its_anchors_through_its_sliding_joint() {
    let (mut builder, mut documents, mut session) = entered();
    select(&mut builder, &mut documents, &mut session, 2);
    builder.event(Event::Select { index: 4, toggle: true }, &mut documents, &mut session).unwrap();
    builder.rig_command(CommandId::RigConnect, &mut documents, &mut session).unwrap();
    let connector = segments(&documents).into_iter().position(|segment| segment.path(&["_stykRig", "connector"]).is_some()).unwrap();
    select(&mut builder, &mut documents, &mut session, connector);
    assert_eq!(builder.model().guides.connector, Some([2, connector as i32, 4]));
    let panel = builder.model().rig.clone().unwrap();
    assert!(panel.sections[1].hidden, "a connector has no attachment");
    assert!(matches!(&panel.sections[0].rows[0], rig::Row::Group { rows, .. } if rows.len() == 2), "its anchors A and B, each picked on the canvas");
}

#[test]
fn build_s_properties_carry_the_rig_slot_for_a_part() {
    use crate::inspector::model::{Row, Slot};
    let mut core = crate::testing::core_with_document(STARTUP, "Test.styk", Arc::new(crate::export::jobs::tests::Threads)).unwrap();
    crate::testing::call(&mut core, "select", "[1,2]").unwrap();
    crate::testing::settle_facts(&mut core).unwrap();
    let rig = |core: &crate::app::Core| core.inspector().model().and_then(|model| model.sections.iter().find(|section| section.id == "rig").cloned());
    assert!(rig(&core).is_none(), "Animate's joint has no Rig section");
    core.dispatch(crate::commands::Command::Build(Event::Enter));
    core.refresh();
    crate::testing::settle_facts(&mut core).unwrap();
    let section = rig(&core).expect("in Build a part shows its rig");
    assert_eq!(section.rows, [Row::Slot(Slot::Rig)], "Build's facts fill it");
    assert!(core.builder.model().rig.is_some());
}

#[test]
fn outside_build_test_rig_opens_on_the_selected_figure_and_the_other_rig_commands_open_build() {
    use crate::commands::{Command, CommandId as C};
    let mut core = crate::app::Core::new(documents());
    let id = core.documents.active().unwrap().id();
    answers::call(&mut core.documents, id, "select", &[Value::Num(1.0), Value::Num(2.0), Value::object(crate::engine::Obj::new())], &mut answers::Session::default()).unwrap();
    core.dispatch(Command::Run(C::RigTest));
    core.refresh();
    assert!(!core.builder.active(), "Test rig needs no Build (the figure's menu)");
    let test = core.builder.model().test.clone().expect("Test rig is open");
    assert_eq!((test.selected, test.close.key.as_ref()), (3.0, "rigTestUi.close"));
    core.dispatch(Command::Run(C::Cancel));
    core.refresh();
    assert!(core.builder.model().test.is_none(), "Escape closes it");
    core.dispatch(Command::Run(C::RigConnect));
    core.refresh();
    assert!(core.builder.active(), "Connect opens Build on the figure");
    assert_eq!(core.builder.picking(), Some(rig::Pick::Connect), "and its pick waits");
}
