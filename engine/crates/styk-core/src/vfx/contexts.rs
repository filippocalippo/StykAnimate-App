//! A single-flight worker projection of the panel and VFX-specific stage controls.
//! Saved records are COW operands. Only the bounded visible model crosses back to the UI.
use super::{Payload, gizmo, model::*};
use crate::{
    commands::CommandId,
    focus::InputRole,
    frames::{FrameDocument, Wake},
    i18n::{Label, Msg},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use styk_doc::Value;
use styk_services::{SpawnError, Spawner, worker::Worker};
mod fields;
pub(crate) use super::presets::data::{list, object, text};
pub(crate) use fields::*;
pub(crate) fn num(v: &Value, key: &str, default: f64) -> f64 {
    v.get(key).and_then(Value::as_f64).unwrap_or(default)
}
pub(crate) fn flag(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}
pub(crate) fn target_value(t: &Target) -> Value {
    match t {
        Target::Scene => object([("kind", Value::str("scene"))]),
        Target::Figure(uid) => object([
            ("kind", Value::str("figure")),
            ("uid", Value::Num(f64::from(*uid))),
        ]),
        Target::Segment {
            uid,
            handle,
            figure_type,
        } => object([
            ("kind", Value::str("segment")),
            ("uid", Value::Num(f64::from(*uid))),
            ("handleId", Value::Num(f64::from(*handle))),
            ("figureTypeId", Value::Num(f64::from(*figure_type))),
        ]),
    }
}
pub(crate) fn target(v: &Value) -> Option<Target> {
    Some(match text(v, "kind") {
        "scene" => Target::Scene,
        "figure" => Target::Figure(num(v, "uid", 0.) as u32),
        "segment" => Target::Segment {
            uid: num(v, "uid", 0.) as u32,
            handle: num(v, "handleId", 0.) as u32,
            figure_type: num(v, "figureTypeId", 0.) as u32,
        },
        _ => return None,
    })
}
pub(crate) fn clip_id(row: &RowId) -> Option<&str> {
    match row {
        RowId::Clip(id) | RowId::Member { clip: id, .. } => Some(id),
        _ => None,
    }
}
pub(crate) fn local_time(clip: &Value, tick: f64) -> f64 {
    (tick - num(clip, "start", 0.) + num(clip, "offset", 0.)).max(0.)
}
pub(crate) fn selected_clip(selected: &Option<RowId>, id: &str) -> bool {
    selected.as_ref().and_then(clip_id) == Some(id)
}
pub(crate) use super::focus::focus;
pub(crate) fn action(
    command: CommandId,
    payload: Payload,
    key: &'static str,
    disabled: bool,
) -> Action {
    Action {
        command,
        focus: focus((command, format!("{payload:?}")), InputRole::None, None),
        popup: opener(command, &payload),
        danger: command.info().danger,
        payload,
        label: Msg::new(key),
        icon: command.info().icon,
        disabled,
        pressed: None,
        separator_before: false,
    }
}
fn opener(command: CommandId, payload: &Payload) -> Option<super::PopupKind> {
    use super::PopupKind;
    let row = match payload {
        Payload::Row(row) => Some(row),
        Payload::Binding(binding) => Some(&binding.row),
        _ => None,
    };
    let clip = row.and_then(clip_id).map(Id::from);
    match command {
        CommandId::VfxCatalogue => Some(PopupKind::Catalogue { combine: None }),
        CommandId::VfxCombine => clip.map(|clip| PopupKind::Catalogue {
            combine: Some(clip),
        }),
        CommandId::VfxMenu => match payload {
            Payload::Name { id: Some(id), .. } => Some(PopupKind::PresetMenu(id.clone())),
            _ => row.cloned().map(PopupKind::RowMenu),
        },
        CommandId::VfxChannels => match payload {
            Payload::Channel { clip, .. } => Some(PopupKind::Channels(clip.clone())),
            _ => clip.map(PopupKind::Channels),
        },
        CommandId::VfxSavePreset => clip.map(PopupKind::SavePreset),
        CommandId::VfxRenamePreset | CommandId::VfxDeletePreset => match payload {
            Payload::Name { id: Some(id), .. } => Some(if command == CommandId::VfxRenamePreset {
                PopupKind::RenamePreset(id.clone())
            } else {
                PopupKind::DeletePreset(id.clone())
            }),
            _ => None,
        },
        _ => None,
    }
}
pub(crate) fn message(value: &'static Value, key: &str, fallback: &'static str) -> Label {
    Label::key(value.get(key).and_then(Value::as_str).unwrap_or(fallback))
}
pub(crate) fn name(effect: &Value) -> Label {
    effect
        .get("type")
        .and_then(Value::as_str)
        .and_then(styk_eval::vfx::Kind::from_name)
        .map(|kind| {
            message(
                styk_eval::vfx::ui::effect(kind),
                "nameKey",
                "vfxInspector.effects",
            )
        })
        .unwrap_or_else(|| Label::key("vfxInspector.effects"))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Key {
    pub document: crate::identity::DocumentId,
    pub lineage: u64,
    pub revision: u64,
    /// A preview can publish a different frame at the same history revision.
    pub publication: Option<u64>,
    pub tick: f64,
    pub uids: Vec<u32>,
    pub joint: i64,
    pub scene: bool,
    pub generation: u64,
    pub view: crate::stage::View,
    pub playing: bool,
    pub enabled: bool,
    pub camera_enabled: bool,
    pub other_drag: bool,
    pub focus: Option<styk_edit::FocusLock>,
}
#[derive(Clone, Default)]
pub(crate) struct State {
    pub environment: gizmo::Environment,
    pub locale: String,
    pub visible: bool,
    pub scope: Scope,
    pub filter: Filter,
    pub query: String,
    pub selected: Option<RowId>,
    pub open: HashSet<RowId>,
    pub closed: HashSet<RowId>,
    pub advanced: HashSet<RowId>,
    pub first: usize,
    pub count: usize,
    pub channels: HashMap<Id, Vec<Id>>,
}
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub id: RowId,
    pub target: Target,
    pub clip: Option<Value>,
    pub effect: Value,
    pub sampled: Value,
    pub stack: Value,
    pub locked: bool,
    pub index: usize,
    pub count: usize,
    pub active: bool,
    pub scope: bool,
}
impl Row {
    pub fn effect_id(&self) -> &str {
        text(&self.effect, "id")
    }
    pub fn kind(&self) -> Option<styk_eval::vfx::Kind> {
        styk_eval::vfx::Kind::from_name(text(&self.effect, "type"))
    }
}
pub(crate) struct Ready {
    #[cfg(feature = "testing")]
    pub projected_models: usize,
    pub key: Key,
    pub model: Panel,
    pub rows: HashMap<RowId, Row>,
    pub targets: Vec<Target>,
    pub control: Option<gizmo::Control>,
    pub aim_points: HashMap<RowId, gizmo::Point>,
    pub total_ticks: f64,
    pub legacy_targets: Vec<Target>,
    pub legacy_stacks: Vec<(Target, Value)>,
}
pub(crate) struct Request {
    pub cancel: styk_services::Cancel,
    pub key: Key,
    pub state: State,
    pub source: Arc<dyn FrameDocument>,
    pub report: Value,
    pub focus: Option<styk_edit::FocusLock>,
}
pub(crate) struct Lane {
    cancel: Option<styk_services::Cancel>,
    worker: Option<Worker<Request, (Key, Option<Ready>)>>,
    waiting: Option<Request>,
    asked: Option<Key>,
    retired: Vec<Box<dyn Send>>,
}
impl Lane {
    pub fn start(spawner: &dyn Spawner, wake: Wake) -> Result<Self, SpawnError> {
        Ok(Self {
            cancel: None,
            worker: Some(Worker::start(
                spawner,
                "styk VFX projection",
                |r: Request| {
                    let key = r.key.clone();
                    (key, make(r))
                },
                wake,
            )?),
            waiting: None,
            asked: None,
            retired: Vec::new(),
        })
    }
    pub fn request(&mut self, r: Request) {
        self.flush();
        if self.asked.as_ref() != Some(&r.key) && self.retired.len() < 2 {
            if let Some(cancel) = &self.cancel {
                cancel.cancel();
            }
            self.cancel = Some(r.cancel.clone());
            self.asked = Some(r.key.clone());
            if let Some(old) = self.waiting.replace(r) {
                self.retired.push(Box::new(old));
            }
        }
        self.flush();
    }
    fn flush(&mut self) {
        if let Some(worker) = &self.worker {
            if !self.retired.is_empty() {
                self.retired = worker
                    .retire(std::mem::take(&mut self.retired))
                    .err()
                    .unwrap_or_default();
            }
            if let Some(r) = self.waiting.take() {
                self.waiting = worker.submit(r).err();
            }
        }
    }
    pub fn take(&mut self, wanted: &Key) -> Option<Ready> {
        self.flush();
        if self.retired.len() >= 2 {
            return None;
        }
        let answer = self.worker.as_ref().and_then(Worker::take);
        if let Some((key, None)) = &answer {
            if self.asked.as_ref() == Some(key) {
                self.asked = None;
            }
        }
        let ready = answer.and_then(|(_, r)| r);
        let ready = if ready.as_ref().is_some_and(|r| &r.key != wanted) {
            self.retired.push(Box::new(ready));
            None
        } else {
            ready
        };
        self.flush();
        ready
    }
    pub fn retire_ready(&mut self, ready: Option<Ready>) {
        if let Some(ready) = ready {
            self.retired.push(Box::new(ready));
            self.flush();
        }
    }
    pub fn stop(mut self, ready: impl Send + 'static) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(worker) = self.worker.take() {
            worker.shutdown(Box::new((
                ready,
                self.waiting.take(),
                std::mem::take(&mut self.retired),
            )));
        }
    }
}
impl Drop for Lane {
    fn drop(&mut self) {
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if let Some(worker) = self.worker.take() {
            worker.shutdown(Box::new((
                self.waiting.take(),
                std::mem::take(&mut self.retired),
            )));
        }
    }
}

fn owner_name(t: &Target, frame: &Value, report: &Value) -> Label {
    let uid = match t {
        Target::Scene => return Label::key("vfxInspector.scene"),
        Target::Figure(uid) | Target::Segment { uid, .. } => *uid,
    };
    let object = list(frame.get("objects").unwrap_or(&Value::Null))
        .into_iter()
        .find(|o| num(o, "unique_id", 0.) == f64::from(uid));
    let figure = object.and_then(|o| {
        list(report.get("figure_types").unwrap_or(&Value::Null))
            .into_iter()
            .find(|f| f.get("figure_type_id") == o.get("figure_type_id"))
    });
    let name = figure
        .as_ref()
        .map(|f| text(f, "name"))
        .filter(|s| !s.is_empty())
        .map(Label::plain)
        .unwrap_or_else(|| Label::key("vfxInspector.figure"));
    if let Target::Segment { handle, .. } = t {
        Label::Msg(
            Msg::new("vfxInspector.segmentOwner")
                .with("name", name)
                .with(
                    "joint",
                    Msg::new("builderSurfaceUi.jointNumber").with("id", f64::from(*handle)),
                ),
        )
    } else {
        name
    }
}
fn stack(frame: &Value, t: &Target) -> Value {
    let owner = match t {
        Target::Scene => frame.clone(),
        Target::Figure(uid) | Target::Segment { uid, .. } => {
            list(frame.get("objects").unwrap_or(&Value::Null))
                .into_iter()
                .find(|o| num(o, "unique_id", 0.) == f64::from(*uid))
                .unwrap_or(Value::Null)
        }
    };
    let key = match t {
        Target::Segment {
            handle,
            figure_type,
            ..
        } => format!("{figure_type}/{handle}"),
        _ => "figure".into(),
    };
    owner
        .get("_stykVfx")
        .and_then(|v| v.get(&key))
        .cloned()
        .unwrap_or_else(|| Value::array(Vec::new()))
}
pub(crate) fn locked(report: &Value, t: &Target, focus: Option<&styk_edit::FocusLock>) -> bool {
    let layers = report.path(&["_styk", "layers"]);
    let id = match t {
        Target::Scene => "scene".to_string(),
        Target::Figure(uid) | Target::Segment { uid, .. } => styk_edit::vfx::layer_of(layers, *uid),
    };
    focus.is_some_and(|f| f.holds(&id))
        || layers
            .and_then(|l| l.path(&[if id == "scene" { "fixed" } else { "byId" }, &id, "locked"]))
            .is_some_and(Value::truthy)
}

fn make(r: Request) -> Option<Ready> {
    #[cfg(feature = "testing")]
    super::testing::reset_projection();
    // Initialize immutable presentation data on this worker before exposing any usable panel model.
    styk_eval::vfx::ui::catalogue();
    styk_edit::vfx::presets();
    let Request {
        cancel,
        key,
        state,
        source,
        report,
        focus: layer_focus,
    } = r;
    if cancel.is_cancelled() {
        return None;
    }
    let generation = source.snapshot(key.revision, 0)?;
    let prepared = &generation.prepared;
    let frame = styk_edit::editor_frame(&report, prepared, key.tick).ok()?;
    if cancel.is_cancelled() {
        return None;
    }
    let objects = list(frame.get("objects").unwrap_or(&Value::Null));
    let selected: Vec<_> = objects
        .iter()
        .filter(|o| key.uids.contains(&(num(o, "unique_id", 0.) as u32)))
        .collect();
    let targets = if state.scope == Scope::Scene || state.scope == Scope::Selection && key.scene {
        vec![Target::Scene]
    } else if state.scope == Scope::Selection && selected.len() == 1 && key.joint >= 0 {
        let o = selected[0];
        let kind = num(o, "figure_type_id", 0.) as u32;
        let fig = prepared.doc.figures.iter().find(|f| f.id == kind);
        if let Some(segment) = fig
            .filter(|f| f.movieclip.is_none())
            .and_then(|f| f.segments.get(key.joint as usize))
        {
            vec![Target::Segment {
                uid: num(o, "unique_id", 0.) as u32,
                handle: segment.id,
                figure_type: kind,
            }]
        } else {
            selected
                .iter()
                .map(|o| Target::Figure(num(o, "unique_id", 0.) as u32))
                .collect()
        }
    } else {
        selected
            .iter()
            .map(|o| Target::Figure(num(o, "unique_id", 0.) as u32))
            .collect()
    };
    let clips = list(
        report
            .path(&["_styk", "vfxClips", "clips"])
            .unwrap_or(&Value::Null),
    );
    let mut rows = Vec::new();
    let mut legacy_stacks = Vec::new();
    let legacy_targets = selected
        .iter()
        .map(|o| Target::Figure(num(o, "unique_id", 0.) as u32))
        .filter(|t| stack(&frame, t).array_len().unwrap_or(0) > 0)
        .collect();
    for t in &targets {
        if cancel.is_cancelled() {
            return None;
        }
        let matching: Vec<_> = clips
            .iter()
            .filter(|c| c.get("target").and_then(target).as_ref() == Some(t))
            .collect();
        for (index, c) in matching.iter().enumerate() {
            if cancel.is_cancelled() {
                return None;
            }
            let effects = c.get("effects").cloned().unwrap_or(Value::Null);
            let effect = effects.item(0).unwrap_or(Value::Null);
            let sampled = styk_edit::vfx::sample_clip(c, key.tick).ok()?;
            let typed = prepared
                .doc
                .vfx_clips
                .as_ref()
                .and_then(|cs| cs.clips.iter().find(|c2| &*c2.id == text(c, "id")));
            let active = typed.is_some_and(|c| c.active_at(key.tick));
            // Disabled clips are listed where they would play. Tail is the evaluator's generator lifetime.
            let plays = typed.is_some_and(|c| {
                let mut enabled = (**c).clone();
                enabled.enabled = true;
                enabled.active_at(key.tick)
                    || (enabled.has_generators()
                        && enabled.strength > 0.
                        && enabled.duration.is_some_and(|d| {
                            key.tick >= enabled.start + d
                                && key.tick
                                    < enabled.start
                                        + d
                                        + styk_eval::vfx::generated::clip_tail(&enabled)
                        }))
            });
            let row = Row {
                id: RowId::Clip(text(c, "id").into()),
                target: t.clone(),
                clip: Some((*c).clone()),
                effect,
                sampled,
                stack: effects,
                locked: locked(&report, t, layer_focus.as_ref()),
                index,
                count: matching.len(),
                active,
                scope: flag(c, "includeAttached", false),
            };
            rows.push((row, plays));
        }
    }
    for t in &targets {
        let stack = stack(&frame, t);
        let effects = list(&stack);
        let sampled = styk_eval::records::resolved_stack(&stack).ok()?;
        legacy_stacks.push((t.clone(), stack.clone()));
        let scope = if let Target::Figure(uid) = t {
            objects
                .iter()
                .find(|o| num(o, "unique_id", 0.) == f64::from(*uid))
                .is_some_and(|o| num(o, "_stykVfxScope", 0.) != 0.)
        } else {
            false
        };
        for (index, effect) in effects.iter().enumerate() {
            let sampled = sampled.item(index).unwrap_or_else(|| effect.clone());
            let plays = sampled
                .get("params")
                .is_some_and(|p| num(p, "effectStrength", 1.) > 0.);
            rows.push((
                Row {
                    id: RowId::Legacy {
                        target: t.clone(),
                        effect: text(effect, "id").into(),
                    },
                    target: t.clone(),
                    clip: None,
                    effect: effect.clone(),
                    sampled,
                    stack: stack.clone(),
                    locked: locked(&report, t, layer_focus.as_ref()),
                    index,
                    count: effects.len(),
                    active: flag(effect, "enabled", true),
                    scope,
                },
                plays,
            ));
        }
    }
    let scope = if state.scope == Scope::Selection {
        if targets.first() == Some(&Target::Scene) {
            Scope::Scene
        } else if matches!(targets.first(), Some(Target::Segment { .. })) {
            Scope::Selection
        } else if rows.iter().any(|(r, _)| r.clip.is_none())
            && !rows.iter().any(|(r, _)| r.clip.is_none() && r.scope)
        {
            Scope::Figure
        } else {
            Scope::Connected
        }
    } else {
        state.scope
    };
    let presentation = crate::i18n::Presentation::new(&state.locale)
        .unwrap_or_else(crate::i18n::Presentation::english);
    let total = rows.len();
    let query = state.query.to_lowercase();
    let shown: Vec<_> = rows
        .iter()
        .filter(|(row, plays)| {
            let label = row
                .clip
                .as_ref()
                .map(|c| text(c, "name"))
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| presentation.label(&name(&row.effect)));
            match state.filter {
                Filter::Playhead => *plays,
                Filter::Selected => {
                    state.selected.as_ref() == Some(&row.id)
                        || clip_id(&row.id).is_some_and(|id| selected_clip(&state.selected, id))
                }
                Filter::All => query.is_empty() || label.to_lowercase().contains(&query),
            }
        })
        .collect();
    let count = state.count.clamp(1, 128);
    let first = state.first.min(shown.len());
    let mut data = HashMap::new();
    let mut model_rows = Vec::new();
    for (ordinal, (row, _)) in shown.iter().enumerate().skip(first).take(count) {
        let mut model = effect_row(row, &state, key.tick, &frame, &report, &mut data);
        ids::assign(&mut model, ordinal as u32, 0);
        model_rows.push(model);
    }
    // A selected row outside the virtual window remains a valid gizmo/keyboard owner.
    if let Some((row, _)) = rows.iter().find(|(r, _)| {
        state.selected.as_ref() == Some(&r.id)
            || clip_id(&r.id).is_some_and(|id| selected_clip(&state.selected, id))
    }) {
        if !data.contains_key(&row.id) {
            data.insert(row.id.clone(), row.clone());
            if let Some(clip) = &row.clip {
                for (index, effect) in list(&row.stack).into_iter().enumerate() {
                    let member = Row {
                        id: RowId::Member {
                            clip: text(clip, "id").into(),
                            effect: text(&effect, "id").into(),
                        },
                        effect,
                        sampled: row.sampled.item(index).unwrap_or(Value::Null),
                        index,
                        count: row.stack.array_len().unwrap_or(0),
                        ..row.clone()
                    };
                    data.insert(member.id.clone(), member);
                }
            }
        }
    }
    let locked = targets
        .iter()
        .any(|t| locked(&report, t, layer_focus.as_ref()));
    let mut model = Panel {
        identity: Some(Identity {
            document: key.document,
            lineage: key.lineage,
            revision: key.revision,
            tick: key.tick,
            targets: targets.clone(),
            scope,
            view_generation: key.generation,
        }),
        visible: state.visible,
        pending: false,
        scope,
        filter: state.filter,
        query: state.query.clone(),
        total,
        locked,
        rows: model_rows,
        rows_offset: first,
        rows_total: shown.len(),
        viewport: Viewport { first, count },
        ..Panel::default()
    };
    model.target = if targets.len() > 1 {
        Label::Msg(Msg::count("counts.figures", targets.len() as f64))
    } else {
        targets
            .first()
            .map(|t| owner_name(t, &frame, &report))
            .unwrap_or_else(|| Label::key("vfxInspector.effects"))
    };
    model.target_icon = match targets.first() {
        Some(Target::Scene) => "camera",
        Some(Target::Segment { .. }) => "nodes",
        Some(Target::Figure(uid)) => {
            if objects
                .iter()
                .find(|o| num(o, "unique_id", 0.) == f64::from(*uid))
                .and_then(|o| {
                    prepared
                        .doc
                        .figures
                        .iter()
                        .find(|f| f.id == num(o, "figure_type_id", 0.) as u32)
                })
                .is_some_and(|f| f.movieclip.is_some())
            {
                "movieclip"
            } else {
                "person"
            }
        }
        _ => "effects",
    };
    model.scopes = [
        (Scope::Selection, "vfxInspector.selectedNode"),
        (Scope::Figure, "vfxInspector.thisPart"),
        (Scope::Connected, "vfxInspector.wholeFigure"),
        (Scope::Scene, "vfxInspector.scene"),
    ]
    .into_iter()
    .filter(|(s, _)| *s != Scope::Selection || key.joint >= 0)
    .map(|(value, label)| OptionRow {
        value,
        label: Label::key(label),
        disabled: false,
    })
    .collect();
    model.filters = [
        (Filter::Playhead, "vfxInspector.atThisFrame"),
        (Filter::Selected, "vfxInspector.onlySelected"),
        (Filter::All, "vfxInspector.showAll2"),
    ]
    .into_iter()
    .map(|(value, label)| OptionRow {
        value,
        label: Label::Msg(Msg::new(label).with("total", total)),
        disabled: false,
    })
    .collect();
    model.actions = vec![action(
        CommandId::VfxCatalogue,
        Payload::None,
        "vfxInspector.add",
        locked || targets.is_empty(),
    )];
    for target in &targets {
        if let Target::Figure(uid) = target {
            let scoped = objects
                .iter()
                .find(|o| num(o, "unique_id", 0.) == f64::from(*uid))
                .is_some_and(|o| num(o, "_stykVfxScope", 0.) != 0.)
                || clips.iter().any(|c| {
                    c.get("target").and_then(super::contexts::target).as_ref() == Some(target)
                        && flag(c, "includeAttached", false)
                });
            if scoped && styk_edit::vfx::connected_conflict(&frame, *uid) {
                model.warnings.push(
                    Msg::new("vfxInspector.effectsCurrentlyApplyToThisPartOnly").with(
                        "conflict",
                        Msg::new("native.vfx.connectedLimit")
                            .with("limit", styk_eval::vfx::frame::MAX_DEPTH as usize),
                    ),
                );
            }
        }
    }
    if model.rows_total == 0 {
        model.empty = Some(Msg::new(if targets.is_empty() {
            "vfxInspector.selectAFigureToAddEffects"
        } else {
            "vfxInspector.addEffect"
        }));
    }
    if let Some(row) = state.selected.as_ref().and_then(|id| data.get(id)) {
        if let Some(c) = &row.clip {
            model.keys = key_navigation(c, &state, key.tick, row.locked);
        }
    }
    if cancel.is_cancelled() {
        return None;
    }
    let (control, aim_points) = geometry(&key, &state, &data, prepared);
    model.gizmos = control
        .as_ref()
        .map(gizmo::Control::model)
        .unwrap_or_default();
    if cancel.is_cancelled() {
        return None;
    }
    Some(Ready {
        #[cfg(feature = "testing")]
        projected_models: super::testing::projection_models(),
        key,
        model,
        rows: data,
        targets,
        control,
        aim_points,
        total_ticks: styk_edit::timeline_rows(&report)
            .iter()
            .map(|(tick, duration)| tick + duration)
            .fold(0., f64::max),
        legacy_targets,
        legacy_stacks,
    })
}

fn geometry(
    key: &Key,
    state: &State,
    rows: &HashMap<RowId, Row>,
    prepared: &styk_eval::eval::Prepared,
) -> (Option<gizmo::Control>, HashMap<RowId, gizmo::Point>) {
    if state.selected.is_none()
        && !rows
            .values()
            .any(|r| r.kind().is_some_and(|k| k.name() == "beam"))
    {
        return (None, HashMap::new());
    }
    let frame = prepared.evaluate(key.tick);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    let canvas = prepared.doc.canvas;
    let camera = if prepared
        .doc
        .layers
        .as_ref()
        .is_some_and(|l| !l.camera_visible)
    {
        None
    } else {
        frame.camera.as_ref()
    };
    let actual = gizmo::matrix(canvas, camera.filter(|_| key.camera_enabled), key.view);
    // Resolve every displayed beam's authored lock, not whichever row happened to be selected.
    let slots: HashMap<_, _> = frame
        .objects
        .iter()
        .enumerate()
        .map(|(slot, o)| (o.uid, slot))
        .collect();
    let aim_points = rows
        .values()
        .filter_map(|row| {
            let authored = row.effect.get("params")?;
            let slot = *slots.get(&(num(authored, "aimUid", 0.) as u32))?;
            let figure = scene
                .figure_of
                .get(slot)
                .and_then(|i| scene.figures.get(*i as usize))?;
            let [x, y] = scene
                .objects
                .get(slot)?
                .joint(figure, num(authored, "aimHandle", 0.) as u32)?;
            Some((
                row.id.clone(),
                gizmo::Point {
                    x: x / f64::from(canvas[0]),
                    y: y / f64::from(canvas[1]),
                },
            ))
        })
        .collect::<HashMap<_, _>>();
    let Some(row) = state.selected.as_ref().and_then(|id| rows.get(id)) else {
        return (None, aim_points);
    };
    let sampled = if matches!(row.id, RowId::Clip(_)) {
        row.sampled.item(0)
    } else {
        Some(row.sampled.clone())
    };
    let Some(effect) = sampled else {
        return (None, aim_points);
    };
    if !state.visible
        || key.other_drag
        || key.playing
        || !key.enabled
        || row.locked
        || !row.active
        || !flag(&effect, "enabled", true)
    {
        return (None, aim_points);
    }
    let generator = styk_eval::vfx::Kind::from_name(text(&effect, "type"))
        .is_some_and(styk_eval::vfx::Kind::is_generator);
    let (bounds, unit, local_camera) =
        match &row.target {
            Target::Scene => (
                [0., 0., f64::from(canvas[0]), f64::from(canvas[1])],
                1.,
                (!generator).then(|| gizmo::matrix(canvas, camera, crate::stage::View::default())),
            ),
            Target::Figure(uid) | Target::Segment { uid, .. } => {
                let Some(slot) = frame.objects.iter().position(|o| o.uid == *uid) else {
                    return (None, aim_points);
                };
                let group = if matches!(row.target, Target::Figure(_)) {
                    scene
                        .vfx
                        .as_ref()
                        .and_then(|f| f.object(slot as u32))
                        .and_then(|o| o.attached.as_ref())
                } else {
                    None
                };
                let slots = group
                    .map(|g| g.members.clone())
                    .unwrap_or_else(|| vec![slot as u32]);
                let bounds =
                    styk_eval::drawlist::selected_artwork_bounds(
                        &scene,
                        prepared.doc.as_ref(),
                        |item| {
                            if !slots.contains(&item.slot) {
                                return false;
                            }
                            let object = &frame.objects[item.slot as usize];
                            if prepared.doc.layers.as_ref().is_some_and(|l| {
                                l.hidden.iter().any(|id| id == l.layer_of(object.uid))
                            }) {
                                return false;
                            }
                            if let Target::Segment {
                                handle,
                                figure_type,
                                ..
                            } = row.target
                            {
                                if matches!(
                                    item.kind,
                                    styk_eval::geometry::ItemKind::Poly
                                        | styk_eval::geometry::ItemKind::Mesh
                                ) {
                                    return false;
                                }
                                scene.figures.get(item.figure as usize).is_some_and(|f| {
                                    f.id == figure_type
                                        && f.segments
                                            .get(item.index as usize)
                                            .is_some_and(|s| s.id == handle)
                                })
                            } else {
                                true
                            }
                        },
                    );
                let Some(bounds) = bounds else {
                    return (None, aim_points);
                };
                (bounds, frame.objects[slot].scale.abs().max(0.000001), None)
            }
        };
    (
        Some(gizmo::Control {
            row: row.id.clone(),
            target: row.target.clone(),
            effect,
            bounds,
            unit,
            canvas,
            camera: actual,
            local_camera,
        }),
        aim_points,
    )
}
