//! Every effect in the scene by what it is on (the phone's Effects tab, `design/mockups/android`: "every effect in the
//! scene, by what it is on: the whole picture, each layer; add, presets, turn off, reorder, open its values"), and the clip
//! commands run on a clip whether or not the panel shows its target now.
//!
//! The effects panel itself lists the effects of one target (the selection, its figure, its connected group or the
//! scene). The overview lists every effect clip of the document grouped by where it sits: the picture's first, then
//! each layer's with the figure (or the figure's joint) it is on. It is made on the core's thread from the document's
//! records when the revision or the choice changes, never per frame of playback; its cost is one pass over the clips,
//! and a figure's name is looked up in the frame on show, then in the document's frames until every one is found.

use super::*;
use crate::i18n::Label;
use crate::timeline::effects::target_of;

/// Where a group of effects sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On the whole picture (the scene's effects).
    Picture,
    /// On the figures of a layer.
    Layer,
}

/// One effect clip in the overview.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub clip: Id,
    /// Its name, or its effect's ("Glow").
    pub name: Label,
    pub icon: &'static str,
    /// Its effect's category ("Light", "Particles"…); "Looks" for a group of several effects.
    pub category: Label,
    /// What it is on: the figure's name, "Bubble · Joint 3", or "Scene".
    pub owner: Label,
    pub target: Target,
    pub enabled: bool,
    /// The effect whose values are open (the effects panel's choice).
    pub selected: bool,
    /// "Frames 3–8"; `None` for an effect that plays the whole animation.
    pub range: Option<Label>,
    /// It is the first or the last effect of its target (Move up and Move down are off there).
    pub first: bool,
    pub last: bool,
    /// Its layer is locked (or outside the layer focus): it shows, nothing edits it.
    pub locked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub place: Place,
    /// `scene` for the picture, else the layer's id.
    pub layer: Id,
    /// "Scene" for the picture, or the layer's name.
    pub name: Label,
    pub locked: bool,
    pub effects: Vec<Item>,
}

/// The overview of the document in front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overview {
    pub document: Option<DocumentId>,
    pub revision: u64,
    /// The picture's group always (it offers Add an effect to the picture), then each layer with effects, in the layer
    /// list's order.
    pub groups: Vec<Group>,
    /// Effects in the document.
    pub total: usize,
}

impl Overview {
    pub fn item(&self, clip: &str) -> Option<&Item> { self.groups.iter().flat_map(|g| &g.effects).find(|item| &*item.clip == clip) }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OverviewKey {
    document: DocumentId,
    lineage: u64,
    revision: u64,
    selected: Option<Id>,
    focus: Option<styk_edit::FocusLock>,
    locale: String,
}

/// What became of choosing a clip in the effects panel ([`Panel::adopt`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adopted {
    Done,
    Waiting,
    Never,
}

impl Panel {
    /// The overview (empty until [`Panel::refresh_overview`] made one).
    pub fn overview(&self) -> &Overview { &self.overview.1 }

    /// The clip the panel has chosen (its row or one of its effects), if any.
    pub(crate) fn selected_clip(&self) -> Option<Id> { self.state.selected.as_ref().and_then(contexts::clip_id).map(Id::from) }

    /// The channels whose keys a clip shows and edits (`None`: all of them), and a number that changes with any choice.
    pub(crate) fn visible_channels(&self, clip: &str) -> Option<Vec<Id>> { self.state.channels.get(clip).cloned() }
    pub(crate) fn channels_version(&self) -> u64 { self.generation }

    /// What the panel is on: its first target, once projected.
    pub(crate) fn target(&self) -> Option<Target> { self.ready.as_ref().filter(|_| !self.model.pending).and_then(|ready| ready.targets.first().cloned()) }

    /// Chooses the clip's row as a press on the row does (without closing it when it is chosen already), whatever its
    /// list's filter shows (a chosen row is always projected). A panel on another scope of the selection is turned to the
    /// clip's (the scene, the figure, its connected group); [`Adopted::Waiting`] while that projection is on its way,
    /// [`Adopted::Never`] when the selection does not hold the clip's target or the clip is gone.
    pub(crate) fn adopt(&mut self, clip: &str, documents: &Documents) -> Adopted {
        if self.model.pending || self.ready.is_none() { return Adopted::Waiting; }
        let Some(value) = documents.active().and_then(|document| document.records().ok()).and_then(|report| crate::timeline::effects::clip_value(report, clip)) else { return Adopted::Never };
        let Some(target) = value.get("target").and_then(contexts::target) else { return Adopted::Never };
        let scope = match target {
            Target::Scene => Scope::Scene,
            Target::Segment { .. } => Scope::Selection,
            _ if contexts::flag(&value, "includeAttached", false) => Scope::Connected,
            _ => Scope::Figure,
        };
        let row = RowId::Clip(clip.into());
        if !self.ready.as_ref().is_some_and(|ready| ready.targets.contains(&target)) {
            let selected = |uid: u32| self.asked.as_ref().is_some_and(|key| key.uids.contains(&uid));
            let reachable = match target { Target::Scene => true, Target::Figure(uid) => selected(uid), Target::Segment { .. } => false };
            if !reachable || self.state.scope == scope { return Adopted::Never; }
            self.state.scope = scope;
            self.bump();
            return Adopted::Waiting;
        }
        if self.state.selected.as_ref() != Some(&row) {
            self.state.scope = scope;
            self.state.selected = Some(row);
            self.bump();
        }
        Adopted::Done
    }

    /// Nothing chosen: the clip's row closes (the lanes' Escape, today's `_selectedVfxClip = null`).
    pub(crate) fn deselect_clip(&mut self) {
        if self.state.selected.as_ref().and_then(contexts::clip_id).is_some() {
            self.state.selected = None;
            self.bump();
        }
    }

    /// Runs one of the effects panel's clip commands (`vfx-copy`, `vfx-duplicate`, `vfx-paste` onto the clip's target,
    /// `vfx-enable`, `vfx-delete`, `vfx-move-up`, `vfx-move-down`) on a clip, from its row as the panel would make it:
    /// the same recipes, the same call lane, its randomness and its undo step, whatever the panel shows now.
    pub(crate) fn clip_command(&mut self, clip: &str, id: CommandId, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>) -> Result<(), Msg> {
        use CommandId::*;
        if !matches!(id, VfxCopy | VfxDuplicate | VfxPaste | VfxEnable | VfxDelete | VfxMoveUp | VfxMoveDown) {
            return Err(Msg::new("errors.engineOwner.notSupported"));
        }
        let document = documents.active().ok_or_else(recipes::missing)?;
        let report = document.records().map_err(|_| Msg::new("app.preparing"))?;
        let view = document.view().map_err(|_| Msg::new("app.preparing"))?;
        let row = clip_row(report, clip, view.tick, view.focus_lock).ok_or_else(recipes::missing)?;
        if id == VfxPaste {
            let clipboard = documents.clipboard("vfxClip").ok_or_else(|| Msg::new("errors.editorVfxClips.copyAnEffectClipFirst"))?;
            if row.locked { return Err(Msg::new("errors.editorVfx.unlockThisLayerBeforeEditingEffects")); }
            let stack = list(clipboard.path(&["clip", "effects"]).unwrap_or(&Value::Null));
            let mut call = Call::new("pasteVfxClip", vec![contexts::target_value(&row.target), object([("animation", Value::Bool(true))])]);
            call.kinds = draws::required(call.method, &stack);
            call.select = true;
            return self.submit(vec![call], Some("Paste effects"), None, documents, session, effects);
        }
        let calls = recipes::action(&row, id, None)?;
        self.submit(calls, None, None, documents, session, effects)?;
        if id == VfxDelete && let Some(operation) = &mut self.operation {
            operation.selected = None;
        }
        Ok(())
    }

    /// Makes the overview again when the document, its revision, the frame on show, the choice or the language changed.
    pub(crate) fn refresh_overview(&mut self, documents: &Documents) {
        let Some(document) = documents.active() else {
            self.overview = (None, Arc::new(Overview::default()));
            return;
        };
        let (Ok(report), Ok(view)) = (document.records(), document.view()) else { return };
        let key = OverviewKey {
            document: document.id(),
            lineage: document.lineage(),
            revision: view.revision,
            selected: self.selected_clip(),
            focus: view.focus_lock.cloned(),
            locale: self.state.locale.clone(),
        };
        if self.overview.0.as_ref() == Some(&key) { return; }
        let frame = document.frame_records_ready().unwrap_or(Value::Null);
        let overview = make_overview(report, &frame, &key, view.focus_lock);
        self.overview = (Some(key), Arc::new(overview));
    }
}

/// A clip's row as the panel's projection makes it (`contexts::make`), from the document's records.
fn clip_row(report: &Value, clip: &str, tick: f64, focus: Option<&styk_edit::FocusLock>) -> Option<Row> {
    let clips = list(report.path(&["_styk", "vfxClips", "clips"]).unwrap_or(&Value::Null));
    let value = clips.iter().find(|c| text(c, "id") == clip)?.clone();
    let target = value.get("target").and_then(contexts::target)?;
    let matching: Vec<&Value> = clips.iter().filter(|c| c.get("target").and_then(contexts::target).as_ref() == Some(&target)).collect();
    let index = matching.iter().position(|c| text(c, "id") == clip)?;
    let effects = value.get("effects").cloned().unwrap_or(Value::Null);
    Some(Row {
        id: RowId::Clip(clip.into()),
        effect: effects.item(0).unwrap_or(Value::Null),
        sampled: styk_edit::vfx::sample_clip(&value, tick).ok()?,
        stack: effects,
        locked: contexts::locked(report, &target, focus),
        index,
        count: matching.len(),
        active: true,
        scope: contexts::flag(&value, "includeAttached", false),
        target,
        clip: Some(value),
    })
}

/// The figure type of every figure a clip is on: from the frame on show, then from the document's keyframes and a layer
/// sheet's frames, stopping as soon as each one is known (the frame on show may not be ready, a figure may be off it).
fn figure_types(report: &Value, frame: &Value, clips: &[Value]) -> std::collections::HashMap<u32, f64> {
    let mut wanted: std::collections::HashSet<u32> = clips.iter().filter_map(|clip| clip.get("target").and_then(target_of)).filter_map(|target| match target {
        Target::Scene => None,
        Target::Figure(uid) | Target::Segment { uid, .. } => Some(uid),
    }).collect();
    let mut found = std::collections::HashMap::new();
    fn look(frame: &Value, wanted: &mut std::collections::HashSet<u32>, found: &mut std::collections::HashMap<u32, f64>) {
        for object in list(frame.get("objects").unwrap_or(&Value::Null)) {
            let uid = num(&object, "unique_id", -1.);
            if uid < 0. { continue; }
            let uid = uid as u32;
            if wanted.remove(&uid) && let Some(kind) = object.get("figure_type_id").and_then(Value::as_f64) { found.insert(uid, kind); }
        }
    };
    look(frame, &mut wanted, &mut found);
    for keyframe in list(report.get("keyframes").unwrap_or(&Value::Null)) {
        if wanted.is_empty() { return found; }
        look(&keyframe, &mut wanted, &mut found);
    }
    if let Some(sources) = report.path(&["_styk", "frameSources"]).and_then(Value::as_obj) {
        for (_, source) in sources.iter() {
            if wanted.is_empty() { break; }
            look(source, &mut wanted, &mut found);
        }
    }
    found
}

fn make_overview(report: &Value, frame: &Value, key: &OverviewKey, focus: Option<&styk_edit::FocusLock>) -> Overview {
    let clips = list(report.path(&["_styk", "vfxClips", "clips"]).unwrap_or(&Value::Null));
    let layers = report.path(&["_styk", "layers"]);
    let figures = list(report.get("figure_types").unwrap_or(&Value::Null));
    let types = figure_types(report, frame, &clips);
    let figure_name = |uid: u32| -> Label {
        types.get(&uid)
            .and_then(|kind| figures.iter().find(|f| f.get("figure_type_id").and_then(Value::as_f64) == Some(*kind)))
            .map(|f| text(f, "name")).filter(|name| !name.is_empty()).map(Label::plain)
            .unwrap_or_else(|| Label::key("vfxInspector.figure"))
    };
    let owner = |target: &Target| -> Label {
        match target {
            Target::Scene => Label::key("vfxInspector.scene"),
            Target::Figure(uid) => figure_name(*uid),
            Target::Segment { uid, handle, .. } => Label::Msg(Msg::new("vfxInspector.segmentOwner").with("name", figure_name(*uid)).with("joint", Msg::new("builderSurfaceUi.jointNumber").with("id", f64::from(*handle)))),
        }
    };
    let layer_of = |target: &Target| -> String {
        match target {
            Target::Scene => "scene".into(),
            Target::Figure(uid) | Target::Segment { uid, .. } => styk_edit::vfx::layer_of(layers, *uid),
        }
    };
    let mut groups: Vec<Group> = vec![Group {
        place: Place::Picture,
        layer: "scene".into(),
        name: Label::key("vfxInspector.scene"),
        locked: contexts::locked(report, &Target::Scene, focus),
        effects: Vec::new(),
    }];
    // How many clips each target has, and each clip's place among them (Move up and Move down).
    let mut counts: std::collections::HashMap<Target, usize> = std::collections::HashMap::new();
    let places: Vec<Option<usize>> = clips.iter().map(|value| value.get("target").and_then(target_of).map(|target| {
        let count = counts.entry(target).or_insert(0);
        *count += 1;
        *count - 1
    })).collect();
    for (value, place) in clips.iter().zip(places) {
        let (Some(target), Some(at)) = (value.get("target").and_then(target_of), place) else { continue };
        let id: Id = text(value, "id").into();
        let siblings = counts.get(&target).copied().unwrap_or(1);
        let effects = list(value.get("effects").unwrap_or(&Value::Null));
        let group = effects.len() > 1;
        let first = effects.first().cloned().unwrap_or(Value::Null);
        let ui = first.get("type").and_then(Value::as_str).and_then(styk_eval::vfx::Kind::from_name).map(styk_eval::vfx::ui::effect);
        let item = Item {
            name: Some(text(value, "name")).filter(|n| !n.is_empty()).map(Label::plain).unwrap_or_else(|| if effects.is_empty() { Label::key("vfxClipTimeline.effects") } else { contexts::name(&first) }),
            icon: if group { "effects" } else { ui.and_then(|u| u.get("icon")).and_then(Value::as_str).unwrap_or("effects") },
            category: if group { Label::key("vfxCatalog.category.looks") } else { ui.map(|u| contexts::message(u, "categoryKey", "vfxInspector.effects")).unwrap_or_else(|| Label::key("vfxInspector.effects")) },
            owner: owner(&target),
            enabled: contexts::flag(value, "enabled", true),
            selected: key.selected.as_ref() == Some(&id),
            range: value.get("duration").and_then(Value::as_f64).map(|d| Label::Msg(Msg::new("vfxClipInspector.playsOnFrames").with("value", num(value, "start", 0.) + 1.).with("value2", num(value, "start", 0.) + d))),
            first: at == 0,
            last: at + 1 == siblings,
            locked: contexts::locked(report, &target, focus),
            target: target.clone(),
            clip: id,
        };
        let layer = layer_of(&target);
        match groups.iter_mut().find(|g| *g.layer == *layer) {
            Some(group) => group.effects.push(item),
            None => {
                let name = layers.and_then(|l| l.path(&["byId", &layer, "name"])).and_then(Value::as_str).filter(|n| !n.is_empty()).map(Label::plain).unwrap_or_else(|| Label::key("inspectorView.layer"));
                groups.push(Group { place: Place::Layer, locked: contexts::locked(report, &target, focus), layer: layer.as_str().into(), name, effects: vec![item] });
            }
        }
    }
    let order: Vec<&str> = layers.and_then(|l| l.get("order")).and_then(Value::as_arr).map(|order| order.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    groups.sort_by_key(|g| if g.place == Place::Picture { 0 } else { order.iter().position(|id| *id == &*g.layer).map_or(usize::MAX, |at| at + 1) });
    Overview { document: Some(key.document), revision: key.revision, total: clips.len(), groups }
}
