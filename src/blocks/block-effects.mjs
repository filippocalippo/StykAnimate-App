/**
 * Breaking and placing as effects (docs/BLOCKS.md "Breaking, placing and drops"): the Place tool's **Animated**
 * option. With it on, a click (and each further cell a drag crosses) makes a Break or Place clip of the block layer at the
 * playhead and the key where its blocks change, in one history step (`addBlockEffect`, styk-edit/src/blocks/effects.rs); the
 * engine draws the cracks, the pieces, the drop and the growing block (styk_eval::vfx::blocks).
 *
 * The option and its length are kept per tool in the editor setting `blocksAnimated`. The first Break brings the cracks into
 * the project's palette (`effect/cracks`, ten square frames stacked downwards): the game's own crack pictures when game art
 * is connected (`effect/destroy_stage_0` to `_9` of the catalogue, docs/GAME-ART.md), else a pattern this module draws.
 * Nothing here holds the document: every edit is an editor call.
 */
import {t as interfaceText} from '../localization.mjs';
import {drawingPNGDataURL, encodeRGBAPNG} from '../drawing-png.mjs';
import {gameArt} from './app-context.mjs';

export const CRACKS_ID = 'effect/cracks';
const CRACK_STAGES = 10;
/** A rectangle of a clip is at most this many cells a side (the engine's `MAX_SIDE`), and a drag makes at most this many clips. */
const MAX_CLIPS = 64;
/** What Animated starts as (the editor setting's defaults, src/settings.mjs). */
export const ANIMATED_DEFAULTS = Object.freeze({break: Object.freeze({on: false, length: 12}), place: Object.freeze({on: false, length: 3})});

/** A small deterministic random source (mulberry32). */
function random(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/**
 * The app's own cracks, drawn here: `{width, height, frames, data}`, ten square frames of `side` texels stacked downwards,
 * straight RGBA. Lines that wander out from near the middle of the block, a few more in each stage and each a little longer,
 * dark and half covering, so the block shows through them; every stage holds the one before it.
 */
export function appCracks(side = 16) {
  const next = random(0x5eed1e5), unit = side / 16;
  const branches = [];
  for (let b = 0; b < 9; b++) {
    const angle = (b / 9) * Math.PI * 2 + next() * 0.7;
    let x = side / 2 + (next() - 0.5) * 3 * unit, y = side / 2 + (next() - 0.5) * 3 * unit;
    const path = [], steps = Math.round((4 + next() * 5) * unit);
    for (let s = 0; s < steps; s++) {
      x += Math.cos(angle) + (next() - 0.5) * 1.2;
      y += Math.sin(angle) + (next() - 0.5) * 1.2;
      const px = Math.floor(x), py = Math.floor(y);
      if (px >= 0 && px < side && py >= 0 && py < side) path.push([px, py]);
    }
    branches.push({start: b < 2 ? 0 : Math.min(CRACK_STAGES - 2, Math.floor((b - 1) * 1.1)), path});
  }
  const data = new Uint8ClampedArray(side * side * CRACK_STAGES * 4);
  for (let stage = 0; stage < CRACK_STAGES; stage++) {
    for (const {start, path} of branches) {
      if (stage < start) continue;
      const shown = Math.ceil(path.length * Math.min(1, (stage - start + 1) / (CRACK_STAGES - start)));
      for (const [px, py] of path.slice(0, shown)) {
        const o = ((stage * side + py) * side + px) * 4;
        data[o] = 24; data[o + 1] = 22; data[o + 2] = 26; data[o + 3] = 175;
      }
    }
  }
  return {width: side, height: side * CRACK_STAGES, frames: CRACK_STAGES, data};
}

/** Nearest-texel scaling of a picture to `side` by `side` (an HD pack's crack picture onto the first one's grid). */
function square(picture, side) {
  if (picture.width === side && picture.height === side) return picture.data;
  const out = new Uint8ClampedArray(side * side * 4);
  for (let y = 0; y < side; y++) {
    const sy = Math.min(picture.height - 1, Math.floor((y + 0.5) * picture.height / side));
    for (let x = 0; x < side; x++) {
      const sx = Math.min(picture.width - 1, Math.floor((x + 0.5) * picture.width / side)), s = (sy * picture.width + sx) * 4, d = (y * side + x) * 4;
      out[d] = picture.data[s]; out[d + 1] = picture.data[s + 1]; out[d + 2] = picture.data[s + 2]; out[d + 3] = picture.data[s + 3];
    }
  }
  return out;
}

/** The game's ten crack pictures from the connected game art as one strip, or null when it has none. */
export async function gameCracks(service) {
  if (!service?.catalogue) return null;
  const catalogue = await service.catalogue();
  const entries = Array.from({length: CRACK_STAGES}, (_, n) => catalogue?.get?.(`effect/destroy_stage_${n}`) ?? null);
  if (entries.some(entry => !entry)) return null;
  const pictures = await Promise.all(entries.map(entry => service.entryPicture(entry)));
  const side = Math.max(1, Math.min(256, pictures[0].width));
  const data = new Uint8ClampedArray(side * side * CRACK_STAGES * 4);
  pictures.forEach((picture, n) => data.set(square(picture, side), n * side * side * 4));
  return {picture: {width: side, height: side * CRACK_STAGES, frames: CRACK_STAGES, data}, source: {pack: entries[0].pack ?? null, key: 'effect/destroy_stage', sha256: entries[0].picture ?? null}};
}

/** The cracks' palette entry for a picture of ten stages. */
export function cracksRecord(picture, source) {
  return {id: CRACKS_ID, name: interfaceText('blocksWorld.cracks').slice(0, 160), data_url: drawingPNGDataURL(encodeRGBAPNG(picture.data, picture.width, picture.height)),
    frames: CRACK_STAGES, frametime: 1, mean: [0, 0, 0, 0], source};
}

/** The Place tool's Animated option and the legacy clips a file can contain. `tools` is the block tools (block-tools.mjs). */
export class BlockEffects {
  constructor(tools) {
    this.tools = tools;
    this.cracks = null;     // a promise of the cracks' palette entry, made once a session (again after game art changes)
  }

  /** `blocksAnimated` (normalized by Settings, src/settings.mjs); its defaults on a page without Settings. */
  get settings() { const value = this.tools.settingsValue('blocksAnimated'); return {break: value?.break ?? ANIMATED_DEFAULTS.break, place: value?.place ?? ANIMATED_DEFAULTS.place}; }

  /** The tool an Animated gesture makes clips for with `button` pressed in `tool`, or null when Animated is off for it (a
   * right-drag with Place breaks as before). */
  animatedFor(tool, button) {
    // Older projects retain their Break clips, but Break itself always edits the painted world.
    // New animated breaks belong to a selected block figure, not an effect lane.
    if (tool === 'place' && button === 0 && this.settings.place.on) return 'place';
    return null;
  }

  /** The stage header's options for `tool` (ui/tool-options.mjs descriptors): Animated and its length, side by side. */
  options(tool) {
    if (tool !== 'place') return [];
    const say = key => interfaceText(key), setting = this.settings[tool];
    const tip = 'blocksWorld.animatedPlaceTip';
    return [[
      {id: 'blocks-animated', kind: 'toggle', icon: 'fx', label: say('blocksWorld.animated'), labelKey: 'blocksWorld.animated', tip: say(tip), tipKey: tip, pressed: setting.on, accent: true, showLabel: true},
      {id: 'blocks-animated-length', kind: 'stepper', label: say('blocksWorld.animatedLength'), labelKey: 'blocksWorld.animatedLength', tip: say('blocksWorld.animatedLengthTip'), tipKey: 'blocksWorld.animatedLengthTip',
        value: setting.length, min: 1, max: 600, step: 1, precision: 0, showLabel: true, disabled: !setting.on, fold: 3},
    ]];
  }

  /** A change of one of those options; true when it was one. */
  change(tool, id, value) {
    if (id !== 'blocks-animated' && id !== 'blocks-animated-length') return false;
    if (tool !== 'place') return false;
    const all = this.settings, current = all[tool];
    const next = id === 'blocks-animated'
      ? {...current, on: typeof value === 'boolean' ? value : !current.on}
      : {...current, length: Math.max(1, Math.min(600, Math.round(Number(value)) || current.length))};
    this.tools.commitSettings({blocksAnimated: {...all, [tool]: next}});
    return true;
  }

  /** The cracks' palette entry, made the first time a Break needs it: the game's pictures when game art is connected. */
  cracksEntry() {
    this.cracks ??= (async () => {
      let found = null;
      try { found = await gameCracks(await gameArt()); } catch { found = null; }
      return found ? cracksRecord(found.picture, found.source) : cracksRecord(appCracks(), {kind: 'plain', key: CRACKS_ID});
    })();
    return this.cracks;
  }
  /** Game art changed: the next Break reads the cracks again (a project that has them keeps its own). */
  forgetCracks() { this.cracks = null; }

  /**
   * Makes the clips of `kind` ('break' or 'place') for `cells` ([{x, y}, …], at most 64) of `layer` from `tick`, with the
   * key where their blocks change, as one history step. A Place needs the block's palette value or record. Answers the
   * clips' identities, or null when nothing was made (the refusal is said).
   */
  async make(kind, {layer, cells, tick, block = null}) {
    const tools = this.tools, editor = tools.editor;
    const length = this.settings[kind].length;
    const rects = cells.slice(0, MAX_CLIPS).map(({x, y}) => ({x0: x, y0: y, x1: x, y1: y}));
    if (!rects.length) return null;
    const palette = editor.report._styk?.blockPalette ?? [];
    const cracks = kind === 'break' && !palette.some(entry => entry.id === CRACKS_ID) ? await this.cracksEntry() : null;
    return editor.addBlockEffect({layer, kind, tick, length, cells: rects, ...(block ? {block} : {}), ...(cracks ? {cracks} : {})});
  }
}
