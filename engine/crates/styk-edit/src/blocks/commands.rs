//! The edits of a block layer that are one call each (docs/engine/blocks.md, "Editing"): a flood fill (`fillBlocks`), clearing a
//! rectangle or a whole key (`clearBlocks`), one block replaced by another in a key or the whole layer (`replaceBlocks`), and a world
//! built elsewhere brought in at once (`importBlockWorld`). Each lands as the gestures do ([`Editor::land`]): one history entry,
//! by the layer's rules for keys, carried forward.

use styk_blocks::{ChunkChange, Edit, World};
use styk_doc::Value;

use super::gesture::{cell_rect, point};
use super::landing::grid_error;
use crate::{EditError, Editor};

fn invalid() -> EditError {
    EditError::Invalid("errors.blocks.invalidBlockEdit".into())
}

fn arg<'a>(args: &'a Value, key: &str) -> &'a Value {
    args.get(key).unwrap_or(&Value::Null)
}

impl Editor {
    /// `fillBlocks({layer, tick, x, y, block, mode})`: the cells joined by their sides to the cell at `x`, `y` (scene units of the layer's
    /// grid) that hold its value take `block` (`mode` `same`, the default); with `mode` `air` only empty cells are filled, so a fill
    /// started on a block changes nothing. An area larger than the grid's cap (`styk_blocks::FILL_CAP` cells) is refused whole, naming
    /// the cap. Whether anything changed.
    pub(crate) fn fill_blocks(&mut self, args: &Value) -> Result<bool, EditError> {
        let air = match args.get("mode").and_then(Value::as_str) {
            None | Some("same") => false,
            Some("air") => true,
            Some(_) => return Err(invalid()),
        };
        let (value, definition) = self.block_value(arg(args, "block"))?;
        let target = self.block_target(arg(args, "layer"), arg(args, "tick"), self.auto_key)?;
        let (x, y) = point(args).ok_or_else(invalid)?;
        let start = target.grid.cell_at(x, y).filter(|cell| cell.in_range()).ok_or_else(|| EditError::Invalid("errors.blocks.outsideTheWorld".into()))?;
        if air && target.base.get(start) != 0 {
            return Ok(false);
        }
        let mut world = target.base.clone();
        let edit = world.flood_fill(start, value, styk_blocks::FILL_CAP).map_err(grid_error)?;
        let auto_key = self.auto_key;
        self.land(if value == 0 { "Clear blocks" } else { "Fill blocks" }, &target, auto_key, &edit, &definition.into_iter().collect::<Vec<_>>())
    }

    /// `clearBlocks({layer, tick, cells | corners | all})`: every cell of a rectangle (`cells: {x0, y0, x1, y1}`, or `corners`, two points
    /// of the layer), or of the whole key (`all: true`), emptied. Whether anything changed.
    pub(crate) fn clear_blocks(&mut self, args: &Value) -> Result<bool, EditError> {
        let target = self.block_target(arg(args, "layer"), arg(args, "tick"), self.auto_key)?;
        let edit = if arg(args, "all").truthy() {
            Edit { changes: target.base.chunks().map(|(key, chunk)| ChunkChange { key, before: Some(chunk.clone()), after: None }).collect() }
        } else {
            let rect = cell_rect(args, &target.grid)?;
            target.base.clone().clear_rect(rect).map_err(grid_error)?
        };
        let auto_key = self.auto_key;
        self.land("Clear blocks", &target, auto_key, &edit, &[])
    }

    /// `replaceBlocks({layer, tick, from, to, scope})`: every cell holding block `from` (a palette value or a block's record) takes `to`
    /// (one, or `null` and 0 to remove it; a block the palette lacks is added), in the key at `tick` (`scope` `key`, the default, by the
    /// layer's rules for keys) or in every key of the layer (`scope` `layer`, nothing carried: every key is edited). Whether anything changed.
    pub(crate) fn replace_blocks(&mut self, args: &Value) -> Result<bool, EditError> {
        // The block replaced is one the palette has, by value or by id.
        let from = match arg(args, "from") {
            block @ Value::Obj(_) => {
                let id = block.get("id").and_then(Value::as_str).ok_or_else(|| EditError::Invalid("errors.blocks.invalidBlock".into()))?;
                let palette = self.report.path(&["_styk", "blockPalette"]).and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default();
                let at = palette.iter().position(|entry| entry.get("id").and_then(Value::as_str) == Some(id)).ok_or_else(|| EditError::Invalid("errors.blocks.blockNotInPalette".into()))?;
                (at + 1) as u16
            }
            block => self.block_value(block)?.0,
        };
        if from == 0 {
            return Err(EditError::Invalid("errors.blocks.chooseABlockToReplace".into()));
        }
        let (to, definition) = self.block_value(arg(args, "to"))?;
        let definitions: Vec<(u16, Value)> = definition.into_iter().collect();
        match args.get("scope").and_then(Value::as_str) {
            None | Some("key") => {
                let target = self.block_target(arg(args, "layer"), arg(args, "tick"), self.auto_key)?;
                let edit = target.base.clone().replace_value(from, to).map_err(grid_error)?;
                let auto_key = self.auto_key;
                self.land("Replace blocks", &target, auto_key, &edit, &definitions)
            }
            Some("layer") => {
                let (layer, _) = self.editable_block_layer(arg(args, "layer"))?;
                let mut worlds: Vec<(String, World)> = Vec::new();
                for key in self.block_keys(&layer) {
                    let Some(world) = self.key_world(&key, &layer).filter(|world| !worlds.iter().any(|(id, _)| id == world)) else { continue };
                    let cells = self.typed_world(&world)?;
                    worlds.push((world, cells));
                }
                // A chunk keys share is replaced once: every world that held it takes the same chunk, so they go on sharing it.
                let replaced = |worlds: &[(String, World)], to: u16| -> Result<Vec<(String, Edit)>, EditError> {
                    let mut done: std::collections::HashMap<usize, Option<std::sync::Arc<styk_blocks::Chunk>>> = std::collections::HashMap::new();
                    let mut out = Vec::with_capacity(worlds.len());
                    for (id, cells) in worlds {
                        let mut edit = cells.clone().replace_value(from, to).map_err(grid_error)?;
                        for change in &mut edit.changes {
                            let Some(before) = &change.before else { continue };
                            change.after = done.entry(std::sync::Arc::as_ptr(before) as usize).or_insert_with(|| change.after.clone()).clone();
                        }
                        out.push((id.clone(), edit));
                    }
                    Ok(out)
                };
                let changes = replaced(&worlds, to)?;
                if changes.iter().all(|(_, edit)| edit.is_empty()) {
                    return Ok(false);
                }
                let label = "Replace blocks in the layer";
                if definitions.is_empty() {
                    return self.write_worlds(label, changes);
                }
                // The block `to` names is added first; a value the palette gives it other than the one guessed is written as given.
                self.movieclip_batch(label, |editor| {
                    let values = editor.add_block_definitions(&Value::array(definitions.iter().map(|(_, block)| block.clone()).collect()))?;
                    let actual = values.item(0).and_then(|value| value.as_f64()).unwrap_or(to as f64) as u16;
                    let changes = if actual == to { changes } else { replaced(&worlds, actual)? };
                    editor.write_worlds(label, changes)
                })
            }
            Some(_) => Err(invalid()),
        }
    }

    /// `importBlockWorld({layer, tick, world, blocks, replace})`: a world built elsewhere (a worker reading a build with the grid's
    /// builder) brought into the key at `tick` by the layer's rules for keys, as one entry. `world` is the stored form (`{at, cells}`),
    /// or, through `Session::call_with_world`, the packed form the call carries beside its arguments (`world` then `null`). `blocks` (when
    /// given) are the build's own palette, cell value `v` meaning `blocks[v - 1]`: the blocks the document lacks are added and the cells
    /// renumbered; without it the cells are the document's own palette values. The build's blocks land over the key (its empty cells
    /// leave what is under them), or with `replace` the key holds the build alone. Whether anything changed.
    pub(crate) fn import_block_world(&mut self, args: &Value) -> Result<bool, EditError> {
        let build = match self.incoming_world.take() {
            Some(world) => world,
            None => {
                let world = arg(args, "world");
                let at = match world.get("at") {
                    Some(at) => at.numbers().ok_or_else(|| EditError::Invalid("errors.blocks.invalidBlockWorld".into()))?,
                    None => Vec::new(),
                };
                let cells: Vec<Vec<f64>> = world.get("cells").and_then(Value::elements).map(|items| items.iter().map(|chunk| chunk.numbers()).collect::<Option<_>>()).unwrap_or(Some(Vec::new())).ok_or_else(|| EditError::Invalid("errors.blocks.invalidBlockWorld".into()))?;
                World::from_stored(at, cells, styk_blocks::MAX_VALUE).map_err(|error| match error {
                    styk_blocks::Error::TooManyChunks { .. } => EditError::Invalid("errors.blocks.tooManyBlocksInAKey".into()),
                    _ => EditError::Invalid("errors.blocks.invalidBlockWorld".into()),
                })?
            }
        };
        let target = self.block_target(arg(args, "layer"), arg(args, "tick"), self.auto_key)?;
        // The build's palette: each block's value in the document, the ones it lacks given the places the commit will give them.
        let mut definitions: Vec<(u16, Value)> = Vec::new();
        let build = match args.get("blocks").filter(|blocks| !blocks.is_null()) {
            Some(blocks) => {
                let list: Vec<Value> = blocks.elements().map(|items| items.iter().collect()).ok_or_else(|| EditError::Invalid("errors.blocks.invalidBlock".into()))?;
                let palette = self.report.path(&["_styk", "blockPalette"]).and_then(Value::array_len).unwrap_or(0);
                let mut table = Vec::with_capacity(list.len());
                for block in &list {
                    let (value, added) = match self.block_value(block)? {
                        (_, Some((_, record))) => {
                            let id = record.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            match definitions.iter().find(|(_, held)| held.get("id").and_then(Value::as_str) == Some(id.as_str())) {
                                Some((value, _)) => (*value, None),
                                None => {
                                    let value = palette + definitions.len() + 1;
                                    if value > crate::load::MAX_BLOCK_PALETTE {
                                        return Err(EditError::Invalid("errors.blocks.thePaletteIsFull".into()));
                                    }
                                    (value as u16, Some(record))
                                }
                            }
                        }
                        (value, None) => (value, None),
                    };
                    if let Some(record) = added {
                        definitions.push((value, record));
                    }
                    table.push(value);
                }
                build.map_values(&table).map_err(|_| EditError::Invalid("errors.blocks.aCellHoldsABlockThePaletteLacks".into()))?
            }
            None => {
                let palette = self.report.path(&["_styk", "blockPalette"]).and_then(Value::array_len).unwrap_or(0);
                if build.chunks().any(|(_, chunk)| chunk.cells().iter().any(|&value| value as usize > palette)) {
                    return Err(EditError::Invalid("errors.blocks.aCellHoldsABlockThePaletteLacks".into()));
                }
                build
            }
        };
        let mut world = target.base.clone();
        let edit = if arg(args, "replace").truthy() {
            let edit = Edit { changes: styk_blocks::chunk_diff(&world, &build).map(|diff| ChunkChange { key: diff.key, before: diff.a.cloned(), after: diff.b.cloned() }).collect() };
            world.apply(&edit);
            edit
        } else {
            world.paste(&build).map_err(grid_error)?
        };
        let auto_key = self.auto_key;
        self.land("Bring in blocks", &target, auto_key, &edit, &definitions)
    }
}
