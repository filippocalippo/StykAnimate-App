//! Writing poses into a layer sheet (src/editor-layer-sheet.mjs): `_commitSheetPose`,
//! the planner (`planner`, `write`, `capture`, `materialize`), `publish`, and undo and
//! redo of what it records (`applyLayerSheetCommand`, `_pruneFrameSources`).
//!
//! Ported for gestures on existing figures. Movieclip frame replacements, drawing
//! layers, new figures and reordering answer `Unported`.

use styk_doc::fast::{FastMap, FastSet};
use styk_doc::{Obj, Value};
use styk_eval::records::snapshot_pose_frame_of;

use crate::frame::{layer_of, objects_of};
use crate::history::{Command, CommandKind, Direction};
use crate::record::uid;
use crate::{EditError, Editor};

pub(crate) const MAX_SHEET_TICKS: f64 = 10_000_000.0;

pub(crate) fn fixed(id: &str) -> bool {
    id == "scene" || id == "camera"
}

pub(crate) fn num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

pub(crate) fn items(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::elements).map(|e| e.iter().collect()).unwrap_or_default()
}

fn json(value: Option<&Value>) -> String {
    value.map(styk_doc::json::to_string).unwrap_or_default()
}

/// `createFrame(objects)` (src/demo.mjs): a frame of `objects` alone, each in its slot.
pub(crate) fn create_frame(objects: &[Value]) -> Value {
    let mut frame = Obj::new();
    frame.set("duration_raw", Value::Num(1.0));
    for key in ["background_id", "background_id_b", "background_mix"] {
        frame.set(key, Value::Num(0.0));
    }
    let mut camera = Obj::new();
    camera.set("is_default", Value::Bool(true));
    for (key, value) in [("x", 0.0), ("y", 0.0), ("scale", 1.0), ("angle_rad", 0.0)] {
        camera.set(key, Value::Num(value));
    }
    frame.set("camera", Value::object(camera));
    let placed: Vec<Value> = objects
        .iter()
        .enumerate()
        .map(|(slot, object)| {
            let mut object = object.as_obj().cloned().unwrap_or_default();
            object.set("object_slot", Value::Num(slot as f64));
            Value::object(object)
        })
        .collect();
    let (order, ids): (Vec<Value>, Vec<Value>) = placed.iter().enumerate().map(|(i, o)| (Value::Num(i as f64), o.get("unique_id").cloned().unwrap_or(Value::Null))).unzip();
    frame.set("objects", Value::array(placed));
    frame.set("object_draw_order", Value::array(order));
    frame.set("object_draw_order_unique_ids", Value::array(ids));
    Value::object(frame)
}

/// `continuations(frame)`.
pub(crate) fn continuations(frame: &Value) -> Vec<Value> {
    items(frame.path(&["_styk", "movieclipContinuations"]))
}

/// `frameOrder(frame)`: unique ids in drawing order.
fn frame_order(frame: &Value) -> Vec<f64> {
    let objects = objects_of(frame);
    match frame.get("object_draw_order").filter(|o| o.truthy()) {
        Some(order) => order.numbers().unwrap_or_default().into_iter().filter_map(|slot| objects.get(slot as usize).filter(|_| slot >= 0.0).and_then(|o| num(o, "unique_id"))).collect(),
        None => objects.iter().filter_map(|o| num(o, "unique_id")).collect(),
    }
}

/// Where each figure of `objects` is, by unique id: the first that has it, as a scan finds it.
fn places(objects: &[Value]) -> FastMap<u32, usize> {
    let mut at: FastMap<u32, usize> = FastMap::default();
    at.reserve(objects.len());
    for (slot, object) in objects.iter().enumerate() {
        if let Some(id) = uid(object) {
            at.entry(id).or_insert(slot);
        }
    }
    at
}

/// Whether the pose `a` of the frame `a_objects` and the pose `b` of `b_objects` differ (`poseObjectSignature(a) !== poseObjectSignature(b)`),
/// found without writing either signature: field by field, the first difference ends it (a gesture compares every figure it took, thousands).
pub(crate) fn changed_pose(a: &Value, a_objects: &[Value], b: &Value, b_objects: &[Value]) -> bool {
    let (Some(x), Some(y)) = (a.as_obj(), b.as_obj()) else { return signature(a, a_objects) != signature(b, b_objects) };
    let kept = |(key, _): &(&std::sync::Arc<str>, &Value)| !SIGNATURE_OMITS.contains(&&***key);
    let (mut xs, mut ys) = (x.iter().filter(kept), y.iter().filter(kept));
    loop {
        match (xs.next(), ys.next()) {
            (None, None) => return false,
            (Some((kx, vx)), Some((ky, vy))) => {
                if kx != ky {
                    return true;
                }
                let same = if &**kx == "join" && (vx.truthy() || vy.truthy()) {
                    styk_doc::json::same_text(&signature_join(vx, a_objects), &signature_join(vy, b_objects))
                } else {
                    styk_doc::json::same_text(vx, vy)
                };
                if !same {
                    return true;
                }
            }
            _ => return true,
        }
    }
}

/// What a pose signature leaves out: the slot and the caches.
const SIGNATURE_OMITS: [&str; 3] = ["runtime_segments", "_movieclipSample", "object_slot"];

/// A pose's `join` as its signature has it: named by the figure it joins (its slot in `frame_objects`, else the identity it names), without the slot.
fn signature_join(join: &Value, frame_objects: &[Value]) -> Value {
    if !join.truthy() {
        return join.clone();
    }
    let slot = num(join, "target_object_slot");
    let target = slot.filter(|s| *s >= 0.0).and_then(|s| frame_objects.get(s as usize)).and_then(|o| o.get("unique_id").cloned()).or_else(|| join.get("target_unique_id").cloned());
    let mut out = join.as_obj().cloned().unwrap_or_default();
    out.remove_all(["target_object_slot", "target_unique_id"]);
    if let Some(target) = target {
        out.set("target_unique_id", target);
    }
    Value::object(out)
}

/// `poseObjectSignature(object, frame)`: a pose without its slot and caches, its
/// join named by the figure it joins.
fn signature(object: &Value, frame_objects: &[Value]) -> String {
    let mut fields = object.as_obj().cloned().unwrap_or_default();
    fields.remove_all(SIGNATURE_OMITS);
    if let Some(join) = object.get("join").filter(|j| j.truthy()) {
        fields.set("join", signature_join(join, frame_objects));
    }
    styk_doc::json::to_string(&Value::object(fields))
}

/// `keyEasing(key)`: `{interpolation, bezier?}`, `hold` read as `constant`.
pub(crate) fn key_easing(easing: &Value) -> Vec<(&'static str, Value)> {
    let mode = match easing.get("interpolation").and_then(Value::as_str) {
        Some("hold") => "constant",
        Some(mode) => mode,
        None => "linear",
    };
    let mut fields = vec![("interpolation", Value::str(mode))];
    if mode == "bezier" {
        fields.push(("bezier", easing.get("bezier").cloned().unwrap_or_else(|| Value::array([0.42, 0.0, 0.58, 1.0].map(Value::Num).to_vec()))));
    }
    fields
}

/// `sheetKeyAt(track, tick)`: the index of the last key at or before `tick`.
pub(crate) fn key_at(keys: &[Value], tick: f64) -> Option<usize> {
    keys.partition_point(|k| num(k, "tick").unwrap_or(0.0) <= tick).checked_sub(1)
}

/// `write`'s options: an empty cell, the easing the key takes (else the one of the
/// key before it), and whether a key past the layer's end extends the last exposure
/// instead of leaving an empty cell before it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Write<'a> {
    pub blank: bool,
    pub easing: Option<&'a Value>,
    pub extend: bool,
}

/// `{interpolation: 'constant'}`: the easing of a key with no key before it.
pub(crate) fn constant() -> Value {
    let mut easing = Obj::new();
    easing.set("interpolation", Value::str("constant"));
    Value::object(easing)
}

/// The planner of one command: the tracks it replaces, the pose sources it captures.
#[derive(Clone, Debug)]
pub(crate) struct Plan {
    pub before: Value,
    /// Replaced tracks, in the order the command first touched them.
    pub(crate) tracks: Vec<(String, Obj)>,
    pub(crate) removed_tracks: Vec<String>,
    pub(crate) next_id: f64,
    pub duration: f64,
    pub(crate) sources: Vec<(String, Value)>,
    pub(crate) layers: Value,
    pub(crate) next_frame: u64,
    /// Figure definitions the command adds (`assets.figure_types.added`).
    pub(crate) definitions: Vec<Value>,
    /// Scene backgrounds the command adds (`assets.backgrounds.added`).
    pub(crate) backgrounds: Vec<Value>,
    /// Block worlds the command adds (a block key's) or takes away (a deleted block layer's).
    pub(crate) blocks: crate::blocks::SheetBlocks,
    /// The document's figure definitions, which a drawing layer's one-cel check reads.
    pub(crate) figures: Value,
}

/// A figure shown as `frame` in place of figure `uid` (`Editor::replace_each_at`); `extra` is a field of its patch (`frameId` names the pose source, else the frame is captured).
pub(crate) struct Replacement<'a> {
    pub uid: u32,
    pub frame: &'a Value,
    pub extra: Option<(&'a str, Value)>,
}

impl Plan {
    /// Whether the figure definition `type_id` (the document's or one the command adds) is a drawing cel.
    fn is_drawing(&self, type_id: Option<f64>) -> bool {
        self.definition(type_id).is_some_and(|figure| crate::content::is_cel(&figure))
    }

    /// Whether the figure definition `type_id` is the carrier of a block layer's key.
    fn is_carrier(&self, type_id: Option<f64>) -> bool {
        self.definition(type_id).is_some_and(|figure| crate::content::carrier_world(&figure).is_some())
    }

    /// The figure definition `type_id`: the document's, or one the command adds.
    fn definition(&self, type_id: Option<f64>) -> Option<Value> {
        let type_id = type_id?;
        items(Some(&self.figures)).into_iter().chain(self.definitions.iter().cloned()).find(|figure| num(figure, "figure_type_id") == Some(type_id))
    }

    /// The same sheet state used by publication and virtual motion previews.
    fn state(&self, check: &mut impl FnMut() -> Result<(), EditError>) -> Result<Value, EditError> {
        check()?;
        let mut tracks = self.before.get("tracks").and_then(Value::as_obj).cloned().unwrap_or_default();
        if !self.removed_tracks.is_empty() {
            check()?;
            tracks.remove_all(self.removed_tracks.iter().map(String::as_str));
        }
        if !self.tracks.is_empty() {
            check()?;
            tracks.set_all(self.tracks.iter().map(|(id, track)| (id.as_str(), Value::object(track.clone()))));
        }
        let mut state = self.before.as_obj().cloned().unwrap_or_default();
        state.set("tracks", Value::object(tracks));
        state.set("nextId", Value::Num(self.next_id));
        state.set("duration", Value::Num(self.duration));
        Ok(Value::object(state))
    }

    /// `refreshSession`/`refreshFalloff`: a borrowed, transient COW projection.
    /// Preparation/evaluation of this report belongs on the session worker.
    pub(crate) fn virtual_report(&self, report: &Value) -> Result<Value, EditError> {
        let mut root = report.as_obj().cloned().unwrap_or_default();
        let mut styk = report.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
        styk.set("layerSheet", self.state(&mut || Ok(()))?);
        styk.set("layers", self.layers.clone());
        let mut sources = styk.get("frameSources").and_then(Value::as_obj).cloned().unwrap_or_default();
        sources.set_all(self.sources.iter().map(|(id, source)| (id.as_str(), source.clone())));
        styk.set("frameSources", Value::object(sources));
        root.set("_styk", Value::object(styk));
        Ok(Value::object(root))
    }

    /// `get(id)`: the command's own copy of a track.
    pub(crate) fn track(&mut self, id: &str) -> &mut Obj {
        if let Some(at) = self.tracks.iter().position(|(track, _)| track == id) {
            return &mut self.tracks[at].1;
        }
        let track = self.before.path(&["tracks", id]).and_then(Value::as_obj).cloned().unwrap_or_else(|| {
            let mut track = Obj::new();
            track.set("keys", Value::array(Vec::new()));
            track.set("end", Value::Num(0.0));
            track
        });
        self.tracks.push((id.to_string(), track));
        &mut self.tracks.last_mut().unwrap().1
    }

    pub(crate) fn keys(&mut self, id: &str) -> Vec<Value> {
        items(self.track(id).get("keys"))
    }

    pub(crate) fn set_keys(&mut self, id: &str, keys: Vec<Value>) {
        self.track(id).set("keys", Value::array(keys));
    }

    /// `track.end`.
    pub(crate) fn end(&mut self, id: &str) -> f64 {
        self.track(id).get("end").and_then(Value::as_f64).unwrap_or(0.0)
    }

    pub(crate) fn set_end(&mut self, id: &str, end: f64) {
        self.track(id).set("end", Value::Num(end));
    }

    /// The largest end among the plan's tracks and the untouched ones (`Object.values(state.tracks)`).
    pub(crate) fn longest(&self) -> f64 {
        let untouched = self.before.get("tracks").and_then(Value::as_obj).map(|tracks| {
            tracks.iter().filter(|(id, _)| !self.removed_tracks.iter().any(|removed| removed.as_str() == &***id) && !self.tracks.iter().any(|(touched, _)| touched.as_str() == &***id)).filter_map(|(_, track)| num(track, "end")).fold(f64::NEG_INFINITY, f64::max)
        });
        self.tracks.iter().filter_map(|(_, track)| track.get("end").and_then(Value::as_f64)).fold(untouched.unwrap_or(f64::NEG_INFINITY), f64::max)
    }

    /// `plan.layers.assignments[uid] = layer`.
    pub(crate) fn assign(&mut self, uid: u32, layer: &str) {
        if let Some(assignments) = self.layers.make_obj().and_then(|layers| layers.get_mut("assignments")).and_then(Value::make_obj) {
            assignments.set(&uid.to_string(), Value::str(layer));
        }
    }

    /// Whether the plan captured any pose source (`plan.sources.length`).
    pub(crate) fn has_sources(&self) -> bool {
        !self.sources.is_empty()
    }

    /// A pose source this plan captured, by id.
    pub(crate) fn captured(&self, id: &str) -> Option<&Value> {
        self.sources.iter().find(|(source, _)| source == id).map(|(_, frame)| frame)
    }

    pub(crate) fn cell(&mut self) -> String {
        let id = format!("cell-{}", styk_doc::json::to_string(&Value::Num(self.next_id)));
        self.next_id += 1.0;
        id
    }

    /// `capture(frame, id)`: the layer's figures of `frame` (and what they are joined
    /// to) as a new pose source.
    pub(crate) fn capture(&mut self, frame: &Value, id: &str) -> Value {
        let frame_id = format!("frame-{}", self.next_frame);
        self.next_frame += 1;
        let source = self.source_of(frame, id, &frame_id);
        self.sources.push((frame_id.clone(), source));
        let mut value = Obj::new();
        value.set("frameId", Value::str(&frame_id));
        Value::object(value)
    }

    /// The pose source `frame_id`, which this plan captured, captured again from `frame`: a
    /// motion-path gesture's later pointer moves rewrite it in place (`_sheetPoseDraftWrite`).
    pub(crate) fn recapture(&mut self, frame: &Value, id: &str, frame_id: &str) {
        let source = self.source_of(frame, id, frame_id);
        if let Some((_, captured)) = self.sources.iter_mut().find(|(captured, _)| captured == frame_id) {
            *captured = source;
        }
    }

    /// What `capture` stores: the layer's figures of `frame`, what they are joined to and
    /// their movieclip continuations, named `frame_id`.
    fn source_of(&self, frame: &Value, id: &str, frame_id: &str) -> Value {
        let layers = Some(&self.layers);
        let owned = |uid: f64| layer_of(layers, uid as u32) == id;
        let uids: Vec<f64> = if fixed(id) { Vec::new() } else { objects_of(frame).iter().filter_map(|o| num(o, "unique_id")).filter(|u| owned(*u)).collect() };
        let steps: Vec<Value> = if fixed(id) { Vec::new() } else { continuations(frame).into_iter().filter(|step| num(step, "uid").is_some_and(owned)).collect() };
        let mut source = snapshot_pose_frame_of(frame, Some(&uids)).as_obj().cloned().unwrap_or_default();
        let mut styk = source.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
        styk.set("frameId", Value::str(frame_id));
        if steps.is_empty() {
            styk.remove("movieclipContinuations");
        } else {
            styk.set("movieclipContinuations", Value::array(steps));
        }
        source.set("_styk", Value::object(styk));
        Value::object(source)
    }

    /// One held sample on a fresh worker-owned track. Capture uses the same owner
    /// as write; the fresh key list grows in place between ticks.
    pub(crate) fn append_sample(&mut self, id: &str, tick: f64, frame: &Value) -> Result<(), EditError> {
        let owns = |u: Option<f64>| u.is_some_and(|u| layer_of(Some(&self.layers), u as u32) == id);
        let empty = !fixed(id) && !objects_of(frame).iter().any(|o| owns(num(o, "unique_id"))) && !continuations(frame).iter().any(|step| owns(num(step, "uid")));
        let mut key = Obj::new(); key.set("id", Value::str(&self.cell())); key.set("tick", Value::Num(tick)); key.set("interpolation", Value::str("constant"));
        let value = if empty { let mut value=Obj::new(); value.set("frameId", Value::Null); Value::object(value) } else { self.capture(frame,id) };
        key.set("value",value);key.set("empty",Value::Bool(empty));
        self.track(id).get_mut("keys").and_then(Value::make_arr).ok_or_else(|| EditError::Invalid("invalid sampled track".into()))?.push(Value::object(key));
        Ok(())
    }

    /// `write(id, tick, frame, {blank, easing, extend})`: a key at `tick` holding the
    /// layer's pose in `frame`.
    pub(crate) fn write(&mut self, id: &str, tick: f64, frame: &Value, options: Write) -> Result<(), EditError> {
        if tick.fract() != 0.0 || !(0.0..MAX_SHEET_TICKS).contains(&tick) {
            return Err(EditError::Invalid("errors.editorLayerSheet.chooseAValidWholeFrame".into()));
        }
        let mut keys = self.keys(id);
        let end = self.end(id);
        let index = key_at(&keys, tick);
        let existing = index.filter(|&i| num(&keys[i], "tick") == Some(tick));
        let mut key = match existing {
            Some(i) => keys[i].as_obj().cloned().unwrap_or_default(),
            None => {
                let mut key = Obj::new();
                key.set("id", Value::str(&self.cell()));
                key.set("tick", Value::Num(tick));
                let easing = match options.easing {
                    Some(easing) => key_easing(easing),
                    None => inherited_easing(&keys, tick),
                };
                for (name, value) in easing {
                    key.set(name, value);
                }
                key
            }
        };
        // Past the layer's end: an empty cell closes the gap before the new key.
        if !options.extend && !fixed(id) && tick > end && !keys.is_empty() {
            let mut pad = Obj::new();
            pad.set("id", Value::str(&self.cell()));
            pad.set("tick", Value::Num(end));
            pad.set("interpolation", Value::str("constant"));
            let mut value = Obj::new();
            value.set("frameId", Value::Null);
            pad.set("value", Value::object(value));
            pad.set("empty", Value::Bool(true));
            keys.push(Value::object(pad));
        }
        let layers = Some(&self.layers);
        let owned = |uid: Option<f64>| uid.is_some_and(|u| layer_of(layers, u as u32) == id);
        // A drawing layer holds at most one figure per key, and it is a drawing cel; a block layer likewise one block carrier.
        match crate::content::layer_kind(layers, id) {
            crate::content::LayerKind::Drawing => {
                let mine: Vec<Value> = objects_of(frame).into_iter().filter(|o| owned(num(o, "unique_id"))).collect();
                if mine.len() > 1 || mine.iter().any(|o| !self.is_drawing(num(o, "figure_type_id"))) {
                    return Err(EditError::Invalid("errors.editorLayerSheet.drawingLayersAcceptOneDrawingCelAtA".into()));
                }
            }
            crate::content::LayerKind::Blocks => {
                let mine: Vec<Value> = objects_of(frame).into_iter().filter(|o| owned(num(o, "unique_id"))).collect();
                if mine.len() > 1 || mine.iter().any(|o| !self.is_carrier(num(o, "figure_type_id"))) || continuations(frame).iter().any(|step| owned(num(step, "uid"))) {
                    return Err(EditError::Invalid("errors.blocks.blockLayersHoldOnlyBlocks".into()));
                }
            }
            crate::content::LayerKind::Figures => {}
        }
        let empty = options.blank || (!fixed(id) && !objects_of(frame).iter().any(|o| owned(num(o, "unique_id"))) && !continuations(frame).iter().any(|step| owned(num(step, "uid"))));
        let value = if empty {
            let mut value = Obj::new();
            value.set("frameId", Value::Null);
            Value::object(value)
        } else {
            self.capture(frame, id)
        };
        key.set("value", value);
        key.set("empty", Value::Bool(empty));
        key.remove("sourceTick");
        if let Some(easing) = options.easing {
            // The easing replaces the key's: a curve it has stays where it was in the key, and one it has not does not stay beside a
            // mode that has none (a held draw order written over a bezier key would be no valid key).
            let fields = key_easing(easing);
            if fields.iter().all(|(name, _)| *name != "bezier") {
                key.remove("bezier");
            }
            for (name, value) in fields {
                key.set(name, value);
            }
        }
        key.remove("patchOnly");
        key.remove("movieclipPatches");
        match existing {
            Some(i) => keys[i] = Value::object(key),
            None if keys.is_empty() || keys.last().and_then(|last| num(last, "tick")).is_some_and(|last| tick > last) => keys.push(Value::object(key)),
            None => keys.insert(index.map_or(0, |i| i + 1), Value::object(key)),
        }
        self.set_keys(id, keys);
        let end = end.max(tick + 1.0);
        self.set_end(id, end);
        self.duration = self.duration.max(end);
        Ok(())
    }
}

/// The shared geometry-aware ownership/attachment kernel. A worker borrows the
/// mirror's existing Loader/Prepared instead of constructing another Editor/cache.
pub(crate) fn owned_frame_with(frame: &Value, uids: &[u32], steps: &[Value], mut geometry: impl FnMut(&Value) -> Result<styk_eval::geometry::Scene, EditError>) -> Result<Value, EditError> {
        let all = objects_of(frame);
        let selected = |object: &Value| uid(object).is_some_and(|u| uids.contains(&u));
        let order: Vec<f64> = frame_order(frame).into_iter().filter(|u| uids.contains(&(*u as u32))).collect();
        let mut members: Vec<Obj> = Vec::new();
        let mut scene = None;
        for object in all.iter().filter(|o| selected(o)) {
            let mut record = object.as_obj().cloned().unwrap_or_default();
            if let Some(join) = object.get("join").filter(|j| j.truthy()) {
                let parent = num(join, "target_object_slot").filter(|s| *s >= 0.0).and_then(|s| all.get(s as usize));
                match parent.filter(|p| selected(p)).and_then(|p| p.get("unique_id")) {
                    Some(parent) => {
                        let mut join = join.as_obj().cloned().unwrap_or_default();
                        join.set("target_unique_id", parent.clone());
                        record.set("join", Value::object(join));
                    }
                    // Joined to a figure left out: it stays where geometry puts it, unjoined.
                    None => {
                        if scene.is_none() {
                            scene = Some(geometry(frame)?);
                        }
                        let slot = num(object, "object_slot");
                        if let Some(root) = scene.as_ref().and_then(|scene| scene.objects.iter().find(|g| Some(g.slot as f64) == slot)).map(|g| g.root) {
                            record.set("root_x", Value::Num(root[0]));
                            record.set("root_y", Value::Num(root[1]));
                        }
                        record.set("join", Value::Null);
                    }
                }
            }
            members.push(record);
        }
        // `normalizeFrame`: slots follow unique ids, joins follow their figures.
        let id_of = |record: &Obj| record.get("unique_id").and_then(Value::as_f64).unwrap_or(f64::NAN);
        members.sort_by_key(|record| id_of(record) as i64 as i32);
        let slot_of = |target: f64| members.iter().position(|record| id_of(record) == target);
        let slots: Vec<Option<usize>> = members.iter().map(|record| record.get("join").filter(|j| j.truthy()).and_then(|j| num(j, "target_unique_id")).and_then(slot_of)).collect();
        let objects: Vec<Value> = members
            .iter()
            .enumerate()
            .map(|(slot, record)| {
                let mut record = record.clone();
                record.set("object_slot", Value::Num(slot as f64));
                if let (Some(target), Some(join)) = (slots[slot], record.get("join").and_then(Value::as_obj).cloned()) {
                    let mut join = join;
                    join.set("target_object_slot", Value::Num(target as f64));
                    record.set("join", Value::object(join));
                }
                Value::object(record)
            })
            .collect();
        let mut out = frame.as_obj().cloned().unwrap_or_default();
        out.set("objects", Value::array(objects));
        let mut styk = out.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
        if steps.is_empty() {
            styk.remove("movieclipContinuations");
        } else {
            styk.set("movieclipContinuations", Value::array(steps.to_vec()));
        }
        out.set("_styk", Value::object(styk));
        out.set("object_draw_order_unique_ids", Value::array(order.iter().map(|u| Value::Num(*u)).collect()));
        out.set("object_draw_order", Value::array(order.iter().map(|u| slot_of(*u).map_or(Value::Null, |slot| Value::Num(slot as f64))).collect()));
        Ok(Value::object(out))
}

/// `inheritedKeyEasing(keys, tick)`: the easing of the nearest earlier key, else a hold.
fn inherited_easing(keys: &[Value], tick: f64) -> Vec<(&'static str, Value)> {
    let mut previous: Option<&Value> = None;
    for key in keys.iter().filter(|k| !k.get("hidden").is_some_and(Value::truthy)) {
        let at = num(key, "tick").unwrap_or(f64::NAN);
        if at < tick && previous.is_none_or(|p| at > num(p, "tick").unwrap_or(f64::NAN)) {
            previous = Some(key);
        }
    }
    match previous {
        // A key without an interpolation eases linearly.
        Some(previous) => key_easing(previous),
        None => key_easing(&constant()),
    }
}

impl Editor {
    /// `insertionOwner(editor, uid, hints)`: the layer of a figure the document has, the
    /// hinted or the active layer for a new one. It must be a user layer.
    fn owner(&self, uid: u32) -> Result<String, EditError> {
        self.owner_with(uid, &self.new_layer_hints)
    }

    /// `insertionOwner(editor, uid, hints)` with the given hints.
    pub(crate) fn owner_with(&self, uid: u32, hints: &std::collections::HashMap<u32, String>) -> Result<String, EditError> {
        let layers = self.report.path(&["_styk", "layers"]);
        let known = self.uid_counts.as_ref().is_some_and(|(counts, _)| counts.contains_key(&uid)) || layers.and_then(|l| l.path(&["assignments", &uid.to_string()])).is_some();
        let user = |id: &str| layers.and_then(|l| l.path(&["byId", id])).is_some();
        let id = match hints.get(&uid) {
            Some(layer) => layer.clone(),
            None if known => self.layer_of(uid),
            None => {
                let active = self.active_layer();
                if user(&active) { active } else { layers.and_then(|l| l.get("defaultLayerId")).and_then(Value::as_str).unwrap_or("").to_string() }
            }
        };
        if !user(&id) {
            return Err(EditError::Invalid("errors.editorLayerSheet.figuresBelongToAnExistingUserLayer".into()));
        }
        Ok(id)
    }

    /// `_layerUidCounts` and `_layerSeenUids`, read from the document the first time.
    pub(crate) fn ensure_counts(&mut self) {
        if self.uid_counts.is_some() {
            return;
        }
        let mut counts: std::collections::HashMap<u32, i64> = std::collections::HashMap::new();
        let sources = self.report.path(&["_styk", "frameSources"]).and_then(Value::as_obj).map(|table| table.values().to_vec()).unwrap_or_default();
        for frame in items(self.report.get("keyframes")).iter().chain(&sources) {
            for id in objects_of(frame).iter().filter_map(uid) {
                *counts.entry(id).or_default() += 1;
            }
        }
        let seen = counts.keys().copied().collect();
        self.uid_counts = Some((counts, seen));
    }

    /// `_trackLayerCommand`: poses in `previous` no longer hold their figures, poses
    /// in `next` now do. A figure that appears or disappears altogether changes the
    /// layers' membership, which is one more layer revision; the layer hints of the
    /// last publication are used once and dropped.
    pub(crate) fn track_frames(&mut self, previous: &[Value], next: &[Value], record: bool) -> Result<bool, EditError> {
        let _scope = crate::prof::scope("sheet::track_frames");
        if previous.is_empty() && next.is_empty() {
            return Ok(false);
        }
        self.ensure_counts();
        // In the order the figures are met; a figure is found by a map (a command that captures every pose of an animation names thousands).
        let mut delta: Vec<(u32, i64)> = Vec::new();
        let mut place: styk_doc::fast::FastMap<u32, usize> = Default::default();
        for (frames, sign) in [(previous, -1), (next, 1)] {
            for id in frames.iter().flat_map(objects_of).filter_map(|o| uid(&o)) {
                let slot = *place.entry(id).or_insert_with(|| { delta.push((id, 0)); delta.len() - 1 });
                delta[slot].1 += sign;
            }
        }
        let mut changed = false;
        for (id, amount) in delta.into_iter().filter(|(_, amount)| *amount != 0) {
            let (counts, seen) = self.uid_counts.as_ref().unwrap();
            let before = counts.get(&id).copied().unwrap_or(0);
            let count = before + amount;
            let mut membership = (before > 0) != (count > 0);
            if count > 0 && record && !seen.contains(&id) {
                // A figure never seen takes the hinted layer, else the active one.
                let layers = self.report.path(&["_styk", "layers"]);
                let active = layers.and_then(|l| l.get("activeId")).and_then(Value::as_str).filter(|active| layers.and_then(|l| l.path(&["byId", active])).is_some());
                let layer = self.new_layer_hints.get(&id).cloned().or_else(|| active.map(str::to_string)).unwrap_or_else(|| layers.and_then(|l| l.get("defaultLayerId")).and_then(Value::as_str).unwrap_or("").to_string());
                if let Some(change) = self.capture_layer_assignment(id, &layer) {
                    self.pending_source_layer_changes.push(change);
                    membership = true;
                }
            }
            let (counts, seen) = self.uid_counts.as_mut().unwrap();
            if count <= 0 {
                counts.remove(&id);
            } else {
                counts.insert(id, count);
                seen.insert(id);
            }
            changed |= membership;
        }
        self.new_layer_hints.clear();
        if changed {
            self.layer_revision += 1;
            self.layer_event_pending = true;
        }
        Ok(changed)
    }

    /// `_commitSheetPose(edit, drag)`: keys the draft on every layer whose figures changed.
    pub(crate) fn commit_sheet_pose(&mut self) -> Result<bool, EditError> {
        let _whole = crate::prof::scope("commit::sheet_pose");
        let scope = crate::prof::scope("commit::counts");
        self.ensure_counts();
        drop(scope);
        let (Some(edit), Some(drag)) = (self.authored.as_ref(), self.drag.as_ref()) else { return Ok(false) };
        let transaction = edit.transaction;
        let definitions_start = edit.definitions_start;
        let (before, after, tick) = (edit.source.clone(), edit.frame.clone(), edit.tick);
        // Auto key behaves like pressing A during the gesture: every edited track keys the playhead (a tween does too).
        let at_playhead = edit.key_at_playhead || self.auto_key;
        let keyed_layers = edit.key_at_playhead_layers.clone();
        let (old, current) = (objects_of(&before), objects_of(&after));
        // Where each figure is in the frame before and after, by identity (the first that has it, as a scan finds it): a gesture on thousands of
        // figures looks each of them up several times, and a scan of the frame for each was quadratic.
        let (old_at, current_at) = (places(&old), places(&current));
        fn find<'a>(objects: &'a [Value], at: &FastMap<u32, usize>, id: u32) -> Option<&'a Value> {
            at.get(&id).map(|&slot| &objects[slot])
        }
        // A gesture can only have changed the figures it took; a command, any figure.
        let mut candidates: Vec<u32> = if transaction { old.iter().filter_map(uid).collect() } else { drag.before.iter().filter_map(uid).collect() };
        if transaction {
            let taken: FastSet<u32> = candidates.iter().copied().collect();
            candidates.extend(current.iter().filter_map(uid).filter(|u| !taken.contains(u)).collect::<Vec<_>>());
        }
        let scope = crate::prof::scope("commit::changed");
        let changed: Vec<u32> = candidates
            .into_iter()
            .filter(|&id| match (find(&old, &old_at, id), find(&current, &current_at, id)) {
                (Some(a), Some(b)) => changed_pose(a, &old, b, &current),
                (None, None) => false,
                _ => true,
            })
            .collect();
        drop(scope);
        // The layer of each changed figure, asked once: the layers below are keyed by them.
        let scope = crate::prof::scope("commit::owners");
        let mut owners: Vec<String> = Vec::with_capacity(changed.len());
        for &id in &changed {
            owners.push(self.owner(id)?);
        }
        drop(scope);
        let mut ids: Vec<String> = keyed_layers;
        for owner in &owners {
            if !ids.contains(owner) {
                ids.push(owner.clone());
            }
        }
        // A changed drawing order keys every layer whose own figures are drawn in another order.
        let (before_order, after_order) = (frame_order(&before), frame_order(&after));
        if before_order != after_order {
            let group = |order: &[f64]| -> Result<Vec<(String, Vec<f64>)>, EditError> {
                let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
                for &id in order {
                    let owner = self.owner(id as u32)?;
                    match groups.iter_mut().find(|(layer, _)| *layer == owner) {
                        Some((_, members)) => members.push(id),
                        None => groups.push((owner, vec![id])),
                    }
                }
                Ok(groups)
            };
            let (previous, next) = (group(&before_order)?, group(&after_order)?);
            let layers: Vec<&String> = previous.iter().map(|(layer, _)| layer).chain(next.iter().map(|(layer, _)| layer)).collect();
            for layer in layers {
                let members = |groups: &[(String, Vec<f64>)]| groups.iter().find(|(id, _)| id == layer).map(|(_, members)| members.clone()).unwrap_or_default();
                if members(&previous) != members(&next) && !ids.contains(layer) {
                    ids.push(layer.clone());
                }
            }
        }
        if json(before.get("camera")) != json(after.get("camera")) {
            ids.push("camera".into());
        }
        if ["background_id", "background_id_b", "background_mix", "background_color", "_stykBackgroundColor", "_stykVfx"].iter().any(|key| json(before.get(key)) != json(after.get(key))) {
            ids.push("scene".into());
        }
        if ids.is_empty() {
            self.drag = None;
            self.authored = None;
            self.retained = None;
            return Ok(false);
        }
        // The draft stays on show after the commit unless a clip's playback changed.
        let retain = !transaction
            && changed.iter().all(|&id| match (find(&old, &old_at, id), find(&current, &current_at, id)) {
                (Some(a), Some(b)) => json(a.get("_stykMovieclip")) == json(b.get("_stykMovieclip")),
                _ => false,
            });
        let label = drag.label.clone();
        let selection = drag.before_selection.clone();
        let scope = crate::prof::scope("commit::planner");
        let mut plan = self.planner(&ids)?;
        drop(scope);
        // A new figure's layer is settled before any layer captures the frame.
        let counts = &self.uid_counts.as_ref().unwrap().0;
        for id in current.iter().filter_map(uid).filter(|id| !counts.contains_key(id)) {
            plan.assign(id, &self.owner(id)?);
        }
        let presence = |object: &Value| object.path(&["_stykMovieclip", "clock"]).and_then(Value::as_str) == Some("presence");
        let scope = crate::prof::scope("commit::keys");
        for id in &ids {
            let keys = plan.keys(id);
            let end = num(&Value::object(plan.track(id).clone()), "end").unwrap_or(0.0);
            let at_key = key_at(&keys, tick);
            let key = at_key.map(|i| keys[i].clone());
            let hold = key.as_ref().is_some_and(|k| tick < end && matches!(k.get("interpolation").and_then(Value::as_str), Some("constant" | "hold")));
            // Figures that a key's movieclip replacements placed are edited in the
            // replacement they came from: the key keeps its pose and its replacements.
            let patches = items(key.as_ref().and_then(|k| k.get("movieclipPatches")));
            let changed_here: Vec<u32> = changed.iter().zip(&owners).filter(|(_, owner)| *owner == id).map(|(&figure, _)| figure).collect();
            if let (false, Some(index), false) = (at_playhead, at_key, patches.is_empty()) {
                let members = |patch: &Value| -> Vec<u32> {
                    patch.get("frameId").and_then(Value::as_str).and_then(|frame| self.frame_by_id(frame)).map(|frame| objects_of(&frame).iter().filter_map(uid).collect()).unwrap_or_default()
                };
                let placed: Vec<u32> = patches.iter().flat_map(&members).collect();
                if !changed_here.is_empty() && changed_here.iter().all(|u| placed.contains(u)) {
                    let mut owned = keys[index].as_obj().cloned().unwrap_or_default();
                    owned.set("empty", Value::Bool(!current.iter().any(|o| uid(o).is_some_and(|u| self.owner(u).is_ok_and(|owner| owner == *id)))));
                    let mut replaced = Vec::with_capacity(patches.len());
                    for patch in &patches {
                        let uids = members(patch);
                        if !changed_here.iter().any(|u| uids.contains(u)) {
                            replaced.push(patch.clone());
                            continue;
                        }
                        let source = patch.get("frameId").and_then(Value::as_str).and_then(|frame| self.frame_by_id(frame)).unwrap_or(Value::Null);
                        let frame = self.owned_frame(&after, &uids, &continuations(&source))?;
                        let mut patch = patch.as_obj().cloned().unwrap_or_default();
                        patch.set("frameId", plan.capture(&frame, id).get("frameId").cloned().unwrap_or(Value::Null));
                        replaced.push(Value::object(patch));
                    }
                    owned.set("movieclipPatches", Value::array(replaced));
                    let mut keys = keys;
                    keys[index] = Value::object(owned);
                    plan.set_keys(id, keys);
                    continue;
                }
            }
            // A boundary of a broken-apart movieclip frame: the pose after it is fixed first.
            if key.as_ref().is_some_and(|k| k.get("patchOnly").is_some_and(Value::truthy))
                && let Some(next) = at_key.and_then(|i| keys.get(i + 1)).cloned()
            {
                let until = num(&next, "tick").unwrap_or(tick);
                let frame = self.evaluated(until, false)?;
                plan.write(id, until, &frame, Write { easing: Some(&next), ..Write::default() })?;
            }
            // A held cell is edited at its key; auto key, and a presence clip that
            // enters or leaves the layer, key the playhead.
            let mut membership = false;
            for object in old.iter().chain(&current).filter(|o| presence(o)) {
                let Some(figure) = uid(object) else { continue };
                membership |= self.owner(figure)? == *id && old_at.contains_key(&figure) != current_at.contains_key(&figure);
            }
            let at = match &key {
                Some(key) if hold && !membership && !at_playhead => num(key, "tick").unwrap_or(tick),
                _ => tick,
            };
            let held = constant();
            plan.write(id, at, &after, Write { easing: Some(key.as_ref().unwrap_or(&held)), ..Write::default() })?;
        }
        drop(scope);
        self.drag = None;
        self.authored = None;
        if let Some(start) = definitions_start
            && let Some(figures) = self.report.make_obj().and_then(|r| r.get_mut("figure_types")).and_then(Value::make_arr)
        {
            plan.definitions = figures.split_off(start);
        }
        let _scope = crate::prof::scope("commit::publish_geometry");
        self.publish_geometry(plan, &label, selection, retain.then_some(after), retain)
    }

    /// `_commitSheetRange(plans, payload, label, selection)`: each planned frame `(tick, frame,
    /// changed)` keyed on the layers owning its changed figures (a held cell at its key unless
    /// auto key is on), the figures in `inserted` first assigned to their layer (`hints` first),
    /// `definitions` added with it. Unlike a gesture's commit, nothing else of a frame is
    /// compared: the operation names what it changed. `payload`: the figures an insertion
    /// added and whether it pastes them: movieclips alone inside a layer's span become replacements of
    /// their own, and a pasted movieclip is keyed at the playhead rather than on a held key. `deletion`:
    /// the figures a deletion removes and each plan's frame before it; where a movieclip
    /// instance is among them, they leave as replacements by nothing.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_sheet_range(&mut self, plans: &[(f64, Value, Vec<u32>)], inserted: &[u32], hints: &std::collections::HashMap<u32, String>, definitions: Vec<Value>, label: &str, selection: crate::select::SelectionState, payload: Option<(&[Value], bool)>, deletion: Option<(&[u32], &[Value])>) -> Result<bool, EditError> {
        self.commit_sheet_range_worker(plans, inserted, hints, definitions, label, selection, payload, deletion, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn commit_sheet_range_worker(&mut self, plans: &[(f64, Value, Vec<u32>)], inserted: &[u32], hints: &std::collections::HashMap<u32, String>, definitions: Vec<Value>, label: &str, selection: crate::select::SelectionState, payload: Option<(&[Value], bool)>, deletion: Option<(&[u32], &[Value])>, mut worker: Option<&mut crate::movieclip_planning::TimelineWorker<'_>>) -> Result<bool, EditError> {
        self.check_definition_depth(definitions.iter())?;
        if let Some(worker) = worker.as_mut() { (worker.check)()?; }
        self.ensure_counts();
        let mut ids: Vec<String> = Vec::new();
        for &uid in plans.iter().flat_map(|(_, _, changed)| changed) {
            let owner = self.owner_with(uid, hints)?;
            if !ids.contains(&owner) {
                ids.push(owner);
            }
        }
        let mut plan = self.planner(&ids)?;
        plan.definitions = definitions;
        for &uid in inserted {
            plan.assign(uid, &self.owner_with(uid, hints)?);
        }
        for (index, (tick, frame, changed)) in plans.iter().enumerate() {
            if let Some(worker) = worker.as_mut() { (worker.check)()?; }
            let tick = *tick;
            if let Some((uids, befores)) = deletion {
                let before = befores.get(index).map(objects_of).unwrap_or_default();
                if before.iter().any(|o| uid(o).is_some_and(|u| changed.contains(&u)) && o.get("_stykMovieclip").is_some_and(Value::truthy)) {
                    for &removed in uids {
                        if before.iter().any(|o| uid(o) == Some(removed)) {
                            let owner = self.owner_with(removed, hints)?;
                            self.replace_at(&mut plan, &owner, tick, removed, &create_frame(&[]), None, tick + 1.0)?;
                        }
                    }
                    continue;
                }
            }
            let mut layers: Vec<String> = Vec::new();
            for &uid in changed {
                let owner = self.owner_with(uid, hints)?;
                if !layers.contains(&owner) {
                    layers.push(owner);
                }
            }
            for id in &layers {
                let keys = plan.keys(id);
                let end = num(&Value::object(plan.track(id).clone()), "end").unwrap_or(0.0);
                let at_key = key_at(&keys, tick);
                let key = at_key.map(|i| keys[i].clone());
                let inside = tick < end;
                let clip = |object: &Value| object.get("_stykMovieclip").is_some_and(Value::truthy);
                // Inserting movieclips alone changes which figures a cell shows, not the motion
                // of those around them: each is a replacement until the next key.
                if let Some((objects, _)) = payload.filter(|(objects, _)| inside && !objects.is_empty() && objects.iter().all(|o| clip(o) && !o.get("join").is_some_and(Value::truthy))) {
                    let until = keys.iter().find(|k| num(k, "tick").is_some_and(|t| t > tick)).and_then(|k| num(k, "tick")).unwrap_or(end);
                    for object in objects {
                        let Some(inserted) = uid(object) else { continue };
                        if self.owner_with(inserted, hints)? == *id {
                            self.replace_at(&mut plan, id, tick, inserted, &create_frame(std::slice::from_ref(object)), Some(("replacementUid", Value::Num(inserted as f64))), until)?;
                        }
                    }
                    continue;
                }
                let mut clip_paste = false;
                if let Some((objects, true)) = payload {
                    for object in objects.iter().filter(|o| clip(o)) {
                        if let Some(inserted) = uid(object) {
                            clip_paste |= self.owner_with(inserted, hints)? == *id;
                        }
                    }
                }
                // A boundary of a broken-apart movieclip frame: the pose after it is fixed first.
                if key.as_ref().is_some_and(|k| k.get("patchOnly").is_some_and(Value::truthy))
                    && let Some(next) = at_key.and_then(|i| keys.get(i + 1)).cloned()
                {
                    let until = num(&next, "tick").unwrap_or(tick);
                    let evaluated = self.evaluated(until, false)?;
                    plan.write(id, until, &evaluated, Write { easing: Some(&next), ..Write::default() })?;
                }
                let hold = key.as_ref().is_some_and(|k| matches!(k.get("interpolation").and_then(Value::as_str), Some("constant" | "hold")));
                let at = match &key {
                    Some(key) if !self.auto_key && !clip_paste && inside && hold => num(key, "tick").unwrap_or(tick),
                    _ => tick,
                };
                let held = constant();
                plan.write(id, at, frame, Write { easing: Some(key.as_ref().unwrap_or(&held)), ..Write::default() })?;
            }
        }
        match worker {
            Some(worker) => { worker.publish_plan_with_geometry(self, plan, label, Some(selection), payload.is_some())?; Ok(true) }
            None => self.publish_geometry(plan, label, selection, None, payload.is_some()),
        }
    }

    /// `replaceAt(editor, plan, id, tick, uid, frame, options, end)`: from `tick` until `end`,
    /// layer `id` shows `frame` in place of figure `uid` (a movieclip frame replacement on the
    /// key there, a replacement-only key made where there is none), the replacements in force
    /// before restored at `end`.
    pub(crate) fn replace_at(&self, plan: &mut Plan, id: &str, tick: f64, replaced: u32, frame: &Value, extra: Option<(&str, Value)>, end: f64) -> Result<(), EditError> {
        self.replace_each_at(plan, id, tick, &[Replacement { uid: replaced, frame, extra }], end)
    }

    /// `replace_at` for several figures of the layer at one tick, as if called for each in turn: the key and its patches are
    /// read and written once, and the layer's membership (whether it shows anything there) is worked out once, from all the
    /// patches. A clip of many figures makes one replacement for each, and working the membership out after every one is quadratic in them.
    pub(crate) fn replace_each_at(&self, plan: &mut Plan, id: &str, tick: f64, replacements: &[Replacement<'_>], end: f64) -> Result<(), EditError> {
        if replacements.is_empty() {
            return Ok(());
        }
        if tick.fract() != 0.0 || !(0.0..MAX_SHEET_TICKS).contains(&tick) {
            return Err(EditError::Invalid("errors.editorLayerSheet.chooseAValidWholeFrame".into()));
        }
        if tick >= plan.end(id) {
            return Ok(());
        }
        // The key at `time`, made (replacement only) when there is none.
        let boundary = |editor: &Editor, plan: &mut Plan, time: f64| -> Result<usize, EditError> {
            let mut keys = plan.keys(id);
            if let Some(at) = keys.iter().position(|k| num(k, "tick") == Some(time)) {
                return Ok(at);
            }
            let empty = !objects_of(&editor.evaluated(time, false)?).iter().filter_map(uid).any(|u| editor.layer_of(u) == id);
            let mut key = Obj::new();
            key.set("id", Value::str(&plan.cell()));
            key.set("tick", Value::Num(time));
            key.set("interpolation", Value::str("constant"));
            key.set("patchOnly", Value::Bool(true));
            let mut value = Obj::new();
            value.set("frameId", Value::Null);
            key.set("value", Value::object(value));
            key.set("empty", Value::Bool(empty));
            keys.push(Value::object(key));
            keys.sort_by(|a, b| num(a, "tick").unwrap_or(0.0).total_cmp(&num(b, "tick").unwrap_or(0.0)));
            let at = keys.iter().position(|k| num(k, "tick") == Some(time)).unwrap();
            plan.set_keys(id, keys);
            Ok(at)
        };
        let keys = plan.keys(id);
        let previous = key_at(&keys, tick).map(|i| items(keys[i].get("movieclipPatches"))).unwrap_or_default();
        if end < plan.end(id) && !keys.iter().any(|k| num(k, "tick") == Some(end)) {
            let at = boundary(self, plan, end)?;
            if !previous.is_empty() {
                let mut keys = plan.keys(id);
                if let Some(key) = keys[at].make_obj() {
                    key.set("movieclipPatches", Value::array(previous.clone()));
                }
                plan.set_keys(id, keys);
            }
        }
        let at = boundary(self, plan, tick)?;
        // A figure replaced again later in the list keeps only its last patch, as repeated calls would leave it.
        let last: std::collections::HashMap<u32, usize> = replacements.iter().enumerate().map(|(at, r)| (r.uid, at)).collect();
        let mut patches: Vec<Value> = previous.into_iter().filter(|p| !num(p, "uid").is_some_and(|u| u >= 0.0 && u.fract() == 0.0 && u <= f64::from(u32::MAX) && last.contains_key(&(u as u32)))).collect();
        for (at, Replacement { uid: replaced, frame, extra }) in replacements.iter().enumerate() {
            let frame_id = match extra {
                Some(("frameId", frame_id)) => frame_id.clone(),
                _ => plan.capture(frame, id).get("frameId").cloned().unwrap_or(Value::Null),
            };
            if last[replaced] != at {
                continue;
            }
            let mut patch = Obj::new();
            patch.set("uid", Value::Num(*replaced as f64));
            patch.set("frameId", frame_id);
            if let Some((key, value)) = extra.as_ref().filter(|(key, _)| *key != "frameId") {
                patch.set(key, value.clone());
            }
            patches.push(Value::object(patch));
        }
        // Whether the layer shows anything there once the replacements are in force.
        let mut members: Vec<u32> = objects_of(&self.evaluated(tick, false)?).iter().filter_map(uid).filter(|u| self.layer_of(*u) == id).collect();
        // The figures each pose source shows, read once however many patches name it.
        let mut shown: std::collections::HashMap<&str, Vec<u32>> = std::collections::HashMap::new();
        for patch in &patches {
            let removed = num(patch, "uid").map(|u| u as u32);
            members.retain(|u| Some(*u) != removed);
            let Some(frame) = patch.get("frameId").and_then(Value::as_str) else { continue };
            let added = shown.entry(frame).or_insert_with(|| {
                let source = plan.captured(frame).cloned().or_else(|| self.frame_by_id(frame));
                source.map(|s| objects_of(&s)).unwrap_or_default().iter().filter_map(uid).collect()
            });
            for added in added.iter() {
                if !members.contains(added) {
                    members.push(*added);
                }
            }
        }
        let mut keys = plan.keys(id);
        if let Some(key) = keys[at].make_obj() {
            key.set("movieclipPatches", Value::array(patches));
            key.set("empty", Value::Bool(members.is_empty()));
        }
        plan.set_keys(id, keys);
        Ok(())
    }

    /// `getFrameById(report, id)`: a retained pose source, else the keyframe with that id.
    pub(crate) fn frame_by_id(&self, id: &str) -> Option<Value> {
        let retained = self.report.path(&["_styk", "frameSources", id]).filter(|frame| frame.truthy()).cloned();
        retained.or_else(|| items(self.report.get("keyframes")).into_iter().find(|frame| frame.path(&["_styk", "frameId"]).and_then(Value::as_str) == Some(id)))
    }

    /// `ownedFrame(report, frame, uids)` with `continuations` set: the frame reduced to
    /// the figures `uids` name, joins among them kept, slots by unique id.
    pub(crate) fn owned_frame(&self, frame: &Value, uids: &[u32], steps: &[Value]) -> Result<Value, EditError> {
        owned_frame_with(frame, uids, steps, |frame| self.record_geometry(frame))
    }

    /// `buildGeometry(report, frame)` for a frame record that need not be the one on show.
    pub(crate) fn record_geometry(&self, record: &Value) -> Result<styk_eval::geometry::Scene, EditError> {
        let prepared = self.prepared()?;
        let frame = self.eval.borrow_mut().loader.edit_frame(record, None, &prepared.doc).map_err(|error| EditError::Invalid(error.to_string()))?;
        Ok(styk_eval::geometry::build(&prepared.doc, &frame))
    }

    /// `planner(editor, ids)`: `ids` must be layers that exist and are not locked.
    pub(crate) fn planner(&self, ids: &[String]) -> Result<Plan, EditError> {
        let styk = self.report.get("_styk");
        let layers = styk.and_then(|s| s.get("layers")).cloned().unwrap_or(Value::Null);
        if ids.is_empty() {
            return Err(EditError::Invalid("errors.editorLayerSheet.selectALayer".into()));
        }
        for id in ids {
            let listed = fixed(id) || items(layers.get("order")).iter().any(|layer| layer.as_str() == Some(id.as_str()));
            if !listed {
                return Err(EditError::Invalid("errors.editorLayerSheet.theSelectedLayerNoLongerExists".into()));
            }
            if self.track_locked(id) {
                return Err(crate::invalid_with("errors.editorLayerSheet.unlockBeforeEditingIt", vec![("name", Value::str(&crate::layers::layer_title(Some(&layers), id)))]));
            }
        }
        let Some(before) = styk.and_then(|s| s.get("layerSheet")).cloned() else { return Err(EditError::Invalid("errors.editorLayerSheet.openTheLayerTimelineFirst".into())) };
        Ok(Plan {
            next_id: num(&before, "nextId").unwrap_or(1.0),
            duration: num(&before, "duration").unwrap_or(1.0),
            before,
            tracks: Vec::new(),
            removed_tracks: Vec::new(),
            sources: Vec::new(),
            layers,
            next_frame: self.next_frame_identity,
            definitions: Vec::new(),
            backgrounds: Vec::new(),
            blocks: Default::default(),
            figures: self.report.get("figure_types").cloned().unwrap_or(Value::Null),
        })
    }

    /// `publish(editor, plan, label, {selection})`: the plan becomes the document's
    /// sheet, with one history entry.
    pub(crate) fn publish(&mut self, plan: Plan, label: &str, selection: crate::select::SelectionState, retained: Option<Value>) -> Result<bool, EditError> {
        self.publish_geometry(plan, label, selection, retained, false)
    }

    pub(crate) fn publish_geometry(&mut self, plan: Plan, label: &str, selection: crate::select::SelectionState, retained: Option<Value>, retain_geometry: bool) -> Result<bool, EditError> {
        self.publish_checked(plan, label, selection, retained, retain_geometry, &mut || Ok(()))
    }

    pub(crate) fn publish_checked(&mut self, mut plan: Plan, label: &str, selection: crate::select::SelectionState, retained: Option<Value>, retain_geometry: bool, check: &mut impl FnMut() -> Result<(), EditError>) -> Result<bool, EditError> {
        check()?;
        // How many poses hold each figure, counted on the document before it changes.
        self.ensure_counts();
        // Imported spans whose ends changed are frozen as poses: an unchanged
        // imported span keeps evaluating from the import.
        // Object.entries(plan.state.tracks): existing table order, then appended tracks.
        // Touch order can differ (figure keys before camera keys in a camera bake), and
        // materializing imported endpoints assigns observable frame-source identities.
        let changed: std::collections::HashSet<&str> = plan.tracks.iter().map(|(id, _)| id.as_str()).collect();
        let before_tracks = plan.before.get("tracks").and_then(Value::as_obj);
        let mut materialize_ids: Vec<String> = before_tracks.map(|tracks| tracks.keys().filter(|id| changed.contains(&***id)).map(|id| id.to_string()).collect()).unwrap_or_default();
        materialize_ids.extend(plan.tracks.iter().filter(|(id, _)| before_tracks.is_none_or(|tracks| tracks.get(id).is_none())).map(|(id, _)| id.clone()));
        for id in materialize_ids {
            check()?;
            let previous: Vec<Value> = items(plan.before.path(&["tracks", &id, "keys"])).into_iter().filter(|k| !k.get("patchOnly").is_some_and(Value::truthy)).collect();
            let current: Vec<Value> = plan.keys(&id).into_iter().filter(|k| !k.get("patchOnly").is_some_and(Value::truthy)).collect();
            let name = |key: Option<&Value>| key.and_then(|k| k.get("id")).cloned();
            let tick = |key: Option<&Value>| key.and_then(|k| num(k, "tick"));
            // Where each previous key with a text identity is (the first of equal ones, as a
            // scan finds it); other identities are looked for by scanning.
            let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::with_capacity(previous.len());
            let mut other = false;
            for (at, old) in previous.iter().enumerate() {
                check()?;
                match old.get("id").and_then(|id| id.as_str().map(str::to_string)) {
                    Some(id) => {
                        index.entry(id).or_insert(at);
                    }
                    None => other = true,
                }
            }
            for (i, key) in current.iter().enumerate() {
                check()?;
                let scan = || previous.iter().position(|old| name(Some(old)) == name(Some(key)));
                let found = match key.get("id").and_then(|id| id.as_str().map(str::to_string)) {
                    Some(id) if !other => index.get(&id).copied(),
                    _ => scan(),
                };
                let Some(at) = found else { continue };
                let (old, old_next, next) = (&previous[at], previous.get(at + 1), current.get(i + 1));
                let moved = tick(Some(key)) != tick(Some(old))
                    || key.get("interpolation") != old.get("interpolation")
                    || json(key.get("bezier")) != json(old.get("bezier"))
                    || name(next) != name(old_next)
                    || tick(next) != tick(old_next);
                if moved {
                    for target in [Some(key), next].into_iter().flatten() {
                        self.materialize(&mut plan, &id, target)?;
                    }
                }
            }
        }
        // A definition the command adds that is a drawing keeps what makes it one (an imported or pasted cel from a damaged file, or a foreign clipboard's, does not).
        if plan.definitions.iter().any(|definition| definition.path(&["_styk", "drawing"]).is_some_and(Value::truthy) && !crate::load::drawing_keeps_its_image(definition)) {
            return Err(EditError::Invalid("errors.editorDrawing.aDrawingKeepsItsOneImage".into()));
        }
        self.validate_plan_checked(&mut plan, check)?;
        // The new sheet: the old one with the replaced tracks, counters and length.
        let before = plan.before.clone();
        let before_layers = self.report.path(&["_styk", "layers"]).cloned().unwrap_or(Value::Null);
        let after = plan.state(check)?;
        let after_layers = plan.layers.clone();
        let definitions = if plan.definitions.is_empty() {
            None
        } else {
            let figures = self.report.make_obj().and_then(|r| r.get_mut("figure_types")).and_then(Value::make_arr).ok_or_else(|| EditError::Unported("figure definitions that are not a list".into()))?;
            let index = figures.len();
            figures.extend(plan.definitions.iter().cloned());
            Some((index, std::mem::take(&mut plan.definitions)))
        };
        let backgrounds = if plan.backgrounds.is_empty() {
            None
        } else {
            let table = self.report.make_obj().and_then(|r| r.get_mut("backgrounds")).and_then(Value::make_arr);
            match table {
                Some(table) => {
                    let index = table.len();
                    table.extend(plan.backgrounds.iter().cloned());
                    Some((index, std::mem::take(&mut plan.backgrounds)))
                }
                None => {
                    let added = std::mem::take(&mut plan.backgrounds);
                    if let Some(report) = self.report.make_obj() {
                        report.set("backgrounds", Value::array(added.clone()));
                    }
                    Some((0, added))
                }
            }
        };
        let definition = definitions.is_some();
        let blocks = std::mem::take(&mut plan.blocks);
        self.apply_sheet_blocks(&blocks, Direction::After);
        let blocks = blocks.recorded();
        self.set_sheet(&after, &after_layers);
        if !plan.sources.is_empty() {
            check()?;
            self.sources_mut().set_all(plan.sources.iter().map(|(id, source)| (id.as_str(), source.clone())));
        }
        self.next_frame_identity = plan.next_frame;
        self.retained = retained;
        self.new_layer_hints = plan.sources.iter().flat_map(|(_, source)| objects_of(source)).filter_map(|o| uid(&o)).map(|u| (u, self.layer_of(u))).collect();
        let after_selection = self.selection_state();
        let source_ids: Vec<Value> = plan.sources.iter().map(|(id, _)| Value::str(id)).collect();
        self.record_checked(Command {
            kind: CommandKind::LayerSheet { before, after, before_layers, after_layers, sources: plan.sources, definitions, backgrounds, retain_geometry, blocks },
            label: label.to_string(),
            before_selection: selection,
            after_selection,
            before_revision: 0,
            after_revision: 0,
            layer_changes: Vec::new(),
            captured_source_bytes: 0,
            layers: false,
        }, check)?;
        check()?;
        self.layer_revision += 1;
        self.emit_sheet("edit", label, source_ids, definition);
        Ok(true)
    }

    /// `validateLayerSheetChanges`: what the replaced tracks must satisfy, with the
    /// editor's errors (keys in order inside their layer's length, poses that exist,
    /// identities not reused).
    fn validate_plan_checked(&self, plan: &mut Plan, check: &mut impl FnMut() -> Result<(), EditError>) -> Result<(), EditError> {
        check()?;
        let order = "errors.layerSheet.layerKeysNeedUniqueIdentitiesAndDistinctOrdered";
        let duration = plan.duration;
        if duration.fract() != 0.0 || !(1.0..=MAX_SHEET_TICKS).contains(&duration) {
            return Err(EditError::Invalid("errors.layerSheet.invalidLayerTimeline".into()));
        }
        let ids: Vec<String> = plan.tracks.iter().map(|(id, _)| id.clone()).collect();
        let mut largest = 0.0f64;
        for id in &ids {
            check()?;
            let end = plan.end(id);
            if end.fract() != 0.0 || end < 0.0 || end > duration {
                return Err(EditError::Invalid("errors.layerSheet.invalidLayerExposureLength".into()));
            }
            let mut previous = -1.0;
            let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
            for key in plan.keys(id) {
                check()?;
                let name = key.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                let tick = num(&key, "tick").unwrap_or(f64::NAN);
                if name.is_empty() || seen.contains(&name) || tick.fract() != 0.0 || tick.is_nan() || tick < 0.0 || tick <= previous || tick >= end {
                    return Err(EditError::Invalid(order.into()));
                }
                previous = tick;
                crate::sheet_frames::valid_easing(&key)?;
                if let Some(number) = name.strip_prefix("cell-").filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).and_then(|n| n.parse::<f64>().ok()) {
                    largest = largest.max(number);
                }
                match (key.get("sourceTick"), key.path(&["value", "frameId"])) {
                    (Some(source), _) => {
                        if !source.as_f64().is_some_and(|t| t.is_finite() && (0.0..=MAX_SHEET_TICKS).contains(&t)) {
                            return Err(EditError::Invalid("errors.layerSheet.invalidImportedLayerTiming".into()));
                        }
                    }
                    (None, Some(Value::Null)) => {}
                    (None, frame) => {
                        let known = frame.and_then(Value::as_str).is_some_and(|frame| plan.captured(frame).is_some() || self.frame_by_id(frame).is_some());
                        if !known {
                            return Err(EditError::Invalid("errors.layerSheet.layerKeyReferencesAMissingPose".into()));
                        }
                    }
                }
                seen.insert(name);
            }
        }
        // An untouched track may not outlast a shortened sheet.
        let untouched = plan.before.get("tracks").and_then(Value::as_obj).map(|tracks| tracks.iter().filter(|(id, _)| !plan.removed_tracks.iter().any(|removed| removed.as_str() == &***id) && !ids.iter().any(|touched| touched.as_str() == &***id)).filter_map(|(_, track)| num(track, "end")).fold(0.0, f64::max));
        if untouched.is_some_and(|end| end > duration) {
            return Err(EditError::Invalid("errors.layerSheet.invalidLayerExposureLength".into()));
        }
        if plan.next_id <= largest {
            return Err(EditError::Invalid("errors.layerSheet.layerKeyIdentityCounterIsInvalid".into()));
        }
        Ok(())
    }

    /// `materialize(id, key)`: an imported key becomes the pose it showed.
    pub(crate) fn materialize(&self, plan: &mut Plan, id: &str, key: &Value) -> Result<(), EditError> {
        let mut keys = plan.keys(id);
        let Some(at) = keys.iter().position(|k| k.get("id") == key.get("id")) else { return Ok(()) };
        if keys[at].get("sourceTick").is_none() {
            return Ok(());
        }
        let old = items(plan.before.path(&["tracks", id, "keys"])).into_iter().find(|k| k.get("id") == key.get("id"));
        let tick = old.as_ref().and_then(|k| num(k, "tick")).or_else(|| num(&keys[at], "tick")).unwrap_or(0.0);
        let frame = self.evaluated(tick, false)?;
        let mut owned = keys[at].as_obj().cloned().unwrap_or_default();
        owned.set("value", plan.capture(&frame, id));
        owned.remove("sourceTick");
        keys[at] = Value::object(owned);
        plan.set_keys(id, keys);
        Ok(())
    }

    fn styk_mut(&mut self) -> Option<&mut Obj> {
        self.report.make_obj()?.get_mut("_styk")?.make_obj()
    }

    fn set_sheet(&mut self, sheet: &Value, layers: &Value) {
        if let Some(styk) = self.styk_mut() {
            styk.set("layerSheet", sheet.clone());
            styk.set("layers", layers.clone());
        }
    }

    /// `report._styk.frameSources ??= {}`.
    fn sources_mut(&mut self) -> &mut Obj {
        let styk = self.styk_mut().expect("a layer-sheet document has _styk");
        if !styk.get("frameSources").is_some_and(Value::is_object) {
            styk.set("frameSources", Value::object(Obj::new()));
        }
        styk.get_mut("frameSources").and_then(Value::make_obj).expect("just set")
    }

    /// The event of a published or replayed sheet command: every layer view refreshes.
    fn emit_sheet(&mut self, kind: &str, label: &str, source_ids: Vec<Value>, definition: bool) {
        self.layer_event_pending = false;
        // `{layers: true, layerRevision, ...detail}` over the base event, whose
        // `structural` and `timing` the detail sets.
        let mut event = Obj::new();
        event.set("kind", Value::str(kind));
        event.set("frameIndex", Value::Num(self.frame_index as f64));
        event.set("tick", Value::Num(self.tick));
        event.set("structural", Value::Bool(true));
        event.set("timing", Value::Bool(true));
        event.set("layers", Value::Bool(true));
        event.set("layerRevision", Value::Num(self.layer_revision as f64));
        event.set("label", Value::str(label));
        event.set("layerSheet", Value::Bool(true));
        event.set("definition", Value::Bool(definition));
        event.set("frameIndices", Value::array(Vec::new()));
        event.set("sourceIds", Value::array(source_ids));
        self.events.push(Value::object(event));
    }

    /// `applyLayerSheetCommand(editor, command, direction)`.
    pub(crate) fn apply_sheet_command(&mut self, command: &Command, direction: Direction) -> Result<(), EditError> {
        let _scope = crate::prof::scope("sheet::apply_command");
        let CommandKind::LayerSheet { before, after, before_layers, after_layers, sources, definitions, backgrounds, blocks, .. } = &command.kind else { return Ok(()) };
        let (sheet, layers, selection, revision) = match direction {
            Direction::Before => (before, before_layers, &command.before_selection, command.before_revision),
            Direction::After => (after, after_layers, &command.after_selection, command.after_revision),
        };
        self.set_sheet(sheet, layers);
        // The definitions the command added go before it and come back after it.
        if let Some((index, added)) = definitions
            && let Some(figures) = self.report.make_obj().and_then(|r| r.get_mut("figure_types")).and_then(Value::make_arr)
        {
            match direction {
                Direction::Before => {
                    figures.drain(*index..(*index + added.len()).min(figures.len()));
                }
                Direction::After => {
                    let at = (*index).min(figures.len());
                    figures.splice(at..at, added.iter().cloned());
                }
            }
        }
        // The worlds a block key added, or a deleted block layer took away.
        if let Some(blocks) = blocks {
            self.apply_sheet_blocks(blocks, direction);
        }
        // The backgrounds a paste brought with the scene likewise.
        if let Some((index, added)) = backgrounds
            && let Some(table) = self.report.make_obj().and_then(|r| r.get_mut("backgrounds")).and_then(Value::make_arr)
        {
            match direction {
                Direction::Before => {
                    table.drain(*index..(*index + added.len()).min(table.len()));
                }
                Direction::After => {
                    let at = (*index).min(table.len());
                    table.splice(at..at, added.iter().cloned());
                }
            }
        }
        // `_applyFrameSourceChanges`: the command's captures exist after it, not before.
        if !sources.is_empty() {
            let table = self.sources_mut();
            match direction {
                Direction::After => table.set_all(sources.iter().map(|(id, source)| (id.as_str(), source.clone()))),
                Direction::Before => table.remove_all(sources.iter().map(|(id, _)| id.as_str())),
            }
            if direction == Direction::Before && table.is_empty() {
                self.styk_mut().and_then(|styk| styk.remove("frameSources"));
            }
        }
        let frames: Vec<Value> = sources.iter().map(|(_, frame)| frame.clone()).collect();
        match direction {
            Direction::Before => self.track_frames(&frames, &[], false)?,
            Direction::After => self.track_frames(&[], &frames, false)?,
        };
        self.layer_revision += 1;
        self.retained = None;
        self.restore_selection(selection)?;
        self.revision = revision;
        let source_ids = sources.iter().map(|(id, _)| Value::str(id)).collect();
        self.emit_sheet("history", &command.label, source_ids, definitions.is_some());
        Ok(())
    }

    /// `_pruneFrameSources`: this session's pose captures that neither the sheet nor
    /// any history entry refers to any more are dropped.
    pub(crate) fn prune_frame_sources(&mut self) {
        if self.generated_sources.is_empty() {
            return;
        }
        // Only generated IDs can be dropped. Remove live ones from a bounded candidate set,
        // rather than linearly searching an ever-growing list of every source in every snapshot.
        let mut pending: std::collections::HashSet<&str> = self.generated_sources.iter().map(String::as_str).collect();
        // The live report and the history heads keep these immutable arrays alive throughout
        // this walk. Most tracks in consecutive snapshots share their keys, even after an edit.
        let mut seen = FastSet::default();
        let mut keep_sheet = |sheet: Option<&Value>, pending: &mut std::collections::HashSet<&str>| {
            let Some(tracks) = sheet.and_then(|s| s.get("tracks")).and_then(Value::as_obj) else { return };
            for (_, track) in tracks.iter() {
                let Some(keys) = track.get("keys").and_then(Value::as_arr) else { continue };
                if keys.is_empty() || !seen.insert(keys.as_ptr()) {
                    continue;
                }
                for key in keys {
                    let patches = key.get("movieclipPatches").and_then(Value::as_arr).unwrap_or_default();
                    for id in key.path(&["value", "frameId"]).into_iter().chain(patches.iter().filter_map(|patch| patch.get("frameId"))).filter_map(Value::as_str) {
                        pending.remove(id);
                    }
                }
            }
        };
        keep_sheet(self.report.path(&["_styk", "layerSheet"]), &mut pending);
        let keep_animation = |animation: Option<&Value>, pending: &mut std::collections::HashSet<&str>| {
            let channels = animation.and_then(|a| a.get("channels")).and_then(Value::as_arr).unwrap_or_default();
            for channel in channels.iter().filter(|c| c.get("property").and_then(Value::as_str) == Some("pose")) {
                for key in channel.get("keys").and_then(Value::as_arr).unwrap_or_default() {
                    if let Some(id) = key.path(&["value", "frameId"]).and_then(Value::as_str) {
                        pending.remove(id);
                    }
                }
            }
        };
        keep_animation(self.report.path(&["_styk", "animation"]), &mut pending);
        if pending.is_empty() {
            return;
        }
        // `historyCommands`: the entries of batches count as entries.
        fn flatten<'a>(commands: impl Iterator<Item = &'a Command>, out: &mut Vec<&'a Command>) {
            for command in commands {
                match &command.kind {
                    CommandKind::Batch { commands } => flatten(commands.iter(), out),
                    _ => out.push(command),
                }
            }
        }
        let mut history = Vec::new();
        flatten(self.undo.iter().chain(self.redo.iter()).map(|entry| &**entry), &mut history);
        // Captures owned by a sheet command are unconditionally retained. Check
        // those direct references before walking the commands' sheet snapshots.
        for command in &history {
            if let CommandKind::LayerSheet { sources, .. } = &command.kind {
                for (id, _) in sources.iter() {
                    pending.remove(id.as_str());
                }
            }
        }
        for command in history {
            if pending.is_empty() {
                return;
            }
            if let CommandKind::LayerSheet { before, after, .. } = &command.kind {
                keep_sheet(Some(before), &mut pending);
                keep_sheet(Some(after), &mut pending);
            }
            if let CommandKind::Animation { before, after, .. } = &command.kind {
                keep_animation(before.as_ref(), &mut pending);
                keep_animation(Some(after), &mut pending);
            }
            if let CommandKind::Layers { migration: Some(migration), .. } = &command.kind {
                migration.retain_sources(|id| { pending.remove(id); });
            }
            if let CommandKind::MovieclipPoses { before, after } = &command.kind {
                for entry in before.iter().chain(after) {
                    if let Some(id) = entry.place.source_id() { pending.remove(id); }
                }
            }
            if let CommandKind::Topology { before, after, .. } = &command.kind {
                for entry in before.frames.iter().chain(&after.frames) {
                    if let Some(id) = entry.place.source_id() { pending.remove(id); }
                }
            }
        }
        // Keep removal and figure accounting in capture order, never hash-table order.
        let dropped: Vec<String> = self.generated_sources.iter().filter(|id| pending.contains(id.as_str())).cloned().collect();
        if dropped.is_empty() {
            return;
        }
        self.generated_sources.retain(|id| !dropped.contains(id));
        let keep_table = self.source_table_was_present;
        let mut removed = Vec::new();
        if let Some(styk) = self.styk_mut() {
            let empty = match styk.get_mut("frameSources").and_then(Value::make_obj) {
                Some(table) => {
                    removed.extend(dropped.iter().filter_map(|id| table.remove(id)));
                    table.is_empty()
                }
                None => false,
            };
            if empty && !keep_table {
                styk.remove("frameSources");
            }
        }
        // Counting never fails here: nothing is recorded, so no figure is new.
        let _ = self.track_frames(&removed, &[], false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Value { styk_doc::json::parse(text.as_bytes()).unwrap() }

    fn easing(keys: &[Value], tick: f64) -> Value {
        let mut out = Obj::new();
        for (name, value) in inherited_easing(keys, tick) {
            out.set(name, value);
        }
        Value::object(out)
    }

    #[test]
    fn a_pose_changed_is_a_pose_whose_signature_changed() {
        // Two frames whose figures differ in each way a signature sees (a value, a key's place, a join's target) and in ways it does not
        // (the slot, the caches, the slot a join names when it names the same figure).
        let before = parse(r#"[
            {"object_slot":0,"unique_id":1,"root_x":1,"angles":[0.5,1],"join":null},
            {"object_slot":1,"unique_id":2,"root_x":2,"angles":[0.5,1],"join":{"target_object_slot":0,"target_vertex":3},"runtime_segments":[1]},
            {"object_slot":2,"unique_id":3,"root_x":-0,"join":{"target_object_slot":1,"target_vertex":1}},
            {"object_slot":3,"unique_id":4,"root_x":4,"scale":1,"_movieclipSample":{"a":1}},
            {"object_slot":4,"unique_id":5,"root_x":5,"join":{"target_object_slot":9,"target_unique_id":1}},
            {"object_slot":5,"unique_id":6,"root_x":6,"join":7},
            {"object_slot":6,"unique_id":7,"root_x":7,"angles":[1,2]}
        ]"#);
        let after = parse(r#"[
            {"object_slot":1,"unique_id":2,"root_x":2,"angles":[0.5,1],"join":{"target_object_slot":3,"target_vertex":3}},
            {"object_slot":0,"unique_id":3,"root_x":0,"join":{"target_object_slot":1,"target_vertex":1},"runtime_segments":[2]},
            {"object_slot":2,"unique_id":4,"scale":1,"root_x":4},
            {"object_slot":3,"unique_id":1,"root_x":1,"angles":[0.5,1],"join":false},
            {"object_slot":4,"unique_id":5,"root_x":5,"join":{"target_unique_id":1}},
            {"object_slot":5,"unique_id":6,"root_x":6,"join":8},
            {"object_slot":6,"unique_id":7,"root_x":7,"angles":[1,2.5]}
        ]"#);
        let (old, new) = (before.as_arr().unwrap(), after.as_arr().unwrap());
        let mut differ = 0;
        for a in old.iter().chain(new) {
            for b in old.iter().chain(new) {
                for (a_objects, b_objects) in [(old, new), (new, old), (old, old), (new, new)] {
                    let expected = signature(a, a_objects) != signature(b, b_objects);
                    assert_eq!(changed_pose(a, a_objects, b, b_objects), expected, "{a} against {b}");
                    differ += usize::from(expected);
                }
            }
        }
        assert!(differ > 0 && differ < 14 * 14 * 4, "the poses compared both alike and unlike");
    }

    #[test]
    fn a_new_key_inherits_the_nearest_earlier_visible_key() {
        // The key at 8 is later and the key at 4 is hidden: only the bezier key at 2 counts at tick 5.
        let keys = [
            parse(r#"{"tick":8,"interpolation":"linear"}"#),
            parse(r#"{"tick":2,"interpolation":"bezier","bezier":[0.1,0.2,0.8,0.9]}"#),
            parse(r#"{"tick":4,"hidden":true,"interpolation":"linear"}"#),
        ];
        assert_eq!(styk_doc::json::to_string(&easing(&keys, 5.0)), r#"{"interpolation":"bezier","bezier":[0.1,0.2,0.8,0.9]}"#);
        // A key at the same tick is not before it.
        assert_eq!(styk_doc::json::to_string(&easing(&keys, 2.0)), r#"{"interpolation":"constant"}"#);
        // Later keys, once a visible key is before.
        assert_eq!(styk_doc::json::to_string(&easing(&keys, 9.0)), r#"{"interpolation":"linear"}"#);
    }

    #[test]
    fn a_key_with_nothing_before_it_holds() {
        let keys = [parse(r#"{"tick":8,"interpolation":"linear"}"#)];
        for tick in [0.0, 8.0] {
            assert_eq!(styk_doc::json::to_string(&easing(&keys, tick)), r#"{"interpolation":"constant"}"#, "tick {tick}");
        }
        assert_eq!(styk_doc::json::to_string(&easing(&[], 3.0)), r#"{"interpolation":"constant"}"#);
    }

    #[test]
    fn a_key_without_an_interpolation_eases_linearly_and_hold_reads_as_constant() {
        let keys = [parse(r#"{"tick":1}"#), parse(r#"{"tick":3,"interpolation":"hold"}"#)];
        assert_eq!(styk_doc::json::to_string(&easing(&keys, 2.0)), r#"{"interpolation":"linear"}"#);
        assert_eq!(styk_doc::json::to_string(&easing(&keys, 4.0)), r#"{"interpolation":"constant"}"#);
    }

    #[test]
    fn a_bezier_curve_is_copied_and_never_shared() {
        // The inherited curve is a value of its own: changing the new key's controls leaves the key it came from alone.
        let keys = [parse(r#"{"tick":2,"interpolation":"bezier","bezier":[0.1,0.2,0.8,0.9]}"#)];
        let mut inherited = easing(&keys, 5.0);
        inherited.make_obj().unwrap().get_mut("bezier").unwrap().make_arr().unwrap()[0] = Value::Num(0.5);
        assert_eq!(styk_doc::json::to_string(&inherited), r#"{"interpolation":"bezier","bezier":[0.5,0.2,0.8,0.9]}"#);
        assert_eq!(styk_doc::json::to_string(keys[0].get("bezier").unwrap()), "[0.1,0.2,0.8,0.9]");
    }

    #[test]
    fn a_figure_replaced_twice_in_one_call_keeps_only_its_last_patch() {
        let report = parse(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/edit/sheet-movieclip.document.json")).unwrap());
        let mut editor = crate::Editor::new(report, crate::Options { property_channels: true, layer_timeline: true, auto_key: false });
        let mut plan = editor.planner(&["layer-1".to_string()]).unwrap();
        // Figure 1 is named twice, for two pose sources, and figure 2 once: the repeated calls this stands for leave figure 1 with the second.
        let by = |uid: u32, frame_id: &str| Replacement { uid, frame: &Value::Null, extra: Some(("frameId", Value::str(frame_id))) };
        editor.replace_each_at(&mut plan, "layer-1", 2.0, &[by(1, "frame-3"), by(2, "frame-3"), by(1, "frame-4")], 7.0).unwrap();
        editor.publish(plan, "Replace", crate::select::SelectionState::default(), None).unwrap();
        let keys = items(editor.report.path(&["_styk", "layerSheet", "tracks", "layer-1", "keys"]));
        let key = keys.iter().find(|key| num(key, "tick") == Some(2.0)).expect("the replacement makes a key at its tick");
        let patches: Vec<(f64, String)> = items(key.get("movieclipPatches")).iter().map(|patch| (num(patch, "uid").unwrap(), patch.get("frameId").and_then(Value::as_str).unwrap().to_string())).collect();
        assert_eq!(patches.iter().filter(|(uid, _)| *uid == 1.0).collect::<Vec<_>>(), [&(1.0, "frame-4".to_string())], "one patch for the figure named twice, the last: {patches:?}");
        assert_eq!(patches.iter().filter(|(uid, _)| *uid == 2.0).count(), 1, "{patches:?}");
    }
}
