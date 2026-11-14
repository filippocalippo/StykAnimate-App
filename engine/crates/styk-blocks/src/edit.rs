//! Edits: cells along a path, rectangles, flood fill, moving a rectangle, replacing a value. Each is atomic and
//! returns what changed.

use crate::cell::{Cell, CellRect, ChunkKey};
use crate::geometry::Grid;
use crate::world::{Chunk, Edit, World};
use crate::{CELL_MAX, CELL_MIN, CHUNK_SIZE, Error, MAX_CHUNKS, MAX_RECT_CELLS, check_value};
use std::collections::HashMap;
use std::sync::Arc;

/// What a moved or copied rectangle does to the cells it lands on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overlay {
    /// Only the rectangle's blocks land; where it held empty cells, what was under it stays.
    #[default]
    Blocks,
    /// The whole rectangle lands, its empty cells clearing what was under them.
    Whole,
}

/// Which way a moved or copied rectangle is mirrored as it lands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flip {
    /// Left and right swap: the rectangle's first column lands as its last.
    pub x: bool,
    /// Top and bottom swap: the rectangle's first row lands as its last.
    pub y: bool,
}

/// Moving or copying a rectangle of cells by a whole number of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: CellRect,
    pub dx: i32,
    pub dy: i32,
    /// Leave the source as it was (a copy) instead of clearing it.
    pub copy: bool,
    pub overlay: Overlay,
    /// Mirrored within the rectangle as it lands (a flip in place is a move by 0, 0).
    pub flip: Flip,
}

impl World {
    pub fn set_cell(&mut self, cell: Cell, value: u16) -> Result<Edit, Error> {
        self.set_cells([cell], value)
    }

    /// Sets every cell given to one value (0 clears).
    pub fn set_cells(&mut self, cells: impl IntoIterator<Item = Cell>, value: u16) -> Result<Edit, Error> {
        check_value(value)?;
        let cells = cells.into_iter();
        Ok(self
            .write(|w| {
                for cell in cells {
                    w.set(cell, value)?;
                }
                Ok(())
            })?
            .1)
    }

    /// Sets the cells a dragged pointer passes over (scene points, joined by straight segments, without holes): the
    /// walk of Place (a block) and Break (0).
    pub fn paint_path(&mut self, grid: &Grid, points: &[(f64, f64)], value: u16) -> Result<Edit, Error> {
        let cells = grid.path_cells(points)?;
        self.set_cells(cells, value)
    }

    /// Sets every cell of a rectangle to one value.
    pub fn fill_rect(&mut self, rect: CellRect, value: u16) -> Result<Edit, Error> {
        check_value(value)?;
        rect.check()?;
        let range = rect.chunks();
        let keys: Vec<ChunkKey> = if value == 0 {
            self.chunks_in(range).map(|(key, _)| key).collect()
        } else if range.count() > MAX_CHUNKS as u64 {
            return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
        } else {
            range.keys().collect()
        };
        Ok(self
            .write(|w| {
                for key in keys {
                    let part = key.cells().intersect(rect).expect("a chunk of the range meets the rectangle");
                    let indices = || {
                        (part.y0..=part.y1)
                            .flat_map(move |y| (part.x0..=part.x1).map(move |x| Cell::new(x, y).chunk().1))
                    };
                    let current = w.world().chunk(key);
                    if current.map_or(value == 0, |c| indices().all(|i| c.get(i) == value)) {
                        continue;
                    }
                    let chunk = w.chunk_mut(key)?;
                    for i in indices() {
                        chunk.set(i, value);
                    }
                }
                Ok(())
            })?
            .1)
    }

    pub fn clear_rect(&mut self, rect: CellRect) -> Result<Edit, Error> {
        self.fill_rect(rect, 0)
    }

    /// Flood fill: the cells connected to `start` (by their sides) that hold the same value as it take `value`. When
    /// the area is larger than `cap` cells nothing changes and the result is [`Error::FillTooLarge`]. Filling empty
    /// cells is bounded by the world's limits as well as the cap.
    pub fn flood_fill(&mut self, start: Cell, value: u16, cap: usize) -> Result<Edit, Error> {
        check_value(value)?;
        start.check()?;
        let target = self.get(start);
        if target == value {
            return Ok(Edit::default());
        }
        let spans = flood_spans(self, start, target, cap)?;
        Ok(self
            .write(|w| {
                for (y, x0, x1) in spans {
                    for x in x0..=x1 {
                        w.set(Cell::new(x, y), value)?;
                    }
                }
                Ok(())
            })?
            .1)
    }

    /// Moves or copies a rectangle of cells, mirrored as `flip` says. Cells that would land outside the world refuse the whole move.
    pub fn move_rect(&mut self, motion: Move) -> Result<Edit, Error> {
        let Move { from, dx, dy, copy, overlay, flip } = motion;
        from.check()?;
        let shift = |v: i32, d: i32| -> Result<i32, Error> {
            let moved = v as i64 + d as i64;
            if (CELL_MIN as i64..=CELL_MAX as i64).contains(&moved) {
                Ok(moved as i32)
            } else {
                Err(Error::CellOutOfRange { x: from.x0 as i64 + dx as i64, y: from.y0 as i64 + dy as i64 })
            }
        };
        let to = CellRect {
            x0: shift(from.x0, dx)?,
            y0: shift(from.y0, dy)?,
            x1: shift(from.x1, dx)?,
            y1: shift(from.y1, dy)?,
        };
        if from.area() > MAX_RECT_CELLS {
            return Err(Error::RectTooLarge { cells: from.area(), limit: MAX_RECT_CELLS });
        }
        let source = self.read_rect(from)?;
        let (width, height) = (from.width() as usize, from.height() as usize);
        Ok(self
            .write(|w| {
                if !copy {
                    let keys: Vec<ChunkKey> = w.world().chunks_in(from.chunks()).map(|(key, _)| key).collect();
                    for key in keys {
                        let part = key.cells().intersect(from).expect("a chunk of the range meets the rectangle");
                        for y in part.y0..=part.y1 {
                            for x in part.x0..=part.x1 {
                                w.set(Cell::new(x, y), 0)?;
                            }
                        }
                    }
                }
                for (row, y) in (to.y0..=to.y1).enumerate() {
                    let row = if flip.y { height - 1 - row } else { row };
                    for (column, x) in (to.x0..=to.x1).enumerate() {
                        let column = if flip.x { width - 1 - column } else { column };
                        let value = source[row * width + column];
                        if value != 0 || overlay == Overlay::Whole {
                            w.set(Cell::new(x, y), value)?;
                        }
                    }
                }
                Ok(())
            })?
            .1)
    }

    /// Replaces one value by another in every cell (`to` = 0 removes a block everywhere). Chunks without `from` keep
    /// their identity.
    pub fn replace_value(&mut self, from: u16, to: u16) -> Result<Edit, Error> {
        check_value(to)?;
        if from == 0 {
            return Err(Error::ReplaceEmpty);
        }
        if from == to {
            return Ok(Edit::default());
        }
        let keys: Vec<ChunkKey> =
            self.chunks().filter(|(_, c)| c.cells().contains(&from)).map(|(key, _)| key).collect();
        Ok(self
            .write(|w| {
                for key in keys {
                    let chunk = w.chunk_mut(key)?;
                    for i in 0..crate::CHUNK_CELLS {
                        if chunk.get(i) == from {
                            chunk.set(i, to);
                        }
                    }
                }
                Ok(())
            })?
            .1)
    }

    /// Lays another world's blocks over this one (bringing in a build): each of its cells that is not empty takes the place of
    /// what was there, and its empty cells leave what is under them. Where this world has no chunk, the other's chunk itself
    /// is taken (shared, not copied).
    pub fn paste(&mut self, other: &World) -> Result<Edit, Error> {
        Ok(self
            .write(|w| {
                for (key, chunk) in other.chunks() {
                    let Some(current) = w.world().chunk(key) else {
                        w.put_chunk(key, Some(chunk.clone()))?;
                        continue;
                    };
                    let cells = chunk.cells();
                    if cells.iter().zip(current.cells()).all(|(&new, &old)| new == 0 || new == old) {
                        continue;
                    }
                    let target = w.chunk_mut(key)?;
                    for (i, &value) in cells.iter().enumerate() {
                        if value != 0 {
                            target.set(i, value);
                        }
                    }
                }
                Ok(())
            })?
            .1)
    }

    /// This world with every value `v` other than empty read as `table[v - 1]` (a build's own palette turned into a document's):
    /// a value beyond the table is refused, as is a value the table gives above `MAX_VALUE`. A table that maps every value to
    /// itself gives this world, sharing every chunk; a chunk left empty is dropped.
    pub fn map_values(&self, table: &[u16]) -> Result<World, Error> {
        for &value in table {
            check_value(value)?;
        }
        if table.iter().enumerate().all(|(i, &v)| v as usize == i + 1) {
            if let Some(value) = self.chunks().flat_map(|(_, c)| c.cells().iter()).find(|&&v| v as usize > table.len()) {
                return Err(Error::ValueOutOfRange { value: *value as u32, max: table.len().min(u16::MAX as usize) as u16 });
            }
            return Ok(self.clone());
        }
        let mut chunks = Vec::with_capacity(self.chunk_count());
        for (key, chunk) in self.chunks() {
            let mut cells = [0u16; crate::CHUNK_CELLS];
            for (out, &value) in cells.iter_mut().zip(chunk.cells().iter()) {
                if value != 0 {
                    *out = *table.get(value as usize - 1).ok_or(Error::ValueOutOfRange {
                        value: value as u32,
                        max: table.len().min(u16::MAX as usize) as u16,
                    })?;
                }
            }
            let chunk = Chunk::from_cells(cells);
            if chunk.filled() > 0 {
                chunks.push((key, Arc::new(chunk)));
            }
        }
        Ok(World::from_sorted(chunks))
    }
}

/// Reads cells, remembering the last chunk.
struct Reader<'a> {
    world: &'a World,
    last: Option<(ChunkKey, Option<&'a Arc<Chunk>>)>,
}

impl<'a> Reader<'a> {
    fn get(&mut self, cell: Cell) -> u16 {
        let (key, index) = cell.chunk();
        let chunk = match self.last {
            Some((k, chunk)) if k == key => chunk,
            _ => {
                let chunk = self.world.chunk(key);
                self.last = Some((key, chunk));
                chunk
            }
        };
        chunk.map_or(0, |c| c.get(index))
    }
}

/// One bit per cell visited, by chunk.
#[derive(Default)]
struct Visited {
    chunks: HashMap<ChunkKey, Box<[u64; CHUNK_SIZE as usize]>>,
}

impl Visited {
    fn get(&self, cell: Cell) -> bool {
        let (key, index) = cell.chunk();
        self.chunks.get(&key).is_some_and(|rows| rows[index / 64] & (1 << (index % 64)) != 0)
    }

    fn set(&mut self, cell: Cell) {
        let (key, index) = cell.chunk();
        self.chunks.entry(key).or_insert_with(|| Box::new([0; CHUNK_SIZE as usize]))[index / 64] |= 1 << (index % 64);
    }
}

/// The rows of the area a flood fill changes, `(y, x0, x1)`: a scanline fill that stops as soon as the area passes
/// `cap` cells.
fn flood_spans(world: &World, start: Cell, target: u16, cap: usize) -> Result<Vec<(i32, i32, i32)>, Error> {
    let mut reader = Reader { world, last: None };
    let mut visited = Visited::default();
    let mut spans = Vec::new();
    let mut stack = vec![start];
    let mut count = 0usize;
    let too_large = Error::FillTooLarge { cap };
    while let Some(seed) = stack.pop() {
        if visited.get(seed) || reader.get(seed) != target {
            continue;
        }
        let y = seed.y;
        let matches = |reader: &mut Reader, visited: &Visited, x: i32| {
            let cell = Cell::new(x, y);
            !visited.get(cell) && reader.get(cell) == target
        };
        let (mut x0, mut x1) = (seed.x, seed.x);
        while x0 > CELL_MIN && matches(&mut reader, &visited, x0 - 1) {
            x0 -= 1;
            if count + (x1 - x0 + 1) as usize > cap {
                return Err(too_large);
            }
        }
        while x1 < CELL_MAX && matches(&mut reader, &visited, x1 + 1) {
            x1 += 1;
            if count + (x1 - x0 + 1) as usize > cap {
                return Err(too_large);
            }
        }
        count += (x1 - x0 + 1) as usize;
        if count > cap {
            return Err(too_large);
        }
        for x in x0..=x1 {
            visited.set(Cell::new(x, y));
        }
        spans.push((y, x0, x1));
        for ny in [y - 1, y + 1] {
            if !(CELL_MIN..=CELL_MAX).contains(&ny) {
                continue;
            }
            let mut in_run = false;
            for x in x0..=x1 {
                let cell = Cell::new(x, ny);
                let open = !visited.get(cell) && reader.get(cell) == target;
                if open && !in_run {
                    stack.push(cell);
                }
                in_run = open;
            }
        }
    }
    Ok(spans)
}
