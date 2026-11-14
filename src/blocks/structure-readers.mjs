import {messageError} from '../localized-error.mjs';
import {LongArray, NBT_LIMITS, NbtError, readNbt} from './nbt.mjs';

/** Builds saved from the game or its tools, read into one neutral form (docs/BUILDS.md):
 *
 *   {format: 'sponge' | 'structure' | 'litematica', version, dataVersion, size: {x, y, z},
 *    palette: [{name, properties}, …], cells: Uint16Array, regions?, palettes?}
 *
 * `x` runs east, `y` up and `z` south, as in the game; cell `(x, y, z)` is `cells[(y · size.z + z) · size.x + x]`, a
 * palette index. Index 0 is always "nothing here" (`name: ''`), so a cell no file names stays empty; a file's own
 * air keeps its name and is told apart later, with the blocks. Formats: Sponge schematics (`.schem`, versions 1 to
 * 3; the older numeric-id `.schematic` is refused with its own message), structure files (`.nbt`) and Litematica
 * (`.litematic`), told apart by what they hold rather than by name. Every limit is checked before the memory it
 * guards is taken, and the work pauses between pieces so a cancellation reaches it. */

export const BUILD_LIMITS = Object.freeze({
  maxFileBytes: 64 * 1024 * 1024,
  maxNbtBytes: NBT_LIMITS.maxBytes,
  maxTags: NBT_LIMITS.maxTags,
  maxDepth: NBT_LIMITS.maxDepth,
  maxSide: 4096,
  maxCells: 32 * 1024 * 1024,
  maxPalette: 65535,
});

export class BuildError extends Error {
  constructor(code) { super(code); this.name = 'BuildError'; this.code = code; }
}
const MESSAGES = {
  'not-a-build': 'errors.builds.thisFileIsNotABuild',
  'old-schematic': 'errors.builds.thisIsAnOldSchematic',
  damaged: 'errors.builds.theFileIsDamaged',
  'file-too-large': 'errors.builds.theFileIsLargerThanAllowed',
  'too-large': 'errors.builds.theBuildUnpacksToMoreThanAllowed',
  'too-many-tags': 'errors.builds.theBuildHasMoreDataThanAllowed',
  'too-wide': 'errors.builds.aSideOfTheBuildIsLongerThanAllowed',
  'too-many-cells': 'errors.builds.theBuildHasMoreCellsThanAllowed',
  'too-many-states': 'errors.builds.theBuildHasMoreKindsOfBlockThanAllowed',
  'unknown-version': 'errors.builds.thisVersionOfTheFormatIsNotKnown',
  'outside-the-world': 'errors.builds.theSliceReachesBeyondTheWorld',
  'too-many-chunks': 'errors.builds.theSliceIsLargerThanAWorldHolds',
  failed: 'errors.builds.theBuildCouldNotBeRead',
  cancelled: 'errors.builds.readingTheBuildWasCancelled',
};
export const buildError = (code, params = {}) => messageError(new BuildError(code), MESSAGES[code] ?? MESSAGES.damaged, params);
const damaged = () => buildError('damaged');

/** The limits a job reads under: the defaults, each lowered or raised by the caller (up to four times a default). */
export function buildLimits(given = {}) {
  const limits = {};
  for (const [key, fallback] of Object.entries(BUILD_LIMITS)) {
    const value = Number(given?.[key]);
    limits[key] = Number.isFinite(value) && value > 0 ? Math.min(Math.floor(value), fallback * 4) : fallback;
  }
  limits.maxPalette = Math.min(limits.maxPalette, 65535);
  return limits;
}

/** A pause between pieces of work: yields to the worker's event loop at most every 30 ms, so a cancellation message
 * is seen, and throws `cancelled` once `signal` is aborted. */
export function pacer(signal) {
  let last = performance.now();
  return async () => {
    if (performance.now() - last >= 30) { await new Promise(resolve => setTimeout(resolve, 0)); last = performance.now(); }
    if (signal?.aborted) throw buildError('cancelled');
  };
}

/** `minecraft:oak_log[axis=x,waterlogged=false]` as `{name, properties}`; a name without a namespace is the game's. */
export function parseBlockState(text) {
  if (typeof text !== 'string' || !text || text.length > 1024) throw damaged();
  const open = text.indexOf('[');
  const properties = Object.create(null);
  let name = open < 0 ? text : text.slice(0, open);
  if (open >= 0) {
    if (!text.endsWith(']')) throw damaged();
    for (const pair of text.slice(open + 1, -1).split(',')) {
      if (!pair) continue;
      const eq = pair.indexOf('=');
      if (eq <= 0) throw damaged();
      properties[pair.slice(0, eq).trim()] = pair.slice(eq + 1).trim();
    }
  }
  name = name.trim();
  return {name: qualified(name), properties};
}
const qualified = name => {
  if (!name || name.length > 200) throw damaged();
  return name.includes(':') ? name.toLowerCase() : `minecraft:${name.toLowerCase()}`;
};
const stateKey = ({name, properties}) => {
  const keys = Object.keys(properties).sort();
  return keys.length ? `${name}[${keys.map(k => `${k}=${properties[k]}`).join(',')}]` : name;
};
/** A palette entry of a structure or Litematica file: `{Name, Properties: {key: value}}`. */
function compoundState(entry) {
  if (!entry || typeof entry !== 'object' || typeof entry.Name !== 'string') throw damaged();
  const properties = Object.create(null);
  const given = entry.Properties;
  if (given !== undefined) {
    if (!given || typeof given !== 'object' || Array.isArray(given) || ArrayBuffer.isView(given)) throw damaged();
    for (const [key, value] of Object.entries(given)) {
      if (typeof value !== 'string' || key.length > 64 || value.length > 64) throw damaged();
      properties[key] = value;
    }
  }
  return {name: qualified(entry.Name), properties};
}

/** The palette a reader fills: index 0 is nothing; states are kept once each, by name and properties. */
class Palette {
  constructor(limits) { this.limits = limits; this.states = [{name: '', properties: Object.create(null)}]; this.byKey = new Map(); }
  add(state) {
    const key = stateKey(state);
    let at = this.byKey.get(key);
    if (at === undefined) {
      if (this.states.length > this.limits.maxPalette) throw buildError('too-many-states', {value: this.limits.maxPalette});
      at = this.states.length;
      this.states.push(state);
      this.byKey.set(key, at);
    }
    return at;
  }
}

const whole = value => typeof value === 'number' && Number.isInteger(value);
/** Checks a size before anything is allocated for it: each side from 1 to `maxSide`, the volume within `maxCells`. */
function checkSize({x, y, z}, limits) {
  if (![x, y, z].every(whole) || x < 0 || y < 0 || z < 0) throw damaged();
  if (x > limits.maxSide || y > limits.maxSide || z > limits.maxSide) throw buildError('too-wide', {value: limits.maxSide});
  if (x * y * z > limits.maxCells) throw buildError('too-many-cells', {value: limits.maxCells});
}

/** Which format a root compound is: `sponge`, `old-schematic`, `structure`, `litematica` or null. */
export function formatOf(root) {
  if (!root || typeof root !== 'object' || Array.isArray(root)) return null;
  const sponge = root.Schematic && typeof root.Schematic === 'object' && !Array.isArray(root.Schematic) ? root.Schematic : root;
  if (whole(sponge.Version) && (sponge !== root || sponge.Palette || sponge.BlockData)) return 'sponge';
  if (sponge.Blocks instanceof Uint8Array || typeof root.Materials === 'string') return 'old-schematic';
  if (root.Regions && typeof root.Regions === 'object' && !Array.isArray(root.Regions)) return 'litematica';
  if (Array.isArray(root.size) && (Array.isArray(root.palette) || Array.isArray(root.palettes)) && Array.isArray(root.blocks)) return 'structure';
  return null;
}

/** Reads a build's bytes into the neutral form. `onProgress({phase, done, total})`. */
export async function readStructure(bytes, {limits: given = {}, signal, onProgress = () => {}} = {}) {
  const limits = buildLimits(given);
  if (bytes.length > limits.maxFileBytes) throw buildError('file-too-large', {value: limits.maxFileBytes});
  onProgress({phase: 'unpacking', done: 0, total: bytes.length});
  let root;
  try {
    root = (await readNbt(bytes, {limits: {maxBytes: limits.maxNbtBytes, maxTags: limits.maxTags, maxDepth: limits.maxDepth}, signal})).value;
  } catch (error) {
    if (error instanceof NbtError) {
      const code = error.code === 'not-nbt' ? 'not-a-build' : error.code === 'too-deep' ? 'damaged' : error.code;
      throw buildError(code, error.messageParams);
    }
    throw error;
  }
  const pause = pacer(signal);
  const format = formatOf(root);
  onProgress({phase: 'cells', done: 0, total: 1});
  if (format === 'sponge') return readSponge(root.Schematic && typeof root.Schematic === 'object' && !Array.isArray(root.Schematic) ? root.Schematic : root, limits, pause);
  if (format === 'old-schematic') throw buildError('old-schematic');
  if (format === 'structure') return readStructureFile(root, limits, pause);
  if (format === 'litematica') return readLitematica(root, limits, pause);
  throw buildError('not-a-build');
}

// Sponge schematics (https://github.com/SpongePowered/Schematic-Specification): version 1 and 2 keep `Palette` and
// `BlockData` at the top, version 3 inside `Blocks` (`Palette`, `Data`) under a root named `Schematic`. The data is
// one variable-length integer a cell, in the order x, then z, then y.
async function readSponge(s, limits, pause) {
  const version = s.Version;
  if (version < 1 || version > 3) throw buildError('unknown-version', {value: version});
  const blocks = version === 3 ? s.Blocks : s;
  const size = {x: (s.Width ?? -1) & 0xffff, y: (s.Height ?? -1) & 0xffff, z: (s.Length ?? -1) & 0xffff};
  if (![s.Width, s.Height, s.Length].every(whole)) throw damaged();
  checkSize(size, limits);
  const cellsCount = size.x * size.y * size.z;
  const given = version === 3 ? blocks?.Palette : blocks.Palette;
  const data = version === 3 ? blocks?.Data : blocks.BlockData;
  // Version 3 makes the blocks optional (a schematic of biomes alone): no blocks is an empty build, not damage.
  if (!cellsCount || (version === 3 && blocks === undefined)) return {format: 'sponge', version, dataVersion: s.DataVersion ?? null, size, palette: [{name: '', properties: Object.create(null)}], cells: new Uint16Array(cellsCount)};
  if (!given || typeof given !== 'object' || !(data instanceof Uint8Array)) throw damaged();
  const entries = Object.entries(given);
  if (entries.length > limits.maxPalette) throw buildError('too-many-states', {value: limits.maxPalette});
  const palette = new Palette(limits);
  // The file's ids may leave gaps; a table as long as the largest id maps each to the neutral palette (0: unknown).
  let largest = -1;
  for (const [, id] of entries) { if (!whole(id) || id < 0 || id >= limits.maxPalette) throw damaged(); largest = Math.max(largest, id); }
  const table = new Uint16Array(largest + 1);
  for (const [text, id] of entries) table[id] = palette.add(parseBlockState(text));
  // Each cell takes at least one byte, so fewer bytes than cells is damage, found before the cells are allocated.
  if (data.length < cellsCount) throw damaged();
  const cells = new Uint16Array(cellsCount);
  let pos = 0;
  for (let i = 0; i < cellsCount; i++) {
    let value = 0, shift = 0, byte;
    do {
      if (pos >= data.length || shift > 28) throw damaged();
      byte = data[pos++];
      value |= (byte & 0x7f) << shift;
      shift += 7;
    } while (byte & 0x80);
    if (value > largest || !table[value]) throw damaged();
    cells[i] = table[value];
    if ((i & 0xfffff) === 0xfffff) await pause();
  }
  return {format: 'sponge', version, dataVersion: s.DataVersion ?? null, size, palette: palette.states, cells};
}

// Structure files, as the game's structure block saves them: `size` [x, y, z], `palette` (or `palettes`, several
// palettes of which the first is read) of `{Name, Properties}`, and `blocks`, one `{pos: [x, y, z], state}` for each
// cell the structure sets; a cell it does not list is left as it is (empty here).
async function readStructureFile(root, limits, pause) {
  const [x, y, z] = root.size ?? [];
  const size = {x, y, z};
  if (root.size.length !== 3) throw damaged();
  checkSize(size, limits);
  const lists = Array.isArray(root.palettes) && root.palettes.length ? root.palettes : [root.palette];
  const list = lists[0];
  if (!Array.isArray(list)) throw damaged();
  if (list.length > limits.maxPalette) throw buildError('too-many-states', {value: limits.maxPalette});
  const palette = new Palette(limits);
  const table = list.map(entry => palette.add(compoundState(entry)));
  const cells = new Uint16Array(x * y * z);
  for (let i = 0; i < root.blocks.length; i++) {
    const block = root.blocks[i], pos = block?.pos, state = block?.state;
    if (!Array.isArray(pos) || pos.length !== 3 || !whole(state) || state < 0 || state >= table.length) throw damaged();
    const [bx, by, bz] = pos;
    if (!whole(bx) || !whole(by) || !whole(bz) || bx < 0 || by < 0 || bz < 0 || bx >= x || by >= y || bz >= z) throw damaged();
    cells[(by * z + bz) * x + bx] = table[state];
    if ((i & 0xffff) === 0xffff) await pause();
  }
  return {format: 'structure', version: 1, dataVersion: root.DataVersion ?? null, size, palette: palette.states, cells, palettes: lists.length};
}

// Litematica: `Regions`, each with a `Position` and a `Size` (negative along an axis when it was drawn the other way)
// and its block states packed into a long array at `max(2, ⌈log2 palette⌉)` bits a cell, values crossing from one long
// into the next, in the order x, then z, then y. The regions are placed in one box that encloses them all; where
// two overlap, the later one's blocks win.
async function readLitematica(root, limits, pause) {
  const version = root.Version;
  if (!whole(version)) throw damaged();
  if (version < 1 || version > 7) throw buildError('unknown-version', {value: version});
  const vector = v => {
    if (!v || !whole(v.x) || !whole(v.y) || !whole(v.z)) throw damaged();
    return {x: v.x, y: v.y, z: v.z};
  };
  const regions = [];
  let totalCells = 0;
  for (const [name, region] of Object.entries(root.Regions)) {
    if (!region || typeof region !== 'object') throw damaged();
    const position = vector(region.Position), given = vector(region.Size);
    const size = {x: Math.abs(given.x), y: Math.abs(given.y), z: Math.abs(given.z)};
    checkSize(size, limits);
    totalCells += size.x * size.y * size.z;
    if (totalCells > limits.maxCells) throw buildError('too-many-cells', {value: limits.maxCells});
    const min = {};
    for (const axis of ['x', 'y', 'z']) min[axis] = position[axis] + (given[axis] < 0 ? given[axis] + 1 : 0);
    regions.push({name, min, size, region});
  }
  if (!regions.length) throw damaged();
  const low = {}, high = {};
  for (const axis of ['x', 'y', 'z']) {
    low[axis] = Math.min(...regions.map(r => r.min[axis]));
    high[axis] = Math.max(...regions.map(r => r.min[axis] + r.size[axis]));
  }
  const size = {x: high.x - low.x, y: high.y - low.y, z: high.z - low.z};
  checkSize(size, limits);
  const palette = new Palette(limits);
  const cells = new Uint16Array(size.x * size.y * size.z);
  for (const {min, size: rs, region} of regions) {
    const list = region.BlockStatePalette, states = region.BlockStates;
    const volume = rs.x * rs.y * rs.z;
    if (!volume) continue;
    if (!Array.isArray(list) || !list.length || !(states instanceof LongArray)) throw damaged();
    if (list.length > limits.maxPalette) throw buildError('too-many-states', {value: limits.maxPalette});
    const table = list.map(entry => palette.add(compoundState(entry)));
    const bits = Math.max(2, Math.ceil(Math.log2(list.length)));
    if (states.length < Math.ceil(volume * bits / 64)) throw damaged();
    const words = states.words, mask = bits === 32 ? 0xffffffff : (1 << bits) - 1;
    const ox = min.x - low.x, oy = min.y - low.y, oz = min.z - low.z;
    let i = 0;
    for (let y = 0; y < rs.y; y++) {
      for (let z = 0; z < rs.z; z++) {
        let to = ((y + oy) * size.z + z + oz) * size.x + ox;
        for (let x = 0; x < rs.x; x++, i++, to++) {
          const bit = i * bits, word = Math.floor(bit / 32), shift = bit % 32;
          let value = words[word] >>> shift;
          if (shift + bits > 32) value |= words[word + 1] << (32 - shift);
          value &= mask;
          if (value >= table.length) throw damaged();
          const state = table[value];
          // A later region's air does not clear an earlier region's block.
          if (state && (!cells[to] || !isAirName(palette.states[state].name))) cells[to] = state;
        }
      }
      await pause();
    }
  }
  return {format: 'litematica', version, dataVersion: root.MinecraftDataVersion ?? null, size, palette: palette.states, cells, regions: regions.length};
}

/** The names that mean no block: air of its three kinds, and the structure void a structure saves for "leave as it
 * is". The barrier and light blocks are invisible in the game, and are read as nothing too. */
export const AIR_NAMES = Object.freeze(['minecraft:air', 'minecraft:cave_air', 'minecraft:void_air', 'minecraft:structure_void', 'minecraft:barrier', 'minecraft:light']);
const AIR = new Set(AIR_NAMES);
export const isAirName = name => !name || AIR.has(name);
