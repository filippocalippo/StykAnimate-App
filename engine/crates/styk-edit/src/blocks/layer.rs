//! A block layer itself: made with its first key (`createBlockLayer`), its settings (`setBlockLayer`), the frame of a key that shows an
//! empty world, and its worlds taken away with it when it is deleted.

use styk_doc::{Obj, Value};

use super::{carrier, empty_world};
use crate::content::{Forks, LayerKind};
use crate::sheet::{create_frame, Plan};
use crate::{EditError, Editor};

/// The largest object identity the editor allocates.
const MAX_ALLOCATED_UID: u32 = 0x7fff_fffe;

fn invalid(key: &str) -> EditError {
    EditError::Invalid(key.into())
}

/// `#rrggbb`, as given.
fn hex(value: &Value) -> bool {
    value.as_str().is_some_and(|t| t.len() == 7 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A whole number within `limit` of zero.
fn whole(value: Option<&Value>, low: f64, high: f64) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.fract() == 0.0 && (low..=high).contains(n))
}

/// The settings `patch` makes of `current` (a layer's `blocks` record, or the defaults), checked as opening checks them:
/// `{cell, origin: {x, y}, darken, tint}`, every field optional. Fields of the record this build does not know are kept.
fn settings(current: &Obj, patch: &Value) -> Result<Value, EditError> {
    let refused = || invalid("errors.blocks.invalidBlockLayerSettings");
    let patch = match patch {
        Value::Null => Obj::new(),
        other => other.as_obj().cloned().ok_or_else(refused)?,
    };
    if patch.keys().any(|key| !["cell", "origin", "darken", "tint"].contains(&&**key)) {
        return Err(refused());
    }
    let mut record = current.clone();
    record.set("version", Value::Num(1.0));
    if let Some(cell) = patch.get("cell") {
        let cell = whole(Some(cell), styk_blocks::MIN_CELL_SIZE as f64, styk_blocks::MAX_CELL_SIZE as f64).ok_or_else(refused)?;
        record.set("cell", Value::Num(cell));
    }
    if let Some(origin) = patch.get("origin") {
        let limit = crate::load::MAX_BLOCK_ORIGIN;
        let x = whole(origin.get("x"), -limit, limit).ok_or_else(refused)?;
        let y = whole(origin.get("y"), -limit, limit).ok_or_else(refused)?;
        let mut point = Obj::new();
        point.set("x", Value::Num(x));
        point.set("y", Value::Num(y));
        record.set("origin", Value::object(point));
    }
    let mut shade = record.get("shade").and_then(Value::as_obj).cloned().unwrap_or_default();
    if let Some(darken) = patch.get("darken") {
        let darken = darken.as_f64().filter(|d| d.is_finite() && (0.0..=1.0).contains(d)).ok_or_else(refused)?;
        shade.set("darken", Value::Num(darken));
    }
    if let Some(tint) = patch.get("tint") {
        if !tint.is_null() && !hex(tint) {
            return Err(refused());
        }
        shade.set("tint", tint.clone());
    }
    record.set("shade", Value::object(shade));
    Ok(Value::object(record))
}

impl Editor {
    /// The cell size a new block layer starts with: the canvas height over 22.5 (48 for 1080), within the limits.
    fn default_cell(&self) -> f64 {
        let height = self.report.get("canvas_height").and_then(Value::as_f64).filter(|h| h.is_finite() && *h > 0.0).unwrap_or(480.0);
        (height / 22.5).round().clamp(styk_blocks::MIN_CELL_SIZE as f64, styk_blocks::MAX_CELL_SIZE as f64)
    }

    /// The settings of a new block layer: the defaults, then `options`' cell, origin, darken and tint.
    fn new_block_settings(&self, options: &Value) -> Result<Value, EditError> {
        let mut defaults = Obj::new();
        defaults.set("version", Value::Num(1.0));
        defaults.set("cell", Value::Num(self.default_cell()));
        let mut origin = Obj::new();
        origin.set("x", Value::Num(0.0));
        origin.set("y", Value::Num(0.0));
        defaults.set("origin", Value::object(origin));
        let mut shade = Obj::new();
        shade.set("darken", Value::Num(0.0));
        shade.set("tint", Value::Null);
        defaults.set("shade", Value::object(shade));
        let mut patch = Obj::new();
        for key in ["cell", "origin", "darken", "tint"] {
            if let Some(value) = options.get(key) {
                patch.set(key, value.clone());
            }
        }
        settings(&defaults, &Value::object(patch))
    }

    /// `createBlockLayer(name, {cell, origin, darken, tint, index, folderId})`: a block layer with its first key, which shows an empty
    /// world, as one entry. Answers the layer.
    pub(crate) fn create_block_layer(&mut self, name: &Value, options: &Value) -> Result<Value, EditError> {
        let blocks = self.new_block_settings(options)?;
        let name = if name.is_null() { Value::str("Blocks") } else { name.clone() };
        let mut placement = Obj::new();
        for key in ["index", "folderId"] {
            if let Some(value) = options.get(key) {
                placement.set(key, value.clone());
            }
        }
        self.movieclip_batch("New block layer", |editor| {
            let layer = editor.create_layer(&name, &Value::object(placement), None)?;
            let id = layer.get("id").and_then(Value::as_str).map(str::to_string).ok_or_else(|| EditError::Unported("a layer without an id".into()))?;
            editor.layer_edit("New block layer", vec![(vec!["byId".into(), id.clone(), "blocks".into()], Some(blocks.clone()), false)], false, None)?;
            editor.content_key(std::slice::from_ref(&id), 0.0, true)?;
            Ok(crate::content::with_field(&layer, "blocks", blocks))
        })
    }

    /// `setBlockLayer(id, {cell, origin, darken, tint})`: a block layer's settings, as one entry. Its worlds do not change: a cell is an
    /// index into the grid, whatever its size.
    pub(crate) fn set_block_layer(&mut self, id: &Value, patch: &Value) -> Result<bool, EditError> {
        let id = id.as_str().map(str::to_string).unwrap_or_else(|| self.active_layer());
        if self.layer_kind(&id) != LayerKind::Blocks {
            return Err(invalid("errors.blocks.chooseABlockLayer"));
        }
        if self.track_locked(&id) {
            let name = Value::str(&crate::layers::layer_title(self.report.path(&["_styk", "layers"]), &id));
            return Err(crate::invalid_with("errors.editorLayerSheet.unlockBeforeEditingIt", vec![("name", name)]));
        }
        let current = self.report.path(&["_styk", "layers", "byId", &id, "blocks"]).and_then(Value::as_obj).cloned().unwrap_or_default();
        let next = settings(&current, patch)?;
        self.layer_edit("Edit block layer", vec![(vec!["byId".into(), id, "blocks".into()], Some(next), false)], false, None)
    }

    /// The frame of a key of the block layer `id` that shows a new, empty world: a carrier of the figure type `type_id` (returned, for
    /// the plan to add) and its object, which is the layer's carrier object when the layer has one, else a new figure assigned to it.
    /// The world joins `forks`.
    pub(crate) fn blank_block_frame(&mut self, plan: &mut Plan, id: &str, type_id: f64, forks: &mut Forks) -> Result<(Value, Value), EditError> {
        let world = self.next_world_id(forks);
        forks.worlds.push((world.clone(), empty_world(id)));
        let carrier = carrier(type_id, &world);
        let uid = match self.layer_carrier_uid(plan, id) {
            Some(uid) => uid,
            None => {
                if self.next_uid > MAX_ALLOCATED_UID as u64 {
                    return Err(invalid("errors.editorLayerSheet.objectIdentityCapacityReached"));
                }
                let uid = self.next_uid as u32;
                self.next_uid += 1;
                uid
            }
        };
        plan.assign(uid, id);
        let object = crate::figures::create_object(&carrier, uid, 0.0, 0.0);
        Ok((create_frame(&[object]), carrier))
    }

    /// The object a key of the block layer `id` shows its world with, when one of its keys has one.
    fn layer_carrier_uid(&self, plan: &mut Plan, id: &str) -> Option<u32> {
        let keys = plan.keys(id);
        let layers = Some(&plan.layers);
        keys.iter().filter_map(|key| key.path(&["value", "frameId"]).and_then(Value::as_str).and_then(|frame| plan.captured(frame).cloned().or_else(|| self.frame_by_id(frame)))).find_map(|frame| {
            crate::frame::objects_of(&frame).iter().filter_map(crate::record::uid).find(|uid| crate::frame::layer_of(layers, *uid) == id)
        })
    }

    /// Deleting the block layer `id` takes its worlds with it, in the same entry (undoing it brings them back).
    pub(crate) fn forget_deleted_worlds(&self, plan: &mut Plan, id: &str) {
        if self.layer_kind(id) != LayerKind::Blocks {
            return;
        }
        let Some(table) = self.report.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj) else { return };
        plan.blocks.removed = table.iter().filter(|(_, world)| world.get("layer").and_then(Value::as_str) == Some(id)).map(|(world, record)| (world.to_string(), record.clone())).collect();
    }
}
