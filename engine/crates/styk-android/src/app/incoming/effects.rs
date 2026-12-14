//! The `effects` part's messages: the lanes' presses and drags, choosing an effect, its commands, its values, adding one.

use std::sync::Arc;

use styk_core::commands::{Command, CommandId};
use styk_core::inspector::FieldEvent;
use styk_core::timeline::effects::{Event as Lane, Filter, Handle};
use styk_core::vfx::model::{CatalogueId, CatalogueMode, Control, Filter as List, Scope};
use styk_core::vfx::{Event as Panel, Payload, PopupKind};

use super::{unknown, Turn};
use crate::app::facts::effects::open_fields;
use crate::wire::Read;

/// The Filter and Scope changes invalidate the VFX worker's projection. Never open a popup
/// against the previous target (racy PREPARING notices or effects on the wrong figure).
/// The worker wakes the host when it finishes; no timers, blocking or spinning.
pub(crate) struct CatalogueIntent {
    document: u64,
    lineage: u64,
    revision: u64,
    tick: f64,
    uids: Vec<u32>,
    joint: i64,
    picture: bool,
    presets: bool,
    scoped: bool,
}

impl CatalogueIntent {
    fn new(turn: &Turn<'_>, picture: bool, presets: bool) -> Option<Self> {
        let doc = turn.host.core.documents.active()?;
        let view = doc.view().ok()?;
        Some(Self {
            document: doc.id().get(), lineage: doc.lineage(), revision: doc.revision(),
            tick: view.tick as f64, uids: view.selection.uids.clone(), joint: view.selection.joint as i64,
            picture, presets, scoped: false,
        })
    }

    fn current(&self, turn: &Turn<'_>) -> bool {
        turn.host.core.documents.active().is_some_and(|doc| {
            doc.id().get() == self.document && doc.lineage() == self.lineage && doc.revision() == self.revision
                && doc.view().is_ok_and(|view| {
                    view.tick as f64 == self.tick && self.uids == view.selection.uids && view.selection.joint as i64 == self.joint
                })
        })
    }
}

/// Called after the host has polled its workers and before publishing the next snapshot.
pub(crate) fn advance(turn: &mut Turn<'_>) {
    let Some(mut ask) = turn.state.catalogue.take() else { return };
    if !ask.current(turn) { return; }
    let unavailable = |t: &Turn<'_>| t.host.core.vfx().pending() || t.host.core.vfx().model().identity.is_none();
    if unavailable(turn) {
        turn.state.catalogue = Some(ask);
        return;
    }
    every_effect(turn);
    if unavailable(turn) {
        turn.state.catalogue = Some(ask);
        return;
    }
    if !ask.scoped {
        turn.host.send(Command::Vfx(Panel::Scope(if ask.picture { Scope::Scene } else { Scope::Selection })));
        ask.scoped = true;
        if unavailable(turn) {
            turn.state.catalogue = Some(ask);
            return;
        }
    }
    turn.host.send(Command::Vfx(Panel::CatalogueMode(if ask.presets { CatalogueMode::Presets } else { CatalogueMode::Effects })));
    let model = turn.host.core.vfx().model();
    let invoker = model.actions.iter().chain(&model.empty_actions).find(|action| action.command == CommandId::VfxCatalogue)
        .map_or(styk_core::focus::FocusId(0), |action| action.focus.id);
    turn.host.send(Command::Vfx(Panel::Open {
        kind: PopupKind::Catalogue { combine: None }, anchor: Default::default(), invoker, keyboard: false,
    }));
}

/// The phone has no list of the effects panel's own: its chosen row is projected whatever plays at the playhead.
fn every_effect(turn: &mut Turn) {
    if turn.host.core.vfx().model().filter != List::All {
        turn.host.send(Command::Vfx(Panel::Filter(List::All)));
    }
}

fn lane(turn: &mut Turn, event: Lane) {
    turn.host.send(Command::Effects(event));
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    match message {
        "EffectsFilter" => lane(turn, Lane::Filter(if read.u8("filter")? == 1 { Filter::Target } else { Filter::All })),
        "EffectChoose" => {
            let id = read.str("id")?;
            every_effect(turn);
            lane(turn, if id.is_empty() { Lane::Deselect } else { Lane::Select(Arc::from(id)) });
        }
        "EffectPress" => {
            let layer = read.str("layer")?.to_string();
            let lane_index = read.u32("lane")? as usize;
            let tick = read.f64("frame")?;
            let slop = read.f64("slop")?;
            let keys = read.bool("keys")?;
            let handle = match read.u8("handle")? { 1 => Some(Handle::FadeIn), 2 => Some(Handle::FadeOut), _ => None };
            every_effect(turn);
            lane(turn, Lane::Press { layer, lane: lane_index, tick, slop, keys, handle });
        }
        "EffectDrag" => {
            let tick = read.f64("frame")?;
            lane(turn, Lane::Drag { tick });
        }
        "EffectRelease" => lane(turn, Lane::Release),
        "EffectCancel" => lane(turn, Lane::Cancel),
        "EffectStepKey" => {
            let later = read.bool("later")?;
            let far = read.bool("far")?;
            lane(turn, Lane::StepKey { direction: if later { 1 } else { -1 }, shift: far });
        }
        "EffectDelete" => lane(turn, Lane::Delete),
        "EffectRun" => {
            let id = read.str("id")?;
            let name = read.str("command")?;
            let Some(command) = CommandId::from_id(name) else {
                turn.host.notify_failure(format!("there is no command {name}"));
                return Ok(());
            };
            lane(turn, if id.is_empty() { Lane::Run(command) } else { Lane::RunOn(Arc::from(id), command) });
        }
        "EffectEdit" => {
            let index = read.u32("field")? as usize;
            let phase = read.u8("phase")?;
            let number = read.f64("number")?;
            let on = read.bool("on")?;
            let key = read.bool("key")?;
            let Some((binding, control, invoker, disabled, can_key)) = open_fields(&*turn.host)
                .and_then(|(_, fields)| fields.get(index).map(|f| (f.binding.clone(), f.control.clone(), f.focus.id, f.disabled, f.key.is_some()))) else {
                turn.host.notify_failure(format!("the chosen effect has no value {index}"));
                return Ok(());
            };
            if disabled || (key && !can_key) { return Ok(()); }
            if key {
                turn.host.send(Command::Vfx(Panel::Action { id: CommandId::VfxToggleKey, payload: Payload::Binding(binding) }));
                return Ok(());
            }
            match control {
                Control::Number(_) => {
                    let field = |event| Command::Vfx(Panel::Field { binding: binding.clone(), event });
                    match phase {
                        0 => turn.host.send(field(FieldEvent::Focus)),
                        1 if number.is_finite() => turn.host.send(field(FieldEvent::Input(number.to_string()))),
                        2 => {
                            if number.is_finite() { turn.host.send(field(FieldEvent::Input(number.to_string()))); }
                            turn.host.send(field(FieldEvent::Enter));
                        }
                        3 => turn.host.send(field(FieldEvent::Escape)),
                        _ => {}
                    }
                }
                Control::Toggle(_) => turn.host.send(Command::Vfx(Panel::Toggle { binding, value: on })),
                Control::Choice { ref options, .. } if number.is_finite() && options.iter().any(|option| option.value == number && !option.disabled) => turn.host.send(Command::Vfx(Panel::Choose { binding, value: number })),
                Control::Choice { .. } => {}
                Control::Paint(_) => turn.host.send(Command::Vfx(Panel::Open {
                    kind: PopupKind::Paint(binding), anchor: Default::default(), invoker, keyboard: false,
                })),
            }
        }
        "EffectCatalogue" => {
            let picture = read.bool("picture")?;
            let presets = read.bool("presets")?;
            turn.state.catalogue = CatalogueIntent::new(turn, picture, presets);
        }
        "EffectAdd" => {
            let id = read.str("id")?;
            let choice = match id.split_once(':') {
                Some(("effect", id)) => CatalogueId::Effect(Arc::from(id)),
                Some(("preset", id)) => CatalogueId::Builtin(Arc::from(id)),
                Some(("mine", id)) => CatalogueId::User(Arc::from(id)),
                _ => {
                    turn.host.notify_failure(format!("there is no effect {id}"));
                    return Ok(());
                }
            };
            turn.host.send(Command::Vfx(Panel::Action { id: CommandId::VfxAdd, payload: Payload::Catalogue(choice) }));
        }
        "EffectCatalogueClose" => {
            turn.state.catalogue = None;
            if matches!(turn.host.core.vfx().model().popup.as_ref().map(|p| &p.body), Some(styk_core::vfx::model::PopupBody::Catalogue { .. })) {
                turn.host.send(Command::Vfx(Panel::ClosePopup));
            }
        }
        other => return Err(unknown("effects", other)),
    }
    Ok(())
}
