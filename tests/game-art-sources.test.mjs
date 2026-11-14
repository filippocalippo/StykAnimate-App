// Where the desktop's game art comes from (desktop/game-art-sources.cjs, docs/GAME-ART.md, "Desktop"), against a stand-in
// for every host on loopback (tests/support/game-art-services.mjs) and an installed game the test makes: downloads are
// checked against the size and hash the services state, redirects to other hosts are refused, a stalled download
// stops, a broken one continues where it stopped, the installed game is listed without paths, and a skin is looked up
// by name. No byte of the game is involved.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, mkdir, readdir, rm, writeFile, utimes } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import sourcesModule from '../desktop/game-art-sources.cjs';
import { madeBytes, startGameArtServices } from './support/game-art-services.mjs';

const { GameArtSources, defaultGameDirs, servicesFrom, PINNED_SHAPES } = sourcesModule;
const key = error => error?.messageKey;
const errors = name => error => key(error) === `desktop.gameArtSources.errors.${name}`;
const sha = (algorithm, bytes) => createHash(algorithm).update(bytes).digest('hex');
const CHUNK = 64 * 1024;

let services;
test.before(async () => { services = await startGameArtServices(); });
test.after(() => services.close());

async function scratch(t) {
  const root = await mkdtemp(path.join(os.tmpdir(), 'styk-game-art-sources-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  return root;
}

function sources(root, options = {}) {
  return new GameArtSources({ downloads: path.join(root, 'downloads'), services: services.origin, chunkBytes: CHUNK, timeouts: { answer: 2000, silence: 400 }, ...options });
}

/** Reads a source to its end the way the page does, one acknowledged chunk at a time. */
async function readAll(source, token) {
  const parts = [], replies = [];
  for (;;) {
    const reply = await source.readSourceChunk(token);
    parts.push(Buffer.from(reply.bytes)); replies.push(reply);
    if (reply.done) return { bytes: Buffer.concat(parts), replies };
  }
}

const reset = () => { Object.assign(services.state, { clientMode: 'ok', githubApi: 'ok', shapesRedirect: null, profiles: 'ok', dropped: false }); services.requests.length = 0; };

test('only a loopback server can stand in for the game services', () => {
  assert.equal(servicesFrom(undefined), null);
  assert.equal(servicesFrom('http://127.0.0.1:9/x'), 'http://127.0.0.1:9');
  for (const bad of ['https://127.0.0.1:9', 'http://example.com', 'http://user:pw@127.0.0.1:9', 'http://10.0.0.1'])
    assert.throws(() => servicesFrom(bad), errors('theGameServicesCanOnlyBeReplacedByALoopbackServer'));
});

test('the standard launcher folders are where the game is looked for', () => {
  assert.deepEqual(defaultGameDirs({ platform: 'win32', appData: 'C:\\Users\\a\\AppData\\Roaming', home: 'C:\\Users\\a' }), [path.join('C:\\Users\\a\\AppData\\Roaming', '.minecraft')]);
  assert.deepEqual(defaultGameDirs({ platform: 'linux', home: '/home/a' }), [path.join('/home/a', '.minecraft'), path.join('/home/a', '.var', 'app', 'com.mojang.Minecraft', '.minecraft')]);
  assert.deepEqual(defaultGameDirs({ platform: 'linux', home: '/home/a', override: '/tmp/game' }), [path.resolve('/tmp/game')]);
});

test('the client downloads from the stated host, is checked against its SHA-1 and size, and reaches the page in chunks', async t => {
  reset();
  const root = await scratch(t), source = sources(root);
  const started = await source.beginDownload({ kind: 'client' });
  assert.equal(started.version, '9.1'); assert.equal(started.size, services.client.length); assert.equal(started.sha1, services.clientSha1); assert.equal(started.resumedFrom, 0);
  const { bytes, replies } = await readAll(source, started.token);
  assert.ok(bytes.equals(services.client));
  assert.ok(replies.length > 1 && replies.every(reply => reply.bytes.byteLength <= CHUNK), 'the bytes arrive in bounded chunks');
  assert.ok(replies.every((reply, i) => reply.read === Math.min(services.client.length, CHUNK * (i + 1)) && reply.total === services.client.length && reply.received >= reply.read));
  assert.equal(replies.at(-1).sha256, services.clientSha256);
  assert.deepEqual(services.requests.map(request => request.host), ['piston-meta.mojang.com', 'piston-meta.mojang.com', 'piston-data.mojang.com']);
  assert.ok(services.requests.every(request => request.userAgent === 'StykAnimate'), 'only a generic client name is sent');
  assert.deepEqual(await readdir(path.join(root, 'downloads')), [], 'a download read to its end is not kept');
  await assert.rejects(source.readSourceChunk(started.token), errors('thisReadIsNoLongerActive'));
});

test('a download whose hash does not match never completes, and nothing of it is kept', async t => {
  reset();
  const root = await scratch(t), source = sources(root);
  const started = await source.beginDownload({ kind: 'client', version: '9.0-wrong' });
  await assert.rejects(readAll(source, started.token), errors('theDownloadDidNotMatch'));
  assert.deepEqual(await readdir(path.join(root, 'downloads')), []);
  await assert.rejects(source.beginDownload({ kind: 'client', version: 'not-listed' }), errors('thisGameVersionIsNotAvailable'));
  await assert.rejects(source.beginDownload({ kind: 'client', version: '../9.1' }), errors('thisGameVersionIsNotAvailable'));
  // A description on another host than the launcher's is not fetched.
  await assert.rejects(source.beginDownload({ kind: 'client', version: '9.0-elsewhere' }), errors('thisGameVersionIsNotAvailable'));
  assert.ok(!services.requests.some(request => request.host === 'example.com'));
  await assert.rejects(source.beginDownload({ kind: 'everything' }), errors('unknownDownload'));
});

test('a download that stops receiving data stops, and a broken one continues where it stopped', async t => {
  reset();
  const root = await scratch(t), source = sources(root);
  services.state.clientMode = 'stall';
  const stalled = await source.beginDownload({ kind: 'client' });
  await assert.rejects(readAll(source, stalled.token), errors('theDownloadStoppedReceivingData'));

  // The half that arrived is kept, and the next attempt asks only for the rest.
  services.state.clientMode = 'drop'; services.requests.length = 0;
  const broken = await source.beginDownload({ kind: 'client' });
  assert.ok(broken.resumedFrom > 0, 'the stalled attempt left its bytes for the next one');
  await assert.rejects(readAll(source, broken.token), error => ['theDownloadStoppedReceivingData', 'couldNotReach'].some(name => errors(name)(error)));
  services.state.clientMode = 'ok'; services.requests.length = 0;
  const resumed = await source.beginDownload({ kind: 'client' });
  const range = services.requests.find(request => request.host === 'piston-data.mojang.com').range;
  assert.equal(range, `bytes=${resumed.resumedFrom}-`);
  assert.ok(resumed.resumedFrom > broken.resumedFrom);
  const { bytes, replies } = await readAll(source, resumed.token);
  assert.ok(bytes.equals(services.client), 'the continued download is the whole file');
  assert.equal(replies.at(-1).sha256, services.clientSha256);
});

test('a download can be cancelled while the page waits for it', async t => {
  reset();
  const root = await scratch(t), source = sources(root, { timeouts: { answer: 2000, silence: 10000 } });
  services.state.clientMode = 'stall';
  const started = await source.beginDownload({ kind: 'client' });
  await source.readSourceChunk(started.token);
  const waiting = source.readSourceChunk(started.token).then(() => 'read', error => key(error));
  await new Promise(resolve => setTimeout(resolve, 100));
  assert.deepEqual(await source.cancelSourceRead(started.token), { cancelled: true });
  assert.ok(['read', 'desktop.gameArtSources.errors.theDownloadWasCancelled'].includes(await waiting));
  await assert.rejects(source.readSourceChunk(started.token), errors('thisReadIsNoLongerActive'));
  assert.deepEqual(await source.cancelSourceRead(started.token), { cancelled: false });
});

test('the shapes come from the latest release through GitHub\'s one redirect, and a redirect elsewhere is refused', async t => {
  reset();
  const root = await scratch(t), source = sources(root);
  const started = await source.beginDownload({ kind: 'shapes' });
  assert.equal(started.version, services.tag); assert.equal(started.sha256, services.shapesSha256);
  const { bytes, replies } = await readAll(source, started.token);
  assert.ok(bytes.equals(services.shapes));
  assert.equal(replies.at(-1).sha256, services.shapesSha256);
  assert.deepEqual(services.requests.map(request => request.host), ['api.github.com', 'github.com', 'release-assets.githubusercontent.com']);

  services.state.shapesRedirect = 'https://example.com/elsewhere.zip';
  await assert.rejects(source.beginDownload({ kind: 'shapes' }), errors('aRedirectWasRefused'));
  services.state.shapesRedirect = 'http://release-assets.githubusercontent.com/x.zip';
  await assert.rejects(source.beginDownload({ kind: 'shapes' }), errors('aRedirectWasRefused'));
  assert.ok(!services.requests.some(request => request.host === 'example.com'));

  // Without GitHub's API (it allows 60 requests an hour), the pinned release is asked for.
  services.state.shapesRedirect = null; services.state.githubApi = 'limited'; services.requests.length = 0;
  await assert.rejects(source.beginDownload({ kind: 'shapes' }), errors('theServiceDidNotAnswerAsExpected'));
  assert.equal(services.requests.at(-1).route, `/Mojang/bedrock-samples/releases/download/${PINNED_SHAPES.tag}/bedrock-samples-${PINNED_SHAPES.tag}-full.zip`);
});

test('the installed game is listed by version, newest release first, without paths, and read with its hash checked', async t => {
  const root = await scratch(t), game = path.join(root, '.minecraft');
  const version = async (id, { bytes, mainClass = 'net.minecraft.client.main.Main', type = 'release', released, inheritsFrom, statedSize = bytes?.length, json = true }) => {
    const folder = path.join(game, 'versions', id);
    await mkdir(folder, { recursive: true });
    if (bytes) await writeFile(path.join(folder, `${id}.jar`), bytes);
    if (json) await writeFile(path.join(folder, `${id}.json`), JSON.stringify({ id, type, mainClass, inheritsFrom, releaseTime: released, downloads: { client: { sha1: sha('sha1', bytes ?? Buffer.alloc(0)), size: statedSize, url: 'https://piston-data.mojang.com/x' } } }));
  };
  const older = madeBytes(5000, 3), newer = madeBytes(7000, 4), snapshot = madeBytes(6000, 5), patched = madeBytes(4000, 6);
  await version('1.0.0', { bytes: older, released: '2020-01-01T00:00:00+00:00' });
  await version('2.0.0', { bytes: newer, released: '2022-01-01T00:00:00+00:00' });
  await version('2.1-pre', { bytes: snapshot, type: 'snapshot', released: '2023-01-01T00:00:00+00:00' });
  await version('Pack copy', { bytes: newer, type: 'release', mainClass: 'other.Launcher', released: '2024-01-01T00:00:00+00:00' });
  await version('Modded', { bytes: patched, type: 'modified', mainClass: 'other.Launcher', released: '2025-01-01T00:00:00+00:00' });
  await version('Changed', { bytes: patched, statedSize: 1234, released: '2026-01-01T00:00:00+00:00' });
  await version('No archive', { released: '2026-01-01T00:00:00+00:00' });
  await version('No description', { bytes: older, json: false });
  await mkdir(path.join(game, 'versions', 'Empty'), { recursive: true });
  await utimes(path.join(game, 'versions', '2.0.0', '2.0.0.jar'), new Date('2024-05-06T07:08:09Z'), new Date('2024-05-06T07:08:09Z'));

  const source = sources(root, { gameDirs: [game, path.join(root, 'missing')] });
  const found = await source.findInstalledGame();
  assert.deepEqual(found.map(entry => [entry.id, entry.type]), [['2.0.0', 'release'], ['1.0.0', 'release'], ['2.1-pre', 'snapshot'], ['Modded', 'modded']],
    'releases first and newest first; a copy of a listed client is listed once; an archive of another size than its description is not the game\'s');
  assert.deepEqual(found[0], { id: '2.0.0', type: 'release', size: newer.length, released: '2022-01-01T00:00:00.000Z', modified: '2024-05-06T07:08:09.000Z', sha1: sha('sha1', newer) });
  assert.ok(!JSON.stringify(found).includes(root) && !JSON.stringify(found).includes('.jar'), 'no path is given');

  const read = await source.beginGameRead('2.0.0');
  assert.equal(read.size, newer.length); assert.equal(read.version, '2.0.0');
  const { bytes, replies } = await readAll(source, read.token);
  assert.ok(bytes.equals(newer)); assert.equal(replies.at(-1).sha256, sha('sha256', newer));

  for (const id of ['Changed', '../2.0.0', '2.0.0/../1.0.0', 'No archive', '', null]) await assert.rejects(source.beginGameRead(id), errors('thisVersionIsNotInstalled'));
  // An archive that changed after it was listed fails at its last chunk.
  const changing = await source.beginGameRead('1.0.0');
  await writeFile(path.join(game, 'versions', '1.0.0', '1.0.0.jar'), madeBytes(5000, 99));
  await assert.rejects(readAll(source, changing.token), errors('theGameFileDoesNotMatchItsDescription'));
});

test('a chosen resource pack is read with its display name and hash', async t => {
  const root = await scratch(t), file = path.join(root, 'My Pack.zip'), bytes = madeBytes(150 * 1024, 21);
  await writeFile(file, bytes);
  const source = sources(root);
  const read = await source.beginPackRead(file);
  assert.equal(read.name, 'My Pack'); assert.equal(read.size, bytes.length);
  const { bytes: received, replies } = await readAll(source, read.token);
  assert.ok(received.equals(bytes)); assert.equal(replies.at(-1).sha256, sha('sha256', bytes));
  await assert.rejects(source.beginPackRead('relative.zip'), errors('notAFile'));
  await assert.rejects(source.beginPackRead(path.join(root, 'missing.zip')), errors('notAFile'));
  await assert.rejects(source.beginPackRead(root), errors('notAFile'));
});

test('a skin is looked up by player name only, with the arm width the profile states', async t => {
  reset();
  const root = await scratch(t), source = sources(root, { lookupGapMs: 150 });
  const skin = await source.skinByName('BlockBuilder');
  assert.equal(skin.name, 'BlockBuilder'); assert.equal(skin.slim, false); assert.equal(skin.width, 64); assert.equal(skin.height, 64);
  assert.ok(Buffer.from(skin.bytes).equals(services.skin));
  assert.deepEqual(services.requests.map(request => `${request.host}${request.route}`), [
    'api.mojang.com/users/profiles/minecraft/BlockBuilder', `sessionserver.mojang.com/session/minecraft/profile/${'0123456789abcdef'.repeat(2)}`, `textures.minecraft.net/texture/${'a'.repeat(64)}`]);
  // Spacing is between the starts of two lookups: measured from the end of the first, a slow first lookup on a busy
  // machine has already used the gap up.
  const first = source.lastLookup;
  assert.equal((await source.skinByName('SlimOne')).slim, true);
  assert.ok(source.lastLookup - first >= 145, 'lookups are spaced out');
  services.requests.length = 0;
  assert.equal((await source.skinByName('blockbuilder')).name, 'BlockBuilder');
  assert.equal(services.requests.length, 0, 'a name looked up a moment ago is answered without asking again');

  await assert.rejects(source.skinByName('NoSuchPlayer'), errors('noPlayerHasThisName'));
  await assert.rejects(source.skinByName('PlainOne'), errors('thisPlayerUsesADefaultSkin'));
  await assert.rejects(source.skinByName('FarSkin'), errors('theSkinIsNotASkinPicture'));
  for (const bad of ['', 'a'.repeat(17), 'with space', '../x', 'ü', null]) await assert.rejects(source.skinByName(bad), errors('aPlayerNameHas1To16LettersDigitsOrUnderscores'));
  assert.ok(!services.requests.some(request => request.host === 'example.com'));

  // "Too many requests" stops lookups for as long as the service asks.
  services.state.profiles = 'limited'; services.requests.length = 0;
  await assert.rejects(source.skinByName('Another'), errors('tooManyPlayerLookups'));
  services.state.profiles = 'ok';
  await assert.rejects(source.skinByName('SomeoneElse'), errors('tooManyPlayerLookups'));
  assert.equal(services.requests.length, 1, 'nothing is sent while the service asked to wait');
});

test('a read the page abandons is closed after a while without a request', async t => {
  const root = await scratch(t), file = path.join(root, 'pack.zip');
  await writeFile(file, madeBytes(3 * CHUNK, 5));
  const source = sources(root, { ttlMs: 80 });
  const read = await source.beginPackRead(file);
  await source.readSourceChunk(read.token);
  await new Promise(resolve => setTimeout(resolve, 250));
  await assert.rejects(source.readSourceChunk(read.token), errors('thisReadIsNoLongerActive'));
  assert.equal(source.reads.size, 0);
});
