import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {readdirSync, readFileSync} from 'node:fs';
import path from 'node:path';
import {extractGameArt} from '../src/game-art/extract.mjs';
import {decodeTGA} from '../src/game-art/tga.mjs';
import {createGameArtService} from '../src/game-art/service.mjs';
import {desktopPlatform, webPlatform} from '../src/game-art/platforms.mjs';
import {MemoryBackend, WebGameArtStore, entryName, LIMITS} from '../src/game-art/web-store.mjs';
import {SHA256, blobSha256} from '../src/game-art/sha256.mjs';
import {downloadClient} from '../src/game-art/web-download.mjs';
import {downloadShapes, storedZip} from '../src/game-art/web-shapes.mjs';
import {openZip} from '../src/zip-reader.mjs';
import {decodeDrawingPNGBytes} from '../src/drawing-png.mjs';
import english from '../src/locales/en.mjs';
import {rgbaPNG} from './support/zip-fixture.mjs';
import {COLORS, MOB_COLORS, SKIN_COLORS, javaGame, javaPack, mobShapes, mobShapesFiles} from './support/game-art-fixture.mjs';
import {startGameArtServices} from './support/game-art-services.mjs';
import {decodePNG as decodeGamePNG} from './support/png-decode.mjs';

// The service (src/game-art/service.mjs) against the browser's store over memory (the same code as on IndexedDB, which
// tests/game-art-service.browser.mjs runs), with jobs run in place instead of in a worker, and the made-up archives of
// tests/support/game-art-fixture.mjs. Nothing here comes from the game.
const desktop = createRequire(import.meta.url)('../desktop/game-art-store.cjs');
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const decode = async (bytes, name) => {
  if (/\.tga$/i.test(name)) return decodeTGA(bytes);
  const {width, height, pixels} = await decodeDrawingPNGBytes(bytes);
  return {width, height, data: pixels};
};
/** `runGameArtJob` without a worker: the same job, answered in the worker's shape. */
const inPlace = ({readShapes} = {}) => async (job, {signal, onProgress, base}) => {
  const {catalogue, pictures, shapes} = await extractGameArt(job, {decode, signal, onProgress, base, ...(readShapes ? {readShapes} : {})});
  return {catalogue, pictures: [...pictures].map(([sha, bytes]) => ({sha256: sha, bytes})), shapes: [...shapes].map(([id, model]) => ({id, model}))};
};
const pixel = async (bytes, x = 0, y = 0) => {
  const {width, pixels} = await decodeDrawingPNGBytes(bytes);
  return [...pixels.subarray((y * width + x) * 4, (y * width + x) * 4 + 4)];
};
const failsWith = (promise, code) => assert.rejects(promise, error => {
  assert.equal(error.code, code, error.message);
  assert.ok(Object.hasOwn(english, error.messageKey), error.messageKey);
  return true;
});
const GAME = javaGame(), PACK = javaPack(), SHAPES = mobShapes();

/** A browser platform whose download hands over `GAME` as the game's servers would, counting its calls, and the mob
 * shapes as `shapes` (bytes of an archive the test made; without them GitHub cannot be reached). */
function testPlatform({store = new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null}), download, shapes = null, game = GAME} = {}) {
  const downloads = [];
  const platform = webPlatform({store, download: download ?? (async (request, {signal, onProgress}) => {
    signal?.throwIfAborted();
    if (request.what === 'shapes') {
      if (!shapes) throw Object.assign(new Error('Could not reach api.github.com.'), {code: 'failed'});
      if (request.have === 'v-test') return {skipped: true, version: 'v-test'};
      return {bytes: shapes.slice().buffer, size: shapes.length, sha256: sha256(shapes), version: 'v-test'};
    }
    downloads.push(request);
    onProgress({phase: 'downloading', done: game.length, total: game.length});
    return {bytes: game.slice().buffer, size: game.length, sha256: sha256(game), version: request.version ?? 'test-1', type: 'release'};
  })});
  return {platform, store, downloads};
}
const file = (bytes, name) => new File([bytes], name);

test('the game connects from a download, lists its catalogue and gives its pictures and atlas', async () => {
  const {platform, store} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace()});
  const phases = new Set(), events = [];
  for (const type of ['connected', 'changed']) service.on(type, detail => events.push(type));
  service.on('progress', ({phase}) => phases.add(phase));

  const pack = await service.connect({type: 'download', what: 'client'});
  assert.deepEqual({kind: pack.kind, origin: pack.origin, label: pack.label, version: pack.version, sourceHash: pack.sourceHash},
    {kind: 'game', origin: 'download', label: 'test-1', version: 'test-1', sourceHash: sha256(GAME)});
  assert.deepEqual(events, ['connected', 'changed']);
  for (const phase of ['source', 'reading', 'blocks', 'items', 'atlas', 'storing', 'done']) assert.ok(phases.has(phase), phase);

  const status = await service.status();
  assert.deepEqual(status.packs.map(p => p.id), [pack.id]);
  assert.equal(status.bytes, pack.bytes.total);
  assert.deepEqual(status.limits, {total: LIMITS.total, pack: LIMITS.pack});
  assert.deepEqual(status.can, {installed: false, download: {client: true, shapes: true}, skinByName: false, reveal: false, shapes: true});
  assert.deepEqual(status.mobs, {connected: false, pack: null, version: null, count: 0, current: false});
  assert.deepEqual(await service.sources(), [{type: 'download', what: 'client'}, {type: 'download', what: 'shapes'}, {type: 'file', accept: ['.zip', '.mcpack', '.jar']}]);

  const view = await service.catalogue();
  assert.equal(view, await service.catalogue(), 'the merged view is kept until the store changes');
  const stone = view.get('block/glimmer_stone');
  assert.equal(stone.pack, pack.id);
  assert.deepEqual(await pixel(await service.picture(stone)), COLORS.stone);
  const atlas = await service.atlas(pack.id, {as: 'bytes'});
  assert.equal(atlas.description.count, view.entries.filter(entry => entry.atlas !== undefined).length);
  assert.ok((await decodeDrawingPNGBytes(atlas.bytes)).width === 1024);
  // The catalogue in the store is the job's own, read without opening a picture.
  const stored = JSON.parse(new TextDecoder().decode(await store.readGameArt(pack.id, 'catalog.json')));
  assert.equal(stored.source.sha256, sha256(GAME));
});

test('a pack read over its game takes the game in the store as its base, and the order decides which picture wins', async () => {
  const {platform, downloads, store} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace()});
  const game = await service.connect({type: 'download', what: 'client'});
  const pack = await service.connect({type: 'file', file: file(PACK, 'Bright Pack.zip')}, {onProgress: () => {}});
  assert.deepEqual(downloads.map(request => request.version), [null, 'test-1'], 'the same version is downloaded again as the base');
  assert.deepEqual({kind: pack.kind, origin: pack.origin, label: pack.label, version: pack.version}, {kind: 'pack', origin: 'file', label: 'Bright Pack', version: null});
  const own = JSON.parse(new TextDecoder().decode(await store.readGameArt(pack.id, 'catalog.json')));
  assert.equal(own.source.base, 'test-1', 'the pack was read over the game');
  assert.ok(own.entries.every(entry => !entry.guessed), 'nothing is guessed when the game is known');

  let view = await service.catalogue();
  assert.deepEqual(view.packs.map(p => p.id), [pack.id, game.id]);
  assert.equal(view.get('block/glimmer_stone').pack, pack.id, 'the newest pack is first and wins');
  assert.deepEqual(await pixel(await service.picture(view.get('block/glimmer_stone'))), COLORS.packStone);
  assert.equal(view.get('block/amber_log').pack, game.id, 'what the pack does not change comes from the game');

  const orders = [];
  service.on('order', ({order}) => orders.push(order));
  await service.setOrder([game.id, pack.id]);
  assert.deepEqual(orders, [[game.id, pack.id]]);
  view = await service.catalogue();
  assert.equal(view.get('block/glimmer_stone').pack, game.id);
  assert.deepEqual(await pixel(await service.picture(view.get('block/glimmer_stone'))), COLORS.stone);

  await service.remove(game.id);
  view = await service.catalogue();
  assert.deepEqual(view.packs.map(p => p.id), [pack.id]);
  assert.equal(view.get('block/amber_log'), null);
  assert.deepEqual([...store.backend.stores.files.keys()].filter(key => key.startsWith(`${game.id}/`)), [], 'the removed pack left nothing');
});

test('a pack is read alone, its pictures guessed, when its game cannot be read again', async () => {
  const {platform} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace()});
  await service.connect({type: 'file', file: file(GAME, 'client.jar')});
  const pack = await service.connect({type: 'file', file: file(PACK, 'Bright Pack.zip')});
  const view = await service.catalogue();
  assert.ok(view.entries.filter(entry => entry.pack === pack.id).every(entry => entry.guessed), 'a game picked as a file cannot be picked again by itself');
  const {packs} = await service.status();
  assert.deepEqual(packs.map(p => [p.kind, p.origin, p.label]), [['pack', 'file', 'Bright Pack'], ['game', 'file', 'test-1']]);
});

test('connecting the same source again replaces its pack in its place', async () => {
  const {platform} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace()});
  const first = await service.connect({type: 'download', what: 'client'});
  const pack = await service.connect({type: 'file', file: file(PACK, 'Bright Pack.zip')}, {base: false});
  await service.setOrder([first.id, pack.id]);
  const again = await service.connect({type: 'file', file: file(GAME, 'client.jar')});
  assert.deepEqual((await service.status()).packs.map(p => p.id), [again.id, pack.id]);
  assert.notEqual(again.id, first.id);
});

test('one connection at a time; a cancelled one leaves no pack, no files and no download running', async () => {
  let release, downloadSignal;
  const {platform, store} = testPlatform({download: async (request, {signal}) => {
    downloadSignal = signal;
    await new Promise((resolve, reject) => { release = resolve; signal.addEventListener('abort', () => reject(Object.assign(new Error('stopped'), {code: 'cancelled'})), {once: true}); });
    return {bytes: GAME.slice().buffer, size: GAME.length, sha256: sha256(GAME), version: 'test-1'};
  }});
  const service = createGameArtService({platform, runJob: inPlace()});
  const controller = new AbortController();
  const running = service.connect({type: 'download', what: 'client'}, {signal: controller.signal});
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal((await service.status()).busy, true);
  await failsWith(service.connect({type: 'file', file: file(PACK, 'p.zip')}), 'busy');
  controller.abort();
  await failsWith(running, 'cancelled');
  assert.equal(downloadSignal.aborted, true, 'the download was stopped');
  assert.equal(service.busy, false);

  // Cancelled while the pack is being stored: the store is as it was.
  const storing = new AbortController();
  let wrote = 0;
  const write = store.writePackEntry.bind(store);
  store.writePackEntry = async (...args) => { if (++wrote === 3) storing.abort(); return write(...args); };
  const {platform: other} = testPlatform({store});
  const second = createGameArtService({platform: other, runJob: inPlace()});
  await failsWith(second.connect({type: 'file', file: file(GAME, 'client.jar')}, {signal: storing.signal}), 'cancelled');
  assert.deepEqual((await second.status()).packs, []);
  assert.equal(store.backend.stores.files.size, 0);
  assert.equal(store.backend.stores.writes.size, 0);
  release?.();
});

test('a failure says what went wrong and stores nothing', async () => {
  const {platform, store} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace()});
  await failsWith(service.connect({type: 'file', file: file(new TextEncoder().encode('not an archive'), 'x.zip')}), 'not-a-game-archive');
  await failsWith(service.connect({type: 'installed', version: '1'}), 'not-in-this-build');
  await failsWith(service.connect({type: 'somewhere'}), 'unknown-source');
  await failsWith(service.skinByName('BlockBuilder'), 'not-in-this-build');
  assert.equal(store.backend.stores.files.size, 0);
  // The bytes the platform hashed must be the bytes the worker read.
  const lying = testPlatform({download: async () => ({bytes: GAME.slice().buffer, size: GAME.length, sha256: 'f'.repeat(64), version: 'test-1'})});
  await failsWith(createGameArtService({platform: lying.platform, runJob: inPlace()}).connect({type: 'download', what: 'client'}), 'source-changed');
  assert.equal(lying.store.backend.stores.files.size, 0);
});

test('a job\'s shapes are written into the pack and listed (the seam the shapes reader joins)', async () => {
  // A made-up shape: one box, as the shapes reader will give one.
  const model = {format: 1, parts: [{name: 'body', box: {size: [8, 12, 4], uv: [16, 16]}}]};
  const readShapes = async (archive, {pictures}) => {
    await pictures.add({width: 2, height: 2, data: new Uint8ClampedArray(16).fill(200)});
    return {shapes: [{id: 'test_box', model}, {id: '../bad', model}]};
  };
  const {store} = testPlatform();
  const platform = {...webPlatform({store}), async open() { return {data: new Blob([javaGame()]), size: 1, origin: 'download', expect: 'shapes', version: 'v1.2.3'}; }};
  const service = createGameArtService({platform, runJob: inPlace({readShapes})});
  const pack = await service.connect({type: 'download', what: 'shapes'});
  assert.deepEqual({kind: pack.kind, label: pack.label, counts: pack.counts}, {kind: 'shapes', label: 'v1.2.3', counts: {pictures: 1, shapes: 1}});
  assert.deepEqual(await service.shapes(), [{id: 'test_box', pack: pack.id}]);
  assert.deepEqual(await service.shape({id: 'test_box', pack: pack.id}), model);
  // Without a reader there are no shapes to read.
  const none = createGameArtService({platform, runJob: inPlace()});
  await failsWith(none.connect({type: 'download', what: 'shapes'}), 'not-a-shapes-archive');
});

test('on the desktop the service reads through the bridge in chunks, stores in batches and stops the read when cancelled', async () => {
  const {store} = testPlatform();
  const reads = new Map(), cancelled = [], calls = {single: 0, batch: 0};
  let next = 0;
  const begin = (bytes, extra) => { const token = `t${next++}`; reads.set(token, {bytes, at: 0}); return {token, size: bytes.length, maxChunkBytes: 4096, ...extra}; };
  const bridge = {
    gameArtStatus: () => store.status(), beginPackWrite: o => store.beginPackWrite(o),
    writePackEntry: (...a) => { calls.single++; return store.writePackEntry(...a); }, writePackEntries: (...a) => { calls.batch++; return store.writePackEntries(...a); },
    finishPackWrite: t => store.finishPackWrite(t), cancelPackWrite: t => store.cancelPackWrite(t), readGameArt: (...a) => store.readGameArt(...a),
    setPackOrder: o => store.setPackOrder(o), removePack: id => store.removePack(id),
    findInstalledGame: async () => [{id: 'test-1', type: 'release', size: GAME.length, released: null}],
    beginGameRead: async version => begin(GAME, {version, type: 'release'}),
    beginDownload: async ({kind}) => kind === 'shapes' ? begin(SHAPES, {version: 'v-test'}) : begin(GAME, {version: 'test-1'}),
    pickPack: async () => null,
    async readSourceChunk(token) {
      const read = reads.get(token);
      if (!read) throw new Error('This file is no longer being read.');
      await new Promise(resolve => setTimeout(resolve, 0));
      const bytes = read.bytes.slice(read.at, read.at + 4096); read.at += bytes.length;
      const done = read.at === read.bytes.length;
      return {bytes: bytes.buffer, done, read: read.at, total: read.bytes.length, received: read.bytes.length, ...(done ? {sha256: sha256(read.bytes)} : {})};
    },
    async cancelSourceRead(token) { cancelled.push(token); reads.delete(token); return {cancelled: true}; },
    skinByName: async name => ({name, slim: false}),
  };
  const service = createGameArtService({platform: desktopPlatform(bridge), runJob: inPlace(), decodePicture: decode});
  assert.deepEqual((await service.sources()).map(s => s.type + (s.version ?? s.what ?? '')), ['installedtest-1', 'downloadclient', 'downloadshapes', 'file']);
  const pack = await service.connect({type: 'installed', version: 'test-1'});
  assert.deepEqual({kind: pack.kind, origin: pack.origin, label: pack.label}, {kind: 'game', origin: 'installed', label: 'test-1'});
  assert.deepEqual([pack.mobs.added, pack.mobs.pack.kind, pack.mobs.pack.version], [true, 'shapes', 'v-test'], 'the installed game brings its mobs');
  assert.ok(calls.batch >= 2 && calls.single === 0, 'every file went in a batch');
  const beast = (await service.catalogue()).get('mob/beast');
  assert.deepEqual(await pixel((await service.character(beast, {'query.variant': 1})).picture.bytes, 0, 10), MOB_COLORS.brown);
  // Connected again: the shapes release the store has is not downloaded again; its read is ended at once.
  const again = await service.connect({type: 'installed', version: 'test-1'});
  assert.deepEqual([again.mobs.added, again.mobs.pack.id], [false, pack.mobs.pack.id]);
  assert.equal(cancelled.length, 1);
  assert.equal(await service.connect({type: 'file'}), null, 'a closed dialog connects nothing');
  assert.deepEqual(await service.skinByName('BlockBuilder'), {name: 'BlockBuilder', slim: false});

  const controller = new AbortController(), running = service.connect({type: 'download', what: 'client'}, {mobs: false, signal: controller.signal, onProgress: ({phase, done}) => { if (phase === 'source' && done >= 8192) controller.abort(); }});
  await failsWith(running, 'cancelled');
  assert.equal(cancelled.length, 2, 'the read was ended');
  assert.equal((await service.status()).packs.length, 2);
});

test('the browser store keeps the desktop store\'s names, limits and rules', async () => {
  const names = ['catalog.json', `t/${'a'.repeat(64)}.png`, 'geo/zombie.json', 'geo/zombie.v1.json', 'geo/_x.json', '../catalog.json', 'pack.json', 'index.json',
    `t/${'A'.repeat(64)}.png`, 't/abc.png', 'geo/con.json', 'geo/x..json', 'geo/.x.json', 'geo/a/b.json', 'geo/x.', `geo/${'a'.repeat(129)}.json`, 7, null];
  for (const name of names) assert.deepEqual(entryName(name), desktop.entryName(name), String(name));
  assert.deepEqual(LIMITS, desktop.LIMITS);

  const store = new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null, limits: {pack: 1500, total: 2000}});
  const png = rgbaPNG(4, 4, () => [1, 2, 3, 255]), name = `t/${sha256(png)}.png`;
  const json = value => new TextEncoder().encode(JSON.stringify(value));
  await assert.rejects(store.beginPackWrite({kind: 'game', origin: 'file', label: 'x', sourceHash: '../'}), /description of this game art is not valid/);
  const {token, limits} = await store.beginPackWrite({kind: 'game', origin: 'file', label: 'One', version: '1', sourceHash: 'a'.repeat(64)});
  assert.deepEqual(limits, {pack: 1500, available: 1500});
  await assert.rejects(store.writePackEntry(token, `t/${'0'.repeat(64)}.png`, png), /named by its SHA-256/);
  await assert.rejects(store.writePackEntry(token, name, json({})), /must be a PNG/);
  await assert.rejects(store.writePackEntry(token, 'catalog.json', new TextEncoder().encode('{nope')), /not valid JSON/);
  await assert.rejects(store.writePackEntry(token, 'geo/x.json', json({x: 'y'.repeat(1600)})), /limit for one pack/);
  assert.deepEqual(await store.writePackEntry(token, name, png), {written: true, bytes: png.length});
  assert.deepEqual(await store.writePackEntry(token, name, png), {written: false, bytes: png.length}, 'the same picture is kept once');
  await assert.rejects(store.finishPackWrite(token).then(() => null).catch(error => { throw error; }), /needs a catalogue/);
  assert.equal(store.backend.stores.files.size, 0, 'a write that failed to finish leaves nothing');

  const add = async (sourceHash, label, kind = 'game') => {
    const write = await store.beginPackWrite({kind, origin: 'download', label, version: '1', sourceHash});
    await store.writePackEntry(write.token, name, png);
    await store.writePackEntry(write.token, 'catalog.json', json({entries: []}));
    return store.finishPackWrite(write.token);
  };
  const a = await add('a'.repeat(64), 'A'), b = await add('b'.repeat(64), 'B');
  assert.deepEqual((await store.status()).packs.map(p => p.id), [b.id, a.id]);
  const a2 = await add('a'.repeat(64), 'A again');
  assert.deepEqual((await store.status()).packs.map(p => p.label), ['B', 'A again'], 'the same kind and source replaces in place');
  assert.ok(![...store.backend.stores.files.keys()].some(key => key.startsWith(`${a.id}/`)));
  assert.deepEqual(new Uint8Array(await store.readGameArt(a2.id, name)), png);
  await assert.rejects(store.readGameArt(a2.id, '../index.json'), /not a name the game art store uses/);
  await assert.rejects(store.readGameArt('nope', name), /not in the game art store/);
  store.backend.stores.files.set(`${a2.id}/${name}`, json({damaged: true}).buffer);
  await assert.rejects(store.readGameArt(a2.id, name), /This pack is damaged/);
  await assert.rejects(store.setPackOrder([a2.id]), /name every pack once/);
  assert.deepEqual((await store.setPackOrder([a2.id, b.id])).packs.map(p => p.id), [a2.id, b.id]);
  // The store's total limit counts the packs and the writes under way: two writes of 1000 bytes would pass 2000.
  const big = await store.beginPackWrite({kind: 'pack', origin: 'file', label: 'Big', sourceHash: 'c'.repeat(64)});
  const other = await store.beginPackWrite({kind: 'pack', origin: 'file', label: 'Other', sourceHash: 'd'.repeat(64)});
  assert.ok(big.limits.available < 2000);
  await store.writePackEntry(big.token, 'geo/big.json', json({x: 'y'.repeat(1000)}));
  await assert.rejects(store.writePackEntry(other.token, 'geo/big.json', json({x: 'y'.repeat(1000)})), /limited to 1 MB in all/);
  await assert.rejects(store.beginPackWrite({kind: 'pack', origin: 'file', label: 'Third', sourceHash: 'e'.repeat(64)}), /Wait for the game art being stored/);
  await store.cancelPackWrite(big.token);
  await store.cancelPackWrite(other.token);
  assert.deepEqual((await store.removePack(b.id)).packs.map(p => p.id), [a2.id]);
});

test('the browser store cleans up a closed tab\'s write, checks the room it needs and asks to be kept', async () => {
  let now = 1000;
  const backend = new MemoryBackend(), asked = [];
  const storage = {persisted: async () => false, persist: async () => { asked.push('persist'); return true; }, estimate: async () => ({quota: 10 * 1024 * 1024, usage: 9 * 1024 * 1024})};
  const first = new WebGameArtStore({backend, channel: null, storage, now: () => now});
  const write = await first.beginPackWrite({kind: 'pack', origin: 'file', label: 'Left open', sourceHash: 'e'.repeat(64)});
  const png = rgbaPNG(2, 2, () => [9, 9, 9, 255]);
  await first.writePackEntry(write.token, `t/${sha256(png)}.png`, png);
  await first.flush(first.writes.get(write.token));
  assert.equal(backend.stores.files.size, 1);
  // Another tab opens the store while the write is recent: it stays. Ten minutes later it goes.
  await new WebGameArtStore({backend, channel: null, storage: null, now: () => now}).init();
  assert.equal(backend.stores.files.size, 1);
  now += 11 * 60 * 1000;
  await new WebGameArtStore({backend, channel: null, storage: null, now: () => now}).init();
  assert.equal(backend.stores.files.size, 0);
  assert.equal(backend.stores.writes.size, 0);
  clearTimeout(first.writes.get(write.token).timer);

  await first.prepare(512 * 1024);
  await assert.rejects(first.prepare(3 * 1024 * 1024), error => {
    assert.equal(error.code, 'no-room');
    assert.match(error.message, /needs 3 MB of browser storage, and 1 MB is free/);
    return true;
  });
  assert.deepEqual(asked, ['persist'], 'persistence is asked for once');
});

test('the browser\'s hash of a source matches the platform\'s, whole or in slices', async () => {
  for (const size of [0, 1, 55, 56, 63, 64, 65, 119, 120, 1000, 70000]) {
    const bytes = new Uint8Array(size).map((_, i) => (i * 31 + size) & 255);
    assert.equal(new SHA256().update(bytes).hex(), sha256(bytes), `${size} bytes`);
    const pieces = new SHA256();
    for (let at = 0; at < size; at += 37) pieces.update(bytes.subarray(at, at + 37));
    assert.equal(pieces.hex(), sha256(bytes), `${size} bytes in pieces`);
  }
  const blob = new Blob([new Uint8Array(300000).fill(7)]);
  assert.equal(await blobSha256(blob, {sliceBytes: 65536}), sha256(new Uint8Array(300000).fill(7)));
});

test('the browser downloads the game from fixed hosts, verified, bounded and cancellable', async () => {
  const services = await startGameArtServices({client: GAME});
  try {
    const progress = [];
    const result = await downloadClient({services: services.origin, onProgress: p => progress.push(p.done)});
    assert.deepEqual({size: result.size, version: result.version, sha1: result.sha1, sha256: result.sha256}, {size: GAME.length, version: '9.1', sha1: services.clientSha1, sha256: sha256(GAME)});
    assert.deepEqual(new Uint8Array(result.bytes), new Uint8Array(GAME));
    assert.equal(progress.at(-1), GAME.length);
    assert.ok(services.requests.every(request => ['piston-meta.mojang.com', 'piston-data.mojang.com'].includes(request.host)));
    await assert.rejects(downloadClient({services: services.origin, version: '9.0-wrong'}), /did not match/);
    await assert.rejects(downloadClient({services: services.origin, version: '9.0-elsewhere'}), /not available for download/);
    await assert.rejects(downloadClient({services: 'https://example.com'}), /loopback/);
    services.state.clientMode = 'stall';
    await assert.rejects(downloadClient({services: services.origin, timeouts: {silence: 300}}), /stopped receiving data/);
    services.state.clientMode = 'ok';
    const controller = new AbortController();
    const pending = downloadClient({services: services.origin, signal: controller.signal, onProgress: () => controller.abort()});
    await failsWith(pending, 'cancelled');
  } finally { await services.close(); }
});

test('a change another tab makes reaches this tab\'s view', async () => {
  const backend = new MemoryBackend();
  const here = new WebGameArtStore({backend, storage: null, channel: new BroadcastChannel('game-art-test')});
  const there = new WebGameArtStore({backend, storage: null, channel: new BroadcastChannel('game-art-test')});
  try {
    const service = createGameArtService({platform: testPlatform({store: here}).platform, runJob: inPlace()});
    const pack = await service.connect({type: 'download', what: 'client'});
    assert.equal((await service.catalogue()).get('block/glimmer_stone').pack, pack.id);
    const changed = new Promise(resolve => service.on('changed', resolve));
    await there.removePack(pack.id);
    await changed;
    const view = await service.catalogue();
    assert.deepEqual([view.packs.length, view.get('block/glimmer_stone')], [0, null]);
  } finally { await here.dispose(); await there.dispose(); }
});

// ---- Mobs and characters (docs/GAME-ART.md, "Characters"), with the made-up shapes of game-art-fixture.mjs.

test('mobs connect from the shapes download and are given as characters, in any look a person picks', async () => {
  const {platform} = testPlatform({shapes: SHAPES});
  const service = createGameArtService({platform, runJob: inPlace(), decodePicture: decode});
  const pack = await service.connect({type: 'download', what: 'shapes'});
  assert.deepEqual({kind: pack.kind, label: pack.label, version: pack.version}, {kind: 'shapes', label: 'v-test', version: 'v-test'});
  const view = await service.catalogue();
  const beast = view.get('mob/beast');
  assert.deepEqual([beast.kind, beast.name, beast.category, beast.shape, beast.looks, beast.pack], ['mob', 'Beast', 'Other', 'beast', 'beast.looks', pack.id]);
  assert.equal(view.get('mob/dart'), null, 'what has no spawn egg is not a mob');
  assert.deepEqual(await service.shapes(), [{id: 'beast', pack: pack.id}], 'the looks files are not listed as shapes');
  assert.deepEqual(service.looks(beast).map(choice => [choice.id, choice.kind, choice.default, choice.options.length]),
    [['query.is_baby', 'toggle', 0, 2], ['query.is_saddled', 'toggle', 0, 2], ['query.variant', 'list', 0, 2], ['tint.leather', 'colour', 0, 17]]);
  assert.deepEqual(service.looks(beast)[2].options, [{value: 0, name: 'Grey'}, {value: 1, name: 'Brown'}]);
  assert.deepEqual(service.looks(beast)[3].options[12], {value: 12, name: 'Blue', color: '#3c44aa'});
  assert.deepEqual((await service.status()).mobs, {connected: true, pack: pack.id, version: 'v-test', count: 1, current: true});

  // The default look is read as the store keeps it, its leather undyed.
  const plain = await service.character(beast);
  assert.deepEqual(plain.source, {pack: pack.id, key: 'mob/beast', look: {}, sha256: beast.picture});
  assert.equal(plain.name, 'Beast');
  assert.deepEqual(plain.model.parts.map(part => part.id), ['body', 'head', 'leg'], 'the saddle is hidden');
  assert.deepEqual(plain.model.parts.find(part => part.id === 'leg').rest, [30, 0, 0], 'standing as its animation stands it');
  assert.deepEqual(await pixel(plain.picture.bytes, 0, 10), MOB_COLORS.grey);
  assert.deepEqual(await pixel(plain.picture.bytes, 1, 1), [125, 79, 50, 255], 'the leather multiplied by its undyed colour');
  assert.deepEqual(await pixel(plain.picture.bytes, 40, 1), [250, 220, 40, 255], 'the buckle keeps its own colour, drawn opaque');
  plain.model.parts.length = 0;
  assert.equal((await service.character(beast)).model.parts.length, 3, 'each caller gets its own model');

  // Any other look is made when it is picked: a coat from a TGA, the saddle shown, the leather dyed blue.
  const look = {'query.variant': 1, 'query.is_saddled': 1, 'tint.leather': 12, 'query.not_a_choice': 3};
  const brown = await service.character(beast, look);
  assert.deepEqual(brown.source.look, {'query.is_saddled': 1, 'query.variant': 1, 'tint.leather': 12}, 'only the choices that differ, in order');
  assert.equal(brown.source.sha256, sha256(brown.picture.bytes));
  assert.deepEqual(brown.model.parts.map(part => part.id), ['body', 'head', 'leg', 'saddle']);
  assert.deepEqual(await pixel(brown.picture.bytes, 0, 10), MOB_COLORS.brown);
  assert.deepEqual(await pixel(brown.picture.bytes, 1, 1), [47, 53, 133, 255]);
  assert.equal((await service.character(beast, {'tint.leather': 12, 'query.is_saddled': 1, 'query.variant': 1})).source.sha256, brown.source.sha256, 'the same look is the same picture');
  assert.deepEqual(await pixel((await service.character(beast, {'tint.leather': '#ff0000'})).picture.bytes, 1, 1), [200, 0, 0, 255], 'any colour can be chosen');
  const baby = await service.character(beast, {'query.is_baby': 1});
  assert.deepEqual(baby.model.parts.map(part => part.id), ['body']);
  assert.deepEqual(await pixel(baby.picture.bytes, 1, 1), [180, 180, 180, 255], 'the strap is not drawn on a baby');
  await failsWith(service.character({kind: 'block', key: 'block/x', pack: pack.id}), 'not-a-character');
});

/** A 64 × 64 skin with slim arms: the columns a slim arm leaves unused are clear. */
const slimSkin = () => rgbaPNG(64, 64, (x, y) => (x >= 54 && x < 56 && y >= 20 && y < 32) || (x >= 46 && x < 48 && y >= 52) ? [0, 0, 0, 0] : [90, 60, 30, 255]);

test("a player character from a person's skin, or from the app's own plain skin, with no game art connected", async () => {
  const service = createGameArtService({platform: testPlatform().platform, runJob: inPlace(), decodePicture: decode});
  const plain = await service.playerCharacter();
  assert.deepEqual({kind: plain.source.kind, default: plain.source.default, sha256: plain.source.sha256}, {kind: 'own-skin', default: true, sha256: sha256(plain.picture.bytes)});
  assert.deepEqual([plain.picture.width, plain.picture.height, plain.name], [64, 64, 'Player']);
  assert.equal(plain.model.parts.find(part => part.id === 'rightArm').cubes[0].size[0], 4, 'classic arms');
  const own = await service.playerCharacter(slimSkin());
  assert.deepEqual(own.source, {kind: 'own-skin', sha256: sha256(own.picture.bytes)});
  assert.equal(own.model.parts.find(part => part.id === 'rightArm').cubes[0].size[0], 3, 'slim arms, as the skin shows them');
  assert.equal((await service.playerCharacter(slimSkin(), {arms: 'classic'})).model.parts.find(part => part.id === 'rightArm').cubes[0].size[0], 4);
  await assert.rejects(service.playerCharacter(rgbaPNG(16, 16, () => [1, 2, 3, 255])), error => error.messageKey === 'errors.skins.notASkinSize');
  await assert.rejects(service.playerCharacter(new Uint8Array([1, 2, 3])), error => error.messageKey === 'errors.skins.notAPicture');
});

test("a new player wears the game's default skin when the game is connected, and the app's plain skin when not", async () => {
  const plainSha = (await createGameArtService({platform: testPlatform().platform, runJob: inPlace(), decodePicture: decode}).playerCharacter('plain')).source.sha256;
  // A game read without skins (as by a version of the app before them): the plain skin, and no skins to offer.
  const without = createGameArtService({platform: testPlatform().platform, runJob: inPlace(), decodePicture: decode});
  await without.connect({type: 'download', what: 'client'}, {mobs: false});
  assert.deepEqual(await without.skins(), []);
  assert.deepEqual((await without.playerCharacter()).source, {kind: 'own-skin', sha256: plainSha, default: true});

  const service = createGameArtService({platform: testPlatform({game: javaGame({skins: true})}).platform, runJob: inPlace(), decodePicture: decode});
  await service.connect({type: 'download', what: 'client'}, {mobs: false});
  const skins = await service.skins();
  assert.deepEqual(skins.map(skin => [skin.key, skin.name, skin.arms.join(), skin.default]),
    [['skin/steve', 'Steve', 'classic,slim', true], ['skin/kit', 'Kit', 'slim', false], ['skin/rowan', 'Rowan', 'classic', false]], 'the default first, then by name');
  const arm = made => made.model.parts.find(part => part.id === 'rightArm').cubes[0].size[0];
  const steve = await service.playerCharacter();
  assert.deepEqual([steve.name, arm(steve), steve.source.kind, steve.source.skin, steve.source.sha256 === sha256(steve.picture.bytes)], ['Steve', 4, 'own-skin', 'skin/steve', true]);
  assert.deepEqual(await pixel(steve.picture.bytes, 8, 8), SKIN_COLORS.steve);
  const slim = await service.playerCharacter('default', {arms: 'slim'});
  assert.deepEqual([arm(slim), ...await pixel(slim.picture.bytes, 8, 8)], [3, ...SKIN_COLORS.steveSlim], "slim arms wear the game's slim skin");
  const kit = await service.playerCharacter(skins[1]);
  assert.deepEqual([kit.name, arm(kit), ...await pixel(kit.picture.bytes, 8, 8)], ['Kit', 3, ...SKIN_COLORS.kit], 'a skin the game has for slim arms only is worn with them');
  assert.equal(arm(await service.playerCharacter(skins[1], {arms: 'classic'})), 4, 'and with classic arms when asked');
  assert.equal((await service.playerCharacter('plain')).source.sha256, plainSha, "the app's plain skin is still there");
  await failsWith(service.playerCharacter({key: 'skin/nobody'}), 'not-a-skin');
});

test('items, blocks held as items and interface pictures come out as figures, made once and kept', async () => {
  const service = createGameArtService({platform: testPlatform().platform, runJob: inPlace(), decodePicture: decode});
  const pack = await service.connect({type: 'download', what: 'client'}, {mobs: false});
  const view = await service.catalogue();
  // A sword: held as a tool, at the lower left end of its blade, the node at its tip; it takes its holder's orientation.
  const sword = view.get('item/ruby_sword'), held = await service.item(sword);
  assert.deepEqual(held.source, {pack: pack.id, key: 'item/ruby_sword', sha256: sha256(held.picture.bytes)});
  assert.equal(held.name, sword.name);
  assert.deepEqual([held.model.item, held.model.inherit, held.model.parts.map(part => part.id)], [true, true, ['item', 'tip']]);
  const tip = held.model.parts[1].pivot;
  assert.ok(Math.hypot(tip[0], tip[1]) > 20, `the tip at the far end of the blade (15 texels each way): ${tip}`);
  assert.deepEqual([held.picture.width, held.picture.height], [16, 16], 'the picture cropped to its ink (the diagonal)');
  assert.deepEqual(await pixel(held.picture.bytes, 0, 0), COLORS.sword);
  const again = await service.item(sword);
  assert.equal(again.picture.bytes, held.picture.bytes, 'made once, then kept');
  assert.notEqual(again.model, held.model, 'each caller has a model of its own');
  // A block held as an item: one box, gripped at its middle; an animated one shows its first frame.
  const block = await service.item(view.get('block/glimmer_stone'));
  assert.equal(block.model.parts[0].cubes.length, 1);
  assert.deepEqual(block.model.parts[0].cubes[0].origin, [-8, -8, -0.5]);
  const slime = await service.item(view.get('block/glow_slime'));
  assert.deepEqual([slime.picture.width, slime.picture.height], [16, 16]);
  assert.deepEqual(await pixel(slime.picture.bytes), COLORS.frames[0]);
  // An interface picture: one flat box the size of the picture, standing on the middle of its lower edge; not an item.
  const hotbar = view.entries.find(entry => entry.kind === 'ui' && /hotbar$/.test(entry.key)), flat = await service.sprite(hotbar);
  assert.deepEqual(flat.model.parts.map(part => [part.id, part.cubes.map(cube => [cube.origin, cube.size])]), [['picture', [[[-91, 0, 0], [182, 22, 0]]]]]);
  assert.equal(flat.model.item ?? flat.model.inherit ?? false, false);
  assert.deepEqual([flat.picture.width, flat.picture.height, flat.source.key], [182, 22, hotbar.key]);
  assert.deepEqual(await pixel(flat.picture.bytes, 90, 10), COLORS.hotbar);
  await failsWith(service.item(hotbar), 'not-an-item');
  await failsWith(service.sprite(sword), 'not-a-sprite');
  await failsWith(service.item({kind: 'item', key: 'item/x'}), 'not-an-item');
});

/** Writes a pack of the test's own straight into a store: its catalogue, pictures and shapes. */
async function storePack(store, description, entries, {pictures = [], shapes = []} = {}) {
  const {token} = await store.beginPackWrite(description);
  const files = [...pictures.map(bytes => ({name: `t/${sha256(bytes)}.png`, bytes})), ...shapes.map(([id, model]) => ({name: `geo/${id}.json`, bytes: new TextEncoder().encode(JSON.stringify(model))}))];
  await store.writePackEntries(token, [...files, {name: 'catalog.json', bytes: new TextEncoder().encode(JSON.stringify({version: 1, source: {}, entries, shapes: shapes.map(([id]) => id)}))}]);
  return store.finishPackWrite(token);
}

test('a block the game draws on a mob is added from a connected pack: the snow golem wears its pumpkin', async () => {
  const {platform, store} = testPlatform();
  const service = createGameArtService({platform, runJob: inPlace(), decodePicture: decode});
  // A made-up mob under the snow golem's id: a body and a head, its own 64 × 64 picture.
  const skin = rgbaPNG(64, 64, () => [240, 240, 250, 255]);
  const model = {version: 1, name: 'Snow golem', texture: {w: 64, h: 64}, steps: 8, parts: [
    {id: 'body', name: 'Body', parent: null, pivot: [0, 0, 0], end: [0, 12, 0], cubes: [{origin: [-5, 0, -5], size: [10, 12, 10], uv: [0, 0]}]},
    {id: 'head', name: 'Head', parent: 'body', pivot: [0, 12, 0], end: [0, 20, 0], cubes: [{origin: [-4, 12, -4], size: [8, 8, 8], uv: [0, 24]}]}]};
  const mob = {key: 'mob/snow_golem', kind: 'mob', id: 'snow_golem', name: 'Snow Golem', category: 'Other', picture: sha256(skin), width: 64, height: 64,
    transparency: 'opaque', mean: '#f0f0fa', shape: 'snow_golem', looks: 'snow_golem.looks', choices: []};
  const shapes = await storePack(store, {kind: 'shapes', origin: 'download', label: 'test', version: 'v-test', sourceHash: 'a'.repeat(64)}, [mob], {pictures: [skin], shapes: [['snow_golem', model]]});
  const bare = await service.character((await service.catalogue()).get('mob/snow_golem'));
  assert.deepEqual([bare.model.parts.find(part => part.id === 'head').cubes.length, bare.picture.height, bare.source.blocks], [1, 64, undefined], 'without the blocks\' pictures, as the files have it');
  // The game's blocks: a carved face, a plain side and a top, each a colour of the test's own.
  const face = rgbaPNG(16, 16, () => [250, 120, 0, 255]), side = rgbaPNG(16, 16, () => [200, 100, 0, 255]), top = rgbaPNG(16, 16, () => [90, 160, 40, 255]);
  const block = (id, bytes, extra = {}) => ({key: `block/${id}`, kind: 'block', id, name: id, category: 'Natural', picture: sha256(bytes), width: 16, height: 16, transparency: 'opaque', mean: '#000000', ...extra});
  const game = await storePack(store, {kind: 'game', origin: 'download', label: 'test-1', version: 'test-1', sourceHash: 'b'.repeat(64)},
    [block('carved_pumpkin', face, {top: {picture: sha256(top), width: 16, height: 16}}), block('pumpkin', side)], {pictures: [face, side, top]});
  await service.setOrder([game.id, shapes.id]);
  const dressed = await service.character((await service.catalogue()).get('mob/snow_golem'));
  const head = dressed.model.parts.find(part => part.id === 'head');
  assert.equal(head.cubes.length, 2, 'the pumpkin is a cube of the head, so the head inside never draws over it');
  assert.deepEqual([head.cubes[1].size, head.cubes[1].origin], [[10, 10, 10], [-5, 12, -5]], 'five eighths of a block, centred five texels above the bottom of the head');
  assert.deepEqual(dressed.model.texture, {w: 64, h: 80}, 'a row of block pictures below the mob\'s own');
  assert.deepEqual([await pixel(dressed.picture.bytes, 8, 72), await pixel(dressed.picture.bytes, 24, 72), await pixel(dressed.picture.bytes, 40, 72)],
    [[250, 120, 0, 255], [200, 100, 0, 255], [90, 160, 40, 255]], 'its carved face, its side and its top');
  assert.deepEqual(head.cubes[1].uv.front, {uv: [0, 64], size: [16, 16]});
  assert.deepEqual(dressed.source.blocks.map(entry => entry.key), ['block/carved_pumpkin', 'block/pumpkin'], 'the figure records which blocks it wears');
});

test('connecting the game brings its mobs in one connection; a failure there keeps the game and says what is missing', async () => {
  const {platform} = testPlatform({shapes: SHAPES});
  const service = createGameArtService({platform, runJob: inPlace(), decodePicture: decode});
  const connected = [], updates = [];
  service.on('connected', ({pack}) => connected.push(pack.kind));
  const result = await service.connect({type: 'download', what: 'client'}, {onProgress: update => updates.push(update)});
  assert.equal(result.kind, 'game');
  assert.deepEqual({connected: result.mobs.connected, added: result.mobs.added, kind: result.mobs.pack.kind}, {connected: true, added: true, kind: 'shapes'});
  assert.deepEqual(connected, ['game', 'shapes']);
  const fractions = updates.map(update => update.fraction);
  assert.ok(fractions.every((fraction, i) => fraction >= 0 && fraction <= 1 && (!i || fraction >= fractions[i - 1] - 1e-9)), 'one progress that never goes back');
  assert.equal(fractions.at(-1), 1);
  assert.ok(updates.findIndex(update => update.part === 'mobs') > updates.findLastIndex(update => update.part === 'game' && update.phase !== 'done'), 'the game, then its mobs');
  // Connected again, the release the store has is not read again.
  const again = await service.connect({type: 'download', what: 'client'});
  assert.deepEqual([again.mobs.connected, again.mobs.added, again.mobs.pack.id], [true, false, result.mobs.pack.id]);
  assert.equal((await service.connect({type: 'download', what: 'client'}, {mobs: false})).mobs, undefined);

  // Without GitHub the game is added all the same.
  const offline = testPlatform();
  const other = createGameArtService({platform: offline.platform, runJob: inPlace()});
  const kept = await other.connect({type: 'download', what: 'client'});
  assert.deepEqual({connected: kept.mobs.connected, code: kept.mobs.error.code, cause: kept.mobs.error.cause, key: kept.mobs.error.messageKey},
    {connected: false, code: 'mobs-missing', cause: 'failed', key: 'errors.gameArt.theMobsCouldNotBeAdded'});
  assert.match(kept.mobs.error.message, /was added, but its mobs were not: Could not reach api\.github\.com\. Connect the game again/);
  assert.deepEqual((await other.status()).packs.map(pack => pack.kind), ['game']);
  assert.equal((await other.status()).mobs.connected, false);

  // Stopped while the mobs are read: the game, already whole, stays.
  const controller = new AbortController();
  const slow = testPlatform({download: async (request, {signal}) => {
    if (request.what === 'shapes') { controller.abort(); signal.throwIfAborted(); }
    return {bytes: GAME.slice().buffer, size: GAME.length, sha256: sha256(GAME), version: 'test-1'};
  }});
  const third = createGameArtService({platform: slow.platform, runJob: inPlace()});
  const stopped = await third.connect({type: 'download', what: 'client'}, {signal: controller.signal});
  assert.deepEqual([stopped.kind, stopped.mobs.connected, stopped.mobs.error.cause], ['game', false, 'cancelled']);
  assert.deepEqual((await third.status()).packs.map(pack => pack.kind), ['game']);
  assert.equal(third.busy, false);
});

test("the browser reads the mob shapes from the release's tree, every listing and file checked against git", async () => {
  const repository = [{path: 'README.md', bytes: new TextEncoder().encode('made by a test')},
    ...mobShapesFiles().map(({name, data}) => ({path: name.replace(/^pack\//, 'resource_pack/'), bytes: typeof data === 'string' ? new TextEncoder().encode(data) : data}))];
  const services = await startGameArtServices({repository});
  try {
    const progress = [];
    const result = await downloadShapes({services: services.origin, onProgress: update => progress.push(update)});
    assert.equal(result.version, services.tag);
    assert.ok(services.requests.every(request => ['api.github.com', 'raw.githubusercontent.com'].includes(request.host)));
    const archive = await openZip(new Uint8Array(result.bytes));
    const names = archive.entries.map(entry => entry.name);
    assert.ok(names.includes('resource_pack/entity/beast.entity.json') && names.includes('resource_pack/textures/entity/beast/brown.tga'));
    assert.ok(!names.some(name => /README|manifest|texture_set/.test(name)), 'only what the mobs need');
    assert.equal(progress.at(-1).done, result.files);
    // The archive is read by the shapes job as the release's own would be.
    const {catalogue} = await extractGameArt({source: new Uint8Array(result.bytes), expect: 'shapes'}, {decode});
    assert.deepEqual(catalogue.entries.map(entry => entry.key), ['mob/beast']);
    assert.equal(catalogue.source.sha256, result.sha256);

    assert.deepEqual(await downloadShapes({services: services.origin, have: services.tag}), {skipped: true, version: services.tag});
    services.state.tamper = 'resource_pack/entity/beast.entity.json';
    await assert.rejects(downloadShapes({services: services.origin}), error => error.messageKey === 'desktop.gameArtSources.errors.theDownloadDidNotMatchGitHub');
    services.state.tamper = null;
    services.state.githubApi = 'limited';
    await assert.rejects(downloadShapes({services: services.origin}), error => error.messageKey === 'desktop.gameArtSources.errors.gitHubAsksToWait');
  } finally { await services.close(); }
});

// The game's own sample pack, when a developer has it unpacked (the release folder that holds `resource_pack`): the
// files a shapes download reads, packed as the browser packs them, connected through the service, and every mob taken
// out as a character in its default look and in each look one choice gives. About a minute: it decodes some 600 of
// the game's pictures and makes some 500 looks.
const SAMPLES = process.env.STYK_GAME_ART_SAMPLES;
test("the game's sample pack through the service: every mob in every look (STYK_GAME_ART_SAMPLES)", {skip: SAMPLES ? false : 'STYK_GAME_ART_SAMPLES is not set: the path of an unpacked Mojang/bedrock-samples release'}, async () => {
  const root = path.join(SAMPLES, 'resource_pack'), files = [];
  const walk = (folder, keep) => {
    for (const entry of readdirSync(path.join(root, folder), {withFileTypes: true})) {
      const name = `${folder}/${entry.name}`;
      if (entry.isDirectory()) walk(name, keep); else if (keep(name)) files.push({name: `resource_pack/${name}`, bytes: new Uint8Array(readFileSync(path.join(root, name)))});
    }
  };
  for (const folder of ['entity', 'models', 'render_controllers', 'animations', 'animation_controllers']) walk(folder, name => name.endsWith('.json'));
  walk('textures/entity', name => /\.(png|tga)$/.test(name));
  const archive = storedZip(files.sort((a, b) => a.name < b.name ? -1 : 1));
  const {store} = testPlatform();
  const platform = {...webPlatform({store}), open: async () => ({data: archive, size: archive.length, origin: 'download', expect: 'shapes', version: 'samples'})};
  const readGamePicture = async (bytes, name) => /\.tga$/i.test(name) ? decodeTGA(bytes) : decodeGamePNG(bytes);
  const runJob = async (job, {signal, onProgress}) => {
    const {catalogue, pictures, shapes} = await extractGameArt(job, {decode: readGamePicture, signal, onProgress});
    return {catalogue, pictures: [...pictures].map(([sha, bytes]) => ({sha256: sha, bytes})), shapes: [...shapes].map(([id, model]) => ({id, model}))};
  };
  const service = createGameArtService({platform, runJob, decodePicture: decode});
  const pack = await service.connect({type: 'download', what: 'shapes'});
  const mobs = (await service.catalogue()).entries.filter(entry => entry.kind === 'mob');
  assert.equal(mobs.length, pack.counts.shapes / 2);
  assert.ok(mobs.length >= 90, `${mobs.length} mobs`);
  let looks = 0;
  const characters = new Map();
  for (const entry of mobs) {
    const plain = await service.character(entry);
    characters.set(entry.id, plain);
    assert.ok(plain.model.parts.some(part => part.cubes.length) && plain.picture.width > 0, entry.key);
    for (const choice of service.looks(entry)) for (const option of choice.options) {
      if (option.value === choice.default) continue;
      const made = await service.character(entry, {...choice.requires, [choice.id]: option.value});
      assert.ok(made.model.parts.length && made.picture.width > 0, `${entry.key} ${choice.id}=${option.value}`);
      looks++;
    }
  }
  assert.ok(looks > 400, `${looks} looks`);
  // The fixes the trial asked for: the dragon assembled, the cat's tail joined, the tropical fish coloured.
  assert.ok(characters.get('ender_dragon').model.parts.some(part => part.id === 'neck5'));
  assert.ok(characters.get('cat').model.parts.find(part => part.id === 'tail1').cubes[0].rotation);
  const fish = await decode(characters.get('tropicalfish').picture.bytes);
  let red = 0, blue = 0;
  for (let i = 0; i < fish.data.length; i += 4) if (fish.data[i + 3]) { red += fish.data[i]; blue += fish.data[i + 2]; }
  assert.ok(red > blue * 1.5, 'an orange fish, not an undyed white one');
});
