//! Block layers' structure commands (docs/engine/blocks.md "Commands", docs/BLOCKS.md "Block layers"): a block layer made with
//! its first key and an empty world (`createBlockLayer`), a key's settings (`setBlockLayer`), the palette's blocks and their
//! pictures (`addBlockDefinitions`, `replaceBlockPictures`), and a block layer deleted with its worlds (`deleteLayer`). A blank key
//! and a copy of a key are the timeline's own commands (`sheetInsertKey`, `sheetDuplicateFrameAfter`, `sheetMoveFrames` with
//! `copy`, the timeline's paste), which hold a block layer to one carrier a key and fork its world with
//! [`Editor::fork_content`](crate::content).
//!
//! A key of a block layer holds one object of a carrier figure: one picture segment, a transparent pixel, and `_styk.blocks`
//! naming the world it shows. The worlds are a table of records by key (`_styk.blockWorlds`), lazy in the interface's read view:
//! a patch names the worlds a call added or removed and never carries their cells.
//!
//! Editing the cells (docs/engine/blocks.md "Editing"): the paint and move gestures keep a draft in the session that the stage draws
//! (`gesture.rs`); every edit, a gesture's or a single call's (`commands.rs`: fill, clear, replace, bringing in a world), lands the
//! one way `landing.rs` gives (the key it lands on by Auto key, carried forward into the later keys), and is written into the
//! worlds' records sharing every chunk it did not change, as one entry that holds the records before and after (`worlds.rs`).

mod commands;
mod effects;
mod entity;
mod gesture;
mod landing;
mod layer;
mod palette;
mod queries;
mod worlds;

use std::sync::Arc;

use styk_doc::{Obj, Value};

use crate::history::Direction;
use crate::Editor;

pub use gesture::BlockOverlay;
pub(crate) use gesture::Gesture;
pub(crate) use palette::{apply_palette, palette_weight};
pub(crate) use worlds::{apply_worlds, worlds_weight, WorldRecords};

/// What a layer sheet entry changed of the worlds table: the worlds it added (a blank key's, a copied key's) and those it took away
/// (a deleted block layer's), each by id with its record. Undoing takes away what it added and puts back what it removed.
#[derive(Clone, Debug, Default)]
pub struct SheetBlocks {
    pub added: Vec<(String, Value)>,
    pub removed: Vec<(String, Value)>,
}

impl SheetBlocks {
    pub(crate) fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }

    /// The entry's record of them, or `None` when it changed no world.
    pub(crate) fn recorded(self) -> Option<Arc<SheetBlocks>> {
        (!self.is_empty()).then(|| Arc::new(self))
    }

    /// The worlds as the history weighs them: each world's record without its cells, and 8 KiB for each distinct chunk of the worlds
    /// it removed, which the entry holds once the document lets go of them. The worlds it added share their chunks with the worlds they
    /// were copied from (a blank key's holds none), so they add no cells.
    pub(crate) fn weight(&self) -> f64 {
        let mut chunks: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut bytes = 0.0;
        for (removed, (id, record)) in self.added.iter().map(|world| (false, world)).chain(self.removed.iter().map(|world| (true, world))) {
            let mut skeleton = record.as_obj().cloned().unwrap_or_default();
            let cells = skeleton.remove("cells");
            for chunk in cells.as_ref().and_then(Value::elements).map(|items| items.iter().collect::<Vec<_>>()).unwrap_or_default() {
                let address = match &chunk {
                    Value::Nums(numbers) => Arc::as_ptr(numbers) as usize,
                    Value::Arr(items) => Arc::as_ptr(items) as usize,
                    _ => continue,
                };
                if removed && chunks.insert(address) {
                    bytes += (styk_blocks::CHUNK_CELLS * 2) as f64;
                }
            }
            bytes += 2.0 * (id.len() + styk_doc::json::to_string(&Value::object(skeleton)).len()) as f64;
        }
        bytes
    }
}

impl Editor {
    /// The worlds table, made when there is none.
    fn worlds_mut(&mut self) -> Option<&mut Obj> {
        let report = self.report.make_obj()?;
        if !report.get("_styk").is_some_and(Value::is_object) {
            report.set("_styk", Value::object(Obj::new()));
        }
        let styk = report.get_mut("_styk").and_then(Value::make_obj)?;
        if !styk.get("blockWorlds").is_some_and(Value::is_object) {
            styk.set("blockWorlds", Value::object(Obj::new()));
        }
        styk.get_mut("blockWorlds").and_then(Value::make_obj)
    }

    /// Applies a layer sheet entry's worlds: after it, its added worlds are there and its removed ones are not; before it, the other
    /// way round. A table left empty goes, as the document had none before the first.
    pub(crate) fn apply_sheet_blocks(&mut self, blocks: &SheetBlocks, direction: Direction) {
        let (add, remove) = match direction {
            Direction::After => (&blocks.added, &blocks.removed),
            Direction::Before => (&blocks.removed, &blocks.added),
        };
        if let Some(table) = self.worlds_mut() {
            for (id, _) in remove {
                table.remove(id);
            }
            for (id, record) in add {
                table.set(id, record.clone());
            }
        }
        let empty = self.report.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj).is_some_and(|table| table.len() == 0);
        if empty && let Some(styk) = self.report.make_obj().and_then(|r| r.get_mut("_styk")).and_then(Value::make_obj) {
            styk.remove("blockWorlds");
        }
    }
}

/// A transparent pixel: the one picture of a carrier, as of a drawing cel without pixels.
pub(crate) const EMPTY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

/// The carrier of a block layer's key: the figure type `type_id`, one picture segment showing a transparent pixel, and
/// `_styk.blocks` naming the world `world`.
pub(crate) fn carrier(type_id: f64, world: &str) -> Value {
    let json = format!(
        r#"{{"figure_type_id":{type_id},"name":"Blocks","segment_count":1,
        "segments":[{{"segment_id":1,"parent_id":0,"length":1,"angle_rad":0,"thickness":0,"bend_rad":0,"primitive_code":2,"segment_type":"image","segment_kind":"image","extra_u16":0,"extra_u8_a":0,"extra_u8_b":0,"aux_code":0,"flags":2,"color_rgb":[0,0,0],"transparency":0,"visible":true,"z_order":0}}],
        "polyfills":[],
        "image_assets":[{{"asset_index":0,"width":1,"height":1,"display_width":1,"display_height":1,"data_url":"{EMPTY_PNG}"}}],
        "_styk":{{"blocks":{{"version":1,"world":"{world}"}}}}}}"#,
        type_id = styk_doc::json::to_string(&Value::Num(type_id)),
    );
    styk_doc::json::parse(json.as_bytes()).expect("the carrier is JSON")
}

/// An empty world of the layer `layer`.
pub(crate) fn empty_world(layer: &str) -> Value {
    let mut world = Obj::new();
    world.set("version", Value::Num(1.0));
    world.set("layer", Value::str(layer));
    world.set("at", Value::array(Vec::new()));
    world.set("cells", Value::array(Vec::new()));
    Value::object(world)
}
