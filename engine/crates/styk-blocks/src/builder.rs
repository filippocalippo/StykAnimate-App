//! Making a whole world at once (bringing in a build): runs, rows or whole chunks written into unshared chunks, the
//! limits checked as they are pushed, and the world made once at the end.

use crate::cell::{Cell, ChunkKey};
use crate::world::{Chunk, World};
use crate::{CHUNK_CELLS, CHUNK_SIZE, Error, MAX_CHUNKS, check_value};
use std::collections::HashMap;
use std::sync::Arc;

/// Builds a world. A later push overwrites an earlier one where they meet; pushing 0 clears.
#[derive(Default)]
pub struct Builder {
    chunks: Vec<(ChunkKey, Box<Chunk>)>,
    index: HashMap<ChunkKey, usize>,
}

impl Builder {
    pub fn new() -> Builder {
        Builder::default()
    }

    /// Chunks made so far (some may be empty again; they are dropped at the end).
    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    fn chunk(&mut self, key: ChunkKey) -> Result<&mut Chunk, Error> {
        let i = match self.index.get(&key) {
            Some(&i) => i,
            None => {
                key.check()?;
                if self.chunks.len() >= MAX_CHUNKS {
                    return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
                }
                self.chunks.push((key, Box::new(Chunk::empty())));
                self.index.insert(key, self.chunks.len() - 1);
                self.chunks.len() - 1
            }
        };
        Ok(&mut self.chunks[i].1)
    }

    pub fn set(&mut self, cell: Cell, value: u16) -> Result<(), Error> {
        self.push_run(cell, 1, value)
    }

    /// `len` cells of one value, from `start` to the right.
    pub fn push_run(&mut self, start: Cell, len: u32, value: u16) -> Result<(), Error> {
        check_value(value)?;
        self.rows(
            start,
            len,
            |_, _| value != 0,
            |chunk, base, from, to| {
                for i in 0..to - from {
                    chunk.set(base + i, value);
                }
            },
        )
    }

    /// A row of cells from `start` to the right, one value each.
    pub fn push_row(&mut self, start: Cell, values: &[u16]) -> Result<(), Error> {
        for &value in values {
            check_value(value)?;
        }
        let nonzero = |from: usize, to: usize| values[from..to].iter().any(|&v| v != 0);
        self.rows(start, values.len() as u32, nonzero, |chunk, base, from, to| {
            for (i, &value) in values[from..to].iter().enumerate() {
                chunk.set(base + i, value);
            }
        })
    }

    /// A whole chunk, row-major (4,096 values), replacing what was pushed there before.
    pub fn push_chunk(&mut self, key: ChunkKey, cells: &[u16; CHUNK_CELLS]) -> Result<(), Error> {
        for &value in cells {
            check_value(value)?;
        }
        if !self.index.contains_key(&key) && cells.iter().all(|&v| v == 0) {
            return Ok(());
        }
        *self.chunk(key)? = Chunk::from_cells(*cells);
        Ok(())
    }

    /// Splits a row of `len` cells at chunk borders and calls `write(chunk, first index in the chunk, from, to)` for
    /// the part `from .. to` of the row in each chunk. Where there is no chunk yet and `nonzero(from, to)` says the
    /// part is all empty, no chunk is made.
    fn rows(
        &mut self,
        start: Cell,
        len: u32,
        nonzero: impl Fn(usize, usize) -> bool,
        mut write: impl FnMut(&mut Chunk, usize, usize, usize),
    ) -> Result<(), Error> {
        if len == 0 {
            return Ok(());
        }
        start.check()?;
        let end = start.x as i64 + len as i64 - 1;
        if end > crate::CELL_MAX as i64 {
            return Err(Error::CellOutOfRange { x: end, y: start.y as i64 });
        }
        let mut from = 0usize;
        while from < len as usize {
            let cell = Cell::new(start.x + from as i32, start.y);
            let (key, index) = cell.chunk();
            let room = (CHUNK_SIZE - cell.x.rem_euclid(CHUNK_SIZE)) as usize;
            let to = (from + room).min(len as usize);
            if self.index.contains_key(&key) || nonzero(from, to) {
                write(self.chunk(key)?, index, from, to);
            }
            from = to;
        }
        Ok(())
    }

    /// The world: empty chunks dropped, the rest sorted by row then column and shared from here on.
    pub fn finish(self) -> World {
        let mut chunks: Vec<(ChunkKey, Arc<Chunk>)> =
            self.chunks.into_iter().filter(|(_, c)| c.filled() > 0).map(|(k, c)| (k, Arc::from(c))).collect();
        chunks.sort_unstable_by_key(|(key, _)| *key);
        World::from_sorted(chunks)
    }
}
