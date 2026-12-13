//! Promote one painted cell, leaving the rest of the world sparse. A normal figure track owns
//! the result: the cracks and the drop move with its keys, never with a second effects clip.
use styk_blocks::Cell;
use styk_doc::{Obj, Value};
use styk_eval::block_entity::Pose;

use super::landing::grid_error;
use crate::sheet::{Write, constant, create_frame, items, num};
use crate::{EditError, Editor};

fn invalid() -> EditError {
    EditError::Invalid("errors.blocks.invalidBlockEdit".into())
}

fn picture(block: &Value, index: f64) -> Result<Value, EditError> {
    let mut image = Obj::new();
    image.set("asset_index", Value::Num(index));
    image.set("data_url", block.get("data_url").cloned().ok_or_else(invalid)?);
    // Normalised picture coordinates. The segment runs from the centre to the right edge.
    for field in ["width", "height", "display_width", "display_height"] {
        image.set(field, Value::Num(2.0));
    }
    for (field, x) in [("anchor_start", 1.0), ("anchor_end", 2.0)] {
        let mut point = Obj::new();
        point.set("x", Value::Num(x));
        point.set("y", Value::Num(1.0));
        image.set(field, Value::object(point));
    }
    Ok(Value::object(image))
}

/// The art travels with the figure, including when pasted into another document. No dependency
/// on the original layer, a live game-art connection or the order of the destination's palette.
fn definition(id: f64, block: &Value, cracks: &Value, layer: styk_eval::blocks::BlockLayer, name: &str) -> Result<Value, EditError> {
    let mut entity = block.as_obj().cloned().ok_or_else(invalid)?;
    entity.remove("data_url");
    entity.set("version", Value::Num(1.0));
    let tint = styk_eval::blocks::hex_colour(block.get("tint")).unwrap_or([255; 3]);
    let shade = layer.tint.unwrap_or([255; 3]);
    let [r, g, b] = [0, 1, 2].map(|i| (tint[i] as f64 * (shade[i] as f64 * (1.0 - layer.darken)).round() / 255.0).round() as u8);
    entity.set("tint", Value::str(&format!("#{r:02x}{g:02x}{b:02x}")));
    let images = vec![picture(block, 0.0)?, picture(cracks, 1.0)?];
    // A standard, single picture segment. Replace the carrier's metadata, not its world.
    let mut figure = super::carrier(id, "").as_obj().cloned().ok_or_else(invalid)?;
    let segment = figure.get("segments").and_then(|v| v.item(0)).ok_or_else(invalid)?;
    let mut segment = segment.as_obj().cloned().ok_or_else(invalid)?;
    segment.set("length", Value::Num(layer.cell as f64 * 0.5));
    let mut metadata = Obj::new();
    metadata.set("blockEntity", Value::object(entity));
    figure.set("_styk", Value::object(metadata));
    figure.set("name", Value::str(name));
    figure.set("segments", Value::array(vec![Value::object(segment)]));
    figure.set("image_assets", Value::array(images));
    Ok(Value::object(figure))
}

fn with_pose(object: &Value, pose: Pose) -> Result<Value, EditError> {
    let mut record = object.as_obj().cloned().ok_or_else(invalid)?;
    let mut fields = object.get("_stykBlock").and_then(Value::as_obj).cloned().unwrap_or_default();
    pose.write(&mut fields);
    record.set("_stykBlock", Value::object(fields));
    Ok(Value::object(record))
}

impl Editor {
    pub(crate) fn convert_block_entity(&mut self, args: &Value) -> Result<Value, EditError> {
        let axis = |field| num(args, field).filter(|n| n.fract() == 0.0 && n.abs() <= i32::MAX as f64).map(|n| n as i32).ok_or_else(invalid);
        let cell = Cell::new(axis("x")?, axis("y")?);
        let target = self.block_target(args.get("layer").unwrap_or(&Value::Null), &Value::Null, true)?;
        let value = target.base.get(cell);
        let start = target.tick;
        let world_layer = &target.layer;
        let end = self.report.path(&["_styk", "layerSheet", "tracks", world_layer, "end"]).and_then(Value::as_f64).ok_or_else(invalid)?;
        if value == 0 || start >= end {
            return Err(EditError::Invalid("errors.blocks.nothingToBreakHere".into()));
        }
        if args.get("expected").is_some_and(|v| v.as_f64() != Some(value as f64)) || args.get("tick").is_some_and(|v| v.as_f64() != Some(start)) {
            return Err(invalid());
        }
        let block = self.report.path(&["_styk", "blockPalette"]).and_then(|v| v.item(value as usize - 1)).ok_or_else(invalid)?;
        let name = block.get("name").and_then(Value::as_str).filter(|n| !n.trim().is_empty()).unwrap_or("Block").chars().take(48).collect::<String>();
        // Reject malformed strips before forking a world key or allocating any figure/layer identities.
        let cracks = super::palette::stored_block(args.get("cracks").filter(|v| v.is_object()).ok_or_else(invalid)?)?;
        if cracks.get("id").and_then(Value::as_str) != Some(styk_eval::vfx::blocks::CRACKS_ID) || num(&cracks, "frames") != Some(10.0) {
            return Err(invalid());
        }
        let source = self.report.path(&["_styk", "layers", "byId", world_layer]).cloned().ok_or_else(invalid)?;
        let settings = styk_eval::blocks::layer(&source).ok_or_else(invalid)?;
        let mut placement = Obj::new();
        let order = items(self.report.path(&["_styk", "layers", "order"]));
        let index = order.iter().position(|v| v.as_str() == Some(world_layer)).ok_or_else(invalid)?;
        placement.set("index", Value::Num((index + 1) as f64));
        if let Some(folder) = source.get("folderId") {
            placement.set("folderId", folder.clone());
        }
        if self.next_uid > 0x7fff_fffe {
            return Err(EditError::Invalid("errors.editorLayerSheet.objectIdentityCapacityReached".into()));
        }
        let label = "Convert to block entity";
        self.movieclip_batch(label, |editor| {
            if target.key.is_none() {
                editor.content_key(std::slice::from_ref(world_layer), start, false)?;
            }
            // Only this run of equal tiles is promoted. The first different key, including air,
            // ends the figure. A later reappearance of the original tile is a *new* exposure.
            let mut until = end;
            let mut changes = Vec::new();
            for key in editor.block_keys(world_layer) {
                let t = num(&key, "tick").ok_or_else(invalid)?;
                if t < start { continue; }
                let Some(world) = editor.key_world(&key, world_layer) else { until = t; break };
                let mut cells = editor.typed_world(&world)?;
                if cells.get(cell) != value { until = t; break; }
                let edit = cells.set_cell(cell, 0).map_err(grid_error)?;
                changes.push((world, edit));
            }
            if until <= start || !editor.write_worlds(label, changes)? { return Err(invalid()); }
            let layer = editor.create_layer(&Value::str(&name), &Value::object(placement), None)?;
            let id = layer.get("id").and_then(Value::as_str).ok_or_else(invalid)?.to_string();
            if let Some(parallax) = source.get("parallax").filter(|p| p.is_object()) {
                editor.layer_edit(label, vec![(vec!["byId".into(), id.clone(), "parallax".into()], Some(parallax.clone()), false)], false, None)?;
            }
            let mut plan = editor.planner(std::slice::from_ref(&id))?;
            let type_id = crate::drawing_structure::next_figure_type(&items(editor.report.get("figure_types")));
            let figure = definition(type_id, &block, &cracks, settings, &name)?;
            let uid = editor.next_uid as u32;
            editor.next_uid += 1;
            let rect = target.grid.cell_rect(cell);
            let object = with_pose(&crate::figures::create_object(&figure, uid, rect.x + rect.w * 0.5, rect.y + rect.h * 0.5), Pose::default())?;
            plan.definitions.push(figure);
            plan.assign(uid, &id);
            plan.write(&id, start, &create_frame(std::slice::from_ref(&object)), Write { easing: Some(&constant()), extend: true, blank: false })?;
            plan.set_end(&id, until);
            let before = editor.selection_state();
            editor.select_ids(vec![uid]);
            editor.publish(plan, label, before, None)?;
            Ok(object)
        })
    }

    fn selected_block(&self) -> Result<(Value, Pose, String), EditError> {
        let (_, object) = self.object()?.ok_or_else(invalid)?;
        let layer = self.layer_of(crate::record::uid(&object).ok_or_else(invalid)?);
        if self.track_locked(&layer) || self.selection.uids.len() != 1 || self.figure_value(&object).path(&["_styk", "blockEntity", "version"]).and_then(Value::as_f64) != Some(1.0) {
            return Err(invalid());
        }
        let pose = object.get("_stykBlock").and_then(Pose::read).ok_or_else(invalid)?;
        Ok((object, pose, layer))
    }

    /// Property sliders participate in an open gesture, so a drag is a single undo.
    pub(crate) fn set_block_entity(&mut self, args: &Value) -> Result<bool, EditError> {
        let (object, current, _) = self.selected_block()?;
        let mut next = object.get("_stykBlock").and_then(Value::as_obj).cloned().ok_or_else(invalid)?;
        for (key, value) in args.as_obj().ok_or_else(invalid)?.iter() {
            if !matches!(&**key, "progress" | "drop" | "size" | "hover" | "bob") { return Err(invalid()); }
            next.set(key, value.clone());
        }
        let pose = Pose::read(&Value::object(next)).ok_or_else(invalid)?;
        if current == pose { return Ok(false); }
        self.object_edit("Edit block entity", |editor| {
            let uid = crate::record::uid(&object);
            let (slot, active) = editor.frame_objects().into_iter().enumerate().find(|(_, o)| crate::record::uid(o) == uid).ok_or_else(invalid)?;
            let record = with_pose(&active, pose)?;
            editor.replace_frame_object(slot, record.as_obj().cloned().ok_or_else(invalid)?).ok_or_else(invalid)?;
            Ok(())
        })
    }

    /// Insert two real pose keys; never silently replace a later pose or retime someone else's animation.
    pub(crate) fn animate_block_break(&mut self, args: &Value) -> Result<bool, EditError> {
        let (object, mut pose, id) = self.selected_block()?;
        let start = self.tick_or_playhead(&Value::Null);
        let length = num(args, "length").filter(|n| n.fract() == 0.0 && (1.0..=600.0).contains(n)).ok_or_else(invalid)?;
        let impact = start + length;
        let mut plan = self.planner(std::slice::from_ref(&id))?;
        let end = plan.end(&id);
        let keys = plan.keys(&id);
        let intersects = keys.iter().any(|key| num(key, "tick").is_some_and(|t| t > start && t <= impact));
        if impact >= crate::sheet::MAX_SHEET_TICKS || intersects || (impact >= end && end < plan.duration) {
            return Err(EditError::Invalid("errors.blocks.breakWouldOverwrite".into()));
        }
        let current = self.evaluated(start, false)?;
        if crate::frame::objects_of(&current).iter().filter(|o| crate::record::uid(o).is_some_and(|u| self.layer_of(u) == id)).count() != 1 {
            return Err(EditError::Invalid("errors.blocks.breakNeedsTrack".into()));
        }
        if pose.progress == 100.0 { pose.progress = 0.0; }
        let start_pose = with_pose(&object, pose)?;
        let end_pose = with_pose(&object, Pose { progress: 100.0, ..pose })?;
        let linear = Value::object(Obj::new());
        if end == plan.duration && impact + 1.0 > end {
            // Expose the result for a beat on short scenes, extending only layers held to the old end.
            let after = (impact + 13.0).min(crate::sheet::MAX_SHEET_TICKS);
            let to_extend = plan.before.get("tracks").and_then(Value::as_obj).ok_or_else(invalid)?.iter()
                .filter(|(_, track)| num(track, "end") == Some(end)).map(|(track, _)| track.to_string()).collect::<Vec<_>>();
            for track in to_extend { plan.set_end(&track, after); }
            plan.duration = after;
        }
        plan.write(&id, start, &create_frame(&[start_pose]), Write { easing: Some(&linear), extend: true, blank: false })?;
        plan.write(&id, impact, &create_frame(&[end_pose]), Write { easing: Some(&constant()), extend: true, blank: false })?;
        self.publish(plan, "Animate block break", self.selection_state(), None)
    }
}
