/**
 * The game-art worker in a real page (docs/GAME-ART.md): a made-up client archive whose pictures are stored as the
 * game sometimes stores them (indexed, grey, 16-bit), which only the browser's own decoder reads; a Bedrock pack
 * with a TGA flipbook; a failure and a cancellation. With STYK_GAME_ART_JAVA naming a Java Edition client archive on
 * this computer it also reads that, in place, and prints what it found (the archive never enters the repository).
 *
 *   npm run test:game-art
 */
import {chromium} from './support/playwright.mjs';
import path from 'node:path';
import assert from 'node:assert/strict';
import backendService from '../desktop/web-host.cjs';
import {COLORS, bedrockPack, javaGame} from './support/game-art-fixture.mjs';

const root = path.resolve(import.meta.dirname, '..'), realArchive = process.env.STYK_GAME_ART_JAVA;
const backend = await backendService.startDesktopHost({appRoot: root});
let browser;
try {
  browser = await chromium.launch({channel: 'chrome', headless: true});
  const page = await browser.newPage();
  const errors = []; page.on('pageerror', error => errors.push(error.message));
  if (realArchive) await page.route('**/__game-art/real.jar', route => route.fulfill({path: realArchive, contentType: 'application/java-archive'}));
  await page.goto(`${backend.origin}/tests/fixtures/blank.html`);
  const result = await page.evaluate(async ({game, pack, colors, real}) => {
    const {runGameArtJob} = await import('/src/game-art/extract-client.mjs');
    const bytes = base64 => Uint8Array.from(atob(base64), c => c.charCodeAt(0));
    const sha = async buffer => [...new Uint8Array(await crypto.subtle.digest('SHA-256', buffer))].map(v => v.toString(16).padStart(2, '0')).join('');
    const pixels = async (files, sha) => {
      const bitmap = await createImageBitmap(new Blob([files.get(sha)]), {premultiplyAlpha: 'none', colorSpaceConversion: 'none'});
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext('2d');
      context.drawImage(bitmap, 0, 0);
      return (x, y) => [...context.getImageData(x, y, 1, 1).data];
    };
    const checks = [];
    const check = (value, message) => { if (!value) throw new Error(message); checks.push(message); };

    const phases = new Set(), job = await runGameArtJob({source: new Blob([bytes(game)]), expect: 'game'}, {onProgress: p => phases.add(p.phase)});
    const files = new Map(job.pictures.map(p => [p.sha256, p.bytes]));
    check(job.pictures.every(p => p.bytes instanceof ArrayBuffer), 'pictures arrive as transferred bytes');
    for (const picture of job.pictures) check(await sha(picture.bytes) === picture.sha256, `picture ${picture.sha256.slice(0, 8)} is named by its SHA-256`);
    check(phases.has('blocks') && phases.has('atlas'), 'the job reports progress');
    const entry = key => job.catalogue.entries.find(e => e.key === key);
    const stone = await pixels(files, entry('block/glimmer_stone').picture);
    check(JSON.stringify(stone(5, 5)) === JSON.stringify(colors.stone), 'an indexed 4-bit picture decodes to its palette colour');
    const side = await pixels(files, entry('block/meadow_grass_block').picture), top = await pixels(files, entry('block/meadow_grass_block').top.picture);
    check(JSON.stringify(top(3, 3)) === JSON.stringify([200, 200, 200, 255]), 'a grey picture decodes to its grey');
    check(JSON.stringify(side(3, 2)) === JSON.stringify([78, 157, 39, 255]), 'a 16-bit overlay is tinted and composed over the side');
    check(JSON.stringify(side(3, 12)) === JSON.stringify(colors.dirtSide), 'the side shows through below the overlay');
    check(job.catalogue.atlas.count === 12 && files.has(job.catalogue.atlas.picture), 'the atlas is one of the pictures');

    const bedrock = await runGameArtJob({source: new Blob([bytes(pack)]), expect: 'pack'});
    const glimmer = bedrock.catalogue.entries.find(e => e.key === 'block/glimmer_stone');
    check(glimmer.frames === 2 && glimmer.frametime === 3, 'a Bedrock TGA flipbook is read');

    let failure;
    try { await runGameArtJob({source: new Blob(['not an archive'])}); } catch (error) { failure = error; }
    check(failure?.code === 'not-a-game-archive' && failure.messageKey === 'errors.gameArt.thisFileIsNotAGameArchive', 'a file that is not the game fails with its code and message');
    const controller = new AbortController(), pending = runGameArtJob({source: new Blob([bytes(game)])}, {signal: controller.signal});
    controller.abort(); failure = null;
    try { await pending; } catch (error) { failure = error; }
    check(failure?.code === 'cancelled', 'a cancelled job ends with cancelled');
    const again = await runGameArtJob({source: new Blob([bytes(game)])});
    check(again.catalogue.entries.length === job.catalogue.entries.length, 'a new job after a cancelled one reads the same catalogue');

    let realReport = null;
    if (real) {
      const blob = await (await fetch('/__game-art/real.jar')).blob(), started = performance.now();
      const {catalogue, pictures} = await runGameArtJob({source: blob, expect: 'game'});
      const {entries, ...rest} = catalogue;
      realReport = {ms: Math.round(performance.now() - started), ...rest, unplaced: rest.unplaced.length, problems: rest.problems.length,
        pictureBytes: pictures.reduce((n, p) => n + p.bytes.byteLength, 0), categories: Object.entries(entries.reduce((o, e) => ({...o, [`${e.kind}/${e.category}`]: (o[`${e.kind}/${e.category}`] ?? 0) + 1}), {}))};
    }
    return {checks, realReport};
  }, {game: Buffer.from(javaGame({exotic: true})).toString('base64'), pack: Buffer.from(bedrockPack()).toString('base64'), colors: COLORS, real: Boolean(realArchive)});
  assert.deepEqual(errors, []);
  for (const line of result.checks) console.log(`ok ${line}`);
  if (result.realReport) console.log('real archive:', JSON.stringify(result.realReport, null, 1));
  else console.log('real archive: not read (set STYK_GAME_ART_JAVA to a Java Edition client archive to read one)');
} finally {
  await browser?.close();
  backend.stop();
}
