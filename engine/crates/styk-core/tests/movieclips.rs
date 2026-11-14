//! Movieclips (`styk_core::movieclips`, today's `src/movieclip-ui.mjs`): the dialog that makes one (New, from the selection,
//! from a range) with today's defaults, checks and refusals; Extend with its count and the message it leaves; Break apart
//! and Bake on the session's worker; Export; renaming; and the scope path while one is edited. Each edit is one undo step.
#![cfg(feature = "engine")]
use std::sync::Arc;

use styk_core::app::Core;
use styk_core::commands::{Command, CommandId, Effect};
use styk_core::i18n::{Label, Presentation};
use styk_core::inspector::model::{Action, Row};
use styk_core::inspector::{Event as Inspector, FieldEvent, RenameEvent};
use styk_core::movieclips::{Contents, Event, Mode};
use styk_core::testing;
use styk_doc::Value;

const STARTUP: &[u8] = include_bytes!("../../../tests/edit/startup.document.json");
/// Two keyframes of six frames; figure 1 is a movieclip ("Legacy clip").
const CLIP: &[u8] = include_bytes!("../../../tests/edit/clip-break-native.document.json");

struct Threads;
impl styk_services::Spawner for Threads {
    fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
        std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ()).map_err(|error| styk_services::SpawnError(error.to_string()))
    }
}

fn core(bytes: &[u8]) -> Core { testing::core_with_document(bytes, "Clips.styk", Arc::new(Threads)).unwrap() }

/// Until the document's jobs ended and the panels caught up.
fn settle(core: &mut Core) {
    for _ in 0..30_000 {
        while core.poll_document().is_some() {}
        if !core.documents.operations_pending() && core.documents.active().is_none_or(|d| d.view().is_ok()) && !core.movieclips().extending() {
            testing::settle_facts(core).unwrap();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the document did not settle");
}
fn run(core: &mut Core, id: CommandId) -> Vec<Effect> {
    let effects = core.dispatch(Command::Run(id));
    settle(core);
    effects
}
fn send(core: &mut Core, event: Event) -> Vec<Effect> {
    let effects = core.dispatch(Command::Movieclip(event));
    settle(core);
    effects
}
fn warnings(effects: &[Effect]) -> Vec<String> {
    effects.iter().filter_map(|effect| match effect { Effect::Notice(notice) => Some(notice.message.key.to_string()), _ => None }).collect()
}
fn records(core: &Core) -> Value { core.documents.active().unwrap().records().unwrap().clone() }
fn movieclip_names(core: &Core) -> Vec<String> {
    records(core).get("figure_types").and_then(Value::elements).map(|figures| figures.iter().filter(|f| f.path(&["_styk", "movieclip"]).is_some_and(Value::truthy)).map(|f| f.get("name").and_then(Value::as_str).unwrap_or("").to_string()).collect()).unwrap_or_default()
}
fn english(label: &Label) -> String { Presentation::english().label(label) }

#[test]
fn create_movieclip_opens_its_dialog_with_todays_defaults_and_makes_one_in_one_step() {
    let mut core = core(STARTUP);
    assert!(testing::select_all(&mut core).unwrap() > 0);
    let depth = testing::undo_depth(&core);
    run(&mut core, CommandId::MovieclipCreate);
    let dialog = core.movieclips().dialog().cloned().expect("the dialog opens");
    assert_eq!((dialog.mode, dialog.title.key.as_ref(), dialog.start, dialog.contents, dialog.selected_available, dialog.replace, dialog.can_create), (Mode::Selection, "movieclipUi.createMovieclip", 1, Contents::Selected, true, true, true));
    assert!(dialog.name.ends_with(" clip") || dialog.name == "Movieclip", "{}", dialog.name);
    // A blank name cannot be made.
    send(&mut core, Event::Name("   ".into()));
    assert!(!core.movieclips().dialog().unwrap().can_create);
    send(&mut core, Event::Create);
    assert!(core.movieclips().dialog().is_some() && movieclip_names(&core).is_empty());
    // At most 120 characters, as today's field.
    send(&mut core, Event::Name("x".repeat(130)));
    assert_eq!(core.movieclips().dialog().unwrap().name.chars().count(), 120);
    send(&mut core, Event::Name("  Walk  ".into()));
    let effects = send(&mut core, Event::Create);
    assert!(warnings(&effects).is_empty(), "{effects:?}");
    assert!(core.movieclips().dialog().is_none(), "the dialog closes");
    assert_eq!(movieclip_names(&core), ["Walk"], "the name is trimmed");
    assert_eq!(testing::undo_depth(&core), depth + 1);
    run(&mut core, CommandId::Undo);
    assert!(movieclip_names(&core).is_empty());
}

#[test]
fn the_range_dialog_checks_its_frames_and_a_changed_scene_refuses_until_it_opens_again() {
    let mut core = core(CLIP);
    testing::call(&mut core, "select", "[null,-1]").unwrap();
    run(&mut core, CommandId::MovieclipRange);
    let dialog = core.movieclips().dialog().cloned().unwrap();
    assert_eq!((dialog.mode, dialog.start, dialog.end), (Mode::Range, 1, 1), "the frame on show");
    assert_eq!(dialog.frames, 7, "the animation's frames bound the fields");
    assert_eq!(dialog.contents, Contents::All, "nothing is selected: every figure");
    // "Selected figures" cannot be chosen with nothing selected.
    send(&mut core, Event::Contents(Contents::Selected));
    assert_eq!(core.movieclips().dialog().unwrap().contents, Contents::All);
    send(&mut core, Event::Start(4.0));
    send(&mut core, Event::End(2.0));
    assert!(!core.movieclips().dialog().unwrap().can_create, "the end before the start");
    send(&mut core, Event::End(1000.0));
    assert!(!core.movieclips().dialog().unwrap().can_create, "past the animation");
    send(&mut core, Event::End(6.0));
    assert!(core.movieclips().dialog().unwrap().can_create);
    // The scene changes under the open dialog: today's "The scene changed" until it opens again.
    testing::call(&mut core, "seek", "[3]").unwrap();
    testing::call(&mut core, "select", "[2,-1]").unwrap();
    testing::call(&mut core, "moveSelection", "[5,0]").unwrap();
    send(&mut core, Event::Create);
    assert_eq!(core.movieclips().dialog().unwrap().error.as_ref().map(|m| m.key.to_string()).as_deref(), Some("errors.movieclipUi.theSceneChangedTryCreatingTheMovieclipAgain"));
    send(&mut core, Event::Cancel);
    assert!(core.movieclips().dialog().is_none());
    let depth = testing::undo_depth(&core);
    run(&mut core, CommandId::MovieclipRange);
    send(&mut core, Event::Start(4.0));
    send(&mut core, Event::End(6.0));
    send(&mut core, Event::Name("Range".into()));
    let effects = send(&mut core, Event::Create);
    assert!(warnings(&effects).is_empty(), "{effects:?}");
    assert!(movieclip_names(&core).contains(&"Range".to_string()));
    assert_eq!(testing::undo_depth(&core), depth + 1);
}

#[test]
fn new_movieclip_makes_an_empty_one_and_enters_it_with_its_scope_path() {
    let mut core = core(STARTUP);
    run(&mut core, CommandId::MovieclipNew);
    let dialog = core.movieclips().dialog().cloned().unwrap();
    assert_eq!((dialog.mode, dialog.title.key.as_ref(), dialog.name.as_str()), (Mode::Empty, "movieclipUi.newMovieclip", "Blue clip"), "today's name: the selected figure's");
    send(&mut core, Event::Name("Spin".into()));
    send(&mut core, Event::Create);
    testing::poll_until(&mut core, |core| core.documents.active().is_some_and(|d| d.scope_depth() == 1)).unwrap();
    settle(&mut core);
    assert_eq!(core.movieclip_path().iter().map(english).collect::<Vec<_>>(), ["Spin"]);
    run(&mut core, CommandId::MovieclipDone);
    testing::poll_until(&mut core, |core| core.documents.active().is_some_and(|d| d.scope_depth() == 0)).unwrap();
    assert!(core.movieclip_path().is_empty());
    assert_eq!(movieclip_names(&core), ["Spin"]);
}

/// The Extend section of the selected movieclip's Properties.
fn extend_section(core: &Core) -> Vec<Row> {
    core.inspector().model().and_then(|model| model.section("extend").map(|section| section.rows.clone())).expect("a movieclip's Extend section")
}
fn metas(rows: &[Row]) -> Vec<String> {
    rows.iter().filter_map(|row| match row { Row::Meta(message) => Some(Presentation::english().text(message)), _ => None }).collect()
}

#[test]
fn extend_adds_the_movieclip_to_its_count_of_next_keyframes_and_says_how_many() {
    let mut core = core(CLIP);
    // Frame 6 holds the movieclip already: take it off there first, so Extend has a keyframe to add it to.
    for (method, args) in [("seek", "[6]"), ("select", "[1,-1]"), ("deleteSelection", "[]"), ("seek", "[0]"), ("select", "[1,-1]")] {
        testing::call(&mut core, method, args).unwrap();
    }
    settle(&mut core);
    let rows = extend_section(&core);
    let Some(Row::Stepper(next)) = rows.first() else { panic!("Next keys first: {rows:?}") };
    assert_eq!(next.field.value, 1.0, "today's default count");
    assert_eq!(metas(&rows), ["1 keyframe after this frame"]);
    // The count is the panel's own: typed, it opens no edit.
    let depth = testing::undo_depth(&core);
    core.dispatch(Command::Inspector(Inspector::Field(next.field.key, FieldEvent::Input("3".into()))));
    core.dispatch(Command::Inspector(Inspector::Field(next.field.key, FieldEvent::Enter)));
    settle(&mut core);
    assert_eq!(core.inspector().next_keys(), 3);
    assert_eq!(testing::undo_depth(&core), depth);
    let effects = run(&mut core, CommandId::MovieclipExtend);
    assert!(warnings(&effects).is_empty(), "{effects:?}");
    assert_eq!(testing::undo_depth(&core), depth + 1);
    assert!(metas(&extend_section(&core)).contains(&"Added to 1 keyframe.".to_string()), "{:?}", metas(&extend_section(&core)));
    // Again: it is in every later keyframe now.
    run(&mut core, CommandId::MovieclipExtend);
    assert!(metas(&extend_section(&core)).contains(&"Already present in these keyframes.".to_string()), "{:?}", metas(&extend_section(&core)));
}

#[test]
fn break_apart_and_bake_run_on_the_sessions_worker_one_step_each() {
    for id in [CommandId::MovieclipBreak, CommandId::MovieclipBake] {
        let mut core = core(CLIP);
        testing::call(&mut core, "select", "[1,-1]").unwrap();
        testing::call(&mut core, "seek", "[3]").unwrap();
        let depth = testing::undo_depth(&core);
        let effects = run(&mut core, id);
        assert!(warnings(&effects).is_empty(), "{}: {effects:?}", id.id());
        assert_eq!(testing::undo_depth(&core), depth + 1, "{}", id.id());
    }
}

#[test]
fn export_movieclip_is_the_movieclip_files_export_and_properties_offer_it() {
    let mut core = core(CLIP);
    testing::call(&mut core, "select", "[1,-1]").unwrap();
    let effects = run(&mut core, CommandId::MovieclipExport);
    assert!(!effects.contains(&Effect::NotAvailable(CommandId::MovieclipExport)), "{effects:?}");
    let mut twin = core_twin();
    assert_eq!(effects, run(&mut twin, CommandId::ExportStykmov), "the same as Export › Movieclip file");
    let bake = core.inspector().model().and_then(|model| model.section("bake").cloned()).unwrap();
    let Some(Row::Actions(actions)) = bake.rows.first() else { panic!("{bake:?}") };
    let commands: Vec<CommandId> = actions.items.iter().filter_map(|button| match button.action { Action::Command(id) => Some(id), _ => None }).collect();
    assert_eq!(commands, [CommandId::MovieclipBreak, CommandId::MovieclipBake, CommandId::MovieclipExport]);
    assert_eq!(actions.items[0].tip.as_ref().map(|tip| Presentation::english().text(tip)).as_deref(), Some("Replace only scene frame 1"));
}
fn core_twin() -> Core {
    let mut core = core(CLIP);
    testing::call(&mut core, "select", "[1,-1]").unwrap();
    core
}

#[test]
fn renaming_a_movieclip_in_its_header_renames_the_movieclip() {
    let mut core = core(CLIP);
    testing::call(&mut core, "select", "[1,-1]").unwrap();
    assert!(core.inspector().model().unwrap().target.rename.is_some());
    let depth = testing::undo_depth(&core);
    for event in [RenameEvent::Begin, RenameEvent::Input("Dance".into()), RenameEvent::Commit] {
        core.dispatch(Command::Inspector(Inspector::Rename(event)));
    }
    settle(&mut core);
    assert_eq!(movieclip_names(&core), ["Dance"]);
    assert_eq!(testing::undo_depth(&core), depth + 1);
}
