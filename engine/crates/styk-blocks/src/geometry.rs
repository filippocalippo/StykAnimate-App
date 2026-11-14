//! Where cells are in scene space: every caller (the pointer, drawing, culling, effects) maps through these, so they
//! agree to the unit.

use crate::cell::{Cell, CellRect, ChunkKey, ChunkRange};
use crate::{CELL_MAX, CELL_MIN, CHUNK_SIZE, Error, MAX_CELL_SIZE, MIN_CELL_SIZE};

/// A rectangle in scene units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A layer's grid: square cells of `cell` scene units, cell (0, 0) with its top-left corner at the origin. Cell
/// `(i, j)` covers `[ox + i·cell, ox + (i+1)·cell)` across and the same down: a point on a border belongs to the cell
/// right of it (below it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    cell: i32,
    origin_x: i32,
    origin_y: i32,
}

/// Steps a segment walk may take: more than any segment with both ends in the world.
const MAX_WALK: u64 = 1 << 21;

impl Grid {
    pub fn new(cell: i32, origin_x: i32, origin_y: i32) -> Result<Grid, Error> {
        if !(MIN_CELL_SIZE..=MAX_CELL_SIZE).contains(&cell) {
            return Err(Error::CellSizeOutOfRange { cell: cell as i64 });
        }
        Ok(Grid { cell, origin_x, origin_y })
    }

    pub fn cell_size(&self) -> i32 {
        self.cell
    }

    pub fn origin(&self) -> (i32, i32) {
        (self.origin_x, self.origin_y)
    }

    /// The cell index along one axis: the largest `k` with `origin + k·cell <= v`, exact for every finite `v`
    /// (the division's rounding is corrected against the exact border). `None` beyond `i32`.
    fn axis(&self, v: f64, origin: i32) -> Option<i32> {
        if !v.is_finite() {
            return None;
        }
        let cell = self.cell as f64;
        let mut k = ((v - origin as f64) / cell).floor();
        if k.abs() > (1u64 << 40) as f64 {
            return None;
        }
        // Borders are integers below 2⁵³, so `origin + k·cell` is exact and the comparisons are too.
        let border = |k: f64| origin as f64 + k * cell;
        while border(k) > v {
            k -= 1.0;
        }
        while border(k + 1.0) <= v {
            k += 1.0;
        }
        (k >= i32::MIN as f64 && k <= i32::MAX as f64).then_some(k as i32)
    }

    /// The cell holding a scene point. It may lie outside the world ([`Cell::in_range`]); `None` for a point that is not
    /// finite or is beyond any cell coordinate.
    pub fn cell_at(&self, x: f64, y: f64) -> Option<Cell> {
        Some(Cell::new(self.axis(x, self.origin_x)?, self.axis(y, self.origin_y)?))
    }

    /// The square a cell covers, in scene units.
    pub fn cell_rect(&self, cell: Cell) -> Rect {
        let size = self.cell as f64;
        Rect {
            x: self.origin_x as f64 + cell.x as f64 * size,
            y: self.origin_y as f64 + cell.y as f64 * size,
            w: size,
            h: size,
        }
    }

    /// The square a chunk covers, in scene units.
    pub fn chunk_rect(&self, key: ChunkKey) -> Rect {
        let corner = self.cell_rect(Cell::new(key.cx * CHUNK_SIZE, key.cy * CHUNK_SIZE));
        let size = (self.cell * CHUNK_SIZE) as f64;
        Rect { w: size, h: size, ..corner }
    }

    /// The cells of the world whose squares meet a scene rectangle (its edges included), or `None` when it misses the
    /// world or is not finite.
    pub fn cells_in(&self, rect: Rect) -> Option<CellRect> {
        let (x0, x1) = if rect.w < 0.0 { (rect.x + rect.w, rect.x) } else { (rect.x, rect.x + rect.w) };
        let (y0, y1) = if rect.h < 0.0 { (rect.y + rect.h, rect.y) } else { (rect.y, rect.y + rect.h) };
        let clamp = |v: f64, origin: i32| -> Option<i64> {
            if v.is_nan() {
                return None;
            }
            if v == f64::INFINITY {
                return Some(i64::MAX);
            }
            if v == f64::NEG_INFINITY {
                return Some(i64::MIN);
            }
            Some(self.axis(v, origin).map_or(if v > 0.0 { i64::MAX } else { i64::MIN }, |k| k as i64))
        };
        let (cx0, cx1) = (clamp(x0, self.origin_x)?, clamp(x1, self.origin_x)?);
        let (cy0, cy1) = (clamp(y0, self.origin_y)?, clamp(y1, self.origin_y)?);
        let (lo, hi) = (CELL_MIN as i64, CELL_MAX as i64);
        if cx1 < lo || cy1 < lo || cx0 > hi || cy0 > hi {
            return None;
        }
        Some(CellRect {
            x0: cx0.clamp(lo, hi) as i32,
            y0: cy0.clamp(lo, hi) as i32,
            x1: cx1.clamp(lo, hi) as i32,
            y1: cy1.clamp(lo, hi) as i32,
        })
    }

    /// The chunks of the world a scene rectangle touches (what a view must draw or cull against).
    pub fn chunks_in(&self, rect: Rect) -> Option<ChunkRange> {
        self.cells_in(rect).map(CellRect::chunks)
    }

    /// The cells a straight segment between two scene points passes through, from the first point's cell to the
    /// second's, each step to a side neighbour (no holes, no diagonal-only joins). Where the segment crosses a cell
    /// corner exactly it steps across first, then down. Both ends must lie in the world.
    pub fn segment_cells(&self, a: (f64, f64), b: (f64, f64)) -> Result<Vec<Cell>, Error> {
        let start = self.point_cell(a)?;
        let end = self.point_cell(b)?;
        let (nx, ny) = ((end.x - start.x).unsigned_abs() as u64, (end.y - start.y).unsigned_abs() as u64);
        debug_assert!(nx + ny < MAX_WALK);
        let (sx, sy) = ((end.x - start.x).signum(), (end.y - start.y).signum());
        let size = self.cell as f64;
        // The segment's parameter (0 at a, 1 at b) at the next border crossed on each axis, and between borders.
        let first = |s: i32, at: i32, origin: i32, from: f64, d: f64| -> (f64, f64) {
            if s == 0 {
                return (f64::INFINITY, f64::INFINITY);
            }
            let border = origin as f64 + (if s > 0 { at as f64 + 1.0 } else { at as f64 }) * size;
            ((border - from) / d, size / d.abs())
        };
        let (mut tx, dtx) = first(sx, start.x, self.origin_x, a.0, b.0 - a.0);
        let (mut ty, dty) = first(sy, start.y, self.origin_y, a.1, b.1 - a.1);
        let mut cells = Vec::with_capacity((nx + ny + 1) as usize);
        let mut cell = start;
        cells.push(cell);
        let (mut rx, mut ry) = (nx, ny);
        while rx + ry > 0 {
            if rx > 0 && (ry == 0 || tx <= ty) {
                cell.x += sx;
                rx -= 1;
                tx += dtx;
            } else {
                cell.y += sy;
                ry -= 1;
                ty += dty;
            }
            cells.push(cell);
        }
        Ok(cells)
    }

    /// The cells along a path of scene points joined by straight segments, each cell once per visit (a joint between
    /// two segments is not repeated). One point gives its cell.
    pub fn path_cells(&self, points: &[(f64, f64)]) -> Result<Vec<Cell>, Error> {
        match points {
            [] => Ok(Vec::new()),
            [point] => Ok(vec![self.point_cell(*point)?]),
            _ => {
                let mut cells = Vec::new();
                for pair in points.windows(2) {
                    let segment = self.segment_cells(pair[0], pair[1])?;
                    let skip = usize::from(cells.last() == segment.first());
                    cells.extend_from_slice(&segment[skip..]);
                }
                Ok(cells)
            }
        }
    }

    fn point_cell(&self, (x, y): (f64, f64)) -> Result<Cell, Error> {
        match self.cell_at(x, y) {
            Some(cell) => cell.check(),
            None => Err(Error::CellOutOfRange {
                x: if x.is_finite() { (x / self.cell as f64) as i64 } else { i64::MAX },
                y: if y.is_finite() { (y / self.cell as f64) as i64 } else { i64::MAX },
            }),
        }
    }
}
