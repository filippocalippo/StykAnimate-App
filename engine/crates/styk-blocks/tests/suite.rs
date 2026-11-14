//! Every test of styk-blocks as one binary. `cargo test -p styk-blocks --test suite <file>::` runs one file's tests.
mod builder;
mod edit;
mod forward;
mod geometry;
mod stored;
mod timing;
mod world;

use std::sync::Arc;
use styk_blocks::{Cell, Edit, World};

pub fn cell(x: i32, y: i32) -> Cell {
    Cell::new(x, y)
}

/// A world with these cells set.
pub fn world_of(cells: &[(i32, i32, u16)]) -> World {
    let mut world = World::new();
    for &(x, y, v) in cells {
        world.set_cell(cell(x, y), v).unwrap();
    }
    world
}

/// What every edit must keep: the world after it is the world before with the edit applied; each change's `before`
/// is the old world's chunk itself and its `after` the new world's; and every chunk the edit did not change is still
/// the very chunk the old world held.
pub fn assert_sharing(old: &World, new: &World, edit: &Edit) {
    let changed = |key| edit.changes.iter().any(|c| c.key == key);
    for (key, chunk) in new.chunks() {
        if !changed(key) {
            let before = old.chunk(key).unwrap_or_else(|| panic!("chunk {key:?} appeared outside the edit"));
            assert!(Arc::ptr_eq(before, chunk), "chunk {key:?} was copied without changing");
        }
    }
    for (key, _) in old.chunks() {
        assert!(changed(key) || new.chunk(key).is_some(), "chunk {key:?} vanished outside the edit");
    }
    for change in &edit.changes {
        let same = |a: Option<&Arc<styk_blocks::Chunk>>, b: Option<&Arc<styk_blocks::Chunk>>| match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        assert!(same(change.before.as_ref(), old.chunk(change.key)), "{:?}: before is not the old chunk", change.key);
        assert!(same(change.after.as_ref(), new.chunk(change.key)), "{:?}: after is not the new chunk", change.key);
        assert!(change.cells_changed() > 0, "{:?}: listed without a change", change.key);
    }
    let mut replayed = old.clone();
    replayed.apply(edit);
    assert_eq!(&replayed, new);
    let mut undone = new.clone();
    undone.revert(edit);
    assert_eq!(&undone, old);
}

/// Runs an edit on a copy of `world`, checks what [`assert_sharing`] states, and returns the new world and the edit.
pub fn edited(world: &World, edit: impl FnOnce(&mut World) -> Result<Edit, styk_blocks::Error>) -> (World, Edit) {
    let mut new = world.clone();
    let edit = edit(&mut new).unwrap();
    assert_sharing(world, &new, &edit);
    (new, edit)
}

/// A refused edit leaves the world exactly as it was, sharing every chunk.
pub fn assert_refused(
    world: &World,
    error: styk_blocks::Error,
    edit: impl FnOnce(&mut World) -> Result<Edit, styk_blocks::Error>,
) {
    let mut copy = world.clone();
    assert_eq!(edit(&mut copy).unwrap_err(), error);
    assert_eq!(copy.chunk_count(), world.chunk_count());
    for ((ka, a), (kb, b)) in world.chunks().zip(copy.chunks()) {
        assert_eq!(ka, kb);
        assert!(Arc::ptr_eq(a, b), "chunk {ka:?} changed identity in a refused edit");
    }
}
