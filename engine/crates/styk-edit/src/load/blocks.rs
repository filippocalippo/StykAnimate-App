//! Block layers in the editor's load (docs/BLOCKS.md "Block layers", docs/engine/blocks.md "The document's side"): the layer's
//! `blocks` record, the document's palette (`_styk.blockPalette`), its world states (`_styk.blockWorlds`) and the carrier
//! figures the keys of a block layer hold. What breaks a limit or names what is not there is refused with a message key;
//! fields this build does not know are kept as they are. A figure assigned to a block layer is mended with the drawing
//! layers' repair (`drawings::repair_assignments`).

use std::collections::HashSet;

use styk_doc::Value;

use super::js::*;
use crate::EditError;

/// Blocks a palette holds: a cell holds an index plus one, at most `styk_blocks::MAX_VALUE`.
pub(crate) const MAX_PALETTE: usize = styk_blocks::MAX_VALUE as usize;
/// Distinct stored chunks a document holds, counted across its worlds (a chunk several worlds share counts once).
pub(crate) const MAX_DOCUMENT_CHUNKS: usize = 4096;
/// A layer's origin, in whole scene units: with a cell corner within 2²³ of it, every corner is within 2²⁴, exact in `f32`.
pub(crate) const MAX_ORIGIN: f64 = 8_388_608.0;
/// Characters of a block's picture (a data URL): an animated picture of 64 frames of 64 × 64 pixels is far below.
const MAX_PICTURE_CHARACTERS: usize = 8 * 1024 * 1024;
/// Frames of a block's picture, entries of its order, ticks of its frame time.
const MAX_FRAMES: f64 = 4096.0;
const MAX_FRAMETIME: f64 = 65_535.0;
const PNG_PREFIX: &str = "data:image/png;base64,";

/// A world's identity: the key it is stored under and the name its carrier gives.
pub(crate) fn world_id(id: &str) -> bool {
    (1..=100).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `#rrggbb`.
fn hex(value: V) -> bool {
    text(value).is_some_and(|t| t.len() == 7 && t.starts_with('#') && t[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A layer's `blocks` record: `{version: 1, cell, origin: {x, y}, shade: {darken, tint}}`; never beside `drawing`.
pub(super) fn layer_record(layer: V) -> Result<(), EditError> {
    let blocks = get(layer, "blocks");
    if missing(blocks) {
        return Ok(());
    }
    let origin = get(blocks, "origin");
    let shade = get(blocks, "shade");
    let tint = get(shade, "tint");
    let valid = is_record(blocks)
        && num(get(blocks, "version")) == Some(1.0)
        && integer_in(get(blocks, "cell"), styk_blocks::MIN_CELL_SIZE as f64, styk_blocks::MAX_CELL_SIZE as f64)
        && is_record(origin)
        && integer_in(get(origin, "x"), -MAX_ORIGIN, MAX_ORIGIN)
        && integer_in(get(origin, "y"), -MAX_ORIGIN, MAX_ORIGIN)
        && is_record(shade)
        && finite_in(get(shade, "darken"), 0.0, 1.0)
        && (is_null(tint) || hex(tint))
        && missing(get(layer, "drawing"));
    if !valid {
        return fail("errors.layers.invalidBlockLayerMetadata");
    }
    Ok(())
}

/// The ids of the block layers of the document.
pub(super) fn block_layers(report: &Value) -> HashSet<String> {
    entries(path(Some(report), &["_styk", "layers", "byId"])).into_iter().filter(|(_, layer)| !missing(get(Some(layer), "blocks"))).map(|(id, _)| id.to_string()).collect()
}

/// Whether a figure is the carrier of a block layer's key (`_styk.blocks`).
pub(crate) fn is_carrier(figure: &Value) -> bool {
    truthy(path(Some(figure), &["_styk", "blocks"]))
}

/// One block of the palette: `{id, name, data_url, frames, frametime, order?, tint?, mean, source?}`, the picture a PNG data URL.
pub(crate) fn valid_palette_entry(entry: &Value) -> bool {
    let e = Some(entry);
    let frames = get(e, "frames");
    let order = get(e, "order");
    let order_ok = missing(order)
        || (is_array(order) && len(order) <= MAX_FRAMES as usize && items(order).iter().all(|f| integer_in(Some(f), 0.0, num(frames).unwrap_or(0.0) - 1.0)));
    let picture = match get(e, "data_url") {
        Some(Value::Str(s)) => s.starts_with(PNG_PREFIX) && s.len() <= MAX_PICTURE_CHARACTERS,
        Some(Value::Blob(blob)) => &*blob.prefix == PNG_PREFIX && blob.text_len() <= MAX_PICTURE_CHARACTERS,
        _ => false,
    };
    let mean = get(e, "mean");
    let tint = get(e, "tint");
    let source = get(e, "source");
    is_record(e)
        && text(get(e, "id")).is_some_and(|id| (1..=200).contains(&id.len()))
        && name(get(e, "name"), 160)
        && picture
        && integer_in(frames, 1.0, MAX_FRAMES)
        && integer_in(get(e, "frametime"), 1.0, MAX_FRAMETIME)
        && order_ok
        && (missing(tint) || is_null(tint) || hex(tint))
        && is_array(mean)
        && len(mean) == 4
        && items(mean).iter().all(|c| integer_in(Some(c), 0.0, 255.0))
        && (missing(source) || is_record(source))
}

/// The palette: at most 4,095 blocks, each with an id of its own. Says how many blocks it holds.
fn palette(report: &Value) -> Result<usize, EditError> {
    let palette = path(Some(report), &["_styk", "blockPalette"]);
    if missing(palette) {
        return Ok(0);
    }
    if !is_array(palette) || len(palette) > MAX_PALETTE {
        return fail("errors.blocks.invalidBlockPalette");
    }
    let mut ids: HashSet<String> = HashSet::new();
    for entry in items(palette) {
        if !valid_palette_entry(&entry) {
            return fail("errors.blocks.invalidBlockPalette");
        }
        if !ids.insert(text(get(Some(&entry), "id")).unwrap_or("").to_string()) {
            return fail("errors.blocks.blockIdsMustBeUnique");
        }
    }
    Ok(len(palette))
}

/// The worlds: each `{version: 1, layer, at, cells}` of a block layer, within the grid's limits, holding no block the palette
/// lacks, and at most 4,096 distinct chunks in the document. A chunk several worlds share is read once.
fn worlds(report: &Value, blocks: &HashSet<String>, palette: usize) -> Result<HashSet<String>, EditError> {
    let table = path(Some(report), &["_styk", "blockWorlds"]);
    let mut ids = HashSet::new();
    if missing(table) {
        return Ok(ids);
    }
    if !is_record(table) {
        return fail("errors.blocks.invalidBlockWorld");
    }
    let mut read: HashSet<usize> = HashSet::new();
    let max_value = palette.min(MAX_PALETTE) as u16;
    for (id, world) in entries(table) {
        let w = Some(world);
        if !world_id(&id) || !is_record(w) || num(get(w, "version")) != Some(1.0) {
            return fail("errors.blocks.invalidBlockWorld");
        }
        if !text(get(w, "layer")).is_some_and(|layer| blocks.contains(layer)) {
            return fail("errors.blocks.aBlockWorldNamesALayerThatIsNotABlockLayer");
        }
        let at = get(w, "at").and_then(Value::numbers).filter(|_| is_array(get(w, "at")));
        let cells = get(w, "cells");
        let (Some(at), true) = (at, is_array(cells)) else { return fail("errors.blocks.invalidBlockWorld") };
        let keys = styk_blocks::stored_keys(at).map_err(world_error)?;
        let cells = items(cells);
        if cells.len() != keys.len() {
            return fail("errors.blocks.invalidBlockWorld");
        }
        for (index, chunk) in cells.iter().enumerate() {
            let address = match chunk {
                Value::Nums(numbers) => std::sync::Arc::as_ptr(numbers) as usize,
                Value::Arr(items) => std::sync::Arc::as_ptr(items) as usize,
                _ => return fail("errors.blocks.invalidBlockWorld"),
            };
            if !read.insert(address) {
                continue;
            }
            if read.len() > MAX_DOCUMENT_CHUNKS {
                return fail("errors.blocks.tooManyBlockChunks");
            }
            let numbers = chunk.numbers().ok_or_else(|| refuse("errors.blocks.invalidBlockWorld"))?;
            styk_blocks::Chunk::from_stored(numbers, max_value, index).map_err(world_error)?;
        }
        ids.insert(id.to_string());
    }
    Ok(ids)
}

fn world_error(error: styk_blocks::Error) -> EditError {
    match error {
        styk_blocks::Error::ValueOutOfRange { .. } => refuse("errors.blocks.aCellHoldsABlockThePaletteLacks"),
        _ => refuse("errors.blocks.invalidBlockWorld"),
    }
}

/// `_styk.blocks` of a carrier: `{version: 1, world}`, never beside a drawing, on a figure that is one picture.
fn carrier(figure: &Value) -> Result<(), EditError> {
    let b = path(Some(figure), &["_styk", "blocks"]);
    if missing(b) {
        return Ok(());
    }
    let valid = is_record(b)
        && num(get(b, "version")) == Some(1.0)
        && text(get(b, "world")).is_some_and(world_id)
        && missing(path(Some(figure), &["_styk", "drawing"]))
        && super::drawings::keeps_its_image(figure);
    if !valid {
        return fail("errors.blocks.invalidBlockCarrier");
    }
    Ok(())
}

/// Every block record of a document: the palette, the worlds, the carriers, and the keys of the block layers, each of which shows
/// at most one figure of its layer: a carrier whose world exists and belongs to that layer.
pub(super) fn validate(report: &Value) -> Result<(), EditError> {
    let figures = report.get("figure_types");
    let definitions = if is_given(figures) { items(figures) } else { Vec::new() };
    for figure in &definitions {
        carrier(figure)?;
    }
    let blocks = block_layers(report);
    let palette = palette(report)?;
    let worlds = worlds(report, &blocks, palette)?;
    if blocks.is_empty() {
        return Ok(());
    }
    // The world each carrier names, by its figure type.
    let carriers: std::collections::HashMap<u64, String> = definitions
        .iter()
        .filter_map(|f| Some((id_key(num(f.get("figure_type_id"))?), text(path(Some(f), &["_styk", "blocks", "world"]))?.to_string())))
        .collect();
    let world_of = |type_id: Option<&Value>| num(type_id).and_then(|id| carriers.get(&id_key(id)));
    let assignments = path(Some(report), &["_styk", "layers", "assignments"]);
    let sheet = path(Some(report), &["_styk", "layerSheet"]);
    let table = path(Some(report), &["_styk", "blockWorlds"]);
    for id in &blocks {
        for key in items(path(sheet, &["tracks", id.as_str(), "keys"])) {
            let Some(frame_id) = path(Some(&key), &["value", "frameId"]).filter(|f| truthy(Some(*f))) else { continue };
            let Some(frame) = super::drawings::keyed_frame(report, frame_id) else { continue };
            let mine: Vec<Value> = items(frame.get("objects"))
                .into_iter()
                .filter(|o| o.get("unique_id").and_then(super::drawings::property_name).is_some_and(|uid| get(assignments, &uid).and_then(Value::as_str) == Some(id.as_str())))
                .collect();
            if mine.len() > 1 {
                return fail("errors.blocks.blockLayersHoldOneWorldPerKey");
            }
            let Some(object) = mine.first() else { continue };
            let Some(world) = world_of(object.get("figure_type_id")) else { return fail("errors.blocks.blockLayersHoldOneWorldPerKey") };
            if !worlds.contains(world) {
                return fail("errors.blocks.aBlockKeyNamesAMissingWorld");
            }
            if text(path(table, &[world.as_str(), "layer"])) != Some(id.as_str()) {
                return fail("errors.blocks.blockLayersHoldOneWorldPerKey");
            }
        }
    }
    Ok(())
}
