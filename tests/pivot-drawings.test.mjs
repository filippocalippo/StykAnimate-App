import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {Worker} from 'node:worker_threads';
import {once} from 'node:events';
import {Editor} from '../src/editor.mjs';
import {installEngineOwner} from '../src/engine/engine-owner.mjs';
import {registeredEngine} from '../src/engine/engine-open.mjs';
import {TileStore} from '../src/drawing-tiles.mjs';
import {encodeTileBlob, decodeTileBlob, tileStoreFromList} from '../src/drawing-tile-codec.mjs';
import {decodeDrawingPNG} from '../src/drawing-png.mjs';
import {nodeCodec, codecPort, importBytes} from './support/codec.mjs';

// A Pivot file cannot carry drawing cels: the engine writes each as a picture of its artwork while it makes the export
// (styk_edit::export::drawings), in the export worker. These documents go through the app's own export worker and Pivot
// codec, and the file is opened again. `sha256` is the file today's app wrote when the flattening was JavaScript
// (src/drawing-flatten.mjs, deleted): the engine writes the same bytes, pictures included, on both sides of the size
// where a picture's encoder changes (1 MiB of pixels, 512 × 512).
const RECORDED = new URL('../engine/crates/styk-export/tests/fixtures/policy/plain-drawing.json', import.meta.url);
const CASES = [
  {name: 'recorded cel, 2248 × 382 (past 1 MiB)', sha256: '479f6750dd525fd10219fe75b523390d088aef565cdf4c16a006e339cdb149ca'},
  {name: '512 × 512, opaque (1 MiB exactly)', width: 512, height: 512, fill: 'gradient', sha256: '42df74e485ada4214bf60f0d793e83ed66a9605370cf5c538d108393369b3b18'},
  {name: '512 × 513, opaque (just past 1 MiB)', width: 512, height: 513, fill: 'gradient', sha256: '0914a1bbba793016e21d821dddc8ba6698786f656bde650772a4c509e9cd3b66'},
  {name: '300 × 200, sparse and half transparent, off the origin', width: 300, height: 200, fill: 'sparse', x: -150, y: 33, sha256: 'd25d0c6a8a6f473d38343d82ed4a4ce26d8730c4aa3905d6b53985e5f04df879'},
  {name: '1200 × 700, soft edges, bigger than the canvas', width: 1200, height: 700, fill: 'alpha', x: -400, y: -200, sha256: '498ef68da7f2a5393139ff342b3c9ca8c14d5eca9a722d6b589449f1945e5e0b'},
];

let seed = 1234567;
const random = () => (seed = (seed * 1103515245 + 12345) >>> 0) / 4294967296;
const FILLS = {
  gradient: (px, w, h) => { for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) px.set([x * 255 / w | 0, y * 255 / h | 0, (x + y) & 255, 255], (y * w + x) * 4); },
  alpha: (px, w, h) => { for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const e = Math.min(x, y, w - 1 - x, h - 1 - y); px.set([random() * 256 | 0, (x * 3) & 255, (y * 5) & 255, Math.min(255, e * 4 + (random() * 64 | 0))], (y * w + x) * 4); } },
  sparse: (px, w, h) => { for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if ((x + 2 * y) % 37 < 3 || (x * x + y) % 101 === 0) px.set([200, 40 + (x & 63), 90, 128 + (y & 127)], (y * w + x) * 4); },
};

/** The recorded document, its cel given generated artwork when `spec` asks for some. */
async function documentOf(spec) {
  const document = JSON.parse(readFileSync(RECORDED, 'utf8'));
  if (!spec.fill) return document;
  const store = new TileStore(), pixels = new Uint8ClampedArray(spec.width * spec.height * 4);
  FILLS[spec.fill](pixels, spec.width, spec.height);
  store.writeRect(spec.x ?? 0, spec.y ?? 0, spec.width, spec.height, pixels);
  const figure = document.figure_types.find(f => f._styk?.drawing?.version === 2), b = store.bounds;
  figure.image_assets[0].styk_tiles = await encodeTileBlob(store);
  figure._styk.drawing.bounds = {x: b.x, y: b.y, width: b.width, height: b.height};
  return document;
}

test('a Pivot export writes each drawing cel as a picture of its artwork, the bytes today\'s app wrote', {timeout: 120000}, async t => {
  const server = nodeCodec(), worker = new Worker(new URL('./document-export-node-worker.mjs', import.meta.url), {execArgv: []});
  t.after(() => worker.terminate());
  assert.equal((await once(worker, 'message'))[0].ready, true);
  let id = 0, owner = null;
  const send = async (message, transfer) => { const pending = once(worker, 'message'); worker.postMessage({id: ++id, ...message}, transfer); const [answer] = await pending; assert.equal(answer.ok, true, answer.error?.message); return answer; };
  for (const spec of CASES) {
    const document = await documentOf(spec);
    owner?.release();
    const editor = new Editor({demo: false, propertyChannels: true, layerTimeline: false});
    editor.load(structuredClone(document));
    owner = installEngineOwner(editor, {verify: false});
    assert.ok(owner.ready(), 'the engine holds the document');
    const link = codecPort(server);
    await send({operation: 'start', options: {format: 'piv', name: 'Drawn', engine: {join: registeredEngine().join}, codecPort: link.port}}, [link.port]);
    const answer = await send({operation: 'export', engine: {address: registeredEngine().handle.address(), revision: editor.revision}, cancel: new Int32Array(new SharedArrayBuffer(4))});
    link.close();
    const bytes = Buffer.from(await answer.blob.arrayBuffer());
    assert.equal(createHash('sha256').update(bytes).digest('hex'), spec.sha256, `${spec.name}: the file today's app wrote`);
    // Opened again: the cel is a picture of exactly its artwork, placed where the cel was.
    const cel = document.figure_types.find(f => f._styk?.drawing?.version === 2), source = cel.image_assets[0];
    const store = tileStoreFromList(await decodeTileBlob(source.styk_tiles)), b = store.bounds, artwork = store.readRect(b.x, b.y, b.width, b.height);
    const opened = (await importBytes(bytes, 'drawn.piv', {codec: server})).document.figure_types.find(f => f.name === cel.name && f.image_assets?.length), asset = opened.image_assets[0];
    const picture = await decodeDrawingPNG(asset.data_url);
    assert.deepEqual([picture.width, picture.height], [b.width, b.height], spec.name);
    assert.ok(Buffer.from(picture.pixels).equals(Buffer.from(artwork)), `${spec.name}: every pixel`);
    assert.deepEqual([asset.anchor_start.x, asset.anchor_start.y], [source.drawing_anchor.x - b.x, source.drawing_anchor.y - b.y], `${spec.name}: placed where the cel was`);
  }
  owner?.release();
});
