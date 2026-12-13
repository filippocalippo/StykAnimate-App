//! Comparing worlds by chunk identity, the cells that appear and vanish between two of them, and carrying an edit
//! forward into a later world.

use crate::cell::{Cell, ChunkKey};
use crate::world::{Chunk, ChunkChange, Edit, World, same};
use crate::{CHUNK_CELLS, Error};
use std::cmp::Ordering;
use std::sync::Arc;

/// A chunk that differs between two worlds (`None`: no chunk, all empty).
#[derive(Clone, Copy, Debug)]
pub struct ChunkDiff<'a> {
    pub key: ChunkKey,
    pub a: Option<&'a Arc<Chunk>>,
    pub b: Option<&'a Arc<Chunk>>,
}

/// The chunks that differ between two worlds, in the stored order. A chunk the two share is skipped without reading
/// its cells; others are compared by content.
pub fn chunk_diff<'a>(a: &'a World, b: &'a World) -> impl Iterator<Item = ChunkDiff<'a>> {
    let (mut i, mut j) = (0, 0);
    std::iter::from_fn(move || {
        loop {
            let left = a.chunks.get(i);
            let right = b.chunks.get(j);
            let diff = match (left, right) {
                (None, None) => return None,
                (Some((key, chunk)), None) => {
                    i += 1;
                    ChunkDiff { key: *key, a: Some(chunk), b: None }
                }
                (None, Some((key, chunk))) => {
                    j += 1;
                    ChunkDiff { key: *key, a: None, b: Some(chunk) }
                }
                (Some((ka, ca)), Some((kb, cb))) => match ka.cmp(kb) {
                    Ordering::Less => {
                        i += 1;
                        ChunkDiff { key: *ka, a: Some(ca), b: None }
                    }
                    Ordering::Greater => {
                        j += 1;
                        ChunkDiff { key: *kb, a: None, b: Some(cb) }
                    }
                    Ordering::Equal => {
                        i += 1;
                        j += 1;
                        if same(Some(ca), Some(cb)) {
                            continue;
                        }
                        ChunkDiff { key: *ka, a: Some(ca), b: Some(cb) }
                    }
                },
            };
            return Some(diff);
        }
    })
}

/// A cell whose value differs between two worlds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellChange {
    pub cell: Cell,
    pub before: u16,
    pub after: u16,
}

impl CellChange {
    /// A block where the cell was empty.
    pub fn appeared(&self) -> bool {
        self.before == 0 && self.after != 0
    }

    /// The cell's block is gone: removed, or replaced by another (which then also `appeared` in its place for a
    /// placing effect, see [`CellChange::placed`]).
    pub fn vanished(&self) -> bool {
        self.before != 0
    }

    /// A block is there afterwards that was not before (newly placed, or replacing another).
    pub fn placed(&self) -> bool {
        self.after != 0
    }
}

const EMPTY: [u16; CHUNK_CELLS] = [0; CHUNK_CELLS];

fn cells(chunk: Option<&Arc<Chunk>>) -> &[u16; CHUNK_CELLS] {
    chunk.map_or(&EMPTY, |c| c.cells())
}

impl World {
    /// Every cell whose value differs from this world to `next`, chunk by chunk in the stored order and row-major in
    /// a chunk. Shared chunks are skipped unread: what a breaking effect needs at a key.
    pub fn changes_to(&self, next: &World) -> Vec<CellChange> {
        self.changes_to_limited(next, usize::MAX).1
    }

    /// The exact count and, only if it fits, the full list in `changes_to` order. A layer entering
    /// or leaving its exposure can change millions of cells: use the chunks' stored occupancies to
    /// count them without ever allocating that list. A replacement keeps at most `limit` entries.
    pub fn changes_to_limited(&self, next: &World, limit: usize) -> (usize, Vec<CellChange>) {
        if self.is_empty() || next.is_empty() {
            let count = (self.filled() + next.filled()) as usize;
            if count > limit {
                return (count, Vec::new());
            }
        }
        let mut out = Vec::new();
        let mut total = 0;
        for diff in chunk_diff(self, next) {
            let (before, after) = (cells(diff.a), cells(diff.b));
            if total > limit {
                total += match (diff.a, diff.b) {
                    (Some(a), None) => a.filled(),
                    (None, Some(b)) => b.filled(),
                    _ => before.iter().zip(after).filter(|(a, b)| a != b).count(),
                };
                continue;
            }
            for i in 0..CHUNK_CELLS {
                if before[i] != after[i] {
                    total += 1;
                    if total <= limit {
                        out.push(CellChange { cell: diff.key.cell(i), before: before[i], after: after[i] });
                    }
                }
            }
        }
        (total, if total <= limit { out } else { Vec::new() })
    }

    /// Carries the edit from `before` to `after` into this (later) world: every cell the edit changed takes the
    /// edit's value where this world still held the cell's old value, and keeps its own where it differs. A chunk
    /// this world shares with `before` becomes `after`'s chunk itself; chunks the edit did not touch stay as they are.
    pub fn carry_forward(&mut self, before: &World, after: &World) -> Result<Edit, Error> {
        // `before` and `after` may be this world's own history, so the differences are taken before it changes.
        let edit = Edit {
            changes: chunk_diff(before, after)
                .map(|d| ChunkChange { key: d.key, before: d.a.cloned(), after: d.b.cloned() })
                .collect(),
        };
        self.carry_edit(&edit)
    }

    /// [`World::carry_forward`] from what an edit returned, without comparing whole worlds.
    pub fn carry_edit(&mut self, edit: &Edit) -> Result<Edit, Error> {
        Ok(self
            .write(|w| {
                for change in &edit.changes {
                    let (key, before, after) = (change.key, change.before.as_ref(), change.after.as_ref());
                    let later = w.world().chunk(key).cloned();
                    if same(later.as_ref(), before) {
                        w.put_chunk(key, after.cloned())?;
                        continue;
                    }
                    let (old, new, mine) = (cells(before), cells(after), cells(later.as_ref()));
                    for i in 0..CHUNK_CELLS {
                        if old[i] != new[i] && mine[i] == old[i] {
                            w.chunk_mut(key)?.set(i, new[i]);
                        }
                    }
                }
                Ok(())
            })?
            .1)
    }
}
