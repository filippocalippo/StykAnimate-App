//! The packed form: a world as bytes, for handing a whole build from one thread to another without a number per cell in
//! text (a worker builds a world, the editor's session takes it in one call).
//!
//! Little-endian throughout:
//!
//! | Bytes | Holds |
//! | --- | --- |
//! | 0 .. 4 | `SBW1` |
//! | 4 .. 8 | `n`, the count of chunks (`u32`), at most `MAX_CHUNKS` |
//! | 8 .. 8 + 4n | each chunk's `cx`, `cy` (`i16` each), in the stored order (row, then column), none twice |
//! | 8 + 4n .. 8 + 8196n | each chunk's 4,096 cells (`u16` each), row-major, in the same order |
//!
//! Nothing else may follow. Reading refuses, with the grid's errors, a form of another length or kind, a chunk out of
//! order or outside the world, and a cell above the largest value the caller allows. A chunk stored all empty is dropped.

use crate::cell::ChunkKey;
use crate::world::{Chunk, World};
use crate::{CHUNK_CELLS, Error, MAX_CHUNKS, MAX_VALUE};
use std::sync::Arc;

/// The first four bytes of the packed form.
pub const PACKED_MAGIC: [u8; 4] = *b"SBW1";

/// Bytes of the packed form of a world of `chunks` chunks.
pub const fn packed_len(chunks: usize) -> usize {
    8 + chunks * (4 + CHUNK_CELLS * 2)
}

impl World {
    /// The world in the packed form.
    pub fn to_packed(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(packed_len(self.chunk_count()));
        out.extend_from_slice(&PACKED_MAGIC);
        out.extend_from_slice(&(self.chunk_count() as u32).to_le_bytes());
        for (key, _) in self.chunks() {
            // Chunk coordinates lie within ±1,024: an `i16` holds them.
            out.extend_from_slice(&(key.cx as i16).to_le_bytes());
            out.extend_from_slice(&(key.cy as i16).to_le_bytes());
        }
        for (_, chunk) in self.chunks() {
            for &value in chunk.cells() {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out
    }

    /// Reads the packed form. `max_value` is the largest cell value allowed (at most `MAX_VALUE`).
    pub fn from_packed(bytes: &[u8], max_value: u16) -> Result<World, Error> {
        let malformed = |what: &'static str, index: usize| Error::Stored { what, index };
        if bytes.len() < 8 || bytes[..4] != PACKED_MAGIC {
            return Err(malformed("the packed form does not start with SBW1 and a count", 0));
        }
        let count = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        if count > MAX_CHUNKS {
            return Err(Error::TooManyChunks { limit: MAX_CHUNKS });
        }
        if bytes.len() != packed_len(count) {
            return Err(malformed("the packed form is not as long as its count of chunks says", bytes.len()));
        }
        let max_value = max_value.min(MAX_VALUE);
        let keys = &bytes[8..8 + 4 * count];
        let cells = &bytes[8 + 4 * count..];
        let mut chunks = Vec::with_capacity(count);
        let mut last: Option<ChunkKey> = None;
        for index in 0..count {
            let at = &keys[index * 4..index * 4 + 4];
            let key = ChunkKey::new(i16::from_le_bytes([at[0], at[1]]) as i32, i16::from_le_bytes([at[2], at[3]]) as i32).check()?;
            if last.is_some_and(|last| last >= key) {
                return Err(malformed("chunks are out of order (row, then column) or listed twice", index));
            }
            last = Some(key);
            let mut array = [0u16; CHUNK_CELLS];
            let stored = &cells[index * CHUNK_CELLS * 2..(index + 1) * CHUNK_CELLS * 2];
            for (cell, pair) in array.iter_mut().zip(stored.chunks_exact(2)) {
                let value = u16::from_le_bytes([pair[0], pair[1]]);
                if value > max_value {
                    return Err(Error::ValueOutOfRange { value: value as u32, max: max_value });
                }
                *cell = value;
            }
            let chunk = Chunk::from_cells(array);
            if chunk.filled() > 0 {
                chunks.push((key, Arc::new(chunk)));
            }
        }
        Ok(World::from_sorted(chunks))
    }
}
