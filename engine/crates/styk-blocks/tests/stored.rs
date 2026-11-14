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
