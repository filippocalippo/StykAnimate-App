//! Coordinates: cells, chunks and rectangles of either.

use crate::{CELL_MAX, CELL_MIN, CHUNK_LIMIT, CHUNK_SIZE, Error};
use std::cmp::Ordering;

/// A cell of the grid. `x` grows to the right and `y` downwards, as scene coordinates do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
}

impl Cell {
    pub const fn new(x: i32, y: i32) -> Cell {
        Cell { x, y }
    }

    /// Whether a world can hold this cell.
    pub fn in_range(self) -> bool {
        (CELL_MIN..=CELL_MAX).contains(&self.x) && (CELL_MIN..=CELL_MAX).contains(&self.y)
    }

    pub(crate) fn check(self) -> Result<Cell, Error> {
        if self.in_range() { Ok(self) } else { Err(Error::CellOutOfRange { x: self.x as i64, y: self.y as i64 }) }
    }

    /// The chunk that holds this cell and the cell's index in it (row-major), exact for negative coordinates.
    pub fn chunk(self) -> (ChunkKey, usize) {
        let key = ChunkKey { cx: self.x.div_euclid(CHUNK_SIZE), cy: self.y.div_euclid(CHUNK_SIZE) };
        let index =
            self.y.rem_euclid(CHUNK_SIZE) as usize * CHUNK_SIZE as usize + self.x.rem_euclid(CHUNK_SIZE) as usize;
        (key, index)
    }
}

/// A chunk's coordinates: chunk `(cx, cy)` holds cells `cx * 64 ..= cx * 64 + 63` across and the same down.
/// Chunks order by row, then column (`cy`, then `cx`): the stored order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkKey {
    pub cx: i32,
    pub cy: i32,
}

impl ChunkKey {
    pub const fn new(cx: i32, cy: i32) -> ChunkKey {
        ChunkKey { cx, cy }
    }

    pub fn in_range(self) -> bool {
        (-CHUNK_LIMIT..CHUNK_LIMIT).contains(&self.cx) && (-CHUNK_LIMIT..CHUNK_LIMIT).contains(&self.cy)
    }

    pub(crate) fn check(self) -> Result<ChunkKey, Error> {
        if self.in_range() { Ok(self) } else { Err(Error::ChunkOutOfRange { cx: self.cx as i64, cy: self.cy as i64 }) }
    }

    /// The cell at index `index` of this chunk.
    pub fn cell(self, index: usize) -> Cell {
        Cell {
            x: self.cx * CHUNK_SIZE + (index % CHUNK_SIZE as usize) as i32,
            y: self.cy * CHUNK_SIZE + (index / CHUNK_SIZE as usize) as i32,
        }
    }

    /// The cells this chunk covers.
    pub fn cells(self) -> CellRect {
        let (x0, y0) = (self.cx * CHUNK_SIZE, self.cy * CHUNK_SIZE);
        CellRect { x0, y0, x1: x0 + CHUNK_SIZE - 1, y1: y0 + CHUNK_SIZE - 1 }
    }
}

impl Ord for ChunkKey {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.cy, self.cx).cmp(&(other.cy, other.cx))
    }
}

impl PartialOrd for ChunkKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A rectangle of cells, corners included: `x0 <= x1` and `y0 <= y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl CellRect {
    /// The rectangle with these two cells as opposite corners, in either order (a box dragged from either corner).
    pub fn from_corners(a: Cell, b: Cell) -> CellRect {
        CellRect { x0: a.x.min(b.x), y0: a.y.min(b.y), x1: a.x.max(b.x), y1: a.y.max(b.y) }
    }

    pub fn single(cell: Cell) -> CellRect {
        CellRect::from_corners(cell, cell)
    }

    pub fn width(self) -> u64 {
        (self.x1 as i64 - self.x0 as i64 + 1) as u64
    }

    pub fn height(self) -> u64 {
        (self.y1 as i64 - self.y0 as i64 + 1) as u64
    }

    pub fn area(self) -> u64 {
        self.width() * self.height()
    }

    pub fn contains(self, cell: Cell) -> bool {
        (self.x0..=self.x1).contains(&cell.x) && (self.y0..=self.y1).contains(&cell.y)
    }

    /// The cells both rectangles hold.
    pub fn intersect(self, other: CellRect) -> Option<CellRect> {
        let rect = CellRect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (rect.x0 <= rect.x1 && rect.y0 <= rect.y1).then_some(rect)
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: CellRect) -> CellRect {
        CellRect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    /// Whether a world can hold every cell of the rectangle.
    pub fn in_range(self) -> bool {
        Cell::new(self.x0, self.y0).in_range() && Cell::new(self.x1, self.y1).in_range()
    }

    pub(crate) fn check(self) -> Result<CellRect, Error> {
        Cell::new(self.x0, self.y0).check()?;
        Cell::new(self.x1, self.y1).check()?;
        Ok(self)
    }

    /// The chunks the rectangle touches.
    pub fn chunks(self) -> ChunkRange {
        let (a, _) = Cell::new(self.x0, self.y0).chunk();
        let (b, _) = Cell::new(self.x1, self.y1).chunk();
        ChunkRange { cx0: a.cx, cy0: a.cy, cx1: b.cx, cy1: b.cy }
    }
}

/// A rectangle of chunks, corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkRange {
    pub cx0: i32,
    pub cy0: i32,
    pub cx1: i32,
    pub cy1: i32,
}

impl ChunkRange {
    pub fn contains(self, key: ChunkKey) -> bool {
        (self.cx0..=self.cx1).contains(&key.cx) && (self.cy0..=self.cy1).contains(&key.cy)
    }

    /// Every chunk of the range in the stored order (row, then column).
    pub fn keys(self) -> impl Iterator<Item = ChunkKey> {
        (self.cy0..=self.cy1).flat_map(move |cy| (self.cx0..=self.cx1).map(move |cx| ChunkKey { cx, cy }))
    }

    pub fn count(self) -> u64 {
        (self.cx1 as i64 - self.cx0 as i64 + 1).max(0) as u64 * (self.cy1 as i64 - self.cy0 as i64 + 1).max(0) as u64
    }
}
