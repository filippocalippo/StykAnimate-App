# Engine: block layers

The engine's side of block layers ([BLOCKS.md](../BLOCKS.md) is the feature's contract). Built so far: the grid,
`engine/crates/styk-blocks`, a pure crate with no dependencies that owns the cells of a block layer and every
algorithm on them. It knows nothing of documents, drawing or the interface; the typed view (`styk-eval`), the
commands (`styk-edit`), the paint gesture and bringing in a build call it.

## The grid

A `World` is a sparse set of **chunks of 64 by 64 cells**, kept sorted by row then column of chunk (`cy`, then
`cx`): the stored order. A chunk is an `Arc` of 4,096 `u16` values, row-major, and a count of the cells that are not
empty. A cell holds 0 for empty, otherwise a palette index plus one.

- **Shared copy-on-write.** Cloning a world clones its chunk handles. The first change to a shared chunk in an edit
  copies that chunk (8 KB); every other chunk stays the same `Arc`. A chunk that becomes all empty is dropped, so a
  world never holds an empty chunk, and an edit that leaves a chunk's cells as they were keeps the old chunk itself.
- **Compared by identity first.** `chunk_diff(a, b)` walks two worlds in the stored order and skips every chunk the
  two share without reading it; others are compared by content. World equality, `changes_to` and `carry_forward` are
  built on it, so comparing a key with the next costs the chunks that differ.
- **Coordinates.** `Cell { x, y }`, `x` to the right and `y` down as in the scene. A cell's chunk and index are
  `div_euclid`/`rem_euclid` by 64, exact for negative coordinates (cell −1 is the last of chunk −1).

## Limits

| Limit | Value | Why |
| --- | --- | --- |
| Chunk coordinates | −1,024 to 1,023 on each axis | cell coordinates −65,536 to 65,535, so a cell corner times the largest cell size is within 2²³ and exact in `f32` |
| Chunks in a world | 1,024 (4,194,304 cells) | |
| Cell value | 0 to 4,095 | 4,095 palette entries; reading a stored world can lower it to the palette's length |
| Flood fill | 65,536 cells (`FILL_CAP`) | the caller may pass a lower cap |
| A rectangle read or moved | 4,194,304 cells | as many as a full world holds |
| Cell size | 4 to 128 scene units | |

Every edit is **atomic**: it applies whole and returns what changed, or returns an `Error` that names the limit it
would break (`CellOutOfRange`, `TooManyChunks`, `ValueOutOfRange`, `FillTooLarge`, …) and leaves the world as it was,
every chunk still shared. The limit of 4,096 distinct chunks in a document is not the grid's: the document's loader
counts it across worlds.

## Operations

Reading: `get(cell)` (0 outside the world), `read_rect`, `bounds` (reads only the chunks on the outer rows and
columns), `chunks()` and `chunks_in(range)` in the stored order, `chunk_count`, `filled`.

Editing (each returns an `Edit`: for every changed chunk its key and the chunk before and after, in the stored order,
so a history entry and a patch are built from it without scanning the world):

- `set_cells`, `set_cell`, and `paint_path(grid, points, value)`: the cells a dragged pointer passes over, scene
  points joined by straight segments, each step to a side neighbour (no holes, no diagonal-only joins); the walk of
  Place (a block) and Break (0).
- `fill_rect`, `clear_rect`: a filled or cleared rectangle; clearing visits only the chunks there are.
- `flood_fill(start, value, cap)`: the cells joined to `start` by their sides that hold its value. An area larger than
  the cap changes nothing and returns `FillTooLarge`, so a fill never stops half done. Filling empty cells is bounded
  by the cap and the edges of the world.
- `move_rect(Move { from, dx, dy, copy, overlay })`: move or copy a rectangle by whole cells. `Overlay::Blocks` (the
  default) lands only the rectangle's blocks, leaving what is under its empty cells; `Overlay::Whole` clears under
  them too. A rectangle that would land outside the world is refused.
- `replace_value(from, to)`: one value by another everywhere (`to` = 0 removes a block); chunks without it keep their
  identity. Replacing empty cells is refused.
- `Edit::merge` joins the steps of a gesture into one edit, `Edit::inverse` swaps it, and `World::apply` and
  `World::revert` put a world in the state after or before an edit (redo and undo, by chunk handles).

**Carry forward.** `later.carry_forward(before, after)` (or `carry_edit(edit)`, from what an edit returned) applies an
edit made at one key to a later key: each cell the edit changed takes the edit's value where the later world still
held the cell's old value, and keeps its own where it differs. A chunk the later world shares with `before` becomes
`after`'s chunk itself, and chunks the edit did not touch stay the later world's own, so every key after an edit
shares the edited chunks wherever nothing else changed them.

**What appears and vanishes.** `world.changes_to(&next)` lists each cell whose value differs (`CellChange { cell,
before, after }` with `appeared`, `vanished`, `placed`), chunk by chunk, skipping shared chunks unread: what a
breaking or placing effect needs at a key.

**Building.** `Builder` makes a world at once (bringing in a build): `push_run` (a run of one value), `push_row`,
`push_chunk` (4,096 values) and `set`, written into unshared chunks with the limits checked on each push; a later push
overwrites an earlier one, and a run of empty cells makes no chunk. `finish` drops empty chunks, sorts and shares the
rest.

**The stored form.** `to_stored()` gives `at: [cx, cy, …]` sorted by row then column and `cells`, the world's own
chunks (nothing copied until the caller turns them into the document's numbers). `World::from_stored(at, cells,
max_value)` reads the arrays as numbers and refuses coordinates that are not whole or lie outside the world, chunks
out of order or listed twice, more than 1,024 chunks, a chunk that does not hold 4,096 cells, and values that are not
whole numbers from 0 to `max_value`; a chunk stored all empty is dropped. The crate takes plain numbers rather than
`styk-doc` values: the loader passes a `Nums` array's `iter()`, and the grid stays free of the store.

## Geometry

`Grid::new(cell, origin_x, origin_y)`: square cells of `cell` scene units, cell (0, 0) with its top-left corner at the
origin; cell `(i, j)` covers `[ox + i·cell, ox + (i+1)·cell)` across and the same down, so a point on a border belongs
to the cell right of it (below it). Every caller maps through it, so the pointer, drawing, culling and effects agree to
the unit.

- `cell_at(x, y)`: the cell of a scene point, exact for every finite point (the division's rounding is corrected
  against the exact border, which is an integer), negative coordinates included.
- `cell_rect(cell)` and `chunk_rect(key)`: the squares in scene units.
- `cells_in(rect)` and `chunks_in(rect)`: the cells and chunks of the world a scene rectangle meets, edges included,
  clamped to the world; `None` when it misses the world.
- `segment_cells(a, b)` and `path_cells(points)`: the walk `paint_path` uses. Where a segment passes exactly through a
  cell corner it steps across first, then down. Both ends must lie in the world.

## Measured

`cargo test --release -p styk-blocks --test suite -- timing:: --nocapture` prints, and asserts nothing about speed,
the time of building a million cells, the stored form both ways, a 10,000-cell flood fill and its undo, a line of
1,000 cells, carrying it into a later key and comparing a million-cell world with its edited copy. In a debug build on
the development machine (2026-11-14) these took 4.3 ms, under 0.1 ms and 3.8 ms, 1.0 ms and under 0.1 ms, 0.12 ms,
under 0.1 ms and 0.06 ms, against the budgets of [BLOCKS.md](../BLOCKS.md) (a 10,000-cell fill or its undo within
100 ms, a paint step within 0.3 ms).

## Drawn

A chunk is drawn by one `K_BLOCKS` record of the draw list ([rendering.md](rendering.md#blocks) has the whole of it). What
the grid hands the encoder, and what the encoder must keep to:

- **The cells, not a copy.** `DrawList::blocks` takes any shared array of 4,096 `u16` (`styk_draw::BlockCells`, from an
  `Arc` of an owner of `[u16]`), row-major as a chunk holds them, and the GPU keeps what it uploaded by the array's
  allocation. The encoder hands each chunk the typed view holds, once a list however many records draw it (onion skins
  of keys that share it), so a chunk that did not change is never uploaded again. `Chunk` (this crate) does not hand out
  its cells as an `Arc` of their own: the typed view keeps an `Arc<[u16; 4096]>` a chunk, or `Chunk` gains
  `impl AsRef<[u16]>` and the view keeps `Arc<Chunk>`.
- **The world's placement, once.** Every record of a world names the world's corner (the top-left corner of chunk
  (0, 0): `Grid`'s origin, under the layer's and any movieclip's transform), its edges of one chunk (`64 · cell` along x
  and along y, transformed) and the chunk's `ChunkKey`; both renderers compute every corner from those, so chunks meet
  exactly under any transform. Cell `(x, y)` of a chunk is
  `Grid::cell_rect` of its cell: the same squares the pointer, culling and effects use.
- **The palette in rows.** Three rows of `paints` a palette entry (`styk_draw::BlockRow`): where its picture and current
  frame are in the atlas, its mean colour (premultiplied), its tint; a cell value `n` draws entry `n − 1`, as stored. An
  animated block's frame changes its rows only.
- **Its mean below two pixels.** `BLOCK_MEAN_BELOW` is the cutoff the encoder writes (`c.x`).

## Not built yet

Everything above the grid ([BLOCKS.md](../BLOCKS.md), *Block layers*): the layer record and its validation, the
palette, the `_styk.blockWorlds` lazy table and the typed view in `styk-eval`; the encoding of `K_BLOCKS` records (the
record and both renderers are built: *Drawn*); the commands (`createBlockLayer`, the paint gesture, `fillBlocks`, `clearBlocks`, the move gesture,
`importBlockWorld`) and their history entries; the `blockAt` and `blockChanges` queries; the interface; breaking,
placing and drops. Each is written into this page by the change that builds it.
