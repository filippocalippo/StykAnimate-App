//! Where a registry command goes: the order in which [`Core::run`](super::Core) asks the features for it.
//!
//! A feature answers its commands through one function of the shape
//! `pub(crate) fn route(core: &mut Core, id: CommandId) -> Option<Vec<Effect>>`, listed once in [`STEPS`]. The walk asks
//! the steps from the top and the first that answers ends it:
//!
//! - a [`Step::Claim`] is asked for every command. It takes a command from its owner in a context: a workspace (Draw's
//!   keys, Build's stand-ins), a focused panel (the timeline's frames), a running gesture (Cancel discarding a stroke).
//!   `None` lets the walk go on.
//! - [`Step::Settle`] has the panels finish what they have open (a field's edit commits, a timeline drag ends). A command
//!   that cannot run yet waits its turn behind that work (`Core::defer`), silently.
//! - a [`Step::Owner`] is asked only for the commands of its [`Owner`] (`CommandId::info().owner`). Every owner has
//!   exactly one, so no command reaches two owners. An owner whose feature has not landed has no route yet (`None`), and
//!   its commands answer `Effect::NotAvailable`, as does a route that answers `None`.
//!
//! A feature package lands by giving its owner's row a route (`Some(crate::text::route)`) and its commands that owner in
//! `commands/metadata/data.rs`. Each row has a line of its own between comment lines, so packages landing at the same time
//! do not edit the same lines.

use super::{warn, Core};
use crate::commands::{Command, CommandId, Context, Effect, Owner};

/// A feature's answer to a registry command, or `None` when it does not answer this one.
pub(crate) type Route = fn(&mut Core, CommandId) -> Option<Vec<Effect>>;

/// One step of the walk (the module documentation says how each is asked).
pub(crate) enum Step {
    Claim(Route),
    Settle,
    Owner(Owner, Option<Route>),
}

/// The walk, in order. Claims before an owner's row take its commands only in their context; owners above `Settle` answer
/// without waiting for the panels.
pub(crate) const STEPS: &[Step] = &[
    // Draw's own commands (its tools, tip keys, colours, mirror) change only its state.
    Step::Claim(draw_studio),
    // Escape discards the stroke in progress.
    Step::Claim(draw_discard),
    // Escape ends Join's attach pick.
    Step::Claim(attach_cancel),
    // Isolate (`toggle-isolate`): every joint drag after it poses the joint alone, until it is turned off.
    Step::Claim(isolate),
    // The mark opens its menu at once, as today's `showMenu`: it finishes nothing, the command a row runs does.
    Step::Owner(Owner::Menu, Some(menu)),
    // Escape cancels the effect gesture in progress.
    Step::Claim(vfx_cancel),
    // Build answers its own commands while it is active, and the everyday ones it stands in for (Delete deletes the part,
    // Ctrl+D duplicates it); outside Build, "Edit in Build" switches the workspace.
    Step::Claim(build),
    // The effects panel.
    Step::Owner(Owner::Vfx, Some(vfx)),
    // Copy, Cut and Paste while the timeline has the keyboard are its frames' (`layer-timeline.mjs` `copySelection`).
    Step::Claim(timeline_clipboard),
    // The timeline's transport, frames and keys.
    Step::Owner(Owner::Timeline, Some(timeline)),
    // Escape while playing stops playback; Select all and Escape while the timeline has the keyboard are its own.
    Step::Claim(timeline_focus),
    // The stage header's switches and the canvas preferences are settings: they are saved, and the stage follows them.
    Step::Claim(stage_setting),
    // Scene properties: Properties shows the scene (today's `state.inspectorContext = 'scene'`).
    Step::Claim(scene_settings),
    // Fit selection measures the selection on the stage.
    Step::Claim(zoom_selection),
    // Delete with the timeline focused deletes its frames, as today's timeline hotkeys do.
    Step::Claim(timeline_delete),
    // The rail's tools and the zoom are stage events.
    Step::Claim(stage_command),
    // Going to the background must not wait for the panels: the system may end the application first.
    Step::Owner(Owner::Lifecycle, Some(super::lifecycle::route)),
    // Every panel finishes what it has open; what cannot run yet waits its turn.
    Step::Settle,
    // A page or dialog of the window: the front end shows it in this turn.
    Step::Owner(Owner::Shell, Some(shell)),
    // Open, save and the other file commands.
    Step::Owner(Owner::Files, Some(files)),
    // The developer tools.
    #[cfg(feature = "devtools")]
    Step::Owner(Owner::Developer, Some(developer)),
    // The docked window's panels and layouts.
    Step::Owner(Owner::Dock, Some(dock)),
    // The Library panel.
    Step::Owner(Owner::Library, Some(library)),
    // Moving the keyboard between the window's regions.
    Step::Owner(Owner::Focus, Some(focus)),
    // A movieclip: Edit enters the selected one, Done and Cancel leave it, publishing the edit or not.
    Step::Claim(movieclip),
    // Undo, redo, a selection or camera action on a project that is on its worker waits its turn behind that work.
    Step::Claim(document_busy),
    // Undo and Redo.
    Step::Owner(Owner::History, Some(history)),
    // The selection's actions: copy, paste, delete, duplicate, order, flip, nudge.
    Step::Owner(Owner::Selection, Some(selection)),
    // The camera's actions.
    Step::Owner(Owner::Camera, Some(camera)),
    // The editor's view state (Edit together).
    Step::Owner(Owner::ViewState, Some(view_state)),
    // Add text and Edit text.
    Step::Owner(Owner::Text, None),
    // Every export.
    Step::Owner(Owner::Export, None),
    // Pictures, backgrounds and other applications' projects.
    Step::Owner(Owner::Import, None),
    // Sharing with other applications.
    Step::Owner(Owner::Share, None),
    // Join, attach, combine, disconnect, the segment values, Locate.
    Step::Owner(Owner::Figures, Some(crate::figures::route)),
    // Motion paths.
    Step::Owner(Owner::MotionPaths, None),
    // Rigs.
    Step::Owner(Owner::Rig, Some(crate::builder::rig::route)),
    // Draw's pixel selection and clipboard.
    Step::Owner(Owner::DrawSelection, None),
    // Home and the project list.
    Step::Owner(Owner::Home, None),
    // The Settings page, custom shortcuts, languages.
    Step::Owner(Owner::Settings, None),
    // Movieclips: the dialog that makes one, Extend, Break apart, Bake, Export.
    Step::Owner(Owner::Movieclip, Some(crate::movieclips::route)),
    // The Properties panel's own dialogs: the Background dialog.
    Step::Owner(Owner::Properties, Some(crate::inspector::background::route)),
    // Commands whose feature has no owner yet.
    Step::Owner(Owner::NotYet, None),
];

/// Which step answered a command (what the routing tests read).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The claim at this index of [`STEPS`].
    Claim(usize),
    /// The panels could not finish yet: the command waits its turn.
    Waits,
    /// The owner's row, with whether a route answered (`false`: not available).
    Owner(Owner, bool),
}

/// Runs a registry command: the first step of [`STEPS`] that answers it.
pub(super) fn run(core: &mut Core, id: CommandId) -> Vec<Effect> { walk(core, id).1 }

/// Whether the core answers `id` at all (its owner has a route, or a claim takes it in some context): a front end shows
/// it enabled only then. Static: it asks no feature's state.
pub(crate) fn answered(id: CommandId) -> bool {
    let owner = id.info().owner;
    STEPS.iter().any(|step| matches!(step, Step::Owner(row, Some(_)) if *row == owner))
        || crate::drawing::studio::Studio::handles(id)
        || crate::builder::handles(crate::builder::in_build(id))
        || Core::stage_command(id, None, None).is_some()
        || Core::stage_setting(id).is_some()
        || matches!(id, CommandId::SceneSettings | CommandId::ZoomSelection | CommandId::ToggleIsolate | CommandId::EditInBuildMode
            | CommandId::MovieclipEdit | CommandId::MovieclipDone | CommandId::MovieclipCancel | CommandId::Cancel)
}

pub(crate) fn walk(core: &mut Core, id: CommandId) -> (Answer, Vec<Effect>) {
    let owner = id.info().owner;
    let mut effects = Vec::new();
    for (index, step) in STEPS.iter().enumerate() {
        match step {
            Step::Claim(route) => if let Some(answer) = route(core, id) { effects.extend(answer); return (Answer::Claim(index), effects); },
            Step::Settle => if !core.finish_panels(&mut effects) { effects.extend(core.defer(Command::Run(id))); return (Answer::Waits, effects); },
            Step::Owner(row, route) if *row == owner => {
                let answer = route.and_then(|route| route(core, id));
                let answered = answer.is_some();
                effects.extend(answer.unwrap_or_else(|| vec![Effect::NotAvailable(id)]));
                return (Answer::Owner(owner, answered), effects);
            }
            Step::Owner(..) => {}
        }
    }
    // Unreachable while every owner has its row (the tests below hold the table to that).
    effects.push(Effect::NotAvailable(id));
    (Answer::Owner(owner, false), effects)
}

/// A document action's result as its effects: a new frame for its revision, or the refusal.
fn edited(result: Result<(), crate::i18n::Msg>) -> Vec<Effect> {
    vec![match result { Ok(()) => Effect::RequestFrame, Err(message) => warn(message) }]
}

fn draw_studio(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if let Some(action) = crate::drawing::pixels::Action::from_command(id) {
        return Some(core.draw_event(crate::drawing::studio::Event::Pixels { token: None, action }));
    }
    let changed = core.draw.studio_mut().run(id, core.now)?;
    if changed { core.draw.finish(); }
    Some(Vec::new())
}

fn draw_discard(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    (id == CommandId::Cancel && core.draw.discard()).then(|| vec![Effect::RequestFrame])
}

fn attach_cancel(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if id != CommandId::Cancel || core.tools.as_ref().is_none_or(|tools| tools.attaching().is_none()) { return None; }
    if let Some(tools) = &mut core.tools { tools.end_attach(); }
    Some(vec![Effect::RequestFrame])
}

fn isolate(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if id != CommandId::ToggleIsolate { return None; }
    if let Some(tools) = &mut core.tools {
        let on = !tools.hold(crate::tools::Hold::IsolateMode);
        tools.set_hold(crate::tools::Hold::IsolateMode, on);
    }
    Some(Vec::new())
}

fn menu(core: &mut Core, _: CommandId) -> Option<Vec<Effect>> { Some(core.open_mark_menu()) }

fn vfx_cancel(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    (id == CommandId::Cancel && core.vfx.cancellable()).then(|| core.vfx.cancel(&mut core.documents, &mut core.session))
}

fn build(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> { core.build_run(id) }

fn vfx(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    Some(core.vfx_event(crate::vfx::Event::Action { id, payload: crate::vfx::Payload::None }))
}

/// The timeline has the keyboard and no text field is being typed in.
fn timeline_keys(core: &Core) -> bool {
    core.focus.area() == Some(crate::focus::FocusArea::Timeline) && core.focus.text_entry().is_none()
}

fn timeline_clipboard(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    use crate::timeline::Edit;
    let edit = match id { CommandId::Copy => Edit::Copy, CommandId::Cut => Edit::Cut, CommandId::Paste => Edit::Paste, _ => return None };
    timeline_keys(core).then(|| core.timeline_event(crate::timeline::Event::Edit(edit)))
}

fn timeline_action(core: &mut Core, id: CommandId) -> Vec<Effect> {
    let payload = if matches!(id, CommandId::FirstFrame | CommandId::PreviousFrame | CommandId::NextFrame | CommandId::LastFrame) {
        crate::timeline::Payload::GlobalNavigation
    } else { crate::timeline::Payload::None };
    let now = core.now;
    core.timeline_event(crate::timeline::Event::Action { id, payload, now })
}

fn timeline(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> { Some(timeline_action(core, id)) }

fn timeline_focus(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let takes = (id == CommandId::Cancel && core.timeline.playing()) || (matches!(id, CommandId::SelectAll | CommandId::Cancel) && timeline_keys(core));
    takes.then(|| timeline_action(core, id))
}

fn stage_setting(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    use crate::settings::SettingId;
    let setting = Core::stage_setting(id)?;
    let value = match setting {
        SettingId::MarqueeSelection => styk_doc::Value::str(if core.settings.value(setting).as_str() == Some("bounds") { "origins" } else { "bounds" }),
        _ => styk_doc::Value::Bool(!core.settings.value(setting).as_bool().unwrap_or(false)),
    };
    let now = core.now;
    Some(core.settings_event(crate::settings::Event::Set { id: setting, value, now }).into_iter().chain([Effect::RequestFrame]).collect())
}

fn scene_settings(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if id != CommandId::SceneSettings { return None; }
    core.view.set_context(crate::view_state::InspectorContext::Scene);
    Some(vec![Effect::RequestFrame])
}

fn zoom_selection(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if id != CommandId::ZoomSelection { return None; }
    let stage = core.stage();
    if let (Some(tools), Some(stage)) = (&mut core.tools, stage) && let Err(message) = tools.fit_selection(&mut core.documents, &stage, &core.view) {
        return Some(vec![warn(message)]);
    }
    Some(Vec::new())
}

fn timeline_delete(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if id != CommandId::Delete || !timeline_keys(core) { return None; }
    let now = core.now;
    Some(core.timeline_event(crate::timeline::Event::Action { id: CommandId::DeleteFrame, payload: crate::timeline::Payload::None, now }))
}

fn stage_command(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let stage = core.stage();
    let event = Core::stage_command(id, stage.as_ref().and_then(|stage| stage.view()), stage.as_ref().and_then(|stage| stage.viewport()))?;
    Some(core.stage_event(event).into_iter().chain([Effect::RequestFrame]).collect())
}

fn shell(_: &mut Core, id: CommandId) -> Option<Vec<Effect>> { Some(vec![Effect::ShellCommand(id)]) }

fn files(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    // A picker or a file request is on its way: this one waits behind it.
    if core.pickers.pending() || core.file_waiting.is_some() { return Some(core.defer(Command::Run(id))); }
    Some(crate::file_actions::request(id, &core.documents).map(|request| core.file_request(request)).unwrap_or_default())
}

#[cfg(feature = "devtools")]
fn developer(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> { Some(core.dev_extension_dispatch(crate::dev_extension::command(id))) }

fn dock(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let focused = core.focus.focused().filter(|id| core.dock.panel_of(*id).is_some())
        .or_else(|| core.focus.focused_area().and_then(|area| core.dock.region_panel_target(area)));
    let asked = core.dock.run(id, focused, core.overlays.now());
    Some(core.dock_effects(asked))
}

fn library(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let cx = library_cx!(core);
    let mut effects = core.library.run(id, &cx);
    effects.extend(core.library_asks());
    Some(effects)
}

fn focus(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    core.focus.set_regions(core.dock.regions());
    Some(core.focus.cycle_area(id == CommandId::FocusNextRegion).map(Effect::FocusTarget).into_iter().collect())
}

fn movieclip(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    if !matches!(id, CommandId::MovieclipEdit | CommandId::MovieclipDone | CommandId::MovieclipCancel) { return None; }
    let Some(document) = core.documents.active().map(|d| d.id()) else { return Some(Vec::new()); };
    let request = if id == CommandId::MovieclipEdit {
        let selected = core.documents.active().and_then(|doc| doc.view().ok().and_then(|view| view.selection.uid));
        match selected.and_then(|uid| core.movieclip_of(uid)) {
            Some(type_id) => crate::documents::Request::EnterMovieclip { document, type_id },
            None => return Some(vec![warn(crate::i18n::Msg::new("errors.editorMovieclips.selectAMovieclip"))]),
        }
    } else {
        crate::documents::Request::LeaveMovieclip { document, save: id == CommandId::MovieclipDone }
    };
    Some(core.file_request(request))
}

fn document_busy(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let waits = matches!(id.info().owner, Owner::History | Owner::Selection | Owner::Camera)
        && core.documents.active().is_some_and(|document| document.view().is_err());
    waits.then(|| core.defer(Command::Run(id)))
}

fn history(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    // The pixels of the entry's drawing commits go with it (the session names them before it moves).
    core.draw.replay(&mut core.documents, id == CommandId::Redo);
    let mut context = Context { documents: &mut core.documents, view: &mut core.view, session: &mut core.session };
    Some(edited(crate::history::run(&mut context, id)))
}

fn selection(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let depth = core.settings.value(crate::settings::SettingId::PasteDepth);
    let mut context = Context { documents: &mut core.documents, view: &mut core.view, session: &mut core.session };
    Some(edited(crate::selection_actions::run(&mut context, id, core.shift, depth.as_str().unwrap_or("same"))))
}

fn camera(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    let mut context = Context { documents: &mut core.documents, view: &mut core.view, session: &mut core.session };
    Some(edited(crate::camera_actions::run(&mut context, id)))
}

fn view_state(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    // `toggle-range-edit`: Edit together on or off. The stage's holds act on their press and release (`Core::invoke`),
    // and Isolate before this (`toggle-isolate`).
    if id == CommandId::ToggleRangeEdit {
        let on = !core.view.apply_range() && core.view.edit_range().len() > 1;
        core.view.set_apply_range(on);
    }
    Some(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::Documents;

    /// Fails to compile when an owner is added without being listed in `Owner::ALL`.
    fn listed(owner: Owner) -> bool {
        match owner {
            Owner::History | Owner::Selection | Owner::Camera | Owner::ViewState | Owner::Files | Owner::Timeline | Owner::Vfx
            | Owner::Dock | Owner::Focus | Owner::Library | Owner::Menu | Owner::Shell | Owner::Lifecycle | Owner::Text
            | Owner::Export | Owner::Import | Owner::Share | Owner::Figures | Owner::MotionPaths | Owner::Rig
            | Owner::DrawSelection | Owner::Home | Owner::Settings | Owner::Movieclip | Owner::Properties | Owner::NotYet => Owner::ALL.contains(&owner),
            #[cfg(feature = "devtools")]
            Owner::Developer => Owner::ALL.contains(&owner),
        }
    }

    #[test]
    fn every_owner_has_exactly_one_row() {
        for &owner in Owner::ALL {
            assert!(listed(owner));
            let rows = STEPS.iter().filter(|step| matches!(step, Step::Owner(row, _) if *row == owner)).count();
            assert_eq!(rows, 1, "{owner:?} must have exactly one row in the walk");
        }
        assert_eq!(STEPS.iter().filter(|step| matches!(step, Step::Settle)).count(), 1, "the panels settle once");
    }

    #[test]
    fn every_command_is_answered_by_exactly_one_route() {
        // On a core with no project (Animate, nothing focused, nothing playing), every command ends the walk at exactly
        // one step: its own owner's row, or a claim that takes it in this context. None falls off the end, none reaches
        // another owner's row, and one whose owner has no route yet answers "not available".
        let mut claimed = Vec::new();
        for &id in CommandId::ALL {
            let mut core = Core::new(Documents::new());
            let (answer, effects) = walk(&mut core, id);
            let owner = id.info().owner;
            match answer {
                Answer::Owner(row, answered) => {
                    assert_eq!(row, owner, "{} reached the row of {row:?}, not its owner's", id.id());
                    let routed = STEPS.iter().any(|step| matches!(step, Step::Owner(row, Some(_)) if *row == owner));
                    if !routed { assert!(!answered && effects.contains(&Effect::NotAvailable(id)), "{}: an owner with no route answers not available: {effects:?}", id.id()); }
                    if !answered { assert!(effects.contains(&Effect::NotAvailable(id)), "{}: {effects:?}", id.id()); }
                }
                Answer::Claim(index) => {
                    assert!(matches!(STEPS[index], Step::Claim(_)));
                    claimed.push(id);
                }
                Answer::Waits => panic!("{}: with no project nothing is open for the panels to finish", id.id()),
            }
        }
        // With nothing in their context the claims answer only commands no owner has yet (Draw's own commands, the tools
        // and the zoom, the switches), and Isolate, which answers before the panels settle.
        assert!(claimed.contains(&CommandId::ToolSelect) && claimed.contains(&CommandId::DrawingBrush), "{claimed:?}");
        for id in claimed {
            let owner = id.info().owner;
            assert!(owner == Owner::NotYet || id == CommandId::ToggleIsolate, "{} ({owner:?}) was taken by a claim with nothing in its context", id.id());
        }
    }
}
