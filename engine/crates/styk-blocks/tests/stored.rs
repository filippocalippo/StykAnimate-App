//! The stored form: the arrays a document holds, and what it refuses.

use crate::{cell, world_of};
use std::sync::Arc;
use styk_blocks::*;

fn numbers(chunk: &Chunk) -> Vec<f64> {
    chunk.cells().iter().map(|&v| v as f64).collect()
}

fn read(at: &[f64], cells: &[Vec<f64>]) -> Result<World, Error> {
    World::from_stored(at.iter().copied(), cells.iter().map(|c| c.iter().copied()), MAX_VALUE)
}

#[test]
fn a_world_round_trips_through_its_stored_form() {
    let world = world_of(&[(5, -70, 1), (-1, -1, 2), (64, -1, 3), (-65, 0, MAX_VALUE)]);
    let stored = world.to_stored();
    assert_eq!(stored.at, [0, -2, -1, -1, 1, -1, -2, 0], "sorted by row, then column");
    for ((_, chunk), shared) in world.chunks().zip(&stored.cells) {
        assert!(Arc::ptr_eq(chunk, shared), "the stored form hands out the world's own chunks");
    }
    let at: Vec<f64> = stored.at.iter().map(|&v| v as f64).collect();
    let cells: Vec<Vec<f64>> = stored.cells.iter().map(|c| numbers(c)).collect();
    assert_eq!(read(&at, &cells).unwrap(), world);
    assert_eq!(read(&[], &[]).unwrap(), World::new());
}

#[test]
fn a_chunk_stored_empty_is_dropped() {
    let mut cells = vec![vec![0.0; CHUNK_CELLS], vec![0.0; CHUNK_CELLS]];
    cells[1][7] = 2.0;
    let world = read(&[0.0, 0.0, 1.0, 0.0], &cells).unwrap();
    assert_eq!(world.chunk_count(), 1);
    assert_eq!(world.get(cell(64 + 7, 0)), 2);
}

#[test]
fn a_stored_world_that_breaks_a_limit_is_refused_with_the_limit_named() {
    let one = vec![vec![1.0; CHUNK_CELLS]];
    let stored = |what: &'static str, index: usize| Err(Error::Stored { what, index });
    assert_eq!(read(&[0.0], &one), stored("at holds an odd count of numbers", 1));
    assert_eq!(read(&[0.5, 0.0], &one), stored("a chunk coordinate is not a whole number", 0));
    assert_eq!(read(&[f64::NAN, 0.0], &one), stored("a chunk coordinate is not a whole number", 0));
    assert_eq!(read(&[1024.0, 0.0], &one), Err(Error::ChunkOutOfRange { cx: 1024, cy: 0 }));
    assert_eq!(read(&[0.0, -1025.0], &one), Err(Error::ChunkOutOfRange { cx: 0, cy: -1025 }));
    let two = vec![vec![1.0; CHUNK_CELLS], vec![1.0; CHUNK_CELLS]];
    let unsorted = stored("chunks are out of order (row, then column) or listed twice", 1);
    assert_eq!(read(&[0.0, 1.0, 5.0, 0.0], &two), unsorted);
    assert_eq!(read(&[3.0, 2.0, 3.0, 2.0], &two), unsorted);
    assert_eq!(read(&[0.0, 0.0, 1.0, 0.0], &one), stored("fewer chunks of cells than chunks in at", 1));
    assert_eq!(read(&[0.0, 0.0], &two), stored("more chunks of cells than chunks in at", 1));
    assert_eq!(read(&[0.0, 0.0], &[vec![1.0; 4095]]), stored("a chunk holds fewer than 4096 cells", 0));
    assert_eq!(read(&[0.0, 0.0], &[vec![1.0; 4097]]), stored("a chunk holds more than 4096 cells", 0));
    let mut odd = vec![0.0; CHUNK_CELLS];
    odd[9] = 1.5;
    assert_eq!(read(&[0.0, 0.0], &[odd]), stored("a cell is not a whole number from 0 up", 0));
    let mut negative = vec![0.0; CHUNK_CELLS];
    negative[9] = -1.0;
    assert_eq!(read(&[0.0, 0.0], &[negative]), stored("a cell is not a whole number from 0 up", 0));
    let mut high = vec![0.0; CHUNK_CELLS];
    high[9] = 4096.0;
    assert_eq!(read(&[0.0, 0.0], &[high.clone()]), Err(Error::ValueOutOfRange { value: 4096, max: MAX_VALUE }));
    high[9] = 12.0;
    let palette = World::from_stored([0.0, 0.0], [high.iter().copied()], 11);
    assert_eq!(palette, Err(Error::ValueOutOfRange { value: 12, max: 11 }), "a value past the palette");
    let at: Vec<f64> = (0..=MAX_CHUNKS as i32).flat_map(|i| [(i % 32) as f64, (i / 32) as f64]).collect();
    let many = vec![vec![1.0; CHUNK_CELLS]; MAX_CHUNKS + 1];
    assert_eq!(read(&at, &many), Err(Error::TooManyChunks { limit: MAX_CHUNKS }));
}

#[test]
fn a_world_put_together_from_chunks_read_one_at_a_time_shares_them() {
    // The document loader reads each stored chunk once, by the array it came from, and puts each world together from the
    // chunks it already holds: two worlds that store the same array hold the same chunk.
    let mut cells = vec![0.0; CHUNK_CELLS];
    cells[3] = 7.0;
    let chunk = Arc::new(Chunk::from_stored(cells.iter().copied(), MAX_VALUE, 0).unwrap());
    let keys = stored_keys([0.0, 0.0, 2.0, 0.0]).unwrap();
    let a = World::from_chunks(keys.iter().map(|&key| (key, chunk.clone()))).unwrap();
    let b = World::from_chunks([(keys[1], chunk.clone())]).unwrap();
    assert_eq!(a.get(cell(3, 0)), 7);
    assert_eq!(a.get(cell(128 + 3, 0)), 7);
    assert!(Arc::ptr_eq(a.chunk(keys[1]).unwrap(), b.chunk(keys[1]).unwrap()), "one chunk for both worlds");
    let empty = Arc::new(Chunk::from_stored(std::iter::repeat_n(0.0, CHUNK_CELLS), MAX_VALUE, 0).unwrap());
    assert_eq!(World::from_chunks([(keys[0], empty)]).unwrap().chunk_count(), 0, "an empty chunk is dropped");
    let unsorted = Err(Error::Stored { what: "chunks are out of order (row, then column) or listed twice", index: 1 });
    assert_eq!(World::from_chunks([(keys[1], chunk.clone()), (keys[0], chunk.clone())]), unsorted);
    assert_eq!(World::from_chunks([(ChunkKey::new(0, 1024), chunk.clone())]), Err(Error::ChunkOutOfRange { cx: 0, cy: 1024 }));
    assert_eq!(Chunk::from_stored(cells.iter().copied(), 6, 4), Err(Error::ValueOutOfRange { value: 7, max: 6 }));
    assert_eq!(stored_keys([0.0]), Err(Error::Stored { what: "at holds an odd count of numbers", index: 1 }));
}

#[test]
fn a_world_round_trips_through_its_packed_form() {
    let world = world_of(&[(5, -70, 1), (-1, -1, 2), (64, -1, 3), (-65_536, 65_535, MAX_VALUE)]);
    let packed = world.to_packed();
    assert_eq!(packed.len(), packed_len(4));
    assert_eq!(&packed[..4], &PACKED_MAGIC);
    assert_eq!(World::from_packed(&packed, MAX_VALUE).unwrap(), world);
    assert_eq!(World::from_packed(&World::new().to_packed(), MAX_VALUE).unwrap(), World::new());
}

#[test]
fn a_packed_world_that_breaks_a_limit_is_refused() {
    let world = world_of(&[(0, 0, 1), (64, 0, 3)]);
    let packed = world.to_packed();
    let stored = |what| Error::Stored { what, index: 0 };
    let mut magic = packed.clone();
    magic[0] = b'X';
    assert_eq!(World::from_packed(&magic, MAX_VALUE).unwrap_err(), stored("the packed form does not start with SBW1 and a count"));
    assert!(matches!(World::from_packed(&packed[..packed.len() - 1], MAX_VALUE), Err(Error::Stored { .. })), "one byte short");
    let mut long = packed.clone();
    long.push(0);
    assert!(matches!(World::from_packed(&long, MAX_VALUE), Err(Error::Stored { .. })), "one byte over");
    let mut many = packed.clone();
    many[4..8].copy_from_slice(&(MAX_CHUNKS as u32 + 1).to_le_bytes());
    assert_eq!(World::from_packed(&many, MAX_VALUE).unwrap_err(), Error::TooManyChunks { limit: MAX_CHUNKS });
    let mut order = packed.clone();
    order.swap(8, 12);
    assert!(matches!(World::from_packed(&order, MAX_VALUE), Err(Error::Stored { what: "chunks are out of order (row, then column) or listed twice", index: 1 })));
    let mut outside = packed.clone();
    outside[8..10].copy_from_slice(&2000i16.to_le_bytes());
    assert_eq!(World::from_packed(&outside, MAX_VALUE).unwrap_err(), Error::ChunkOutOfRange { cx: 2000, cy: 0 });
    assert_eq!(World::from_packed(&packed, 2).unwrap_err(), Error::ValueOutOfRange { value: 3, max: 2 }, "a value beyond the palette");
    // A chunk packed all empty is dropped.
    let mut empty = World::new().to_packed();
    empty[4..8].copy_from_slice(&1u32.to_le_bytes());
    empty.extend_from_slice(&[0; 4]);
    empty.extend_from_slice(&[0; CHUNK_CELLS * 2]);
    assert_eq!(World::from_packed(&empty, MAX_VALUE).unwrap().chunk_count(), 0);
}
