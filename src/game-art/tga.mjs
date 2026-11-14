import {messageError} from '../localized-error.mjs';

/** A small TGA decoder for the pictures some packs ship as TGA: true-colour images, uncompressed (type 2) or
 * run-length encoded (type 10), 24 or 32 bits a pixel, with either origin. No colour maps, no grey, no 15/16-bit.
 * Returns straight (not premultiplied) RGBA. */
export function decodeTGA(bytes, {maxPixels = 4096 * 4096} = {}) {
  const fail = () => messageError(new Error(''), 'errors.gameArt.theTgaPictureIsNotSupportedOrIsDamaged', {});
  if (!(bytes instanceof Uint8Array) || bytes.length < 18) throw fail();
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const idLength = bytes[0], colorMapType = bytes[1], type = bytes[2];
  const width = view.getUint16(12, true), height = view.getUint16(14, true), depth = bytes[16], descriptor = bytes[17];
  if (colorMapType !== 0 || (type !== 2 && type !== 10) || (depth !== 24 && depth !== 32) || !width || !height) throw fail();
  if (width * height > maxPixels) throw messageError(new Error(''), 'errors.gameArt.aPictureIsLargerThanAllowed', {value: maxPixels});
  const channels = depth / 8, alphaBits = descriptor & 15, rightToLeft = (descriptor & 16) !== 0, topDown = (descriptor & 32) !== 0;
  const useAlpha = channels === 4 && alphaBits > 0, count = width * height, out = new Uint8ClampedArray(count * 4);
  let pos = 18 + idLength, pixel = 0;
  const put = at => {
    const x = pixel % width, row = (pixel / width) | 0, tx = rightToLeft ? width - 1 - x : x, ty = topDown ? row : height - 1 - row, o = (ty * width + tx) * 4;
    out[o] = bytes[at + 2]; out[o + 1] = bytes[at + 1]; out[o + 2] = bytes[at]; out[o + 3] = useAlpha ? bytes[at + 3] : 255;
    pixel++;
  };
  if (type === 2) {
    if (pos + count * channels > bytes.length) throw fail();
    for (; pixel < count;) put(pos + pixel * channels);
  } else {
    while (pixel < count) {
      if (pos >= bytes.length) throw fail();
      const header = bytes[pos++], run = (header & 127) + 1;
      if (pixel + run > count) throw fail();
      if (header & 128) { if (pos + channels > bytes.length) throw fail(); for (let i = 0; i < run; i++) put(pos); pos += channels; }
      else { if (pos + run * channels > bytes.length) throw fail(); for (let i = 0; i < run; i++, pos += channels) put(pos); }
    }
  }
  return {width, height, data: out};
}
