//! The stored form: the plain arrays a document holds for a world,
//! `{at: [cx0, cy0, cx1, cy1, …], cells: [[4096 numbers], …]}`, chunks sorted by row then column.
//!
//! Reading it is three steps that a caller can also take one at a time: [`stored_keys`] reads `at`,
//! [`Chunk::from_stored`] reads one chunk's numbers, and [`World::from_chunks`] puts chunks together. A reader that keeps
//! the chunks it read by the array they came from (the document loader) reads a chunk that several worlds share once.

use crate::cell::ChunkKey;
use crate::world::{Chunk, World};
use crate::{CHUNK_CELLS, Error, MAX_CHUNKS, MAX_VALUE};
use std::sync::Arc;

/// A world as the document stores it. `cells[i]` is the chunk at `at[2i], at[2i + 1]`, row-major. The chunks are the
/// world's own (shared), so writing them out copies nothing until they are turned into the document's numbers.
#[derive(Clone, Debug)]
pub struct Stored {
    pub at: Vec<i32>,
    pub cells: Vec<Arc<Chunk>>,
}

/// The chunk coordinates of a stored world's `at`, in order. Refuses an odd count of numbers, more than `MAX_CHUNKS`
/// chunks, a coordinate that is not a whole number or lies outside the world, and chunks out of order or listed twice.
pub fn stored_keys(at: impl IntoIterator<Item = f64>) -> Result<Vec<ChunkKey>, Error> {
    let at: Vec<f64> = at.into_iter().collect();
    if !at.len().is_multiple_of(2) {
        return Err(Error::Stored { what: "at holds an odd count of numbers", index: at.len() });
    }
    let count = at.len() / 2;
    if count > MAX_CHUNKS {
        return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
    }
    let mut keys = Vec::with_capacity(count);
    for (index, pair) in at.as_chunks::<2>().0.iter().enumerate() {
        let whole = |v: f64| v.fract() == 0.0 && v.abs() < 1e9;
        if !whole(pair[0]) || !whole(pair[1]) {
            return Err(Error::Stored { what: "a chunk coordinate is not a whole number", index: index * 2 });
        }
        let key = ChunkKey::new(pair[0] as i32, pair[1] as i32).check()?;
        if keys.last().is_some_and(|last: &ChunkKey| *last >= key) {
            return Err(Error::Stored { what: "chunks are out of order (row, then column) or listed twice", index });
        }
        keys.push(key);
    }
    Ok(keys)
}

impl Chunk {
    /// One chunk of the stored form: exactly 4,096 whole numbers from 0 to `max_value` (at most `MAX_VALUE`), row-major.
    /// `index` names the chunk in an error.
    pub fn from_stored(list: impl IntoIterator<Item = f64>, max_value: u16, index: usize) -> Result<Chunk, Error> {
        let max_value = max_value.min(MAX_VALUE);
        let mut array = [0u16; CHUNK_CELLS];
        let mut len = 0usize;
        for value in list {
            if len == CHUNK_CELLS {
                return Err(Error::Stored { what: "a chunk holds more than 4096 cells", index });
            }
            if value.fract() != 0.0 || !(0.0..=max_value as f64).contains(&value) {
                if value.fract() == 0.0 && value > max_value as f64 {
                    return Err(Error::ValueOutOfRange { value: value.min(u32::MAX as f64) as u32, max: max_value });
                }
                return Err(Error::Stored { what: "a cell is not a whole number from 0 up", index });
            }
            array[len] = value as u16;
            len += 1;
        }
        if len != CHUNK_CELLS {
            return Err(Error::Stored { what: "a chunk holds fewer than 4096 cells", index });
        }
        Ok(Chunk::from_cells(array))
    }
}

impl World {
    pub fn to_stored(&self) -> Stored {
        Stored {
            at: self.chunks.iter().flat_map(|(key, _)| [key.cx, key.cy]).collect(),
            cells: self.chunks.iter().map(|(_, chunk)| chunk.clone()).collect(),
        }
    }

    /// A world of these chunks, which keep their identity (a chunk another world holds stays shared). Refuses chunks
    /// out of order or listed twice, a key outside the world and more than `MAX_CHUNKS` chunks; a chunk that is all
    /// empty is dropped.
    pub fn from_chunks(chunks: impl IntoIterator<Item = (ChunkKey, Arc<Chunk>)>) -> Result<World, Error> {
        let mut kept: Vec<(ChunkKey, Arc<Chunk>)> = Vec::new();
        let mut last: Option<ChunkKey> = None;
        for (index, (key, chunk)) in chunks.into_iter().enumerate() {
            key.check()?;
            if last.is_some_and(|last| last >= key) {
                return Err(Error::Stored { what: "chunks are out of order (row, then column) or listed twice", index });
            }
            last = Some(key);
            if index >= MAX_CHUNKS {
                return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
            }
            if chunk.filled() > 0 {
                kept.push((key, chunk));
            }
        }
        Ok(World::from_sorted(kept))
    }

    /// Reads the stored form. `max_value` is the largest cell value allowed (the palette's length, at most
    /// `MAX_VALUE`). Refuses, with an error naming the limit, coordinates that are not whole numbers or lie outside the
    /// world, chunks out of order or listed twice, more than `MAX_CHUNKS` chunks, a chunk that does not hold 4,096
    /// cells, and cell values that are not whole numbers from 0 to `max_value`. A chunk stored all empty is dropped.
    pub fn from_stored<C, R>(at: impl IntoIterator<Item = f64>, cells: C, max_value: u16) -> Result<World, Error>
    where
        C: IntoIterator<Item = R>,
        R: IntoIterator<Item = f64>,
    {
        let keys = stored_keys(at)?;
        let count = keys.len();
        let mut chunks = Vec::with_capacity(count);
        let mut lists = cells.into_iter();
        for (index, key) in keys.into_iter().enumerate() {
            let Some(list) = lists.next() else {
                return Err(Error::Stored { what: "fewer chunks of cells than chunks in at", index });
            };
            chunks.push((key, Arc::new(Chunk::from_stored(list, max_value, index)?)));
        }
        if lists.next().is_some() {
            return Err(Error::Stored { what: "more chunks of cells than chunks in at", index: count });
        }
        World::from_chunks(chunks)
    }
}
