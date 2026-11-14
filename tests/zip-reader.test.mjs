import test from 'node:test';
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {randomBytes} from 'node:crypto';
import {openZip, isZip, ZipError} from '../src/zip-reader.mjs';
import {unpackZip} from '../src/sticknodes/decoder/archive.mjs';
import english from '../src/locales/en.mjs';
import {buildZip} from './support/zip-fixture.mjs';

const text = bytes => new TextDecoder().decode(bytes);
const rejectsWith = (promise, code) => assert.rejects(promise, error => {
  assert.ok(error instanceof ZipError, `a ZipError, not ${error?.name}: ${error?.message}`);
  assert.equal(error.code, code);
  assert.ok(Object.hasOwn(english, error.messageKey), `${code} carries an English message key`);
  return true;
});
/** A Blob that records the size of every slice read from it. */
class CountingBlob extends Blob {
  constructor(parts) { super(parts); this.slices = []; }
  slice(start, end) { this.slices.push((end ?? this.size) - (start ?? 0)); return super.slice(start, end); }
}

test('lists the directory and inflates only the entries asked for, from bytes or a Blob', async () => {
  const big = randomBytes(1536 * 1024); // past the size that inflates synchronously: the stream path
  const files = [
    {name: 'a/', data: ''}, {name: 'a/one.txt', data: 'first'}, {name: 'a/two.json', data: '{"n":2}', method: 'store'},
    {name: 'big.bin', data: big}, {name: 'empty.txt', data: ''},
  ];
  const bytes = buildZip(files, {comment: 'made by a test'});
  assert.ok(isZip(bytes));
  for (const source of [bytes, bytes.buffer, new Blob([bytes])]) {
    const archive = await openZip(source);
    assert.deepEqual(archive.entries.map(e => e.name), ['a/one.txt', 'a/two.json', 'big.bin', 'empty.txt'], 'folders are not listed');
    assert.equal(archive.totalBytes, 5 + 7 + big.length);
    assert.equal(archive.has('a/'), false);
    assert.equal(text(await archive.read('a/one.txt')), 'first');
    assert.equal(text(await archive.read(archive.entry('a/two.json'))), '{"n":2}');
    assert.deepEqual(Buffer.from(await archive.read('big.bin')), big);
    assert.equal((await archive.read('empty.txt')).length, 0);
    assert.equal(archive.bytesRead, 5 + 7 + big.length);
  }
  const blob = new CountingBlob([bytes]), archive = await openZip(blob);
  blob.slices.length = 0;
  await archive.read('a/one.txt');
  assert.ok(blob.slices.length === 1 && blob.slices[0] <= 64 * 1024, `reading one small entry reads one window, not the archive (${blob.slices})`);
  await archive.read('a/two.json');
  assert.equal(blob.slices.length, 1, 'its neighbour comes from the same window');
  assert.equal(text(await archive.read('a/two.json')), '{"n":2}');
});

test('reads are bounded by the budgets the caller gives', async () => {
  const bytes = buildZip([{name: 'one', data: 'x'.repeat(1000)}, {name: 'two', data: 'y'.repeat(1000)}, {name: 'three', data: 'z'}]);
  await rejectsWith(openZip(bytes, {maxSourceBytes: 100}), 'ZIP_SIZE');
  await rejectsWith(openZip(bytes, {maxEntries: 2}), 'ZIP_COUNT');
  const perEntry = await openZip(bytes, {maxEntryBytes: 999});
  await rejectsWith(perEntry.read('one'), 'ZIP_ENTRY_LIMIT');
  assert.equal(text(await perEntry.read('three')), 'z', 'a refused entry leaves the archive readable');
  const total = await openZip(bytes, {maxTotalBytes: 1500});
  await total.read('one');
  await rejectsWith(total.read('two'), 'ZIP_OUTPUT_LIMIT');
  await rejectsWith(total.read('missing'), 'ZIP_MISSING');
  await assert.rejects(openZip(bytes, {maxEntries: 0}), RangeError);
});

test('refuses ZIP64, encryption, unsafe and duplicate names, damage and unknown methods', async () => {
  await rejectsWith(openZip(buildZip([{name: 'a', data: 'a'}], {zip64: true})), 'ZIP64');
  await rejectsWith(openZip(buildZip([{name: 'a', data: 'a', flags: 1}])), 'ZIP_ENCRYPTED');
  await rejectsWith(openZip(buildZip([{name: '../escape', data: 'a'}])), 'ZIP_UNSAFE_PATH');
  await rejectsWith(openZip(buildZip([{name: 'a\\b', data: 'a'}])), 'ZIP_UNSAFE_PATH');
  await rejectsWith(openZip(buildZip([{name: 'a', data: 'a'}, {name: 'a', data: 'b'}])), 'ZIP_DUPLICATE');
  await rejectsWith(openZip(new Uint8Array(64)), 'ZIP_DIRECTORY');
  const skipped = await openZip(buildZip([{name: '/abs', data: 'a'}, {name: 'ok', data: 'b'}]), {unsafeNames: 'skip'});
  assert.deepEqual(skipped.entries.map(e => e.name), ['ok']);
  assert.equal(skipped.skipped, 1);
  const damaged = await openZip(buildZip([{name: 'crc', data: 'abc', crc: 1}, {name: 'lzma', method: 'other', code: 14, body: new Uint8Array(4), size: 4}, {name: 'renamed', data: 'abc', localName: 'remaned'}]));
  await rejectsWith(damaged.read('crc'), 'ZIP_INTEGRITY');
  await rejectsWith(damaged.read('lzma'), 'ZIP_METHOD');
  await rejectsWith(damaged.read('renamed'), 'ZIP_NAME_MISMATCH');
  const cancelled = new AbortController(); cancelled.abort();
  await assert.rejects(openZip(buildZip([{name: 'a', data: 'a'}]), {signal: cancelled.signal}), {name: 'AbortError'});
});

test('the Stick Nodes reader keeps its own limits on top of the general reader', async () => {
  const files = await unpackZip(buildZip([{name: 'figure.nodes', data: 'abc'}, {name: 'folder/', data: ''}, {name: 'notes.txt', data: 'hi', method: 'store'}]));
  assert.deepEqual(files.map(f => [f.name, text(f.bytes)]), [['figure.nodes', 'abc'], ['notes.txt', 'hi']]);
  await rejectsWith(unpackZip(buildZip(Array.from({length: 257}, (_, i) => ({name: `f${i}`, data: 'a'})))), 'ZIP_COUNT');
  await rejectsWith(unpackZip(new Uint8Array(33 * 1024 * 1024)), 'ZIP_SIZE');
  await rejectsWith(unpackZip(buildZip([{name: 'a', data: 'x'.repeat(2000)}]), {maxOutputBytes: 1000}), 'ZIP_OUTPUT_LIMIT');
  await assert.rejects(unpackZip(buildZip([]), {maxOutputBytes: 0}), RangeError);
});

// The client archive of the game, read in place when STYK_GAME_ART_JAVA names it (it is never in the repository).
// Listing tens of thousands of entries and reading 2,200 small pictures is what a game-art job does first.
test('lists a real client archive and reads 2,200 of its small pictures', {skip: process.env.STYK_GAME_ART_JAVA ? false : 'set STYK_GAME_ART_JAVA to the path of a Java Edition client archive'}, async () => {
  const file = await readFile(process.env.STYK_GAME_ART_JAVA), blob = new Blob([file]);
  global.gc?.();
  const heapBefore = process.memoryUsage().heapUsed, started = performance.now();
  const archive = await openZip(blob);
  const listed = performance.now();
  const pictures = archive.entries.filter(e => /^assets\/minecraft\/textures\/.+\.png$/.test(e.name)).slice(0, 2200);
  let bytes = 0;
  for (const entry of pictures) bytes += (await archive.read(entry)).length;
  const read = performance.now(), heapAfter = process.memoryUsage().heapUsed;
  console.log(`${archive.entries.length} entries listed in ${(listed - started).toFixed(0)} ms; ${pictures.length} pictures (${(bytes / 1024).toFixed(0)} KB) read in ${(read - listed).toFixed(0)} ms; heap ${((heapAfter - heapBefore) / 1048576).toFixed(1)} MB more`);
  assert.ok(archive.entries.length > 10000);
  assert.equal(pictures.length, 2200);
});
