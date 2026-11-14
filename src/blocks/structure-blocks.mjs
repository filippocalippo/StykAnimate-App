import {displayName, parseHex} from '../game-art/catalog.mjs';
import {isAirName} from './structure-readers.mjs';

/** From a build's block states to the blocks of a world (docs/BUILDS.md, "Blocks"). A state's name gives the
 * catalogue key (`minecraft:stone` is `block/stone`); a few properties change what a flat side view shows, and give
 * a variant of the block's picture: a log's `axis` (its end, or its side turned a quarter), a slab's `type` (its lower
 * or upper half), a stair's `facing` and `half` (a step, seen from the side), a closed trapdoor's `half` (a thin strip)
 * and snow's `layers`. Air and its kinds are empty. A block the catalogue lacks, or every block when no game art is
 * connected, is a stand-in the app makes: a plain square in a colour from a hash of its name, under the id the
 * block would have, so it can be given its picture later by id.
 *
 * A block's id in the document's palette is its catalogue key, and `@` and the variant when it has one
 * (`block/oak_log@end`, `block/stone_slab@lower-half`); a block of another namespace is `block/<namespace>:<name>`. */

/** The views: which way the person looks at the build, which horizontal axis is depth, and which way the picture's
 * right is. Front looks north (the viewer at the south side, east to the right), back looks south, left looks east
 * (the build's west side, south to the right), right looks west. */
export const VIEWS = Object.freeze(['front', 'back', 'left', 'right']);
const DEPTH_AXIS = {front: 'z', back: 'z', left: 'x', right: 'x'};
/** The compass direction that is to the right on screen in each view. */
const RIGHT = {front: 'east', back: 'west', left: 'south', right: 'north'};
const OPPOSITE = {east: 'west', west: 'east', north: 'south', south: 'north'};

/** The variants and the part of the picture each keeps, in sixteenths of a frame (`rows` from the top, `cols` from
 * the left), or a whole-picture change. */
export const VARIANTS = Object.freeze({
  end: {label: 'end', top: true},
  turned: {label: 'turned', turn: true},
  'lower-half': {label: 'lower half', keep: [[0, 8, 16, 8]], partial: true},
  'upper-half': {label: 'upper half', keep: [[0, 0, 16, 8]], partial: true},
  'steps-right': {label: 'steps up to the right', keep: [[0, 8, 16, 8], [8, 0, 8, 8]], partial: true},
  'steps-left': {label: 'steps up to the left', keep: [[0, 8, 16, 8], [0, 0, 8, 8]], partial: true},
  'steps-right-upside-down': {label: 'upside-down steps, right', keep: [[0, 0, 16, 8], [8, 8, 8, 8]], partial: true},
  'steps-left-upside-down': {label: 'upside-down steps, left', keep: [[0, 0, 16, 8], [0, 8, 8, 8]], partial: true},
  'lower-thin': {label: 'lower strip', keep: [[0, 13, 16, 3]], partial: true},
  'upper-thin': {label: 'upper strip', keep: [[0, 0, 16, 3]], partial: true},
  ...Object.fromEntries([1, 2, 3, 4, 5, 6, 7].map(n => [`layers-${n}`, {label: `${n} layers`, keep: [[0, 16 - 2 * n, 16, 2 * n]], partial: true}])),
});

/** `minecraft:stone` → `block/stone`; a name of another namespace has no key in the catalogue (null). */
export function catalogueKey(name) {
  const colon = name.indexOf(':');
  if (colon < 0) return `block/${name}`;
  return name.slice(0, colon) === 'minecraft' ? `block/${name.slice(colon + 1)}` : null;
}
/** The palette id of a block state's name, before any variant: its catalogue key, or `block/<namespace>:<name>`. */
export const blockIdOf = name => catalogueKey(name) ?? `block/${name}`;

/** The variant a state shows in `view`, or '' for its plain picture. */
export function variantOf({name, properties: p}, view) {
  const path = name.slice(name.indexOf(':') + 1);
  const depth = DEPTH_AXIS[view];
  if (p.axis === 'x' || p.axis === 'z') return p.axis === depth ? 'end' : 'turned';
  if (/_slab$/.test(path) || (p.type && /^(?:top|bottom|double)$/.test(p.type) && Object.keys(p).every(k => k === 'type' || k === 'waterlogged'))) {
    return p.type === 'bottom' ? 'lower-half' : p.type === 'top' ? 'upper-half' : '';
  }
  if (/_stairs$/.test(path) && Object.hasOwn(OPPOSITE, p.facing ?? '')) {
    const side = p.facing === RIGHT[view] ? 'right' : p.facing === OPPOSITE[RIGHT[view]] ? 'left' : null;
    if (!side) return '';
    return p.half === 'top' ? `steps-${side}-upside-down` : `steps-${side}`;
  }
  if (/_trapdoor$/.test(path) && p.open !== 'true') return p.half === 'top' ? 'upper-thin' : 'lower-thin';
  if (/(?:^|_)snow$/.test(path) && /^[1-7]$/.test(p.layers ?? '')) return `layers-${p.layers}`;
  return '';
}

/** A colour for a block without a picture, the same for a name every time: a hue from an FNV-1a hash of the name,
 * at a middle lightness and saturation so neighbours stay apart and nothing glares. */
export function standInColor(name) {
  let h = 0x811c9dc5;
  for (let i = 0; i < name.length; i++) { h ^= name.charCodeAt(i); h = Math.imul(h, 0x01000193); }
  h >>>= 0;
  const hue = (h % 360) / 360, saturation = 0.35 + ((h >>> 9) % 20) / 100, lightness = 0.42 + ((h >>> 17) % 16) / 100;
  const q = lightness < 0.5 ? lightness * (1 + saturation) : lightness + saturation - lightness * saturation, p = 2 * lightness - q;
  const channel = t => {
    t = (t + 1) % 1;
    const v = t < 1 / 6 ? p + (q - p) * 6 * t : t < 1 / 2 ? q : t < 2 / 3 ? p + (q - p) * (2 / 3 - t) * 6 : p;
    return Math.round(v * 255);
  };
  return [channel(hue + 1 / 3), channel(hue), channel(hue - 1 / 3)];
}

/** Maps each state of a build's palette to a block of the world for `view`. `catalogue` is a `Map` from key to the
 * catalogue's entry (empty without game art). Answers `out` (a state's block, its index in `blocks` plus one, 0 for
 * empty), `solid` (1 where the state hides what is behind it: a full block the catalogue calls opaque, or any full
 * block without game art, which cannot know better) and `blocks` in the order first met:
 * `{id, key, name, state, variant, entry, color}`, `entry` null for a stand-in, `color` the `[r, g, b]` a preview
 * draws it in. */
export function mapStates(palette, view, catalogue = new Map()) {
  const out = new Uint16Array(palette.length), solid = new Uint8Array(palette.length);
  const blocks = [], byId = new Map();
  for (let s = 0; s < palette.length; s++) {
    const state = palette[s];
    if (isAirName(state.name)) continue;
    const variant = variantOf(state, view), key = catalogueKey(state.name), base = blockIdOf(state.name);
    const id = variant ? `${base}@${variant}` : base;
    let at = byId.get(id);
    if (at === undefined) {
      const entry = key ? catalogue.get(key) ?? null : null;
      const shown = variant === 'end' && entry?.top ? entry.top : entry;
      const color = shown?.mean ? parseHex(shown.mean) : entry?.mean ? parseHex(entry.mean) : standInColor(state.name);
      const label = variant ? ` (${VARIANTS[variant].label})` : '';
      const name = (entry?.name ?? displayName(state.name.slice(state.name.indexOf(':') + 1).replace(/[^a-z0-9_]+/g, '_'))) + label;
      blocks.push({id, key: key ?? base, name, state: state.name, variant, entry, color});
      at = blocks.length - 1;
      byId.set(id, at);
    }
    const block = blocks[at];
    out[s] = at + 1;
    const partial = Boolean(VARIANTS[block.variant]?.partial);
    solid[s] = partial ? 0 : block.entry ? (block.entry.transparency === 'opaque' ? 1 : 0) : 1;
  }
  return {out, solid, blocks};
}
