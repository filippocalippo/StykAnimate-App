/**
 * The blocks a person can paint with (docs/BLOCKS.md, "In the interface"): every block of the connected game art,
 * listed from the game-art service's merged catalogue and drawn from each pack's atlas (docs/GAME-ART.md, "The
 * catalogue"), or, with nothing connected, a small set of plain blocks the app makes itself, so a world can be built
 * at once.
 *
 * A block here is `{key, id, name, category, pack, mean, atlas: {sheet, x, y, size}, entry?}`: `id` is the id the
 * document's palette keeps it under (its catalogue key, the same id a build brought in gives it, docs/BUILDS.md
 * "Palette ids"), `atlas` the square of a sheet (an ImageBitmap or a canvas) the palette draws it from. `record(block)`
 * makes the palette entry `addBlockDefinitions` takes, with structure-pictures.mjs, the build reader's own function (loaded
 * lazily through block-readers.mjs, off the launch path),
 * so a block painted and the same block brought in with a build are one palette entry.
 *
 * Nothing here is of the game: the plain blocks are flat colours with a simple texture drawn by this module.
 */
import {t as interfaceText} from '../localization.mjs';
import {drawingPNGDataURL, encodeRGBAPNG} from '../drawing-png.mjs';
import {filterEntries, searchIndex} from './library-list.mjs';
import {groupLabel} from './library-source.mjs';

const SIDE = 16;
/** What a texture of a plain block looks like: its base colour, how much its texels vary, and its pattern. */
export const PLAIN_BLOCKS = Object.freeze([
  {id: 'grass', category: 'Natural', color: [121, 85, 58], top: [98, 160, 64], noise: 0.16},
  {id: 'dirt', category: 'Natural', color: [121, 85, 58], noise: 0.18},
  {id: 'sand', category: 'Natural', color: [219, 204, 150], noise: 0.08},
  {id: 'gravel', category: 'Natural', color: [128, 120, 114], noise: 0.3},
  {id: 'snow', category: 'Natural', color: [238, 244, 248], noise: 0.04},
  {id: 'ice', category: 'Natural', color: [156, 196, 240], noise: 0.06, alpha: 220},
  {id: 'stone', category: 'Stone', color: [124, 124, 126], noise: 0.14},
  {id: 'rubble', category: 'Stone', color: [112, 112, 114], noise: 0.12, pattern: 'rubble'},
  {id: 'darkStone', category: 'Stone', color: [58, 58, 66], noise: 0.14},
  {id: 'planks', category: 'Wood', color: [164, 126, 78], noise: 0.06, pattern: 'planks'},
  {id: 'log', category: 'Wood', color: [104, 80, 50], noise: 0.1, pattern: 'bark'},
  {id: 'leaves', category: 'Plants', color: [62, 128, 46], noise: 0.25, pattern: 'leaves'},
  {id: 'brick', category: 'Building', color: [150, 74, 60], noise: 0.08, pattern: 'brick'},
  {id: 'clay', category: 'Building', color: [170, 104, 76], noise: 0.05},
  {id: 'glass', category: 'Building', color: [200, 226, 236], noise: 0, pattern: 'glass'},
  {id: 'lamp', category: 'Light', color: [244, 204, 108], noise: 0.08, pattern: 'lamp'},
  {id: 'water', category: 'Liquids', color: [52, 96, 200], noise: 0.06, alpha: 190},
  {id: 'lava', category: 'Liquids', color: [222, 96, 28], noise: 0.18},
]);
const PLAIN_KEY = id => `plain/${id.replace(/[A-Z]/g, c => `_${c.toLowerCase()}`)}`;
const toHex = ([r, g, b]) => '#' + [r, g, b].map(v => Math.round(v).toString(16).padStart(2, '0')).join('');

/** A texel's noise in [0, 1): a hash of its place and the block, the same every time. */
function noise(x, y, seed) {
  let h = Math.imul(x + 1, 0x27d4eb2d) ^ Math.imul(y + 7, 0x165667b1) ^ Math.imul(seed + 13, 0x9e3779b9);
  h = Math.imul(h ^ (h >>> 15), 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}
const seedOf = id => [...id].reduce((h, c) => Math.imul(h ^ c.charCodeAt(0), 16777619), 2166136261) >>> 0;

/** The 16 × 16 picture of a plain block: `{width, height, frames, data}`, straight RGBA. */
export function plainPicture(spec) {
  const data = new Uint8ClampedArray(SIDE * SIDE * 4), seed = seedOf(spec.id);
  for (let y = 0; y < SIDE; y++) for (let x = 0; x < SIDE; x++) {
    let [r, g, b] = spec.top && y < 4 + Math.floor(noise(x, 0, seed) * 2) ? spec.top : spec.color;
    let shade = 1 + (noise(x, y, seed) - 0.5) * 2 * spec.noise, alpha = spec.alpha ?? 255;
    switch (spec.pattern) {
      case 'planks': if (y % 4 === 3) shade *= 0.72; else if ((x + (Math.floor(y / 4) % 2) * 8) % 16 === 0) shade *= 0.8; break;
      case 'bark': if (x % 4 === 1 || noise(x, y >> 2, seed) < 0.2) shade *= 0.78; break;
      case 'brick': if (y % 4 === 3 || (x + (Math.floor(y / 4) % 2) * 4) % 8 === 7) { r = g = b = 180; shade = 1; } break;
      case 'rubble': if (noise(x >> 2, y >> 2, seed) < 0.5 === ((x & 3) === 0 || (y & 3) === 0)) shade *= 0.74; break;
      case 'leaves': if (noise(x, y, seed + 1) < 0.18) alpha = 0; break;
      case 'glass': if (x > 0 && y > 0 && x < SIDE - 1 && y < SIDE - 1) alpha = (x + y) % 9 === 0 ? 150 : 46; break;
      case 'lamp': if (x === 0 || y === 0 || x === SIDE - 1 || y === SIDE - 1) shade *= 0.7; break;
    }
    const o = (y * SIDE + x) * 4;
    data[o] = r * shade; data[o + 1] = g * shade; data[o + 2] = b * shade; data[o + 3] = alpha;
  }
  return {width: SIDE, height: SIDE, frames: 1, data};
}

/** The plain blocks, with one sheet holding their pictures in a row. */
let plainSet = null;
export function plainBlocks() {
  if (plainSet) return plainSet;
  const pictures = PLAIN_BLOCKS.map(plainPicture);
  let sheet = null;
  if (typeof OffscreenCanvas !== 'undefined' || typeof document !== 'undefined') {
    sheet = typeof OffscreenCanvas !== 'undefined' ? new OffscreenCanvas(SIDE * pictures.length, SIDE)
      : Object.assign(document.createElement('canvas'), {width: SIDE * pictures.length, height: SIDE});
    const context = sheet.getContext('2d');
    pictures.forEach((picture, i) => context.putImageData(new ImageData(picture.data, SIDE, SIDE), i * SIDE, 0));
  }
  const blocks = PLAIN_BLOCKS.map((spec, i) => Object.freeze({key: PLAIN_KEY(spec.id), id: PLAIN_KEY(spec.id), nameKey: `blocks.plain.${spec.id}`,
    category: spec.category, pack: null, mean: toHex(spec.color), atlas: {sheet, x: i * SIDE, y: 0, size: SIDE}, plain: spec}));
  plainSet = {blocks, pictures: new Map(blocks.map((block, i) => [block.id, pictures[i]]))};
  return plainSet;
}

/** A block's name as the person reads it. */
export const blockName = block => (block?.nameKey ? interfaceText(block.nameKey) : block?.name ?? '');
/** The words of a category, as the Library labels its group. */
export const categoryName = category => groupLabel({kind: 'block', category});

/**
 * The blocks on offer: `{source: 'game' | 'plain', packs, blocks, byId, categories, find(query, category, recent)}`.
 * `service` is the game-art service, or null; a catalogue without a block (or none connected) gives the plain set.
 */
export async function loadBlocks(service) {
  let view = null, status = null;
  if (service) {
    try { status = await service.status(); } catch { status = null; }
    if (status?.packs?.some(pack => pack.kind !== 'shapes')) { try { view = await service.catalogue(); } catch { view = null; } }
  }
  const blocks = [];
  if (view) {
    const sheets = new Map();
    for (const pack of view.packs) {
      if (!pack.atlas) continue;
      try { sheets.set(pack.id, {...(await service.atlas(pack.id)), pack: pack.id}); } catch { /* the pack's blocks draw their mean colour */ }
    }
    for (const entry of view.entries) {
      if (entry.kind !== 'block') continue;
      const sheet = sheets.get(entry.pack), d = sheet?.description;
      const atlas = d && Number.isInteger(entry.atlas) ? {sheet: sheet.bitmap, x: (entry.atlas % d.columns) * d.cell, y: Math.floor(entry.atlas / d.columns) * d.cell, size: d.cell} : null;
      blocks.push({key: entry.key, id: entry.key, name: entry.name, category: entry.category, pack: entry.pack, mean: entry.mean, atlas, entry});
    }
  }
  const source = blocks.length ? 'game' : 'plain';
  const list = blocks.length ? blocks : plainBlocks().blocks;
  await blockReaders();
  return makeSet(list, {source, packs: view?.packs ?? [], service: source === 'game' ? service : null});
}

/**
 * Matches in the order a person means them: the block named exactly what was typed, then the names that start with it, then
 * those with a word that starts with its first word, then the rest, each group in the catalogue's order ("stone" gives Stone
 * first, then Stone Bricks…, then Cobblestone; "oak log" gives Oak Log before Dark Oak Log).
 */
export function rankByName(blocks, query, locale) {
  const typed = String(query).trim().toLocaleLowerCase(locale).replace(/\s+/g, ' ');
  if (!typed) return blocks;
  const first = typed.split(' ')[0];
  const rank = block => {
    const name = blockName(block).toLocaleLowerCase(locale);
    if (name === typed) return 0;
    if (name.startsWith(typed)) return 1;
    return name.split(/\s+/).some(word => word.startsWith(first)) ? 2 : 3;
  };
  return blocks.map((block, index) => [rank(block), index, block]).sort((a, b) => a[0] - b[0] || a[1] - b[1]).map(([, , block]) => block);
}

/** The set's lookups and its search (library-list.mjs's, so the Library and the palette find the same blocks). */
export function makeSet(blocks, {source = 'plain', packs = [], service = null, locale} = {}) {
  const byId = new Map(blocks.map(block => [block.id, block]));
  const categories = [...new Set(blocks.map(block => block.category))];
  let index = null, indexLocale = null;
  const words = block => `${blockName(block)} ${categoryName(block.category)} ${block.key}`;
  return {
    source, packs, blocks, byId, categories, service,
    /** The blocks of `category` ('all', 'recent' or a category) that hold every word of `query`. `recent`: ids, newest first. */
    find(query = '', category = 'all', recent = []) {
      const current = locale ?? globalThis.document?.documentElement?.lang ?? 'en';
      if (!index || indexLocale !== current) { index = searchIndex(blocks.map(block => ({...block, id: block.id})), {words, locale: current}); indexLocale = current; }
      const kept = rankByName(filterEntries(blocks, index, {query, locale: current}), query, current);
      if (category === 'recent' && !query.trim()) {
        const order = new Map(recent.map((id, i) => [id, i]));
        return kept.filter(block => order.has(block.id)).sort((a, b) => order.get(a.id) - order.get(b.id));
      }
      return category === 'all' ? kept : kept.filter(block => block.category === category);
    },
  };
}

let readers = null, readersLoading = null;
/** The lazily loaded readers (block-readers.mjs); `loadBlocks` loads them, so a plain block's entry is made at once afterwards. */
export function blockReaders() { return readersLoading ??= import('./block-readers.mjs').then(module => (readers = module)); }

/** A plain block's palette entry, made at once once the readers are loaded (null before: they are being loaded). */
export function plainRecord(block) {
  if (!readers) { blockReaders(); return null; }
  const picture = plainBlocks().pictures.get(block.id) ?? plainPicture(block.plain);
  return {id: block.id, name: blockName(block).slice(0, 160), data_url: drawingPNGDataURL(encodeRGBAPNG(picture.data, picture.width, picture.height)),
    frames: 1, frametime: 1, mean: readers.meanColor(picture), source: {kind: 'plain', key: block.key}};
}

let decoder = null;
/**
 * The palette entry of `block` (`{id, name, data_url, frames, frametime, order?, tint?, mean, source}`), made from its
 * catalogue picture by the build reader's own function, or from the plain block's picture.
 */
export async function blockRecord(block, set) {
  const {browserPictureDecoder, paletteBlock} = await blockReaders();
  if (block.plain) return plainRecord(block);
  const service = set?.service;
  let picture = null;
  try {
    const bytes = await service.picture(block.entry);
    picture = await (decoder ??= browserPictureDecoder({maxPixels: 4096 * 4096}))(bytes);
  } catch { picture = null; }
  const color = block.mean ? [1, 3, 5].map(i => parseInt(block.mean.slice(i, i + 2), 16)) : [128, 128, 128];
  return paletteBlock({id: block.id, key: block.key, name: block.name, variant: '', entry: picture ? block.entry : null, color}, picture);
}
