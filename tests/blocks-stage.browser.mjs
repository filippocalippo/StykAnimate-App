// A block layer in the real stage (docs/BLOCKS.md "Block layers", docs/engine/blocks.md "Drawn"): a world of four blocks made by the
// test, drawn by the engine's renderer in the app, read back as pixels in a few cells: each cell shows its block's picture, the layer's
// darkening multiplies it, an empty cell shows what is behind, and far out a cell shows its block's mean colour; a paint stroke is drawn
// from the session's draft while it goes on, without a publication, then lands, and a cancelled one leaves nothing. The layers follow
// painter order: the blocks hide the figure under them and a translucent block shows it, until the two layers swap and the figure is in
// front, then Undo puts the blocks in front again, on the graphics device and on the processor (the stage drawn on the engine's
// workers), which show the same pixels. Nothing of any game.
//   npm run test:browser -- blocks-stage
import {chromium} from './support/playwright.mjs';
import assert from 'node:assert/strict';
import {mkdir, writeFile} from 'node:fs/promises';
import {fileURLToPath} from 'node:url';
import {rgbaPNG} from './support/zip-fixture.mjs';

const output = process.env.STYK_BLOCKS_ARTIFACTS || 'artifacts/blocks-stage/browser', checks = [], errors = [];
await mkdir(output, {recursive: true});
const check = (name, value, detail = '') => { assert.ok(value, `${name} ${detail}`); checks.push(name); console.log('PASS', name); };

const dataUrl = bytes => `data:image/png;base64,${Buffer.from(bytes).toString('base64')}`;
const RED = [220, 40, 40, 255], BLUE = [40, 60, 220, 255], GLASS = [120, 200, 255, 96];
// A black and white checker whose stored mean colour is green on purpose: a cell drawn in its mean colour is told from one drawn from its picture.
const pictures = {
  red: dataUrl(rgbaPNG(16, 16, () => RED)),
  blue: dataUrl(rgbaPNG(16, 16, () => BLUE)),
  checker: dataUrl(rgbaPNG(16, 16, (x, y) => ((x >> 1) + (y >> 1)) % 2 ? [255, 255, 255, 255] : [0, 0, 0, 255])),
  glass: dataUrl(rgbaPNG(16, 16, () => GLASS)),
};
const EMPTY = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=';
const CELL = 32, ORIGIN = 64;
/** Cell value at (x, y): red in columns 0 to 7 (but glass in column 5, rows 3 and 4), blue in 8 to 15, the checker in 16 to 23, rows 0 to
 * 5; the rest empty. */
const value = (x, y) => (y > 5 || x > 23 ? 0 : x === 5 && (y === 3 || y === 4) ? 4 : 1 + Math.floor(x / 8));

/** A document with a figure layer and a block layer above it whose one key shows a world of 24 by 6 cells; the figure, a thick upright
 * stick, stands under column 5 from row 1 to row 5 (scene x 240, y 96 to 256). */
function document() {
  const cells = Array.from({length: 4096}, (_, index) => value(index % 64, Math.floor(index / 64)));
  const carrier = {figure_type_id: 20, name: 'Blocks', segment_count: 1, segments: [{segment_id: 1, parent_id: 0, length: 1, angle_rad: 0, thickness: 0, bend_rad: 0, primitive_code: 2, segment_type: 'image', segment_kind: 'image',
    extra_u16: 0, extra_u8_a: 0, extra_u8_b: 0, aux_code: 0, flags: 2, color_rgb: [0, 0, 0], transparency: 0, visible: true, z_order: 0}], polyfills: [],
    image_assets: [{asset_index: 0, width: 1, height: 1, display_width: 1, display_height: 1, data_url: EMPTY}], _styk: {blocks: {version: 1, world: 'world-1'}}};
  const object = (uid, figure, x, y, angles) => ({object_slot: 0, unique_id: uid, figure_type_id: figure, root_x: x, root_y: y, scale: 1, color_override_raw: 0, field28: 0, angles, len_flag: 0, lengths: [], bend_flag: 0, bends: [], join: null});
  const frame = (id, duration, objects) => ({duration_raw: duration, background_id: 0, background_id_b: 0, background_mix: 0, camera: {is_default: true, x: 0, y: 0, scale: 1, angle_rad: 0},
    objects, object_draw_order: [0], object_draw_order_unique_ids: objects.map(o => o.unique_id), _styk: {frameId: id}});
  const stick = {figure_type_id: 1, name: 'Stick', segment_count: 1, segments: [{segment_id: 1, parent_id: 0, length: 160, angle_rad: -1.5707963267948966, thickness: 16, bend_rad: 0, primitive_code: 0,
    segment_type: 'line', segment_kind: 'line', aux_code: 0, flags: 0, color_rgb: [0, 0, 0], transparency: 0, visible: true, z_order: 0}], polyfills: []};
  const block = (id, name, url, mean) => ({id, name, data_url: url, frames: 1, frametime: 1, mean});
  return {version: 5, canvas_width: 640, canvas_height: 480, fps: 24, auto_easing: true, backgrounds: [], figure_types: [stick, carrier],
    keyframes: [frame('frame-1', 10, [object(1, 1, 240, 256, [-1.5707963267948966])])],
    _styk: {
      layers: {version: 1, nextId: 3, order: ['layer-1', 'layer-2'], byId: {'layer-1': {name: 'Layer 1', visible: true, locked: false},
        'layer-2': {name: 'Ground', visible: true, locked: false, blocks: {version: 1, cell: CELL, origin: {x: ORIGIN, y: ORIGIN}, shade: {darken: 0, tint: null}}}},
      assignments: {5: 'layer-2'}, defaultLayerId: 'layer-1', activeId: 'layer-1', fixed: {scene: {visible: true, locked: false}, camera: {visible: true, locked: false}}},
      layerSheet: {version: 1, duration: 10, nextId: 6, tracks: {
        scene: {end: 10, keys: [{id: 'cell-1', tick: 0, sourceTick: 0, interpolation: 'linear'}]},
        camera: {end: 10, keys: [{id: 'cell-2', tick: 0, sourceTick: 0, interpolation: 'linear'}]},
        'layer-1': {end: 10, keys: [{id: 'cell-3', tick: 0, sourceTick: 0, interpolation: 'linear', empty: false}]},
        'layer-2': {end: 10, keys: [{id: 'cell-4', tick: 0, interpolation: 'constant', value: {frameId: 'frame-2'}, empty: false}]}}},
      frameSources: {'frame-2': frame('frame-2', 1, [object(5, 20, 0, 0, [0])])},
      blockPalette: [block('test:red', 'Red', pictures.red, RED), block('test:blue', 'Blue', pictures.blue, BLUE), block('test:checker', 'Checker', pictures.checker, [0, 200, 0, 255]),
        block('test:glass', 'Glass', pictures.glass, GLASS)],
      blockWorlds: {'world-1': {version: 1, layer: 'layer-2', at: [0, 0], cells: [cells]}},
    }};
}

const browser = await chromium.launch({channel: 'chrome', headless: true});
/** A page of the app with the test's document open; with `processor`, its stage drawn on the engine's workers (the live parameter
 * `stage.processor`, set through the developer tools' early script as a profiling run sets it). */
async function openApp(processor) {
  const opened = await browser.newPage({viewport: {width: 1280, height: 900}});
  opened.on('pageerror', error => errors.push(error.message));
  if (processor) {
    await opened.addInitScript(() => { globalThis.__stykDevtoolsEnvironment = {parameters: {'stage.processor': 1}}; });
    await opened.addInitScript({path: fileURLToPath(new URL('../src/devtools/early.js', import.meta.url))});
  }
  await opened.goto(process.env.STYK_URL || 'http://127.0.0.1:47831');
  await opened.waitForFunction(() => window.styk?.ready);
  await opened.evaluate(doc => { styk.state.settings.autosaveSeconds = 0; styk.editor.load(doc); }, document());
  await opened.waitForFunction(() => styk.editor.report?._styk?.layers?.byId?.['layer-2']?.blocks);
  return opened;
}
let page = null;
/** The stage's pixel at viewport point `(x, y)` (CSS pixels), from a screenshot of the stage. */
async function stagePixels(points) {
  const shot = (await page.locator('#viewport').screenshot()).toString('base64');
  return page.evaluate(async ({shot, points}) => {
    const bytes = Uint8Array.from(atob(shot), c => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], {type: 'image/png'})), canvas = new OffscreenCanvas(bitmap.width, bitmap.height), context = canvas.getContext('2d');
    context.drawImage(bitmap, 0, 0);
    const ratio = bitmap.width / document.getElementById('viewport').getBoundingClientRect().width;
    return points.map(([x, y]) => Array.from(context.getImageData(Math.round(x * ratio), Math.round(y * ratio), 1, 1).data));
  }, {shot, points});
}
/** Sets the view (scene point p at viewport point p × scale + (x, y)) and waits until `test` holds of the pixels at `points`. */
async function view(scale, points, test, what) {
  await page.evaluate(scale => { Object.assign(styk.state.view, {x: 0, y: 0, scale}); styk.requestRender(); }, scale);
  const deadline = Date.now() + 20000;
  for (;;) {
    const pixels = await stagePixels(points);
    if (test(pixels)) return pixels;
    if (Date.now() > deadline) throw new Error(`${what}: ${JSON.stringify(pixels)} ${JSON.stringify(await page.evaluate(() => { const e = styk.state.renderer.stats.engine; return {prims: e.prims, chunks: e.blockChunks, view: styk.state.view, tick: styk.editor.tick, layer: styk.editor.activeLayerId}; }))}`);
    await page.waitForTimeout(100);
  }
}
const near = (pixel, rgb, tolerance = 12) => rgb.every((c, k) => Math.abs(pixel[k] - c) <= tolerance);
/** The viewport point of the middle of cell (x, y) at `scale`, with a nudge inside it. */
const centre = (x, y, scale, dx = .5, dy = .5) => [(ORIGIN + (x + dx) * CELL) * scale, (ORIGIN + (y + dy) * CELL) * scale];

/** The stick under a red cell (row 2), under the glass (row 4), and the glass beside it (over the artboard's white). */
const ORDER_POINTS = [[240, 144], [240, 208], [228, 208]];
const glassOver = under => [0, 1, 2].map(k => GLASS[k] * GLASS[3] / 255 + under[k] * (1 - GLASS[3] / 255));
/** Painter order in the stage of `page` (the overlay's handles lie at the stick's two ends, away from the points): the blocks above the
 * stick hide it and the glass shows it; once the layers swap the stick is in front of both; Undo puts the blocks in front again. */
async function paintersOrder(who) {
  const blocksInFront = pixels => near(pixels[0], RED) && near(pixels[1], glassOver([0, 0, 0])) && near(pixels[2], glassOver([255, 255, 255]));
  const above = await view(1, ORDER_POINTS, blocksInFront, `${who}: the block layer was never drawn above the figure`);
  check(`${who}: a block layer above a figure hides it where a block is, and a translucent block shows it`, blocksInFront(above), JSON.stringify(above));
  await page.locator('#viewport').screenshot({path: `${output}/${who}-blocks-in-front.png`});
  await page.evaluate(() => { styk.editor.reorderLayers(['layer-2', 'layer-1']); styk.requestRender(); });
  const stickInFront = pixels => near(pixels[0], [0, 0, 0]) && near(pixels[1], [0, 0, 0]) && near(pixels[2], glassOver([255, 255, 255]));
  const swapped = await view(1, ORDER_POINTS, stickInFront, `${who}: the figure never came in front once the layers swapped`);
  check(`${who}: once the layers swap, the figure is drawn over the blocks`, stickInFront(swapped), JSON.stringify(swapped));
  await page.locator('#viewport').screenshot({path: `${output}/${who}-figure-in-front.png`});
  await page.evaluate(() => { styk.editor.undo(); styk.requestRender(); });
  const undone = await view(1, ORDER_POINTS, blocksInFront, `${who}: Undo never put the blocks in front again`);
  check(`${who}: Undo puts the block layer in front again`, blocksInFront(undone), JSON.stringify(undone));
  return [above, swapped, undone];
}

/** A deterministic, made-up strip makes each crack stage directly measurable, without a game pack. */
async function entityPixels(who) {
  const cracks = {id: 'effect/cracks', name: 'Cracks', frames: 10, frametime: 1, mean: [0, 0, 0, 0],
    data_url: dataUrl(rgbaPNG(16, 160, (x, y) => x < 8 ? [10, 20 * (1 + Math.floor(y / 16)), 30, 255] : [0, 0, 0, 0]))};
  const uid = await page.evaluate(cracks => {
    const e = styk.editor; e.seek(0);
    const block = e.convertBlockEntity({layer: 'layer-2', x: 2, y: 2, cracks});
    e.animateBlockBreak({length: 4});
    e.select(null, -1); styk.requestRender();
    return block.unique_id;
  }, cracks);
  const pts = [centre(2, 2, 1, .2, .20), centre(2, 2, 1, .55, .65), centre(3, 2, 1), centre(2, 2, 1, .55, .85)];
  const seek = async (tick, check, message) => {
    await page.evaluate(t => { styk.editor.seek(t); styk.requestRender(); }, tick);
    return view(1, pts, p => check(p) && near(p[2], RED), who + ': ' + message);
  };
  const full = await seek(0, p => near(p[0], RED) && near(p[1], RED), 'promoted sprite missing');
  const half = await seek(2, p => near(p[0], [10, 100, 30]) && near(p[1], RED), 'no fifth crack stage');
  const drop = await seek(4, p => near(p[0], [255, 255, 255]) && near(p[1], RED), 'no hovering drop, or grid double-rendered');
  const raised = await seek(9, p => near(p[1], RED) && near(p[3], [255, 255, 255]), 'the held drop did not float');
  check(who + ': the lower edge of the held drop moves above the same point', near(drop[3], RED) && !near(raised[3], RED));
  const again = await seek(2, p => near(p[0], [10, 100, 30]), 'backward scrub was different');
  check(who + ': the sprite, crack and drop scrub independently of the adjacent tile', near(again[0], half[0]));
  if (who === 'device') {
    const samples = await page.evaluate(async points => {
      const {createExportFrameRenderer} = await import('/src/engine/engine-export.mjs');
      const e = styk.editor, stage = styk.state.renderer;
      const worker = createExportFrameRenderer({width: 640, height: 480, smoothing: 'sprites'}, {stage, revision: e.revision, range: [0, 9]});
      try {
        await worker.load(e.report);
        const samples = [];
        for (const tick of [0, 2, 4, 9, 2]) {
          const {data, width} = await worker.renderPixelsTick(tick);
          samples.push(points.map(([x, y]) => {
            const i = 4 * (Math.round(x) + width * Math.round(y));
            return Array.from(data.subarray(i, i + 4));
          }));
        }
        return samples;
      } finally { worker.dispose(); }
    }, pts);
    check('export worker: the full cell, intermediate crack and floating item agree with the stage even after seeking backwards',
      [full, half, drop, raised, again].every((pixels, i) => pixels.every((pixel, j) => near(pixel, samples[i][j], 4))), JSON.stringify(samples));
  }
  const box = await page.locator('#viewport').boundingBox();
  await page.mouse.click(box.x + pts[0][0], box.y + pts[0][1]);
  await page.waitForFunction(uid => styk.editor.selectedUid === uid, uid, {timeout: 5000});
  check(who + ': reselect the figure by its visible body, away from either handle', await page.locator('[data-entity-field="progress"]').isVisible());
  await page.evaluate(() => { styk.editor.seek(4); styk.editor.select(null, -1); styk.state.handles = false; styk.requestRender(); });
  await view(1, pts, p => near(p[1], RED) && near(p[0], [255, 255, 255]), who + ': drop not showing after deselection');
  await page.mouse.click(box.x + pts[1][0], box.y + pts[1][1]);
  await page.waitForFunction(uid => styk.editor.selectedUid === uid, uid, {timeout: 5000});
  check(who + ': the drop is the same selectable figure, even without handles', await page.locator('[data-entity-field="drop"]').isVisible());
  return [full, half, drop, raised];
}

try {
  page = await openApp(false);

  // At one scene unit a pixel: each cell is 32 pixels, each texel 2, each square of the checker 4 (black, then white).
  const points = [centre(2, 2, 1), centre(10, 2, 1), centre(2, 8, 1), centre(17, 2, 1, .05, .05), centre(17, 2, 1, .19, .05)];
  const near1 = await view(1, points, pixels => near(pixels[0], RED) && near(pixels[1], BLUE), 'the blocks never showed at zoom 1');
  check('a cell shows its block\'s picture', near(near1[0], RED) && near(near1[1], BLUE), JSON.stringify(near1));
  check('an empty cell shows what is behind the layer', !near(near1[2], RED) && !near(near1[2], BLUE) && near1[2][3] === 255, JSON.stringify(near1[2]));
  check('a picture is sampled at its nearest texel: black and white, never its mean', near(near1[3], [0, 0, 0]) && near(near1[4], [255, 255, 255]), JSON.stringify(near1.slice(3)));
  await page.locator('#viewport').screenshot({path: `${output}/zoom-1.png`});

  // The layer darkened by half: the red cell is half as bright.
  await page.evaluate(() => styk.editor.setBlockLayer('layer-2', {darken: .5}));
  const dark = await view(1, points, pixels => near(pixels[0], [110, 20, 20], 16), 'the darkening never showed');
  check('the layer\'s darkening multiplies its blocks', near(dark[0], [110, 20, 20], 16) && near(dark[1], [20, 30, 110], 16), JSON.stringify(dark.slice(0, 2)));
  await page.evaluate(() => styk.editor.undo());

  // A paint stroke (the Place tool's calls) is drawn from the session's draft while the pointer is down, with nothing published
  // per move; the commit lands it. Points are in the layer's own space (scene units before parallax).
  const middle = (x, y) => [ORIGIN + (x + .5) * CELL, ORIGIN + (y + .5) * CELL];
  const row8 = [centre(2, 8, 1), centre(4, 8, 1), centre(6, 8, 1), centre(8, 8, 1)];
  const before = await page.evaluate(([a, b]) => {
    const editor = styk.editor, revision = editor.revision;
    editor.beginBlockPaint({layer: 'layer-2', tool: 'place', block: 2});
    editor.updateBlockPaint({points: [a, b]});
    styk.requestRender();
    return revision;
  }, [middle(2, 8), middle(4, 8)]);
  const drafted = await view(1, row8, pixels => near(pixels[0], BLUE) && near(pixels[1], BLUE), 'the draft never showed');
  check('a paint stroke shows its cells while the pointer is down', near(drafted[0], BLUE) && near(drafted[1], BLUE) && !near(drafted[2], BLUE), JSON.stringify(drafted));
  await page.evaluate(([b, c]) => { styk.editor.updateBlockPaint({points: [b, c]}); styk.requestRender(); }, [middle(4, 8), middle(6, 8)]);
  const longer = await view(1, row8, pixels => near(pixels[2], BLUE), 'the next step never showed');
  const unpublished = await page.evaluate(revision => styk.editor.revision === revision, before);
  check('each step is drawn and nothing is published while the stroke goes on', near(longer[2], BLUE) && !near(longer[3], BLUE) && unpublished, JSON.stringify(longer));
  await page.locator('#viewport').screenshot({path: `${output}/paint-draft.png`});
  const committed = await page.evaluate(revision => { const landed = styk.editor.commitBlockPaint(); styk.requestRender(); return {landed, published: styk.editor.revision !== revision, label: styk.editor.undoLabel}; }, before);
  const after = await view(1, row8, pixels => near(pixels[0], BLUE) && near(pixels[2], BLUE), 'the committed world never showed');
  check('the commit lands the stroke as one entry and the stage shows the committed world', committed.published && committed.label === 'Place blocks' && near(after[1], BLUE), JSON.stringify({committed, after}));

  // A cancelled stroke shows while drawn and leaves nothing.
  const row9 = [centre(2, 9, 1), centre(3, 9, 1)];
  await page.evaluate(([a, b]) => { styk.editor.beginBlockPaint({layer: 'layer-2', tool: 'place', block: 1}); styk.editor.updateBlockPaint({points: [a, b]}); styk.requestRender(); }, [middle(2, 9), middle(3, 9)]);
  const open = await view(1, row9, pixels => near(pixels[0], RED), 'the cancelled stroke never showed');
  const depth = await page.evaluate(() => { const depth = styk.editor._undo.length; styk.editor.cancelBlockPaint(); styk.requestRender(); return depth; });
  const gone = await view(1, row9, pixels => !near(pixels[0], RED) && !near(pixels[1], RED), 'the cancelled stroke never went');
  check('a cancelled stroke is drawn while open and leaves no cell and no entry', near(open[0], RED) && await page.evaluate(depth => styk.editor._undo.length === depth, depth), JSON.stringify({open, gone}));

  // Far out a cell is 1.6 pixels: the checker is drawn in its mean colour (green), not as black and white texels.
  const far = [centre(20, 3, .05)];
  const mean = await view(.05, far, pixels => near(pixels[0], [0, 200, 0], 30), 'the mean colour never showed far out');
  check('a cell smaller than two pixels is drawn in its block\'s mean colour', near(mean[0], [0, 200, 0], 30), JSON.stringify(mean));
  await page.locator('#viewport').screenshot({path: `${output}/zoom-far.png`});

  const device = [...await paintersOrder('device'), ...await entityPixels('device')];
  await page.close();
  page = await openApp(true);
  check('the processor stage is on in the second page', await page.evaluate(() => styk.state.renderer.presentsLater === true));
  const processor = [...await paintersOrder('processor'), ...await entityPixels('processor')];
  check('the graphics device and the processor show the same pixels', device.every((pixels, k) => pixels.every((pixel, i) => near(pixel, processor[k][i], 3))), JSON.stringify({device, processor}));

  check('no uncaught errors in the page', errors.length === 0, JSON.stringify(errors));
  await writeFile(`${output}/result.json`, JSON.stringify({checks, errors, browser: browser.version()}, null, 2));
} catch (error) {
  await writeFile(`${output}/failure.json`, JSON.stringify({message: error.message, checks, errors}, null, 2));
  await page?.screenshot({path: `${output}/failure.png`});
  throw error;
} finally {
  await browser.close();
}
