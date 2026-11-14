//! Where an edit of a block layer lands, and the one way it lands (docs/engine/blocks.md, "Editing").
//!
//! An edit is asked for at a tick of a block layer. With Auto key on, an edit away from a key of the layer makes a key at the tick whose
//! world starts as a share of the world on show (the timeline's own copy of a key, `Editor::content_key`); off, it edits the world on
//! show for its whole hold. Either way the edit is then carried forward into every later key of the layer, each cell wherever that key
//! still held the cell's old value (`styk_blocks::World::carry_edit`), chunks staying shared wherever nothing changed. Blocks the palette
//! lacks are added first. All of it is one history entry.

use std::sync::Arc;

use styk_blocks::{Edit, Grid, World};
use styk_doc::Value;

use crate::content::{carrier_world, LayerKind};
use crate::sheet::{items, key_at, num};
use crate::{EditError, Editor};

/// What an edit asked for at `tick` of block layer `layer` starts from, as the document is now.
#[derive(Clone, Debug)]
pub(crate) struct Target {
    pub layer: String,
    pub tick: f64,
    pub grid: Grid,
    /// The key the edit lands on, its tick and the world it shows; `None` when the edit makes a key at `tick` (Auto key away from a
    /// key, or no key to edit there).
    pub key: Option<(f64, String)>,
    /// The world on show at `tick` (the one a new key copies): what a gesture's draft is drawn over.
    pub shown: Option<Arc<str>>,
    /// The cells the edit starts from: the world on show, or none.
    pub base: World,
}

impl Editor {
    /// The keys of `layer`'s track, in order.
    pub(crate) fn block_keys(&self, layer: &str) -> Vec<Value> {
        items(self.report.path(&["_styk", "layerSheet", "tracks", layer, "keys"]))
    }

    /// The world the key `key` of the block layer `layer` shows: the world its carrier names.
    pub(crate) fn key_world(&self, key: &Value, layer: &str) -> Option<String> {
        let frame = key.path(&["value", "frameId"]).and_then(Value::as_str).and_then(|frame| self.frame_by_id(frame))?;
        let layers = self.report.path(&["_styk", "layers"]);
        let object = crate::frame::objects_of(&frame).into_iter().find(|object| crate::record::uid(object).is_some_and(|uid| crate::frame::layer_of(layers, uid) == layer))?;
        let figures = self.report.get("figure_types").and_then(Value::elements)?;
        let figure = figures.iter().find(|figure| figure.get("figure_type_id") == object.get("figure_type_id"))?;
        carrier_world(&figure).map(str::to_string)
    }

    /// The typed cells of world `id`, as the document holds them now.
    pub(crate) fn typed_world(&self, id: &str) -> Result<World, EditError> {
        let prepared = self.prepared()?;
        match prepared.doc.block_worlds.get(id) {
            Some(world) => Ok(world.world.clone()),
            None => super::worlds::read_record(&self.world_record(id).ok_or_else(|| EditError::Invalid("errors.blocks.aBlockKeyNamesAMissingWorld".into()))?),
        }
    }

    /// The block layer `layer` (the active layer when none is named) checked for an edit: a block layer, shown and unlocked. Its grid.
    pub(crate) fn editable_block_layer(&self, layer: &Value) -> Result<(String, Grid), EditError> {
        let id = layer.as_str().map(str::to_string).unwrap_or_else(|| self.active_layer());
        if self.layer_kind(&id) != LayerKind::Blocks {
            return Err(EditError::Invalid("errors.blocks.chooseABlockLayer".into()));
        }
        let record = self.report.path(&["_styk", "layers", "byId", &id]);
        if self.track_locked(&id) || !record.and_then(|layer| layer.get("visible")).is_some_and(Value::truthy) {
            let name = Value::str(&crate::layers::layer_title(self.report.path(&["_styk", "layers"]), &id));
            return Err(crate::invalid_with("errors.blocks.showAndUnlockBeforeEditingBlocks", vec![("name", name)]));
        }
        let settings = record.and_then(styk_eval::blocks::layer).ok_or_else(|| EditError::Invalid("errors.layers.invalidBlockLayerMetadata".into()))?;
        Ok((id, settings.grid()))
    }

    /// Where an edit at `tick` of `layer` lands (`auto_key`: whether Auto key is on for it) and what it starts from. Refused when the
    /// layer cannot be edited, or when Auto key is off and no key of the layer shows a world at `tick`.
    pub(crate) fn block_target(&self, layer: &Value, tick: &Value, auto_key: bool) -> Result<Target, EditError> {
        let (layer, grid) = self.editable_block_layer(layer)?;
        let tick = self.tick_or_playhead(tick);
        if !tick.is_finite() || tick < 0.0 || tick.fract() != 0.0 || tick > crate::sheet::MAX_SHEET_TICKS {
            return Err(EditError::Invalid("errors.blocks.invalidBlockEdit".into()));
        }
        let keys = self.block_keys(&layer);
        let end = self.report.path(&["_styk", "layerSheet", "tracks", &layer, "end"]).and_then(Value::as_f64).unwrap_or(0.0);
        // The key on show at `tick`, and the one a new key there copies (the last one, past the layer's end).
        let on_show = key_at(&keys, tick).filter(|_| tick < end);
        let copied = key_at(&keys, tick.min(end - 1.0));
        let shown = copied.and_then(|at| self.key_world(&keys[at], &layer));
        let key = match on_show {
            Some(at) if !(auto_key && num(&keys[at], "tick") != Some(tick)) => {
                let world = self.key_world(&keys[at], &layer).ok_or_else(|| EditError::Invalid("errors.blocks.aBlockKeyNamesAMissingWorld".into()))?;
                Some((num(&keys[at], "tick").unwrap_or(0.0), world))
            }
            _ if auto_key => None,
            _ => return Err(EditError::Invalid("errors.blocks.noBlocksHereToEdit".into())),
        };
        let base = match &shown {
            Some(world) => self.typed_world(world)?,
            None => World::new(),
        };
        Ok(Target { layer, tick, grid, key, shown: shown.map(|world| Arc::from(world.as_str())), base })
    }

    /// Lands `edit` (made over `target.base`) as one entry labelled `label`: the blocks of `definitions` added to the palette (each the
    /// value the edit gave it and its record), the key made where the target says, the edit carried into the world the key shows and
    /// forward into the later keys of the layer. `target` is resolved again, so an edit made over a world that changed since lands on
    /// the world as it is (each cell wherever it still held what the edit found). Whether anything changed.
    pub(crate) fn land(&mut self, label: &str, target: &Target, auto_key: bool, edit: &Edit, definitions: &[(u16, Value)]) -> Result<bool, EditError> {
        if edit.is_empty() {
            return Ok(false);
        }
        let layer = Value::str(&target.layer);
        let target = self.block_target(&layer, &Value::Num(target.tick), auto_key)?;
        // The later keys' worlds, read before anything changes (a key made at the target's tick is not one of them).
        let key_tick = target.key.as_ref().map_or(target.tick, |(tick, _)| *tick);
        let mut later: Vec<(String, World)> = Vec::new();
        for key in self.block_keys(&target.layer).iter().filter(|key| num(key, "tick").is_some_and(|tick| tick > key_tick)) {
            let Some(world) = self.key_world(key, &target.layer) else { continue };
            if target.key.as_ref().is_some_and(|(_, edited)| *edited == world) || later.iter().any(|(id, _)| *id == world) {
                continue;
            }
            let cells = self.typed_world(&world)?;
            later.push((world, cells));
        }
        let body = |editor: &mut Editor| -> Result<bool, EditError> {
            let mut edit = edit.clone();
            if !definitions.is_empty() {
                let values = editor.add_block_definitions(&Value::array(definitions.iter().map(|(_, block)| block.clone()).collect()))?;
                let table: Vec<(u16, u16)> = definitions.iter().zip(values.elements().map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default()).map(|((given, _), value)| (*given, value.as_f64().unwrap_or(0.0) as u16)).filter(|(given, value)| given != value).collect();
                if !table.is_empty() {
                    edit = renumbered(&edit, &table)?;
                }
            }
            let (world, mut cells) = match &target.key {
                Some((_, world)) => (world.clone(), target.base.clone()),
                None => {
                    editor.content_key(std::slice::from_ref(&target.layer), target.tick, false)?;
                    let keys = editor.block_keys(&target.layer);
                    let made = key_at(&keys, target.tick).filter(|&at| num(&keys[at], "tick") == Some(target.tick)).and_then(|at| editor.key_world(&keys[at], &target.layer));
                    let world = made.ok_or_else(|| EditError::Unported("a block key that shows no world".into()))?;
                    // The new key's world shares every chunk with the world on show, whose cells the target holds.
                    let shares = target.shown.as_ref().and_then(|shown| editor.world_record(shown)).zip(editor.world_record(&world)).is_some_and(|(shown, made)| shown.get("cells").zip(made.get("cells")).is_some_and(|(a, b)| a.same_node(b)));
                    let cells = if shares { target.base.clone() } else { super::worlds::read_record(&editor.world_record(&world).unwrap_or(Value::Null))? };
                    (world, cells)
                }
            };
            let mut changes = Vec::with_capacity(later.len() + 1);
            let landed = cells.carry_edit(&edit).map_err(grid_error)?;
            changes.push((world.clone(), landed));
            // Every later key of the layer, each a world of its own.
            for (id, mut cells) in later {
                let carried = cells.carry_edit(&edit).map_err(grid_error)?;
                changes.push((id, carried));
            }
            editor.write_worlds(label, changes)
        };
        if definitions.is_empty() && target.key.is_some() {
            return body(self);
        }
        self.movieclip_batch(label, body)
    }
}

/// `edit` with the values `table` names given anew in the chunks it made (a block's value as the palette gave it, where a gesture
/// had to guess it).
fn renumbered(edit: &Edit, table: &[(u16, u16)]) -> Result<Edit, EditError> {
    let mut out = edit.clone();
    for change in &mut out.changes {
        if let Some(after) = &change.after {
            let numbers = after.cells().iter().map(|&value| table.iter().find(|(from, _)| *from == value).map_or(value, |(_, to)| *to) as f64);
            change.after = Some(Arc::new(styk_blocks::Chunk::from_stored(numbers, styk_blocks::MAX_VALUE, 0).map_err(grid_error)?));
        }
    }
    Ok(out)
}

/// What a refusal of the grid says to a person.
pub(crate) fn grid_error(error: styk_blocks::Error) -> EditError {
    use styk_blocks::Error;
    match error {
        Error::CellOutOfRange { .. } | Error::ChunkOutOfRange { .. } | Error::RectTooLarge { .. } => EditError::Invalid("errors.blocks.outsideTheWorld".into()),
        Error::TooManyChunks { .. } => EditError::Invalid("errors.blocks.tooManyBlocksInAKey".into()),
        Error::ValueOutOfRange { .. } => EditError::Invalid("errors.blocks.blockNotInPalette".into()),
        Error::FillTooLarge { cap } => crate::invalid_with("errors.blocks.theAreaToFillIsTooLarge", vec![("cells", Value::Num(cap as f64))]),
        Error::ReplaceEmpty => EditError::Invalid("errors.blocks.chooseABlockToReplace".into()),
        Error::CellSizeOutOfRange { .. } => EditError::Invalid("errors.layers.invalidBlockLayerMetadata".into()),
        Error::Stored { .. } => EditError::Invalid("errors.blocks.invalidBlockWorld".into()),
    }
}
