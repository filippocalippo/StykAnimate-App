# Game art

Blocks ([BLOCKS.md](BLOCKS.md)) draws with the pictures of the game a person owns. The app ships none of them:
it reads them on the person's computer from the game's own files or from a resource pack they choose, and turns
them into a **catalogue** and a set of plain PNG pictures. This page is the contract for that reading. What is
built today is the reading itself, in a worker: bytes in, catalogue and pictures out. Where the results are
stored, how a person connects the game and how the Library shows them are later parts (the end of this page).

## Sources and what is read from each

**Java Edition**: a client archive (the `.jar` of an installed version) or a resource pack, laid out as
`assets/minecraft/…`, at the top of the archive or inside one folder (packs are often zipped that way).

- **Blocks** come from `blockstates/<id>.json` and the block models they name (parents followed, nearest texture
  wins). A world is drawn front-on, so each block shows one **side** picture: the state that faces the viewer
  (`facing=south`), or stands upright (`axis=y`), or the default; the model face that points at the viewer once
  that state's turn is applied; and, where the model stacks several full faces there (the grass block's dirt side
  with its tinted overlay), all of them composed. A block with no upright face that the game shows flat in the
  hand (a pane, a coral fan, a sign) uses that picture; one lying flat uses its upper face. A block the game
  draws in code (a chest, a bed, a banner, a head) has only its particle picture, and its entry says
  `approximate`. Where the top differs from the side, the entry keeps both (`top`), so a setting can choose later.
- **Animation** from `<picture>.png.mcmeta`: frame size (square unless `width`/`height` say otherwise), frame time
  in ticks, the frame order and per-frame times, and the interpolation flag.
- **Tint**: a model face with a tint index is coloured by the game. Grass and leaves take the colour of their
  colour map (`textures/colormap/grass.png`, `foliage.png`) at the place used outside any biome; water, which has
  no map, a fixed default. Redstone and stems are coloured by state, not by a map, and stay untinted.
- **Items** from `items/<id>.json` (current versions; older ones from `models/item/<id>.json`), following a
  selection or condition to its fallback or first case. An item whose model is flat (`item/generated`,
  `item/handheld`) is listed with its layers composed; one drawn as a block is the block, and is not listed again.
- **Interface sprites** from `textures/gui/sprites/hud/…` (hearts, hunger, armour, air, the experience bar, the
  hotbar, its selection and the off-hand slot); versions before those sprites keep them on the shared sheets
  `textures/gui/icons.png` and `widgets.png`, and they are cut from there by position, scaled for a pack drawn at
  a higher resolution.
- **Breaking**: the ten crack pictures `textures/block/destroy_stage_<n>.png`, as `effect/destroy_stage_<n>`.

A **resource pack** usually changes pictures only. Read over the game it changes (the job's `base`), it is
resolved through the game's own blockstates and models, and its catalogue lists exactly the entries that take a
picture from the pack, under the game's keys. Read alone, its pictures are mapped by file name (`x.png` is block
`x`; `x_side` and `x_top` its side and top) and marked `guessed`.

**Bedrock Edition** resource packs: `textures/terrain_texture.json` and `textures/item_texture.json` name the
pictures (a path, a list of paths of which the first is used, an object with a path, or variations),
`blocks.json` (when present) says which a block shows on which side, and `textures/flipbook_textures.json`
animates them (`ticks_per_frame`, `frames`, `blend_frames`). JSON with comments and trailing commas is read.
Pictures are PNG or TGA. Ids that the editions name differently are mapped onto the Java Edition's keys
(`grass` is `block/grass_block`, `apple_golden` is `item/golden_apple`), so one pack can stand in for another by
key. Bedrock packs carry ready-coloured pictures beside grey ones, so a picture is marked tinted only when it is
grey and its block is one the game colours.

## The catalogue

One object per job, JSON-safe:

```
{version: 1,
 source: {edition: 'java'|'bedrock', kind: 'game'|'pack', version?, packFormat?, name?, base?, bytes, entries},
 tints: {grass: '#rrggbb', foliage: '#rrggbb', water: '#rrggbb'},
 counts: {block, item, ui, effect, animated, tinted, approximate, guessed, pictures, pictureBytes},
 entries: [Entry, …],             // blocks, then items, sprites, effects; each by category, then name
 atlas: {picture, cell: 16, columns: 64, rows, width, height, count} | null,
 unplaced: [key, …],              // entries no category rule placed (given the last category of their kind)
 skipped: {noPicture, damaged, tooLarge, unchanged, unreadable, unsafeNames},
 problems: [{kind: 'damaged'|'too-large'|'unreadable', path}, …],
 timings: {extract_ms}}
```

An **entry**:

```
{key: 'block/stone' | 'item/diamond_sword' | 'ui/heart_full' | 'effect/destroy_stage_0',
 kind: 'block'|'item'|'ui'|'effect', id, name, category,
 picture: <sha256>, width, height,            // one frame; an animated picture is a strip of frames, left to right, then down
 frames?, frametime?, order?, times?, interpolate?,
 tint?: {map: 'grass'|'foliage'|'water', color: '#rrggbb', baked?: true},
 top?: {picture, width, height, frames?, …, tint?},
 transparency: 'opaque'|'cutout'|'translucent',
 mean: '#rrggbb',                              // the first frame as drawn, for a cell too small to show it
 approximate?: true, guessed?: true,
 atlas?: <cell index>}                         // blocks and items
```

- `key` is stable across versions and packs: it is how a document records which picture it took (BLOCKS.md) and
  how one pack overlays another.
- `name` is made from the id (`diamond_sword` → `Diamond Sword`). `category` comes from a rule table on the
  words of the id (`src/game-art/catalog.mjs`), written for this app: the game's files carry no categories.
  Blocks: Building, Natural, Wood, Stone, Ores, Plants, Coloured, Light, Redstone, Liquids. Items: Tools,
  Weapons, Food, Materials, Other (a block in the hand, a flower or a door, is Other).
- `tint` without `baked` means the picture is grey and is multiplied by `color` when drawn; with `baked`, several
  layers were composed and the colour is already in the picture.
- The **atlas** holds every block and item at 16 pixels, in catalogue order (cell `i` at column `i % columns`, row
  `floor(i / columns)`), animated ones at their first frame and tinted ones in their tint. With the names,
  categories and `mean` in the catalogue, a library lists thousands of entries and a palette draws them without
  opening any picture but the atlas.

**Pictures** are returned beside the catalogue, each once, as plain 8-bit RGBA PNGs from the app's own encoder
(`encodeRGBAPNG`), named by the SHA-256 of their bytes, so identical pictures are stored once and a store can
check what it is given.

## Reading

- `src/zip-reader.mjs` reads a ZIP archive from a `Blob` or bytes: the end record and the central directory, then
  one entry at a time, only those asked for, each checked against its size and CRC. Budgets are the caller's: the
  source size, the number of entries, one inflated entry and all reads together. ZIP64, archives split across
  disks and encryption are refused; names unsafe as paths are refused, or skipped when the caller asks (game art
  does). A `Blob` is read in slices, through eight read windows of 64 KB. The Stick Nodes importer reads its
  archives through the same reader under its own limits (32 MiB, 256 entries, 64 MiB expanded).
- Pictures are decoded in the worker by the browser's own decoder (`createImageBitmap` with colour conversion and
  premultiplication off, then `OffscreenCanvas`), which reads every PNG the game ships: indexed, grey, 16-bit,
  interlaced. TGA (uncompressed or run-length, 24 or 32 bits, either origin) has a small decoder of its own,
  `src/game-art/tga.mjs`. Pictures decode several at a time while the catalogue is assembled.
- `src/game-art/extract.mjs` runs one job; `src/game-art/extract-worker.mjs` runs it in a module worker, one job
  per worker, which ends itself afterwards; `src/game-art/extract-client.mjs` (`runGameArtJob`) starts the worker
  and returns a promise.

**The job** is `{source, base?, expect: 'game'|'pack'|'any', what?: {blocks, items, ui, atlas}, budgets?}`.
`source` and `base` are `Blob`s or bytes. The worker posts `{type: 'progress', phase, done, total}` (phases
`reading`, `blocks`, `items`, `interface`, `atlas`, `done`; at most every 50 ms), then either
`{type: 'result', catalogue, pictures: [{sha256, bytes}]}`, the bytes transferred, or
`{type: 'error', code, message, messageKey, messageParams}`. `{type: 'cancel'}` stops it; the client also ends a
worker that has not stopped two seconds after a cancel.

**Failures** carry a code and a message key: `not-a-game-archive` (not a ZIP, no block or item pictures, or a pack
where the game was expected), `not-a-resource-pack`, `too-large` (a budget ran out), `cancelled`, and `failed` for
anything unexpected. A single damaged picture or file does not fail the job: it is skipped and listed in
`problems`.

## Limits

| Budget | Default | What it bounds |
| --- | --- | --- |
| `maxSourceBytes` | 512 MiB | the archive |
| `maxEntries` | 65,535 | files in it (no ZIP64) |
| `maxEntryBytes` | 32 MiB | one file, inflated |
| `maxReadBytes` | 1 GiB | everything inflated in the job |
| `maxPictures` | 16,384 | pictures handed back |
| `maxPictureBytes` | 256 MiB | their PNG bytes |
| `maxPicturePixels` | 4096 × 4096 | one decoded picture (an animated strip included); a larger one is skipped |

A caller may lower a budget or raise it up to four times its default. Decoded pictures are cached for the job up
to 48 MB; prefetching stops at half of that. An archive up to 64 MiB given as a `Blob` is read into the worker in
one read, because a job makes thousands of small reads and each costs about half a millisecond in a browser
(about three seconds for a client archive); that memory goes with the worker. A larger archive is read in slices.

## Checked against a real archive

The Java Edition 1.21.5 client archive installed on the development machine (28.9 MB, 25,955 files), read in
place and never copied: the ZIP reader lists it in 45–80 ms and reads 2,200 of its pictures in 75–125 ms
(16 MB more heap, `tests/zip-reader.test.mjs`). A whole job in Chrome (`tests/game-art.browser.mjs`) takes
1.4–1.7 s and gives 1,102 blocks, 643 items, 17 sprites and 10 crack pictures, 1,282 distinct pictures (0.67 MB)
and a 1024 × 448 atlas of 1,745 cells. 26 entries are animated and 23 tinted. Every block and item is placed by a
category rule. 87 blocks are approximate (heads, chests, beds, banners, shulker boxes: drawn by the game's code),
757 items or blocks have no flat picture of their own (block items, air) and are not listed. Set
`STYK_GAME_ART_JAVA` to a client archive to repeat this; the tests skip it otherwise.

## Not built yet

- Where a catalogue and its pictures are stored (desktop: under user data; browser: IndexedDB), pack order and
  overlay by key, removing a pack.
- Finding the installed game, downloading it from the game's servers after consent, picking a pack.
- The Library's Blocks source, the settings, the consent text.
- Mob shapes from Bedrock geometry and player skins (a separate part, `src/game-art/shapes*`, `skins*`).
- The SHA-256 of a whole source archive (the store will need it to recognise a source it has read).
- Item tints (leather armour, potions) are not read: those items show their grey picture.
- No real Bedrock pack was available to check against: the Bedrock reader is checked on packs the tests build,
  and its sprite names (`textures/ui/heart`, `hunger_full`, …) and id renames are unconfirmed.
