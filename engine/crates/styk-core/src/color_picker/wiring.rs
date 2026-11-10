//! The picker's routes through the application core: the popover opened from a colour row, its events, the overlay
//! host's close checks and closes, the project palette's session commands. `Core` only calls these.

use std::sync::Arc;

use styk_doc::Value;

use super::{model, palette, Context, Event, Picker, ProjectEdit, Request, Update};
use crate::answers::{self, Session};
use crate::commands::Effect;
use crate::documents::Documents;
use crate::focus::FocusState;
use crate::i18n::{Msg, Presentation};
use crate::inspector::{self, Panel};
use crate::overlay::host::{Event as Overlay, Host};
use crate::overlay::{self as stack, Kind};
use crate::view_state::ViewState;

/// The parts of the core a picker route touches.
pub(crate) struct Parts<'a> {
    pub picker: &'a mut Picker,
    pub inspector: &'a mut Panel,
    pub documents: &'a mut Documents,
    pub view: &'a mut ViewState,
    pub session: &'a mut Session,
    pub overlays: &'a mut Host,
    pub focus: &'a mut FocusState,
    pub presentation: &'a Presentation,
}

/// The active document's palette (`_styk.palette.colors`), `None` without a document.
pub(crate) fn project_colors(documents: &Documents) -> Option<Vec<Arc<str>>> {
    let records = documents.active()?.records().ok()?;
    Some(palette::project_colors(records.path(&["_styk", "palette"])))
}

fn carry(update: crate::overlay::host::Update) -> Vec<Effect> {
    let mut effects: Vec<Effect> = update.effects.into_iter().map(Effect::Overlay).collect();
    effects.extend(update.dismissed.map(Effect::MessageDismissed));
    effects
}

impl Parts<'_> {
    /// After an Inspector event: a new picker request opens the popover on it (a popover already open closes
    /// first, as `active?.()` did).
    pub(crate) fn inspector_opened(&mut self, effects: &mut Vec<Effect>) {
        let Some(request) = self.inspector.picker().cloned() else { return };
        if self.picker.request() == Some(request.id) || !effects.iter().any(|effect| matches!(effect, Effect::PickColor(_))) {
            return;
        }
        if let Some(overlay) = self.picker.overlay() {
            effects.extend(self.close(overlay));
        }
        let anchor = self.focus.focused();
        let open = Request {
            request: request.id,
            target: request.target,
            anchor,
            anchor_rect: anchor.and_then(|id| self.overlays.bounds_of(id)),
            paint: request.paint.clone(),
            gradients: request.gradients,
            alpha: request.alpha,
            live: false,
            title: Msg::new("colorPicker.fill"),
            placement: model::Placement::Side,
        };
        let known: Vec<u64> = self.overlays.stack().entries().iter().map(|entry| entry.id).collect();
        let now = self.overlays.now();
        // The overlay opens with the popover's targets; the model below re-registers them as they change.
        let update = self.overlays.event(Overlay::OpenOverlay { kind: Kind::Popover, guarded: true, targets: Vec::new(), initial: None }, self.focus, now);
        let Some(overlay) = self.overlays.stack().entries().iter().map(|entry| entry.id).find(|id| !known.contains(id)) else {
            effects.extend(carry(update));
            return;
        };
        effects.extend(carry(update));
        if let Err(message) = self.picker.open(overlay, open) {
            effects.extend(self.close(overlay));
            effects.push(crate::commands::Effect::Notice(crate::commands::Notice { message, severity: crate::commands::Severity::Warning }));
            return;
        }
        self.register(overlay, true);
    }

    /// Registers the popover's focus targets; on open, focus goes to the hex field (`$('[data-hex]').focus()`).
    fn register(&mut self, overlay: u64, opening: bool) {
        let project = project_colors(self.documents);
        let Some(model) = self.picker.model(project.as_deref()) else { return };
        self.overlays.stack_mut().register_targets(overlay, model::targets(&model), self.focus);
        if opening {
            self.focus.focus(model::ids::HEX);
        }
    }

    fn close(&mut self, overlay: u64) -> Vec<Effect> {
        let now = self.overlays.now();
        let update = self.overlays.event(Overlay::CloseOverlay(overlay), self.focus, now);
        let mut effects = Vec::new();
        self.overlay_effects(&update.effects, &mut effects);
        effects.extend(carry(update));
        effects
    }

    /// The host's effects that concern the popover: a close check answered (Escape closes the palettes menu first)
    /// and a close reported to the picker and the Inspector.
    pub(crate) fn overlay_effects(&mut self, from_host: &[stack::Effect], effects: &mut Vec<Effect>) {
        for effect in from_host {
            match *effect {
                stack::Effect::CheckClose { id, reason } if self.picker.overlay() == Some(id) => {
                    let allow = self.picker.may_close(reason);
                    let now = self.overlays.now();
                    let update = self.overlays.event(Overlay::ResolveClose { id, allow }, self.focus, now);
                    let nested = update.effects.clone();
                    effects.extend(carry(update));
                    self.overlay_effects(&nested, effects);
                }
                stack::Effect::Closed { id, .. } => {
                    if let Some(close) = self.picker.closed(id) {
                        effects.extend(self.inspector.update(self.documents, self.view, self.session, self.presentation, inspector::Event::Paint(close)));
                    }
                }
                _ => {}
            }
        }
    }

    /// An event of the popover's controls.
    pub(crate) fn event(&mut self, event: Event, now_ms: u64, salt: u64) -> Vec<Effect> {
        let project = project_colors(self.documents);
        let context = Context { project: project.as_deref(), now_ms, salt, presentation: self.presentation };
        let update = self.picker.update(event, &context);
        self.apply(update)
    }

    fn apply(&mut self, update: Update) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(paint) = update.paint {
            let committing = matches!(paint, inspector::PaintEvent::Commit { .. });
            effects.extend(self.inspector.update(self.documents, self.view, self.session, self.presentation, inspector::Event::Paint(paint)));
            if committing {
                let result = match self.inspector.picker() {
                    Some(request) if Some(request.id) == self.picker.request() => request.error.clone().map_or(Ok(()), Err),
                    _ => Err(Msg::new("errors.app.selectionChangedReopenTheColorPicker")),
                };
                self.picker.committed(result);
            }
        }
        if let Some(edit) = update.project {
            let result = self.project(edit);
            if result.is_ok() {
                effects.push(Effect::RequestFrame);
            }
            let after = self.picker.project_edited(result);
            effects.extend(after.focus.map(Effect::FocusTarget));
        }
        if update.close
            && let Some(overlay) = self.picker.overlay()
        {
            effects.extend(self.close(overlay));
        }
        effects.extend(update.focus.map(Effect::FocusTarget));
        if let Some(overlay) = self.picker.overlay() {
            self.register(overlay, false);
        }
        effects
    }

    /// One project palette command: one history entry.
    fn project(&mut self, edit: ProjectEdit) -> Result<(), Msg> {
        let id = self.documents.active().map(|document| document.id()).ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
        let strings = |colors: &[Arc<str>]| Value::array(colors.iter().map(|color| Value::str(color)).collect());
        let (method, args) = match &edit {
            ProjectEdit::Add(color) => ("addPaletteColor", vec![Value::str(color)]),
            ProjectEdit::AddMany(colors) => ("addPaletteColors", vec![strings(colors)]),
            ProjectEdit::Remove(color) => ("removePaletteColor", vec![Value::str(color)]),
            ProjectEdit::Move(color, index) => ("movePaletteColor", vec![Value::str(color), Value::Num(*index as f64)]),
        };
        answers::call(self.documents, id, method, &args, self.session).map(|_| ())
    }

    /// After every dispatch: a popover whose Inspector request is gone (another document, a new request) closes.
    pub(crate) fn refresh(&mut self) -> Vec<Effect> {
        let Some(overlay) = self.picker.overlay() else { return Vec::new() };
        let live = self.inspector.picker().map(|request| request.id);
        if live != self.picker.request() || !self.overlays.stack().entries().iter().any(|entry| entry.id == overlay) {
            let effects = self.close(overlay);
            // The host may have closed it already (its own teardown): the picker lets go either way.
            self.picker.closed(overlay);
            return effects;
        }
        Vec::new()
    }
}
