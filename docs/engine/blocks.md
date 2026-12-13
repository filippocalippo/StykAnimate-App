# Engine: block layers

The engine's side of block layers ([BLOCKS.md](../BLOCKS.md) is the feature's contract). Built so far: the grid,
`engine/crates/styk-blocks`, a pure crate with no dependencies that owns the cells of a block layer and every
algorithm on them, [the document's side](#the-documents-side): what a document stores, the checks on opening, the
typed views and the structure commands, and [editing](#editing) the cells: the paint and move gestures, fill, clear,
replace and bringing in a world. The grid knows nothing of documents, drawing or the interface; the typed view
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
- `move_rect(Move { from, dx, dy, copy, overlay, flip })`: move or copy a rectangle by whole cells. `Overlay::Blocks` (the
  default) lands only the rectangle's blocks, leaving what is under its empty cells; `Overlay::Whole` clears under
  them too. `Flip { x, y }` mirrors it within itself as it lands (a flip in place is a move by 0, 0). A rectangle that
  would land outside the world is refused.
- `replace_value(from, to)`: one value by another everywhere (`to` = 0 removes a block); chunks without it keep their
  identity. Replacing empty cells is refused.
- `paste(&other)`: another world's blocks laid over this one (bringing in a build): its empty cells leave what is under
  them, and where this world has no chunk the other's chunk itself is taken, shared.
- `map_values(table)` (not an edit: it answers a new world): every value `v` read as `table[v − 1]`, a build's own palette
  turned into a document's; a table that changes nothing shares every chunk.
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

**The packed form.** A world as bytes, for handing a whole build from one thread to another (`packed.rs`; `to_packed`,
`from_packed(bytes, max_value)`, `packed_len(chunks)`), little-endian: `SBW1`, the count of chunks `n` (`u32`), each chunk's `cx`
and `cy` (`i16` each) in the stored order, then each chunk's 4,096 cells (`u16` each), row-major, and nothing after: 8 + 8,196 `n`
bytes, two megabytes for a million cells. Reading refuses another length or start, more than 1,024 chunks, a chunk out of order,
listed twice or outside the world, and a value above `max_value`; a chunk packed all empty is dropped.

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
  Each key has its carrier and its world; worlds a copy made share every chunk with the world they copied. The read view's row of a
  carrier's figure type (`styk_edit::figure_row`) has the kind `Blocks`, so the figure library never lists it as a figure.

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
  `replaceBlockPictures([{id, data_url, frames, frametime, order, tint, mean, source}, …])` changes pack by id: what a pack decides
  about a block (its picture, frames, frame time and order, tint and mean colour, and where the picture came from) is replaced whole,
  so a field a record leaves out goes (a still picture loses the old order, an untinted one the old tint; `frames` and `frametime` are 1
  when not given), and the id, the name and fields this build does not know stay. Both are a `block-palette` entry holding the
  palette before and after (weighed by the blocks that differ).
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
  layer (`pasteBlockKeysIntoBlockLayers`), and an effect on a carrier (`blockLayersHaveNoEffectsYet`; the layer's own Break and Place go on the layer, [Breaking and placing](#breaking-and-placing): an effect raster over a
  world has no bound). A carrier is not copied by the figure clipboard: its blocks are copied with their keys.

### Measured

`cargo test -p styk-engine --test save -- million --nocapture` prints, and asserts nothing about speed, a world of a million cells
(680,164 filled, terrain-like) over twenty keys that each share all but one chunk with the key before (5,120 chunks listed, 275 distinct):
on the development machine (2026-11-14, a debug build with optimization, other jobs running) the load's checks took 10 ms, a save 25 ms,
opening the file 33 ms, the typed views 12 ms and a second save 25 ms, to the same bytes; the file is 57,312 bytes, every shared chunk
written once and read back shared. What a world costs in memory is in [memory.md](memory.md).

## Editing

What changes the cells of a block layer: `styk-edit/src/blocks/` (`gesture.rs` the gestures, `commands.rs` the single calls,
`landing.rs` where an edit lands, `worlds.rs` what it writes and its history entry), every call listed in
`src/engine/engine-commands.mjs`. Every call takes one object of arguments; `layer` is the active layer and `tick` the playhead
when not given.

- **Points** are in the scene units of the layer's grid (`Grid`), before the parallax the stage may draw the layer with: the
  interface takes the layer's parallax offset off a pointer it shows through the camera. A rectangle of cells is
  `cells: {x0, y0, x1, y1}` (corners included, either order) or `corners: [a, b]` (the cells under two points).
- **A block** is a palette value (`null` or 0 for empty) or a block's record (`{id, name, data_url, …}` as
  `addBlockDefinitions` takes it): one the palette has is its value by id; one it lacks is added by the edit in the same entry,
  and the cells the edit places take the value the palette gives it.

### The gestures

- **Paint.** `beginBlockPaint({layer, tick, tool, block})` (`tool` `place`, the default, `break` or `box`) opens it and changes
  nothing. `updateBlockPaint({points})` (Place, Break: the points since the last update, joined to the last one by the grid's
  path walk, `World::paint_path`) or `updateBlockPaint({corners: [a, b]})` (Box: the rectangle between them, made again over
  the world the gesture started from at each update) changes the draft alone and answers whether it did. `commitBlockPaint()`
  lands it as one entry; `cancelBlockPaint()` drops it.
- **Move.** `beginBlockMove({layer, tick, cells | corners, copy, whole, flip: {x, y}})` (a copy leaves its source; `whole` lands
  the rectangle's empty cells too, clearing what they cover), `updateBlockMove({dx, dy, copy, whole, flip})` (scene units from
  where it began, rounded to whole cells; the options change when given), `commitBlockMove()`, `cancelBlockMove()`. Begin and
  update answer the rectangle where it lands; an update the grid refuses leaves the move where it was.
- **The draft.** The session holds the gesture (`Editor::block_gesture`): the world on show at its tick, the draft (an
  `Arc<World>`, the world on show with the gesture so far) and the `Edit` from one to the other, a paint stroke's steps
  merged into one (`Edit::merge`). A paint step costs the chunks it crosses: the draft's list of chunk handles (at most
  1,024) is copied when something still holds the previous draft (the stage, the call's rollback snapshot), and of the
  cells only the chunks the step writes (8 KiB each). Nothing is stored, published
  or patched until the commit: the answer to an update carries an empty patch.
- **What the stage draws.** `ShownScene::blocks` holds the draft as a `BlockOverlay {world, cells}` and
  `ShownScene::block_world(id)` answers the cells to draw for a world id: the draft for the world on show, `None` (the stored
  world) for every other, and `ShownScene::block_worlds()` lists them by id as the encoder's `Overrides::block_worlds`
  (`&[(&str, &World)]`) takes them: the stage that shows the session's frame (`Stage::edit_session`) keeps them and lends them
  to each draw. A frame whose only change is the draft is the frame and scene held before, with the new draft: nothing is
  converted or built again.
- **A step crosses as its arguments alone.** `updateBlockPaint` and `updateBlockMove` change the draft and nothing else, so the
  owner sends them through `EditSession.gesture_step(method, args)` (`Session::gesture_step`), not as calls: no view is read (the
  gesture holds its layer and tick), no snapshot is taken (a step is atomic: one the grid refuses leaves the gesture as it was),
  nothing is published, and the answer is the step's result alone (`{status, result}`, or the refusal's key). As a call, a step
  read the whole view and answered the session's state, which the interface then adopted: the step was a few percent of it.
- **What the interface is told.** Every answer to a call carries `blockGesture`: `null` between gestures, else
  `{kind: 'paint' | 'move', layer, tick, world, tool, rect}` (`world` the world its draft is drawn over, `rect` a box's or a
  move's rectangle where it lands).
- **Ends.** Undo and redo drop an open gesture first (its draft was made over the world the entry changes); a gesture begun
  while another is open lands the other first (its pointer went up without a commit); a commit that is refused (the
  document would hold too many chunks) drops the gesture, nothing changed. A block the palette lacks has no
  picture until the commit adds it, so the stage draws nothing for it during the first stroke: the interface adds a block
  when a person chooses it.

### Where an edit lands

Every edit, a gesture's or a single call's, lands one way (`Editor::land`):

- **Auto key on.** An edit at a tick that is not a key of the layer makes a key there, the timeline's own copy of the key on
  show (`Editor::content_key`), whose world shares every chunk with the world on show; at a key's tick it edits that key's
  world. Past the layer's end the new key copies the last one.
- **Auto key off.** The edit changes the world on show, for its whole hold. Where nothing is on show (past the layer's end,
  before its first key) it is refused (`errors.blocks.noBlocksHereToEdit`).
- **Carried forward.** Then the edit goes into every later key of the layer (`World::carry_edit`): each cell the edit changed
  takes the edit's value in a later key wherever that key still held the cell's old value, and keeps its own where it
  differs; a later key's chunk that was the edited key's own chunk becomes the edited chunk itself, so keys go on sharing
  chunks wherever nothing else changed them. A blank key is an empty world: a block placed on an empty cell carries into
  it, a block broken does not reach it.
- **Landed on the world as it is.** The target is resolved again when the edit lands and the edit carried onto the world as
  the document holds it then, so a gesture over a world another call changed meanwhile changes each cell only where it
  still held what the gesture found.
- **One entry.** The palette's new blocks (`block-palette`), the new key (`layer-sheet`, with its world) and the worlds
  (`block-worlds`) are one batch; an edit that needs neither is the `block-worlds` entry alone. Before it writes, the
  document's distinct chunks are counted: an edit that would take it past 4,096 is refused (`tooManyBlockChunks`), so no
  edit makes a file that would not open. They are counted by array only when its worlds list more chunks than that (keys
  share most of theirs, so a document of twenty keys of 85 chunks lists 1,700 and is never counted).

### The single calls

- `fillBlocks({layer, tick, x, y, block, mode})`: the cells joined by their sides to the cell under `x`, `y` that hold its
  value take `block` (`mode` `same`, the default); `mode` `air` fills only empty cells, so a fill started on a block changes
  nothing (`false`). An area larger than `FILL_CAP` (65,536 cells) changes nothing and is refused naming the cap
  (`theAreaToFillIsTooLarge`, `{cells}`).
- `clearBlocks({layer, tick, cells | corners | all})`: a rectangle, or every cell of the key with `all`.
- `replaceBlocks({layer, tick, from, to, scope})`: every cell of block `from` (one the palette has, by value or id) takes `to`
  (`null` removes it; a block the palette lacks is added): in the key at `tick` by the rules above (`scope` `key`, the
  default), or in every key of the layer (`scope` `layer`), where a chunk keys share is replaced once and stays shared, and
  nothing is carried (every key is edited).
- `importBlockWorld({layer, tick, world, blocks, replace})`: a world built elsewhere lands over the key by the rules above:
  its blocks land and its empty cells leave what is under them (`World::paste`, which takes a chunk the key lacks as it is),
  or with `replace` the key holds the build alone. `world` is the stored form (`{at, cells}`), or the packed form beside the
  arguments (below). `blocks`, when given, is the build's own palette, cell value `v` meaning `blocks[v − 1]`: the blocks the
  document lacks are added and the cells renumbered (`World::map_values`); without it the values are the document's own,
  and one beyond the palette is refused (`aCellHoldsABlockThePaletteLacks`).

### A world from JavaScript

A build brought in from a schematic, structure or Litematica file is read and packed on its own worker
([BUILDS.md](../BUILDS.md)), which hands this call the packed world and the build's palette as `blocks`.

A build is made on a worker (the grid's `Builder`, or any writer of the packed form) and handed over as bytes, never as a
number per cell in text. The packed form ([The grid](#operations)) of a million cells is two megabytes; a worker hands its
buffer over by transfer, without a copy, and the call copies it once into the module's memory.
`editor.importBlockWorld({world: bytes, …})` with a `Uint8Array` or an `ArrayBuffer` crosses through
`EditSession.call_with_world(method, args, view, bytes)` (`styk-wasm`), the arguments carrying `world: null`; the owner
(`src/engine/engine-owner.mjs`) routes it. `Session::call_with_world` reads the form with its limits checked
(`World::from_packed`: a damaged form answers `invalidBlockWorld`, more than 1,024 chunks `tooManyBlocksInAKey`) and hands
the world to the call in progress alone; the command checks its values against the palette. The call reserves four times the
packed size of working memory, what reading it and writing it into the document's arrays take.

### History

`CommandKind::BlockWorlds {worlds}` (`kind: 'block-worlds'`) holds each world it changed by id with its record before and
after. `worlds::written` writes an edit into a record: every chunk array the edit did not touch is the array it was, a chunk
the edit made is one array however many worlds take it (a commit carried into twenty keys shares its new chunk in all of
them, and a file writes it once), a chunk the edit emptied goes, and `at` is kept when no chunk came or went. Undo and redo
put the records back as they were. The entry weighs the arrays of the chunks that differ between before and after, each once
across the entry at its size in memory (16 KiB for the store's 4,096 single-precision numbers), the `at` arrays and the ids;
an unchanged chunk is the document's and costs the entry nothing. A world's arrays before and after are compared place by place
(an edit keeps every array it did not touch where it was), and only those that differ are looked for in the other list. It counts in the history's shared budget (48 MiB by
default), and the oldest entries go when it is spent (`tests/blocks_edit.rs`). In the read view a world is a lazy record
named by its id: a patch names a changed world's record whole (`styk_edit::patch` stops there rather than naming each changed
chunk inside it) and the lazy table turns that into the world's name (`lz`), so the view never holds cells and nothing
writes it in place; verify mode, which fetches every record to compare it, holds them as the session does.

### Refusals

With their message keys (`errors.blocks.*`, `src/locales/en-features/errors.mjs`): a layer that is not a block layer
(`chooseABlockLayer`), hidden or locked (`showAndUnlockBeforeEditingBlocks`, with its name), nothing on show to edit without
Auto key (`noBlocksHereToEdit`), a cell beyond the world's edge (`outsideTheWorld`), a key spread over more than 1,024 chunks
(`tooManyBlocksInAKey`), a document past 4,096 distinct chunks (`tooManyBlockChunks`), a fill beyond its cap
(`theAreaToFillIsTooLarge`), Place without a block (`chooseABlockToPlace`), replacing empty cells (`chooseABlockToReplace`), a
block not in the palette (`blockNotInPalette`) or not valid to add (`invalidBlock`), a full palette (`thePaletteIsFull`), a
world that is not one (`invalidBlockWorld`), and arguments that are not an edit at all (`invalidBlockEdit`). A refused call
changes nothing; a refused gesture update leaves the gesture as it was.

### Measured

`cargo test -p styk-edit --test suite -- blocks_edit::measured --nocapture` prints, and asserts nothing about speed, editing the
million-cell world above over twenty keys through `Session::call` (the view read, the command and the answer, as the
interface's thread pays for them past the module's boundary) and its steps through `Session::gesture_step`, as the interface
sends them. On the development machine (2026-11-15, the workspace's test build with optimization; the range of two runs): a paint
step 0.003 ms (median of 200, slowest 0.03 to 0.07 ms; 0.07 to 0.08 ms as a call), its commit, carried into nineteen keys, 0.97 to
1.00 ms with a patch of 952 bytes (1.3 to 1.4 ms before the weighing and the count of distinct chunks were made cheap); a
10,000-cell fill 2.3 to 2.8 ms, its undo 0.5 to 0.7 ms and redo 0.8 to 0.9 ms; a million cells brought in (2,098,184 bytes
packed) 15.5 to 18.0 ms, its undo 0.3 to 0.6 ms. Against [BLOCKS.md](../BLOCKS.md): a paint step within 0.1 ms through
the interface, a commit within 5 ms with a patch under 2 KB, a fill or its undo within 100 ms. The engine's publication of the
change and the stage's draw of it are not in these numbers; through the interface in the app (BLOCKS.md "Measured against") a
step is 0.05 ms and a commit 2.7 to 3.3 ms.

Where the time went before (a CPU profile of the app's own owner in Node, engine built with names: `node
scripts/engine-build.mjs --names`): a step as a call was 0.17 to 0.20 ms, of which the step itself (`update_block_paint`) was
under 0.01 ms and the rest the call's machinery (building, sending and reading the view, the publication's dispatch, the
answer's state, the interface adopting it). The commit's 3.4 to 4.4 ms went mostly to weighing the history entry (two hash sets
of chunk addresses for each of twenty worlds) and to counting the document's distinct chunks through a hash set, both now
replaced by the comparisons above; what is left is the carry into each later key and writing its record.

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
  `(x, y)` is drawn on `Grid::cell_rect` of its cell moved by the layer's parallax: the square `blockAt` answers, moved by the
  `parallax` it answers.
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
  A list encoded over the one before it is the list encoded whole (`tests/blocks.rs`). What it reports as changed
  (`ListChanges`, which the stage redraws a part of the frame by) counts a record whose bytes are the ones before but whose chunk
  (a draft's step puts another chunk behind the same index) or palette rows (an animated block's next frame) are not
  (`blocks::changed`); an unchanged record is not reported.
- **Measured as its cells.** `app_bounds` measured against the document (`ImageSizes::carrier_bounds`) gives a carrier the
  rectangle of its world's filled cells, placed, where it gave its transparent pixel: what alignment, centring and a camera
  fitted to a selection read. A click on artwork never picks a carrier (`styk_export::pick`): a world would cover everything.
- **Culled.** A prepared frame drops a chunk whose quad lies outside the artboard after parallax (`cull_outside`). The editing
  view keeps every record: a world holds at most 1,024 chunks, a record outside the view costs the GPU one quad's vertices
  and nothing else (no fragment, and `BlockStore::prepare` uploads only the chunks a frame draws), and the CPU's coverage
  loop clips it at once.

### Measured

- **The engine benchmark `blocks`.** `npm run perf -- engine --workload blocks-world --benchmark blocks` (the engine alone in Node on
  one thread, five rounds after a warm-up; 2026-11-15, the machine's reference work 2.34 ms a round): a frame at a key of the ground
  layer 0.61 ms (±0.005; its list holds 6 chunk records, the chunks on the artboard), a frame inside the hold 0.59 ms, `blockAt`
  0.067 ms, `blockChanges` at the key 0.32 ms (58 cells changed, the chunks the keys share skipped unread); 1.4 MB of engine memory
  at the peak of a round.
- **The processor's path, release build.** `cargo test --release -p styk-raster --test blocks -- timing --nocapture` (a frame of
  1,920 by 1,080 pixels all covered; 2026-11-15, two runs, the machine 13 to 28% busy): 1,008 visible cells (45 pixels a cell)
  55 to 59 ms whole and 17 to 18 ms in bands on four threads, 20,034 cells 83 to 91 and 27 ms, 200,256 cells 85 to 94 and 26 to
  28 ms, the frame alone 2.4 to 3.3 and 1.9 to 2.8 ms, one picture over the frame 64 to 74 and 20 to 24 ms; the graphics card
  0.25 to 0.46 ms for each. A frame of blocks costs the processor 0.8 to 1.5 times one picture over the same pixels
  ([rendering.md](rendering.md#blocks) has the table and why).

### What the session draws instead (`Overrides::block_worlds`)

A gesture that changes cells (the paint gesture, a move: [Editing](#editing)) keeps its draft in the session and has the stage
draw it, without storing or publishing anything until it ends. The draft reaches the encoder as worlds drawn in place of the
stored ones, by world id:

```rust
// styk_eval::drawlist::Overrides (`styk_eval::blocks::World` is the grid's `World`, re-exported for crates that do not
// depend on `styk-blocks`)
pub block_worlds: &'a [(&'a str, &'a styk_blocks::World)],
```

- **How it gets there.** The session hands the draft over with the frame on show (`ShownScene::block_worlds`). The stage takes
  that frame (`Stage::edit_session`, `EditScene::update_shown`) and keeps the draft on the edit frame's pose, so every draw of
  the edit frame lends it to the overrides: the stage's, and the camera monitor's, which draws a snapshot of the same pose. A
  frame shown without a session (`Stage::edit_frame`) has none. Playback, previews, thumbnails and exports draw prepared
  frames, which never pass any.
- **What draws it.** A carrier whose world id (`Figure::block_world`) is listed draws the `World` given, in the frame being
  edited only; every other carrier, and every carrier of an onion skin (another moment, which the commit may not change: with
  Auto key on it makes a key at the playhead), draws its stored world (`Document::block_worlds`). The world keeps the layer,
  grid and shade of the stored world of that id; an id the document lacks draws nothing. Only the root document's worlds are
  overridden: a gesture edits the document on show.
- **What it costs.** The pose holds the draft's chunk handles (16 bytes a chunk, the cells are the session's). The edit frame's
  list is encoded again when the draft differs from the one the last list drew (`World` equality: chunk by chunk, identity
  first, so a step costs the chunks it changed); nothing else of the frame is converted or built again. A draft is drawn at the
  tick on show with everything a stored world gets (shade, parallax).
- **A block the palette lacks** draws nothing in the draft until the commit adds it to the palette ([Editing](#editing),
  *Ends*): the interface adds a block to the palette when a person picks it, so the first stroke shows it.

## Queries

Reads of the session (`styk-edit/src/blocks/queries.rs`): nothing changes. The interface asks through its shown reads
(`editor._shown.blockAt`, `blockChanges`; `SESSION_QUERIES` in `src/engine/engine-commands.mjs`). Both find the world a block
layer shows at a tick by sampling its actual track (including retiming, interpolation and holds). A single independent
carrier needs no other layer. Joins, complex poses, native timelines and camera reads with parallax use a full frame;
the same frame gives both placement and camera offset. Both reads borrow the stored world. Only a point query builds
the carrier's geometry, placing it as the encoder does.

- **`blockAt({layer, tick, x, y, camera})`**: the cell under the point `(x, y)` at `tick` (the playhead when not given). The
  point and the answer are in the layer's own space, scene units before any parallax, the space the editing gestures take their
  points in ([Editing](#editing)): `{cell: [x, y], value, id, name, rect: [x, y, width, height], world, parallax: [dx, dy]}`,
  `value` 0 and `id` and `name` null for an empty cell, `rect` the cell's square (the bounds of the placed square inside a turned
  movieclip), `parallax` how far the stage seen through the scene camera moves the layer at the tick (playback's offset, with
  `camera`; zero without): a pointer shown through the camera is taken that much back before it is asked about, and the square is
  drawn that much moved. `null` where the layer shows no world at the tick or the point lies past the world's limits. Refused
  (`errors.blocks.chooseABlockLayer`) for a layer that is not a block layer. A point on a border belongs to the cell right of it
  and below it (`Grid::cell_at`).
- **`blockChanges({layer, tick})`**: the cells whose value differs between the tick before `tick` and `tick` (a key there):
  `{key, world, before, total, cells: [x, y, before, after, …]}`, found chunk by chunk with the chunks the two worlds share skipped
  unread (`World::changes_to_limited`). `key` is false and `cells` empty inside a hold; at the first key every cell of its world appears.
  A key that changes more than 65,536 cells (`MAX_LISTED_CHANGES`) says how many in `total` and lists none: a breaking or placing
  effect is about a few cells. The list is bounded even when both worlds are large. Against an empty world the count
  comes from each chunk’s filled-cell count; no cells are visited when the list is too large.

## Block entities

`convertBlockEntity({layer,x,y,expected?,tick?,cracks})` promotes one integer cell using the held world at the playhead.
The optional expected value and tick reject stale asynchronous choices. The transaction forks the current key if needed,
changes only matching cells through their uninterrupted exposure, and adds a normal figure layer in the same folder
with a copy of the world's parallax. No carrier or effect is added to the figure track.

A promoted figure has `_styk.blockEntity.version = 1` with its block metadata (including the combined tint) and two
image assets: a centre-anchored block and the ten-stage cracks strip. Its pose is `_stykBlock` v1: `progress`
(0â€“100), `drop` and `bob` (switches), `size` (0.1â€“1) and `hover` (0â€“2, in cells). Unknown versions keep their
records and fall back to the ordinary sprite. The same geometry places the drop for selection and drawing. The
face records carry its texture frame and crack stage into both renderers; bobbing uses scene time, not a simulator.

`setBlockEntity(patch)` takes part in the editor's pose gesture. `animateBlockBreak({length})` writes two ordinary
keys, not a clip. Only full-length tracks extend with a short document. The shortcut refuses to overwrite a later key.

## Breaking and placing

A block layer's Break and Place effects ([BLOCKS.md](../BLOCKS.md#breaking-placing-and-drops)) are effect clips whose target is the
layer (`{kind: 'layer', id}`, `vfx::Target::Layer` by the number of its id) holding one `blockBreak` or `blockPlace` effect: `x`,
`y`, `width` and `height` the cells (at most 8 by 8), Break's `pieces`, `drop` and `collector`, Place's `puff`.

- **What the layer shows on other frames** (`styk_eval::blocks::LayerKeys`): the world each key of the layer's sheet track shows,
  read from the key's pose source and its carrier without evaluating a frame (a block layer's keys hold and carry no movieclip
  patches), held until the next key; past the exposure's end, nothing. Its end is not a key.
- **Evaluated** (`styk_eval::vfx::blocks::draw(doc, layer, tick, origins, out)`): for each enabled clip of the layer in range and
  each of its cells, Break reads the block on the clip's first frame and its moment, the first key inside the clip whose world holds
  something else there; Place reads the block on the clip's last frame and its moment, the first frame inside the clip whose world
  holds it, unless the frame before the clip held it already. A cell without a moment draws nothing. What is drawn is a list of
  `Sprite`s in the layer's own space: a rectangle of a palette picture's frame (a block's on show at the tick, or a stage of the
  cracks, the palette entry `effect/cracks`) over a parallelogram, with its opacity. Motion uses `fastmath` and PCG hashes of the
  clip's id and the cell. `origins` answers where a figure's origin is in the layer's space (what a drop flies to).
- **Drawn** (`drawlist::blocks::carrier`): after the carrier's chunks, each sprite one `K_IMAGE | F_FACE` record through the carrier's
  placement, its colour the layer's shade times the block's tint at the sprite's opacity (a face's colour multiplies its picture in
  both renderers). Not for an onion skin, not when effects are bypassed (`Overrides::bypass_effects`), not for a carrier inside a
  movieclip, and nothing at all for a document without such a clip (`vfx::blocks::document_has`). Figures' origins come from the
  frame's scene and translations, so a drop flies to a figure where it is drawn. A crack's stage changes its face's row and not its
  record's bytes, so the list's changes (`blocks::changed`) also report a face whose row changed.
- **Edited** (`styk-edit/src/blocks/effects.rs`, `addBlockEffect`): one clip a rectangle from the tick, the edit landed at `tick +
  length` as an edit with Auto key on lands ([Where an edit lands](#where-an-edit-lands)), the placed block and the cracks added to
  the palette, all in one batch. The effects timeline's commands check a layer target (`layer-<n>`, a block layer, its lock) and
  count the limit of simultaneous effects per cell of a block layer rather than per layer.
- **Measured**: a hundred one-cell Breaks at once on the `blocks-world` workload cost a prepared frame 0.3 to 0.4 ms more than
  none, a third of what a Particles burst of as many records costs, and nothing measurable on the graphics card
  ([BLOCKS.md](../BLOCKS.md#measured-against) has the numbers and how they were taken).
- **Checked**: `styk-eval/tests/blocks.rs` (the moments, cracks, pieces, drop, collector, place, records, shade and tint, changes,
  a document without them), `styk-raster/tests/gpu_parity.rs` (a face's colour on both renderers), `styk-edit/tests/blocks_edit.rs`
  (the command, undo and redo, refusals, editing and copying a clip).
