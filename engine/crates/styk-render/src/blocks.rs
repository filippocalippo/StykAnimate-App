//! The cells of block layers' chunks on the GPU (styk-draw `K_BLOCKS`, docs/engine/rendering.md, Blocks).
//!
//! A chunk's 4,096 cells are a slot of 64 by 64 texels of one integer texture (`R16Uint`, an array of layers of
//! [`LAYER`] texels: 64 slots a layer), kept across frames and keyed by the cell array's allocation
//! ([`styk_draw::BlockCells::key`]): a chunk that a list shares with the list before (every chunk a gesture did not
//! touch, every key that holds it) is uploaded once. A frame uploads only the chunks it draws: those whose record meets
//! the target of its group (the frame, or an isolation layer's place in its atlas) by [`MARGIN`] pixels. Slot 0 is this
//! frame's **table**: the slot of each chunk of the list, by its index in `DrawList::blocks` (0 for a chunk not drawn),
//! so the shader needs no texture of its own for it (WebGL2 guarantees 16 texture units).
//!
//! Bounded: at most [`MAX_CHUNKS`] chunks, as many as a list may name (styk-draw `BLOCK_LIST_CHUNKS`, the distinct chunks
//! a document may hold), so every frame finds room for every chunk it draws: when the store is full a chunk takes the slot
//! of the least recently drawn chunk that this frame does not draw. The texture starts as the table alone (64 by 64
//! texels, two layers: decision 11) and grows by doubling its layers, keeping what it holds; it is let go of with the
//! document's sprite texture, and by a host short of memory ([`Renderer::release_blocks`]).

use std::collections::HashMap;

use styk_draw::{BlockCells, DrawList, Prim, BLOCK_CELLS, BLOCK_CHUNK, BLOCK_LIST_CHUNKS};

use crate::effects::plan::Affine;
use crate::Renderer;

/// Texels along each side of a layer of the cell texture: 8 by 8 slots (`BLOCK_LAYER` in prim.wgsl).
pub(crate) const LAYER: u32 = 512;
const PER_ROW: u32 = LAYER / BLOCK_CHUNK;
const PER_LAYER: u32 = PER_ROW * PER_ROW;
/// Chunks the store holds at most: the distinct chunks a document may hold (docs/BLOCKS.md), 8 KiB each.
pub const MAX_CHUNKS: u32 = 4096;
/// Layers the store grows to at most: the table's slot and [`MAX_CHUNKS`].
const MAX_LAYERS: u32 = (MAX_CHUNKS + 1).div_ceil(PER_LAYER);
/// GPU memory of the store at its largest: 65 layers of 512 KiB, 32.5 MiB.
pub const BUDGET: u64 = MAX_LAYERS as u64 * LAYER as u64 * LAYER as u64 * 2;
/// Chunks a list names at most: the table is one slot.
const TABLE: usize = BLOCK_LIST_CHUNKS;
const _: () = assert!(TABLE == (BLOCK_CHUNK * BLOCK_CHUNK) as usize && MAX_CHUNKS as usize == BLOCK_LIST_CHUNKS);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Uint;
/// How far outside its target a chunk may lie (target pixels) and still be uploaded: more than the rounding of a corner
/// placed in single precision.
const MARGIN: f64 = 2.0;

struct Slot {
    /// Held so the allocation, and so the key, stays this chunk's.
    cells: BlockCells,
    /// The last frame that drew it.
    used: u64,
}

pub(crate) struct BlockStore {
    pub(crate) texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    /// Layers of [`LAYER`] texels; 0 while the texture is the table alone.
    layers: u32,
    /// By slot, from slot 1 (slot 0 is the table).
    slots: Vec<Option<Slot>>,
    free: Vec<u32>,
    by_key: HashMap<usize, u32>,
    frame: u64,
    table: Vec<u16>,
    /// The table as it was written last, and its rows (64 entries each), so a shorter table clears what it leaves.
    written: Vec<u16>,
    /// Chunks uploaded by the last frame.
    pub(crate) uploaded: u32,
}

/// The cell texture: `layers` layers (at least two, D11) of `side` texels.
fn texture(device: &wgpu::Device, queue: &wgpu::Queue, side: u32, layers: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("styk block cells"),
        size: wgpu::Extent3d { width: side, height: side, depth_or_array_layers: layers.max(2) },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    crate::resources::warm_texture(queue, &texture);
    let view = texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
    (texture, view)
}

/// Where slot `slot` starts: its layer and its first texel.
fn place(slot: u32) -> (u32, [u32; 2]) {
    let within = slot % PER_LAYER;
    (slot / PER_LAYER, [within % PER_ROW * BLOCK_CHUNK, within / PER_ROW * BLOCK_CHUNK])
}

/// The bytes a store of `chunks` chunks holds: the layers it grows to for them.
pub(crate) fn bytes_for(chunks: u32) -> u64 {
    let layers = (chunks.min(MAX_CHUNKS) + 1).div_ceil(PER_LAYER).next_power_of_two().clamp(2, MAX_LAYERS);
    layers as u64 * LAYER as u64 * LAYER as u64 * 2
}

/// Whether the chunk of `record` reaches `clip` (target pixels, x0, y0, x1, y1) when the world is put on that target by
/// `matrix`, by [`MARGIN`].
pub(crate) fn reaches(record: &Prim, matrix: &Affine, clip: [f64; 4]) -> bool {
    let Some(b) = record.blocks() else { return false };
    let (mut x0, mut y0, mut x1, mut y1) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for w in b.corners().map(|c| c.map(f64::from)) {
        let p = [matrix[0] * w[0] + matrix[2] * w[1] + matrix[4], matrix[1] * w[0] + matrix[3] * w[1] + matrix[5]];
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    x1 >= clip[0] - MARGIN && y1 >= clip[1] - MARGIN && x0 <= clip[2] + MARGIN && y0 <= clip[3] + MARGIN
}

impl BlockStore {
    /// The table alone, until a frame draws a chunk.
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> BlockStore {
        let (texture, view) = texture(device, queue, BLOCK_CHUNK, 2);
        BlockStore { texture, view, layers: 0, slots: Vec::new(), free: Vec::new(), by_key: HashMap::new(), frame: 0, table: Vec::new(), written: Vec::new(), uploaded: 0 }
    }

    /// GPU memory of the cell texture.
    pub(crate) fn bytes(&self) -> u64 {
        self.texture.width() as u64 * self.texture.height() as u64 * self.texture.depth_or_array_layers() as u64 * 2
    }

    /// The chunks kept.
    pub(crate) fn count(&self) -> usize {
        self.by_key.len()
    }

    /// Slots the texture has room for now beside the table, at most [`MAX_CHUNKS`].
    fn capacity(&self) -> u32 {
        if self.layers == 0 { 0 } else { (self.layers * PER_LAYER - 1).min(MAX_CHUNKS) }
    }

    /// Lets go of every chunk and of the texture: the table alone again. Returns the texture it replaces, to destroy.
    pub(crate) fn release(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
        let fresh = BlockStore::new(device, queue);
        let old = std::mem::replace(self, fresh);
        old.texture
    }

    /// Grows the texture to hold `slots` chunks beside the table, keeping what it holds (copied and submitted at once, so
    /// that the uploads after it land in the new texture over the copy, not under it). Returns the texture it replaced.
    fn grow(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, slots: u32) -> Option<wgpu::Texture> {
        let layers = (slots.min(MAX_CHUNKS) + 1).div_ceil(PER_LAYER).next_power_of_two().clamp(2, MAX_LAYERS);
        if layers <= self.layers {
            return None;
        }
        let (texture, view) = texture(device, queue, LAYER, layers);
        if self.layers > 0 {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("styk block cells grow") });
            encoder.copy_texture_to_texture(
                self.texture.as_image_copy(),
                texture.as_image_copy(),
                wgpu::Extent3d { width: LAYER, height: LAYER, depth_or_array_layers: self.layers },
            );
            queue.submit([encoder.finish()]);
        }
        self.layers = layers;
        self.view = view;
        // The table is written again, whole, into the new texture.
        self.written.clear();
        Some(std::mem::replace(&mut self.texture, texture))
    }

    /// Writes chunk `cells` into slot `slot`.
    fn upload(&mut self, queue: &wgpu::Queue, slot: u32, cells: &[u16]) {
        let (layer, at) = place(slot);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d { x: at[0], y: at[1], z: layer }, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(cells),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(BLOCK_CHUNK * 2), rows_per_image: Some(BLOCK_CHUNK) },
            wgpu::Extent3d { width: BLOCK_CHUNK, height: BLOCK_CHUNK, depth_or_array_layers: 1 },
        );
        self.uploaded += 1;
    }

    /// A slot for a chunk not kept: a free one, one past those used, or the least recently drawn one this frame does not
    /// draw (`evictable`, oldest last, made at the first eviction of a frame).
    fn take(&mut self, evictable: &mut Option<Vec<(u64, u32)>>) -> Option<u32> {
        if let Some(slot) = self.free.pop() {
            return Some(slot);
        }
        if (self.slots.len() as u32) < self.capacity() {
            self.slots.push(None);
            return Some(self.slots.len() as u32);
        }
        let order = evictable.get_or_insert_with(|| {
            let mut order: Vec<(u64, u32)> = self.slots.iter().enumerate().filter_map(|(i, s)| s.as_ref().filter(|s| s.used < self.frame).map(|s| (s.used, i as u32 + 1))).collect();
            order.sort_unstable_by(|a, b| b.cmp(a));
            order
        });
        let (_, slot) = order.pop()?;
        if let Some(old) = self.slots[slot as usize - 1].take() {
            self.by_key.remove(&old.cells.key());
        }
        Some(slot)
    }

    /// Makes room for and uploads the chunks of `list` that the records `records` (indices of its `K_BLOCKS` prims) draw
    /// this frame, those `drawn` says reach their target, and writes the frame's table. Returns the texture it replaced
    /// when it grew (bind groups that hold it must be rebuilt, and it destroyed).
    pub(crate) fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, list: &DrawList, records: &[u32], drawn: impl Fn(&Prim) -> bool) -> Option<wgpu::Texture> {
        self.frame += 1;
        self.uploaded = 0;
        let chunks = list.blocks.len().min(TABLE);
        self.table.clear();
        self.table.resize(chunks, 0);
        // The chunks this frame draws, each once: those kept are marked drawn now, so no other chunk takes their slots; the
        // others wait in the table as `WANTED`.
        const WANTED: u16 = u16::MAX;
        let mut wanted: Vec<u32> = Vec::new();
        for &at in records {
            let Some(record) = list.prims.get(at as usize) else { continue };
            let Some(chunk) = record.blocks().map(|b| b.chunk as usize).filter(|&c| c < chunks) else { continue };
            if self.table[chunk] != 0 || list.blocks[chunk].cells().len() != BLOCK_CELLS || !drawn(record) {
                continue;
            }
            match self.by_key.get(&list.blocks[chunk].key()) {
                Some(&slot) => {
                    self.table[chunk] = slot as u16;
                    if let Some(s) = self.slots[slot as usize - 1].as_mut() {
                        s.used = self.frame;
                    }
                }
                None => {
                    self.table[chunk] = WANTED;
                    wanted.push(chunk as u32);
                }
            }
        }
        let replaced = if wanted.is_empty() { None } else { self.grow(device, queue, (self.count() + wanted.len()) as u32) };
        let mut evictable = None;
        for chunk in wanted {
            let cells = &list.blocks[chunk as usize];
            // Never short: the store holds as many chunks as a list may name (a chunk without a slot would draw nothing).
            let Some(slot) = self.take(&mut evictable) else {
                debug_assert!(false, "a frame drew more chunks than the store holds");
                self.table[chunk as usize] = 0;
                continue;
            };
            self.upload(queue, slot, cells.cells());
            self.by_key.insert(cells.key(), slot);
            self.slots[slot as usize - 1] = Some(Slot { cells: cells.clone(), used: self.frame });
            self.table[chunk as usize] = slot as u16;
        }
        self.write_table(queue);
        replaced
    }

    /// Writes the frame's table into slot 0 where it differs from what was written last: every row the table or the last
    /// one wrote, so an entry past a shorter list reads 0 (nothing drawn) too.
    fn write_table(&mut self, queue: &wgpu::Queue) {
        let row = BLOCK_CHUNK as usize;
        let rows = self.table.len().div_ceil(row).max(self.written.len() / row);
        let mut table = std::mem::take(&mut self.table);
        table.resize(rows * row, 0);
        if table != self.written && rows > 0 {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &self.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                bytemuck::cast_slice(&table),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(BLOCK_CHUNK * 2), rows_per_image: Some(rows as u32) },
                wgpu::Extent3d { width: BLOCK_CHUNK, height: rows as u32, depth_or_array_layers: 1 },
            );
            self.written.clone_from(&table);
        }
        self.table = table;
    }
}

impl Renderer {
    /// Uploads the chunks the current list's `K_BLOCKS` records draw this frame and writes the frame's table
    /// ([`BlockStore::prepare`]): a record is drawn where its chunk reaches the target of its group, `targets[group]`
    /// (world to target pixels, and the target's rectangle; `None` for a group not drawn this frame).
    pub(crate) fn prepare_blocks(&mut self, list: &DrawList, targets: &[Option<(Affine, [f64; 4])>]) {
        if self.block_records.is_empty() {
            self.blocks.uploaded = 0;
            return;
        }
        let records = std::mem::take(&mut self.block_records);
        let drawn = |p: &Prim| targets.get(p.group as usize).copied().flatten().is_some_and(|(matrix, clip)| reaches(p, &matrix, clip));
        let replaced = self.blocks.prepare(&self.device, &self.queue, list, &records, drawn);
        self.block_records = records;
        if let Some(old) = replaced {
            self.rebind_sprites();
            old.destroy();
        }
    }

    /// The chunks of block layers kept on the GPU and the memory of their texture.
    pub fn block_memory(&self) -> (usize, u64) {
        (self.blocks.count(), self.blocks.bytes())
    }

    /// Lets go of the chunks of block layers the renderer keeps and of their texture: the next frame uploads what it draws
    /// again. The renderer does it when it lays out another document's sprite texture; a host short of memory may call it.
    pub fn release_blocks(&mut self) {
        let old = self.blocks.release(&self.device, &self.queue);
        self.rebind_sprites();
        old.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_fill_layers_row_by_row_after_the_table() {
        assert_eq!(place(0), (0, [0, 0]), "slot 0 is the table, at the corner of layer 0");
        assert_eq!(place(1), (0, [64, 0]));
        assert_eq!(place(8), (0, [0, 64]));
        assert_eq!(place(63), (0, [448, 448]));
        assert_eq!(place(64), (1, [0, 0]));
        assert_eq!(place(MAX_CHUNKS), (64, [0, 0]), "the last chunk's slot is in the last layer");
        assert_eq!(MAX_LAYERS, 65);
        assert_eq!(BUDGET, 65 * 512 * 1024);
        assert_eq!(bytes_for(0), 2 * 512 * 1024, "two layers at least (decision 11)");
        assert_eq!(bytes_for(200), 4 * 512 * 1024);
        assert_eq!(bytes_for(100_000), BUDGET);
    }

    #[test]
    fn a_chunk_reaches_a_target_it_meets_by_the_margin() {
        // Chunk (1, 1) of a world whose corner is at (36, 36): the square (100, 100) to (164, 164).
        let record = styk_draw::Blocks { o: [36.0, 36.0], u: [64.0, 0.0], v: [0.0, 64.0], at: [1.0, 1.0], chunk: 0, palette: 0, count: 1, mean_below: 2.0 }.record(0, !0, 0);
        let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        assert!(reaches(&record, &identity, [0.0, 0.0, 200.0, 200.0]));
        assert!(reaches(&record, &identity, [0.0, 0.0, 99.0, 99.0]), "within the margin");
        assert!(!reaches(&record, &identity, [0.0, 0.0, 97.0, 300.0]), "left of the target by three pixels");
        assert!(!reaches(&record, &identity, [167.0, 0.0, 300.0, 300.0]), "right of it");
        // Moved and doubled by the target's map.
        assert!(reaches(&record, &[2.0, 0.0, 0.0, 2.0, -250.0, 0.0], [0.0, 200.0, 10.0, 210.0]));
        assert!(!reaches(&record, &[2.0, 0.0, 0.0, 2.0, -340.0, 0.0], [0.0, 200.0, 10.0, 210.0]), "ends 12 pixels left of it");
    }
}
