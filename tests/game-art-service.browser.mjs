/**
 * The game-art service in a real page (docs/GAME-ART.md, "The service" and "Browser"): the browser's store on
 * IndexedDB, the unpacking worker and the download worker. The game is downloaded from a loopback stand-in for the
 * game's hosts (tests/support/game-art-services.mjs) serving a made-up client archive; a resource pack is picked
 * through a file input and read over that game; then the merged catalogue is listed, a picture and the atlas are
 * read, the packs are reordered and removed, and what is stored survives a reload. Nothing of the game is used.
 *
 *   npm run test:game-art
 */
import {chromium} from './support/playwright.mjs';
import path from 'node:path';
import assert from 'node:assert/strict';
import backendService from '../desktop/web-host.cjs';
import {COLORS, javaGame, javaPack} from './support/game-art-fixture.mjs';
import {startGameArtServices} from './support/game-art-services.mjs';

const root = path.resolve(import.meta.dirname, '..');
const backend = await backendService.startDesktopHost({appRoot: root});
const services = await startGameArtServices({client: javaGame()});
let browser;
try {
  browser = await chromium.launch({channel: 'chrome', headless: true});
  const page = await browser.newPage();
  const errors = []; page.on('pageerror', error => errors.push(error.message));
  await page.goto(`${backend.origin}/tests/fixtures/blank.html`);
  const open = async () => {
    await page.evaluate(async origin => {
      const [{createGameArtService}, {webPlatform}] = await Promise.all([import('/src/game-art/service.mjs'), import('/src/game-art/platforms.mjs')]);
      window.__service = createGameArtService({platform: webPlatform({services: origin})});
      window.__pixel = async bitmap => {
        const canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext('2d');
        context.drawImage(bitmap, 0, 0);
        return [...context.getImageData(1, 1, 1, 1).data];
      };
      const input = document.createElement('input');
      input.type = 'file'; input.id = 'pick';
      document.body.append(input);
    }, services.origin);
  };
  await open();
  const checks = [];
  const check = (value, message) => { assert.ok(value, message); checks.push(message); console.log(`ok ${message}`); };

  const downloaded = await page.evaluate(async () => {
    const phases = new Set(), events = [];
    window.__service.on('connected', ({pack}) => events.push(['connected', pack.kind]));
    const pack = await window.__service.connect({type: 'download', what: 'client'}, {onProgress: ({phase}) => phases.add(phase)});
    return {pack, phases: [...phases], events, status: await window.__service.status()};
  });
  check(downloaded.pack.kind === 'game' && downloaded.pack.origin === 'download' && downloaded.pack.label === '9.1' && downloaded.pack.sourceHash === services.clientSha256,
    'the game downloads from the stand-in in a worker and becomes a pack named by its hash');
  check(['source', 'blocks', 'atlas', 'storing', 'done'].every(phase => downloaded.phases.includes(phase)), 'the connection reports its progress');
  check(downloaded.events.length === 1 && downloaded.status.packs.length === 1 && downloaded.status.platform === 'web', 'the store lists it and the service says so once');

  await page.setInputFiles('#pick', {name: 'Bright Pack.zip', mimeType: 'application/zip', buffer: Buffer.from(javaPack())});
  const picked = await page.evaluate(async () => {
    const before = performance.now(), pack = await window.__service.connect({type: 'file', file: document.querySelector('#pick').files[0]});
    const view = await window.__service.catalogue(), stone = view.get('block/glimmer_stone'), log = view.get('block/amber_log');
    const atlas = await window.__service.atlas(pack.id);
    return {pack, ms: Math.round(performance.now() - before), order: view.packs.map(p => p.id), stonePack: stone.pack, logPack: log.pack, guessed: view.entries.some(e => e.pack === pack.id && e.guessed),
      stone: await window.__pixel(await window.__service.picture(stone, {as: 'bitmap'})), atlas: [atlas.bitmap.width, atlas.description.count],
      entries: view.entries.length};
  });
  check(picked.pack.kind === 'pack' && picked.pack.label === 'Bright Pack' && picked.order[0] === picked.pack.id, 'a picked pack is connected and goes to the top');
  check(picked.stonePack === picked.pack.id && picked.logPack === downloaded.pack.id && !picked.guessed, 'it is read over the game in the store: it wins where it changes a picture, the game elsewhere');
  check(JSON.stringify(picked.stone) === JSON.stringify(COLORS.packStone), 'a picture reads back as the pack drew it');
  check(picked.atlas[0] === 1024 && picked.atlas[1] > 0, 'the pack\'s atlas reads back');
  check(services.requests.filter(request => request.host === 'piston-data.mojang.com').length === 2, 'the game was downloaded again as the pack\'s base');

  const cancelled = await page.evaluate(async () => {
    const controller = new AbortController();
    const running = window.__service.connect({type: 'download', what: 'client'}, {signal: controller.signal, onProgress: ({phase}) => { if (phase === 'blocks') controller.abort(); }});
    let code = null;
    try { await running; } catch (error) { code = error.code; }
    return {code, packs: (await window.__service.status()).packs.length};
  });
  check(cancelled.code === 'cancelled' && cancelled.packs === 2, 'a cancelled connection leaves the store as it was');

  const reordered = await page.evaluate(async ids => {
    await window.__service.setOrder(ids);
    const view = await window.__service.catalogue();
    return {order: view.packs.map(p => p.id), stonePack: view.get('block/glimmer_stone').pack, stone: await window.__pixel(await window.__service.picture(view.get('block/glimmer_stone'), {as: 'bitmap'}))};
  }, [downloaded.pack.id, picked.pack.id]);
  check(reordered.order[0] === downloaded.pack.id && reordered.stonePack === downloaded.pack.id && JSON.stringify(reordered.stone) === JSON.stringify(COLORS.stone), 'reordering changes which pack wins');

  await page.reload();
  await open();
  const reloaded = await page.evaluate(async () => {
    const status = await window.__service.status(), view = await window.__service.catalogue();
    return {order: status.packs.map(p => p.id), entries: view.entries.length, stone: await window.__pixel(await window.__service.picture(view.get('block/glimmer_stone'), {as: 'bitmap'}))};
  });
  check(JSON.stringify(reloaded.order) === JSON.stringify(reordered.order) && reloaded.entries === picked.entries && JSON.stringify(reloaded.stone) === JSON.stringify(COLORS.stone),
    'the packs, their order and their pictures survive a reload');

  const removed = await page.evaluate(async id => {
    const events = [];
    window.__service.on('removed', detail => events.push(detail.id));
    const packs = await window.__service.remove(id);
    const view = await window.__service.catalogue();
    const files = await new Promise((resolve, reject) => {
      const request = indexedDB.open('stykanimate-game-art');
      request.onsuccess = () => { const keys = request.result.transaction('files').objectStore('files').getAllKeys(); keys.onsuccess = () => { resolve(keys.result); request.result.close(); }; keys.onerror = reject; };
      request.onerror = reject;
    });
    return {events, packs: packs.map(p => p.id), stonePack: view.get('block/glimmer_stone')?.pack, leftover: files.filter(key => key.startsWith(`${id}/`)).length, writes: files.length};
  }, downloaded.pack.id);
  check(removed.events[0] === downloaded.pack.id && removed.packs.join() === picked.pack.id && removed.stonePack === picked.pack.id && removed.leftover === 0,
    'removing a pack deletes its files and the merged view falls back to the next pack');

  assert.deepEqual(errors, []);
  console.log(`game art service: ${checks.length} checks; a picked pack read over its game in ${picked.ms} ms`);
} finally {
  await browser?.close();
  await services.close();
  backend.stop();
}
