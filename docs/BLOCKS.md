# Blocks

Blocks lets a person animate block characters, mobs, items and tile worlds as flat pictures, in the look of
cut-out block animation: every part of a character is a box whose faces are pictures, shown in one of a fixed
number of turned views, and a world is a grid of flat tiles. This page is the contract for the whole feature.
It is being built on the `minecraft` branch; a section marked **Planned** describes what is agreed and not yet
in the code, and loses the mark in the change that builds it. The engine's side is detailed in
[engine/boxes.md](engine/boxes.md) (box parts) and [engine/blocks.md](engine/blocks.md) (block layers), the game
art in [GAME-ART.md](GAME-ART.md); each is written by the change that builds its subject.

Two words are kept apart everywhere, in stored names, modules and commands: a **box** is a part of a character
(`_styk.box`, `_stykBox`, `styk_eval::boxes`, `setBoxFacing`); **blocks** are the tiles of a world
(`blocks`, `_styk.blockPalette`, `_styk.blockWorlds`, the crate `styk-blocks`, `beginBlockPaint`).

## What must hold

- **Flat.** A part is drawn as its face pictures under a flat projection, sampled at the nearest texel, with no
  perspective, no shading by face and nothing drawn larger than the part: a skin's second layer is drawn at the
  size of the face under it. Nothing may read as bevelled or lit.
- **A turn holds.** Facing, a part's turn and its tilt are whole steps (eight views, or sixteen), stored with the
  pose, held until the next key and never interpolated. A swing is an ordinary joint angle and tweens as any
  other. Between two keys with different turns, what interpolates is the swing relative to the part's rest
  direction, so a part never sweeps through the difference of two views.
- **It is the app's own.** A box figure is a figure: it is selected, posed by its handles, joined, stacked,
  keyed, copied, saved to the library and given effects like any other. An item is a figure of its own, joined to
  a node with Join. A block layer is a layer, painted in Draw. There is no new workspace, nothing floats over the
  stage, and nothing is on screen for a person who does not use it.
- **A project opens anywhere.** The pictures a project uses are stored in it. Opening it needs no game art, and
  a build of the app that does not know Blocks keeps every field it does not understand.
- **Nothing of the game ships.** The repository and the app contain no texture, model or geometry file of the
  game. Tests use shapes and pictures made for the tests. Two player shapes (classic and slim arms) are the app's
  own data, because a skin is useless without them.
- **Heavy work has limits.** Every cache is bounded and named in [engine/memory.md](engine/memory.md); reading
  and unpacking run on workers; a gesture publishes the document once, when it ends.

## Box figures

A box figure is an ordinary figure whose segments carry a box. What it stores, how it is evaluated and drawn, and
how figures joined to it are placed and ordered are built ([engine/boxes.md](engine/boxes.md)); its editing, its
refusal by the Pivot export and its interface are planned.

**Stored.** On the figure: `_styk.box = {version: 1, unit, steps, texture: {w, h}, inherit?, item?, source?}`
(`unit`: scene units per texel; `steps`: 8 or 16, the default for its poses; `inherit: true`: joined to a part of a box
figure it takes that part's orientation, as an item does; `item: true` marks an item; `source`: where its pictures came
from, below). On a segment: `_stykBox = {pivot: [x, y, z], end: [x, y, z], rest?: [rx, ry, rz], node?: true,
cubes: [{origin, size, uv, mirror?, rotation?, pivot?, layer?}]}` in texels, Y up, the front of the character toward +Z; `uv` is `[u, v]`
(the box layout) or one rectangle per face; `layer: 1` marks a skin's second layer; a `node` has no box and is a
place to join to (a hand). The segment's primitive stays the image segment and names the figure's texture, so a
build that does not know boxes still opens, saves and draws the document (wrongly, as one picture per part).
In a pose, on the object: `_stykBox = {facing, steps?, parts: {"<segment id>": {turn?, tilt?}}}`, angles in
degrees, keys ascending, an absent value 0. Values are stored as given and rounded to the step when evaluated,
so changing the step count never invalidates a key.

**Evaluated.** A part carries everything that hangs from it: its orientation is its parent's orientation, then its
own rest (stated relative to its parent, as the game's shapes state it), its turn and its tilt, and the figure's
facing turns the root. So turning or tilting a body turns or tilts its head and arms with it. A part's own turn and tilt
are made in its parent's frame, over its rest: a head turns about its body's upright axis, a leg that rests at an
angle sweeps around its body. The part is then swung in the picture plane by its joint angle relative to its
rest direction (the direction its bone is drawn in with no swing).
A part starts where its pivot falls under its parent's orientation, which is how a shoulder moves when the body
turns; the parts that hang from the root are placed by the model's origin, between the feet, at the figure's root.
A part's handle is along its joint angle, at least four tenths of its bone's length from its start, so a bone seen
end-on can still be grabbed. Faces pointing away are left out; the rest are drawn back to front within the part;
parts are ordered by the depth of their centres, then by the figure's own order, and a stacking a pose sets for a
part wins. Trigonometry that reaches a stored value uses `styk-math`.

**Drawn.** Each visible face is one image record with `F_FACE`, whose face rectangle is a row of the list's
paints while the record keeps naming the whole picture, so the atlas, residency and the picture table do not
change. Both renderers clamp sampling inside the face rectangle, so faces need no gutter between them. Faces of
a part are written so that the corners they share are the same points in both records (styk-draw `F_FACE`):
they then meet without a gap or a seam and nothing is drawn twice, so no edge is ever extended under a neighbour.
A face whose picture has no ink is not drawn once the texture has been decoded. An SVG export of a frame holding faces
is one picture of the frame.

**Joined.** A figure is joined to a box figure with the ordinary Join, to any part's handle; a node part (a hand) is a
handle that exists for this. It starts at that handle as the pose evaluates it, in every view. It is drawn just in front
of its holder when the end of the part it is joined to is nearer the viewer than the holder's upright axis, and just
behind it when farther (level with it, a held box figure goes the way it points); this is worked out for each frame and
never stored, and only while both have the same stacking order, so a person who gives the held figure another Order
places it for good. A box figure that asks for it (`inherit`; an item does) takes the orientation of the part it is
joined to, its rest, turn and tilt and all above it, and turns by its own facing within it, so a sword turns with the
arm. A held stick figure follows the same order; a stick figure holds anything as it always did.

**Edited** (Planned). `setBoxFacing`, `setBoxPart`, `stepBoxTurn`, `setBoxSteps` are session commands, one history step
each, part of an open gesture when there is one; a swing is today's pose edit.

**Refused** (Planned). A Pivot file cannot hold a box figure: the export names the feature, as it does for the others it
cannot keep.

**In the interface** (Planned). A box figure's Properties show **Facing**, a part's show **Turn**: a dial with a notch per
view and the current view drawn in its middle, with a step either way beside it and Tilt as a stepper. On the
stage, holding the depth key (D) and dragging sideways turns what is under the pointer one view at a time, and
up or down tilts it; Q and E turn the selection a step, with Shift they tilt. Nothing is drawn on the stage for
this; the stage header says the view while the key is held. Touch gets Turn in the modifier dock.

## Items

An item is a box figure with one thin part, one texel deep, made from the item's picture
([engine/boxes.md](engine/boxes.md#items)): its front is the picture and its back the picture's mirror, its edges the
texels at each edge, so turned edge-on it is a thin line in its own colours; its origin is at the grip (a tool's handle,
a block's middle) and a node marks its tip. It inherits the orientation of the part it is joined to. A held block is the
same thing with a block's picture. Join works for it as for any figure.

(Planned) Dropped from the library onto a joint it is inserted and joined there in one history step, facing the way
the hand holds it; dropped elsewhere it is inserted. The interface figures (hotbar, hearts) are ordinary figures too.

## Block layers

A block layer holds a grid of cells, each empty or one block. It can be far larger than the stage. What a document
stores, its limits and the structure commands below are built; drawing, painting and the interface are planned.

**Stored.** The layer: `_styk.layers.byId[id].blocks = {version: 1, cell, origin: {x, y}, shade: {darken, tint}}`
(never together with `drawing`; `tint` `#rrggbb` or `null`). The document's palette: `_styk.blockPalette = [{id,
name, data_url, frames, frametime, order?, tint?, mean, source?}]`, `data_url` a PNG whose `frames` frames are
stacked downwards, `frametime` in game ticks (20 a second), `mean` `[r, g, b, a]`; a cell holds a palette index
plus one, 0 for empty, so a block keeps its place for good; `id` is the block's stable name, so changing pack
replaces pictures and never cells. A world state: `_styk.blockWorlds[worldId] = {version: 1, layer, at: [cx, cy, …],
cells: [[4096 numbers], …]}`, chunks of 64 by 64 cells, a lazy table the interface never fetches. A key on the
layer's row holds a carrier figure (one transparent picture, `_styk.blocks = {version: 1, world}`) that names its
world, as a drawing layer's key holds its cel; each key has a world of its own, and a copied key's world shares every
chunk with the world it copies until an edit. Chunks are shared between keys, history and copies by the
store's copy-on-write, and written to a file once.

**Limits.** 4,095 palette entries; chunk coordinates within ±1,024; 1,024 chunks a world; 4,096 distinct chunks
a document; `cell` a whole number of scene units from 4 to 128; the origin whole scene units within ±8,388,608, so
every cell corner is exact in single precision. Opening refuses what breaks one, with a message saying which.

**Drawn.** One `K_BLOCKS` record for each chunk that is not empty, naming the world's corner and edges and its
place in chunks, so chunks meet exactly under any transform. The GPU keeps the chunks' cells in an integer texture
across frames, within a budget of as many chunks as a document may hold, and looks each pixel's cell up, then the
block's picture in the sprite atlas, at the nearest texel: exact at any zoom, without seams inside a chunk or between
chunks. A cell smaller than two device pixels is drawn in its block's mean colour, and so is a block whose picture is
not loaded yet. Animated blocks advance with the scene's time, by the palette's rows alone. The layer's darken and
tint multiply the result. The CPU rasterizer does the same arithmetic. (The record and both renderers are built,
[engine/rendering.md](engine/rendering.md#blocks); the encoding is not yet.)

**Edited.** Built: `createBlockLayer` (with its first key showing an empty world), `setBlockLayer`,
`addBlockDefinitions` and `replaceBlockPictures` (by id), a blank or copied key through the timeline's own key
commands, and `deleteLayer` taking the layer's worlds, each one history step; a block layer refuses figures, keys
that do not hold, and for now effects on its blocks. Planned: a paint gesture (`beginBlockPaint`, `updateBlockPaint`,
`commitBlockPaint`, `cancelBlockPaint`) keeps a draft in the session that the stage draws; nothing is published until it ends, and it is one history step.
`fillBlocks`, `clearBlocks`, a move gesture for a selected region, and `importBlockWorld` for a world built on a
worker. `blockAt` answers what is at a point. With Auto key on, an edit away from a key makes a key at the
playhead; off, it edits the state on show for its whole hold. An edit carries forward into later keys wherever
they still held the cell's old value.

**In the interface** (Planned). A block layer is made wherever a drawing layer is. While one is selected in Draw, the
rail shows Place (B), Break (E), Fill (G), Box (U), Select (L), Pick (I) and Pan (H), and the stage header the current
block and the hotbar. The palette is the Blocks section of Properties: search, a category, nine hotbar slots on
the number keys, and one grid drawn on a canvas, only its visible rows. In the timeline the row reads as a
drawing layer's does: a key wherever the world changes.

## Breaking, placing and drops (Planned)

Break and Place are effects whose clips lie under their block layer. Break draws cracks over a cell for its
length, then the block's own picture in pieces, and can leave a drop that a chosen figure collects; the block
itself leaves at the key the clip ends on, made in the same history step.

## Game art (Planned)

Described in [GAME-ART.md](GAME-ART.md). Built: reading a game archive or a resource pack into a catalogue of
pictures, the store outside any project (desktop and browser), the sources (the installed game, the downloads, a
chosen pack) and the service the interface will call to connect, list and read them. The rest of this section is
planned. In short: one consent gives the app the game a person owns (the
installed copy, a download from the game's own servers, or a resource pack they choose); a worker unpacks it into
a store outside any project; the Library's Blocks source lists characters, mobs, items and blocks from the
store's index; placing one copies the pictures it uses into the project and records `source = {pack, key,
sha256}` so a person can change pack later. The interface calls the feature Blocks, and shows "Not an official
Minecraft product. Not approved by or associated with Mojang or Microsoft." where game art is connected.

## Measured against

A scene of 200 box characters of twelve parts: evaluation and geometry within 2 ms a frame, encoding within
1.5 ms, no allocation in a steady frame, and no worse than the sprites workload without a graphics card. A world
of a million cells: a paint step within 0.3 ms, a commit within 5 ms with a patch under 2 KB, a 10,000-cell
fill or its undo within 100 ms, at most 1 ms added to a seek, 8 MB of memory and about a byte a cell on disk.
The `blocks` workload and scenarios of `npm run perf` ([PERFORMANCE.md](PERFORMANCE.md)) measure them.
