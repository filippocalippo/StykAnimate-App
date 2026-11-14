import {TAG, nbt, writeNbt} from './nbt-writer.mjs';
import {encodeRGBAPNG, decodeDrawingPNGBytes} from '../../src/drawing-png.mjs';
import {readBuildJob} from '../../src/blocks/builds-job.mjs';

/** Builds the tests make themselves (docs/BUILDS.md), in every format the app reads, and a stand-in for the game-art
 * service with pictures the tests draw. Every block name is made up for the tests (in the game's namespace, so the
 * mapping to catalogue keys is the one a real build takes); nothing comes from the game. */

/** A build as the tests describe it: a size and a function from a cell to a block state (`'minecraft:x[a=b]'`) or
 * null. Answers the palette (index 0 air) and the cells in the order x, then z, then y. */
export function grid(size, at) {
  const palette = ['minecraft:air'], index = new Map([['minecraft:air', 0]]), cells = [];
  for (let y = 0; y < size.y; y++) for (let z = 0; z < size.z; z++) for (let x = 0; x < size.x; x++) {
    const state = at(x, y, z) ?? 'minecraft:air';
    if (!index.has(state)) { index.set(state, palette.length); palette.push(state); }
    cells.push(index.get(state));
  }
  return {size, palette, cells};
}

const varints = values => {
  const out = [];
  for (let v of values) { while (v >= 0x80) { out.push((v & 0x7f) | 0x80); v >>>= 7; } out.push(v); }
  return out;
};
const splitState = text => {
  const open = text.indexOf('[');
  const Name = open < 0 ? text : text.slice(0, open);
  const Properties = open < 0 ? null : Object.fromEntries(text.slice(open + 1, -1).split(',').map(pair => pair.split('=')));
  return {Name, Properties};
};
const stateCompound = text => {
  const {Name, Properties} = splitState(text);
  return nbt.compound({Name: nbt.string(Name), ...(Properties ? {Properties: nbt.compound(Object.fromEntries(Object.entries(Properties).map(([k, v]) => [k, nbt.string(v)])))} : {})});
};

/** A Sponge schematic, version 1, 2 or 3. `pad` puts an unused id into the palette, as some tools leave gaps. */
export function sponge({size, palette, cells}, {version = 2, wrap = 'gzip', pad = false} = {}) {
  const ids = palette.map((_, i) => (pad && i ? i + 1 : i));
  const paletteTag = nbt.compound(Object.fromEntries(palette.map((state, i) => [state, nbt.int(ids[i])])));
  // Ids below 128 are one byte each: a large build's data is written straight from its cells.
  const data = nbt.byteArray(Math.max(...ids) < 128 ? Uint8Array.from(cells, c => ids[c]) : varints(Array.from(cells, c => ids[c])));
  const dims = {Width: nbt.short(size.x), Height: nbt.short(size.y), Length: nbt.short(size.z)};
  if (version === 3) {
    return writeNbt({Schematic: nbt.compound({Version: nbt.int(3), DataVersion: nbt.int(3700), ...dims, Offset: nbt.intArray([0, 0, 0]),
      Blocks: nbt.compound({Palette: paletteTag, Data: data, BlockEntities: nbt.list(TAG.compound, [])})})}, {wrap});
  }
  return writeNbt({Version: nbt.int(version), DataVersion: nbt.int(2975), ...dims, PaletteMax: nbt.int(palette.length), Palette: paletteTag, BlockData: data}, {name: 'Schematic', wrap});
}

/** A structure file. Air is listed like any block unless `skipAir`; `palettes` writes several palettes, the first
 * the one to read. */
export function structure({size, palette, cells}, {wrap = 'gzip', skipAir = false, palettes = 0} = {}) {
  const blocks = [];
  let i = 0;
  for (let y = 0; y < size.y; y++) for (let z = 0; z < size.z; z++) for (let x = 0; x < size.x; x++, i++) {
    if (skipAir && cells[i] === 0) continue;
    blocks.push(nbt.compound({pos: nbt.list(TAG.int, [x, y, z]), state: nbt.int(cells[i])}));
  }
  const list = nbt.list(TAG.compound, palette.map(stateCompound));
  const other = nbt.list(TAG.compound, palette.map(() => stateCompound('minecraft:test_other')));
  return writeNbt({DataVersion: nbt.int(3465), size: nbt.list(TAG.int, [size.x, size.y, size.z]),
    ...(palettes ? {palettes: nbt.list(TAG.list, [list, ...Array.from({length: palettes - 1}, () => other)])} : {palette: list}),
    blocks: nbt.list(TAG.compound, blocks), entities: nbt.list(TAG.compound, [])}, {wrap});
}

/** Block states packed as Litematica packs them: `bits` a cell, values crossing from one long into the next. */
export function packStates(values, paletteSize) {
  const bits = Math.max(2, Math.ceil(Math.log2(paletteSize)));
  const longs = Math.ceil(values.length * bits / 64), words = new Uint32Array(longs * 2);
  values.forEach((value, i) => {
    const bit = i * bits, word = Math.floor(bit / 32), shift = bit % 32;
    words[word] |= value << shift;
    if (shift + bits > 32) words[word + 1] |= value >>> (32 - shift);
  });
  return {words};
}

/** A Litematica file of `regions` (`{name, position, size, build}`, `size` with a sign per axis as the mod writes one
 * drawn the other way; `build` from `grid` over the absolute size). */
export function litematic(regions, {version = 6, wrap = 'gzip'} = {}) {
  const vec = ({x, y, z}) => nbt.compound({x: nbt.int(x), y: nbt.int(y), z: nbt.int(z)});
  const tags = {};
  for (const {name, position, size, build} of regions) {
    tags[name] = nbt.compound({Position: vec(position), Size: vec(size),
      BlockStatePalette: nbt.list(TAG.compound, build.palette.map(stateCompound)),
      BlockStates: nbt.longArray(packStates(build.cells, build.palette.length)),
      TileEntities: nbt.list(TAG.compound, []), Entities: nbt.list(TAG.compound, [])});
  }
  return writeNbt({Version: nbt.int(version), MinecraftDataVersion: nbt.int(3700),
    Metadata: nbt.compound({Name: nbt.string('test'), Author: nbt.string('test'), TimeCreated: nbt.long(1700000000000n), RegionCount: nbt.int(regions.length)}),
    Regions: nbt.compound(tags)}, {wrap});
}

/** The old schematic format, numeric ids: refused. */
export const oldSchematic = () => writeNbt({Width: nbt.short(2), Height: nbt.short(1), Length: nbt.short(1), Materials: nbt.string('Alpha'),
  Blocks: nbt.byteArray([1, 1]), Data: nbt.byteArray([0, 0])}, {name: 'Schematic'});

// Scenes.

/** A house, 9 wide (x), 6 high and 7 deep (z): a rock floor, board walls with a window (a see-through pane) and a
 * door opening in the front (south) wall, a roof of lower-half rock slabs, and a lamp hanging inside. */
export const house = () => grid({x: 9, y: 6, z: 7}, (x, y, z) => {
  if (y === 0) return 'minecraft:pale_rock';
  if (y === 5) return null;
  if (y === 4) return 'minecraft:pale_rock_slab[type=bottom,waterlogged=false]';
  const edge = x === 0 || x === 8 || z === 0 || z === 6;
  if (!edge) return x === 4 && z === 3 && y === 3 ? 'minecraft:glow_lamp' : null;
  if (z === 6 && x === 4 && y === 2) return 'minecraft:clear_pane';
  if (z === 6 && x === 2 && (y === 1 || y === 2)) return null;
  return 'minecraft:test_boards';
});

/** A cave: rock 12 wide, 8 high and 5 deep with a tunnel through it from side to side (rows 2 to 4, depths 1 to 3). */
export const cave = () => grid({x: 12, y: 8, z: 5}, (x, y, z) => (y >= 2 && y <= 4 && z >= 1 && z <= 3 ? null : 'minecraft:pale_rock'));

/** One row of logs lying each way, slabs and stairs, at z 1 (the south, nearest from the front); a row of rock behind
 * them at z 0. */
export const logsAndSlabs = () => grid({x: 8, y: 1, z: 2}, (x, y, z) => z === 0 ? 'minecraft:pale_rock' : [
  'minecraft:test_log[axis=y]', 'minecraft:test_log[axis=x]', 'minecraft:test_log[axis=z]',
  'minecraft:pale_rock_slab[type=bottom]', 'minecraft:pale_rock_slab[type=top]', 'minecraft:pale_rock_slab[type=double]',
  'minecraft:pale_rock_stairs[facing=east,half=bottom,shape=straight]', 'minecraft:pale_rock_stairs[facing=west,half=top,shape=straight]',
][x]);

/** A large landscape for measuring (`size` 256 × 128 × 256 by default, 8,388,608 cells): rolling ground of rock,
 * earth and turf over a height field, tunnels through the rock, flecks of ore and a few trees, with logs lying
 * each way. Cells are a `Uint8Array` (the palette has fewer than 128 states). */
export function terrain(size = {x: 256, y: 128, z: 256}) {
  const palette = ['minecraft:air', 'minecraft:pale_rock', 'minecraft:test_earth', 'minecraft:meadow_turf', 'minecraft:test_ore',
    'minecraft:test_log[axis=y]', 'minecraft:test_log[axis=x]', 'minecraft:test_log[axis=z]', 'minecraft:test_leaves', 'minecraft:clear_pane'];
  const cells = new Uint8Array(size.x * size.y * size.z);
  const hash = (x, y, z) => { let h = Math.imul(x, 374761393) ^ Math.imul(y, 668265263) ^ Math.imul(z, 2147483647); h = Math.imul(h ^ (h >>> 13), 1274126177); return (h ^ (h >>> 16)) >>> 0; };
  for (let z = 0; z < size.z; z++) {
    for (let x = 0; x < size.x; x++) {
      const ground = Math.floor(size.y * 0.5 + 14 * Math.sin(x / 23) * Math.cos(z / 31) + 6 * Math.sin((x + z) / 11));
      const tree = hash(x, 0, z) % 211 === 0 && x > 2 && z > 2 && x < size.x - 3 && z < size.z - 3;
      for (let y = 0; y < size.y; y++) {
        let state = 0;
        if (y < ground - 4) state = hash(x, y, z) % 97 === 0 ? 4 : 1;
        else if (y < ground) state = 2;
        else if (y === ground) state = 3;
        else if (tree && y <= ground + 5) state = 5;
        if (state && y < ground - 6 && Math.sin(x / 9 + y / 7) * Math.cos(z / 8 - y / 13) > 0.55) state = 0;
        if (state === 1 && hash(x, y, z) % 401 === 0) state = 6 + (hash(z, y, x) % 2);
        cells[(y * size.z + z) * size.x + x] = state;
      }
      if (tree) for (let y = ground + 4; y <= Math.min(size.y - 1, ground + 7); y++) for (let dz = -2; dz <= 2; dz++) for (let dx = -2; dx <= 2; dx++) {
        const at = (y * size.z + z + dz) * size.x + x + dx;
        if (!cells[at]) cells[at] = 8;
      }
    }
  }
  return {size, palette, cells};
}

// Pictures and the game-art stand-in.

export const COLORS = Object.freeze({
  rock: [120, 124, 130, 255], boards: [160, 110, 60, 255], pane: [200, 230, 255, 96], lamp: [[250, 220, 120, 255], [250, 180, 60, 255]],
  logLeft: [90, 60, 30, 255], logRight: [130, 90, 40, 255], logEnd: [200, 170, 110, 255], slab: [140, 140, 150, 255], grass: [180, 180, 180, 255],
});
const picture = (width, height, color) => encodeRGBAPNG(Uint8ClampedArray.from({length: width * height * 4}, (_, i) => color(Math.floor(i / 4) % width, Math.floor(Math.floor(i / 4) / width))[i % 4]), width, height);
const hex = ([r, g, b]) => '#' + [r, g, b].map(v => v.toString(16).padStart(2, '0')).join('');

/** A catalogue of the made-up blocks (some opaque, a see-through pane, an animated lamp in two frames side by side, a
 * log with a top, a tinted grey block) and their pictures, keyed as the service keys them. The test blocks
 * `test_boards` and `glow_lamp` are in it; `no_picture_block` is not. */
export function testGameArtParts({missing = []} = {}) {
  const solid = color => picture(16, 16, () => color);
  const pictures = new Map([
    ['rock', solid(COLORS.rock)], ['boards', solid(COLORS.boards)], ['pane', solid(COLORS.pane)],
    ['lamp', picture(32, 16, x => COLORS.lamp[x < 16 ? 0 : 1])],
    ['log', picture(16, 16, x => (x < 8 ? COLORS.logLeft : COLORS.logRight))], ['logEnd', solid(COLORS.logEnd)],
    ['slab', solid(COLORS.slab)], ['grass', solid(COLORS.grass)],
  ]);
  const entry = (id, sha, extra = {}) => ({key: `block/${id}`, kind: 'block', id, name: id.replace(/_/g, ' '), category: 'Building', picture: sha, width: 16, height: 16,
    transparency: 'opaque', mean: extra.mean ?? hex(COLORS[sha] ?? [128, 128, 128]), pack: 'test-pack', ...extra});
  const entries = [
    entry('pale_rock', 'rock'), entry('test_boards', 'boards'), entry('clear_pane', 'pane', {transparency: 'translucent'}),
    entry('glow_lamp', 'lamp', {frames: 2, frametime: 5, mean: hex(COLORS.lamp[0])}),
    entry('test_log', 'log', {top: {picture: 'logEnd', width: 16, height: 16, mean: hex(COLORS.logEnd)}}),
    entry('pale_rock_slab', 'slab'), entry('pale_rock_stairs', 'slab'),
    entry('meadow_turf', 'grass', {tint: {map: 'grass', color: '#55aa33'}}),
    {key: 'item/test_stick', kind: 'item', id: 'test_stick', name: 'test stick', picture: 'rock', width: 16, height: 16, mean: '#000000', pack: 'test-pack'},
  ].filter(e => !missing.includes(e.id));
  return {entries, pictures};
}

/** A stand-in for the game-art service (its `catalogue()` and `picture(entry, {top})`) over `testGameArtParts`; `reads`
 * lists the pictures asked for. A page builds the same from the parts. */
export function testGameArt(options) {
  const {entries, pictures} = testGameArtParts(options);
  const byKey = new Map(entries.map(e => [e.key, e]));
  const reads = [];
  return {
    reads,
    catalogue: async () => ({packs: [{id: 'test-pack'}], entries, get: key => byKey.get(key) ?? null}),
    picture: async (e, {top = false} = {}) => { reads.push(`${e.key}${top ? '|top' : ''}`); return pictures.get(top ? e.top.picture : e.picture); },
  };
}

/** Node has no browser decoder: the tests' pictures are 8-bit RGBA, which the app's own PNG reader takes. */
export const decode = async bytes => { const {width, height, pixels} = await decodeDrawingPNGBytes(bytes); return {width, height, data: pixels}; };

/** `readBuild`'s `runJob` for Node: the worker's job run in this thread, with the same handshake for pictures. */
export const runInProcess = (job, {signal, onProgress, pictures}) => readBuildJob(structuredClone(job, {transfer: job.source instanceof ArrayBuffer ? [job.source] : []}), {
  decode, signal, onProgress,
  pictures: async requests => new Map((await pictures(requests)).map(p => [`${p.key}${p.top ? '|top' : ''}`, p.bytes])),
});
