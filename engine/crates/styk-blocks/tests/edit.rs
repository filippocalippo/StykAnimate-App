//! Edits: painting a path, rectangles, flood fill, moving and copying, replacing a value.

use crate::{assert_refused, cell, edited, world_of};
use std::sync::Arc;
use styk_blocks::*;

fn grid() -> Grid {
    Grid::new(16, 8, -8).unwrap()
}

#[test]
fn a_dragged_path_places_and_breaks_every_cell_it_crosses() {
    let grid = grid();
    // From the cell (-3, -2) to (2, 1), through chunk borders around zero.
    let points = [(-37.0, -30.0), (40.0, 12.0)];
    let (placed, edit) = edited(&World::new(), |w| w.paint_path(&grid, &points, 3));
    let expected = grid.path_cells(&points).unwrap();
    assert_eq!(expected.first(), Some(&cell(-3, -2)));
    assert_eq!(expected.last(), Some(&cell(2, 1)));
    assert_eq!(placed.filled(), expected.len() as u64);
    assert_eq!(edit.cells_changed(), expected.len());
    assert_eq!(placed.chunk_count(), 3, "a walk from one corner of zero to the opposite crosses three chunks");
    for c in &expected {
        assert_eq!(placed.get(*c), 3);
    }
    let (broken, _) = edited(&placed, |w| w.paint_path(&grid, &points, 0));
    assert!(broken.is_empty());
}

#[test]
fn a_path_off_the_world_changes_nothing() {
    let world = world_of(&[(0, 0, 1)]);
    let far = (CELL_MAX as f64 + 10.0) * 16.0;
    assert!(matches!(
        world.clone().paint_path(&grid(), &[(0.0, 0.0), (far, 0.0)], 2),
        Err(Error::CellOutOfRange { .. })
    ));
    assert_refused(&world, Error::ValueOutOfRange { value: 5000, max: MAX_VALUE }, |w| {
        w.paint_path(&grid(), &[(0.0, 0.0)], 5000)
    });
}

#[test]
fn a_rectangle_fills_and_clears_across_chunks() {
    let world = world_of(&[(500, 500, 9)]);
    let rect = CellRect::from_corners(cell(70, 2), cell(-3, -66));
    let (filled, edit) = edited(&world, |w| w.fill_rect(rect, 4));
    assert_eq!(filled.filled(), 1 + rect.area());
    assert_eq!(edit.changes.len(), 9, "chunks -1..1 across and -2..0 down");
    assert_eq!(filled.get(cell(-3, -66)), 4);
    assert_eq!(filled.get(cell(70, 2)), 4);
    assert_eq!(filled.get(cell(71, 2)), 0);
    // The same fill again changes nothing and copies nothing.
    let (again, edit) = edited(&filled, |w| w.fill_rect(rect, 4));
    assert!(edit.is_empty());
    for ((_, a), (_, b)) in filled.chunks().zip(again.chunks()) {
        assert!(Arc::ptr_eq(a, b));
    }
    let (cleared, edit) = edited(&filled, |w| w.clear_rect(rect));
    assert_eq!(cleared, world);
    assert_eq!(edit.changes.len(), 9);
    assert!(edit.changes.iter().all(|c| c.after.is_none()));
    // Clearing where nothing is makes no chunk.
    let (empty, edit) = edited(&World::new(), |w| w.clear_rect(rect));
    assert!(edit.is_empty() && empty.is_empty());
}

#[test]
fn a_rectangle_beyond_the_chunk_limit_is_refused() {
    let world = world_of(&[(0, 0, 1)]);
    let rect = CellRect { x0: 0, y0: 0, x1: 64 * 33 - 1, y1: 64 * 32 - 1 };
    assert_refused(&world, Error::TooManyChunks { limit: MAX_CHUNKS }, |w| w.fill_rect(rect, 2));
    let outside = CellRect { x0: CELL_MAX, y0: 0, x1: CELL_MAX + 1, y1: 0 };
    assert_refused(&world, Error::CellOutOfRange { x: CELL_MAX as i64 + 1, y: 0 }, |w| w.fill_rect(outside, 2));
    // Clearing a huge rectangle only visits the chunks there are.
    let all = CellRect { x0: CELL_MIN, y0: CELL_MIN, x1: CELL_MAX, y1: CELL_MAX };
    let (cleared, _) = edited(&world, |w| w.clear_rect(all));
    assert!(cleared.is_empty());
}

/// A square ring of walls (value 1) around `inner` by `inner` empty cells, its top-left wall at (x, y).
fn ring(x: i32, y: i32, inner: i32) -> World {
    let mut world = World::new();
    let outer = CellRect { x0: x, y0: y, x1: x + inner + 1, y1: y + inner + 1 };
    world.fill_rect(outer, 1).unwrap();
    world.clear_rect(CellRect { x0: x + 1, y0: y + 1, x1: x + inner, y1: y + inner }).unwrap();
    world
}

#[test]
fn a_flood_fill_fills_the_enclosed_area_across_chunk_borders() {
    let world = ring(-40, -40, 70);
    let (filled, edit) = edited(&world, |w| w.flood_fill(cell(0, 0), 2, FILL_CAP));
    assert_eq!(edit.cells_changed(), 70 * 70);
    assert_eq!(filled.get(cell(-39, -39)), 2);
    assert_eq!(filled.get(cell(30, 30)), 2);
    assert_eq!(filled.get(cell(-40, -40)), 1, "the wall stays");
    // Filling the walls replaces only the connected walls.
    let (walls, edit) = edited(&filled, |w| w.flood_fill(cell(-40, 0), 3, FILL_CAP));
    assert_eq!(edit.cells_changed(), 72 * 4 - 4);
    assert_eq!(walls.get(cell(31, 31)), 3);
    // The same value again changes nothing.
    assert!(edited(&walls, |w| w.flood_fill(cell(0, 0), 2, FILL_CAP)).1.is_empty());
}

#[test]
fn a_flood_fill_does_not_leak_through_a_diagonal_gap() {
    // Two empty cells that touch only at a corner, inside walls.
    let mut world = World::new();
    world.fill_rect(CellRect { x0: 0, y0: 0, x1: 3, y1: 3 }, 1).unwrap();
    world.set_cells([cell(1, 1), cell(2, 2)], 0).unwrap();
    let (filled, edit) = edited(&world, |w| w.flood_fill(cell(1, 1), 5, FILL_CAP));
    assert_eq!(edit.cells_changed(), 1);
    assert_eq!(filled.get(cell(2, 2)), 0);
}

#[test]
fn a_flood_fill_stopped_by_its_cap_changes_nothing_and_says_so() {
    let open = world_of(&[(0, 0, 1)]);
    assert_refused(&open, Error::FillTooLarge { cap: FILL_CAP }, |w| w.flood_fill(cell(5, 5), 2, FILL_CAP));
    let ring = ring(0, 0, 10);
    assert_refused(&ring, Error::FillTooLarge { cap: 99 }, |w| w.flood_fill(cell(5, 5), 2, 99));
    let (filled, edit) = edited(&ring, |w| w.flood_fill(cell(5, 5), 2, 100));
    assert_eq!(edit.cells_changed(), 100, "an area of exactly the cap fills");
    assert_eq!(filled.filled(), ring.filled() + 100);
}

#[test]
fn a_flood_fill_stops_at_the_edge_of_the_world() {
    let mut world = World::new();
    world.fill_rect(CellRect { x0: CELL_MIN, y0: CELL_MIN + 3, x1: CELL_MIN + 3, y1: CELL_MIN + 3 }, 1).unwrap();
    world.fill_rect(CellRect { x0: CELL_MIN + 3, y0: CELL_MIN, x1: CELL_MIN + 3, y1: CELL_MIN + 3 }, 1).unwrap();
    let (filled, edit) = edited(&world, |w| w.flood_fill(cell(CELL_MIN + 1, CELL_MIN + 1), 7, FILL_CAP));
    assert_eq!(edit.cells_changed(), 9);
    assert_eq!(filled.get(cell(CELL_MIN, CELL_MIN)), 7);
}

#[test]
fn a_moved_rectangle_leaves_its_place_and_lands_across_a_border() {
    // An L of three blocks in a 2 by 2 rectangle, moved right across the chunk border and up across zero.
    let world = world_of(&[(60, 1, 1), (60, 2, 2), (61, 2, 3), (300, 300, 9)]);
    let from = CellRect { x0: 60, y0: 1, x1: 61, y1: 2 };
    let motion = Move { from, dx: 5, dy: -3, copy: false, overlay: Overlay::Blocks, flip: Flip::default() };
    let (moved, _) = edited(&world, |w| w.move_rect(motion));
    assert_eq!(moved.read_rect(CellRect { x0: 65, y0: -2, x1: 66, y1: -1 }).unwrap(), vec![1, 0, 2, 3]);
    assert_eq!(moved.read_rect(from).unwrap(), vec![0; 4]);
    assert_eq!(moved.filled(), world.filled());
    // A copy keeps the source.
    let (copied, _) = edited(&world, |w| w.move_rect(Move { copy: true, ..motion }));
    assert_eq!(copied.filled(), world.filled() + 3);
    // Moving by one onto itself.
    let (shifted, _) = edited(&world, |w| w.move_rect(Move { dx: 1, dy: 0, ..motion }));
    assert_eq!(shifted.read_rect(CellRect { x0: 60, y0: 1, x1: 62, y1: 2 }).unwrap(), vec![0, 1, 0, 0, 2, 3]);
}

#[test]
fn a_moved_rectangle_keeps_or_clears_what_is_under_its_empty_cells() {
    let world = world_of(&[(0, 0, 1), (10, 1, 5)]);
    let from = CellRect { x0: 0, y0: 0, x1: 1, y1: 1 };
    let motion = Move { from, dx: 10, dy: 0, copy: false, overlay: Overlay::Blocks, flip: Flip::default() };
    let (kept, _) = edited(&world, |w| w.move_rect(motion));
    assert_eq!(kept.read_rect(CellRect { x0: 10, y0: 0, x1: 11, y1: 1 }).unwrap(), vec![1, 0, 5, 0]);
    let (whole, _) = edited(&world, |w| w.move_rect(Move { overlay: Overlay::Whole, ..motion }));
    assert_eq!(whole.read_rect(CellRect { x0: 10, y0: 0, x1: 11, y1: 1 }).unwrap(), vec![1, 0, 0, 0]);
}

#[test]
fn a_move_off_the_world_is_refused() {
    let world = world_of(&[(CELL_MAX, 0, 1)]);
    let motion =
        Move { from: CellRect::single(cell(CELL_MAX, 0)), dx: 1, dy: 0, copy: false, overlay: Overlay::Blocks, flip: Flip::default() };
    assert!(matches!(world.clone().move_rect(motion), Err(Error::CellOutOfRange { .. })));
    assert_refused(&world, Error::CellOutOfRange { x: CELL_MAX as i64 + 1, y: 0 }, |w| w.move_rect(motion));
}

#[test]
fn replacing_a_value_copies_only_the_chunks_that_hold_it() {
    let world = world_of(&[(0, 0, 1), (1, 0, 2), (100, 0, 2), (-100, -100, 3)]);
    let (replaced, edit) = edited(&world, |w| w.replace_value(1, 4));
    assert_eq!(edit.changes.len(), 1);
    assert_eq!(replaced.get(cell(0, 0)), 4);
    let (removed, edit) = edited(&world, |w| w.replace_value(2, 0));
    assert_eq!(edit.changes.len(), 2);
    assert_eq!(removed.chunk_count(), 2, "the chunk that held only the removed block is dropped");
    assert_refused(&world, Error::ReplaceEmpty, |w| w.replace_value(0, 1));
    assert!(edited(&world, |w| w.replace_value(7, 1)).1.is_empty());
}

#[test]
fn a_moved_rectangle_lands_mirrored_as_its_flip_says() {
    // A 3 by 2 rectangle: 1 2 3 over 4 0 6.
    let world = world_of(&[(0, 0, 1), (1, 0, 2), (2, 0, 3), (0, 1, 4), (2, 1, 6)]);
    let from = CellRect { x0: 0, y0: 0, x1: 2, y1: 1 };
    let motion = Move { from, dx: 0, dy: 0, copy: false, overlay: Overlay::Whole, flip: Flip { x: true, y: false } };
    let (across, _) = edited(&world, |w| w.move_rect(motion));
    assert_eq!(across.read_rect(from).unwrap(), vec![3, 2, 1, 6, 0, 4], "flipped left to right in place");
    let (down, _) = edited(&world, |w| w.move_rect(Move { flip: Flip { x: false, y: true }, ..motion }));
    assert_eq!(down.read_rect(from).unwrap(), vec![4, 0, 6, 1, 2, 3], "flipped top to bottom in place");
    let (both, _) = edited(&world, |w| w.move_rect(Move { dx: 70, dy: 0, copy: true, flip: Flip { x: true, y: true }, ..motion }));
    assert_eq!(both.read_rect(CellRect { x0: 70, y0: 0, x1: 72, y1: 1 }).unwrap(), vec![6, 0, 4, 3, 2, 1], "a copy across a border, turned half round");
    assert_eq!(both.read_rect(from).unwrap(), vec![1, 2, 3, 4, 0, 6], "the copy left its source");
}

#[test]
fn a_pasted_world_lands_its_blocks_and_shares_the_chunks_it_brings() {
    let world = world_of(&[(0, 0, 1), (1, 0, 1), (200, 0, 2)]);
    // The build: a block over (1, 0), an empty cell over (0, 0), and a chunk the world does not have.
    let build = world_of(&[(1, 0, 5), (2, 0, 5), (-10, -10, 6)]);
    let (pasted, edit) = edited(&world, |w| w.paste(&build));
    assert_eq!(pasted.read_rect(CellRect { x0: 0, y0: 0, x1: 2, y1: 0 }).unwrap(), vec![1, 5, 5], "its empty cells leave what is under them");
    assert_eq!(pasted.get(cell(-10, -10)), 6);
    assert_eq!(pasted.get(cell(200, 0)), 2);
    assert_eq!(edit.changes.len(), 2);
    let brought = build.chunk(ChunkKey::new(-1, -1)).unwrap();
    assert!(Arc::ptr_eq(brought, pasted.chunk(ChunkKey::new(-1, -1)).unwrap()), "a chunk the world lacked is the build's own");
    assert!(edited(&pasted, |w| w.paste(&build)).1.is_empty(), "pasting it again changes nothing");
    // A build that would take the world past its chunks is refused whole.
    let mut full = World::new();
    for i in 0..MAX_CHUNKS as i32 {
        full.set_cell(cell((i % 32) * 64, (i / 32) * 64), 1).unwrap();
    }
    assert_refused(&full, Error::TooManyChunks { limit: MAX_CHUNKS }, |w| w.paste(&world_of(&[(-64, -64, 1)])));
}

#[test]
fn a_worlds_values_are_read_through_a_table() {
    let world = world_of(&[(0, 0, 1), (1, 0, 2), (100, 100, 3)]);
    let mapped = world.map_values(&[7, 0, 9]).unwrap();
    assert_eq!(mapped.get(cell(0, 0)), 7);
    assert_eq!(mapped.get(cell(1, 0)), 0, "a value the table empties");
    assert_eq!(mapped.get(cell(100, 100)), 9);
    let same = world.map_values(&[1, 2, 3, 4]).unwrap();
    for ((_, a), (_, b)) in world.chunks().zip(same.chunks()) {
        assert!(Arc::ptr_eq(a, b), "a table that changes nothing shares every chunk");
    }
    assert_eq!(world.map_values(&[1, 2]).unwrap_err(), Error::ValueOutOfRange { value: 3, max: 2 });
    assert_eq!(world.map_values(&[1, 2, MAX_VALUE + 1]).unwrap_err(), Error::ValueOutOfRange { value: MAX_VALUE as u32 + 1, max: MAX_VALUE });
}
