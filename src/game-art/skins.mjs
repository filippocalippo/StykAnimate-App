/** Player skins (docs/GAME-ART.md, Shapes): a decoded picture checked, brought to the current layout and read for
 * its arms, ready to wear on playerShape(). Works with no game art connected. A picture is `{width, height, data}`,
 * straight RGBA, as the picture decoders give it.
 *
 * A skin is 64 × 64, or 64 × 32 in the layout from before the second layer, or a whole multiple of either (a high
 * resolution skin). The old layout has one arm and one leg, which the game mirrors for the left side; that copy is
 * made here the way the game makes it, so a skin is always read in the current layout. */

import {messageError} from '../localized-error.mjs';

export const SKIN_MAX_WIDTH = 1024;

/** Rectangles (in a 64-wide skin) the old layout's left leg and arm are copied from and to, each mirrored left to
 * right: the right leg's and arm's top, bottom and four sides. */
const LEGACY_COPIES = Object.freeze([
  [4, 16, 20, 48, 4, 4], [8, 16, 24, 48, 4, 4], [0, 20, 24, 52, 4, 12], [4, 20, 20, 52, 4, 12], [8, 20, 16, 52, 4, 12], [12, 20, 28, 52, 4, 12],
  [44, 16, 36, 48, 4, 4], [48, 16, 40, 48, 4, 4], [40, 20, 40, 52, 4, 12], [44, 20, 36, 52, 4, 12], [48, 20, 32, 52, 4, 12], [52, 20, 44, 52, 4, 12],
]);
/** The first layer (head, body, arms, legs) is drawn opaque whatever its alpha says, as the game draws it. */
const FIRST_LAYER = Object.freeze([[0, 0, 32, 16], [0, 16, 64, 16], [16, 48, 32, 16]]);
/** The old layout's second-layer area: when nothing in it is clear, it holds no hat and is cleared, as the game does. */
const HAT_AREA = Object.freeze([32, 0, 32, 32]);
/** Columns a slim arm leaves unused at the back of each arm: the right arm's, then the left arm's. */
const SLIM_GAPS = Object.freeze([[54, 20, 2, 12], [46, 52, 2, 12]]);

/** `{picture, arms, legacy, scale}`: the skin in the current layout at its own resolution, 'classic' or 'slim'
 * arms as the file shows them, whether it came in the old layout, and its texels per skin pixel. Throws an error
 * with a message key for a picture that is not a skin. */
export function readSkin(picture) {
  const {width, height, data} = picture ?? {};
  if (!Number.isInteger(width) || !Number.isInteger(height) || !data || data.length !== width * height * 4) throw messageError(new Error('Not a picture'), 'errors.skins.notAPicture');
  const scale = width / 64, legacy = height * 2 === width;
  if (width < 64 || !Number.isInteger(scale) || (height !== width && !legacy)) throw messageError(new Error(`Not a skin: ${width}x${height}`), 'errors.skins.notASkinSize', {width, height});
  if (width > SKIN_MAX_WIDTH) throw messageError(new Error(`Skin too large: ${width}`), 'errors.skins.skinTooLarge', {width, max: SKIN_MAX_WIDTH});
  const out = {width, height: width, data: new Uint8ClampedArray(width * width * 4)};
  out.data.set(data.subarray(0, width * height * 4));
  if (!FIRST_LAYER.slice(0, 2).some(rect => hasInk(out, rect, scale))) throw messageError(new Error('Empty skin'), 'errors.skins.emptySkin');
  const arms = legacy ? 'classic' : slimGaps(out, scale) ? 'slim' : 'classic';
  if (legacy) {
    for (const [fx, fy, tx, ty, w, h] of LEGACY_COPIES) copyMirrored(out, scale, fx, fy, tx, ty, w, h);
    if (!hasClearPixel(out, HAT_AREA, scale)) clearRect(out, HAT_AREA, scale);
  }
  for (const rect of FIRST_LAYER) opaque(out, rect, scale);
  return {picture: out, arms, legacy, scale};
}

/** Whether a skin's arms are slim: the columns a slim arm leaves unused are clear in both arms. */
export function slimGaps(picture, scale = picture.width / 64) {
  let clear = 0, total = 0;
  for (const rect of SLIM_GAPS) eachPixel(picture, rect, scale, offset => { total++; if (picture.data[offset + 3] < 128) clear++; });
  return clear * 10 >= total * 9;
}

function eachPixel(picture, [x, y, w, h], scale, visit) {
  for (let row = y * scale; row < (y + h) * scale; row++) for (let column = x * scale; column < (x + w) * scale; column++) visit((row * picture.width + column) * 4);
}
const hasInk = (picture, rect, scale) => { let ink = false; eachPixel(picture, rect, scale, offset => { if (picture.data[offset + 3]) ink = true; }); return ink; };
const hasClearPixel = (picture, rect, scale) => { let clear = false; eachPixel(picture, rect, scale, offset => { if (picture.data[offset + 3] < 128) clear = true; }); return clear; };
const clearRect = (picture, rect, scale) => eachPixel(picture, rect, scale, offset => { picture.data[offset + 3] = 0; });
const opaque = (picture, rect, scale) => eachPixel(picture, rect, scale, offset => { picture.data[offset + 3] = 255; });
function copyMirrored(picture, scale, fx, fy, tx, ty, w, h) {
  const {data, width} = picture;
  for (let row = 0; row < h * scale; row++) for (let column = 0; column < w * scale; column++) {
    const from = ((fy * scale + row) * width + fx * scale + column) * 4;
    const to = ((ty * scale + row) * width + tx * scale + (w * scale - 1 - column)) * 4;
    data.copyWithin(to, from, from + 4);
  }
}
