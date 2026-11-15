//! Block layers in the draw list (docs/engine/blocks.md "Drawn", docs/engine/rendering.md "Blocks").
//!
//! A key of a block layer shows one carrier object, whose one item is a transparent pixel. The encoder draws, in that item's
//! place, one `K_BLOCKS` record for each chunk of the world the carrier names: the world's corner and edges of one chunk
//! placed through the carrier's item (so a movieclip around the layer turns, scales and mirrors it, and drags and parallax
//! move it with the object, [`super::Out::translate`]), the layer's shade as the record's colour, and the chunk's place.
//!
//! The records of an encoded object name what they draw by **references** local to the object ([`Out::block_refs`]): a chunk
//! the typed view holds (handed over as it is, never copied: `styk_blocks::Chunk` is an owner of `[u16]`) and the palette
//! rows of the document the world belongs to. Putting the list together maps them ([`Refs`]): each chunk is one entry of
//! `DrawList::blocks` however many records draw it (onion skins of keys that share it, the camera image), and each
//! document's palette rows are written once a list. An object holding references is encoded again every frame (its world, a
//! draft in its place and the palette's animation frames change without its build changing), which costs a record a chunk.
//!
//! The palette's rows are a function of the document, the pictures' places and the time: an animated block advances by its
//! rows alone, at the frame's tick ([`super::Overrides::tick`]). Onion skins draw their worlds with the frame's rows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use styk_blocks::World;
use styk_draw::{BlockCells, BlockRow, Blocks, BLOCK_CHUNK, BLOCK_LIST_CHUNKS, BLOCK_MEAN_BELOW, F_FACE, F_TINT, K_BLOCKS, K_IMAGE};

use super::{rgba8, DrawList, Out, Prim};
use crate::assets::Assets;
use crate::blocks::{BlockDef, BlockLayer, Placement};
use crate::doc::{Document, Figure};
use crate::geometry::Item;

/// A document's palette as rows of `DrawList::paints` ([`BlockRow`], three a block) at one time, shared by every object
/// that draws one of its worlds in a list.
pub(super) type PaletteRows = Arc<[[f32; 4]]>;

/// What an encoded object's `K_BLOCKS` records name, local to the object: `b.z` of a record is the index of its chunk here,
/// `paint` the index of its palette.
#[derive(Clone)]
pub(super) enum BlockRef {
    Chunk(BlockCells),
    Palette(PaletteRows),
}

/// What the encoder reads of a frame's block layers: the document (and the movieclip documents inside it) with their worlds,
/// layers and palettes, the worlds the session draws in place of stored ones, and the time the palette's animation is at.
pub(super) struct Source<'a> {
    doc: Option<&'a Document>,
    assets: &'a Assets,
    overrides: &'a [(&'a str, &'a World)],
    seconds: f64,
    /// The frame's tick, and whether its effects are drawn: the Break and Place effects of block layers are drawn in their
    /// carriers' places ([`crate::vfx::blocks`]) unless the stage draws without effects.
    tick: f64,
    effects: bool,
    /// The root document's rows, made the first time a world of it is drawn.
    rows: OnceLock<PaletteRows>,
    /// The rows of movieclip documents whose worlds are drawn, by the document's address.
    clip_rows: Mutex<Vec<(usize, PaletteRows)>>,
}

impl<'a> Source<'a> {
    /// The block layers of `doc` at `tick`, with `overrides` drawn in place of stored worlds.
    /// The block layers of `doc` at `tick`, with `overrides` drawn in place of stored worlds; `effects` draws their effects.
    pub(super) fn new(doc: &'a Document, assets: &'a Assets, overrides: &'a [(&'a str, &'a World)], tick: f64, effects: bool) -> Source<'a> {
        let fps = if doc.fps.is_finite() && doc.fps > 0.0 { doc.fps } else { 24.0 };
        let effects = effects && crate::vfx::blocks::document_has(doc);
        Source { doc: Some(doc), assets, overrides, seconds: tick / fps, tick, effects, rows: OnceLock::new(), clip_rows: Mutex::new(Vec::new()) }
    }

    /// No document: carriers draw as the pictures they hold (a scene encoded without its document, as a test may).
    #[cfg(test)]
    pub(super) fn none(assets: &'a Assets) -> Source<'a> {
        Source { doc: None, assets, overrides: &[], seconds: 0.0, tick: 0.0, effects: false, rows: OnceLock::new(), clip_rows: Mutex::new(Vec::new()) }
    }

    /// The palette rows of `doc` at this source's time.
    fn rows_of(&self, doc: &Document) -> PaletteRows {
        if self.doc.is_some_and(|root| std::ptr::eq(root, doc)) {
            return self.rows.get_or_init(|| palette_rows(&doc.block_palette, self.assets, self.seconds)).clone();
        }
        let mut held = self.clip_rows.lock().unwrap_or_else(|error| error.into_inner());
        let key = doc as *const Document as usize;
        if let Some((_, rows)) = held.iter().find(|(at, _)| *at == key) {
            return rows.clone();
        }
        let rows = palette_rows(&doc.block_palette, self.assets, self.seconds);
        held.push((key, rows.clone()));
        rows
    }

    /// The world a carrier item shows and the document that holds it: a carrier outside movieclips is the root document's,
    /// one inside is the movieclip document's that holds its figure. With `drafts` (the frame being edited, not an onion skin),
    /// the session's world of the same id is drawn in place of the stored one (root document only: a gesture edits the document
    /// on show).
    fn world(&self, figure: &Arc<Figure>, it: &Item, drafts: bool) -> Option<(&'a Document, &'a World, &'a BlockLayer)> {
        let root = self.doc?;
        let (doc, stored, layer) = crate::blocks::carrier_world(root, figure, it)?;
        let id = figure.block_world.as_deref()?;
        let draft = (drafts && std::ptr::eq(doc, root)).then(|| self.overrides.iter().find(|(world, _)| *world == id).map(|(_, world)| *world)).flatten();
        Some((doc, draft.unwrap_or(&stored.world), layer))
    }
}

/// The rows of a palette at `seconds` ([`BlockRow`]): where each block's picture and current frame are in the atlas, its
/// mean colour premultiplied, its tint. A block whose picture has no place in the atlas names a page that does not exist,
/// and draws its mean colour.
pub(super) fn palette_rows(palette: &[BlockDef], assets: &Assets, seconds: f64) -> PaletteRows {
    let mut rows = Vec::with_capacity(palette.len() * styk_draw::BLOCK_ROWS as usize);
    for def in palette {
        let place = def.image.and_then(|image| assets.image(image));
        let (page, x, y, side, frame) = match place {
            Some(e) => {
                let side = e.w.max(1);
                let last = e.h.saturating_sub(side);
                (e.layer, e.x, e.y, side, (def.frame_at(seconds) * side).min(last))
            }
            None => (u32::MAX, 0, 0, 1, 0),
        };
        let [r, g, b, a] = def.mean.map(|c| c as f32 / 255.0);
        let tint = def.tint.map_or([1.0; 3], |t| t.map(|c| c as f32 / 255.0));
        rows.extend(BlockRow { page, x, y, side, mean: [r * a, g * a, b * a, a], tint, frame }.rows());
    }
    rows.into()
}

/// A layer's darken and tint as the colour its records multiply by.
fn shade(layer: &BlockLayer) -> [u8; 3] {
    let keep = (1.0 - layer.darken).clamp(0.0, 1.0);
    layer.tint.unwrap_or([255; 3]).map(|c| (c as f64 * keep).round() as u8)
}

/// Where the figures of the frame have their origins, by unique id, as the frame is drawn (drags and parallax included): what a
/// drop flies to.
pub(super) type Origins<'a> = &'a dyn Fn(u32) -> Option<[f64; 2]>;

/// Draws the world the carrier `it` shows into `out`, in its place, then what the layer's effects draw there (not for an onion
/// skin, `tint`); `false` when there is nothing to draw it from (no document, a world or layer that is not there), and the
/// carrier's own picture is drawn instead. `offset` is how far the frame moves the carrier's object (a drag, the layer's
/// parallax), which `origins` include.
#[allow(clippy::too_many_arguments)]
pub(super) fn carrier(source: &Source<'_>, out: &mut Out, figure: &Arc<Figure>, it: &Item, tint: Option<[u8; 3]>, drafts: bool, origins: Origins<'_>, offset: [f64; 2]) -> bool {
    let Some((doc, world, layer)) = source.world(figure, it, drafts) else { return false };
    let count = doc.block_palette.len() as u32;
    if count == 0 {
        return true;
    }
    // The world's corner and its edges of one chunk, through the carrier's placement: outside movieclips the grid's own numbers.
    let Some(placed) = Placement::of(figure, it) else { return true };
    chunks(source, out, doc, world, layer, &placed, it, tint, count);
    if tint.is_none() && source.effects && source.doc.is_some_and(|root| std::ptr::eq(root, doc))
        && let Some((_, stored, _)) = crate::blocks::carrier_world(doc, figure, it)
    {
        effects(source, out, doc, &stored.layer, layer, &placed, it, origins, offset);
    }
    true
}

/// The `K_BLOCKS` records of a carrier's world.
#[allow(clippy::too_many_arguments)]
fn chunks(source: &Source<'_>, out: &mut Out, doc: &Document, world: &World, layer: &BlockLayer, placed: &Placement, it: &Item, tint: Option<[u8; 3]>, count: u32) {
    if world.is_empty() {
        return;
    }
    let o = placed.point([layer.origin[0] as f64, layer.origin[1] as f64]);
    let edge = (BLOCK_CHUNK as i32 * layer.cell) as f64;
    let fields = Blocks {
        o: [o[0] as f32, o[1] as f32],
        u: [(edge * placed.x[0]) as f32, (edge * placed.x[1]) as f32],
        v: [(edge * placed.y[0]) as f32, (edge * placed.y[1]) as f32],
        at: [0.0; 2],
        chunk: 0,
        palette: out.block_refs.len() as u32,
        count,
        mean_below: BLOCK_MEAN_BELOW,
    };
    if !fields.o.iter().chain(&fields.u).chain(&fields.v).all(|c| c.is_finite()) {
        return;
    }
    out.block_refs.push(BlockRef::Palette(source.rows_of(doc)));
    let (color, flags) = match tint {
        Some(onion) => (rgba8(onion, it.alpha), F_TINT),
        None => (rgba8(shade(layer), it.alpha), 0),
    };
    out.prims.reserve(world.chunk_count());
    for (key, chunk) in world.chunks() {
        let record = Blocks { at: [key.cx as f32, key.cy as f32], chunk: out.block_refs.len() as u32, ..fields };
        out.block_refs.push(BlockRef::Chunk(BlockCells::from(chunk.clone())));
        let c = record.corners();
        let xs = c.map(|c| c[0] as f64);
        let ys = c.map(|c| c[1] as f64);
        let fold = |v: [f64; 4], f: fn(f64, f64) -> f64| v.into_iter().reduce(f).unwrap_or(0.0);
        out.push(record.record(0, color, flags), [fold(xs, f64::min), fold(ys, f64::min), fold(xs, f64::max), fold(ys, f64::max)]);
    }
}

/// What the Break and Place effects of the carrier's layer draw at the frame's tick ([`crate::vfx::blocks`]): each sprite one
/// `K_IMAGE | F_FACE` record of its palette picture through the carrier's placement, its colour the layer's shade times the
/// block's tint at the sprite's opacity (a face's colour multiplies its picture), never smoothed. A picture with no place in
/// the atlas draws nothing.
#[allow(clippy::too_many_arguments)]
fn effects(source: &Source<'_>, out: &mut Out, doc: &Document, layer_id: &str, layer: &BlockLayer, placed: &Placement, it: &Item, origins: Origins<'_>, offset: [f64; 2]) {
    // A figure's origin in the layer's own space: the carrier's object is moved by `offset` after it is encoded.
    let local = |uid: u32| origins(uid).and_then(|p| placed.inverse([p[0] - offset[0], p[1] - offset[1]]));
    let mut sprites = Vec::new();
    crate::vfx::blocks::draw(doc, layer_id, source.tick, &local, &mut sprites);
    if sprites.is_empty() {
        return;
    }
    let shade = shade(layer);
    let linear = |d: [f64; 2]| [d[0] * placed.x[0] + d[1] * placed.y[0], d[0] * placed.x[1] + d[1] * placed.y[1]];
    out.prims.reserve(sprites.len());
    out.paints.reserve(sprites.len());
    for sprite in &sprites {
        let (index, tinted) = match sprite.picture {
            crate::vfx::blocks::Picture::Block(index) => (index, true),
            crate::vfx::blocks::Picture::Cracks { entry, .. } => (entry, false),
        };
        let Some(def) = doc.block_palette.get(index as usize) else { continue };
        let Some(e) = def.image.and_then(|image| source.assets.image(image)) else { continue };
        let side = e.w.max(1) as f64;
        let bottom = e.h as f64;
        let r = sprite.rect;
        let row = [(r[0] * side) as f32, (r[1] * side).min(bottom) as f32, (r[2] * side) as f32, (r[3] * side).min(bottom) as f32];
        let tint = if tinted { def.tint.unwrap_or([255; 3]) } else { [255; 3] };
        let rgb = [0, 1, 2].map(|c| ((shade[c] as u32 * tint[c] as u32 + 127) / 255) as u8);
        let (o, u, v) = (placed.point(sprite.o), linear(sprite.u), linear(sprite.v));
        let xs = [o[0], o[0] + u[0], o[0] + v[0], o[0] + u[0] + v[0]];
        let ys = [o[1], o[1] + u[1], o[1] + v[1], o[1] + u[1] + v[1]];
        if !xs.iter().chain(&ys).all(|c| c.is_finite()) {
            continue;
        }
        let bounds = [xs.iter().copied().fold(f64::INFINITY, f64::min), ys.iter().copied().fold(f64::INFINITY, f64::min), xs.iter().copied().fold(f64::NEG_INFINITY, f64::max), ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)];
        let paint = out.paints.len() as u32;
        out.paints.push(row);
        let prim = Prim { kind: K_IMAGE | F_FACE, group: 0, color: rgba8(rgb, it.alpha * sprite.alpha), paint, a: [o[0] as f32, o[1] as f32, u[0] as f32, u[1] as f32], b: [v[0] as f32, v[1] as f32, e.layer as f32, 0.0], c: e.uv() };
        out.push(prim, bounds);
    }
}

/// Where an object's references land in the list being put together: the list's chunks and palette rows, each once, and for
/// every placement of an object its references' list indices ([`Refs::table`]).
#[derive(Default)]
pub(super) struct Refs {
    /// The list's chunks (`DrawList::blocks`) and the index of each by its allocation.
    pub(super) chunks: Vec<BlockCells>,
    chunk_at: HashMap<usize, u32>,
    /// Where each palette's rows start in the list's paints, by the rows' allocation.
    palette_at: HashMap<usize, u32>,
    /// By placement, from the base [`Refs::table`] returned: each reference's list index (a chunk's index, a palette's first
    /// row).
    pub(super) map: Vec<u32>,
}

impl Refs {
    /// Adds the references of an object placed in the list, writing palette rows not yet there to `paints`; returns where its
    /// map starts. An object without references maps at 0, so that its placement does not depend on the objects before it.
    pub(super) fn table(&mut self, refs: &[BlockRef], paints: &mut Vec<[f32; 4]>) -> u32 {
        if refs.is_empty() {
            return 0;
        }
        let base = self.map.len() as u32;
        for r in refs {
            let at = match r {
                BlockRef::Chunk(cells) => match self.chunk_at.get(&cells.key()) {
                    Some(&at) => at,
                    // A list names at most as many chunks as a document holds; a chunk past them (onion skins of several large
                    // worlds) names an index past the renderers' table, which draws nothing, rather than another chunk.
                    None if self.chunks.len() >= BLOCK_LIST_CHUNKS => BLOCK_LIST_CHUNKS as u32,
                    None => {
                        let at = self.chunks.len() as u32;
                        self.chunks.push(cells.clone());
                        self.chunk_at.insert(cells.key(), at);
                        at
                    }
                },
                BlockRef::Palette(rows) => *self.palette_at.entry(rows.as_ptr() as usize).or_insert_with(|| {
                    let at = paints.len() as u32;
                    paints.extend_from_slice(rows);
                    at
                }),
            };
            self.map.push(at);
        }
        base
    }
}

/// A `K_BLOCKS` record of an object whose references map from `base` of `map`: its chunk and palette as the list holds them.
pub(super) fn placed(p: &mut Prim, map: &[u32], base: u32) {
    let at = |local: u32| map.get((base + local) as usize).copied();
    if let (Some(chunk), Some(palette)) = (at(p.b[2].to_bits()), at(p.paint)) {
        p.b[2] = f32::from_bits(chunk);
        p.paint = palette;
    }
}

/// Whether `p` is a `K_BLOCKS` record.
pub(super) fn is_blocks(p: &Prim) -> bool {
    p.kind & 255 == K_BLOCKS
}


/// Adds to `ranges` (sorted, each `start..end` of `list.prims`) the chunk records of `list` that draw something else than the
/// same record of `since` although their bytes are the same: a record names its chunk by an index into the list's chunks and
/// its palette by a row of the list's paints, so a draft's step (another chunk behind the same index) or an animated block's
/// next frame (other rows at the same place) changes what it draws, not the record. A renderer redrawing the parts of the frame
/// whose records changed redraws these too.
pub(super) fn changed(list: &DrawList, since: &DrawList, ranges: &mut Vec<(u32, u32)>) {
    if list.blocks.is_empty() && since.blocks.is_empty() {
        return;
    }
    let chunk_differs = |at: u32| list.blocks.get(at as usize).map(BlockCells::key) != since.blocks.get(at as usize).map(BlockCells::key);
    let mut palettes: HashMap<(u32, u32), bool> = HashMap::new();
    let mut added = Vec::new();
    for (index, (p, before)) in list.prims.iter().zip(&since.prims).enumerate() {
        if p != before {
            continue;
        }
        // A face (a crack's stage over a block, the frame an animated block shows) names its rectangle by a paint row, which can
        // change under a record whose bytes do not.
        if p.kind & 255 == K_IMAGE && p.kind & F_FACE != 0 {
            if list.paints.get(p.paint as usize) != since.paints.get(before.paint as usize) {
                added.push((index as u32, index as u32 + 1));
            }
            continue;
        }
        let Some(b) = p.blocks() else { continue };
        let rows = *palettes.entry((b.palette, b.count)).or_insert_with(|| {
            let range = b.palette as usize..(b.palette + b.count * styk_draw::BLOCK_ROWS) as usize;
            list.paints.get(range.clone()) != since.paints.get(range)
        });
        if rows || chunk_differs(b.chunk) {
            added.push((index as u32, index as u32 + 1));
        }
    }
    if added.is_empty() {
        return;
    }
    ranges.extend(added);
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for &(start, end) in ranges.iter() {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    *ranges = merged;
}
