import {analyse, crop, over, scaleNearest, tinted} from './pictures.mjs';
import {categorize, displayName, parseHex, toHex} from './catalog.mjs';

export const ATLAS_CELL = 16;
const DECODED_CACHE_BYTES = 48 * 1024 * 1024;
const MAX_PROBLEMS = 64;

/** Assembles catalogue entries from pictures in an archive, for either edition. A face is a list of layers
 * `[{path, tint}]` drawn bottom first (the grass block's side is dirt with a tinted overlay); `tint` names a colour
 * map. One layer keeps its picture (and its animation) and records the tint for whoever draws it; several are
 * composed into one still picture with their tints applied, recorded as `tint.baked`. Each entry also leaves a 16 px
 * first frame, tinted, for the atlas. */
export class CatalogBuilder {
  constructor({layers, decode, pictures, tints, animationOf, signal}) {
    Object.assign(this, {layers, decode, pictures, tints, animationOf, signal});
    this.entries = []; this.cells = new Map(); this.unplaced = []; this.problems = [];
    this.skipped = {noPicture: 0, damaged: 0, tooLarge: 0, unchanged: 0};
    this.keys = new Set(); this.decoded = new Map(); this.decodedBytes = 0;
  }
  problem(kind, path) { if (this.problems.length < MAX_PROBLEMS) this.problems.push({kind, path}); }

  /** A picture file decoded, with its animation; null when it is missing or cannot be decoded. */
  async texture(path) {
    if (this.decoded.has(path)) return this.decoded.get(path);
    this.signal?.throwIfAborted();
    const bytes = await this.layers.read(path);
    let result = null;
    if (bytes) {
      try {
        const picture = await this.decode(bytes, path);
        result = {picture, animation: normalizeAnimation(await this.animationOf(path), picture)};
      } catch (error) {
        if (this.signal?.aborted) throw this.signal.reason;
        if (error?.messageKey === 'errors.gameArt.aPictureIsLargerThanAllowed') this.skipped.tooLarge++; else this.skipped.damaged++;
        this.problem(error?.messageKey === 'errors.gameArt.aPictureIsLargerThanAllowed' ? 'too-large' : 'damaged', path);
      }
    }
    const size = result ? result.picture.data.length : 0;
    if (this.decodedBytes + size > DECODED_CACHE_BYTES) { this.decoded.clear(); this.decodedBytes = 0; }
    this.decoded.set(path, result); this.decodedBytes += size;
    return result;
  }

  /** Decodes pictures ahead of `add`, several at a time: the browser decodes off the worker's thread, so their
   * waits overlap. Best effort, within half the cache; `onEach` counts them for progress. */
  async prefetch(paths, {concurrency = 6, onEach = () => {}} = {}) {
    const queue = [...new Set(paths)].filter(path => !this.decoded.has(path));
    const next = async () => {
      while (queue.length && this.decodedBytes < DECODED_CACHE_BYTES / 2) { await this.texture(queue.shift()); onEach(); }
    };
    await Promise.all(Array.from({length: concurrency}, next));
  }

  /** Adds entries in order, with prefetched pictures, reporting progress as `phase`. */
  async addAll(specs, {phase, progress}) {
    const paths = specs.flatMap(spec => [...spec.side, ...(spec.top ?? [])].map(layer => layer.path)), total = paths.length + specs.length;
    let done = 0;
    progress({phase, done, total});
    await this.prefetch(paths, {onEach: () => progress({phase, done: ++done, total})});
    done = paths.length;
    for (const spec of specs) { await this.add(spec); progress({phase, done: ++done, total}); }
  }

  /** One face from its layers: `{id, picture, animation, tint, shown}`, `shown` being its first frame as drawn. */
  async face(layers) {
    const parts = [];
    for (const layer of layers) { const texture = await this.texture(layer.path); if (texture) parts.push({...layer, ...texture}); }
    if (!parts.length) return null;
    const id = parts.map(part => `${part.path}:${part.tint ?? ''}`).join('|');
    const shown = part => { const first = firstFrame(part.picture, part.animation); return part.tint ? tinted(first, parseHex(this.tints[part.tint])) : first; };
    if (parts.length === 1) {
      const [part] = parts;
      return {id, picture: part.picture, animation: part.animation, tint: part.tint ? {map: part.tint, color: this.tints[part.tint]} : undefined, shown: shown(part)};
    }
    const composed = parts.slice(1).reduce((base, part) => over(base, shown(part)), shown(parts[0]));
    const map = parts.find(part => part.tint)?.tint;
    return {id, picture: composed, animation: null, tint: map ? {map, color: this.tints[map], baked: true} : undefined, shown: composed};
  }

  /** Adds an entry when its side face has a picture. Returns it, or null. */
  async add({key, kind, id, side, top, category, approximate, guessed}) {
    if (this.keys.has(key)) return null;
    const front = await this.face(side);
    if (!front) { this.skipped.noPicture++; return null; }
    let placed = true;
    if (!category) ({category, placed} = categorize(kind, id));
    if (!placed) this.unplaced.push(key);
    const entry = {key, kind, id, name: displayName(id), category, ...await this.describe(front)};
    if (top) {
      const upper = await this.face(top);
      if (upper && !samePicture(upper, front)) entry.top = await this.describe(upper);
    }
    const {transparency, mean} = analyse(front.shown);
    entry.transparency = transparency; entry.mean = toHex(mean);
    if (approximate) entry.approximate = true;
    if (guessed) entry.guessed = true;
    this.keys.add(key); this.entries.push(entry);
    if (kind === 'block' || kind === 'item') this.cells.set(key, scaleNearest(front.shown, ATLAS_CELL, ATLAS_CELL));
    return entry;
  }

  async describe({picture, animation, tint}) {
    const out = {picture: await this.pictures.add(picture), width: animation?.frameWidth ?? picture.width, height: animation?.frameHeight ?? picture.height};
    if (animation) {
      out.frames = animation.frames; out.frametime = animation.frametime;
      if (animation.order) out.order = animation.order;
      if (animation.times) out.times = animation.times;
      if (animation.interpolate) out.interpolate = true;
    }
    if (tint) out.tint = tint;
    return out;
  }
}
const samePicture = (a, b) => a.id === b.id;

/** `{frameWidth, frameHeight, frames, frametime, order?, times?, interpolate}` from an animation description
 * `{frameWidth?, frameHeight?, frametime?, frames?: [index | {index, time}], interpolate?}`, checked against the
 * picture; null for a still picture or a description that does not fit it. Frames run left to right, then down. */
export function normalizeAnimation(description, picture) {
  if (!description || typeof description !== 'object') return null;
  const square = Math.min(picture.width, picture.height);
  const frameWidth = posInt(description.frameWidth) ?? (posInt(description.frameHeight) ? picture.width : square);
  const frameHeight = posInt(description.frameHeight) ?? (posInt(description.frameWidth) ? picture.height : square);
  const across = Math.floor(picture.width / frameWidth), down = Math.floor(picture.height / frameHeight), count = across * down;
  if (!across || !down || count < 2 && !Array.isArray(description.frames)) return null;
  const frametime = posInt(description.frametime) ?? 1;
  const animation = {frameWidth, frameHeight, frames: count, frametime, interpolate: description.interpolate === true};
  if (Array.isArray(description.frames) && description.frames.length) {
    const order = [], times = [];
    for (const frame of description.frames) {
      const index = typeof frame === 'number' ? frame : frame?.index, time = typeof frame === 'object' ? posInt(frame?.time) : undefined;
      if (!Number.isInteger(index) || index < 0 || index >= count) continue;
      order.push(index); times.push(time ?? frametime);
    }
    if (order.length) {
      if (order.some((index, i) => index !== i) || order.length !== count) animation.order = order;
      if (times.some(time => time !== frametime)) { animation.order = order; animation.times = times; }
    }
  }
  if (animation.frames < 2 && !animation.order) return null;
  return animation;
}
const posInt = value => Number.isInteger(value) && value > 0 && value <= 65535 ? value : undefined;
export function firstFrame(picture, animation) {
  if (!animation) return picture;
  const index = animation.order?.[0] ?? 0, across = Math.floor(picture.width / animation.frameWidth);
  return crop(picture, (index % across) * animation.frameWidth, Math.floor(index / across) * animation.frameHeight, animation.frameWidth, animation.frameHeight);
}
