# Engine: block layers

The engine's side of block layers ([BLOCKS.md](../BLOCKS.md) is the feature's contract). Built so far: the grid,
`engine/crates/styk-blocks`, a pure crate with no dependencies that owns the cells of a block layer and every
algorithm on them, and [the document's side](#the-documents-side): what a document stores, the checks on opening, the
typed views and the structure commands. The grid knows nothing of documents, drawing or the interface; the typed view
(`styk-eval`), the commands (`styk-edit`), the paint gesture and bringing in a build call it.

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
whole numbers from 0 to `max_value`; a chunk stored all empty is dropped. It is three steps a caller can also take one at
a time: `stored_keys(at)` reads the coordinates, `Chunk::from_stored(numbers, max_value, index)` one chunk, and
`World::from_chunks` puts chunks together keeping their identity, which is how the loader reads a chunk several worlds store
once. The crate takes plain numbers rather than `styk-doc` values: the loader passes a `Nums` array's `iter()`, and the grid
stays free of the store.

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

## The document's side

What a document holds of its block layers, how the editor's load checks it, the typed views evaluation reads and the
structure commands. Painting cells and drawing them build on these.

### Stored

- **The layer.** `_styk.layers.byId[id].blocks = {version: 1, cell, origin: {x, y}, shade: {darken, tint}}`: `cell` a whole number of
  scene units from 4 to 128, the origin (where the top-left corner of cell (0, 0) is) whole scene units within ±8,388,608 (a cell
  corner is then within 2²⁴ of the scene's origin, exact in `f32`), `darken` from 0 to 1, `tint` `#rrggbb` or `null`. Never beside
  `drawing`. `content::layer_kind` (engine) and `layerKind` (`src/layers.mjs`) read a layer's kind from the record.
- **The palette.** `_styk.blockPalette = [{id, name, data_url, frames, frametime, order?, tint?, mean, source?}, …]`, at most 4,095
  blocks, each `id` (1 to 200 characters) its own. `data_url` is a PNG data URL (at most 8 MiB of text) holding `frames` square frames
  stacked downwards; `frametime` counts game ticks (20 a second) a frame shows, `order` (frames below `frames`) the order they show in;
  `mean` is `[r, g, b, a]`, what a cell too small to show its picture is drawn in. A cell holds a block's index plus one, so a block
  keeps its place for good: nothing removes one.
- **The worlds.** `_styk.blockWorlds[id] = {version: 1, layer, at, cells}`, the stored form of [The grid](#the-grid) (`at` the chunk
  coordinates in the stored order, `cells` one array of 4,096 numbers a chunk), `layer` a block layer. Ids are `world-<n>` (the
  commands take the next number; the load accepts 1 to 100 letters, digits, `-` and `_`). A lazy table of records by key in the read
  view that the interface never reads ([document.md](document.md)): a patch names the worlds a call added, changed or removed (`lz`) and
  never carries their cells. Arrays the tree shares are written to a file once ([document.md](document.md), "Saving a project"), and
  reading the file shares them again, so the chunks keys share stay shared across a save.
- **The carriers.** A key of a block layer shows one object of a carrier figure: one picture segment with a transparent pixel, and
  `_styk.blocks = {version: 1, world}` naming the world it shows, as a drawing cel's definition names its cel (`blocks::carrier`).
  Each key has its carrier and its world; worlds a copy made share every chunk with the world they copied.

### Checked on opening

`styk_edit::load::blocks`, beside the drawing layers' checks, with a message key for each refusal: a layer record that is not as
above (`errors.layers.invalidBlockLayerMetadata`); a palette over its limits or a block without its fields
(`errors.blocks.invalidBlockPalette`) or with another's id (`blockIdsMustBeUnique`); a world that breaks the grid's limits or is not
4,096 whole numbers a chunk (`invalidBlockWorld`), holds a block the palette lacks (`aCellHoldsABlockThePaletteLacks`) or belongs to a
layer that is not a block layer (`aBlockWorldNamesALayerThatIsNotABlockLayer`); more than 4,096 distinct chunks in the document,
counted by the array a chunk is stored in (`tooManyBlockChunks`); a carrier that is not one picture or names no world
(`invalidBlockCarrier`); a key of a block layer showing more than one figure of the layer, one that is not a carrier, or a world of
another layer (`blockLayersHoldOneWorldPerKey`), or a world the document lacks (`aBlockKeyNamesAMissingWorld`). A chunk several worlds
share is read once. A figure a key of a block layer shows beside its carrier is given the default layer and counted as a repair, by
the repair that mends a drawing layer (`drawings::repair_assignments`, for any layer whose keys own their content). Fields this build
does not know are kept. Nothing panics on a damaged document (`styk-edit/tests/load_robust.rs`).

### Typed views

`styk_eval::blocks`, read by the loader once and shared between revisions:

- `Layers::blocks` and `Layers::block_layer(id)`: each block layer's `BlockLayer {cell, origin, darken, tint}` and its `grid()`. A
  record that does not make sense is read as a layer without blocks.
- `Document::block_palette`: a `BlockDef` per block (`id`, `name`, `image` interned in `Document::images` as every picture is, so blocks
  that show one picture share an image, `frames`, `frametime`, `order`, `tint`, `mean`); `BlockDef::frame_at(seconds)` is the frame
  shown. Each entry is read once by its record, the whole palette shared while its array is unchanged.
- `Document::block_worlds`: each world as a `BlockWorld {layer, world}`, its `styk_blocks::World` put together from chunks the loader
  reads once by the address of the stored array (`Chunk::from_stored`, `World::from_chunks`), so keys, history entries and copies that
  share a chunk share its typed form. A world that cannot be read is left out with a note.
- `Figure::block_world`: the world a carrier names.
- Released with the document: every cache holds its record or array weakly (`Loader::release_unused`).
- `Parallax::of_layer(id)`: a layer's parallax offset in a frame, for what places a layer's cells.

A carrier is drawn as its world's chunks ([Drawn](#drawn)); what is under a point and what a key changes are the session's reads
([Queries](#queries)).

### Commands

`styk-edit/src/blocks/`, listed in `src/engine/engine-commands.mjs`, each one history entry:

- `createBlockLayer(name, {cell, origin, darken, tint, index, folderId})`: the layer (cell size the canvas height over 22.5 unless
  given) with its first key showing an empty world.
- `setBlockLayer(id, {cell, origin, darken, tint})`: a `layers` entry; no world changes (a cell is an index into the grid).
- `addBlockDefinitions([block, …])` answers each block's cell value; a block the palette has keeps its place and picture.
  `replaceBlockPictures([{id, data_url, frames, frametime, order, mean, source}, …])` changes pack by id. Both are a `block-palette`
  entry holding the palette before and after (weighed by the blocks that differ).
- Keys are the timeline's own commands. On a block layer `sheetInsertKey` makes a blank key (an empty world) or a copy, and
  `sheetDuplicateFrameAfter` the next frame as a copy (`Editor::content_key`, `next_content`, shared with drawing layers); a copy
  inside `sheetMoveFrames`, the timeline's paste (whose clipboard carries the worlds of its carriers) and the drawing key all fork the
  content a definition owns through one helper, `Editor::fork_content` (`styk-edit/src/content.rs`): a cel gets a cel of its own, a
  carrier a world of its own, a copy of the world that shares every chunk, on the layer it lands on. The worlds a `layer-sheet` entry
  adds or removes ride in it (`SheetBlocks`), weighed by their records and 8 KiB for each chunk of a removed world.
- `deleteLayer` on a block layer takes its worlds in the same entry (its carriers and their poses stay, as a deleted drawing layer's
  cels do); the layer that takes a deleted layer's figures and the default is not a block layer when another can.
- Refused, with a message key: a figure on a block layer (`blockLayersHoldOnlyBlocks`, the sheet writer's rule), moving figures onto
  or off one (`blocksStayOnTheirBlockLayer`), a key that is not Hold (`blockKeysHoldTheirWorld`), pasting block keys on another kind of
  layer (`pasteBlockKeysIntoBlockLayers`), and for now an effect on a carrier (`blockLayersHaveNoEffectsYet`: an effect raster over a
  world has no bound). A carrier is not copied by the figure clipboard: its blocks are copied with their keys.

### Measured

`cargo test -p styk-engine --test save -- million --nocapture` prints, and asserts nothing about speed, a world of a million cells
(680,164 filled, terrain-like) over twenty keys that each share all but one chunk with the key before (5,120 chunks listed, 275 distinct):
on the development machine (2026-11-14, a debug build with optimization, other jobs running) the load's checks took 10 ms, a save 25 ms,
opening the file 33 ms, the typed views 12 ms and a second save 25 ms, to the same bytes; the file is 57,312 bytes, every shared chunk
written once and read back shared. What a world costs in memory is in [memory.md](memory.md).

## Drawn

A chunk is drawn by one `K_BLOCKS` record of the draw list ([rendering.md](rendering.md#blocks) has the record and both
renderers). The encoder (`styk-eval/src/drawlist/blocks.rs`) draws a block layer's carrier, in its item's place, as the
world it names:

- **One record a chunk, in the carrier's place.** The carrier's object is an ordinary object of the frame, so its records
  take the layer's place in painter order, the object's group, hidden figures and onion skins (an onion skin's records draw
  their coverage in its colour, `F_TINT`) as anything else does. A carrier whose world or layer is not there draws its
  transparent pixel, as before.
- **The cells, not a copy.** `styk_blocks::Chunk` is an owner of `[u16]` (`impl AsRef<[u16]>`), so the typed view's
  `Arc<Chunk>` is handed to the list as it is (`styk_draw::BlockCells`) and the GPU keeps what it uploaded by the chunk's own
  allocation: a chunk that did not change is never uploaded again. Each chunk is one entry of `DrawList::blocks` however many
  records draw it (onion skins of keys that share it, the camera image draws the frame twice): an encoded object names its
  chunks by references of its own, which putting the list together maps (`blocks::Refs`), and a list never names more than
  `BLOCK_LIST_CHUNKS` (a chunk past them names an index the renderers draw nothing of).
- **The world's placement, once.** Every record of a world names the world's corner (the top-left corner of cell (0, 0)),
  its edges of one chunk and its `ChunkKey`, through the carrier's placement (`styk_eval::blocks::Placement`: where the
  carrier's item puts layer space's origin and unit vectors). A carrier rests at the origin with its segment along x, so
  outside movieclips the placement is the identity and the corner and edges are the grid's own numbers (`origin`, `64 ·
  cell`), exact in `f32`; inside a movieclip the clip's turn, scale and mirroring come with the carrier's item. Drags and
  parallax move the carrier's object as a whole: `Out::translate` moves a record's corner (`a.xy`) and nothing else, so cell
  `(x, y)` is drawn on `Grid::cell_rect` of its cell moved by the layer's parallax, the square `blockAt` answers.
- **The layer's shade as the colour.** `color` is the layer's tint (white without one) times `1 − darken`, rounded per channel,
  with the carrier's opacity.
- **The palette in rows, once a list.** Three rows of `paints` a block (`styk_draw::BlockRow`): where its picture and current
  frame are in the atlas (a picture without a place names page `u32::MAX` and draws its mean colour), its mean colour
  premultiplied, its tint. A document's rows are made once a list, the first time one of its worlds is drawn, and shared by
  every record of every world of it (a movieclip's document has rows of its own). The frame of an animated block is
  `BlockDef::frame_at(tick / fps)` at the frame's tick (`Overrides::tick`, which every caller sets: prepared frames, the stage,
  exports, thumbnails, the command line); onion skins draw their worlds with the frame's rows. A list at another tick differs
  in those rows only.
- **Its mean below two pixels.** `BLOCK_MEAN_BELOW` is the cutoff the encoder writes (`c.x`).
- **Encoded every frame.** What a carrier draws depends on its world, on a draft in its place and on the palette's
  animation, none of which its object's build says: the encoder's memory never keeps a carrier (`EncodeMemory`), and an onion
  skin that draws a world is not kept between frames. A carrier costs a record a chunk to encode (a world holds at most 1,024).
  A list encoded over the one before it is the list encoded whole (`tests/blocks.rs`), and its unchanged records are not
  reported as changed (`ListChanges` compares them).
- **Measured as its cells.** `app_bounds` measured against the document (`ImageSizes::carrier_bounds`) gives a carrier the
  rectangle of its world's filled cells, placed, where it gave its transparent pixel: what alignment, centring and a camera
  fitted to a selection read. A click on artwork never picks a carrier (`styk_export::pick`): a world would cover everything.
- **Culled.** A prepared frame drops a chunk whose quad lies outside the artboard after parallax (`cull_outside`). The editing
  view keeps every record: a world holds at most 1,024 chunks, a record outside the view costs the GPU one quad's vertices
  and nothing else (no fragment, and `BlockStore::prepare` uploads only the chunks a frame draws), and the CPU's coverage
  loop clips it at once.

### What the session draws instead (`Overrides::block_worlds`)

A gesture that changes cells (the paint gesture, a move) keeps its draft in the session and has the stage draw it, without
storing or publishing anything until it ends. The draft reaches the encoder as worlds drawn in place of the stored ones, by
world id:

```rust
// styk_eval::drawlist::Overrides
pub block_worlds: &'a [(&'a str, &'a styk_blocks::World)],
// styk_engine::edit::EditOptions: the same, handed to the overrides as it is (`styk_eval::blocks::World` is the grid's
// `World`, re-exported for crates that do not depend on `styk-blocks`)
pub block_worlds: &'a [(&'a str, &'a styk_eval::blocks::World)],
```

- A carrier whose world id (`Figure::block_world`) is listed draws the `World` given; every other carrier draws its stored world
  (`Document::block_worlds`). The world keeps the layer, grid and shade of the stored world of that id; an id the document lacks
  draws nothing. Empty (the default) draws every stored world: prepared frames, exports and thumbnails never pass any.
- The worlds are borrowed for the call: the session keeps its draft as it likes (a `World` is a vector of shared chunks, so a
  draft that copies the chunks a step changes and shares the rest is what `styk_blocks` edits give) and lends it per frame.
- The stage keeps what it was last given (`Stage::block_worlds`, a `Vec<(String, World)>` in `styk-wasm`, set by whatever shows the
  session's frame) and lends it to `EditOptions` each draw. The edit frame's list is encoded again when a world given differs from
  the one the last list drew (compared by `World` equality: chunk by chunk, by identity first, so a step costs the chunks it
  changed), and never kept otherwise.
- A draft is drawn at the tick on show with everything a stored world gets (shade, parallax, onion skins of the keys that
  show the same world id). Only the root document's worlds are overridden: a gesture edits the document on show.

## Queries

Reads of the session (`styk-edit/src/blocks/queries.rs`): nothing changes. The interface asks through its shown reads
(`editor._shown.blockAt`, `blockChanges`; `SESSION_QUERIES` in `src/engine/engine-commands.mjs`). Both find the world a block
layer shows at a tick by evaluating the frame at it (the carrier the frame holds on the layer, so retiming and holds are the
frame's), and place it through the carrier as the encoder does.

- **`blockAt({layer, tick, x, y, camera})`**: the cell under the scene point `(x, y)` at `tick` (the playhead when not given),
  through the scene camera's parallax with `camera` (playback's offset at the tick): `{cell: [x, y], value, id, name, rect: [x, y,
  width, height], world}`, `value` 0 and `id` and `name` null for an empty cell, `rect` the cell's square as the stage draws it
  (the bounds of the placed square inside a turned movieclip). `null` where the layer shows no world at the tick or the point lies
  past the world's limits. Refused (`errors.blocks.chooseABlockLayer`) for a layer that is not a block layer. A point on a border
  belongs to the cell right of it and below it (`Grid::cell_at`).
- **`blockChanges({layer, tick})`**: the cells whose value differs between the tick before `tick` and `tick` (a key there):
  `{key, world, before, total, cells: [x, y, before, after, …]}`, found chunk by chunk with the chunks the two worlds share skipped
  unread (`World::changes_to`). `key` is false and `cells` empty inside a hold; at the first key every cell of its world appears.
  A key that changes more than 65,536 cells (`MAX_LISTED_CHANGES`) says how many in `total` and lists none: a breaking or placing
  effect is about a few cells.

## Not built yet

The paint gesture (`beginBlockPaint` and the rest), `fillBlocks`, `clearBlocks`, the move gesture, `importBlockWorld` and their
history entries; the interface; breaking, placing and drops. Each is written into this page by the change that builds it.
