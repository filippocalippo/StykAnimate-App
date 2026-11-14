# Bringing in a build

A build saved from the game or one of its tools (a schematic, a structure file, a Litematica file) is brought into a
block layer as a flat world: the slice a person chooses, seen from one side, with every block that has a picture shown
as that picture. This page is the contract for the reading, the slicing, the mapping to blocks and what the interface
receives; the feature as a whole is [BLOCKS.md](BLOCKS.md), the block layer and `importBlockWorld`
[engine/blocks.md](engine/blocks.md), the catalogue and its pictures [GAME-ART.md](GAME-ART.md). The dialog that calls
it is the interface's, and is not built yet.

| File | What it does |
| --- | --- |
| `src/blocks/builds.mjs` | `readBuild(file, options)`, the interface's one call, and the worker it runs |
| `src/blocks/builds-worker.mjs` | the module worker: one job, then it ends |
| `src/blocks/builds-job.mjs` | the job: read, map, slice, pictures, pack (pure but for its decoder, so tests run it in Node) |
| `src/blocks/nbt.mjs` | the game's tag format (NBT), bounded |
| `src/blocks/structure-readers.mjs` | the three formats into one neutral form; the limits and the errors |
| `src/blocks/structure-blocks.mjs` | block states to blocks: catalogue keys, variants, stand-ins |
| `src/blocks/structure-slice.mjs` | views, slices, the wall, the preview |
| `src/blocks/structure-pictures.mjs` | a block's picture as a document's palette keeps it |
| `src/blocks/structure-world.mjs` | a grid written in the packed form `SBW1` |

## Reading

**The tag format.** Big-endian NBT, gzip or zlib wrapped or plain (told apart by the first bytes), every tag type. A
compound becomes an object without a prototype, a list an array, a byte array a `Uint8Array` view of the unpacked bytes, an
int array an `Int32Array`, a long array a `LongArray` (its 32-bit halves, low first), a long a number; strings are Java's
modified UTF-8. Unpacking goes through the platform's decompression stream in pieces, into one buffer sized from the
gzip trailer when it has one (believed only up to the limit and to what deflate can expand the file to), and stops at
the limit or when cancelled. No length read from a file is trusted: an array or a list is allocated only after the bytes
it needs are known to be there.

**The formats**, told apart by what the file holds, not by its name:

- **Sponge schematics** (`.schem`), versions 1 and 2 (`Palette` and `BlockData` at the top) and 3 (`Schematic.Blocks`
  with `Palette` and `Data`): a palette of block-state strings (`minecraft:oak_log[axis=x]`) to ids, which may leave
  gaps, and one variable-length integer a cell, x fastest, then z, then y.
- **The old schematic** (`.schematic` with numeric ids and `Materials`) is refused with its own message: it names blocks
  by number, which changed meaning between versions, and current tools save `.schem`.
- **Structure files** (`.nbt`, as the structure block saves them): `size`, `palette` (or `palettes`, of which the first
  is read) of `{Name, Properties}`, and `blocks`, one `{pos, state}` for each cell set; a cell not listed is empty.
- **Litematica** (`.litematic`, versions 1 to 7): `Regions`, each with a position, a size that may be negative along an
  axis (drawn the other way), a palette and its states packed at `max(2, ⌈log₂ palette⌉)` bits a cell, values crossing
  from one long into the next. The regions are placed in one box that encloses them; where two overlap, the later one's
  blocks win and its air leaves the earlier one's blocks.

**The neutral form.** `{format, version, dataVersion, size: {x, y, z}, palette: [{name, properties}], cells}`, `x` east,
`y` up, `z` south as in the game, cell `(x, y, z)` at `cells[(y · size.z + z) · size.x + x]`, a `Uint16Array` of palette
indices. Index 0 is always "nothing here"; a file's own air keeps its name until blocks are chosen. Names without a
namespace are the game's (`stone` is `minecraft:stone`).

**Limits** (`BUILD_LIMITS`; a caller may lower each or raise it up to four times), each checked before the memory it
guards is taken, each failure with a message key (`errors.builds.*`):

| Limit | Value | Failure |
| --- | --- | --- |
| The file | 64 MiB | `theFileIsLargerThanAllowed`, before the file is read |
| Unpacked | 256 MiB | `theBuildUnpacksToMoreThanAllowed`, as soon as unpacking passes it |
| Tags | 4,194,304 | `theBuildHasMoreDataThanAllowed` (a structure file lists each block: about 700,000 blocks) |
| Nesting | 512 | `theFileIsDamaged` |
| A side | 4,096 blocks | `aSideOfTheBuildIsLongerThanAllowed` |
| All cells | 33,554,432 (64 MiB of cells) | `theBuildHasMoreCellsThanAllowed`, from the declared size, before the cells are allocated |
| Block states | 65,535 | `theBuildHasMoreKindsOfBlockThanAllowed` |

Also: `thisFileIsNotABuild`, `thisIsAnOldSchematic`, `theFileIsDamaged` (a length or id that does not hold, a checksum, a
truncated file), `thisVersionOfTheFormatIsNotKnown`, `readingTheBuildWasCancelled`, and from packing
`theSliceReachesBeyondTheWorld` and `theSliceIsLargerThanAWorldHolds` (the world's own limits: chunk coordinates within
±1,024, 1,024 chunks). The work pauses at most every 30 ms between pieces, so a cancellation reaches it.

## Slicing

**The view** says which horizontal axis is depth and which way it is looked along. Front looks north (the viewer at the
south side, east to the right), back looks south (west to the right), left looks east at the build's west side (south to
the right), right looks west (north to the right). Up is up.

**The slice** is one layer of depth (`{mode: 'layer', depth}`, 0 the layer nearest the viewer, clamped to the build) or
the nearest block along the depth (`{mode: 'nearest'}`), which is what a person sees from that side, see-through blocks
included.

**The wall**, when asked for, is a second world for a layer behind the main one: where the main cell is empty or
see-through, the first solid block behind it along the depth. Solid means a full block the catalogue calls opaque; a
partial shape (a slab, a step, a strip) is never solid. So a cut through a cave shows the rock it cuts and, behind its
air, the cave's back wall; a house seen from the front shows its front wall and, through its windows, the room's back
wall; a cut through a house shows its side walls, floor and roof with the back wall behind the room. Without game art
the app cannot know which blocks are see-through, so only partial shapes let the wall show.

The slice is trimmed to the cells that hold a block on either world. Its lowest row sits on the `ground` row of the
world and its left column on the `left` column; by default `left` is 0 and `ground` the slice's height less one, so
its top row is row 0.

**The preview** is a picture of the slice in its blocks' mean colours, one pixel a cell up to 256 on the longer side (a
larger slice takes one cell in `scale`), the wall at 0.55 of its brightness where the main world is empty.

## Blocks

A state's name gives its catalogue key: `minecraft:stone` is `block/stone`. A block of another namespace has none. A few
properties change what a flat side view shows, and give a **variant** of the block's picture:

| Property | Variant | Picture |
| --- | --- | --- |
| `axis` along the depth | `end` | the entry's top picture (a log's end), else its picture |
| `axis` across | `turned` | the side turned a quarter clockwise |
| a slab's `type` `bottom`, `top` | `lower-half`, `upper-half` | the half kept, the rest clear (`double` is the plain picture) |
| a stair's `facing` across the view, `half` | `steps-right`, `steps-left`, and `-upside-down` | a full half and the quarter on the side it climbs to; a stair facing toward or away from the viewer shows a full face |
| a closed trapdoor's `half` | `lower-thin`, `upper-thin` | a strip three sixteenths high |
| snow's `layers` 1 to 7 | `layers-n` | the lower `n` eighths |

Air, cave air, void air, the structure void, barriers and light blocks are empty. Other properties (waterlogged, an open
trapdoor, a stair's corner shape, a facing that would show another face the catalogue does not keep) show the plain
picture.

**Palette ids.** A block's id in the document's palette is its catalogue key, then `@` and the variant when it has one
(`block/oak_log@end`, `block/stone_slab@lower-half`); a block of another namespace is `block/<namespace>:<name>`. Its
name is the catalogue's name, with the variant said in brackets. The same block brought in twice, or painted from a
palette that uses catalogue keys as ids, is one palette entry.

**Stand-ins.** A block the catalogue lacks, every block when no game art is connected, and one whose picture cannot be
read is a stand-in the app makes: a 16-pixel square in a colour from an FNV-1a hash of the state's name (a middle
lightness and saturation), with an edge a little darker so neighbouring cells of one block still read as cells, cut to
its variant like any picture. It keeps the id the block would have and `source: {key, standIn: true, variant?}`, so the
shape of a build is always there and its pictures can be put in later by id (`replaceBlockPictures`). A stand-in rather
than an empty cell, because a build with holes where its unknown blocks were reads as damaged and loses its shape; the
dialog says how many have no picture.

**Pictures.** A block with a catalogue entry is given the entry's picture (its top for an end), read through the
game-art service on the page and decoded on the worker by the browser's own decoder. The palette keeps square frames
stacked downwards, so an animated strip (frames left to right, then down) is restacked, a frame that is not square is
brought to its width, and `frametime` and `order` are kept. A tint the picture does not carry yet (`tint` without
`baked`) is kept as the block's `tint`, which the renderer multiplies. The mean colour is taken from what the variant
leaves, with the share of the cell it covers as its alpha. A picture past the palette's 8 MiB is halved until it fits.
`source` is `{pack, key, sha256, variant?}`, as [BLOCKS.md](BLOCKS.md) asks.

## What comes out

`readBuild(file, {view, slice, wall, left, ground, preview, gameArt, signal, onProgress, limits})` takes a `File`, a
`Blob`, an `ArrayBuffer` (moved to the worker) or a `Uint8Array` (copied), and answers:

```
{format: 'sponge' | 'structure' | 'litematica', version, dataVersion, size: {x, y, z},
 view, slice: {mode, depth?}, depths, width, height, left, ground,
 world: Uint8Array | null,          // SBW1, values the blocks list's, from 1; null when nothing is filled
 wall: Uint8Array | null,           // the same for the wall, when asked for and not empty
 blocks: [{id, name, data_url, frames, frametime, order?, tint?, mean, source}],
 counts: {cells, wallCells, blocks, missing, missingCells},
 missing: [{name, cells}],          // the states shown as stand-ins, most cells first, at most 256
 preview: {width, height, scale, data},
 timings: {read_ms, slice_ms, pictures_ms?, pack_ms?}}
```

The interface then calls `editor.importBlockWorld({world, blocks})` on the layer it chose (and once more with `wall` on the
layer behind): one history step each, the blocks the document lacks added and the cells renumbered. With `preview: true`
the job stops after the slice: no picture is read and `world`, `wall` and `blocks` are null, for a dialog to show the
size, the counts and the picture while a person chooses; each change of view or depth is a new read of the file.
`gameArt` is the service whose merged catalogue maps the blocks and gives their pictures (`catalogue()` and
`picture(entry, {top})`); without it the app's own service is used, and `null` means none. Progress phases: `reading`,
`unpacking`, `cells`, `slicing`, `pictures`, `packing`, `done`. Cancelling ends the worker (outright, if it does not stop
within two seconds) and rejects with `cancelled`.

**The worker** (`builds-worker.mjs`) takes `{job}` and posts `progress`, then `need-pictures {requests: [{key, top}]}`
once when the slice uses blocks the catalogue has, answered with `pictures` (the bytes moved, not copied, each a copy
of what the service keeps), then `result` (the worlds' and the preview's bytes moved) or `error` with a code and a
message key.

## Measured

A landscape of 256 × 128 × 256 cells (8,388,608, of which 3.6 million filled: rolling ground, tunnels, ore, trees; a
253 KB version 3 schematic, `terrain()` in `tests/support/builds-fixture.mjs`), on the development machine (2026-11-14,
other jobs running, so the spread is wide):

- In the browser (`npm run test:builds`), from `readBuild` to its answer, the worker started for each read: a preview
  250 to 330 ms, a full read with the wall 280 to 670 ms; inside the worker reading 110 to 290 ms, slicing 20 to 100 ms,
  pictures 15 to 45 ms, packing 2 to 7 ms. The slice is 256 × 90 cells, 20,806 filled, packed in 65,576 bytes.
- In Node (the job alone, a scratch measurement), reading 260 to 410 ms and slicing 60 to 70 ms on a quiet run, and up
  to 2.8 s for reading on a busy one. Peak memory above the start: 25 to 27 MB of buffers (the unpacked file, 8 MB, and
  the cells at two bytes each, 16 MB) and 1 to 2 MB of other heap; the worker's memory goes with it when it ends.

## Not built yet

The dialog (view, depth, the layer to bring it into, the count of blocks without a picture; the interface package's),
statistics of the formats brought in, block entities (a chest's contents, a sign's text), entities, and sides other
than a block's front where the catalogue keeps only one picture (a furnace seen from its side shows its front).
