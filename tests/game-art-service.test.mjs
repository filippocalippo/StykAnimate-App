import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {createRequire} from 'node:module';
import {extractGameArt} from '../src/game-art/extract.mjs';
import {decodeTGA} from '../src/game-art/tga.mjs';
import {createGameArtService} from '../src/game-art/service.mjs';
import {desktopPlatform, webPlatform} from '../src/game-art/platforms.mjs';
import {MemoryBackend, WebGameArtStore, entryName, LIMITS} from '../src/game-art/web-store.mjs';
import {SHA256, blobSha256} from '../src/game-art/sha256.mjs';
import {downloadClient} from '../src/game-art/web-download.mjs';
import {decodeDrawingPNGBytes} from '../src/drawing-png.mjs';
import english from '../src/locales/en.mjs';
import {rgbaPNG} from './support/zip-fixture.mjs';
import {COLORS, javaGame, javaPack} from './support/game-art-fixture.mjs';
import {startGameArtServices} from './support/game-art-services.mjs';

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
const GAME = javaGame(), PACK = javaPack();

/** A browser platform whose download hands over `GAME` as the game's servers would, counting its calls, and the mob
 * shapes as `shapes` (bytes of an archive the test made; without them GitHub cannot be reached). */
function testPlatform({store = new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null}), download, shapes = null} = {}) {
  const downloads = [];
  const platform = webPlatform({store, download: download ?? (async (request, {signal, onProgress}) => {
    signal?.throwIfAborted();
    if (request.what === 'shapes') {
      if (!shapes) throw Object.assign(new Error('Could not reach api.github.com.'), {code: 'failed'});
      if (request.have === 'v-test') return {skipped: true, version: 'v-test'};
      return {bytes: shapes.slice().buffer, size: shapes.length, sha256: sha256(shapes), version: 'v-test'};
    }
    downloads.push(request);
    onProgress({phase: 'downloading', done: GAME.length, total: GAME.length});
    return {bytes: GAME.slice().buffer, size: GAME.length, sha256: sha256(GAME), version: request.version ?? 'test-1', type: 'release'};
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

test('on the desktop the service reads through the bridge in chunks and stops the read when cancelled', async () => {
  const {store} = testPlatform();
  const reads = new Map(), cancelled = [];
  let next = 0;
  const begin = (bytes, extra) => { const token = `t${next++}`; reads.set(token, {bytes, at: 0}); return {token, size: bytes.length, maxChunkBytes: 4096, ...extra}; };
  const bridge = {
    gameArtStatus: () => store.status(), beginPackWrite: o => store.beginPackWrite(o), writePackEntry: (...a) => store.writePackEntry(...a),
    finishPackWrite: t => store.finishPackWrite(t), cancelPackWrite: t => store.cancelPackWrite(t), readGameArt: (...a) => store.readGameArt(...a),
    setPackOrder: o => store.setPackOrder(o), removePack: id => store.removePack(id),
    findInstalledGame: async () => [{id: 'test-1', type: 'release', size: GAME.length, released: null}],
    beginGameRead: async version => begin(GAME, {version, type: 'release'}),
    beginDownload: async () => begin(GAME, {version: 'test-1'}),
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
  const service = createGameArtService({platform: desktopPlatform(bridge), runJob: inPlace()});
  assert.deepEqual((await service.sources()).map(s => s.type + (s.version ?? s.what ?? '')), ['installedtest-1', 'downloadclient', 'downloadshapes', 'file']);
  const pack = await service.connect({type: 'installed', version: 'test-1'}, {mobs: false});
  assert.deepEqual({kind: pack.kind, origin: pack.origin, label: pack.label}, {kind: 'game', origin: 'installed', label: 'test-1'});
  assert.equal(await service.connect({type: 'file'}), null, 'a closed dialog connects nothing');
  assert.deepEqual(await service.skinByName('BlockBuilder'), {name: 'BlockBuilder', slim: false});

  const controller = new AbortController(), running = service.connect({type: 'download', what: 'client'}, {mobs: false, signal: controller.signal, onProgress: ({phase, done}) => { if (phase === 'source' && done >= 8192) controller.abort(); }});
  await failsWith(running, 'cancelled');
  assert.equal(cancelled.length, 1, 'the read was ended');
  assert.equal((await service.status()).packs.length, 1);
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
