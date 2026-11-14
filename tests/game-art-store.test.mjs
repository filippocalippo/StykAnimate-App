// The desktop game art store (desktop/game-art-store.cjs, docs/GAME-ART.md, "Desktop"): packs are written into staging
// and appear only when finished, the limits refuse with a message key, the order is kept, removal deletes, and no
// name the page gives can reach outside the store. Everything here is made by the test: no game file is involved.
import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtemp, mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import storeModule from '../desktop/game-art-store.cjs';

const { GameArtStore, entryName } = storeModule;
const SIGNATURE = Buffer.from('89504e470d0a1a0a', 'hex');
const picture = seed => { const bytes = Buffer.concat([SIGNATURE, Buffer.from(`picture ${seed}`)]); return { bytes, name: `t/${createHash('sha256').update(bytes).digest('hex')}.png` }; };
const catalog = (entries = 1) => Buffer.from(JSON.stringify({ version: 1, entries: Array.from({ length: entries }, (_, i) => ({ key: `block/test_${i}` })) }));
const source = seed => createHash('sha256').update(String(seed)).digest('hex');
const pack = (seed, extra = {}) => ({ kind: 'game', origin: 'download', label: `Test pack ${seed}`, version: '1.0', sourceHash: source(seed), ...extra });
const key = error => error?.messageKey;

async function scratch(t) {
  const root = await mkdtemp(path.join(os.tmpdir(), 'styk-game-art-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  return root;
}

/** Writes a whole pack and finishes it. */
async function addPack(store, seed, { pictures = 2, extra } = {}) {
  const { token } = await store.beginPackWrite(pack(seed, extra));
  await store.writePackEntry(token, 'catalog.json', catalog());
  for (let i = 0; i < pictures; i++) { const { bytes, name } = picture(`${seed}-${i}`); await store.writePackEntry(token, name, bytes); }
  await store.writePackEntry(token, 'geo/test_box.v1.json', Buffer.from('{"bones":[]}'));
  return store.finishPackWrite(token);
}

test('a pack appears only when its write finishes, and a cancelled write leaves nothing', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  assert.deepEqual((await store.gameArtStatus()).packs, []);
  const { token } = await store.beginPackWrite(pack('a'));
  const { bytes, name } = picture('a');
  await store.writePackEntry(token, name, bytes);
  await store.writePackEntry(token, 'catalog.json', catalog());
  assert.deepEqual(await readdir(path.join(root, 'packs')), [], 'nothing is in place while the pack is written');
  assert.deepEqual((await store.gameArtStatus()).packs, []);
  assert.deepEqual(await store.cancelPackWrite(token), { cancelled: true });
  assert.deepEqual(await readdir(path.join(root, 'staging')), [], 'a cancelled write deletes what it wrote');
  await assert.rejects(store.writePackEntry(token, name, bytes), error => key(error) === 'desktop.gameArtStore.errors.thisPackWriteIsNoLongerActive');

  const finished = await addPack(store, 'b');
  assert.match(finished.id, /^[a-f0-9]{16}$/);
  assert.equal(finished.kind, 'game'); assert.equal(finished.label, 'Test pack b'); assert.equal(finished.sourceHash, source('b'));
  assert.deepEqual(finished.counts, { pictures: 2, shapes: 1 });
  assert.equal(finished.bytes.total, finished.bytes.pictures + finished.bytes.shapes + finished.bytes.catalog);
  const files = (await readdir(path.join(root, 'packs', finished.id), { recursive: true })).map(file => file.split(path.sep).join('/')).sort();
  assert.deepEqual(files, ['catalog.json', 'geo', 'geo/test_box.v1.json', 'pack.json', 't', picture('b-0').name, picture('b-1').name].sort());
  assert.deepEqual(await readdir(path.join(root, 'staging')), []);
  assert.deepEqual(JSON.parse(await readFile(path.join(root, 'index.json'), 'utf8')), { version: 1, order: [finished.id] });
});

test('a failed finish leaves no half pack: a pack needs its catalogue', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  const { token } = await store.beginPackWrite(pack('c'));
  const { bytes, name } = picture('c');
  await store.writePackEntry(token, name, bytes);
  await assert.rejects(store.finishPackWrite(token), error => key(error) === 'desktop.gameArtStore.errors.aPackNeedsACatalogue');
  assert.deepEqual(await readdir(path.join(root, 'packs')), []);
  assert.deepEqual(await readdir(path.join(root, 'staging')), []);
  assert.deepEqual((await store.gameArtStatus()).packs, []);
});

test('the store refuses every name that is not one of its own', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  for (const name of ['../index.json', 'catalog.json/..', 'pack.json', 't/abc.png', `t/${'A'.repeat(64)}.png`, `t/${'a'.repeat(64)}.PNG`, `t/../${'a'.repeat(64)}.png`,
    'geo/../catalog.json', 'geo/a/b.json', 'geo/.hidden.json', 'geo/CON.json', 'geo/con.json', 'geo/aux.v1.json', 'geo/Upper.json', 'geo\\x.json',
    '/etc/passwd', 'C:\\Windows\\win.ini', 'geo/x.json\u0000', '', null, 42, {}])
    assert.equal(entryName(name), null, `${JSON.stringify(name)} is refused`);
  assert.deepEqual(entryName('catalog.json'), { type: 'catalog', file: 'catalog.json' });
  assert.equal(entryName('geo/geometry.zombie.v1.8.json')?.type, 'shape');

  const { token } = await store.beginPackWrite(pack('d'));
  await assert.rejects(store.writePackEntry(token, '../escape.png', SIGNATURE), error => key(error) === 'desktop.gameArtStore.errors.notAGameArtName');
  const { bytes } = picture('d');
  await assert.rejects(store.writePackEntry(token, `t/${'0'.repeat(64)}.png`, bytes), error => key(error) === 'desktop.gameArtStore.errors.aPictureMustBeNamedByItsSHA256');
  const text = Buffer.from('not a picture');
  await assert.rejects(store.writePackEntry(token, `t/${createHash('sha256').update(text).digest('hex')}.png`, text), error => key(error) === 'desktop.gameArtStore.errors.aPictureMustBeAPNG');
  await assert.rejects(store.writePackEntry(token, 'catalog.json', Buffer.from('{')), error => key(error) === 'desktop.gameArtStore.errors.theCatalogueIsNotValidJSON');
  await assert.rejects(store.writePackEntry(token, 'geo/x.json', 'text, not bytes'), error => key(error) === 'desktop.gameArtStore.errors.anEntryMustContainBytes');
  await store.cancelPackWrite(token);

  const finished = await addPack(store, 'e');
  await assert.rejects(store.readGameArt(finished.id, '../index.json'), error => key(error) === 'desktop.gameArtStore.errors.notAGameArtName');
  await assert.rejects(store.readGameArt(finished.id, 'pack.json'), error => key(error) === 'desktop.gameArtStore.errors.notAGameArtName');
  await assert.rejects(store.readGameArt('../packs', 'catalog.json'), error => key(error) === 'desktop.gameArtStore.errors.thisPackIsNotInTheStore');
  await assert.rejects(store.readGameArt('0123456789abcdef', 'catalog.json'), error => key(error) === 'desktop.gameArtStore.errors.thisPackIsNotInTheStore');
  await assert.rejects(store.readGameArt(finished.id, `t/${'f'.repeat(64)}.png`), error => key(error) === 'desktop.gameArtStore.errors.thisEntryIsNotInThePack');
  for (const [name, expected] of [['catalog.json', catalog()], [picture('e-1').name, picture('e-1').bytes], ['geo/test_box.v1.json', Buffer.from('{"bones":[]}')]])
    assert.ok(Buffer.from(await store.readGameArt(finished.id, name)).equals(expected), `${name} reads back as written`);
});

test('a picture that changed on disk is reported as a damaged pack', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  const finished = await addPack(store, 'f');
  const { name } = picture('f-0');
  await writeFile(path.join(root, 'packs', finished.id, ...name.split('/')), Buffer.concat([SIGNATURE, Buffer.from('something else')]));
  await assert.rejects(store.readGameArt(finished.id, name), error => key(error) === 'desktop.gameArtStore.errors.thisPackIsDamaged');
});

test('a pack over its limit, or over the store total, is refused with a message key that says so', async t => {
  const root = await scratch(t), size = picture('g-0').bytes.length;
  // Room in one pack for three pictures and the catalogue; room in the store for that pack and one picture more.
  const room = 3 * size + catalog().length, store = new GameArtStore(root, { limits: { pack: room, total: room + size + 10 } });
  const { token } = await store.beginPackWrite(pack('g'));
  await store.writePackEntry(token, 'catalog.json', catalog());
  for (let i = 0; i < 3; i++) await store.writePackEntry(token, picture(`g-${i}`).name, picture(`g-${i}`).bytes);
  // The same picture twice is kept once and costs nothing more.
  assert.deepEqual(await store.writePackEntry(token, picture('g-0').name, picture('g-0').bytes), { written: false, bytes: room });
  await assert.rejects(store.writePackEntry(token, picture('g-3').name, picture('g-3').bytes), error => key(error) === 'desktop.gameArtStore.errors.thePackIsLargerThanTheLimit'
    && error.messageParams.size === 1);
  const first = await store.finishPackWrite(token);
  assert.equal(first.counts.pictures, 3, 'a refused entry is not counted');

  const second = await store.beginPackWrite(pack('h'));
  assert.ok(second.limits.available < 3 * size, 'the room left is what the store total still allows');
  await store.writePackEntry(second.token, picture('h-0').name, picture('h-0').bytes);
  await assert.rejects(store.writePackEntry(second.token, picture('h-1').name, picture('h-1').bytes), error => key(error) === 'desktop.gameArtStore.errors.gameArtIsLimitedTo');
  await store.cancelPackWrite(second.token);
  assert.equal((await store.gameArtStatus()).packs.length, 1);
});

test('new packs go on top, the order can be changed, a replaced pack keeps its place and a removed one is deleted', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  const a = await addPack(store, 'a'), b = await addPack(store, 'b', { extra: { kind: 'pack', origin: 'file' } }), c = await addPack(store, 'c', { extra: { kind: 'shapes' } });
  const ids = async () => (await store.gameArtStatus()).packs.map(item => item.id);
  assert.deepEqual(await ids(), [c.id, b.id, a.id]);
  await assert.rejects(store.setPackOrder([a.id, b.id]), error => key(error) === 'desktop.gameArtStore.errors.theOrderMustNameEveryPackOnce');
  await assert.rejects(store.setPackOrder([a.id, a.id, b.id]), error => key(error) === 'desktop.gameArtStore.errors.theOrderMustNameEveryPackOnce');
  await assert.rejects(store.setPackOrder([a.id, b.id, '../x']), error => key(error) === 'desktop.gameArtStore.errors.theOrderMustNameEveryPackOnce');
  await store.setPackOrder([a.id, c.id, b.id]);
  assert.deepEqual(await ids(), [a.id, c.id, b.id]);

  // Connecting the same source again replaces its pack where it stood.
  const again = await addPack(store, 'c', { pictures: 3, extra: { kind: 'shapes', label: 'Newer' } });
  assert.deepEqual(await ids(), [a.id, again.id, b.id]);
  assert.deepEqual((await readdir(path.join(root, 'packs'))).sort(), [a.id, again.id, b.id].sort(), 'the replaced folder is gone');

  await store.removePack(b.id);
  assert.deepEqual(await ids(), [a.id, again.id]);
  assert.deepEqual((await readdir(path.join(root, 'packs'))).sort(), [a.id, again.id].sort());
  await assert.rejects(store.removePack(b.id), error => key(error) === 'desktop.gameArtStore.errors.thisPackIsNotInTheStore');
  assert.equal((await store.gameArtStatus()).bytes, a.bytes.total + again.bytes.total);

  // The order survives a restart.
  const reopened = new GameArtStore(root);
  assert.deepEqual((await reopened.gameArtStatus()).packs.map(item => [item.id, item.label]), [[a.id, 'Test pack a'], [again.id, 'Newer']]);
});

test('what a crash left behind is cleaned when the store opens', async t => {
  const root = await scratch(t), store = new GameArtStore(root);
  const kept = await addPack(store, 'k');
  await mkdir(path.join(root, 'staging', 'interrupted', 't'), { recursive: true });
  await writeFile(path.join(root, 'staging', 'interrupted', 'catalog.json'), '{}');
  await mkdir(path.join(root, 'packs', '00000000000000ff'), { recursive: true });
  await writeFile(path.join(root, 'packs', '00000000000000ff', 'pack.json'), '{}');
  await mkdir(path.join(root, 'trash', 'old'), { recursive: true });
  const reopened = new GameArtStore(root);
  assert.deepEqual((await reopened.gameArtStatus()).packs.map(item => item.id), [kept.id]);
  assert.deepEqual(await readdir(path.join(root, 'staging')), []);
  assert.deepEqual(await readdir(path.join(root, 'trash')), []);
  assert.deepEqual(await readdir(path.join(root, 'packs')), [kept.id], 'a pack folder the index does not name is removed');
});

test('a pack description is validated', async t => {
  const store = new GameArtStore(await scratch(t));
  for (const bad of [null, {}, pack('x', { kind: 'other' }), pack('x', { origin: 'web' }), pack('x', { label: '' }), pack('x', { label: 'a\nb' }), pack('x', { label: 'x'.repeat(121) }),
    pack('x', { sourceHash: 'abc' }), pack('x', { version: 7 })])
    await assert.rejects(store.beginPackWrite(bad), error => key(error) === 'desktop.gameArtStore.errors.invalidPackDescription');
  const { token } = await store.beginPackWrite(pack('x', { version: null }));
  await store.cancelPackWrite(token);
});

test('a write the page abandons is cancelled after a while without a call, and leaves nothing', async t => {
  const root = await scratch(t), store = new GameArtStore(root, { idleMs: 80 });
  const { token } = await store.beginPackWrite(pack('idle'));
  await store.writePackEntry(token, 'catalog.json', catalog());
  await new Promise(resolve => setTimeout(resolve, 250));
  await assert.rejects(store.finishPackWrite(token), error => key(error) === 'desktop.gameArtStore.errors.thisPackWriteIsNoLongerActive');
  assert.deepEqual(await readdir(path.join(root, 'staging')), []);
});

test('files are written in batches, each file checked as when written alone', async t => {
  const root = await scratch(t), store = new GameArtStore(root, { limits: { batchEntries: 4 } });
  const { token } = await store.beginPackWrite(pack('batch'));
  const files = [0, 1, 2].map(i => picture(`batch-${i}`)).map(({ bytes, name }) => ({ name, bytes }));
  assert.deepEqual(await store.writePackEntries(token, [...files, files[0]]), { written: 3, bytes: files.reduce((n, file) => n + file.bytes.length, 0) },
    'the same picture twice is kept once');
  for (const batch of [null, [], 'nope', [{ name: 'catalog.json' }], Array.from({ length: 5 }, () => files[0])])
    await assert.rejects(store.writePackEntries(token, batch), error => key(error) === 'desktop.gameArtStore.errors.aBatchOfEntriesIsNotValid', JSON.stringify(batch)?.slice(0, 40));
  await assert.rejects(store.writePackEntries(token, [{ name: '../index.json', bytes: Buffer.from('{}') }]), error => key(error) === 'desktop.gameArtStore.errors.notAGameArtName');
  await assert.rejects(store.writePackEntries(token, [{ name: `t/${'0'.repeat(64)}.png`, bytes: files[1].bytes }]), error => key(error) === 'desktop.gameArtStore.errors.aPictureMustBeNamedByItsSHA256');
  await store.writePackEntries(token, [{ name: 'catalog.json', bytes: catalog() }, { name: 'geo/beast.json', bytes: Buffer.from('{"parts":[]}') }, { name: 'geo/beast.looks.json', bytes: Buffer.from('{"entity":{}}') }]);
  const finished = await store.finishPackWrite(token);
  assert.deepEqual(finished.counts, { pictures: 3, shapes: 2 });
  const big = new GameArtStore(await scratch(t), { limits: { batchBytes: 64 } });
  const write = await big.beginPackWrite(pack('big'));
  await assert.rejects(big.writePackEntries(write.token, files), error => key(error) === 'desktop.gameArtStore.errors.aBatchOfEntriesIsTooLarge');
});
