import {deflateRawSync, deflateSync} from 'node:zlib';
import {crc32} from '../../src/zip-reader.mjs';

/** ZIP archives and pictures built by tests, so no test needs a file from outside the repository.
 * `buildZip` writes deflated or stored entries and can damage an archive on purpose (a wrong CRC, an encrypted
 * flag, a ZIP64 end record) to check what a reader refuses. */
export function buildZip(files, {comment = '', zip64 = false} = {}) {
  const encoder = new TextEncoder(), locals = [], centrals = [];
  let offset = 0;
  for (const file of files) {
    const name = encoder.encode(file.name), data = typeof file.data === 'string' ? encoder.encode(file.data) : file.data ?? new Uint8Array();
    const method = file.method ?? (file.name.endsWith('/') ? 'store' : 'deflate');
    const body = method === 'deflate' ? new Uint8Array(deflateRawSync(data)) : method === 'store' ? data : file.body;
    const code = method === 'deflate' ? 8 : method === 'store' ? 0 : file.code;
    const crc = file.crc ?? crc32(data), flags = (file.flags ?? 0) | 0x800;
    const local = new Uint8Array(30 + name.length), lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true); lv.setUint16(4, 20, true); lv.setUint16(6, file.localFlags ?? flags, true); lv.setUint16(8, file.localMethod ?? code, true);
    lv.setUint32(14, crc, true); lv.setUint32(18, body.length, true); lv.setUint32(22, data.length, true); lv.setUint16(26, name.length, true);
    local.set(encoder.encode(file.localName ?? file.name).subarray(0, name.length), 30);
    const central = new Uint8Array(46 + name.length), cv = new DataView(central.buffer);
    cv.setUint32(0, 0x02014b50, true); cv.setUint16(4, 20, true); cv.setUint16(6, 20, true); cv.setUint16(8, flags, true); cv.setUint16(10, code, true);
    cv.setUint32(16, crc, true); cv.setUint32(20, body.length, true); cv.setUint32(24, file.size ?? data.length, true); cv.setUint16(28, name.length, true);
    cv.setUint32(42, offset, true); central.set(name, 46);
    locals.push(local, body); centrals.push(central); offset += local.length + body.length;
  }
  const directorySize = centrals.reduce((n, c) => n + c.length, 0), note = encoder.encode(comment);
  const tail = [];
  if (zip64) { const locator = new Uint8Array(20); new DataView(locator.buffer).setUint32(0, 0x07064b50, true); tail.push(locator); }
  const end = new Uint8Array(22 + note.length), ev = new DataView(end.buffer);
  ev.setUint32(0, 0x06054b50, true); ev.setUint16(8, files.length, true); ev.setUint16(10, files.length, true);
  ev.setUint32(12, directorySize, true); ev.setUint32(16, offset, true); ev.setUint16(20, note.length, true); end.set(note, 22);
  return concat([...locals, ...centrals, ...tail, end]);
}
export function concat(parts) {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0)); let at = 0;
  for (const part of parts) { out.set(part, at); at += part.length; }
  return out;
}

const PNG_CRC = data => crc32(data);
const chunk = (type, data) => {
  const out = new Uint8Array(12 + data.length), view = new DataView(out.buffer);
  view.setUint32(0, data.length); out.set(new TextEncoder().encode(type), 4); out.set(data, 8);
  view.setUint32(8 + data.length, PNG_CRC(out.subarray(4, 8 + data.length)));
  return out;
};
/** A PNG of any colour type and bit depth, unfiltered. `samples(x, y)` gives the row's samples for one pixel
 * (one for grey and palette, two for grey and alpha, three for RGB, four for RGBA) at the bit depth. */
export function writePNG({width, height, colorType = 6, bitDepth = 8, samples, palette, transparency}) {
  const channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[colorType], bitsPerPixel = channels * bitDepth, stride = Math.ceil(width * bitsPerPixel / 8);
  const raw = new Uint8Array((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    let bit = 0; const row = (stride + 1) * y + 1;
    for (let x = 0; x < width; x++) for (const sample of samples(x, y)) {
      if (bitDepth === 16) { raw[row + bit / 8] = sample >> 8; raw[row + bit / 8 + 1] = sample & 255; }
      else if (bitDepth === 8) raw[row + bit / 8] = sample;
      else raw[row + (bit >> 3)] |= sample << (8 - bitDepth - (bit & 7));
      bit += bitDepth;
    }
  }
  const header = new Uint8Array(13), hv = new DataView(header.buffer);
  hv.setUint32(0, width); hv.setUint32(4, height); header[8] = bitDepth; header[9] = colorType;
  const parts = [new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header)];
  if (palette) parts.push(chunk('PLTE', Uint8Array.from(palette.flatMap(c => c.slice(0, 3)))));
  if (transparency) parts.push(chunk('tRNS', Uint8Array.from(transparency)));
  parts.push(chunk('IDAT', new Uint8Array(deflateSync(raw))), chunk('IEND', new Uint8Array()));
  return concat(parts);
}
/** An 8-bit RGBA PNG filled by `color(x, y) → [r, g, b, a]`. */
export const rgbaPNG = (width, height, color) => writePNG({width, height, samples: color});

/** A TGA: `type` 2 (uncompressed) or 10 (run-length), 24 or 32 bits, rows from the bottom unless `topDown`. */
export function writeTGA({width, height, depth = 32, type = 2, topDown = false, rightToLeft = false, color}) {
  const channels = depth / 8, header = new Uint8Array(18), view = new DataView(header.buffer);
  header[2] = type; view.setUint16(12, width, true); view.setUint16(14, height, true); header[16] = depth;
  header[17] = (depth === 32 ? 8 : 0) | (rightToLeft ? 16 : 0) | (topDown ? 32 : 0);
  const pixels = [];
  for (let row = 0; row < height; row++) for (let column = 0; column < width; column++) {
    const x = rightToLeft ? width - 1 - column : column, y = topDown ? row : height - 1 - row, [r, g, b, a = 255] = color(x, y);
    pixels.push(channels === 4 ? [b, g, r, a] : [b, g, r]);
  }
  const body = [];
  if (type === 2) for (const pixel of pixels) body.push(...pixel);
  else for (let i = 0; i < pixels.length;) {
    let run = 1; while (i + run < pixels.length && run < 128 && pixels[i + run].join() === pixels[i].join()) run++;
    if (run > 1) { body.push(128 | (run - 1), ...pixels[i]); i += run; continue; }
    let raw = 1; while (i + raw < pixels.length && raw < 128 && pixels[i + raw].join() !== pixels[i + raw - 1].join()) raw++;
    body.push(raw - 1); for (let k = 0; k < raw; k++) body.push(...pixels[i + k]); i += raw;
  }
  return concat([header, Uint8Array.from(body)]);
}
