import {drawingPNGDataURL, encodeRGBAPNG} from '../drawing-png.mjs';
import {scaleNearest} from '../game-art/pictures.mjs';
import {VARIANTS} from './structure-blocks.mjs';

/** The picture of a block in a document's palette, made from a catalogue picture or as a stand-in (docs/BUILDS.md,
 * "Blocks"). The palette keeps square frames stacked downwards (docs/engine/blocks.md); the catalogue keeps an
 * animated picture as a strip of frames, left to right, then down. A variant keeps part of each frame (a slab's
 * half, a stair's steps) or turns it, and the mean colour is taken from what is left, with its coverage as alpha. A
 * picture here is `{width, height, data}`, straight RGBA. */

const STAND_IN_SIZE = 16;
const MAX_DATA_URL = 8 * 1024 * 1024;
const MAX_FRAMES = 4096;

/** The frames of a catalogue picture (`frame` the entry or its top: `width`, `height`, `frames`) as one column of
 * square frames, the side the frame's width. */
export function stackFrames(picture, {width, height, frames = 1} = {}) {
  const w = Math.max(1, Math.min(picture.width, width || picture.width)), h = Math.max(1, Math.min(picture.height, height || picture.height));
  const across = Math.max(1, Math.floor(picture.width / w)), fit = across * Math.max(1, Math.floor(picture.height / h));
  const count = Math.max(1, Math.min(MAX_FRAMES, Math.floor(frames) || 1, fit));
  const side = w, out = new Uint8ClampedArray(side * side * count * 4);
  for (let f = 0; f < count; f++) {
    const fx = (f % across) * w, fy = Math.floor(f / across) * h;
    let frame = {width: w, height: h, data: new Uint8ClampedArray(w * h * 4)};
    for (let y = 0; y < h; y++) frame.data.set(picture.data.subarray(((fy + y) * picture.width + fx) * 4, ((fy + y) * picture.width + fx + w) * 4), y * w * 4);
    if (h !== side) frame = scaleNearest(frame, side, side);
    out.set(frame.data, f * side * side * 4);
  }
  return {width: side, height: side * count, frames: count, data: out};
}

/** A stand-in: a square in `color`, with an edge one texel wide a little darker so neighbouring cells of the same
 * block still read as cells. */
export function standInPicture([r, g, b], side = STAND_IN_SIZE) {
  const data = new Uint8ClampedArray(side * side * 4);
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const edge = x === 0 || y === 0 || x === side - 1 || y === side - 1 ? 0.85 : 1, o = (y * side + x) * 4;
      data[o] = r * edge; data[o + 1] = g * edge; data[o + 2] = b * edge; data[o + 3] = 255;
    }
  }
  return {width: side, height: side, frames: 1, data};
}

/** `stacked` (square frames in a column) as `variant` shows it: turned a quarter clockwise, or cleared outside the
 * parts it keeps. The `end` variant is a choice of picture, made before. */
export function applyVariant(stacked, variant) {
  const spec = VARIANTS[variant];
  if (!spec || (!spec.turn && !spec.keep)) return stacked;
  const side = stacked.width, data = new Uint8ClampedArray(stacked.data.length);
  if (spec.turn) {
    for (let f = 0; f < stacked.frames; f++) {
      const at = f * side * side;
      for (let y = 0; y < side; y++) {
        for (let x = 0; x < side; x++) {
          const from = (at + y * side + x) * 4, to = (at + x * side + (side - 1 - y)) * 4;
          data[to] = stacked.data[from]; data[to + 1] = stacked.data[from + 1]; data[to + 2] = stacked.data[from + 2]; data[to + 3] = stacked.data[from + 3];
        }
      }
    }
    return {...stacked, data};
  }
  const rects = spec.keep.map(([c, r, w, h]) => [Math.round(c * side / 16), Math.round(r * side / 16), Math.round((c + w) * side / 16), Math.round((r + h) * side / 16)]);
  for (let f = 0; f < stacked.frames; f++) {
    for (const [x0, y0, x1, y1] of rects) {
      for (let y = y0; y < y1; y++) {
        const from = ((f * side + y) * side + x0) * 4;
        data.set(stacked.data.subarray(from, from + (x1 - x0) * 4), from);
      }
    }
  }
  return {...stacked, data};
}

/** The mean colour of the first frame, as a world draws a cell too small to show its picture: `[r, g, b, a]`, the
 * colour weighted by alpha and the alpha the share of the cell covered. */
export function meanColor(stacked) {
  const n = stacked.width * stacked.width, d = stacked.data;
  let r = 0, g = 0, b = 0, a = 0;
  for (let i = 0; i < n * 4; i += 4) { const w = d[i + 3]; r += d[i] * w; g += d[i + 1] * w; b += d[i + 2] * w; a += w; }
  return a ? [Math.round(r / a), Math.round(g / a), Math.round(b / a), Math.round(a / n)] : [0, 0, 0, 0];
}

/** One block of the build as the palette stores it (`{id, name, data_url, frames, frametime, order?, tint?, mean,
 * source}`). `block` is one of `mapStates`' blocks; `picture` its decoded catalogue picture (the entry's top for an
 * `end` variant), or null for a stand-in. */
export function paletteBlock(block, picture = null) {
  const shown = picture ? (block.variant === 'end' && block.entry?.top ? block.entry.top : block.entry) : null;
  let stacked = shown ? stackFrames(picture, shown) : standInPicture(block.color);
  stacked = applyVariant(stacked, block.variant);
  let url = drawingPNGDataURL(encodeRGBAPNG(stacked.data, stacked.width, stacked.height));
  // A picture too large for the palette (a very fine pack's long animation) is halved until it fits.
  while (url.length > MAX_DATA_URL && stacked.width > 1) {
    const side = Math.max(1, stacked.width >> 1);
    stacked = {...scaleNearest(stacked, side, side * stacked.frames), frames: stacked.frames};
    url = drawingPNGDataURL(encodeRGBAPNG(stacked.data, stacked.width, stacked.height));
  }
  const record = {id: block.id, name: block.name.slice(0, 160), data_url: url, frames: stacked.frames, frametime: 1, mean: meanColor(stacked)};
  if (shown && stacked.frames > 1) {
    record.frametime = Math.max(1, Math.min(65535, Math.round(shown.frametime ?? 1)));
    if (Array.isArray(shown.order) && shown.order.length && shown.order.length <= MAX_FRAMES && shown.order.every(i => Number.isInteger(i) && i >= 0 && i < stacked.frames)) record.order = [...shown.order];
  }
  const tint = shown?.tint && !shown.tint.baked && /^#[0-9a-f]{6}$/i.test(shown.tint.color ?? '') ? shown.tint.color.toLowerCase() : null;
  if (tint) record.tint = tint;
  record.source = shown
    ? {pack: block.entry.pack ?? null, key: block.entry.key, sha256: shown.picture ?? null, ...(block.variant ? {variant: block.variant} : {})}
    : {key: block.key, standIn: true, ...(block.variant ? {variant: block.variant} : {})};
  return record;
}
