import {LIMITS} from './decoder.mjs';
import {crc32, isZip, openZip, ZipError} from '../../zip-reader.mjs';
import {messageError} from '../../localized-error.mjs';

export {crc32, isZip};
const MAX_OUTPUT_BYTES = 64 * 1024 * 1024;
/** Every file of a Stick Nodes ZIP, under the decoder's own limits: 32 MiB in, 256 entries and an expanded budget
 * checked against the directory before anything is inflated. No files are written; names and CRCs are checked. */
export async function unpackZip(input, {signal, maxOutputBytes = MAX_OUTPUT_BYTES} = {}) {
  signal?.throwIfAborted();
  if (!Number.isSafeInteger(maxOutputBytes) || maxOutputBytes < 1 || maxOutputBytes > MAX_OUTPUT_BYTES) throw new RangeError('Archive output budget must be in 1..67108864 bytes.');
  const archive = await openZip(input, {signal, maxSourceBytes: LIMITS.inputBytes, maxEntries: LIMITS.archiveEntries, maxEntryBytes: maxOutputBytes, maxTotalBytes: maxOutputBytes});
  if (archive.totalBytes > maxOutputBytes) throw messageError(new ZipError('ZIP_OUTPUT_LIMIT'), 'errors.zipReader.archiveExpandsBeyondItsBudget', {value: maxOutputBytes});
  const files = [];
  for (const entry of archive.entries) files.push({name: entry.name, bytes: await archive.read(entry, {signal}), compressedBytes: entry.compressedSize});
  return files;
}
