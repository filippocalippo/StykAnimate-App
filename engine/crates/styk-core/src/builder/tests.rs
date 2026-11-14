//! The builder against a real editing session: every tool and command is one history entry, Discard takes the
//! session's work back, and the Structure tree follows the definition.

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

fn segments(documents: &Documents) -> usize {
    documents.active().unwrap().records().unwrap().path(&["figure_types"]).unwrap().item(0).unwrap().get("segments").unwrap().array_len().unwrap()
}

/// The bound figure's joints as the stage would hand them: here, its parts' ends laid out on a line (the tests only
/// need where a press lands relative to them).
fn shown(count: usize) -> Shown {
    let mut joints = vec![Joint { joint: -1, at: [480.0, 280.0] }];
    joints.extend((0..count).map(|index| Joint { joint: index as i32, at: [480.0 + 40.0 * (index as f64 + 1.0), 280.0] }));
    Shown { uid: Some(1), joints, zoom: 1.0, reach: 8.0 }
}

fn entered() -> (Builder, Documents) {
    let mut documents = documents();
    call(&mut documents, "select", "[1,-1,{}]");
    let mut builder = Builder::default();
    let outcome = builder.event(Event::Enter, &mut documents, &mut answers::Session::default()).unwrap();
    assert!(outcome.entered && builder.active());
    builder.refresh(&documents);
    (builder, documents)
}

#[test]
fn entering_with_a_figure_selected_edits_its_definition_and_shows_its_tree() {
    let (builder, _) = entered();
    let model = builder.model();
    assert_eq!(model.mode, Some(Mode::Edit));
    assert_eq!(model.name, "Blue");
    assert_eq!(model.tool, Tool::Rig, "an edit session starts on Edit joints");
    assert_eq!(model.tree.parts, 10);
    // Definition order, children under their parent: Torso, Head, the left arm (3, 4), the right arm (5, 6), then
    // the two legs from the origin.
    let order: Vec<f64> = model.tree.rows.iter().map(|row| row.id).collect();
    assert_eq!(order, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
    let depths: Vec<u16> = model.tree.rows.iter().map(|row| row.depth).collect();
    assert_eq!(depths, [0, 1, 1, 2, 1, 2, 0, 1, 0, 1]);
    assert_eq!(model.tree.rows[0].label, Label::plain("Torso"));
    assert_eq!(model.tree.rows[1].kind, Kind::CircleFill);
    assert!(model.empty.is_none());
}

#[test]
fn entering_with_nothing_selected_creates_and_the_first_stroke_is_adopted() {
    let mut documents = documents();
    call(&mut documents, "select", "[null,-1,{}]");
    let mut builder = Builder::default();
    let mut session = answers::Session::default();
    builder.event(Event::Enter, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().mode, Some(Mode::Create));
    assert_eq!(builder.model().tool, Tool::Line);
    assert_eq!(builder.model().empty, Some(Msg::new("builderOutliner.pickLineOrCircleInTheToolBar")));
    let before = undo_depth(&documents);
    let nothing = Shown { uid: None, joints: Vec::new(), zoom: 1.0, reach: 8.0 };
    builder.pointer(Phase::Down, [100.0, 100.0], Modifiers::NONE, &nothing, &mut documents, &mut session).unwrap();
    builder.pointer(Phase::Move, [160.0, 100.0], Modifiers::ALT, &nothing, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().preview.band, Some(([100.0, 100.0], [160.0, 100.0])), "the line follows the pointer");
    builder.pointer(Phase::Up, [160.0, 100.0], Modifiers::NONE, &nothing, &mut documents, &mut session).unwrap();
    assert_eq!(undo_depth(&documents), before + 1, "a stroke is one history entry");
    builder.sync(&documents);
    builder.refresh(&documents);
    assert_eq!(builder.model().tree.parts, 1, "the new figure is the session's");
    assert!(builder.model().empty.is_none());
}

#[test]
fn a_line_drawn_from_a_joint_adds_one_part_and_discard_takes_the_session_back() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Tool(Tool::Line), &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    let before = undo_depth(&documents);
    let shown = shown(10);
    // A press 3 px from the fourth part's end: the stroke starts there.
    builder.pointer(Phase::Down, [480.0 + 160.0 + 3.0, 282.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(documents.active().unwrap().selection().unwrap().joint, 3);
    builder.pointer(Phase::Move, [640.0, 380.0], Modifiers::ALT, &shown, &mut documents, &mut session).unwrap();
    let outcome = builder.pointer(Phase::Up, [640.0, 380.0], Modifiers::ALT, &shown, &mut documents, &mut session).unwrap();
    assert!(outcome.edited);
    assert_eq!(segments(&documents), 11);
    assert_eq!(undo_depth(&documents), before + 1);
    builder.refresh(&documents);
    let added = builder.model().tree.rows.iter().find(|row| row.id == 11.0).expect("the new part is in the tree");
    assert_eq!(added.depth, 3, "under the left forearm");

    // Done asks, because something changed; Discard undoes it.
    builder.event(Event::RequestExit, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert!(builder.active() && builder.model().question.is_some());
    let outcome = builder.event(Event::Answer(Exit::Discard), &mut documents, &mut session).unwrap();
    assert!(outcome.left && !builder.active());
    assert_eq!(segments(&documents), 10);
    assert_eq!(documents.active().unwrap().view().unwrap().history.redo, 1, "the discard can be taken back");
}

#[test]
fn leaving_unchanged_asks_nothing() {
    let (mut builder, mut documents) = entered();
    let outcome = builder.event(Event::RequestExit, &mut documents, &mut answers::Session::default()).unwrap();
    assert!(outcome.left && !builder.active());
}

#[test]
fn split_delete_and_order_are_one_entry_each_and_branch_scope_reaches_descendants() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Select { index: 2, toggle: false }, &mut documents, &mut session).unwrap();
    let depth = undo_depth(&documents);
    builder.run(CommandId::SplitSegment, false, &mut documents, &mut session).unwrap();
    assert_eq!((segments(&documents), undo_depth(&documents)), (11, depth + 1));
    builder.run(CommandId::SegmentOrderFront, false, &mut documents, &mut session).unwrap();
    assert_eq!(undo_depth(&documents), depth + 2);
    // Whole branch on: Delete removes the selected part and everything under it (the left arm, now three parts).
    builder.event(Event::Select { index: 2, toggle: false }, &mut documents, &mut session).unwrap();
    builder.run(CommandId::ToggleBuilderBranch, false, &mut documents, &mut session).unwrap();
    assert!(builder.branch());
    builder.run(CommandId::DeleteSingleSegment, false, &mut documents, &mut session).unwrap();
    assert_eq!((segments(&documents), undo_depth(&documents)), (8, depth + 3));
}

#[test]
fn a_chain_is_one_entry_for_all_its_links_and_backspace_removes_the_last_point() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Tool(Tool::Chain), &mut documents, &mut session).unwrap();
    let shown = shown(10);
    builder.pointer(Phase::Down, [522.0, 281.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    for x in [600.0, 650.0, 700.0] {
        builder.pointer(Phase::Down, [x, 400.0], Modifiers::ALT, &shown, &mut documents, &mut session).unwrap();
    }
    builder.refresh(&documents);
    assert_eq!(builder.model().draft.as_ref().map(|draft| draft.count.clone()), Some(Msg::new("builderConstruction.links").with("value", 3usize)));
    builder.event(Event::Back, &mut documents, &mut session).unwrap();
    let depth = undo_depth(&documents);
    builder.event(Event::Finish, &mut documents, &mut session).unwrap();
    assert_eq!((segments(&documents), undo_depth(&documents)), (12, depth + 1));
    assert!(!builder.drafting());
}

#[test]
fn a_polygon_traced_through_three_joints_is_one_fill() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Tool(Tool::Polygon), &mut documents, &mut session).unwrap();
    let shown = shown(10);
    let depth = undo_depth(&documents);
    for joint in [0.0, 2.0, 4.0] {
        builder.pointer(Phase::Down, [480.0 + 40.0 * (joint + 1.0), 281.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    }
    builder.event(Event::Finish, &mut documents, &mut session).unwrap();
    assert_eq!(undo_depth(&documents), depth + 1);
    builder.refresh(&documents);
    assert_eq!(builder.model().tree.fills.len(), 1);
}

#[test]
fn a_joint_dragged_with_edit_joints_is_one_entry_and_follows_each_move() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    let shown = shown(10);
    let depth = undo_depth(&documents);
    builder.pointer(Phase::Down, [480.0 + 160.0, 280.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    for step in 1..=5 {
        let outcome = builder.pointer(Phase::Move, [640.0 + 7.0 * f64::from(step), 280.0 + 5.0 * f64::from(step)], Modifiers::ALT, &shown, &mut documents, &mut session).unwrap();
        assert_eq!(outcome.picture, Picture::Session, "each move shows the session's frame");
    }
    let outcome = builder.pointer(Phase::Up, [675.0, 305.0], Modifiers::ALT, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(outcome.picture, Picture::Release);
    assert_eq!(undo_depth(&documents), depth + 1, "the drag is one history entry");
}

#[test]
fn renaming_folding_and_reparenting_from_structure() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Rename("  Robot ".into()), &mut documents, &mut session).unwrap();
    builder.event(Event::Fold(2), &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().name, "Robot");
    assert_eq!(builder.model().tree.rows.len(), 9, "the left forearm is folded away");
    // The right forearm (6) dropped as the first child of the torso.
    builder.event(Event::Reparent { dragged: 5, target: 0, zone: Zone::Child }, &mut documents, &mut session).unwrap();
    builder.event(Event::Fold(2), &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    let row = builder.model().tree.rows.iter().find(|row| row.id == 6.0).unwrap();
    assert_eq!(row.depth, 1);
}

#[test]
fn a_stroke_is_stored_in_v8_arithmetic_and_refuses_a_zero_scale() {
    let specs = stroke_segments(&[[0.0, 0.0], [3.0, 4.0]], -2.0, "line").unwrap();
    assert_eq!(number(specs[0].get("length")), Some(2.5));
    assert_eq!(number(specs[0].get("angle")), Some(styk_math::atan2(4.0, 3.0) - std::f64::consts::PI));
    assert_eq!(stroke_segments(&[[0.0, 0.0], [1.0, 0.0]], 0.0, "line").unwrap_err().key, "errors.builderConstruction.setANonzeroFigureScaleBeforeDrawing");
}

#[test]
fn every_build_command_of_the_registry_has_an_owner_here() {
    for id in [CommandId::SplitSegment, CommandId::UnsplitSegment, CommandId::ToggleBuilderBranch, CommandId::ToolLine, CommandId::SegmentOrderBack, CommandId::PasteBuilderAppearance] {
        assert!(handles(id), "{id:?}");
    }
    assert_eq!(in_build(CommandId::Delete), CommandId::DeleteSingleSegment);
}

#[test]
fn highlight_guides_the_selected_part_or_with_whole_branch_everything_under_it() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    // The left upper arm (index 2) hangs from the torso (0); its forearm (3) hangs from it.
    assert_eq!(builder.highlight(2), [(2, 0)]);
    assert_eq!(builder.highlight(0), [(0, -1)], "a root part's guide starts at the origin");
    builder.run(CommandId::ToggleBuilderBranch, false, &mut documents, &mut session).unwrap();
    assert_eq!(builder.highlight(2), [(2, 0), (3, 2)]);
    assert!(builder.highlight(-1).is_empty());
}

/// The bound figure's origin in the frame on show (document units).
fn origin(documents: &mut Documents) -> [f64; 2] {
    let id = documents.active().unwrap().id();
    let shown = documents.shown_scene(id).unwrap();
    shown.scene.objects.iter().find(|object| object.uid == 1).unwrap().root
}

fn fills(documents: &Documents) -> Vec<Value> {
    documents.active().unwrap().records().unwrap().path(&["figure_types"]).unwrap().item(0).unwrap().get("polyfills").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default()
}

/// A square drawn from the origin that comes back to it: the figure's only closed outline (its other parts end in the open).
fn square(documents: &mut Documents) {
    call(documents, "select", "[1,-1,{}]");
    let pi = std::f64::consts::PI;
    let specs = format!(r#"[[{{"type":"line","length":100,"angle":0,"parentId":0}},{{"type":"line","length":100,"angle":{}}},{{"type":"line","length":100,"angle":{}}},{{"type":"line","length":100,"angle":{}}}]]"#, pi / 2.0, pi, -pi / 2.0);
    call(documents, "addSegments", &specs);
}

#[test]
fn the_paint_bucket_fills_the_closed_region_under_a_press_and_a_press_on_a_fill_picks_it() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    square(&mut documents);
    builder.refresh(&documents);
    builder.event(Event::Tool(Tool::Polygon), &mut documents, &mut session).unwrap();
    let o = origin(&mut documents);
    let inside = [o[0] + 50.0, o[1] + 50.0];
    let none = Shown { uid: Some(1), joints: Vec::new(), zoom: 1.0, reach: 8.0 };
    let depth = undo_depth(&documents);
    let outcome = builder.pointer(Phase::Down, inside, Modifiers::SHIFT, &none, &mut documents, &mut session).unwrap();
    assert_eq!(outcome.notice, Some(Msg::new("app.fillAdded")));
    assert_eq!(undo_depth(&documents), depth + 1, "a fill is one history entry");
    let made = fills(&documents);
    assert_eq!(made.len(), 1);
    let mut ids = made[0].get("segment_ids").and_then(Value::numbers).unwrap();
    ids.sort_by(f64::total_cmp);
    assert_eq!(ids, [0.0, 11.0, 12.0, 13.0, 14.0], "the square's joints, the origin among them");
    builder.refresh(&documents);
    assert!(builder.model().tree.fills.first().is_some_and(|fill| fill.selected), "the new fill is selected");

    // A press on the fill picks it and adds nothing; outside every outline it says so.
    builder.event(Event::Cancel, &mut documents, &mut session).unwrap();
    builder.pointer(Phase::Down, inside, Modifiers::NONE, &none, &mut documents, &mut session).unwrap();
    assert_eq!((fills(&documents).len(), undo_depth(&documents)), (1, depth + 1));
    let missed = builder.pointer(Phase::Down, [o[0] - 400.0, o[1] - 400.0], Modifiers::SHIFT, &none, &mut documents, &mut session).unwrap_err();
    assert_eq!(missed.key, "app.noClosedRegionHereCloseTheOutlineAt");

    // Delete with the fill selected deletes the fill.
    builder.event(Event::SelectFill(0), &mut documents, &mut session).unwrap();
    builder.run(CommandId::DeleteSingleSegment, false, &mut documents, &mut session).unwrap();
    assert_eq!((fills(&documents).len(), undo_depth(&documents)), (0, depth + 2));
}

#[test]
fn on_a_phone_a_tap_inside_a_closed_outline_with_the_polygon_tool_fills_it() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    square(&mut documents);
    builder.refresh(&documents);
    builder.event(Event::Tool(Tool::Polygon), &mut documents, &mut session).unwrap();
    let o = origin(&mut documents);
    let none = Shown { uid: Some(1), joints: Vec::new(), zoom: 1.0, reach: 24.0 };
    builder.pointer(Phase::Down, [o[0] + 30.0, o[1] + 60.0], Modifiers::NONE, &none, &mut documents, &mut session).unwrap();
    assert_eq!(fills(&documents).len(), 1, "no Shift needed where no joint is under the finger");
    let refused = builder.pointer(Phase::Down, [o[0] - 400.0, o[1]], Modifiers::NONE, &none, &mut documents, &mut session).unwrap_err();
    assert_eq!(refused.key, "app.chooseAFigureJointToBeginAPolygon", "outside every outline it is today's message");
}

#[test]
fn several_parts_selected_together_are_deleted_together() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Select { index: 1, toggle: false }, &mut documents, &mut session).unwrap();
    builder.event(Event::Select { index: 9, toggle: true }, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().selected_parts.len(), 2);
    assert!(builder.branch(), "Properties' style edits reach every part selected");
    let depth = undo_depth(&documents);
    builder.run(CommandId::DeleteSingleSegment, false, &mut documents, &mut session).unwrap();
    assert_eq!((segments(&documents), undo_depth(&documents)), (8, depth + 1), "both parts, one entry");
}

#[test]
fn a_long_press_in_build_selects_what_is_under_it_and_names_it_for_the_menu() {
    use crate::actions::Pressed;
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    let shown = shown(10);
    assert_eq!(builder.menu_target([480.0 + 120.0, 281.0], &shown, &mut documents, &mut session).unwrap(), Pressed::Joint { uid: 1, joint: 2 });
    assert_eq!(documents.active().unwrap().selection().unwrap().joint, 2, "the joint pressed is selected");
    assert!(matches!(builder.menu_target([480.0 + 140.0, 280.0], &shown, &mut documents, &mut session).unwrap(), Pressed::Part { uid: 1, .. }), "between two joints: a part");
    builder.event(Event::Select { index: 5, toggle: true }, &mut documents, &mut session).unwrap();
    assert_eq!(builder.menu_target([480.0 + 240.0, 281.0], &shown, &mut documents, &mut session).unwrap(), Pressed::Several, "a part of several selected keeps them");
    assert_eq!(builder.menu_target([480.0, 900.0], &shown, &mut documents, &mut session).unwrap(), Pressed::Empty);
}

#[test]
fn build_s_menus_follow_today_s_rows_and_the_whole_branch() {
    use crate::actions::Pressed;
    use crate::commands::Command;
    let mut core = crate::app::Core::new(documents());
    let id = core.documents.active().unwrap().id();
    answers::call(&mut core.documents, id, "select", &[Value::Num(1.0), Value::Num(2.0), Value::object(Obj::new())], &mut answers::Session::default()).unwrap();
    core.dispatch(Command::Build(Event::Enter));
    core.refresh();
    let part = core.actions_for(Pressed::Joint { uid: 1, joint: 2 });
    let ids: Vec<CommandId> = part.iter().map(|action| action.id).collect();
    assert_eq!(ids.first(), Some(&CommandId::SplitSegment));
    assert_eq!(ids.last(), Some(&CommandId::DeleteSingleSegment), "what removes something is last");
    assert!(ids.contains(&CommandId::RigConnect) && ids.contains(&CommandId::RigTest) && ids.contains(&CommandId::OriginSegment));
    assert_eq!(part.iter().find(|a| a.id == CommandId::SplitSegment).unwrap().label, "builderContextMenu.split");
    assert!(!part.iter().find(|a| a.id == CommandId::PasteBuilderAppearance).unwrap().enabled, "nothing copied yet");
    assert!(part.iter().find(|a| a.id == CommandId::DeleteSingleSegment).unwrap().enabled);
    core.dispatch(Command::Run(CommandId::ToggleBuilderBranch));
    core.refresh();
    let branch = core.actions_for(Pressed::Joint { uid: 1, joint: 2 });
    assert_eq!(branch.iter().find(|a| a.id == CommandId::SplitSegment).unwrap().label, "builderContextMenu.splitBranchParts");
    assert!(!branch.iter().any(|a| a.id == CommandId::DuplicateSegment) && branch.iter().filter(|a| a.id == CommandId::DuplicateBranch).count() == 1, "the branch's rows, once each");
    let fill: Vec<(CommandId, &str, bool)> = core.actions_for(Pressed::Fill { uid: 1, index: 0 }).iter().map(|a| (a.id, a.label, a.enabled)).collect();
    assert_eq!(fill, [(CommandId::SegmentOrderFront, "builderContextMenu.bringFillToFront", true), (CommandId::SegmentOrderBack, "builderContextMenu.sendFillToBack", true), (CommandId::DeleteSingleSegment, "builderContextMenu.deleteFill", true)]);
    let canvas: Vec<CommandId> = core.actions_for(Pressed::Empty).iter().map(|a| a.id).collect();
    assert_eq!(canvas[..4], [CommandId::ToolLine, CommandId::ToolCircle, CommandId::ToolPolygon, CommandId::ToolRig]);
}

#[test]
fn a_right_drag_with_edit_joints_bends_the_joint_in_one_entry() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    let shown = shown(10);
    let bend = |documents: &Documents| documents.active().unwrap().frame_records().unwrap().get("objects").unwrap().item(0).unwrap().get("bends").and_then(|b| b.item(2)).and_then(|v| v.as_f64()).unwrap_or(0.0);
    let (depth, before) = (undo_depth(&documents), bend(&documents));
    builder.press_bend([480.0 + 120.0, 280.0], &shown, &mut documents, &mut session).unwrap();
    assert!(builder.dragging());
    let still = builder.pointer(Phase::Move, [480.0 + 121.0, 281.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(still.picture, Picture::Keep, "nothing bends before the pointer travels 4 points");
    let moved = builder.pointer(Phase::Move, [480.0 + 110.0, 320.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(moved.picture, Picture::Session);
    let released = builder.pointer(Phase::Up, [480.0 + 110.0, 320.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(released.picture, Picture::Release);
    assert_eq!(undo_depth(&documents), depth + 1, "the bend is one history entry");
    assert_ne!(bend(&documents), before, "the upper arm bent");
}

fn figure_count(documents: &Documents) -> usize {
    documents.active().unwrap().records().unwrap().get("figure_types").and_then(Value::array_len).unwrap()
}

/// Edit joints' line from the fourth part's end: one new part.
fn add_line(builder: &mut Builder, documents: &mut Documents, session: &mut answers::Session) {
    builder.event(Event::Tool(Tool::Line), documents, session).unwrap();
    let shown = shown(10);
    builder.pointer(Phase::Down, [480.0 + 160.0 + 3.0, 282.0], Modifiers::NONE, &shown, documents, session).unwrap();
    builder.pointer(Phase::Move, [640.0, 380.0], Modifiers::ALT, &shown, documents, session).unwrap();
    builder.pointer(Phase::Up, [640.0, 380.0], Modifiers::ALT, &shown, documents, session).unwrap();
}

#[test]
fn import_as_new_figure_keeps_the_original_and_adds_the_edited_one_beside_it() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    add_line(&mut builder, &mut documents, &mut session);
    assert_eq!(segments(&documents), 11);
    let figures = figure_count(&documents);
    builder.event(Event::RequestExit, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().question.as_ref().map(|question| question.mode), Some(Mode::Edit), "an edit session offers Import as new figure");
    let outcome = builder.event(Event::Answer(Exit::ImportNew), &mut documents, &mut session).unwrap();
    assert!(outcome.left && !builder.active());
    assert_eq!(outcome.notice, Some(Msg::new("builderMode.importedAsANewFigure")));
    assert_eq!(segments(&documents), 10, "the original definition is as it was");
    assert_eq!(figure_count(&documents), figures);
    // The edited figure is imported on the document's worker, beside the original.
    let (method, args) = outcome.call.expect("the import runs as a background command");
    assert_eq!(method, "importFigure");
    let edited = args[0].get("figure_types").and_then(|types| types.item(0)).expect("a figure document");
    assert_eq!(edited.get("segments").and_then(Value::array_len), Some(11), "with the part drawn in Build");
    let position = args[1].get("position").unwrap();
    assert!(position.get("x").and_then(Value::as_f64).is_some_and(f64::is_finite) && position.get("y").and_then(Value::as_f64).is_some_and(f64::is_finite));
}

#[test]
fn keep_says_the_figure_was_updated_in_both_modes() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    add_line(&mut builder, &mut documents, &mut session);
    builder.event(Event::RequestExit, &mut documents, &mut session).unwrap();
    let outcome = builder.event(Event::Answer(Exit::Keep), &mut documents, &mut session).unwrap();
    assert_eq!(outcome.notice, Some(Msg::new("builderMode.figureUpdated")));
    assert_eq!(segments(&documents), 11);
}

#[test]
fn a_discard_puts_the_definition_back_when_the_history_lost_the_session_s_first_entries() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    add_line(&mut builder, &mut documents, &mut session);
    // As when a full history dropped the session's entries: none of what is left to undo is the session's.
    builder.bound.as_mut().unwrap().newest = documents.active().unwrap().view().unwrap().history.newest;
    let depth = undo_depth(&documents);
    builder.event(Event::RequestExit, &mut documents, &mut session).unwrap();
    builder.event(Event::Answer(Exit::Discard), &mut documents, &mut session).unwrap();
    assert_eq!(segments(&documents), 10, "the definition the session found is back");
    assert_eq!(undo_depth(&documents), depth + 1, "as one entry of its own");
}

#[test]
fn build_s_aids_are_settings_and_the_construction_background_starts_off() {
    use crate::commands::Command;
    use crate::settings::SettingId;
    let mut core = crate::app::Core::new(documents());
    let id = core.documents.active().unwrap().id();
    answers::call(&mut core.documents, id, "select", &[Value::Num(1.0), Value::Num(-1.0), Value::object(Obj::new())], &mut answers::Session::default()).unwrap();
    core.dispatch(Command::Build(Event::Enter));
    core.refresh();
    let aids = core.builder.aids();
    assert!(aids.snap && aids.static_handles && !aids.highlight && !aids.construction, "today's defaults: {aids:?}");
    assert_eq!(core.builder.model().construction_color, None);
    core.dispatch(Command::Run(CommandId::ToggleBuilderSnap));
    core.dispatch(Command::Build(Event::Toggle(Aid::Highlight)));
    core.dispatch(Command::Run(CommandId::BuilderCanvasColor));
    core.refresh();
    assert_eq!(core.settings.value(SettingId::BuilderSmartSnapping), Value::Bool(false), "saved");
    assert_eq!(core.settings.value(SettingId::BuilderHighlightSegment), Value::Bool(true));
    assert_eq!(core.settings.value(SettingId::UseBuilderCanvasColor), Value::Bool(true));
    let aids = core.builder.aids();
    assert!(!aids.snap && aids.highlight && aids.construction, "{aids:?}");
    assert_eq!(core.builder.model().construction_color, Some([255, 255, 255]), "Settings' colour, white by default");
}

#[test]
fn a_duplicate_waits_for_the_joint_it_hangs_from() {
    let (mut builder, mut documents) = entered();
    let mut session = answers::Session::default();
    builder.event(Event::Select { index: 3, toggle: false }, &mut documents, &mut session).unwrap();
    let depth = undo_depth(&documents);
    let outcome = builder.run(CommandId::DuplicateSegment, false, &mut documents, &mut session).unwrap();
    assert!(!outcome.edited, "nothing is copied before its place is chosen");
    builder.refresh(&documents);
    assert_eq!(builder.model().placing, Some(false));
    assert_eq!(builder.model().hint.as_ref().map(|hint| (hint.title.key.as_ref(), hint.cancel)), Some(("app.chooseAParentJoint", true)));
    let shown = shown(10);
    let missed = builder.pointer(Phase::Down, [480.0, 900.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap_err();
    assert_eq!(missed.key, "app.chooseAJointOnTheSourceFigure");
    // Hung from the right hand (index 5).
    let outcome = builder.pointer(Phase::Down, [480.0 + 240.0, 281.0], Modifiers::NONE, &shown, &mut documents, &mut session).unwrap();
    assert_eq!(outcome.notice, Some(Msg::new("app.segmentDuplicated")));
    assert_eq!((segments(&documents), undo_depth(&documents)), (11, depth + 1));
    let copy = documents.active().unwrap().records().unwrap().path(&["figure_types"]).unwrap().item(0).unwrap().get("segments").unwrap().item(10).unwrap();
    assert_eq!(copy.get("parent_id").and_then(Value::as_f64), Some(6.0), "the copy hangs from the joint pressed");
    assert_eq!(documents.active().unwrap().selection().unwrap().joint, 10, "and is selected");
    builder.refresh(&documents);
    assert_eq!(builder.model().placing, None);

    // Asked again while it waits, or Escape: no copy.
    builder.run(CommandId::DuplicateBranch, false, &mut documents, &mut session).unwrap();
    builder.event(Event::Cancel, &mut documents, &mut session).unwrap();
    builder.refresh(&documents);
    assert_eq!(builder.model().placing, None);
    assert_eq!(segments(&documents), 11);
}
