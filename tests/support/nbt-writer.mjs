import {deflateSync, gzipSync} from 'node:zlib';

/** A small writer of the game's tag format (NBT, big-endian) for tests that make their own builds. A value is tagged
 * with its type: `nbt.int(3)`, `nbt.list(TAG.string, [...])`, `nbt.compound({name: value, …})`. Nothing here comes
 * from the game: the tests choose every block name and shape. */

export const TAG = Object.freeze({end: 0, byte: 1, short: 2, int: 3, long: 4, float: 5, double: 6, byteArray: 7, string: 8, list: 9, compound: 10, intArray: 11, longArray: 12});
const tagged = type => value => ({type, value});
export const nbt = {
  byte: tagged(TAG.byte), short: tagged(TAG.short), int: tagged(TAG.int), long: tagged(TAG.long), float: tagged(TAG.float), double: tagged(TAG.double),
  byteArray: tagged(TAG.byteArray), string: tagged(TAG.string), intArray: tagged(TAG.intArray),
  /** Longs as BigInts, or as `{words}` (a Uint32Array of 32-bit halves, low first, as packed block states are built). */
  longArray: tagged(TAG.longArray),
  list: (inner, items) => ({type: TAG.list, inner, value: items}),
  compound: tagged(TAG.compound),
};

class Out {
  constructor() { this.chunks = []; this.size = 0; }
  bytes(b) { this.chunks.push(b); this.size += b.length; }
  u8(v) { this.bytes(Uint8Array.of(v & 255)); }
  fixed(n, fill) { const b = new Uint8Array(n); fill(new DataView(b.buffer)); this.bytes(b); }
  string(s) {
    const units = Buffer.from(s, 'utf8');
    this.fixed(2, v => v.setUint16(0, units.length));
    this.bytes(units);
  }
  join() { const out = new Uint8Array(this.size); let at = 0; for (const c of this.chunks) { out.set(c, at); at += c.length; } return out; }
}

function payload(out, {type, value, inner}) {
  switch (type) {
    case TAG.byte: return out.fixed(1, v => v.setInt8(0, value));
    case TAG.short: return out.fixed(2, v => v.setInt16(0, value));
    case TAG.int: return out.fixed(4, v => v.setInt32(0, value));
    case TAG.long: return out.fixed(8, v => v.setBigInt64(0, BigInt(value)));
    case TAG.float: return out.fixed(4, v => v.setFloat32(0, value));
    case TAG.double: return out.fixed(8, v => v.setFloat64(0, value));
    case TAG.byteArray: out.fixed(4, v => v.setInt32(0, value.length)); return out.bytes(Uint8Array.from(value));
    case TAG.string: return out.string(value);
    case TAG.intArray: return out.fixed(4 + value.length * 4, v => { v.setInt32(0, value.length); value.forEach((n, i) => v.setInt32(4 + i * 4, n)); });
    case TAG.longArray: {
      if (value?.words) {
        const n = value.words.length / 2;
        return out.fixed(4 + n * 8, v => { v.setInt32(0, n); for (let i = 0; i < n; i++) { v.setUint32(4 + i * 8, value.words[2 * i + 1]); v.setUint32(8 + i * 8, value.words[2 * i]); } });
      }
      return out.fixed(4 + value.length * 8, v => { v.setInt32(0, value.length); value.forEach((n, i) => v.setBigInt64(4 + i * 8, BigInt(n))); });
    }
    case TAG.list:
      out.u8(value.length ? inner : TAG.end);
      out.fixed(4, v => v.setInt32(0, value.length));
      for (const item of value) payload(out, {...(typeof item === 'object' && 'type' in item ? item : {type: inner, value: item})});
      return;
    case TAG.compound:
      for (const [name, child] of Object.entries(value)) {
        if (child === undefined) continue;
        out.u8(child.type);
        out.string(name);
        payload(out, child);
      }
      return out.u8(TAG.end);
    default: throw new Error(`unknown tag ${type}`);
  }
}

/** The bytes of a root compound `value` (`nbt.compound(…)`, or a plain object of tagged values), named `name`, then
 * wrapped: `gzip` (as the game and most tools save), `zlib` or `plain`. */
export function writeNbt(value, {name = '', wrap = 'gzip'} = {}) {
  const root = value?.type === TAG.compound ? value : nbt.compound(value);
  const out = new Out();
  out.u8(TAG.compound);
  out.string(name);
  payload(out, root);
  const bytes = out.join();
  if (wrap === 'gzip') return new Uint8Array(gzipSync(bytes));
  if (wrap === 'zlib') return new Uint8Array(deflateSync(bytes));
  return bytes;
}
