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

## Box figures (Planned)

A box figure is an ordinary figure whose segments carry a box.

**Stored.** On the figure: `_styk.box = {version: 1, unit, steps, texture: {w, h}, source?}` (`unit`: scene units
per texel; `steps`: 8 or 16, the default for its poses; `source`: where its pictures came from, below). On a
segment: `_stykBox = {pivot: [x, y, z], end: [x, y, z], rest?: [rx, ry, rz], node?: true, cubes: [{origin, size,
uv, mirror?, rotation?, pivot?, layer?}]}` in texels, Y up, the front of the character toward +Z; `uv` is `[u, v]`
(the box layout) or one rectangle per face; `layer: 1` marks a skin's second layer; a `node` has no box and is a
place to join to (a hand). The segment's primitive stays the image segment and names the figure's texture, so a
build that does not know boxes still opens, saves and draws the document (wrongly, as one picture per part).
In a pose, on the object: `_stykBox = {facing, steps?, parts: {"<segment id>": {turn?, tilt?}}}`, angles in
degrees, keys ascending, an absent value 0. Values are stored as given and rounded to the step when evaluated,
so changing the step count never invalidates a key.

**Evaluated.** A part's turn is the figure's facing plus the turn of every part above it plus its own; its tilt
is its own. Its orientation is its rest orientation, tilted, turned about the upright axis, then swung in the
picture plane by its joint angle relative to its rest direction. A part starts where its pivot falls under its
parent's orientation, which is how a shoulder moves when the body turns. Faces pointing away are left out; the
rest are drawn back to front within the part; parts are ordered by the depth of their centres, then by the
figure's own order. Trigonometry that reaches a stored value uses `styk-math`.

**Drawn.** Each visible face is one image record with `F_FACE`, whose face rectangle is a row of the list's
paints while the record keeps naming the whole picture, so the atlas, residency and the picture table do not
change. Both renderers clamp sampling inside the face rectangle, so faces need no gutter between them. Faces of
a part are written so that the corners they share are the same points in both records (styk-draw `F_FACE`):
they then meet without a gap or a seam and nothing is drawn twice, so no edge is ever extended under a neighbour.

**Edited.** `setBoxFacing`, `setBoxPart`, `stepBoxTurn`, `setBoxSteps` are session commands, one history step
each, part of an open gesture when there is one; a swing is today's pose edit. A figure joined to a node of a
box part starts at that node, is ordered just in front of or behind its parent by the node's depth while both
have the same stacking order, and, when it is a box figure that asks for it (an item does), adds the node's turn
to its own.

**Refused.** A Pivot file cannot hold a box figure: the export names the feature, as it does for the others it
cannot keep.

**In the interface.** A box figure's Properties show **Facing**, a part's show **Turn**: a dial with a notch per
view and the current view drawn in its middle, with a step either way beside it and Tilt as a stepper. On the
stage, holding the depth key (D) and dragging sideways turns what is under the pointer one view at a time, and
up or down tilts it; Q and E turn the selection a step, with Shift they tilt. Nothing is drawn on the stage for
this; the stage header says the view while the key is held. Touch gets Turn in the modifier dock.

## Items (Planned)

An item is a box figure with one thin part whose front and back are the item's picture, its origin at the grip.
Dropped from the library onto a joint it is inserted and joined there in one history step; dropped elsewhere it
is inserted, and Join works as for any figure. The interface figures (hotbar, hearts) are ordinary figures too.

## Block layers (Planned)

A block layer holds a grid of cells, each empty or one block. It can be far larger than the stage.

**Stored.** The layer: `_styk.layers.byId[id].blocks = {version: 1, cell, origin: {x, y}, shade: {darken, tint}}`
(never together with `drawing`). The document's palette: `_styk.blockPalette = [{id, name, data_url, frames,
frametime, order?, tint?, mean, source?}]`; a cell holds a palette index plus one, 0 for empty; `id` is the
block's stable name, so changing pack replaces pictures and never cells. A world state:
`_styk.blockWorlds[worldId] = {version: 1, layer, at: [cx, cy, …], cells: [[4096 numbers], …]}`, chunks of 64 by
64 cells, a lazy table the interface never fetches. A key on the layer's row holds a carrier figure that names
its world, as a drawing layer's key holds its cel. Chunks are shared between keys, history and copies by the
store's copy-on-write, and written to a file once.

**Limits.** 4,095 palette entries; chunk coordinates within ±1,024; 1,024 chunks a world; 4,096 distinct chunks
a document; `cell` a whole number of scene units from 4 to 128.

**Drawn.** One `K_BLOCKS` record for each chunk that is not empty, naming the world's corner and edges and its
place in chunks, so chunks meet exactly under any transform. The GPU keeps the chunks' cells in an integer texture
across frames, within a budget of as many chunks as a document may hold, and looks each pixel's cell up, then the
block's picture in the sprite atlas, at the nearest texel: exact at any zoom, without seams inside a chunk or between
chunks. A cell smaller than two device pixels is drawn in its block's mean colour, and so is a block whose picture is
not loaded yet. Animated blocks advance with the scene's time, by the palette's rows alone. The layer's darken and
tint multiply the result. The CPU rasterizer does the same arithmetic. (The record and both renderers are built,
[engine/rendering.md](engine/rendering.md#blocks); the encoding is not yet.)

**Edited.** A paint gesture (`beginBlockPaint`, `updateBlockPaint`, `commitBlockPaint`, `cancelBlockPaint`) keeps
a draft in the session that the stage draws; nothing is published until it ends, and it is one history step.
`fillBlocks`, `clearBlocks`, a move gesture for a selected region, and `importBlockWorld` for a world built on a
worker. `blockAt` answers what is at a point. With Auto key on, an edit away from a key makes a key at the
playhead; off, it edits the state on show for its whole hold. An edit carries forward into later keys wherever
they still held the cell's old value.

**In the interface.** A block layer is made wherever a drawing layer is. While one is selected in Draw, the rail
shows Place (B), Break (E), Fill (G), Box (U), Select (L), Pick (I) and Pan (H), and the stage header the current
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
chosen pack), the service the interface calls to connect, list and read them, and the interface that connects,
lists and manages them ([In the Library](#in-the-library)). The rest of this section is planned: placing a
character, a mob, an item or a block copies the pictures it uses into the project and records `source = {pack,
key, sha256}` so a person can change pack later.

## In the Library

The Library (`src/user-library.mjs`, [asset-library.md](asset-library.md)) has a third source, **Blocks**, after My
library and Community; its modules are `src/blocks/`, its styles `src/styles/features/blocks.css`.

**The source** lists, from the service's merged catalogue and without opening a picture but each pack's atlas, the
character cards, the mobs (the merged shapes), the items, the blocks and the interface pictures, in that order, each
group under its category's label (Building 126, Tools 99…); the crack pictures are not listed, the Break effect uses
them. Search keeps the entries that hold every word typed, in any order, by name, group or id; Show offers All and
the kinds that exist. The location row names the pack in use and the count; the ⋯ menu has **Game art…** (Settings
› Blocks) and the preview background. The not-official line ends the list. With nothing connected the source shows
one card: what it is, **Connect game art…**, *Use your skin…* (once the characters register it, below) and the
not-official line.

**The cards** are one listbox with one tab stop (`aria-activedescendant`; arrows, Home, End, Page Up and Down move
the selection; Enter activates; Shift+F10 opens a card's menu), three columns at the inspector's widths. A card's
picture is its cell of its pack's atlas, drawn at a whole number of device pixels per texel and never smoothed; an
interface picture is read on its own (64 kept). Only the rows in sight and a margin exist (`src/ui/virtual-window.mjs`,
which Build's Structure uses too), in a pool of cards that only grows: a card keeps its entry while the entry stays
in view, and scrolling or typing rewrites cards and inserts none. An insertion makes the browser re-check every
`:has()` rule of the app's stylesheets and restyle much of the window, 4 to 14 ms a time, which a list of
thousands cannot pay on every step. Each option says its place in the whole list (`aria-posinset`, `aria-setsize`);
a card out of sight names nothing.

**What a card does** is its kind's: `registerCardKind(kind, {activate, drag, menu})` in `src/blocks/card-kinds.mjs`
(kinds `character`, `mob`, `item`, `block`, `ui`) says what a double-click or Enter does, what a drag to the stage
carries (`{name, insert(point)}`; the Library's drag recognises the card and calls `insert`) and which rows its ⋯
and right-click menu hold (a row without `run` is never offered). A kind nobody registered is quiet: selectable and
named, nothing on Enter, no drag, no ⋯. Two cards that need no game art open the Characters kind, **Your skin…** and,
where the build can look one up (`can.skinByName`), **Player name…**; they are listed once the `character` kind is
registered, and the character package says what they open.

**Connecting** is one medium dialog (`src/blocks/game-art-dialog.mjs`): the service's sources, one chosen (the game
installed on this computer when the desktop finds one, with a select when it finds several versions; otherwise the
download), the tick "I own Minecraft and want StykAnimate to use its art on this computer.", which Connect waits
for, and the not-official line. The browser cannot find the installed game, so that choice asks for the version's
`.jar` and says where it is. The progress shows in the foot with Cancel (which stops it); closing the dialog while it
runs moves it to the stage header's message slot as a task message with Cancel, and the result is said there
("1.21.5 is connected", with *Show* when the Library is not on Blocks). A failure says the service's cause and turns
Connect into its one way forward: *Choose another file…* when a file was not what it should be, *Game art settings…*
when the store is full, *Try again* otherwise. One connection runs at a time for the whole app
(`src/blocks/connection.mjs`), whoever started it.

**Settings › Blocks** (`src/blocks/blocks-settings.mjs`, built with Settings' row builders) lists the packs in
priority order, the top one winning where packs share a picture, each with its source and size; a pack moves by
dragging its handle or with Up and Down on it, and **Remove** asks first. *Add pack…* opens the dialog on a resource
pack; *Update from game* reads the newest installed version again (else downloads it again; a game from a picked
file is chosen again in the dialog), with its progress in the tab; *Show in folder* where the build can. **Turn
step** is the editor setting `blocksTurnSteps`, 8 (45°) or 16 (22.5°), the `steps` a new box figure starts with;
the character and turning packages read it. Then the storage used and its limit (the browser adds that it may clear
what it keeps) and the not-official line.

**Words.** The feature is called Blocks; "Minecraft" and "Mojang" appear only in the tick and the not-official line
(and in a host name a download failure reports).

**Measured** on the 1.21.5 game art (1,762 entries) in the desktop app on a 144 Hz screen: the source's first paint
130 to 180 ms from a cold start (reading the catalogue and the atlas), a keystroke in Search 2.5 to 6.5 ms of script
and its result in the next frame, and scrolling 120 px a frame through the whole list at 7.0 ms a frame (median; two
of 657 frames over 20 ms), drawing 0.75 ms a step.

**Checks.** `tests/blocks-library.test.mjs` (the registry, the list's order, Show and Search, the layout and the
arrow keys, the pack order, the connection's words, hand-off and ways forward), `tests/virtual-window.test.mjs`, and
`npm run test:blocks-library` (`tests/blocks-library.browser.mjs`): a made-up game file connected through the dialog
after a failure, browsing, Show, Search, a registered kind, 2,000 entries, and Settings' add, reorder, turn step
and remove. Nothing of the game is used.

## Measured against

A scene of 200 box characters of twelve parts: evaluation and geometry within 2 ms a frame, encoding within
1.5 ms, no allocation in a steady frame, and no worse than the sprites workload without a graphics card. A world
of a million cells: a paint step within 0.3 ms, a commit within 5 ms with a patch under 2 KB, a 10,000-cell
fill or its undo within 100 ms, at most 1 ms added to a seek, 8 MB of memory and about a byte a cell on disk.
The `blocks` workload and scenarios of `npm run perf` ([PERFORMANCE.md](PERFORMANCE.md)) measure them.
