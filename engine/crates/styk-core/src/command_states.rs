//! Every registry command's state, for a front end that composes its own menus, sheets and bars from the one registry (a
//! phone's interface, which has no desktop menus): its label in the interface's language, whether it can run now and why
//! not, and whether a toggle is on. The state comes from the same gates and toggles the core's own menus read
//! ([`crate::menus`], [`crate::commands::Info::availability`]); nothing here runs a command.

use crate::app::Core;
use crate::commands::{Availability, CommandId, Gates, Mode, Owner};
use crate::i18n::Label;

/// One command as a front end shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandState {
    pub id: CommandId,
    /// The registry's label in the interface's language.
    pub label: String,
    pub availability: Availability,
    /// A toggle's state (`Some(true)` shows a check); `None` for a command that is not a toggle the core tracks.
    pub checked: Option<bool>,
}

/// Complete inputs to the projected registry. A native front end may reuse the labels while
/// these are equal; executing a command still checks its live gates, never a cached projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandProjection {
    gates: Gates,
    checked: Vec<CommandId>,
    locale: &'static str,
}

impl Core {
    pub fn command_projection(&self) -> CommandProjection {
        CommandProjection { gates: self.command_gates(), checked: self.checked_commands(), locale: self.presentation().locale() }
    }

    /// What the registry's gates read now: the workspace's mode and the active document's selection. A phone has none of
    /// the desktop's window capabilities (new windows, recent files, updates, feedback).
    pub fn command_gates(&self) -> Gates {
        let mode = match self.dock().workspace() {
            crate::layout::Workspace::Draw => Mode::Draw,
            crate::layout::Workspace::Rig => Mode::Build,
            _ => Mode::Animate,
        };
        let mut gates = Gates { mode: Some(mode), desktop: false, new_window: false, recent_files: false, updates: false, feedback: false, update_ready: false, figure: false, selection_count: 0, selected_joint: false, movieclip: false, text: false, movieclip_session: false, camera_session: false, pixels: false, appearance: false };
        // A copied part's appearance is local to the active builder. Include it in the projection key,
        // so Paste refreshes even though Copy does not change the document's revision or selection.
        gates.appearance = mode == Mode::Build && self.builder().model().can_paste;
        if let Some(document) = self.documents.active() {
            let selection = crate::inspector::facts::selection(document);
            gates.figure = selection.uid.is_some() || !selection.uids.is_empty();
            gates.selection_count = selection.uids.len().max(usize::from(selection.uid.is_some()));
            gates.selected_joint = selection.joint >= 0;
            // What kind of figure it is comes from the resolved instance facts the Inspector's worker made for this revision
            // and selection, as the menus read it: while they are pending the kind-dependent commands stay disabled.
            if let Some(figure) = selection.uid.or_else(|| selection.uids.first().copied()).and_then(|uid| self.inspector().instance_of(document, uid)) {
                gates.movieclip = figure.movieclip.is_some();
                gates.text = !figure.texts.is_empty();
            }
        }
        gates
    }

    /// Every command of the registry, in its order ([`CommandId::ALL`]), with its state now. A command whose feature has no
    /// handler yet is disabled as "not available", as [`Core::dispatch`] answers it.
    pub fn command_states(&self) -> Vec<CommandState> {
        let CommandProjection { gates, checked: on, .. } = self.command_projection();
        CommandId::ALL
            .iter()
            .map(|&id| {
                let info = id.info();
                // Build-only commands are claimed before the owner walk. Use its actual handler list;
                // do not enable unimplemented rows (e.g. AddSpriteSegment), nor Finish outside a draft.
                let implemented = info.owner != Owner::NotYet
                    || (info.modes == [Mode::Build] && crate::builder::handles(id));
                CommandState {
                    id,
                    label: self.presentation().label(&Label::key(info.label)),
                    availability: info.availability(&gates, implemented),
                    checked: crate::menus::TOGGLES.contains(&id).then(|| on.contains(&id)),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Disabled, Requirement};

    #[test]
    fn every_command_has_its_label_and_a_state_from_the_registrys_gates() {
        let core = Core::new(crate::documents::Documents::new());
        let states = core.command_states();
        assert_eq!(states.iter().map(|state| state.id).collect::<Vec<_>>(), CommandId::ALL, "every command, in the registry's order");
        let state = |id: CommandId| states.iter().find(|state| state.id == id).expect("listed");
        // Labels are the interface's words, not catalogue keys.
        assert_eq!(state(CommandId::Undo).label, core.presentation().label(&Label::key(CommandId::Undo.info().label)));
        assert_ne!(state(CommandId::Undo).label, CommandId::Undo.info().label, "a label is the catalogue's words, not its key");
        assert!(states.iter().all(|state| !state.label.is_empty()), "every command has a label");
        // Nothing is selected: a command that needs a figure says so.
        let figure = CommandId::ALL.iter().copied().find(|id| id.info().owner != Owner::NotYet && id.info().modes.is_empty() && id.info().requires == [Requirement::Figure]).expect("a figure command");
        assert_eq!(state(figure).availability.disabled, Some(Disabled::Requirement(Requirement::Figure)));
        // A command whose feature has no handler is not available, as `dispatch` answers it.
        assert_eq!(state(CommandId::AddSpriteSegment).availability.disabled, Some(Disabled::NotAvailable));
        // Split is implemented but scoped to Build. It must not be offered on the Animate canvas.
        assert_eq!(state(CommandId::SplitSegment).availability.disabled, Some(Disabled::Mode(Mode::Build)));
        assert!(state(CommandId::SplitSegment).availability.hidden);
        // Toggles carry their state; a phone has no desktop window capabilities.
        assert_eq!(state(CommandId::ToggleGrid).checked, Some(false));
        assert_eq!(state(CommandId::Undo).checked, None);
        let gates = core.command_gates();
        assert!(!gates.desktop && !gates.new_window && gates.mode == Some(Mode::Animate) && !gates.figure);
    }
}
