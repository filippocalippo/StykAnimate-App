//! The world: sorted chunks shared copy-on-write, reading, and the writer every edit goes through.

use crate::cell::{Cell, CellRect, ChunkKey, ChunkRange};
use crate::{CHUNK_CELLS, CHUNK_SIZE, Error, MAX_CHUNKS, MAX_RECT_CELLS, check_value};
use std::collections::HashMap;
use std::sync::Arc;

/// 64 by 64 cells, row-major, and how many of them are not empty.
#[derive(Clone)]
pub struct Chunk {
    cells: [u16; CHUNK_CELLS],
    filled: u32,
}

impl Chunk {
    pub(crate) fn empty() -> Chunk {
        Chunk { cells: [0; CHUNK_CELLS], filled: 0 }
    }

    /// A chunk holding these cells (values are not checked here).
    pub(crate) fn from_cells(cells: [u16; CHUNK_CELLS]) -> Chunk {
        let filled = cells.iter().filter(|&&v| v != 0).count() as u32;
        Chunk { cells, filled }
    }

    /// The cells, row-major: cell `(x, y)` of the chunk is `cells()[y * 64 + x]`.
    pub fn cells(&self) -> &[u16; CHUNK_CELLS] {
        &self.cells
    }

    pub fn get(&self, index: usize) -> u16 {
        self.cells[index]
    }

    /// Cells that are not empty.
    pub fn filled(&self) -> usize {
        self.filled as usize
    }

    /// Sets a cell; true when its value changed.
    pub(crate) fn set(&mut self, index: usize, value: u16) -> bool {
        let old = self.cells[index];
        if old == value {
            return false;
        }
        self.filled = self.filled + (value != 0) as u32 - (old != 0) as u32;
        self.cells[index] = value;
        true
    }

    /// The occupied cells' bounds within the chunk, corners included: `(x0, y0, x1, y1)`.
    pub fn local_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        if self.filled == 0 {
            return None;
        }
        let size = CHUNK_SIZE as usize;
        let rows = |y: &usize| self.cells[y * size..(y + 1) * size].iter().any(|&v| v != 0);
        let y0 = (0..size).find(rows)?;
        let y1 = (0..size).rev().find(rows)?;
        let column = |x: &usize| (y0..=y1).any(|y| self.cells[y * size + x] != 0);
        let x0 = (0..size).find(column)?;
        let x1 = (0..size).rev().find(column)?;
        Some((x0 as i32, y0 as i32, x1 as i32, y1 as i32))
    }
}

/// The cells, row-major, as a draw list takes them: a chunk the world shares (`Arc<Chunk>`) is handed to a renderer as it is
/// (`styk_draw::BlockCells` takes any `Arc` of an owner of `[u16]`), so drawing a chunk never copies it and a renderer keeps
/// what it made of it by the chunk's own allocation.
impl AsRef<[u16]> for Chunk {
    fn as_ref(&self) -> &[u16] {
        &self.cells
    }
}

impl PartialEq for Chunk {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells
    }
}

impl Eq for Chunk {}

impl std::fmt::Debug for Chunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Chunk({} filled)", self.filled)
    }
}

/// A chunk an edit changed: what it held before and after (`None` for no chunk: all empty).
#[derive(Clone, Debug)]
pub struct ChunkChange {
    pub key: ChunkKey,
    pub before: Option<Arc<Chunk>>,
    pub after: Option<Arc<Chunk>>,
}

impl ChunkChange {
    /// Cells whose value differs between before and after.
    pub fn cells_changed(&self) -> usize {
        let empty = [0u16; CHUNK_CELLS];
        let before = self.before.as_ref().map_or(&empty, |c| c.cells());
        let after = self.after.as_ref().map_or(&empty, |c| c.cells());
        before.iter().zip(after.iter()).filter(|(a, b)| a != b).count()
    }
}

/// What an edit changed, in the stored order of its chunks. Holds the chunks themselves (shared), so a history entry
/// and a patch can be built from it without reading the world again.
#[derive(Clone, Debug, Default)]
pub struct Edit {
    pub changes: Vec<ChunkChange>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn cells_changed(&self) -> usize {
        self.changes.iter().map(ChunkChange::cells_changed).sum()
    }

    /// The edit that undoes this one.
    pub fn inverse(&self) -> Edit {
        let changes = self
            .changes
            .iter()
            .map(|c| ChunkChange { key: c.key, before: c.after.clone(), after: c.before.clone() })
            .collect();
        Edit { changes }
    }

    /// This edit followed by `later` as one (the steps of a paint gesture): each chunk keeps its first `before`
    /// and takes its last `after`; a chunk back where it started drops out.
    pub fn merge(&mut self, later: Edit) {
        for change in later.changes {
            match self.changes.binary_search_by(|c| c.key.cmp(&change.key)) {
                Ok(i) => self.changes[i].after = change.after,
                Err(i) => self.changes.insert(i, change),
            }
        }
        self.changes.retain(|c| !same(c.before.as_ref(), c.after.as_ref()));
    }
}

/// Whether two optional chunks hold the same cells, by identity first.
pub(crate) fn same(a: Option<&Arc<Chunk>>, b: Option<&Arc<Chunk>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        _ => false,
    }
}

/// A sparse grid of cells: the chunks that are not empty, sorted by row then column. Cloning shares every chunk.
#[derive(Clone, Default)]
pub struct World {
    pub(crate) chunks: Vec<(ChunkKey, Arc<Chunk>)>,
}

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "World({} chunks, {} cells)", self.chunks.len(), self.filled())
    }
}

/// Two worlds are equal when they hold the same cells; shared chunks are not read.
impl PartialEq for World {
    fn eq(&self, other: &Self) -> bool {
        crate::forward::chunk_diff(self, other).next().is_none()
    }
}

impl World {
    pub fn new() -> World {
        World::default()
    }

    /// A world from chunks sorted by key, none of them empty (the builder and the stored form check that).
    pub(crate) fn from_sorted(chunks: Vec<(ChunkKey, Arc<Chunk>)>) -> World {
        debug_assert!(chunks.windows(2).all(|w| w[0].0 < w[1].0));
        debug_assert!(chunks.iter().all(|(_, c)| c.filled > 0));
        World { chunks }
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Cells that are not empty.
    pub fn filled(&self) -> u64 {
        self.chunks.iter().map(|(_, c)| c.filled as u64).sum()
    }

    /// A cell's value; 0 for an empty cell or one outside the world.
    pub fn get(&self, cell: Cell) -> u16 {
        let (key, index) = cell.chunk();
        self.chunk(key).map_or(0, |c| c.cells[index])
    }

    pub fn chunk(&self, key: ChunkKey) -> Option<&Arc<Chunk>> {
        self.find(key).ok().map(|i| &self.chunks[i].1)
    }

    /// Every chunk in the stored order (row, then column).
    pub fn chunks(&self) -> impl ExactSizeIterator<Item = (ChunkKey, &Arc<Chunk>)> {
        self.chunks.iter().map(|(k, c)| (*k, c))
    }

    /// The chunks within a range, in the stored order.
    pub fn chunks_in(&self, range: ChunkRange) -> impl Iterator<Item = (ChunkKey, &Arc<Chunk>)> {
        let start = self.chunks.partition_point(|(k, _)| k.cy < range.cy0);
        let end = self.chunks.partition_point(|(k, _)| k.cy <= range.cy1);
        self.chunks[start..end.max(start)].iter().filter(move |(k, _)| range.contains(*k)).map(|(k, c)| (*k, c))
    }

    /// The cells of a rectangle, row-major (`width * height` values).
    pub fn read_rect(&self, rect: CellRect) -> Result<Vec<u16>, Error> {
        let cells = rect.area();
        if cells > MAX_RECT_CELLS {
            return Err(Error::RectTooLarge { cells, limit: MAX_RECT_CELLS });
        }
        let width = rect.width() as usize;
        let mut out = vec![0u16; cells as usize];
        for (key, chunk) in self.chunks_in(rect.chunks()) {
            let Some(part) = key.cells().intersect(rect) else {
                continue;
            };
            for y in part.y0..=part.y1 {
                let local = (y - key.cy * CHUNK_SIZE) as usize * CHUNK_SIZE as usize;
                let from = local + (part.x0 - key.cx * CHUNK_SIZE) as usize;
                let len = (part.x1 - part.x0 + 1) as usize;
                let to = (y - rect.y0) as usize * width + (part.x0 - rect.x0) as usize;
                out[to..to + len].copy_from_slice(&chunk.cells[from..from + len]);
            }
        }
        Ok(out)
    }

    /// The smallest rectangle holding every cell that is not empty. Reads only the chunks on the outer rows and columns.
    pub fn bounds(&self) -> Option<CellRect> {
        let first = self.chunks.first()?.0;
        let last = self.chunks.last()?.0;
        let cx0 = self.chunks.iter().map(|(k, _)| k.cx).min()?;
        let cx1 = self.chunks.iter().map(|(k, _)| k.cx).max()?;
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for (key, chunk) in &self.chunks {
            if key.cy != first.cy && key.cy != last.cy && key.cx != cx0 && key.cx != cx1 {
                continue;
            }
            let Some((lx0, ly0, lx1, ly1)) = chunk.local_bounds() else {
                continue;
            };
            let (ox, oy) = (key.cx * CHUNK_SIZE, key.cy * CHUNK_SIZE);
            if key.cy == first.cy {
                y0 = y0.min(oy + ly0);
            }
            if key.cy == last.cy {
                y1 = y1.max(oy + ly1);
            }
            if key.cx == cx0 {
                x0 = x0.min(ox + lx0);
            }
            if key.cx == cx1 {
                x1 = x1.max(ox + lx1);
            }
        }
        Some(CellRect { x0, y0, x1, y1 })
    }

    /// Puts the world in the state after `edit` (redo).
    pub fn apply(&mut self, edit: &Edit) {
        for change in &edit.changes {
            self.put(change.key, change.after.clone());
        }
    }

    /// Puts the world back in the state before `edit` (undo).
    pub fn revert(&mut self, edit: &Edit) {
        for change in edit.changes.iter().rev() {
            self.put(change.key, change.before.clone());
        }
    }

    pub(crate) fn find(&self, key: ChunkKey) -> Result<usize, usize> {
        self.chunks.binary_search_by(|(k, _)| k.cmp(&key))
    }

    /// Stores a chunk, or removes the key for `None` or an empty chunk.
    pub(crate) fn put(&mut self, key: ChunkKey, chunk: Option<Arc<Chunk>>) {
        let chunk = chunk.filter(|c| c.filled > 0);
        match (self.find(key), chunk) {
            (Ok(i), Some(c)) => self.chunks[i].1 = c,
            (Ok(i), None) => {
                self.chunks.remove(i);
            }
            (Err(i), Some(c)) => self.chunks.insert(i, (key, c)),
            (Err(_), None) => {}
        }
    }

    /// Runs `body` on a writer: the edit applies whole and is returned with what changed, or the world is put back.
    pub(crate) fn write<T>(&mut self, body: impl FnOnce(&mut Writer) -> Result<T, Error>) -> Result<(T, Edit), Error> {
        let mut writer = Writer { world: self, touched: HashMap::new(), last: None };
        match body(&mut writer) {
            Ok(value) => Ok((value, writer.finish())),
            Err(error) => {
                writer.abort();
                Err(error)
            }
        }
    }
}

/// Changes a world cell by cell or chunk by chunk, keeping each touched chunk's state before the edit. The first
/// change to a shared chunk copies it; later changes in the same edit write the copy.
pub(crate) struct Writer<'a> {
    world: &'a mut World,
    touched: HashMap<ChunkKey, Option<Arc<Chunk>>>,
    /// The last chunk written and its index, while no insertion or removal moved it.
    last: Option<(ChunkKey, usize)>,
}

impl Writer<'_> {
    pub fn world(&self) -> &World {
        self.world
    }

    pub fn get(&self, cell: Cell) -> u16 {
        let (key, index) = cell.chunk();
        if let Some((k, i)) = self.last
            && k == key
        {
            return self.world.chunks[i].1.cells[index];
        }
        self.world.get(cell)
    }

    /// Sets a cell; true when its value changed.
    pub fn set(&mut self, cell: Cell, value: u16) -> Result<bool, Error> {
        check_value(value)?;
        let (key, index) = cell.check()?.chunk();
        if self.get(cell) == value {
            return Ok(false);
        }
        Ok(self.chunk_mut(key)?.set(index, value))
    }

    /// The chunk at `key` for writing, made (empty) when there is none.
    pub fn chunk_mut(&mut self, key: ChunkKey) -> Result<&mut Chunk, Error> {
        let index = match self.last {
            Some((k, i)) if k == key => i,
            _ => {
                let i = match self.world.find(key.check()?) {
                    Ok(i) => {
                        self.touched.entry(key).or_insert_with(|| Some(self.world.chunks[i].1.clone()));
                        i
                    }
                    Err(i) => {
                        if self.world.chunks.len() >= MAX_CHUNKS {
                            return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
                        }
                        self.touched.entry(key).or_insert(None);
                        self.world.chunks.insert(i, (key, Arc::new(Chunk::empty())));
                        i
                    }
                };
                self.last = Some((key, i));
                i
            }
        };
        Ok(Arc::make_mut(&mut self.world.chunks[index].1))
    }

    /// Replaces a whole chunk (`None` or an empty chunk removes it).
    pub fn put_chunk(&mut self, key: ChunkKey, chunk: Option<Arc<Chunk>>) -> Result<(), Error> {
        key.check()?;
        let present = self.world.find(key);
        if present.is_err() && chunk.as_ref().is_some_and(|c| c.filled > 0) && self.world.chunks.len() >= MAX_CHUNKS {
            return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
        }
        self.touched.entry(key).or_insert_with(|| present.ok().map(|i| self.world.chunks[i].1.clone()));
        self.world.put(key, chunk);
        self.last = None;
        Ok(())
    }

    /// Drops chunks left empty, keeps a chunk's old identity where the edit left its cells as they were, and returns
    /// what changed.
    fn finish(self) -> Edit {
        let mut changes = Vec::with_capacity(self.touched.len());
        for (key, before) in self.touched {
            let mut after = self.world.chunk(key).cloned();
            if after.as_ref().is_some_and(|c| c.filled == 0) {
                self.world.put(key, None);
                after = None;
            }
            if same(before.as_ref(), after.as_ref()) {
                if before.is_some() {
                    self.world.put(key, before);
                }
                continue;
            }
            changes.push(ChunkChange { key, before, after });
        }
        changes.sort_by_key(|c| c.key);
        Edit { changes }
    }

    fn abort(self) {
        for (key, before) in self.touched {
            self.world.put(key, before);
        }
    }
}
