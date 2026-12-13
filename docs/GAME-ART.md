# Game art

Blocks ([BLOCKS.md](BLOCKS.md)) draws with the pictures of the game a person owns. The app ships none of them:
it reads them on the person's computer from the game's own files or from a resource pack they choose, and turns
them into a **catalogue** and a set of plain PNG pictures, kept in a store outside every project. This page is the
contract for all of it: the reading (a worker: bytes in, catalogue and pictures out), the service the interface
talks to ([The service](#the-service)), the characters it makes from mobs and skins ([Characters](#characters)),
and where the art comes from and is kept on the desktop ([Desktop](#desktop)) and in the browser
([Browser](#browser)). How a person connects it, browses it in the Library and manages it in Settings › Blocks is
[BLOCKS.md](BLOCKS.md#in-the-library); that interface calls this service and nothing else.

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
  On converting a tile the ten frames travel with its figure as a single embedded strip. Older Break clips share one
  palette entry, `effect/cracks` (`src/blocks/block-effects.mjs`, [BLOCKS.md](BLOCKS.md#breaking-placing-and-drops)).
  With no pack the app draws its own progressive crack pattern.
- **Player skins**: the game's own skins for a player who has none ([The game's own skins](#the-games-own-skins)).

A **resource pack** usually changes pictures only. Read over the game it changes (the job's `base`), it is
resolved through the game's own blockstates and models, and its catalogue lists exactly the entries that take a
picture from the pack, under the game's keys. Read alone, its pictures are mapped by file name (`x.png` is block
`x`; `x_side` and `x_top` its side and top) and marked `guessed`.

**Bedrock Edition** resource packs: `textures/terrain_texture.json` and `textures/item_texture.json` name the
pictures (a path, a list of paths of which the first is used, an object with a path, or variations),
`blocks.json` (when present) says which a block shows on which side, and `textures/flipbook_textures.json`
animates them (`ticks_per_frame`, `frames`, `blend_frames`). JSON with comments and trailing commas is read.
Pictures are PNG or TGA. Ids that the editions name differently are mapped onto the Java Edition's keys
(`grass` is `block/grass_block`, `apple_golden` is `item/golden_apple`, `bed_white` is `item/white_bed`, `silver` is
`light_gray`), so one pack can stand in for another by key. An item record that names one picture per data value
(`sword`: wooden to netherite) is one item per picture, each named by its file. An old block id that stands for a
family by data value (`planks`, `wool`, `log`) is left out when two or more members named after it (`oak_planks`,
`spruce_planks`) show its pictures (`skipped.family`). Bedrock packs carry ready-coloured pictures beside grey
ones, so a picture is marked tinted only when it is grey and its block is one the game colours.

Checked on 2026-11-14 against Mojang's own Bedrock resource pack (the `resource_pack` of `bedrock-samples`
v1.26.60.5, read from the release archive): 1,300 blocks, 790 items, all 17 interface sprites (so the sprite names
below are the game's), the 10 crack pictures, 33 animated and 17 tinted entries, no damaged or unreadable file, in
31 to 37 s in Node with a JavaScript PNG decoder. Two faults were found and fixed: 287 items were missing (a
record of several pictures gave only its first: every sword but the wooden one, every filled bucket, every bed
colour), and 17 family ids were listed beside their members with their first member's picture. Left as they are:
`log2` and `leaves2` (families of one member each), and some 90 ids of the Bedrock Edition only (`border_block`,
`camera`, `chalkboard`), which keep their own keys and land in the last category of their kind.

## The catalogue

One object per job, JSON-safe:

```
{version: 1,
 source: {edition: 'java'|'bedrock', kind: 'game'|'pack'|'shapes', version?, packFormat?, name?, base?, reader?, bytes, entries, sha256},
 tints: {grass: '#rrggbb', foliage: '#rrggbb', water: '#rrggbb'},
 counts: {block, item, ui, effect, skin, mob?, animated, tinted, approximate, guessed, pictures, pictureBytes},
 entries: [Entry, …],             // blocks, then items, sprites, effects, mobs, skins; each by category, then name
 atlas: {picture, cell: 16, columns: 64, rows, width, height, count} | null,
 shapes?: [id, …],                // a shapes job: the default box model of each mob, kept as geo/<id>.json
 unplaced: [key, …],              // entries no category rule placed (given the last category of their kind)
 skipped: {noPicture, damaged, tooLarge, unchanged, family?, unreadable, unsafeNames},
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

A **mob** entry (a shapes job, [Characters](#characters)) has the same `key`, `kind: 'mob'`, `id`, `name`, `category`,
`picture` (its default look's one composed texture), `width`, `height`, `transparency` and `mean`, and:
`shape` (its default look's box model, `geo/<shape>.json`), `looks` (what its other looks are made from,
`geo/<looks>.json`) and `choices`, the looks a person can pick (`{id, name, kind: 'toggle'|'list'|'colour',
default, options: [{value, name?, color?}], requires?}`).

- `source.sha256` is the SHA-256 of the whole archive the job read, taken in the worker where its bytes pass (with
  Web Crypto on an archive read whole, in slices by `src/game-art/sha256.mjs` on a larger one). The store records it
  as the pack's `sourceHash`, and the service checks it against the hash the desktop's main process took.
- `key` is stable across versions and packs: it is how a document records which picture it took (BLOCKS.md) and
  how one pack overlays another.
- `name` is made from the id (`diamond_sword` → `Diamond Sword`, `stone_slab2` → `Stone Slab 2`) by `displayName` in
  `src/game-art/catalog.mjs`. Bedrock packs name many pictures noun first, and rules put them in the order a person says
  them (`egg_zombie` → `Zombie Spawn Egg`, `sign_birch_hanging` → `Birch Hanging Sign`, `bundle_red_open_back` →
  `Red Bundle (Open, Back)`, `potion_bottle_splash_heal` → `Splash Potion of Healing`, `record_cat` → `Music Disc
  Cat`, `minecart_tnt` → `Minecart with TNT`, `map_mansion` → `Mansion Map`); a short table of the app's own wording
  covers ids whose words run together or read wrong (`darkoak`, `tnt`, `npc`, `tropicalfish`, `jack_o_lantern`,
  `evocation_illager`, `zombie_pigman`). Checked by eye on two hundred names of each edition. The merged view names
  blocks and items from their ids again, so a pack stored by an older version reads as a new one. `category` comes from a rule table on the
  words of the id (`src/game-art/catalog.mjs`), written for this app: the game's files carry no categories.
  Blocks: Building, Natural, Wood, Stone, Ores, Plants, Coloured, Light, Redstone, Liquids. Items: Tools,
  Weapons, Food, Materials, Other (a block in the hand, a flower or a door, is Other). Mobs: Animals, Monsters,
  Villagers (and the mobs of their shape: illagers, the witch), Water, Other (golems, the allay); every mob of
  release v1.26.60.5 is placed by a rule.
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

**The job** is `{source, base?, expect: 'game'|'pack'|'shapes'|'any', what?: {blocks, items, ui, atlas}, budgets?}`.
`source` and `base` are `Blob`s or bytes; a source given as an `ArrayBuffer` is moved to the worker, not copied.
A job with no `base` may be given one later: `runGameArtJob(job, {base})` takes an async function that the worker
asks (`{type: 'need-base'}`, answered with `{type: 'base', base}`) only when the source turns out to be a Java
resource pack, so the game is read only when it is needed. The worker posts `{type: 'progress', phase, done, total}` (phases
`reading`, `blocks`, `items`, `interface`, `atlas`, `shapes`, `done`; at most every 50 ms), then either
`{type: 'result', catalogue, pictures: [{sha256, bytes}], shapes: [{id, model}]}`, the bytes transferred, or
`{type: 'error', code, message, messageKey, messageParams}`. `{type: 'cancel'}` stops it; the client also ends a
worker that has not stopped two seconds after a cancel.

**Failures** carry a code and a message key: `not-a-game-archive` (not a ZIP, no block or item pictures, or a pack
where the game was expected), `not-a-resource-pack`, `not-a-shapes-archive`, `too-large` (a budget ran out),
`cancelled`, and `failed` for anything unexpected. The service adds `busy`, `source-changed`, `no-room`,
`not-in-this-build`, `unknown-source`, `not-a-character`, `not-an-item`, `not-a-sprite` and `mobs-missing` ([The service](#the-service)). A single damaged picture or file does not fail
the job: it is skipped and listed in `problems`.

**Mobs in a job.** A job expecting `shapes` reads the archive with `READ_SHAPES` in `src/game-art/extract.mjs`,
which is `readMobArchive` (`src/game-art/mobs.mjs`); `readsShapes` in `extract-client.mjs` says the build reads
them, so the service offers the shapes download. The reader finds the folder that holds client entity files and
models (`resource_pack/` in the game's release), reads every JSON file of `entity/`, `models/`,
`render_controllers/`, `animations/` and `animation_controllers/`, lists the mobs (Shapes, below) and, for each,
decodes the pictures its entity file names (kept while mobs need them, at most 48 MB decoded), makes its default
look, and returns: its catalogue entry, its default look's box model (`shapes`, kept as `geo/<id>.json` and listed
in `catalogue.shapes`), what its other looks are made from (`looks`, kept as `geo/<id>.looks.json`, not listed),
and every picture it can wear plus its default look's composed picture, each once, in the job's pictures. A mob
whose look cannot be made is skipped and listed in `problems`; an archive with no mob fails with
`not-a-shapes-archive`. The catalogue's `source.reader` is the reader's version (`MOBS_READER`), so a store read by an
older one is read again with the next connection. Tests pass a reader of their own as `context.readShapes`.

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

## The service

`src/game-art/service.mjs` is the interface's one door to game art, the same on the desktop and in the browser: it
**connects** a source (reads it, unpacks it on the worker, writes the pack into the store, with progress,
cancellation and clear failures; the game and its mobs with one consent), **lists** what is connected, **gives**
catalogues, pictures and shapes to whoever shows or places them, and **makes characters** of mobs and skins
([Characters](#characters)). `gameArtService()` is the app's one service: on the desktop's bridge when the page has
one, on the browser's store otherwise. Both platforms (`src/game-art/platforms.mjs`) are objects of one shape (a
store, what the build can do, the installed versions, `open(source)` for a source's bytes), so the service has no
branch beyond that choice; `createGameArtService({platform, runJob, decodePicture})` makes one for a test.

| Call | Answer |
| --- | --- |
| `status()` | `{platform, packs, bytes, limits: {total, pack}, can, mobs, busy}`: the packs in priority order, first wins, each `{id, kind, origin, label, version, sourceHash, bytes, counts, created}`; `can` is `{installed, download: {client, shapes}, skinByName, reveal, shapes}`; `mobs` is `{connected, pack, version, count, current}` (`current`: read by this version of the app) |
| `sources()` | what a person can choose now: `{type: 'installed', version, versionType, size, released}` for each installed version, `{type: 'download', what: 'client'\|'shapes'}`, `{type: 'file', accept}` |
| `connect(source, {onProgress, signal, base, mobs})` | the new pack, or null when the person closed the desktop's file dialog; for the game, with `mobs: {connected, pack, added, error?}` ([One consent](#one-consent)) |
| `cancel()` | stops the connection that is running |
| `catalogue()` | the merged view: `{packs: [{id, kind, label, version, atlas, tints}], entries, get(key), shapes}` |
| `picture(entry, {as, top})` | a picture's PNG bytes, or with `{as: 'bitmap'}` a new `ImageBitmap` the caller closes; `top` for the entry's top picture |
| `atlas(packId, {as})` | `{description, bitmap}`, decoded once and shared while the pack is in the store (not to be closed), or `{description, bytes}` |
| `shapes()`, `shape(entry)` | the merged shapes `[{id, pack}]`, and one shape's model |
| `looks(entry)` | a mob's choices of look, from its catalogue entry ([Characters](#characters)) |
| `character(entry, look?)` | a mob as `{model, picture: {bytes, sha256, width, height}, name, source}` |
| `playerCharacter(skin \| 'default' \| 'plain', {arms?})` | a player from a skin file's bytes, one of the game's own skins, what a new player wears (`'default'`: the game's Steve when the game is connected, else the app's plain skin) or the app's plain skin, as `character` answers |
| `skins()` | the game's own skins: `[{key, id, name, pack, picture, arms, default}]`, the default first ([The game's own skins](#the-games-own-skins)) |
| `item(entry)` | an item, or a block held as one, as a figure: `{model, picture, name, source}` ([Items and interface pictures as figures](#items-and-interface-pictures-as-figures)) |
| `sprite(entry)` | an interface picture (hearts, hunger, the hotbar, its selection) as a flat figure, answered as `item` answers |
| `setOrder(ids)`, `remove(id)` | the new order; the packs left |
| `skinByName(name)` | desktop: `{name, slim, width, height, bytes}` ([A skin by player name](#a-skin-by-player-name)) |
| `reveal()` | desktop: the store's folder in the file manager (`revealGameArt`) |
| `on(type, listener)` | `progress` `{phase, done, total, part, fraction}`, `connected` `{pack}`, `removed` `{id}`, `order` `{order}`, and `changed` after each of those or when another tab changed the store; returns a function that stops listening |

**A source** is `{type: 'installed', version}`, `{type: 'download', what: 'client', version?}` (the latest release
when no version is named), `{type: 'download', what: 'shapes'}`, or `{type: 'file', file?}`: a `File` the page has
(from a file input or a drop), or on the desktop, without one, the native dialog for a pack.

**A connection** is one job from the choice to a finished pack:

1. The platform reads the source. The desktop reads the bridge's chunks into one `Blob`, asking for each when the
   last has arrived (a download's progress is how much of it has arrived); the browser takes a picked `File` as it
   is, or runs its download worker ([Browser](#browser)).
2. The unpacking worker reads it (`expect` is `game` for an installed or downloaded game, `shapes` for the shapes,
   `any` for a file) and names it by its SHA-256. Where the platform hashed the bytes too (the desktop's main
   process, the browser's download worker), the two must be equal, or the connection fails with `source-changed`.
3. The pack's `kind` is `shapes` for the shapes download, `game` when the worker found the game's client, else
   `pack`; its `label` is the game's version, a Bedrock pack's own name or the file's name without its extension;
   its `version` the game's version or the release tag.
4. What is to be written is counted first: the store is asked for the room (`prepare`; the browser compares it with
   its storage estimate) and the pack's limits are checked before a byte is written. Pictures and shapes are written
   in batches of up to 64 files or 4 MB (`writePackEntries`: one bridge call each on the desktop, where a call per
   file took about a second of a game's connection), four batches at a time, the catalogue last, then the write is
   finished. A failure or a cancellation anywhere cancels the write, so the store is as it was.

The progress phases are `source` (with `download: true` while downloading), `base`, the worker's `reading`,
`blocks`, `items`, `interface`, `atlas` and `shapes`, then `storing` and `done`. Each event also says which
`part` of the connection it belongs to (`game` or `mobs`) and `fraction`, the whole connection's progress from 0
to 1, which never goes back: a dialog shows one bar.

**One consent.** Connecting the game, on a platform that can get the mob shapes (`status().can.shapes`), gets
both in one connection: the game (installed, downloaded, or a picked version archive that turns out to be the game),
then the shapes download, read and stored as a pack of its own (`kind: 'shapes'`, newest on top, so it lists above
the game). `connect(source, {mobs: false})` leaves them out; a resource pack does not bring them. The bar gives the
game 15 % of its length when it is read from the disk and 40 % when it is downloaded, and the mobs the rest.

- The answer is the game's pack with `mobs: {connected, pack, added, error?}`. When the store already has the
  latest shapes release read by this version of the app, nothing is downloaded again (`added: false`; on the
  desktop the read the bridge began is ended at once).
- A failure in the mobs part keeps the game, which is whole, and answers `mobs.error`: `{code: 'mobs-missing',
  cause, message, messageKey, messageParams}`, the message "The game art was added, but its mobs were not: <the
  cause> Connect the game again to add them." A stop while the mobs are read is answered the same way, with the
  cause `cancelled`; a stop before the game is stored rejects with `cancelled` as before. `connected` is emitted
  for each pack added.
- `connect({type: 'download', what: 'shapes'})` adds the mobs alone (a retry).

**One at a time.** A second `connect` while one runs is refused with `busy` ("Game art is already being added. Wait
for it to finish."). Cancelling (the `signal`, or `cancel()`) stops the connection wherever it is: the source read
(on the desktop the main process ends the read and stops its download; in the browser the download worker is
stopped), the job or the write, and `connect` rejects with `cancelled`. Nothing is left of it but a desktop
download's partial file, kept on purpose for the next attempt to continue ([Downloads](#downloads)).

**A pack read over its game.** When the worker finds a Java resource pack and asks for its game, the service takes
the first game pack in the order and reads that game again without asking the person: the installed version of
that id where the desktop has it, else, for a game that came from a download, the same version downloaded again
(in the browser the HTTP cache usually answers; the desktop downloads it). It is used only when its SHA-256 is the
game pack's `sourceHash`. Without a game pack, for a game that was a picked file (a page cannot open a file again
by itself), or with `connect(source, {base: false})`, the pack is read alone and its pictures are matched by file
name (`guessed`).

**The merged view** holds every pack's entries in the order, the first pack winning by key, each entry a copy with
`pack`, the id of the pack it came from, sorted as a catalogue is. It is built from the catalogues alone (no picture
is opened) and kept until the store changes: a connection, a new order, a removal, or another tab's change in the
browser. The parsed catalogues of the packs in the store are kept with it (at most 32, the store's limit), so a new
order needs no read; a removed pack's go. **Pictures** are read by pack and SHA-256 and kept in a cache of at most
8 MB and 512 pictures, least recently used first; one larger than a quarter of that is not kept. A pack's atlas
bitmap is decoded once and dropped with the pack.

**Shapes** are written where the service writes a job's files (`shapeFiles` in `service.mjs`): each shape a job
returns becomes `geo/<id>.json` in its pack (the mobs' looks files too), the catalogue lists the box models' ids,
and `shapes()` merges them by id, the first pack winning.

## Characters

A character is what a figure is built from: a box model (docs/BLOCKS.md, `_stykBox`) and **one picture** that every
box of it reads. The service makes one from a mob in any look, or from a player's skin with no game art connected.

**What is stored at connect time, and what is made when a look is picked.** A mob can be drawn in some 230 looks
one choice at a time (the 90 mobs of release v1.26.60.5) and in many more when choices combine (a villager's biome,
profession and level), so looks are not stored ahead. The store keeps, per mob: its default look's box model and
composed picture (read as they are, so the Library's card and the default character need no work), its looks
file, and each picture it can wear, once (`readMobArchive`). For the whole release that is 1.7 MB: 576 pictures
(0.72 MB), the default models (0.15 MB), the looks files (0.81 MB) and a 54 KB catalogue. Any other look is made in
the page when it is picked (`makeLook` in `mobs.mjs`): the looks file is parsed (kept for the last 16 mobs), the
look resolved by the same code as at connect time, its few layer pictures read and decoded, composed with their
tints, encoded as a PNG and named by its SHA-256. In Chrome that took 25 ms for a mob's first look in the browser
test. The last 16 characters made are kept (at most 4 MB of pictures), and dropped with their pack.

- `looks(entry)` lists a mob's choices from its catalogue entry, without opening a file: `{id, name, kind, default,
  options: [{value, name?, color?}], requires?}`. `kind` is `toggle` (a baby, saddled, tamed), `list` (a coat, a
  profession; each option named after the picture it picks) or `colour` (a tint, below). `requires` names what must
  be chosen for a choice to show (a collar needs `{"query.is_tamed": 1}`).
- `character(entry, look?)`: `entry` is a merged catalogue entry of kind `mob` (anything else fails with
  `not-a-character`); `look` maps choice ids to values, absent ones taking their defaults, unknown ones ignored.
  The answer is `{model, picture: {bytes, sha256, width, height}, name, source}`. `source` is what a figure records:
  `{pack, key, look, sha256}`, `look` holding only what differs from the defaults, keys in order, so the same look
  is always the same record. The model is the caller's own copy; the picture's bytes are shared and not to be
  changed.
- `playerCharacter(skin, {arms})`: `skin` is a skin file's bytes (a PNG; `readSkin` checks it, and refuses what is
  not a skin with its message); one of the game's own skins (a `skins()` item or its merged entry; one no longer in the
  merged view fails with `not-a-skin`); `'plain'`, the app's own plain skin (`defaultSkin` in `skins.mjs`, made pixel
  by pixel: short dark hair, two eyes, a muted shirt, trousers and shoes; nothing of the game); or `'default'`, what a
  new player wears: the game's default skin when the game is connected, else the plain one. Its arms are what the skin
  shows (a game's skin: the arms of its first picture) unless `arms` says otherwise, which for a game's skin also picks
  its picture for those arms where the game has one; the model is `playerShape`. `source` is `{kind: 'own-skin',
  sha256}`, with `default: true` for the app's skin and `skin` (its key, `skin/steve`) for one of the game's, which a
  figure stores as any skin (its picture is in the document, so it opens anywhere). A game's skin is named after its
  file (Steve).

### The game's own skins

A Java game archive keeps the skins the game gives a player who has none under
`assets/minecraft/textures/entity/player/wide/<name>.png` (classic arms) and `…/slim/<name>.png` (slim arms); 1.21.5 has
nine names, each in both. Versions before those folders keep one, `textures/entity/steve.png`. Reading the game
(`readPlayerSkins` in `java-assets.mjs`) lists each name once as an entry of kind `skin`: `{key: 'skin/<name>', kind:
'skin', id, name, category: 'Skins', picture, width, height, arms, transparency, mean, slim?}`, `picture` its classic
skin (or its slim one when the game has only that, with `arms: 'slim'`) and `slim` `{picture, width, height}` its slim
skin where it has both. A picture that is not a skin's size is left out. Skins take no atlas cell and are not listed
in the Library; a pack read over its game lists none (a pack read alone lists those it holds). The names and pictures
come from the archive: the app knows one name, `DEFAULT_SKIN` (`steve`, `catalog.mjs`), the one a new player wears.
`skins()` lists them from the merged view, the default first and the rest by name. A game read by a version of the
app before skins has none, so a new player wears the plain skin until the game is connected again.

**Tints.** The game multiplies a colour into some layers in its materials, which no pack file describes; the app's
own table (`TINT_RULES` in `shapes-catalogue.mjs`) says where. Each such colour is a choice of kind `colour`, with
the sixteen dye colours (and, for leather, its undyed brown) as options; any `#rrggbb` is accepted too.

| Choice | Mobs | Layer | Default |
| --- | --- | --- | --- |
| `tint.wool` Wool colour | the sheep | where its alpha mask marks wool | white |
| `tint.collar` Collar colour | the wolf and the cat, tamed | where its alpha mask marks the collar | red |
| `tint.leather` Leather colour | a mob with a picture named for leather (a horse's armour) | where the mask marks leather | undyed |
| `tint.body`, `tint.pattern` Body and Pattern colour | the tropical fish | its first and second layer, wholly | orange, white |

A masked layer keeps an alpha of 255 where the colour goes and 16 or less where it does not: only the first is
multiplied, then the layer is drawn opaque as before. This fixes the looks the trial found wrong for want of tints:
the four tropical fish looks (almost white before), leather horse armour, collars and dyed wool.

## Items and interface pictures as figures

An item, a block held as an item and an interface picture are put on the stage as figures too, made by the service the
way a character is: a box model and one picture.

- `item(entry)`: `entry` is a merged catalogue entry of kind `item` or `block` (anything else fails with `not-an-item`,
  "This is not an item or a block."). Its picture is read from its pack (an animated one at its first frame, a grey one
  the game colours in its tint) and made a box model by `itemShape` (`src/game-art/item-shapes.mjs`, docs/engine/boxes.md,
  Items): one part a texel deep that takes the orientation of the part it is joined to, its origin at the grip, a node at
  its tip. How it is held is `heldKind`: a block at its middle, an item whose id names a tool (sword, pickaxe, axe,
  shovel, hoe, spear, mace, trident, stick, rod, bone, brush; the game says so in item models a store does not keep) at
  the lower end of its handle, any other item at its middle. Joined to a hand with no facing of its own, it lies as a
  held tool does (the hand's rest, Shapes below).
- `sprite(entry)`: `entry` is a merged entry of kind `ui` (else `not-a-sprite`, "This is not an interface picture.").
  The model is `spriteShape`: one part, one box the size of the picture with no depth, its front the picture and its
  back the picture's mirror, standing on the middle of its lower edge; it is not an item and takes no holder's
  orientation. Its texture is the whole picture, margins kept, so a hotbar and its selection line up as the game draws
  them.

Both answer `{model, picture: {bytes, sha256, width, height}, name, source: {pack, key, sha256}}`: the model the caller's
own copy, the picture's bytes shared and not to be changed. What they made is kept for the next ask, the last 64 or
2 MB of pictures, least recently used first, and dropped with its pack; characters are kept the same way
(`madeCache` in `service.mjs`, 16 and 4 MB).

## Browser

The browser build runs the same service on its own store and sources (`webPlatform` in `src/game-art/platforms.mjs`).

**The store** (`src/game-art/web-store.mjs`) is the desktop store's contract on IndexedDB, in a database of its own,
`stykanimate-game-art`, as My library has its own: the same calls, the same names (`catalog.json`,
`t/<sha256>.png`, `geo/<shape>.json`, checked by the same rules), the same limits (512 MiB in all, 200 MiB and
50,000 files a pack, 32 packs, two writes at a time) and the same messages; a unit test holds both stores to the
same answers on names and limits. Its stores are `meta` (the order), `packs` (each pack's description), `files`
(`<pack id>/<name>`, each an `ArrayBuffer`, which every engine keeps) and `writes` (the writes under way).

- A write puts its files under the id its pack will have, which no index names until it finishes. Finishing writes
  the description, the new order and, for a pack of the same kind and source, the removal of the one it replaces,
  in one transaction: a pack is whole or absent. Pictures are written in batches of 128 (or 8 MB), one transaction
  each.
- A cancelled or failed write deletes what it wrote. One a closed tab left behind is deleted the next time the store
  opens, ten minutes after its last write.
- Another tab's change reaches the service through a `BroadcastChannel`, and its merged view is rebuilt.
- **Room.** Before a pack is written the store compares its size with `navigator.storage.estimate()`, and refuses a
  pack that does not fit: "This game art needs 2 MB of browser storage, and 1 MB is free. Free up space, then try
  again." (`no-room`). The first time, it asks the browser to keep the site's storage (`navigator.storage.persist()`)
  where the browser offers that; whether it does is the browser's decision. As for My library, a browser may still
  clear a site's storage ([WEB.md](WEB.md#autosave-and-the-libraries-in-the-browser)): the game art is then connected
  again.

**Sources.** A file the person picks (the game's version archive, `<version>.jar` from the launcher's
`versions/<version>/` folder, or a pack, `.zip` or `.mcpack`), and the download of the game's client. The download
runs in a worker (`src/game-art/web-download.mjs`, `web-download-worker.mjs`) with the care the desktop takes:

| What | From | Checked against |
| --- | --- | --- |
| The launcher's version list | `piston-meta.mojang.com/mc/game/version_manifest_v2.json` (at most 4 MiB) | |
| A version's description | the address the list gives, on `piston-meta.mojang.com` (at most 2 MiB) | the SHA-1 the list states |
| The client archive | the address the description gives, on `piston-data.mojang.com` (at most 128 MiB) | the size and SHA-1 the description states |

Every request is a GET over HTTPS to one of these two hosts, with no credentials and no referrer; a redirect is
refused; answers are size-bounded before and while they are read; a host that does not answer within 20 seconds,
or stops sending for 30, is given up on with a message; cancelling stops the fetch, and nothing of a stopped
download is kept. The archive is read into one buffer of the size its description states, hashed (SHA-1 and
SHA-256) in the worker, and moved, not copied, to the page and on to the unpacking worker. Both hosts answer any
origin (`Access-Control-Allow-Origin: *`, checked on 2026-11-14), and their archives are cacheable for 14 days, so a
pack's base downloaded again usually comes from the browser's cache.

**The mob shapes** come another way. GitHub serves release files from `release-assets.githubusercontent.com`, which
sends no `Access-Control-Allow-Origin`, so no page may read the release archive; `api.github.com` and
`raw.githubusercontent.com` answer any origin (checked on 2026-11-14). So the browser reads the files of the
release's tagged tree (`downloadShapes` in `src/game-art/web-shapes.mjs`, in the download worker):

| What | From | Checked against |
| --- | --- | --- |
| Which release is latest | `api.github.com/repos/Mojang/bedrock-samples/releases/latest` (at most 512 KiB); the pinned release when it cannot say | |
| The tree of the release, folder by folder | `api.github.com/repos/Mojang/bedrock-samples/git/trees/<tag or tree>` (about ten listings, each at most 8 MiB) | each listing rebuilt as git's tree object and hashed: the root against the tree recorded for the pinned release (`PINNED_SHAPES_TREE`), every folder against the hash its parent lists |
| Every JSON file of `entity/`, `models/`, `render_controllers/`, `animations/`, `animation_controllers/`, then the pictures the mobs' entity files name | `raw.githubusercontent.com/Mojang/bedrock-samples/<tag>/resource_pack/<path>` (each at most 4 MiB, 4,000 files and 64 MiB in all, twelve at a time) | the size and git blob hash the listing states |

The files are packed in one stored ZIP laid out as the release's own (`resource_pack/…`, in name order with fixed
dates, so the same files are the same bytes), hashed, and handed to the unpacking worker as any download is: the
shapes job cannot tell it from the release archive (both gave the same catalogue, byte for byte, for release
v1.26.60.5). For that release it is 1,362 requests (10 to the API, 1,352 raw files) and a 4.0 MB archive, read in 46 s
from Node on the development machine (HTTP/1.1; a browser's HTTP/2 shares its connections). GitHub allows 60 API
requests an hour without signing in; a refusal for that reason says "GitHub allows only a few downloads an hour
without signing in. Wait up to an hour, then try again." Given the release the store already has (`have`), only the
first request is made. A release newer than the pinned one has no recorded root: its root listing is taken as
GitHub's API gives it, and everything below it is checked against that.

**Not in the browser**, answered with `not-in-this-build`: the installed game (a page cannot see the launcher's
folder; pick the version's `.jar` instead), a skin by player name, and Show in folder.

**The security policy** of the browser build allows exactly `connect-src 'self' https://piston-meta.mojang.com
https://piston-data.mojang.com https://api.github.com https://raw.githubusercontent.com`, in the built page's tag and
in `web/_headers` (a tag and a header both apply, so both must allow it). `index.html` keeps `connect-src 'self'`, which the desktop window uses: its downloads run in the main
process. `scripts/build-web.mjs` widens the built page's tag (`markWebPolicy`), `tests/shell-contract.test.mjs`
holds both texts, and `npm run web:verify` fails a site whose page and headers disagree or connect anywhere else.

**Checks.** `tests/game-art-service.test.mjs`: the service on both platforms with jobs run in place, the browser's
store over memory, and its download against the loopback stand-in (`tests/support/game-art-services.mjs`).
`tests/game-art-service.browser.mjs` (`npm run test:game-art`): IndexedDB and both workers in Chrome, the game
downloaded from the stand-in with its mobs read from a made-up repository tree, a mob in a picked look and a player
taken out as characters, a pack picked through a file input and read over the game, a picture and the atlas read
back, a cancelled connection, a new order, a removal, and a reload. The stand-in serves GitHub's tree listings and
raw files with real git hashes (`gitRepository`), and a unit test refuses a changed file and a "wait" answer.

## Desktop

The desktop app finds the game a person installed, downloads what Blocks needs from the game's own servers, hands
those bytes to the page in chunks, and keeps what the page unpacked in a store outside every project. The main
process does all of it: `desktop/game-art-sources.cjs` (where the art comes from) and `desktop/game-art-store.cjs`
(where it is kept), reached through the calls below. The page's worker does the unpacking; nothing here reads an
archive's contents. The page reaches these calls only through the service ([The service](#the-service);
`desktopPlatform` in `src/game-art/platforms.mjs`).

### The bridge

`window.stykDesktop` gains these calls (`desktop/preload.cjs`, handlers in `desktop/main.cjs`). Each is checked
in the main process; a version is named by its id, a pack by its store id, a file in a pack by its fixed name, and
no path crosses in either direction. A failure is an error whose message says the cause in the interface language
(message keys `desktop.gameArtSources.errors.*` and `desktop.gameArtStore.errors.*`).

| Call | Answer |
| --- | --- |
| `gameArtStatus()` | `{packs, bytes, limits: {total, pack}}`: the packs in priority order, first wins, each with its description |
| `findInstalledGame()` | `[{id, type, size, released, modified, sha1}]`, newest release first (below) |
| `beginGameRead(versionId)` | a read of that version's archive: `{token, size, maxChunkBytes, version, type, sha1}` |
| `beginDownload({kind: 'client', version?})` | a read of the client archive (the latest release when no version is named): `{token, size, maxChunkBytes, resumedFrom, version, type, sha1}` |
| `beginDownload({kind: 'shapes', have?})` | a read of the mob shapes, assembled in the main process: `{token, size, maxChunkBytes, resumedFrom, version, sha256}` (`version` is the release tag; `size` is 0 and `sha256` null until the archive is whole), or `{token: null, skipped: true, version}` when the latest release is `have`, the one the store already has |
| `pickPack()` | a native dialog for a `.zip` or `.mcpack`; `null` when cancelled, else a read: `{token, size, maxChunkBytes, name}` |
| `readSourceChunk(token)` | `{bytes, done, read, total, received}`; the last chunk also has `sha256`, the whole source's |
| `cancelSourceRead(token)` | `{cancelled}`; ends a read, and stops a download |
| `skinByName(name)` | `{name, slim, width, height, bytes}`: the player's skin as PNG bytes and whether the profile says slim arms |
| `beginPackWrite({kind, origin, label, version, sourceHash})` | `{token, limits: {pack, available}}` |
| `writePackEntry(token, name, bytes)` | `{written, bytes}`: one file of the pack (names below) |
| `writePackEntries(token, [{name, bytes}])` | `{written, bytes}`: up to 256 files and 16 MiB in one call, each checked exactly as `writePackEntry` checks one; the first refusal is the call's answer, and the page then cancels the write |
| `finishPackWrite(token)` | the new pack's description with its `id` |
| `cancelPackWrite(token)` | `{cancelled}`; what the write stored is deleted |
| `readGameArt(packId, name)` | the file's bytes |
| `setPackOrder(ids)` / `removePack(id)` | the new status |
| `revealGameArt()` | opens the store's folder in the file manager ("Show in folder"); the page learns no path |

Four calls are beyond the list the plan named; the fourth, `writePackEntries`, stores a connection's files in batches (a call per file was about a second of a connection). A source must be read and stopped somehow, and the existing file
reads (`readFileChunk`) cannot wait for a download that is still arriving: hence `readSourceChunk` and
`cancelSourceRead`. `revealGameArt` is what the service's `reveal()` needs to show the store without a path.

A read is acknowledged: the page asks for the next chunk (4 MiB at most) when it has handled the last. While a
download is still arriving, the call waits for the bytes; `received` is how much has arrived, the progress to show.
While the mob shapes are still being assembled, the call answers with the progress alone, at most every 100 ms: no
bytes, `received` the files read and `total` the files known so far; then the archive in chunks as any download. The
last chunk is given only after the whole source matched its expected hash (the description's SHA-1 for the game's
archive, installed or downloaded; for the shapes, each file its git hash, or GitHub's SHA-256 for the release
archive), so a page that reaches `done` holds verified bytes. A read the page leaves alone for five minutes is closed.

### Finding the installed game

The standard launcher's folder: `%APPDATA%\.minecraft` on Windows; `~/.minecraft` and the Flatpak's
`~/.var/app/com.mojang.Minecraft/.minecraft` on Linux; `~/Library/Application Support/minecraft` on macOS
(untested). `STYK_GAME_INSTALL_DIR` replaces them (scripts and tests).

A version is a folder `versions/<id>/` with `<id>.json` and `<id>.jar`, and it is listed only when the archive has
exactly the size its description states for the game's client, so a modded launcher's patched archive is not
taken for the game's art. Each client is listed once (by its SHA-1), in this order: releases, snapshots, old
versions, then `modded` (a launcher or loader other than the game's own, or a version that inherits from
another), newest first within each. On the owner's computer this listed 1.21.5 and four modpacks whose folders
hold a client of their own, skipped a modpack's byte-identical copy of 1.21.5 and a folder holding only
`natives/`, and took 9 ms.

### Downloads

| What | From | Checked against |
| --- | --- | --- |
| The launcher's version list | `piston-meta.mojang.com/mc/game/version_manifest_v2.json` (at most 4 MiB) | |
| A version's description | the address the list gives, on `piston-meta.mojang.com` (at most 2 MiB) | the SHA-1 the list states |
| The client archive | the address the description gives, on `piston-data.mojang.com` (at most 128 MiB) | the size and SHA-1 the description states |
| Which shapes release is latest | `api.github.com/repos/Mojang/bedrock-samples/releases/latest` (at most 512 KiB) | |
| The mob shapes, file by file | the release's tree on `api.github.com` and its files on `raw.githubusercontent.com`, as the browser reads them ([Browser](#browser)) | each listing its git tree hash, each file its size and git blob hash |
| The shapes archive, when GitHub's API asks to wait | `github.com/Mojang/bedrock-samples/releases/download/<tag>/bedrock-samples-<tag>-full.zip`, which GitHub answers with one redirect to `release-assets.githubusercontent.com` (or `objects.githubusercontent.com`) (at most 192 MiB) | the size and SHA-256 recorded for the pinned release |

Every request is a GET over HTTPS to one of these fixed hosts, with the user agent `StykAnimate` and nothing about
the person or their projects. Redirects are refused, except GitHub's one redirect from a release download to its
asset host. Answers are size-bounded before and while they are read. A host that does not answer within 20
seconds, or stops sending for 30, is given up on with a message.

**The mob shapes** are read as the browser reads them: the main process runs the page's own reader
(`src/game-art/web-shapes.mjs`, `latestShapesTag` then `assembleShapes`, loaded from the folder that holds the page)
with a `Downloader` of its own (the fixed hosts, bounds and timeouts above, the user agent `StykAnimate`, the read's
cancellation), lists the release's tree, reads only the files the mobs need, each checked against its git hash, and
packs them into one archive in memory (4.0 MB for v1.26.60.5), which the page reads in chunks as any download. The tag
is given to the page as `version` at once, for the pack's description; given `have`, the release the store already has,
the call stops after that one request ([One consent](#one-consent)).

The tree takes about ten requests of GitHub's API, which allows 60 an hour without signing in. When the API asks to
wait (before the tree is listed, or partway through it for the pinned release), the read continues with the release's
full archive instead (`bedrock-samples-<tag>-full.zip`, 169.6 MB for v1.26.60.5), which needs none: one verified
request that continues where it broke off, checked against the size and SHA-256 recorded in `game-art-sources.cjs` for
the pinned release (a newer release's archive has no hash the app knows, so it fails with the API's message). The
small archive (`-min.zip`, 14.6 MB) holds no mob pictures. When the API cannot say which release is latest, the
pinned release (v1.26.60.5) is read.

A download is written to `<store>/downloads/<kind>.part` as it arrives (one per kind) and deleted once the page has
read it to the end. A download that broke off or was cancelled keeps what arrived: the next attempt at the same
file hashes it again and asks only for the rest (both hosts answer byte ranges). A file that does not match its
hash is deleted.

Measured on 2026-11-14 against the real services: the 26.3 client (41,483,720 bytes) downloaded and was verified
in 12.6 s; the small shapes archive in 17.9 s; reading the installed 1.21.5 archive (29 MB) through the bridge took
49 ms. The full shapes archive arrived at about 2.3 MB/s from GitHub's asset host (a 50 s sample).

A whole connection of the installed 1.21.5 and its 90 mobs, measured on 2026-11-15 through the service with the main
process's sources and store in Node (unpacking with a JavaScript PNG decoder, the same in both): with the full
archive 77.7 s (63 s downloading 170 MB, 13 s unpacking it); file by file 11.3, 14.9 and 19.0 s in three runs (8 to
15 s reading 1,352 files, 1.7 MB stored either way).

### A skin by player name

Desktop only. The typed name, and nothing else, goes to `api.minecraftservices.com/minecraft/profile/lookup/name/<name>`,
the address the game's documentation names now; when that answers anything but a profile, "no such player" or "too many
requests" (a 403, a server error, an answer of another shape, no connection), the older
`api.mojang.com/users/profiles/minecraft/<name>` is asked once (it is documented to answer a stray 403 now and then).
The answer's profile id goes to `sessionserver.mojang.com/session/minecraft/profile/<id>`; the skin address that
profile gives must be on `textures.minecraft.net` and is asked over HTTPS. The answer is the PNG (64×64, or the
older 64×32), the player's name in the profile's own letter case, and whether the profile says slim arms. A name is
1 to 16 letters, digits or underscores. Lookups run one at a time and at most one a second; a name looked up in the
last ten minutes is answered again without asking (16 names at most); a "too many requests" answer stops lookups for
as long as the service asks (a minute when it does not say).

Checked against the real services on 2026-11-15: both profile addresses answer `{id, name}`, and an unknown name with
404 and `{path, errorMessage}` (the older address once answered 204, which is still read as "no such player").

Each failure is said in plain words (`playerFailure`): an unknown name "No player has this name."; a player without a
skin of their own "This player uses a default skin."; no connection "Could not reach <host>. Check your connection
and try again."; a rate limit "Too many player lookups. Wait a minute and try again."; a server error "<host> did not
answer as expected. Try again later."; and any answer this version cannot read (another status, a redirect, a profile
or session of another shape) "The game's player service answered in a way this version does not understand. An
update of StykAnimate may fix it." The page shows the sentence alone, without what Electron puts before an error of
the main process (`failureMessage`, `src/blocks/connection.mjs`).

### The store

`<user data>/game-art/` (`STYK_GAME_ART_DIR` replaces it for tests and scripts), outside Documents so it is never
synced, and outside every project:

```
index.json                    {"version": 1, "order": [packId, ...]}   first wins
packs/<id>/pack.json          kind, origin, label, version, sourceHash, bytes, counts, created
packs/<id>/catalog.json       the catalogue the page wrote
packs/<id>/t/<sha256>.png     each picture, named by its SHA-256
packs/<id>/geo/<shape>.json   each shape: a mob's default box model, and what its looks are made from (<mob>.looks.json)
staging/<token>/              a pack being written
trash/                        a pack on its way out
downloads/                    downloads in progress
```

A pack's description: `kind` is `game` (the game's own art), `shapes` (the mob shapes) or `pack` (a resource
pack); `origin` is `installed`, `download` or `file`; `label` is what the person sees (1 to 120 characters);
`version` the game version or release tag, or `null`; `sourceHash` the SHA-256 of the source the pack was
unpacked from (the last chunk's `sha256`). The store adds `bytes` (`total`, `pictures`, `shapes`, `catalog`),
`counts` (`pictures`, `shapes`) and `created`.

`writePackEntry` accepts exactly three kinds of name: `catalog.json` (JSON, at most 32 MiB), `t/<64 hex>.png` (a
PNG whose SHA-256 is its name, at most 4 MiB; the same picture written twice is kept once), and
`geo/<shape>.json` (JSON, at most 4 MiB; a shape id is lower-case letters, digits, `_`, `.` and `-`, starts with a
letter, digit or `_`, and is not a name Windows reserves). `readGameArt` accepts the same names and checks a
picture against its name as it reads it, so a damaged pack says so.

A write goes to `staging/<token>/`. Finishing it needs the catalogue, writes `pack.json`, renames the folder into
`packs/` and then writes the index, so a cancelled, failed or interrupted unpacking leaves no half pack; what an
interrupted one leaves in `staging/` or `trash/`, and a pack folder the index does not name, is removed when the
store next opens. A new pack goes to the top of the order. A pack of the same kind and source as one in the store
replaces it in its place when it finishes (under a new id), and the old folder is deleted. `removePack` takes the
pack out of the index, then deletes its folder. A write left without a call for ten minutes is cancelled.

Limits: 200 MiB a pack and 512 MiB for the whole store (pictures, shapes and catalogue as written), 50,000 files a
pack, 32 packs, two writes at a time. A write that would pass a limit is refused with a message that names it
("This pack needs more than 200 MB, the limit for one pack.", "Game art is limited to 512 MB in all. Remove a pack
to make room."); a full disk says so too. Downloads in progress are not counted: at most one client (128 MiB) and
one shapes archive (192 MiB) exist at a time.

### Checks

- `tests/game-art-store.test.mjs`: staging, cancelling, limits, order, replacing, removal, cleaning after a crash,
  refusal of every name that is not the store's own, and writing in batches.
- `tests/game-art-sources.test.mjs`: against `tests/support/game-art-services.mjs`, a loopback stand-in for every
  host (`STYK_GAME_ART_SERVICES=http://127.0.0.1:<port>` serves `https://<host>/<path>` as `/<host>/<path>`, and
  only a loopback address is accepted): a verified download, a wrong hash, a redirect to another host, a stall,
  continuing a broken download, cancelling, the mob shapes read from a made-up release tree (progress while assembled,
  a changed file, `have`, a cancel, and the archive read instead when the API asks to wait, before or partway), the
  installed game (made by the test), a chosen pack, and skin lookups with each of their failures (an unknown name in
  both answers the services give, a stray 403 answered by the older address, a server error, answers of another shape,
  a rate limit, no network), against replies of the services' recorded shapes that the stand-in writes.
- `npm run test:player-name:desktop` (`scripts/smoke-player-name.mjs`): Library › Blocks › Player name… in a real
  window. Against the stand-in, a name typed in other letter case than the profile's looked up and added, a name added
  with Enter alone, and each failure said in the dialog with the name still typed. Then, when the machine reaches the
  real services (it skips and says so when it does not), a made-up name nobody has is answered "No player has this
  name."; with `STYK_PLAYER_NAME` set, that player is looked up and added too. No real name is in the repository.
- `npm run test:game-art:desktop` (`scripts/smoke-game-art.mjs`): every call above in a real window against the
  stand-in, an installed game the script makes and a scratch store, and a check that the window itself still
  cannot reach the network; then one whole connection through the service: the stand-in serves a made-up client
  archive and a made-up release tree of mob shapes (read file by file in the main process, with its progress, and
  handed over as one archive), which are unpacked, stored in batches and read back, and a mob in a picked look and a
  player come out as characters.

No file of the game is in any of them: the archives are bytes the tests make, and the skin is a generated picture.

## Not built yet

- Item tints (leather armour, potions) are not read: those items show their grey picture.
- Mobs of a Bedrock resource pack a person picks are not read: only the shapes download brings mobs.

## Shapes

Every part of a character is a box whose faces are pictures (docs/BLOCKS.md). The game describes its mobs in
those terms already, in Bedrock Edition's geometry files, and this part of the reading turns them into **box
models**: the plain JSON a figure is built from, exactly the `_stykBox` fields of docs/BLOCKS.md with a list of
parts. It also carries the two player shapes as the app's own data and reads a player's skin, which work with no
game art connected. Everything here is pure functions on parsed JSON and decoded pictures, run in the extraction
worker; nothing reads a file, decodes a picture or touches the network.

| Module | What it does |
| --- | --- |
| `src/game-art/shapes.mjs` | geometry files to box models: `collectGeometries`, `resolveGeometry`, `geometryToBoxModel`, `convertGeometry` |
| `src/game-art/shapes-space.mjs` | the box model's space: rotations (`composeRotation`, `decomposeRotation`), the box layout (`boxFaceRects`) |
| `src/game-art/shapes-rig.mjs` | the rig pass: the game's skeleton made a posing rig (`rigParts`), each part's place at rest (`restPlacement`, `restCorners`) |
| `src/game-art/shapes-molang.mjs` | the part of the game's expression language its entity files use (`evaluate`, `namesIn`) |
| `src/game-art/shapes-catalogue.mjs` | mobs: names, choices, looks, tints, standing pose, one picture per look, what a mob's looks are made from (`readMobShapes`, `mobLook`, `composeLook`, `mobLookData`, `mobFromLookData`) |
| `src/game-art/shapes-poses.mjs` | shapes the game assembles in its code, put together by hand (`assembledShape`: the ender dragon), and bones it moves in its code (`movedShape`) |
| `src/game-art/mob-blocks.mjs` | blocks the game draws on a mob in its code, added from a connected pack (`mobBlocks`, `addMobBlocks`) |
| `src/game-art/mobs.mjs` | mobs of a shapes archive read in a job (`readMobArchive`), a look made from the store (`makeLook`), the selection a figure records (`normalLook`) |
| `src/game-art/player-shapes.mjs` | the classic and slim player shapes (`playerShape`) |
| `src/game-art/skins.mjs` | a skin picture checked, brought to the current layout and read for its arms (`readSkin`) |

### Where the shapes come from

A Bedrock resource pack: the vanilla one is Mojang's `bedrock-samples` release (the same download the feature
makes after the person's consent), or a pack the person chooses. The reading uses five folders of it:
`models/` (geometry; `models/mobs.json` holds the oldest shapes), `entity/` (client entity files: a mob's
pictures, shapes, animations and render controllers), `render_controllers/`, `animations/` and
`animation_controllers/`. The files may hold comments and trailing commas; the caller parses them leniently
(`parseLooseJSON` in `catalog.mjs`) and hands the objects over. Layered pictures are composed with the
catalogue's picture helpers (`over`, `scaleNearest` in `pictures.mjs`), TGA pictures decoded by its `tga.mjs`.

### Geometry to box model

- **Formats.** Every format the sample pack uses: 1.8 and 1.10 (`"geometry.name": {...}`, `texturewidth`,
  inheritance written `"geometry.child:geometry.parent"`) and 1.12 to 1.26 (`minecraft:geometry` with
  `description`). An identifier given twice keeps the newer format. A geometry that names no texture size is read
  as 64 × 64 unless the caller gives the picture's size, and says so (`textureSizeAssumed`).
- **Inheritance.** A child starts as a copy of its parent (followed up to 16 levels; a missing parent or a loop is
  refused). A bone the child names that the parent has is merged: the child's fields win and its cubes are added,
  an exact copy of an inherited cube once (a sheep's fleece is added to its sheared body). A bone marked `reset`
  replaces the parent's (an enderman's long arms).
- **Space.** The game's front is −Z and its space is the mirror image of ours, so a point keeps X and Y and
  negates Z, and a rotation `[rx, ry, rz]` becomes `[rx, −ry, −rz]` in the model's `Rz · Ry · Rx` convention.
  The pictures confirmed this for every mob (the trial below): fronts face the viewer at facing 0, a figure at
  facing 90 looks to the viewer's right, spider legs bend down and back.
- **Bones** become parts, parents before children, with their pivot and rotation (the part's `rest`). Bone names
  do not depend on case, as in the game (an item bone may name `leftArm` for a bone called `leftarm`). A bone's
  `mirror` and `inflate` apply to its cubes that do not set their own. `neverRender` bones draw nothing; a bone
  that draws nothing, holds nothing and carries nothing is left out, its children handed to the nearest kept
  ancestor. `bind_pose_rotation` turns the bone's own cubes about its pivot and not its children, which is what
  makes the old quadruped shapes stand (their legs are placed for an unturned body).
- **Cubes.** `origin` and `size` move into the model's space; a cube's `rotation` and `pivot` (default its
  centre) carry over. Two rotations about different points fold into one about a moved pivot. Box `uv` stays a
  box layout with its `mirror`; a cube without `uv` is laid out from [0, 0], as the game does. Per-face `uv` maps the game's names onto the model's: `north` front, `south`
  back, `east` the character's right (the game's box layout puts it first), `west` left, `up` top, and `down`
  bottom turned the right way up (the game stores it upside down relative to the box layout); a missing
  `uv_size` is the face's own size; the game mirrors only box layouts.
- **Second layers.** A cube a little inflated (up to half a texel more) over a cube of the same box on the same
  bone becomes `layer: 1` at the size of the cube under it; so does a child bone that holds nothing but such
  overlays (a humanoid's hat, jacket, sleeves). Each such layer is written right after the cube it lies on, since
  the engine lays a second layer on the closest first-layer cube before it. Any other inflation is applied to the
  box's size, and its box layout, laid out from its own size, is written out face by face when the inflation
  changed its whole texels.
- **Pictures inside the texture.** The engine leaves out a figure whose face pictures leave the texture, so every
  picture that covers a texel is brought inside: one wholly beyond an edge moves back by whole texture sizes, as the
  game's repeating sampler reads it (a flat sprite's back face); one across an edge is left out
  (`faceOutsideTexture`), with the cube written face by face. A face that covers no texel (a plane's edge) is kept
  as it is.
- **Nodes.** Bones that hold items (`rightItem`, `leftItem`, `held_item`, …) become nodes named `Right hand`,
  `Left hand`, `Held item`, with ids `rightHand`, `leftHand`, `heldItem`. A right or left hand gets the rest a hand holds
  a tool with (`HAND_REST`, after its bone's own; docs/engine/boxes.md, Items), so an item joined there with no facing lies
  in the plane the arm swings in, blade forward and up; a held item (in a mouth, in crossed arms) keeps its bone's rest.
  Locators that are places to join a
  figure (hands, seats) become nodes; the game's other locators (leash points, particle emitters, camera roots)
  are left out.
- **Hidden parts.** A look may hide bones (a saddle, a chest); their cubes and their children's are left out.
- **The rig.** The game's skeleton serves its code, not a person posing: parts without boxes that turn the whole
  figure about a point on the ground, bodies that turn about the neck, heads and legs beside the body, a handle on a
  beak. After everything above, the rig pass (`rigParts` in `src/game-art/shapes-rig.mjs`) makes every shape a posing
  rig by the rules of [BLOCKS.md](BLOCKS.md), "A model made for posing". It works from each part's placement at rest,
  not from the stored fields: a part's rest is affine, a rotation `A` (its rest about its pivot, then each ancestor's
  about theirs) and a translation `b`. With a new parent placed at `(A_p, b_p)` and a new pivot `Q` (a point of the
  rest pose), the part keeps `A`: its rest is `A_p⁻¹ · A`, its stored pivot `A_p⁻¹ · (Q − b_p)`, and its boxes and
  end move by the one translation that keeps every point where it was. A box moved into another frame (decoration into
  its host, a carrying part into the figure's frame) is turned about its own pivot and that pivot moved, which a cube's
  `rotation` and `pivot` hold. Then the whole model moves so the trunk's pivot is exactly `(0, 0, 0)`.
  The words it reads in bone names, split at case and digits (a trailing "part" dropped): **decoration** nose, snout,
  muzzle, beak, comb, wattle, crest, horn, eye, brim, hat, mane, hump, bristle, feather, whisker, spike, mushroom,
  ribcage, layer, jacket, pants, sleeve, unless the name also says jaw or lower (a lower beak opens); **legs** a word
  ending in leg, foot, feet, thigh, shin or paw; **the trunk** body, torso, trunk or belly (a part called just that
  before an "upper body"; never a sliver beside a part four times its weight, as a blaze's rods beside its head), else
  the heaviest part that hangs from nothing and is not a head, else the heaviest; **the head** head. Boxes within half
  a texel touch; a long trunk is a quarter longer front to back than tall, a long figure without a head half as long
  again. A part may hold 64 boxes, so a decoration that would make more stays a part. Each decoration merged is a
  warning, `merged` `{bone, into}`.
- **Joined segments.** A segment whose box hangs from its pivot, with its one child hanging a segment's length away
  from that pivot, outside its box, in the plane it turns in (a cat's and an ocelot's tail: the game lays the first
  segment in its code), has its boxes turned about X at its pivot until its far end meets the child (`joined`). In
  release v1.26.60.5 this touches exactly the cat's and the ocelot's first tail segment.
- **Standing bodies.** Some newer four-legged shapes (the trial found four) keep their body box on end, with the
  head in front of it, and the game lays it down in its own code, which no file records. A part whose unturned
  boxes are together tallest along Y, with a child's box beyond its front (beside its lower three quarters) and
  either another beyond its back or two hanging wholly below it, has its boxes turned a quarter turn about X at
  its pivot, as the game's old quadruped bodies are (`laidDown`).
- **Ends.** A part's `end`, where a person grabs it, is the rig's (rule 5): the middle of the far face of its main
  box (the largest) along its long direction from its pivot, all six faces when its sides tie, as a head's do, or
  when the pivot is half way along it; higher, then nearer the front, then the character's right wins a tie. The
  trunk's is rule 2's. A node's end is its pivot.
- **Names and ids.** Ids are the bone names made safe and unique. Names split and capitalise them ("rightArm" is
  "Right arm"); numbered legs are named by where they stand when that is clear ("Front left leg", or "Right leg
  1…4" from the front), other numbered bones are numbered from 1.
- **Placement.** The trunk's pivot is the origin (the rig, above): the hips of an upright figure, the middle of a long
  animal's body; the ground is wherever the lowest point at rest is. A long animal's model says `facing: 90`, the view
  a figure made from it starts in (`placeFigure` in `src/blocks/characters.mjs` hands it to `insertBoxFigure`).
- **Output.** Numbers rounded to six decimals, no −0; every object built in a fixed key order, per-face uv in the
  order front, back, right, left, top, bottom, locators by name: the same input gives the same bytes whatever the
  order of keys in the files.
- **Limits** (`SHAPE_LIMITS`), within the engine's (docs/engine/boxes.md): 256 bones and 256 parts with the
  nodes, 64 cubes in a part, 1,024 in a shape, a texture of at most 1,024 texels a side, coordinates within
  ±4,096, 16 levels of inheritance. Beyond them, or with nothing left to draw, conversion throws a `ShapeError`
  with a code (`missingGeometry`, `missingParent`, `inheritanceLoop`, `tooManyBones`, `tooManyParts`,
  `tooManyCubes`, `textureSize`, `coordinate`, `nothingToDraw`); it never returns half a model. Every model the
  sample pack gives (749: each option of each mob, each geometry, both player shapes) meets every rule the engine
  applies when it reads a box figure.
- **Warnings** come with every model, one object per finding: `textureMeshes` and `polyMesh` (what the model
  cannot hold, left out per bone: only the bow, crossbow and spear items use them), `badCube`, `cubeWithoutUV`,
  `faceOutsideTexture`, `unnamedBone`, `duplicateBone`, `missingParent`, `parentLoop`, `textureSizeAssumed`,
  `merged`, `laidDown`, `joined`; and from a look, `assembled`, `moved` and `scrollingLeftOut`.

### Mobs and their looks

`readMobShapes({entities, renderControllers, animations, animationControllers, geometries})` lists the mobs of a
pack. A mob is listed once under `mob/<id>` (the id without its namespace and without a `_v2`), from the entity file
with the newest `min_engine_version`; an id ending in `_v2` replaces the id without it, and takes its key. Its `name` is made from the id as the catalogue
names blocks and items ("Zombie Villager"); its `kind` is `mob` when the game gives it a spawn egg and `other` for the rest (projectiles,
vehicles, the armour stand). The entity file names the mob's pictures and shapes; its **render controllers** say
which it draws, through the game's expressions:

- **Choices** are the queries and variables those expressions read, with the values that change what is drawn:
  toggles (`query.is_baby`, `query.is_sheared`, `query.is_saddled`, `query.is_chested`, `query.is_tamed`, …)
  and lists (an array index: a horse's coat and markings, a villager's biome and profession, a llama's carpet,
  the warm and cold variants). Each list option is named after the picture it picks ("Farmer", "Warm"). A value
  that draws the same as the default, or nothing (a spectator, a mob drawn in a menu), is not offered. A choice
  is `{id, name, kind: 'toggle' | 'list', default, options: [{value, name?}]}`: `default` is the value a look
  has when nothing is chosen (a query's resting answer, or what the entity's scripts make a variable). The colours
  the game multiplies in follow as choices of kind `colour` ([Characters](#characters), Tints).
- **A look** (`resolveLook`, `mobLook(mob, context, selection)`) evaluates the controllers with the selection,
  every other query at rest (0, except full health, alive, on the ground, and the angle the game gives a tail:
  `query.tail_angle` is π/5 at rest, 0.55π tamed, 1.54 angry, which stands a wolf's tail down and back), the
  entity's own scripts first. A controller that scrolls its picture across its shape every frame (`uv_anim`: a
  breeze's wind, a charged creeper's and the wither's glow) is left out (`scrollingLeftOut`): drawn still it reads as
  something else. An array
  index the scripts work out from the entity's properties (a climate, which only the game's server knows) starts
  at its array's first picture. The mob is the first controller that draws a whole shape, its own
  (`Geometry.default` or the baby's) before another. Controllers over the same shape add their pictures on top,
  bottom first: a villager's biome, profession and level, a horse's markings and armour, a saddle. A controller
  that hides every part adds nothing (a level badge on a baby). Its part rules hide bones (the last rule whose
  pattern, `*` a wildcard, matches a bone wins).
- **Overlay shapes.** A controller that draws another shape (a skeleton's clothes, a drowned's outer layer, a
  slime's outer body, a breeze's wind) is merged onto the main shape's bones of the same name, so its slightly
  larger copies become second layers. When it wears its own picture, that picture gets a region below the main
  one, and the overlay's texture coordinates move down with it. `mobLook` returns `pictures:
  [{layers, at: {u, v}, size: {w, h}}]`; `composeLook(look, decoded)` composes each region's layers and stacks
  the regions into **one picture** at the finest density any of them has, so a character is one texture.
- **Composing.** `composeLayers` draws each layer over the ones before it with straight alpha, every layer
  brought to the size of the largest by nearest texel. Some of the game's pictures keep a tint mask in their
  alpha instead of transparency (a sheep's wool 255 to be dyed, its skin 1 to 16; a tamed cat or wolf; dyed
  leather armour): a picture with a twentieth or more of its visible pixels at alpha 16 or less and almost none
  between 17 and 254 is drawn opaque wherever it is not clear. Each layer is first given the tint its look chooses
  (`mobLook` puts `tints` beside a region's layers: wholly, or only where the mask marks the dyed part).
- **Standing pose.** The animations the mob always plays (its `animate` scripts, and the state its animation
  controllers settle in from their first, following each transition the resting state allows) are evaluated at
  their start; their **rotations** are added to the bones' (`this` is the geometry's value, so `"45 - this"`
  sets 45). That stands a spider's legs, crosses a villager's arms, raises a zombie's, levels a wolf's body.
  Their `position` and `scale` are left out: drawn, the offsets the files give put a parrot's feet below its
  body and a wolf's head beside it, while every shape reads right without them.

The Molang reader understands numbers, strings, `query.*`/`q.*`, `variable.*`/`v.*`, `temp.*`, `context.*`,
`math.*` (degrees for the trigonometry), `this`, `Texture.*`, `Geometry.*`, `Material.*`, `Array.*[…]` (an index
wraps), `! - * / + - < <= > >= == != && || ?? ?:`, assignments, blocks and `return`. A query or function it is
not given is 0. Sources longer than 4,096 characters or nested deeper than 64 are refused; parsed forms are kept
in a cache of 512.

### Poses written by hand

The ender dragon's geometry file holds its parts, not the creature: one neck box that the game draws five times for
the neck and twelve for the tail, a head and limbs stored as if each stood at the origin, and one wing that the game
mirrors for the other side; each frame the game places them in code. `assembledShape` (`shapes-poses.mjs`) puts it
together with the app's own numbers, using the geometry's own boxes and texture coordinates: neck segments `neck1`
to `neck5` from the body's front, a little below its middle, rising at 26°, 20°, 12°, 4° and 0° to a level head (and
its jaw) where a sixth would be; tail segments `tail1` to `tail12` from the body's back, drooping 8° and lifting to
8° at the tip; the stored wing swept back 10° and raised 6°, its tip hung from its far end and drooping 14°, and the
second wing the stored one mirrored about its own pivot; each leg's tip and foot hung from it at their stored offsets,
the legs tucked back as in flight (front 70°, −30°, 40°; rear 55°, 30°, 40°). It is a flying rest pose, so the whole
dragon reads as one creature at every turn; its standing animations do not apply. A geometry of that name that lacks
any of these parts is drawn as its file has it.

**Bones the game moves in its code** (`movedShape`, `MOVES` in `shapes-poses.mjs`; the look's warning `moved`). The
animation files place a few bones by position, in two conventions no one rule reads (a wolf's measured down from the
top of its space, a guardian's as the place itself), and the reader leaves positions out. Where that leaves a part
apart, the app's own numbers move it, with what hangs from it; its rotations stay the animations'. The wolf's mane
(`upperBody`) goes five texels forward, where it meets the body (the trial and the engine drew a gap beside it from
the side). The guardian's (and elder guardian's) twelve spikes, which the file stacks in one place above the body, go
to the middles of the body's twelve edges, where its setup turns them outward, and its eye to the front of the body.
Every mob of release v1.26.60.5 was drawn through `styk boxsheet` from the side and turned, and parts that should touch
compared: these two were the only ones apart. Reader version 2 (`MOBS_READER`) has them; version 3 adds the rig.

### Blocks on a mob

Two mobs wear blocks the game draws in its code, which no file of the mob describes. Their pictures are the blocks'
own, which the shapes download does not carry, so the service adds them when it makes the character (`character`), from
the first pack in the order that has them (`mobBlocks`, `addMobBlocks` in `src/game-art/mob-blocks.mjs`); without one the
mob is drawn as its files have it. The block pictures go in a row of 16-texel cells below the mob's own picture, at its
density, so the character is still one picture, and `source.blocks` lists the entries used (`[{pack, key, sha256}]`).
The same look wearing another pack's blocks is another character in the cache.

- **The snow golem's pumpkin**: `block/carved_pumpkin` (its picture the carved face, as a Java game gives it), its sides
  `block/pumpkin` and its top the carved pumpkin's top, each falling back to the one before where a pack lacks it. A box
  five eighths of a block a side, centred five texels above the bottom of the head, as the game draws it. It is a cube of the
  head part, not a part of its own: it encloses the head, and faces within a part are drawn by their own depths, so the
  head inside never draws over it. A Bedrock pack gives the carved pumpkin its plain side picture (the reader's choice for
  a block's side), so with one alone the pumpkin has no face.
- **The mooshroom's mushrooms**: `block/red_mushroom`, or `block/brown_mushroom` for the brown variant; a baby wears none.
  The game draws a mushroom as two flat pictures crossed at right angles, and that is what is made: two boxes without
  depth (the picture in front, its mirror behind), crossed, in a part of their own, two on the back hanging from the body
  and one on the head, where the game puts them and turned as it turns them. Seen edge-on a plane is a line, as in the
  game. Being parts, a person can move or hide them like any other.

### Player shapes and skins

`playerShape('classic' | 'slim')` is the player as a box model written here from the skin layout, a posing rig as every
shape is: Body (turning about the hips, the model's origin; the feet stand 12 texels below it), Head and the two arms as its children, a hand node at the centre of each arm's lower face (with the
hand's rest, `HAND_REST`, so a sword joined there lies as it is held), the
two legs from the hips, and a second layer over every box (`layer: 1`). Slim arms are three texels wide and half a
texel lower, as in the game.

`readSkin(picture)` takes a decoded picture and returns `{picture, arms, legacy, scale}`. It accepts 64 × 64,
the old 64 × 32 layout, and whole multiples of either up to 1,024 wide. An old skin is brought to the current
layout as the game does it: the right leg and arm copied to the left mirrored, an old hat area with nothing clear
in it cleared. The first layer is made opaque, as the game draws it; the second keeps its alpha. Arms are slim
when the columns a slim arm leaves unused (behind each arm) are clear in both arms (nine in ten of their pixels);
an old skin is classic. A picture that is not a skin is refused with a message key: `errors.skins.notAPicture`,
`errors.skins.notASkinSize` (`{width, height}`), `errors.skins.skinTooLarge` (`{width, max}`),
`errors.skins.emptySkin`.

### The trial

Before the engine draws box figures, every shape of the game was drawn through these modules by a flat projector
written for the trial (orthographic, nearest texel, back faces left out, parts ordered by the depth of their
centres, no shading, second layers at the size of the face under them) at sixteen turns, four tilts at each of
four facings, and a rig view of pivots and ends. The tools and their output stay outside the repository with
the downloaded samples (nothing of the game is committed); `report.md` there holds the per-mob verdicts. Against
`bedrock-samples` 1.26.60.5:

- 243 geometries in 194 files: 232 convert; the other 11 hold only what the model cannot (`texture_meshes`: the
  bow, crossbow and spear items held in a hand).
- 180 entity files list 122 entities: 90 mobs and 32 others. All 90 mobs' default looks and all 137 variants
  drawn (babies, coats, professions, saddles, chests, sheared) convert; 3 of the others have no shape of their own.
- Judged from the pictures: 82 of the 90 mobs read right at every turn and tilt, 6 have a small flaw and 2 are
  wrong (below); of all 227 looks, 202 are right, 20 have a small flaw and 5 are wrong. The player shapes are right
  with a classic, a slim and an old 64 × 32 skin.
- What the engine must draw, from the same 90 mobs: boxes turned by any angle (49 boxes in 22 mobs, 18 of them off
  the 22.5° steps), parts turned at rest (281 in 62 mobs), per-face pictures larger or smaller than their face,
  mirrored box layouts, second layers, fractional positions and sizes, and textures that are neither square nor a
  power of two (64 × 32 to 128 × 448). Ordering parts by the depth of their centres gave no visible fault.

**The rigs** (reader version 3, 15 November), with the same tools and a bones sheet of every mob from the front and the
side (origin, pivots, ends, each bone and the line to its parent's pivot), in the review folder:

- The rest pose did not move. Of 285 looks, the 281 that convert before and after (the other four, projectiles and an
  orb, have no shape either way) were drawn from eight views by the reader before the rig and after it: every face of
  every look has the same texture rectangle and the same corners to a thousandth of a texel, after the one shift of the
  origin. 210 looks are the same pixel for pixel; in the other 71 only the order of overlapping faces differs, because
  decoration is now boxes of its host and the tree is new (a part's faces are drawn by their own depths, the parts by
  the mean of their boxes' centres). Against a drawing tested for depth, 35 of those came nearer and 36 went farther.
  The old placement on the ground moved the box under a second layer twice, lifting the stray's, drowned's and bogged's
  bodies a quarter texel off their legs; the rig builds new points and does not.
- Every rule holds on 513 of the 515 models the sample pack gives (each look, each geometry, both player shapes): one
  trunk at the origin that is also the root part carrying the others, no other part at the origin, no part without
  boxes but nodes, every joint and end on its part's boxes, every end at least a texel from its pivot. The blaze breaks
  one: its file stacks its twelve rods in one place (the game spins them around the head in its code), so their ends
  meet.
- Judged one by one against the rules and what a person would grab: 76 of the 90 mobs are right; 14 have a flaw, none
  is wrong. The flaws: the five horses' heads turn about the throat, where the game turns them, so the handle is at the
  back of the head; the goat's front legs and the ravager's legs turn about an outer edge, as the game turns them; the
  parrot keeps a second head box as a part; the turtle's egg belly is a part; the shulker's lid is grabbed at its front;
  the nautilus' lower mouth at its side; and the blaze's rods and the snow golem's arms are stacked by their files.

### What is not right yet

Fixed since the trial (pictures in the review folder beside the trial): the ender dragon is assembled by hand (above);
the wolf's mane meets its body and the guardian's spikes stand on its edges (above); mob names read as a person says them;
the snow golem wears its pumpkin and the mooshroom its mushrooms where a connected pack has their pictures (above);
the cat's and ocelot's tails are joined; the wolf's tail takes the game's resting angle; the tropical fish, dyed wool,
collars and leather armour take their colours; the breeze's wind and the charged creeper's and the wither's glow are
left out instead of drawn as still streaks.

- **Glowing pictures** are drawn as plain pictures (a spider's eyes, an enderman's).
- Shapes made of a single textured quad (`texture_meshes`) are left out; the mobs do not use them.

### Not built yet

Nothing here: the Library's Blocks source, building a figure from a character (`insertBoxFigure`) and the skin dialog are
built (docs/BLOCKS.md, "Box figures"). Where the box models and pictures are stored is [Characters](#characters).
