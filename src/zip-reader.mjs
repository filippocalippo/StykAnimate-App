import {messageError} from './localized-error.mjs';
import {inflateRaw} from './zlib-sync.mjs';

/** Restricted ZIP reader (https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT).
 *
 * `openZip` reads only the end record and the central directory of a `Blob` or of bytes; `read` then inflates one
 * entry at a time, only the entries asked for, under budgets the caller gives. A `Blob` source is read in slices, so
 * a 40 MB archive is never held whole: the reader keeps the directory and, while a read runs, one entry's compressed
 * and inflated bytes. Nothing is written anywhere and names are only keys, but they are still checked as paths.
 * ZIP64, multi-disk archives and encryption are refused; entries are stored or deflated. Every error is a `ZipError`
 * with a stable `code` and a message key (docs/LOCALIZATION.md). */

export const ZIP_DEFAULTS = Object.freeze({
  maxSourceBytes: 0xffffffff,      // without ZIP64 no offset can be larger
  maxEntries: 65535,
  maxEntryBytes: 64 * 1024 * 1024, // one inflated entry
  maxTotalBytes: 256 * 1024 * 1024, // every read of this archive together
});
// Entries this small inflate synchronously: a decompression stream costs about a millisecond to set up, which would
// dominate reading thousands of 16-pixel pictures. Larger ones go through the platform's stream.
const SYNC_INFLATE_BYTES = 1024 * 1024;
const EOCD = 0x06054b50, CENTRAL = 0x02014b50, LOCAL = 0x04034b50, ZIP64_LOCATOR = 0x07064b50;
const MAX_COMMENT = 65535;

export class ZipError extends Error {
  constructor(code, offset = 0) { super(code); this.name = 'ZipError'; this.code = code; this.offset = offset; }
}
const MESSAGES = {
  ZIP_SIZE: 'errors.zipReader.archiveIsLargerThanAllowed',
  ZIP_TRUNCATED: 'errors.zipReader.archiveIsTruncated',
  ZIP_DIRECTORY: 'errors.zipReader.archiveDirectoryNotFound',
  ZIP_DIRECTORY_SIZE: 'errors.zipReader.archiveDirectoryIsInconsistent',
  ZIP_MULTIDISK: 'errors.zipReader.multiDiskArchivesAreNotSupported',
  ZIP64: 'errors.zipReader.zip64ArchivesAreNotSupported',
  ZIP_COUNT: 'errors.zipReader.archiveHasTooManyEntries',
  ZIP_ENTRY: 'errors.zipReader.archiveEntryIsDamaged',
  ZIP_UNSAFE_PATH: 'errors.zipReader.archiveEntryHasAnUnsafeName',
  ZIP_DUPLICATE: 'errors.zipReader.archiveHasTwoEntriesWithTheSameName',
  ZIP_ENCRYPTED: 'errors.zipReader.encryptedArchivesAreNotSupported',
  ZIP_METHOD: 'errors.zipReader.entryUsesAnUnsupportedCompressionMethod',
  ZIP_LOCAL_HEADER: 'errors.zipReader.archiveEntryIsDamaged',
  ZIP_MISMATCH: 'errors.zipReader.archiveEntryIsDamaged',
  ZIP_NAME_MISMATCH: 'errors.zipReader.archiveEntryIsDamaged',
  ZIP_OVERLAP: 'errors.zipReader.archiveEntryIsDamaged',
  ZIP_ENTRY_LIMIT: 'errors.zipReader.entryIsLargerThanAllowed',
  ZIP_OUTPUT_LIMIT: 'errors.zipReader.archiveExpandsBeyondItsBudget',
  ZIP_INTEGRITY: 'errors.zipReader.entryFailedItsIntegrityCheck',
  ZIP_MISSING: 'errors.zipReader.entryIsNotInTheArchive',
};
const fail = (code, offset = 0, params = {}) => messageError(new ZipError(code, offset), MESSAGES[code], params);

const CRC_TABLE = Uint32Array.from({length: 256}, (_, n) => { for (let i = 0; i < 8; i++) n = (n & 1) ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n >>> 0; });
export function crc32(input) {
  const bytes = asBytes(input); let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC_TABLE[(c ^ bytes[i]) & 255] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function asBytes(input) {
  if (input instanceof Uint8Array) return input;
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  if (ArrayBuffer.isView(input)) return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  throw new TypeError('Expected a Blob, Uint8Array or ArrayBuffer');
}
/** True when the bytes start like a ZIP archive (a local header or an empty archive's end record). */
export function isZip(input) {
  const b = asBytes(input);
  return b.length >= 4 && b[0] === 80 && b[1] === 75 && ((b[2] === 3 && b[3] === 4) || (b[2] === 5 && b[3] === 6));
}
/** Names are keys, never paths to write; a name that would be unsafe as a path is still refused (or skipped). */
export const unsafeZipName = name => name.includes('\0') || name.startsWith('/') || /^[a-z]:/i.test(name) || name.includes('\\') || name.split('/').includes('..');

// A Blob is read through a few windows of compressed bytes, the least recently used replaced: entries next to each
// other in the archive (a folder of small files) come from one read instead of one each, which is most of the cost
// of reading thousands of them. A job reads from several folders in turn, hence several windows.
const READ_WINDOW = 64 * 1024, READ_WINDOWS = 8;
function sourceOf(input) {
  if (typeof Blob !== 'undefined' && input instanceof Blob) {
    const windows = [];
    const slice = async (start, end) => new Uint8Array(await input.slice(start, end).arrayBuffer());
    return {size: input.size, range: async (start, end) => {
      const at = windows.findIndex(w => start >= w.start && end <= w.start + w.bytes.length);
      if (at >= 0) { const [hit] = windows.splice(at, 1); windows.unshift(hit); return hit.bytes.subarray(start - hit.start, end - hit.start); }
      if (end - start > READ_WINDOW / 2) return slice(start, end);
      const bytes = await slice(start, Math.min(input.size, start + READ_WINDOW));
      windows.unshift({start, bytes}); if (windows.length > READ_WINDOWS) windows.pop();
      return bytes.subarray(0, end - start);
    }};
  }
  const bytes = asBytes(input);
  return {size: bytes.length, range: async (start, end) => bytes.subarray(start, end)};
}
const budget = (value, fallback, name) => {
  const result = value ?? fallback;
  if (!Number.isSafeInteger(result) || result < 1) throw new RangeError(`ZIP budget ${name} must be a positive whole number.`);
  return result;
};

/**
 * Opens an archive by its directory.
 * @param {Blob|Uint8Array|ArrayBuffer} input
 * @param {{maxSourceBytes?:number, maxEntries?:number, maxEntryBytes?:number, maxTotalBytes?:number,
 *   unsafeNames?:'refuse'|'skip', signal?:AbortSignal}} [options] `maxEntries` counts every directory record, folders
 *   included; `maxEntryBytes` bounds one inflated entry and `maxTotalBytes` every read together. With
 *   `unsafeNames: 'skip'` an entry whose name is unsafe as a path is left out (and counted in `skipped`) instead of
 *   refusing the archive.
 */
export async function openZip(input, options = {}) {
  const {signal, unsafeNames = 'refuse'} = options;
  const limits = {
    maxSourceBytes: budget(options.maxSourceBytes, ZIP_DEFAULTS.maxSourceBytes, 'maxSourceBytes'),
    maxEntries: budget(options.maxEntries, ZIP_DEFAULTS.maxEntries, 'maxEntries'),
    maxEntryBytes: budget(options.maxEntryBytes, ZIP_DEFAULTS.maxEntryBytes, 'maxEntryBytes'),
    maxTotalBytes: budget(options.maxTotalBytes, ZIP_DEFAULTS.maxTotalBytes, 'maxTotalBytes'),
  };
  signal?.throwIfAborted();
  const source = sourceOf(input);
  if (source.size > limits.maxSourceBytes) throw fail('ZIP_SIZE', 0, {value: limits.maxSourceBytes});
  if (source.size < 22) throw fail('ZIP_DIRECTORY');
  const tailStart = Math.max(0, source.size - 22 - MAX_COMMENT), tail = await source.range(tailStart, source.size);
  const view = data => new DataView(data.buffer, data.byteOffset, data.byteLength), tv = view(tail);
  let eocd = -1;
  for (let o = tail.length - 22; o >= 0; o--)
    if (tv.getUint32(o, true) === EOCD && o + 22 + tv.getUint16(o + 20, true) === tail.length) { eocd = o; break; }
  if (eocd < 0) throw fail('ZIP_DIRECTORY');
  if (eocd >= 20 && tv.getUint32(eocd - 20, true) === ZIP64_LOCATOR) throw fail('ZIP64', tailStart + eocd - 20);
  if (tv.getUint16(eocd + 4, true) !== 0 || tv.getUint16(eocd + 6, true) !== 0) throw fail('ZIP_MULTIDISK', tailStart + eocd);
  const count = tv.getUint16(eocd + 10, true), size = tv.getUint32(eocd + 12, true), offset = tv.getUint32(eocd + 16, true);
  if (count === 0xffff || size === 0xffffffff || offset === 0xffffffff) throw fail('ZIP64', tailStart + eocd);
  if (count !== tv.getUint16(eocd + 8, true)) throw fail('ZIP_MULTIDISK', tailStart + eocd);
  if (count > limits.maxEntries) throw fail('ZIP_COUNT', tailStart + eocd, {value: limits.maxEntries});
  const directoryEnd = tailStart + eocd;
  if (offset + size > directoryEnd) throw fail('ZIP_DIRECTORY', directoryEnd);
  if (size < count * 46) throw fail('ZIP_DIRECTORY_SIZE', offset);
  signal?.throwIfAborted();
  const directory = offset >= tailStart ? tail.subarray(offset - tailStart, offset - tailStart + size) : await source.range(offset, offset + size);
  const dv = view(directory), names = new TextDecoder('utf-8', {fatal: false}), entries = [], byName = new Map();
  let o = 0, skipped = 0, totalBytes = 0;
  const need = (at, n) => { if (at + n > directory.length) throw fail('ZIP_TRUNCATED', offset + at); };
  for (let i = 0; i < count; i++) {
    need(o, 46);
    if (dv.getUint32(o, true) !== CENTRAL) throw fail('ZIP_ENTRY', offset + o);
    const flags = dv.getUint16(o + 8, true), method = dv.getUint16(o + 10, true), crc = dv.getUint32(o + 16, true);
    const compressedSize = dv.getUint32(o + 20, true), entrySize = dv.getUint32(o + 24, true), nameLength = dv.getUint16(o + 28, true);
    const extraLength = dv.getUint16(o + 30, true), commentLength = dv.getUint16(o + 32, true), disk = dv.getUint16(o + 34, true);
    need(o + 46, nameLength + extraLength + commentLength);
    const localOffset = dv.getUint32(o + 42, true), rawName = directory.subarray(o + 46, o + 46 + nameLength);
    const at = offset + o;
    o += 46 + nameLength + extraLength + commentLength;
    if (compressedSize === 0xffffffff || entrySize === 0xffffffff || localOffset === 0xffffffff) throw fail('ZIP64', at);
    if (disk !== 0) throw fail('ZIP_MULTIDISK', at);
    if (flags & 1) throw fail('ZIP_ENCRYPTED', at);
    if (localOffset >= offset) throw fail('ZIP_OVERLAP', at);
    const name = names.decode(rawName);
    if (unsafeZipName(name)) { if (unsafeNames === 'skip') { skipped++; continue; } throw fail('ZIP_UNSAFE_PATH', at); }
    if (byName.has(name)) throw fail('ZIP_DUPLICATE', at);
    if (name.endsWith('/')) { byName.set(name, null); continue; }
    const entry = Object.freeze({name, size: entrySize, compressedSize, method, crc, localOffset, nameBytes: rawName.slice()});
    byName.set(name, entry); entries.push(entry); totalBytes += entrySize;
  }
  if (o !== size) throw fail('ZIP_DIRECTORY_SIZE', offset + o);
  let bytesRead = 0;

  /** Inflates one entry and checks its size and CRC. The result is the caller's own copy. */
  async function read(entryOrName, {signal: readSignal = signal} = {}) {
    readSignal?.throwIfAborted();
    const entry = typeof entryOrName === 'string' ? byName.get(entryOrName) : entryOrName;
    if (!entry || byName.get(entry.name) !== entry) throw fail('ZIP_MISSING', 0, {name: String(entryOrName?.name ?? entryOrName)});
    if (entry.size > limits.maxEntryBytes) throw fail('ZIP_ENTRY_LIMIT', entry.localOffset, {name: entry.name, value: limits.maxEntryBytes});
    if (bytesRead + entry.size > limits.maxTotalBytes) throw fail('ZIP_OUTPUT_LIMIT', entry.localOffset, {value: limits.maxTotalBytes});
    if (entry.method !== 0 && entry.method !== 8) throw fail('ZIP_METHOD', entry.localOffset, {name: entry.name, method: entry.method});
    // One slice holds the local header, the name, the usual extra field and the data; a longer extra field than
    // that is read again.
    const guess = Math.min(offset, entry.localOffset + 30 + entry.nameBytes.length + 64 + entry.compressedSize);
    let chunk = await source.range(entry.localOffset, guess);
    if (chunk.length < 30) throw fail('ZIP_TRUNCATED', entry.localOffset);
    const lv = view(chunk);
    if (lv.getUint32(0, true) !== LOCAL) throw fail('ZIP_LOCAL_HEADER', entry.localOffset);
    if (lv.getUint16(8, true) !== entry.method || (lv.getUint16(6, true) & 1)) throw fail('ZIP_MISMATCH', entry.localOffset);
    const localNameLength = lv.getUint16(26, true), localExtraLength = lv.getUint16(28, true);
    const dataStart = 30 + localNameLength + localExtraLength;
    if (entry.localOffset + dataStart + entry.compressedSize > offset) throw fail('ZIP_OVERLAP', entry.localOffset);
    const localName = chunk.subarray(30, 30 + localNameLength);
    if (localName.length !== entry.nameBytes.length || localName.some((x, i) => x !== entry.nameBytes[i])) throw fail('ZIP_NAME_MISMATCH', entry.localOffset);
    if (dataStart + entry.compressedSize > chunk.length) chunk = await source.range(entry.localOffset, entry.localOffset + dataStart + entry.compressedSize);
    readSignal?.throwIfAborted();
    const raw = chunk.subarray(dataStart, dataStart + entry.compressedSize);
    let data;
    if (entry.method === 0) {
      if (raw.length !== entry.size) throw fail('ZIP_INTEGRITY', entry.localOffset, {name: entry.name});
      data = raw.slice();
    } else {
      try { data = entry.size <= SYNC_INFLATE_BYTES ? inflateRaw(raw, {expected: entry.size, limit: entry.size}) : await inflateStream(raw, entry.size, readSignal); }
      catch (error) { if (readSignal?.aborted) throw readSignal.reason; throw fail('ZIP_INTEGRITY', entry.localOffset, {name: entry.name}); }
    }
    if (data.length !== entry.size || crc32(data) !== entry.crc) throw fail('ZIP_INTEGRITY', entry.localOffset, {name: entry.name});
    bytesRead += data.length;
    return data;
  }

  return Object.freeze({
    /** Files in directory order (folders are not listed). */
    entries: Object.freeze(entries),
    /** The declared size of every file together. */
    totalBytes,
    /** Entries left out because their names were unsafe (`unsafeNames: 'skip'`). */
    skipped,
    sourceBytes: source.size,
    limits: Object.freeze(limits),
    entry: name => byName.get(name) ?? undefined,
    has: name => Boolean(byName.get(name)),
    read,
    get bytesRead() { return bytesRead; },
  });
}

async function inflateStream(raw, expected, signal) {
  const reader = new Blob([raw]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
  const out = new Uint8Array(expected); let length = 0;
  try {
    for (;;) {
      signal?.throwIfAborted();
      const {done, value} = await reader.read();
      if (done) break;
      if (length + value.length > expected) throw new RangeError('Entry expands beyond its declared size.');
      out.set(value, length); length += value.length;
    }
  } catch (error) { await reader.cancel().catch(() => {}); throw error; }
  finally { reader.releaseLock(); }
  if (length !== expected) throw new RangeError('Entry is shorter than its declared size.');
  return out;
}
