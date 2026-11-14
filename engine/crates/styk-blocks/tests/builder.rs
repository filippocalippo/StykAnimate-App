//! Building a world at once.

use crate::{cell, world_of};
use styk_blocks::*;

#[test]
fn runs_rows_and_chunks_make_the_same_world_as_cell_edits() {
    let mut builder = Builder::new();
    builder.push_run(cell(-70, -1), 140, 3).unwrap(); // across four chunks
    builder.push_row(cell(-2, 5), &[1, 0, 2, 0, 0]).unwrap();
    let mut chunk = [0u16; CHUNK_CELLS];
    chunk[0] = 4;
    chunk[4095] = 5;
    builder.push_chunk(ChunkKey::new(3, -2), &chunk).unwrap();
    builder.set(cell(-70, -1), 6).unwrap(); // a later push overwrites
    let built = builder.finish();

    let mut cells: Vec<(i32, i32, u16)> = (-70..70).map(|x| (x, -1, 3)).collect();
    cells.extend([(-2, 5, 1), (0, 5, 2), (192, -128, 4), (255, -65, 5), (-70, -1, 6)]);
    assert_eq!(built, world_of(&cells));
    let keys: Vec<ChunkKey> = built.chunks().map(|(k, _)| k).collect();
    assert_eq!(
        keys,
        [(3, -2), (-2, -1), (-1, -1), (0, -1), (1, -1), (-1, 0), (0, 0)].map(|(cx, cy)| ChunkKey::new(cx, cy))
    );
}

#[test]
fn empty_pushes_make_no_chunks() {
    let mut builder = Builder::new();
    builder.push_run(cell(0, 0), 500, 0).unwrap();
    builder.push_row(cell(1000, 1000), &[0; 300]).unwrap();
    builder.push_chunk(ChunkKey::new(5, 5), &[0; CHUNK_CELLS]).unwrap();
    assert_eq!(builder.chunk_count(), 0);
    builder.set(cell(1, 1), 2).unwrap();
    builder.set(cell(1, 1), 0).unwrap();
    assert_eq!(builder.chunk_count(), 1);
    assert!(builder.finish().is_empty(), "a chunk cleared again is dropped");
}

#[test]
fn the_builder_checks_the_limits() {
    let mut builder = Builder::new();
    assert_eq!(
        builder.push_run(cell(CELL_MAX - 1, 0), 3, 1),
        Err(Error::CellOutOfRange { x: CELL_MAX as i64 + 1, y: 0 })
    );
    assert_eq!(builder.set(cell(0, CELL_MIN - 1), 1), Err(Error::CellOutOfRange { x: 0, y: CELL_MIN as i64 - 1 }));
    assert_eq!(builder.push_row(cell(0, 0), &[1, 4096]), Err(Error::ValueOutOfRange { value: 4096, max: MAX_VALUE }));
    assert_eq!(
        builder.push_chunk(ChunkKey::new(CHUNK_LIMIT, 0), &[1; CHUNK_CELLS]),
        Err(Error::ChunkOutOfRange { cx: CHUNK_LIMIT as i64, cy: 0 })
    );
    assert_eq!(builder.chunk_count(), 0, "nothing of a refused push is kept");
    for i in 0..MAX_CHUNKS as i32 {
        builder.set(cell(i * 64 - 32 * 1024, 0), 1).unwrap();
    }
    assert_eq!(builder.set(cell(0, 64), 1), Err(Error::TooManyChunks { limit: MAX_CHUNKS }));
    assert_eq!(builder.finish().chunk_count(), MAX_CHUNKS);
}
