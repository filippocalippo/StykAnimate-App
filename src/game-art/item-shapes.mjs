/** Items as box models (docs/BLOCKS.md, Items; docs/engine/boxes.md, Items): a flat picture (an item, or a block held
 * as a flat tile) becomes a box figure of one thin part, one texel deep, that a person joins to a hand with Join.
 *
 * The part is the picture's ink cut into slabs: each column's runs of texels with ink, side by side columns with the
 * same run joined into one box. Every slab is one texel deep; its front is its piece of the picture, its back the same
 * piece seen from behind (the mirror image a sheet of card shows), and each of its edges the texels at that edge. So an
 * item turned edge-on is a line one texel wide in the colours of its outline, never nothing, and between the front and
 * the edge its sides show the texels they stand at, as a picture cut out of a board one texel thick would. Nothing is
 * shaded. A picture whose ink is one rectangle (a block) is one box. The texture is the picture cropped to its ink.
 *
 * The grip is the model's origin and the part's pivot, so the item turns and swings about the hand that holds it; it
 * is the figure's origin, which a person moves as any figure's. A second part, a node, sits at the tip (the far end
 * of the part's bone, where its handle is). Pure functions on decoded pictures ({width, height, data}, RGBA). */

import {BOX_MODEL_VERSION} from './shapes.mjs';

/** The kinds of picture with a default grip of their own. */
export const ITEM_KINDS = Object.freeze(['tool', 'item', 'block']);
/** The largest picture side an item may have: the engine's texture limit (docs/engine/boxes.md, Limits). */
export const ITEM_MAX_SIDE = 1024;
/** The most slabs an item has: the engine's limit of cubes in one part. */
export const ITEM_MAX_SLABS = 64;

const inked = (picture, x, y) => picture.data[(y * picture.width + x) * 4 + 3] !== 0;

/** The smallest rectangle `[x, y, width, height]` of texels holding every texel with ink; `null` for a picture
 * without ink. */
export function inkBounds(picture) {
  let x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1;
  for (let y = 0; y < picture.height; y++) for (let x = 0; x < picture.width; x++) {
    if (!inked(picture, x, y)) continue;
    x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y);
  }
  return x1 < 0 ? null : [x0, y0, x1 - x0 + 1, y1 - y0 + 1];
}

/** The kind a picture looks like when nothing says: a block when its ink covers nearly all of it (nine texels in
 * ten), else an item. Tools are told by the caller (the game's own model says a picture is held as a tool). */
export function guessKind(picture) {
  let ink = 0;
  for (let i = 3; i < picture.data.length; i += 4) if (picture.data[i] !== 0) ink++;
  return ink >= 0.9 * picture.width * picture.height ? 'block' : 'item';
}

/** Where a picture of `kind` is held by default, in texels of the picture (x right, y down; a texel's centre is at
 * its corner plus a half): a block at the middle of its ink; a tool at the lower left end of its handle (the inked
 * texel nearest the picture's lower left corner, one sixteenth of the picture along the diagonal toward its upper
 * right while that stays on ink: a tool's picture runs from its handle at the lower left to its head at the upper
 * right); any other item at the middle of its ink. `null` for a picture without ink. */
export function defaultGrip(picture, kind) {
  const bounds = inkBounds(picture);
  if (!bounds) return null;
  const [x, y, w, h] = bounds;
  if (kind !== 'tool') return [x + w / 2, y + h / 2];
  let end = null;
  for (let ty = 0; ty < picture.height; ty++) for (let tx = 0; tx < picture.width; tx++) {
    if (!inked(picture, tx, ty)) continue;
    // Lower left first: the largest y − x, then the lowest texel.
    if (!end || ty - tx > end[1] - end[0] || (ty - tx === end[1] - end[0] && ty > end[1])) end = [tx, ty];
  }
  const steps = Math.max(1, Math.round(Math.max(picture.width, picture.height) / 16));
  let [gx, gy] = end;
  for (let step = 0; step < steps && gx + 1 < picture.width && gy > 0 && inked(picture, gx + 1, gy - 1); step++) {
    gx += 1;
    gy -= 1;
  }
  return [gx + 0.5, gy + 0.5];
}

/** Where the part's bone ends, in texels of the picture: for a tool the centre of the inked texel farthest from the
 * grip (its blade's or head's tip); for a block or another item the middle of the top of its ink, straight above. */
function tipOf(picture, kind, grip, bounds) {
  const [x, y, w] = bounds;
  if (kind !== 'tool') return [grip[0], y];
  let far = null, distance = -1;
  for (let ty = 0; ty < picture.height; ty++) for (let tx = 0; tx < picture.width; tx++) {
    if (!inked(picture, tx, ty)) continue;
    const d = (tx + 0.5 - grip[0]) ** 2 + (ty + 0.5 - grip[1]) ** 2;
    if (d > distance) { distance = d; far = [tx + 0.5, ty + 0.5]; }
  }
  return far ?? [x + w / 2, y];
}

/** The slabs of a picture's ink within `bounds` ([x, y, width, height]), as `[x, y, width, height]` in texels of the
 * crop: bands of `band` columns (one column, then two, four… until there are at most `ITEM_MAX_SLABS`), each band's
 * runs of rows where any of its columns has ink, and side by side bands with the same run joined into one. */
export function slabsOf(picture, [x0, y0, w, h]) {
  for (let band = 1; ; band *= 2) {
    const runs = [];
    for (let bx = 0; bx < w; bx += band) {
      const bw = Math.min(band, w - bx);
      const ink = y => { for (let x = bx; x < bx + bw; x++) if (inked(picture, x0 + x, y0 + y)) return true; return false; };
      for (let y = 0; y < h;) {
        if (!ink(y)) { y++; continue; }
        let end = y;
        while (end < h && ink(end)) end++;
        const last = runs.findLast(run => run[0] + run[2] === bx && run[1] === y && run[3] === end - y);
        if (last) last[2] += bw; else runs.push([bx, y, bw, end - y]);
        y = end;
      }
    }
    if (runs.length <= ITEM_MAX_SLABS || band >= w) return runs.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  }
}

/** A box model of the item `picture` ({width, height, data}, RGBA) and the texture it draws: `{model, texture}`.
 * `kind` is 'tool', 'item' or 'block' (absent: `guessKind`), `grip` overrides the default grip ([x, y] in texels of
 * the picture), `name` names it. The model is marked an item (`item`, which the figure list tells items apart by) and
 * inherits: joined to a part of a box figure, it takes that part's orientation (an item in a hand turns with the hand). A picture without ink, or larger than `ITEM_MAX_SIDE`, is
 * refused with a RangeError. */
export function itemShape(picture, {name = 'Item', kind, grip, steps = 8} = {}) {
  if (!picture || !(picture.width > 0) || !(picture.height > 0) || picture.data?.length !== picture.width * picture.height * 4) throw new RangeError('An item picture needs a width, a height and RGBA data');
  if (picture.width > ITEM_MAX_SIDE || picture.height > ITEM_MAX_SIDE) throw new RangeError(`An item picture is at most ${ITEM_MAX_SIDE} texels a side`);
  if (kind !== undefined && !ITEM_KINDS.includes(kind)) throw new RangeError(`Unknown item kind ${kind}`);
  const bounds = inkBounds(picture);
  if (!bounds) throw new RangeError('An item picture has no ink');
  kind ??= guessKind(picture);
  const held = grip ?? defaultGrip(picture, kind);
  const [x0, y0, w, h] = bounds;
  const tip = tipOf(picture, kind, held, bounds);
  // Texels of the picture to the model: x to the character's left (the picture's right), y up, the grip at 0.
  const point = ([x, y]) => [x - held[0], held[1] - y, 0];
  const face = (u, v, width, height) => ({uv: [u, v], size: [width, height]});
  const cubes = slabsOf(picture, bounds).map(([x, y, sw, sh]) => ({
    origin: [x0 + x - held[0], held[1] - (y0 + y + sh), -0.5], size: [sw, sh, 1],
    uv: {
      front: face(x, y, sw, sh),
      // Seen from behind, the picture of a sheet is its mirror image.
      back: face(x + sw, y, -sw, sh),
      right: face(x, y, 1, sh),
      left: face(x + sw - 1, y, 1, sh),
      top: face(x, y, sw, 1),
      bottom: face(x, y + sh - 1, sw, 1),
    },
  }));
  const texture = {width: w, height: h, data: new Uint8ClampedArray(w * h * 4)};
  for (let y = 0; y < h; y++) texture.data.set(picture.data.subarray(((y0 + y) * picture.width + x0) * 4, ((y0 + y) * picture.width + x0 + w) * 4), y * w * 4);
  const end = point(tip);
  return {
    model: {
      version: BOX_MODEL_VERSION, name, texture: {w, h}, steps, item: true, inherit: true,
      parts: [
        {id: 'item', name, parent: null, pivot: [0, 0, 0], end, cubes},
        {id: 'tip', name: 'Tip', parent: 'item', node: true, pivot: end, end, cubes: []},
      ],
    },
    texture,
  };
}

/** Items the game holds as tools, by the words of their ids (the game says so in its item models, which a store does
 * not keep): held at the lower left end of the handle, the bone running to the blade's tip. */
const TOOL_WORDS = /(?:^|_)(?:sword|pickaxe|axe|shovel|hoe|spear|mace|trident|stick|rod|bone|brush)$/;
/** How a catalogue entry is held: a block as a block, an item whose id names a tool as a tool, any other item at the
 * middle of its picture. */
export const heldKind = entry => entry?.kind === 'block' ? 'block' : TOOL_WORDS.test(String(entry?.id ?? '')) ? 'tool' : 'item';

/** A box model of a flat picture that is put on the stage as it is (a heart, the hotbar and its selection): one part,
 * one box the size of the picture and no depth, its front the picture and its back the picture's mirror, standing on
 * the middle of its lower edge (the model's origin). It is not an item and does not inherit a holder's orientation.
 * `{model, texture}`, the texture the picture itself; a picture larger than `ITEM_MAX_SIDE` is refused. */
export function spriteShape(picture, {name = 'Picture', steps = 8} = {}) {
  if (!picture || !(picture.width > 0) || !(picture.height > 0) || picture.data?.length !== picture.width * picture.height * 4) throw new RangeError('A picture needs a width, a height and RGBA data');
  if (picture.width > ITEM_MAX_SIDE || picture.height > ITEM_MAX_SIDE) throw new RangeError(`A picture is at most ${ITEM_MAX_SIDE} texels a side`);
  const {width: w, height: h} = picture;
  const cube = {origin: [-w / 2, 0, 0], size: [w, h, 0], uv: {front: {uv: [0, 0], size: [w, h]}, back: {uv: [w, 0], size: [-w, h]}}};
  return {
    model: {version: BOX_MODEL_VERSION, name, texture: {w, h}, steps,
      parts: [{id: 'picture', name, parent: null, pivot: [0, 0, 0], end: [0, h, 0], cubes: [cube]}]},
    texture: {width: w, height: h, data: new Uint8ClampedArray(picture.data)},
  };
}
