import {messageError} from '../localized-error.mjs';

/** The game's tag format (NBT), as builds store it (docs/BUILDS.md): big-endian, gzip or zlib wrapped or plain, every
 * tag type. Read under limits the caller gives: the unpacked size, the nesting depth and the number of tags. No length
 * read from a file is trusted: an array or list is allocated only once the bytes it needs are known to be there.
 *
 * Values come back as JavaScript values: a compound is an object without a prototype (so no name can reach one),
 * a list an array, byte to double a number, a long a number (exact up to 2^53, which is all a build's longs need
 * outside block states), a string a string, a byte array a `Uint8Array` view of the unpacked bytes (unsigned), an int
 * array an `Int32Array` and a long array a `LongArray` (its 32-bit halves, little end first, which is how packed
 * block states are read). */

export const NBT_LIMITS = Object.freeze({
  maxBytes: 256 * 1024 * 1024, // unpacked
  maxDepth: 512,
  maxTags: 4 * 1024 * 1024,
});

export const TAG = Object.freeze({end: 0, byte: 1, short: 2, int: 3, long: 4, float: 5, double: 6, byteArray: 7, string: 8, list: 9, compound: 10, intArray: 11, longArray: 12});
/** The fewest bytes one value of each tag type takes in a file (a list's and an array's length, a string's, an
 * empty compound's end), so a count can be checked against the bytes left before anything is allocated. */
const MIN_BYTES = [0, 1, 2, 4, 8, 4, 8, 4, 2, 5, 1, 4, 4];

export class NbtError extends Error {
  constructor(code, offset = 0) { super(code); this.name = 'NbtError'; this.code = code; this.offset = offset; }
}
const MESSAGES = {
  damaged: 'errors.builds.theFileIsDamaged',
  'too-large': 'errors.builds.theBuildUnpacksToMoreThanAllowed',
  'too-deep': 'errors.builds.theFileIsDamaged',
  'too-many-tags': 'errors.builds.theBuildHasMoreDataThanAllowed',
  'not-nbt': 'errors.builds.thisFileIsNotABuild',
  cancelled: 'errors.builds.readingTheBuildWasCancelled',
};
export const nbtError = (code, offset = 0, params = {}) => messageError(new NbtError(code, offset), MESSAGES[code] ?? MESSAGES.damaged, params);

/** A long array: `words[2i]` the low 32 bits of long `i`, `words[2i + 1]` the high ones. Read as one little-endian
 * stream of 32-bit words, its bits are the longs' bits from the lowest up, as packed block states count them. */
export class LongArray {
  constructor(words) { this.words = words; }
  get length() { return this.words.length >>> 1; }
}

/** How the bytes are wrapped: `gzip`, `zlib` or `plain` (a compound tag at the start), else null. */
export function nbtWrapping(bytes) {
  if (bytes.length >= 2 && bytes[0] === 0x1f && bytes[1] === 0x8b) return 'gzip';
  if (bytes.length >= 2 && (bytes[0] & 0x0f) === 8 && ((bytes[0] << 8) | bytes[1]) % 31 === 0) return 'zlib';
  if (bytes.length >= 3 && bytes[0] === TAG.compound) return 'plain';
  return null;
}

/** The unpacked bytes, read through the platform's decompression stream in pieces: stopped as soon as they pass
 * `maxBytes`, or when `signal` is aborted, so a small file that unpacks to gigabytes never does. */
export async function unwrapNbt(bytes, {maxBytes = NBT_LIMITS.maxBytes, signal} = {}) {
  const wrapping = nbtWrapping(bytes);
  if (!wrapping) throw nbtError('not-nbt');
  if (wrapping === 'plain') {
    if (bytes.length > maxBytes) throw nbtError('too-large', 0, {value: maxBytes});
    return bytes;
  }
  const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream(wrapping === 'gzip' ? 'gzip' : 'deflate')).getReader();
  // A gzip file ends with its unpacked size (modulo 2^32): taken as a first guess of the room to make, so the pieces go
  // straight into one buffer instead of being held twice while they are joined. Never trusted past `maxBytes` or past
  // what deflate can expand the file to (1,032 to 1), so a false size cannot make the reader take memory.
  const hint = wrapping === 'gzip' && bytes.length >= 18 ? new DataView(bytes.buffer, bytes.byteOffset + bytes.length - 4, 4).getUint32(0, true) : 0;
  let out = new Uint8Array(Math.min(maxBytes, bytes.length * 1032, Math.max(64 * 1024, hint))), total = 0;
  try {
    for (;;) {
      if (signal?.aborted) throw nbtError('cancelled');
      let step;
      try { step = await reader.read(); } catch { throw nbtError('damaged'); }
      if (step.done) break;
      if (total + step.value.length > maxBytes) throw nbtError('too-large', 0, {value: maxBytes});
      if (total + step.value.length > out.length) {
        const grown = new Uint8Array(Math.min(maxBytes, Math.max(total + step.value.length, out.length * 2)));
        grown.set(out.subarray(0, total));
        out = grown;
      }
      out.set(step.value, total);
      total += step.value.length;
    }
  } finally {
    reader.cancel().catch(() => {});
  }
  return out.subarray(0, total);
}

/** Reads one named root tag from unpacked bytes: `{name, type, value}`. Bytes after the root are allowed (some
 * writers pad), bytes missing are not. */
export function parseNbt(bytes, {maxDepth = NBT_LIMITS.maxDepth, maxTags = NBT_LIMITS.maxTags} = {}) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const end = bytes.length;
  let pos = 0, tags = 0;
  const need = n => { if (n < 0 || pos + n > end) throw nbtError('damaged', pos); };
  const count = n => { tags += n; if (tags > maxTags) throw nbtError('too-many-tags', pos, {value: maxTags}); };
  const u8 = () => { need(1); return bytes[pos++]; };
  const i16 = () => { need(2); const v = view.getInt16(pos); pos += 2; return v; };
  const i32 = () => { need(4); const v = view.getInt32(pos); pos += 4; return v; };
  const length = size => { const n = i32(); if (n < 0) throw nbtError('damaged', pos - 4); need(n * size); return n; };
  const string = () => {
    need(2);
    const n = view.getUint16(pos); pos += 2;
    need(n);
    const s = modifiedUtf8(bytes, pos, n);
    pos += n;
    return s;
  };
  const value = (type, depth) => {
    switch (type) {
      case TAG.byte: need(1); return view.getInt8(pos++);
      case TAG.short: return i16();
      case TAG.int: return i32();
      case TAG.long: { need(8); const hi = view.getInt32(pos), lo = view.getUint32(pos + 4); pos += 8; return hi * 4294967296 + lo; }
      case TAG.float: { need(4); const v = view.getFloat32(pos); pos += 4; return v; }
      case TAG.double: { need(8); const v = view.getFloat64(pos); pos += 8; return v; }
      case TAG.byteArray: { const n = length(1); const v = bytes.subarray(pos, pos + n); pos += n; return v; }
      case TAG.string: return string();
      case TAG.intArray: {
        const n = length(4), out = new Int32Array(n);
        for (let i = 0; i < n; i++, pos += 4) out[i] = view.getInt32(pos);
        return out;
      }
      case TAG.longArray: {
        const n = length(8), words = new Uint32Array(n * 2);
        for (let i = 0; i < n; i++, pos += 8) { words[2 * i + 1] = view.getUint32(pos); words[2 * i] = view.getUint32(pos + 4); }
        return new LongArray(words);
      }
      case TAG.list: {
        if (depth >= maxDepth) throw nbtError('too-deep', pos);
        const inner = u8();
        if (inner > TAG.longArray) throw nbtError('damaged', pos - 1);
        const n = i32();
        if (n <= 0) return [];
        if (inner === TAG.end) throw nbtError('damaged', pos);
        need(n * MIN_BYTES[inner]);
        count(n);
        const out = new Array(n);
        for (let i = 0; i < n; i++) out[i] = value(inner, depth + 1);
        return out;
      }
      case TAG.compound: {
        if (depth >= maxDepth) throw nbtError('too-deep', pos);
        const out = Object.create(null);
        for (;;) {
          const inner = u8();
          if (inner === TAG.end) return out;
          if (inner > TAG.longArray) throw nbtError('damaged', pos - 1);
          count(1);
          const name = string();
          out[name] = value(inner, depth + 1);
        }
      }
      default: throw nbtError('damaged', pos);
    }
  };
  const type = u8();
  if (type !== TAG.compound && type !== TAG.list) throw nbtError('not-nbt');
  count(1);
  const name = string();
  return {name, type, value: value(type, 0)};
}

/** Java's modified UTF-8: one to three bytes a UTF-16 unit (a character beyond the first plane is two units of
 * three bytes each, and NUL is two bytes). A byte sequence that is not well formed becomes U+FFFD. */
function modifiedUtf8(bytes, start, n) {
  let ascii = true;
  for (let i = start; i < start + n; i++) if (bytes[i] >= 0x80) { ascii = false; break; }
  if (ascii) return String.fromCharCode.apply(null, bytes.subarray(start, start + n));
  const units = [];
  for (let i = start, end = start + n; i < end;) {
    const a = bytes[i];
    if (a < 0x80) { units.push(a); i += 1; }
    else if ((a & 0xe0) === 0xc0 && i + 1 < end && (bytes[i + 1] & 0xc0) === 0x80) { units.push(((a & 0x1f) << 6) | (bytes[i + 1] & 0x3f)); i += 2; }
    else if ((a & 0xf0) === 0xe0 && i + 2 < end && (bytes[i + 1] & 0xc0) === 0x80 && (bytes[i + 2] & 0xc0) === 0x80) {
      units.push(((a & 0x0f) << 12) | ((bytes[i + 1] & 0x3f) << 6) | (bytes[i + 2] & 0x3f)); i += 3;
    } else { units.push(0xfffd); i += 1; }
  }
  let out = '';
  for (let i = 0; i < units.length; i += 8192) out += String.fromCharCode.apply(null, units.slice(i, i + 8192));
  return out;
}

/** Unwraps and reads `bytes` (a `Uint8Array`) under `limits` ({@link NBT_LIMITS}). */
export async function readNbt(bytes, {limits = {}, signal} = {}) {
  const {maxBytes, maxDepth, maxTags} = {...NBT_LIMITS, ...limits};
  return parseNbt(await unwrapNbt(bytes, {maxBytes, signal}), {maxDepth, maxTags});
}
