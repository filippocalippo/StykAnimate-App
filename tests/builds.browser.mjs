/**
 * Bringing in a build in a real page (docs/BUILDS.md): `readBuild` runs the build worker on files the test makes (a
 * house as a version 3 schematic with a wall, a Litematica file given as a File, an old schematic refused), the
 * pictures read through a stand-in for the game-art service and decoded by the browser's own decoder in the worker, a
 * cancellation, and a landscape of 256 × 128 × 256 cells read and sliced, whose time it prints. With STYK_BUILD_SAMPLE
 * naming a real build on this computer it reads that too and prints what it found (the file never enters the
 * repository).
 *
 *   npm run test:builds
 */
import {chromium} from './support/playwright.mjs';
import path from 'node:path';
import assert from 'node:assert/strict';
import backendService from '../desktop/web-host.cjs';
import {COLORS, house, litematic, oldSchematic, sponge, terrain, testGameArtParts} from './support/builds-fixture.mjs';

const root = path.resolve(import.meta.dirname, '..'), sample = process.env.STYK_BUILD_SAMPLE;
const base64 = bytes => Buffer.from(bytes).toString('base64');
const scene = house();
const landscape = sponge(terrain(), {version: 3});
const parts = testGameArtParts();
const backend = await backendService.startDesktopHost({appRoot: root});
let browser;
try {
  browser = await chromium.launch({channel: 'chrome', headless: true});
  const page = await browser.newPage();
  const errors = []; page.on('pageerror', error => errors.push(error.message));
  await page.route('**/__builds/landscape.schem', route => route.fulfill({body: Buffer.from(landscape), contentType: 'application/octet-stream'}));
  if (sample) await page.route('**/__builds/sample', route => route.fulfill({path: sample, contentType: 'application/octet-stream'}));
  await page.goto(`${backend.origin}/tests/fixtures/blank.html`);
  const result = await page.evaluate(async ({files, entries, pictures, colors, real}) => {
    const {readBuild} = await import('/src/blocks/builds.mjs');
    const bytes = text => Uint8Array.from(atob(text), c => c.charCodeAt(0));
    const byKey = new Map(entries.map(e => [e.key, e])), shown = new Map(Object.entries(pictures).map(([k, v]) => [k, bytes(v)]));
    const gameArt = {catalogue: async () => ({entries, get: key => byKey.get(key) ?? null}), picture: async (e, {top} = {}) => shown.get(top ? e.top.picture : e.picture)};
    const checks = [], printed = {};
    const check = (value, message) => { if (!value) throw new Error(message); checks.push(message); };
    const pixels = async (url, x, y) => {
      const bitmap = await createImageBitmap(await (await fetch(url)).blob(), {premultiplyAlpha: 'none', colorSpaceConversion: 'none'});
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext('2d');
      context.drawImage(bitmap, 0, 0);
      return {width: bitmap.width, height: bitmap.height, at: [...context.getImageData(x, y, 1, 1).data]};
    };

    const phases = new Set();
    const built = await readBuild(new Blob([bytes(files.house)]), {gameArt, wall: true, onProgress: p => phases.add(p.phase)});
    check(built.format === 'sponge' && built.version === 3, 'a version 3 schematic is read on the worker');
    check(built.world instanceof Uint8Array && String.fromCharCode(...built.world.subarray(0, 4)) === 'SBW1', 'the world arrives packed');
    check(built.wall instanceof Uint8Array && built.counts.wallCells === 1, 'and the wall behind the window');
    check(built.preview.data instanceof Uint8ClampedArray && built.preview.width === 9 && built.preview.height === 5, 'with its preview');
    check(['unpacking', 'slicing', 'pictures', 'packing', 'done'].every(p => phases.has(p)), 'progress is reported');
    const pane = built.blocks.find(b => b.id === 'block/clear_pane');
    // A canvas keeps colours premultiplied, so a see-through texel read back through one is within a step or two.
    const texel = (await pixels(pane.data_url, 8, 8)).at;
    check(texel[3] === colors.pane[3] && texel.slice(0, 3).every((v, i) => Math.abs(v - colors.pane[i]) <= 3), `a picture decoded by the browser in the worker keeps its colour and alpha (${texel})`);
    const slab = built.blocks.find(b => b.id === 'block/pale_rock_slab@lower-half');
    check((await pixels(slab.data_url, 8, 3)).at[3] === 0 && JSON.stringify((await pixels(slab.data_url, 8, 12)).at) === JSON.stringify(colors.slab), 'a lower slab keeps its lower half');

    const file = new File([bytes(files.litematic)], 'house.litematic');
    const fromFile = await readBuild(file, {gameArt: null, view: 'left', slice: {mode: 'layer', depth: 4}});
    check(fromFile.format === 'litematica' && fromFile.width === 7 && fromFile.blocks.every(b => b.source.standIn), 'a Litematica File is read, without game art, from the left');

    let failure = null;
    try { await readBuild(new Blob([bytes(files.old)]), {gameArt: null}); } catch (error) { failure = error; }
    check(failure?.code === 'old-schematic' && failure.messageKey === 'errors.builds.thisIsAnOldSchematic', 'an old schematic fails with its code and message');

    const landscape = await (await fetch('/__builds/landscape.schem')).blob();
    const controller = new AbortController(), pending = readBuild(landscape, {gameArt: null, signal: controller.signal});
    setTimeout(() => controller.abort(), 5);
    failure = null;
    try { await pending; } catch (error) { failure = error; }
    check(failure?.code === 'cancelled', 'a cancelled read ends with cancelled');

    // The landscape: three previews and a full read, timed from the call to the answer.
    const times = {preview: [], nearest: [], worker: []};
    for (let i = 0; i < 3; i++) {
      let started = performance.now();
      await readBuild(landscape, {gameArt, preview: true, slice: {mode: 'layer', depth: 100 + i}, wall: true});
      times.preview.push(Math.round(performance.now() - started));
      started = performance.now();
      const read = await readBuild(landscape, {gameArt, wall: true});
      times.nearest.push(Math.round(performance.now() - started));
      times.worker.push(read.timings);
      if (i === 0) printed.landscape = {bytes: landscape.size, slice: [read.width, read.height], cells: read.counts.cells, wallCells: read.counts.wallCells, worldBytes: read.world.length, blocks: read.blocks.length, missing: read.counts.missing};
    }
    printed.times = times;
    check(times.nearest.every(ms => ms < 30000), 'the landscape is read and sliced');

    if (real) {
      const blob = await (await fetch('/__builds/sample')).blob(), started = performance.now();
      const read = await readBuild(blob, {gameArt: null, wall: true});
      printed.sample = {ms: Math.round(performance.now() - started), format: read.format, version: read.version, size: read.size, slice: [read.width, read.height], counts: read.counts, missing: read.missing.slice(0, 10)};
    }
    return {checks, printed};
  }, {files: {house: base64(sponge(scene, {version: 3})), litematic: base64(litematic([{name: 'all', position: {x: 0, y: 0, z: 0}, size: scene.size, build: scene}])), old: base64(oldSchematic())},
    entries: parts.entries, pictures: Object.fromEntries([...parts.pictures].map(([k, v]) => [k, base64(v)])), colors: COLORS, real: Boolean(sample)});
  assert.deepEqual(errors, []);
  for (const line of result.checks) console.log(`ok ${line}`);
  console.log('landscape:', JSON.stringify(result.printed.landscape), 'ms (preview, full read):', JSON.stringify(result.printed.times));
  if (result.printed.sample) console.log('sample:', JSON.stringify(result.printed.sample));
  else console.log('sample: not read (set STYK_BUILD_SAMPLE to a .schem, .nbt or .litematic file to read one)');
} finally {
  await browser?.close();
  backend.stop();
}
