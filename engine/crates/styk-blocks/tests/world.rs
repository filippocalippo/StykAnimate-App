//! The world: cells and chunks, negative coordinates, sharing, reading, limits, applying and merging edits.

use crate::{assert_refused, cell, edited, world_of};
use std::sync::Arc;
use styk_blocks::*;

#[test]
fn a_cell_maps_to_its_chunk_exactly_on_both_sides_of_zero() {
    assert_eq!(cell(0, 0).chunk(), (ChunkKey::new(0, 0), 0));
    assert_eq!(cell(63, 63).chunk(), (ChunkKey::new(0, 0), 4095));
    assert_eq!(cell(64, 0).chunk(), (ChunkKey::new(1, 0), 0));
    assert_eq!(cell(-1, -1).chunk(), (ChunkKey::new(-1, -1), 4095));
    assert_eq!(cell(-64, -64).chunk(), (ChunkKey::new(-1, -1), 0));
    assert_eq!(cell(-65, 3).chunk(), (ChunkKey::new(-2, 0), 3 * 64 + 63));
    for (x, y) in [(-1, -1), (-64, 5), (-65, -129), (63, 64), (CELL_MIN, CELL_MAX), (CELL_MAX, CELL_MIN)] {
        let (key, index) = cell(x, y).chunk();
        assert_eq!(key.cell(index), cell(x, y));
        assert!(key.cells().contains(cell(x, y)));
    }
}

#[test]
fn chunks_are_kept_by_row_then_column() {
    let world = world_of(&[(100, -100, 1), (-100, -100, 2), (0, 0, 3), (-1, 0, 4), (5, -100, 5), (-5, 70, 6)]);
    let keys: Vec<ChunkKey> = world.chunks().map(|(k, _)| k).collect();
    assert_eq!(keys, [(-2, -2), (0, -2), (1, -2), (-1, 0), (0, 0), (-1, 1)].map(|(cx, cy)| ChunkKey::new(cx, cy)));
    assert_eq!(world.chunk_count(), 6);
    assert_eq!(world.filled(), 6);
    assert_eq!(world.get(cell(-1, 0)), 4);
    assert_eq!(world.get(cell(-5, 70)), 6);
    assert_eq!(world.get(cell(-6, 70)), 0);
    assert_eq!(world.get(cell(i32::MIN, i32::MAX)), 0, "a cell outside the world reads empty");
}

#[test]
fn a_clone_shares_every_chunk_and_an_edit_copies_only_the_one_it_changes() {
    let world = world_of(&[(0, 0, 1), (64, 0, 2), (-1, -1, 3)]);
    let copy = world.clone();
    for ((_, a), (_, b)) in world.chunks().zip(copy.chunks()) {
        assert!(Arc::ptr_eq(a, b));
    }
    let (changed, edit) = edited(&copy, |w| w.set_cell(cell(65, 1), 7));
    assert_eq!(edit.changes.len(), 1);
    assert_eq!(edit.changes[0].key, ChunkKey::new(1, 0));
    assert_eq!(edit.cells_changed(), 1);
    assert_eq!(world.get(cell(65, 1)), 0, "the original is untouched");
    assert_eq!(changed.get(cell(65, 1)), 7);
}

#[test]
fn a_chunk_that_becomes_empty_is_dropped() {
    let world = world_of(&[(3, 3, 1), (70, 3, 2)]);
    let (cleared, edit) = edited(&world, |w| w.set_cell(cell(3, 3), 0));
    assert_eq!(cleared.chunk_count(), 1);
    assert!(cleared.chunk(ChunkKey::new(0, 0)).is_none());
    assert!(edit.changes[0].after.is_none());
}

#[test]
fn an_edit_that_changes_nothing_keeps_every_chunk() {
    let world = world_of(&[(3, 3, 1)]);
    let key = ChunkKey::new(0, 0);
    let (same, edit) = edited(&world, |w| w.set_cell(cell(3, 3), 1));
    assert!(edit.is_empty());
    assert!(Arc::ptr_eq(same.chunk(key).unwrap(), world.chunk(key).unwrap()));
    // Cleared and written back within one edit (a move onto itself): still the old chunk.
    let (back, edit) = edited(&world, |w| {
        w.move_rect(Move { from: CellRect::single(cell(3, 3)), dx: 0, dy: 0, copy: false, overlay: Overlay::Blocks, flip: Flip::default() })
    });
    assert!(edit.is_empty());
    assert!(Arc::ptr_eq(back.chunk(key).unwrap(), world.chunk(key).unwrap()));
}

#[test]
fn worlds_compare_by_their_cells() {
    let a = world_of(&[(1, 1, 1), (-200, 9, 2)]);
    let b = world_of(&[(-200, 9, 2), (1, 1, 1)]);
    assert_eq!(a, b, "the same cells made separately");
    assert_ne!(a, world_of(&[(1, 1, 1)]));
    assert_eq!(World::new(), world_of(&[(1, 1, 0)]));
}

#[test]
fn a_rectangle_reads_across_chunk_borders_and_zero() {
    let world = world_of(&[(-1, -1, 1), (0, -1, 2), (-1, 0, 3), (0, 0, 4), (63, 0, 5), (64, 0, 6)]);
    let rect = CellRect::from_corners(cell(0, 0), cell(-2, -1));
    assert_eq!(world.read_rect(rect).unwrap(), vec![0, 1, 2, 0, 3, 4]);
    let wide = CellRect { x0: 62, y0: 0, x1: 65, y1: 0 };
    assert_eq!(world.read_rect(wide).unwrap(), vec![0, 5, 6, 0]);
    let huge = CellRect { x0: CELL_MIN, y0: CELL_MIN, x1: CELL_MAX, y1: CELL_MAX };
    assert!(matches!(world.read_rect(huge), Err(Error::RectTooLarge { .. })));
}

#[test]
fn bounds_cover_every_block_and_read_only_the_outer_chunks() {
    assert_eq!(World::new().bounds(), None);
    let world = world_of(&[(-70, 5, 1), (10, -130, 1), (200, 20, 1), (30, 300, 1), (64, 64, 1)]);
    assert_eq!(world.bounds(), Some(CellRect { x0: -70, y0: -130, x1: 200, y1: 300 }));
    let one = world_of(&[(-1, -1, 9)]);
    assert_eq!(one.bounds(), Some(CellRect::single(cell(-1, -1))));
    // A block in an outer chunk that is not the outermost in its own row.
    let ragged = world_of(&[(0, 0, 1), (130, 1, 1), (131, 200, 1), (-5, 199, 1)]);
    assert_eq!(ragged.bounds(), Some(CellRect { x0: -5, y0: 0, x1: 131, y1: 200 }));
}

#[test]
fn chunks_in_a_range_come_in_the_stored_order() {
    let world = world_of(&[(-65, -65, 1), (0, 0, 1), (64, 0, 1), (128, 0, 1), (0, 64, 1), (64, 128, 1)]);
    let range = ChunkRange { cx0: 0, cy0: -1, cx1: 1, cy1: 1 };
    let keys: Vec<ChunkKey> = world.chunks_in(range).map(|(k, _)| k).collect();
    assert_eq!(keys, [(0, 0), (1, 0), (0, 1)].map(|(cx, cy)| ChunkKey::new(cx, cy)));
}

#[test]
fn the_limits_refuse_and_leave_the_world_as_it_was() {
    let world = world_of(&[(0, 0, 1)]);
    assert_refused(&world, Error::CellOutOfRange { x: CELL_MAX as i64 + 1, y: 0 }, |w| {
        w.set_cells([cell(1, 1), cell(CELL_MAX + 1, 0)], 2)
    });
    assert_refused(&world, Error::CellOutOfRange { x: 0, y: CELL_MIN as i64 - 1 }, |w| {
        w.set_cell(cell(0, CELL_MIN - 1), 2)
    });
    assert_refused(&world, Error::ValueOutOfRange { value: 4096, max: MAX_VALUE }, |w| w.set_cell(cell(1, 1), 4096));
    // The corners of the world hold cells.
    let (corners, _) = edited(&world, |w| w.set_cells([cell(CELL_MIN, CELL_MIN), cell(CELL_MAX, CELL_MAX)], MAX_VALUE));
    assert_eq!(corners.get(cell(CELL_MAX, CELL_MAX)), MAX_VALUE);
    assert_eq!(corners.chunk_count(), 3);
}

#[test]
fn a_world_holds_at_most_1024_chunks() {
    let mut builder = Builder::new();
    for i in 0..MAX_CHUNKS as i32 {
        builder.set(cell((i % 32) * 64, (i / 32) * 64), 1).unwrap();
    }
    let full = builder.finish();
    assert_eq!(full.chunk_count(), MAX_CHUNKS);
    assert_refused(&full, Error::TooManyChunks { limit: MAX_CHUNKS }, |w| w.set_cells([cell(1, 1), cell(-1, 0)], 2));
    // Within existing chunks a full world still edits.
    edited(&full, |w| w.set_cell(cell(5, 5), 3));
}

#[test]
fn edits_apply_revert_invert_and_merge() {
    let world = world_of(&[(0, 0, 1)]);
    let mut gesture = world.clone();
    let mut edit = gesture.set_cell(cell(1, 0), 2).unwrap();
    edit.merge(gesture.set_cell(cell(100, 0), 2).unwrap());
    edit.merge(gesture.set_cell(cell(0, 0), 0).unwrap());
    assert_eq!(edit.changes.len(), 2);
    crate::assert_sharing(&world, &gesture, &edit);
    // A step that puts a chunk back where it started drops it from the merged edit.
    edit.merge(gesture.set_cell(cell(100, 0), 0).unwrap());
    assert_eq!(edit.changes.iter().map(|c| c.key).collect::<Vec<_>>(), [ChunkKey::new(0, 0)]);
    let mut redone = gesture.clone();
    redone.apply(&edit.inverse());
    assert_eq!(redone, world);
    redone.apply(&edit);
    assert_eq!(redone, gesture);
}

#[test]
fn a_chunk_hands_its_own_cells_to_whoever_draws_it() {
    let mut world = World::new();
    world.set_cell(Cell::new(65, 2), 7).unwrap();
    let chunk = world.chunk(ChunkKey::new(1, 0)).unwrap();
    let cells: &[u16] = chunk.as_ref().as_ref();
    assert_eq!(cells.len(), styk_blocks::CHUNK_CELLS);
    assert_eq!(cells[2 * 64 + 1], 7);
    assert!(std::ptr::eq(cells.as_ptr(), chunk.cells().as_ptr()), "the chunk's own array, not a copy");
}
