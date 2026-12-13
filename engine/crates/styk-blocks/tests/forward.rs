//! Carrying an edit into later keys, and what appears and vanishes between two worlds.

use crate::{assert_sharing, cell, world_of};
use std::sync::Arc;
use styk_blocks::*;

/// A key's world and a later key's world that shares most of it, changed in one chunk of its own.
fn two_keys() -> (World, World) {
    let first = world_of(&[(0, 0, 1), (1, 0, 1), (100, 0, 2), (-100, 0, 3)]);
    let mut later = first.clone();
    later.set_cell(cell(-101, 0), 4).unwrap();
    (first, later)
}

#[test]
fn an_edit_reaches_a_later_key_and_shares_the_edited_chunk() {
    let (first, later) = two_keys();
    let mut edited = first.clone();
    edited.set_cells([cell(2, 0), cell(65, 1)], 5).unwrap();
    let mut carried = later.clone();
    let edit = carried.carry_forward(&first, &edited).unwrap();
    assert_sharing(&later, &carried, &edit);
    assert_eq!(carried.get(cell(2, 0)), 5);
    assert_eq!(carried.get(cell(65, 1)), 5);
    assert_eq!(carried.get(cell(-101, 0)), 4, "the later key's own change stays");
    // Chunks the later key shared with the first key become the edited key's chunks themselves.
    for key in [ChunkKey::new(0, 0), ChunkKey::new(1, 0)] {
        assert!(Arc::ptr_eq(carried.chunk(key).unwrap(), edited.chunk(key).unwrap()));
    }
    // The chunk the edit did not touch is still the later key's own.
    let own = ChunkKey::new(-2, 0);
    assert!(Arc::ptr_eq(carried.chunk(own).unwrap(), later.chunk(own).unwrap()));
}

#[test]
fn a_later_key_that_changed_the_cell_itself_keeps_its_value() {
    let first = world_of(&[(0, 0, 1)]);
    let mut later = first.clone();
    later.set_cells([cell(3, 3)], 7).unwrap();
    later.set_cell(cell(0, 0), 0).unwrap();
    let mut edited = first.clone();
    edited.set_cell(cell(3, 3), 5).unwrap(); // the later key put 7 there itself
    edited.set_cell(cell(4, 4), 5).unwrap(); // still empty in the later key
    edited.set_cell(cell(0, 0), 6).unwrap(); // the later key broke it
    let mut carried = later.clone();
    let edit = carried.carry_forward(&first, &edited).unwrap();
    assert_sharing(&later, &carried, &edit);
    assert_eq!(carried.get(cell(3, 3)), 7);
    assert_eq!(carried.get(cell(4, 4)), 5);
    assert_eq!(carried.get(cell(0, 0)), 0);
    assert_eq!(edit.cells_changed(), 1);
}

#[test]
fn a_break_carried_forward_drops_a_chunk_it_empties() {
    let first = world_of(&[(0, 0, 1), (200, 0, 1)]);
    let later = first.clone();
    let mut edited = first.clone();
    edited.set_cell(cell(0, 0), 0).unwrap();
    let mut carried = later.clone();
    let edit = carried.carry_forward(&first, &edited).unwrap();
    assert_sharing(&later, &carried, &edit);
    assert_eq!(carried.chunk_count(), 1);
    assert_eq!(carried, edited);
}

#[test]
fn an_edit_carries_the_same_from_its_changes_as_from_the_worlds() {
    let (first, later) = two_keys();
    let mut edited = first.clone();
    let mut edit = edited.fill_rect(CellRect { x0: -110, y0: -2, x1: 3, y1: 2 }, 6).unwrap();
    edit.merge(edited.set_cell(cell(100, 0), 0).unwrap());
    let mut by_worlds = later.clone();
    let a = by_worlds.carry_forward(&first, &edited).unwrap();
    let mut by_edit = later.clone();
    let b = by_edit.carry_edit(&edit).unwrap();
    assert_eq!(by_worlds, by_edit);
    assert_eq!(a.cells_changed(), b.cells_changed());
    assert_eq!(by_edit.get(cell(-101, 0)), 4);
    assert_eq!(by_edit.get(cell(-100, 0)), 6);
    assert_eq!(by_edit.get(cell(100, 0)), 0);
}

#[test]
fn carrying_into_a_full_world_is_refused() {
    let mut builder = Builder::new();
    for i in 0..MAX_CHUNKS as i32 {
        builder.set(cell((i % 32) * 64, (i / 32) * 64), 1).unwrap();
    }
    let full = builder.finish();
    let mut edited = World::new();
    let edit = edited.set_cell(cell(-1, -1), 2).unwrap();
    crate::assert_refused(&full, Error::TooManyChunks { limit: MAX_CHUNKS }, |w| w.carry_edit(&edit));
}

#[test]
fn what_appears_and_vanishes_between_two_keys() {
    let (first, later) = two_keys();
    let mut next = later.clone();
    next.set_cell(cell(0, 0), 0).unwrap(); // broken
    next.set_cell(cell(1, 0), 9).unwrap(); // replaced
    next.set_cell(cell(-1, -1), 8).unwrap(); // placed
    let changes = later.changes_to(&next);
    assert_eq!(
        changes,
        [
            CellChange { cell: cell(-1, -1), before: 0, after: 8 },
            CellChange { cell: cell(0, 0), before: 1, after: 0 },
            CellChange { cell: cell(1, 0), before: 1, after: 9 },
        ]
    );
    assert!(changes[0].appeared() && changes[0].placed() && !changes[0].vanished());
    assert!(changes[1].vanished() && !changes[1].placed());
    assert!(changes[2].vanished() && changes[2].placed() && !changes[2].appeared());
    assert_eq!(first.changes_to(&later), [CellChange { cell: cell(-101, 0), before: 0, after: 4 }]);
    assert!(next.changes_to(&next.clone()).is_empty());
}

#[test]
fn shared_chunks_are_not_listed_as_differences() {
    let (first, later) = two_keys();
    let diffs: Vec<ChunkKey> = chunk_diff(&first, &later).map(|d| d.key).collect();
    assert_eq!(diffs, [ChunkKey::new(-2, 0)]);
    // Equal content in different chunks is no difference either.
    let rebuilt = world_of(&[(-100, 0, 3), (100, 0, 2), (1, 0, 1), (0, 0, 1)]);
    assert_eq!(chunk_diff(&first, &rebuilt).count(), 0);
}

#[test]
fn limited_changes_never_return_a_partial_list_or_lose_the_total() {
    // Cross the limit in the first chunk, then see a replacement, a removal and an addition.
    let a = world_of(&[(-2, 0, 1), (-1, 0, 4), (0, 0, 3), (64, 0, 9), (200, 0, 1)]);
    let b = world_of(&[(-2, 0, 4), (-1, 0, 5), (0, 0, 2), (128, 0, 9), (200, 0, 1)]);
    let empty = World::new();
    for (before, after) in [(&a, &b), (&b, &a), (&a, &empty), (&empty, &b), (&a, &a)] {
        let expected = before.changes_to(after);
        for limit in 0..=expected.len() + 1 {
            let (total, listed) = before.changes_to_limited(after, limit);
            assert_eq!(total, expected.len());
            assert_eq!(listed, if total > limit { &[][..] } else { expected.as_slice() });
        }
    }
}
