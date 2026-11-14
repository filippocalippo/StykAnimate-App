// A PNG decoder for tests that read real game pictures (STYK_GAME_ART_SAMPLES): every colour type and bit depth, and
// interlacing, as the browser's decoder reads them in the app, with colour profiles ignored as the app asks the
// browser to. The app's own decoders read only what the app itself writes; the extraction worker uses the browser's.
import {inflateSync} from 'node:zlib';

const ADAM7 = [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]];
const CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4};

/** Straight RGBA pixels of a PNG: `{width, height, data}`. */
export function decodePNG(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), idat = [];
  let width = 0, height = 0, depth = 8, type = 6, interlaced = false, palette = null, transparency = null;
  for (let at = 8; at + 8 <= bytes.length;) {
    const length = view.getUint32(at), kind = String.fromCharCode(...bytes.subarray(at + 4, at + 8)), data = bytes.subarray(at + 8, at + 8 + length);
    if (kind === 'IHDR') { width = view.getUint32(at + 8); height = view.getUint32(at + 12); depth = data[8]; type = data[9]; interlaced = data[12] === 1; }
    else if (kind === 'PLTE') palette = data;
    else if (kind === 'tRNS') transparency = data;
    else if (kind === 'IDAT') idat.push(data);
    else if (kind === 'IEND') break;
    at += 12 + length;
  }
  const raw = inflateSync(Buffer.concat(idat)), channels = CHANNELS[type], step = Math.max(1, (channels * depth) >> 3), max = 2 ** depth - 1;
  const out = new Uint8ClampedArray(width * height * 4);
  let offset = 0;
  for (const [x0, y0, dx, dy] of interlaced ? ADAM7 : [[0, 0, 1, 1]]) {
    const columns = Math.ceil((width - x0) / dx), rows = Math.ceil((height - y0) / dy);
    if (columns <= 0 || rows <= 0) continue;
    const stride = Math.ceil(columns * channels * depth / 8);
    let previous = new Uint8Array(stride);
    for (let row = 0; row < rows; row++) {
      const filter = raw[offset++], line = Uint8Array.from(raw.subarray(offset, offset + stride));
      offset += stride;
      for (let i = 0; i < stride; i++) {
        const a = i >= step ? line[i - step] : 0, b = previous[i], c = i >= step ? previous[i - step] : 0;
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        line[i] = (line[i] + [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter]) & 255;
      }
      previous = line;
      const sample = index => depth === 16 ? line[index * 2] : depth === 8 ? line[index] : (line[(index * depth) >> 3] >> (8 - depth - (index * depth) % 8)) & max;
      const wide = index => depth === 16 ? (line[index * 2] << 8) | line[index * 2 + 1] : sample(index);
      const level = value => depth < 8 ? Math.round(value * 255 / max) : value;
      for (let column = 0; column < columns; column++) {
        const o = ((y0 + row * dy) * width + x0 + column * dx) * 4, s = column * channels;
        if (type === 3) { const i = sample(s); out.set([palette[i * 3], palette[i * 3 + 1], palette[i * 3 + 2], transparency && i < transparency.length ? transparency[i] : 255], o); }
        else if (type === 0) { const g = level(sample(s)); out.set([g, g, g, transparency && wide(s) === ((transparency[0] << 8) | transparency[1]) ? 0 : 255], o); }
        else if (type === 4) { const g = level(sample(s)); out.set([g, g, g, level(sample(s + 1))], o); }
        else if (type === 2) {
          const clear = transparency && depth === 16 ? false : transparency && [0, 1, 2].every(k => sample(s + k) === transparency[k * 2 + 1]);
          out.set([sample(s), sample(s + 1), sample(s + 2), clear ? 0 : 255], o);
        } else out.set([sample(s), sample(s + 1), sample(s + 2), sample(s + 3)], o);
      }
    }
  }
  return {width, height, data: out};
}
