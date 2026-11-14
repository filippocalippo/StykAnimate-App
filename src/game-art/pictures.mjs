import {messageError} from '../localized-error.mjs';
import {encodeRGBAPNG} from '../drawing-png.mjs';
import {decodeTGA} from './tga.mjs';
import {gameArtError} from './catalog.mjs';

/** Pictures of game art: decoding what a pack ships, the few pixel operations the catalogue needs, and the set of
 * plain RGBA PNGs a job hands back, each named by the SHA-256 of its bytes. A picture here is
 * `{width, height, data}` with straight (not premultiplied) RGBA in `data`. */

const PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
export const isPNG = bytes => bytes.length >= 24 && PNG_SIGNATURE.every((v, i) => bytes[i] === v);
/** Width and height from a PNG's header, before any decoding. */
export function pngSize(bytes) {
  if (!isPNG(bytes)) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return {width: view.getUint32(16), height: view.getUint32(20)};
}
const tooLarge = maxPixels => messageError(new Error(''), 'errors.gameArt.aPictureIsLargerThanAllowed', {value: maxPixels});

/** The decoder used in a worker: PNG of any kind the browser reads (indexed, grey, 16-bit, interlaced) through its
 * own decoder, TGA through ours. Colour-space conversion and premultiplication are turned off where the platform
 * allows, so the pixels are the file's own. */
export function browserPictureDecoder({maxPixels = 4096 * 4096} = {}) {
  let canvas = null, context = null;
  return async (bytes, name = '') => {
    if (/\.tga$/i.test(name)) return decodeTGA(bytes, {maxPixels});
    const size = pngSize(bytes);
    if (!size) throw messageError(new Error(''), 'errors.gameArt.aPictureCouldNotBeDecoded', {});
    if (!size.width || !size.height || size.width * size.height > maxPixels) throw tooLarge(maxPixels);
    let bitmap;
    try { bitmap = await createImageBitmap(new Blob([bytes], {type: 'image/png'}), {premultiplyAlpha: 'none', colorSpaceConversion: 'none'}); }
    catch { throw messageError(new Error(''), 'errors.gameArt.aPictureCouldNotBeDecoded', {}); }
    try {
      const {width, height} = bitmap;
      if (!canvas) { canvas = new OffscreenCanvas(width, height); context = canvas.getContext('2d', {willReadFrequently: true}); }
      else if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
      context.clearRect(0, 0, width, height);
      context.drawImage(bitmap, 0, 0);
      return {width, height, data: context.getImageData(0, 0, width, height).data};
    } finally { bitmap.close(); }
  };
}

export function crop(picture, x, y, width, height) {
  const out = new Uint8ClampedArray(width * height * 4);
  for (let row = 0; row < height; row++) {
    const sy = y + row; if (sy < 0 || sy >= picture.height) continue;
    const from = Math.max(0, x), to = Math.min(picture.width, x + width);
    if (to > from) out.set(picture.data.subarray((sy * picture.width + from) * 4, (sy * picture.width + to) * 4), (row * width + from - x) * 4);
  }
  return {width, height, data: out};
}
/** Nearest-texel scaling, so pixel art stays sharp (and an HD pack's picture lands on the same grid). */
export function scaleNearest(picture, width, height) {
  if (picture.width === width && picture.height === height) return picture;
  const out = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++) {
    const sy = Math.min(picture.height - 1, Math.floor((y + 0.5) * picture.height / height));
    for (let x = 0; x < width; x++) {
      const sx = Math.min(picture.width - 1, Math.floor((x + 0.5) * picture.width / width)), s = (sy * picture.width + sx) * 4, d = (y * width + x) * 4;
      out[d] = picture.data[s]; out[d + 1] = picture.data[s + 1]; out[d + 2] = picture.data[s + 2]; out[d + 3] = picture.data[s + 3];
    }
  }
  return {width, height, data: out};
}
/** Multiplies the colour channels by an [r, g, b] tint, as the game colours a grey picture. */
export function tinted(picture, [r, g, b]) {
  const data = new Uint8ClampedArray(picture.data);
  for (let i = 0; i < data.length; i += 4) { data[i] = data[i] * r / 255; data[i + 1] = data[i + 1] * g / 255; data[i + 2] = data[i + 2] * b / 255; }
  return {width: picture.width, height: picture.height, data};
}
/** `top` drawn over `base` (same size or scaled to it), straight alpha. */
export function over(base, top) {
  const upper = scaleNearest(top, base.width, base.height), data = new Uint8ClampedArray(base.data);
  for (let i = 0; i < data.length; i += 4) {
    const a = upper.data[i + 3] / 255; if (!a) continue;
    const b = data[i + 3] / 255, outA = a + b * (1 - a);
    for (let c = 0; c < 3; c++) data[i + c] = (upper.data[i + c] * a + data[i + c] * b * (1 - a)) / outA;
    data[i + 3] = outA * 255;
  }
  return {width: base.width, height: base.height, data};
}
/** Opaque, cut out (some texels fully clear) or translucent (some partly clear); and the mean colour of the visible
 * texels, which a world draws for a cell too small to show its picture. */
export function analyse(picture) {
  let clear = false, partial = false, r = 0, g = 0, b = 0, weight = 0;
  const {data} = picture;
  for (let i = 0; i < data.length; i += 4) {
    const a = data[i + 3];
    if (a === 0) { clear = true; continue; }
    if (a < 255) partial = true;
    r += data[i] * a; g += data[i + 1] * a; b += data[i + 2] * a; weight += a;
  }
  const mean = weight ? [r / weight, g / weight, b / weight] : [0, 0, 0];
  return {transparency: partial ? 'translucent' : clear ? 'cutout' : 'opaque', mean};
}

const hex = buffer => Array.from(new Uint8Array(buffer), v => v.toString(16).padStart(2, '0')).join('');
/** The pictures a job hands back: plain RGBA PNGs from the app's own encoder, each once, named by its SHA-256, under
 * a count and a byte budget. */
export class PictureSet {
  constructor({maxPictures = 16384, maxBytes = 256 * 1024 * 1024} = {}) {
    this.maxPictures = maxPictures; this.maxBytes = maxBytes; this.bytes = 0; this.files = new Map();
  }
  async add(picture) {
    const png = encodeRGBAPNG(picture.data, picture.width, picture.height);
    const sha256 = hex(await crypto.subtle.digest('SHA-256', png));
    if (!this.files.has(sha256)) {
      if (this.files.size + 1 > this.maxPictures || this.bytes + png.length > this.maxBytes) throw gameArtError('too-large');
      this.files.set(sha256, png); this.bytes += png.length;
    }
    return sha256;
  }
}
