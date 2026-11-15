// Building a world in the app (docs/BLOCKS.md "In the interface"): in a real page, Draw makes a block layer from its + corner list,
// paints it with each block tool through real pointer events (Place, Break, Box, Fill, Select and its move, Pick), picks blocks from
// the palette by search and by a hotbar key, undoes, keys an edit with Auto key, and brings in a made-up build through File ›
// Import and its dialog. Every check reads the editor's own state (`blockAt`), never pixels. The blocks are the app's own plain
// ones and the build's are made up: nothing of any game.
//   npm run test:browser -- blocks-world
import {chromium} from './support/playwright.mjs';
import assert from 'node:assert/strict';
import {mkdir} from 'node:fs/promises';
import {house, sponge} from './support/builds-fixture.mjs';

const output = process.env.STYK_BLOCKS_ARTIFACTS || 'artifacts/blocks-world/browser', checks = [], errors = [];
await mkdir(output, {recursive: true});
const check = (name, value, detail = '') => { assert.ok(value, `${name} ${detail}`); checks.push(name); console.log('PASS', name); };

const browser = await chromium.launch({channel: 'chrome', headless: true});
const page = await browser.newPage({viewport: {width: 1440, height: 900}});
page.on('pageerror', error => errors.push(error.message));
page.on('dialog', dialog => dialog.dismiss());

/** The block layer's state: its id, cell size and origin. */
const layerInfo = () => page.evaluate(() => {
  const layer = styk.editor.getLayer(styk.editor.activeLayerId);
  return layer?.blocks ? {id: layer.id, cell: layer.blocks.cell, ox: layer.blocks.origin.x, oy: layer.blocks.origin.y} : null;
});
/** The page point of the middle of cell (x, y) of the active block layer, through the stage's view. */
async function cellPoint(x, y) {
  return page.evaluate(([x, y]) => {
    const layer = styk.editor.getLayer(styk.editor.activeLayerId).blocks, view = styk.state.view, box = document.getElementById('viewport').getBoundingClientRect();
    const wx = layer.origin.x + (x + .5) * layer.cell, wy = layer.origin.y + (y + .5) * layer.cell;
    return {x: box.left + view.x + wx * view.scale, y: box.top + view.y + wy * view.scale};
  }, [x, y]);
}
/** The block id of cell (x, y) of the active layer at the playhead (null for empty). */
const blockId = (x, y) => page.evaluate(([x, y]) => {
  const layer = styk.editor.getLayer(styk.editor.activeLayerId), b = layer.blocks;
  return styk.editor._shown.blockAt({layer: layer.id, x: b.origin.x + (x + .5) * b.cell, y: b.origin.y + (y + .5) * b.cell})?.id ?? null;
}, [x, y]);
/** A drag of the mouse through the middles of `cells`, with `button` held. */
async function drag(cells, {button = 'left', steps = 4} = {}) {
  const points = [];
  for (const [x, y] of cells) points.push(await cellPoint(x, y));
  await page.mouse.move(points[0].x, points[0].y);
  await page.mouse.down({button});
  for (const point of points.slice(1)) await page.mouse.move(point.x, point.y, {steps});
  await page.mouse.up({button});
  await page.waitForTimeout(60);
}
const key = async name => { await page.keyboard.press(name); await page.waitForTimeout(40); };
const undoLabel = () => page.evaluate(() => styk.editor.undoLabel);
const tool = () => page.evaluate(() => styk.state.tool);

try {
  await page.goto(process.env.STYK_URL || 'http://127.0.0.1:47831');
  await page.waitForFunction(() => window.styk?.ready, null, {timeout: 60000});
  await page.evaluate(() => { styk.state.settings.autosaveSeconds = 0; });
  await page.click('[data-workspace-mode="draw"]');
  await page.waitForFunction(() => styk.drawing.active);

  // New block layer from Draw's + corner list: selected, its row selected, the rail's block tools, the palette in Properties.
  await page.locator('.rail-slot .rail-tick').first().click();
  await page.getByRole('menuitem', {name: 'New block layer'}).click();
  await page.waitForFunction(() => styk.drawing.blocks.active && styk.drawing.blocks.current && document.querySelector('.blocks-palette canvas'));
  const layer = await layerInfo();
  check('New block layer makes a block layer and selects it', Boolean(layer));
  check('its timeline row is the selected one', await page.evaluate(id => styk.timeline.selectedTrackId === id, layer.id));
  const rail = await page.evaluate(() => [...document.querySelectorAll('.tool-dock [data-tool]')].filter(button => !(button.closest('.rail-slot, .tweener-tool') ?? button).hidden).map(button => button.dataset.tool));
  check('the rail shows the block tools', JSON.stringify(rail) === JSON.stringify(['blocks-place', 'blocks-break', 'blocks-fill', 'blocks-box', 'blocks-select', 'blocks-pick', 'hand']), JSON.stringify(rail));
  check('the stage header shows the current block and the hotbar', await page.locator('.stage-head .blocks-current').isVisible() && await page.locator('.stage-head .blocks-slot').count() === 9);
  await page.screenshot({path: `${output}/rest.png`});

  // Place: a stroke of grass, drawn from the draft while the pointer is down, nothing published, one step at the end.
  const revision = await page.evaluate(() => styk.editor.revision);
  const start = await cellPoint(2, 14), end = await cellPoint(20, 14);
  await page.mouse.move(start.x, start.y);
  await page.mouse.down();
  await page.mouse.move(end.x, end.y, {steps: 12});
  check('nothing is published while a stroke is drawn', await page.evaluate(r => styk.editor.revision === r, revision));
  await page.screenshot({path: `${output}/mid-stroke.png`});
  await page.mouse.up();
  await page.waitForTimeout(60);
  check('Place lands the stroke as one step', await undoLabel() === 'Place blocks' && await blockId(2, 14) === 'plain/grass' && await blockId(20, 14) === 'plain/grass' && await blockId(11, 14) === 'plain/grass');

  // Break (E) and a right-drag while placing.
  await key('KeyE');
  check('E is Break', await tool() === 'blocks-break');
  await drag([[4, 14], [6, 14]]);
  check('Break empties the cells it passes', await blockId(5, 14) === null && await blockId(7, 14) === 'plain/grass');
  await key('KeyB');
  await drag([[9, 14], [10, 14]], {button: 'right'});
  check('a right-drag while placing breaks', await blockId(9, 14) === null && await blockId(10, 14) === null);

  // The hotbar's keys, then Box (U) and a box of air with the right button, then Fill (G) inside it.
  await key('Digit3');
  check('a number key chooses its hotbar slot', await page.evaluate(() => styk.drawing.blocks.current?.id) === 'plain/stone');
  await key('KeyU');
  await page.mouse.move((await cellPoint(30, 5)).x, (await cellPoint(30, 5)).y);
  await page.mouse.down();
  const corner = await cellPoint(36, 10);
  await page.mouse.move(corner.x, corner.y, {steps: 6});
  await page.screenshot({path: `${output}/box.png`});
  await page.mouse.up();
  await page.waitForTimeout(60);
  check('Box fills the rectangle dragged', await blockId(30, 5) === 'plain/stone' && await blockId(36, 10) === 'plain/stone' && await blockId(33, 7) === 'plain/stone');
  await drag([[31, 6], [35, 9]], {button: 'right'});
  check('a right-drag box is air', await blockId(33, 7) === null && await blockId(30, 5) === 'plain/stone');
  await key('Digit9');
  await key('KeyG');
  await drag([[33, 7]]);
  check('Fill fills the joined empty cells inside the box', await blockId(31, 6) === 'plain/water' && await blockId(35, 9) === 'plain/water' && await blockId(30, 5) === 'plain/stone');

  // The palette: search, then a click on the one tile left; the category.
  await key('KeyB');
  await page.fill('.blocks-palette-search input', 'brick');
  await page.waitForTimeout(80);
  const grid = await page.locator('.blocks-palette-grid').boundingBox();
  await page.mouse.move(grid.x + 18, grid.y + 18);
  await page.waitForTimeout(80);
  await page.mouse.click(grid.x + 18, grid.y + 18);
  await page.waitForTimeout(80);
  check('a block found by search and clicked becomes the current block', await page.evaluate(() => styk.drawing.blocks.current?.id) === 'plain/brick');
  check('and joins the palette at once', await page.evaluate(() => styk.editor.report._styk.blockPalette.some(entry => entry.id === 'plain/brick')));
  await page.screenshot({path: `${output}/palette-search.png`});
  await page.fill('.blocks-palette-search input', '');
  await page.selectOption('.blocks-palette-category select', 'Stone');
  await page.waitForTimeout(80);
  check('a category keeps its blocks', await page.evaluate(() => styk.drawing.blocks.palette.list.every(block => block.category === 'Stone') && styk.drawing.blocks.palette.list.length === 3));
  await page.selectOption('.blocks-palette-category select', 'all');
  await page.locator('.blocks-palette-grid').focus();
  await key('Home');
  await key('ArrowRight');
  await key('Enter');
  check('the grid\'s arrow keys and Enter choose a block', await page.evaluate(() => styk.drawing.blocks.current?.id) === 'plain/dirt');
  await drag([[2, 12], [4, 12]]);
  check('the chosen block is painted', await blockId(3, 12) === 'plain/dirt');

  // Undo takes the last stroke back in one step.
  await page.keyboard.press('Control+KeyZ');
  await page.waitForTimeout(80);
  check('Undo takes the stroke back', await blockId(3, 12) === null && await blockId(2, 14) === 'plain/grass');
  await page.keyboard.press('Control+Shift+KeyZ');
  await page.waitForTimeout(80);
  check('Redo puts it back', await blockId(3, 12) === 'plain/dirt');

  // Pick (I) takes the block under the pointer; Alt while placing does too.
  await key('KeyI');
  await drag([[33, 7]]);
  check('Pick takes the block under the pointer', await page.evaluate(() => styk.drawing.blocks.current?.id) === 'plain/water');
  await key('KeyB');
  const stone = await cellPoint(30, 5);
  await page.keyboard.down('Alt');
  await page.mouse.click(stone.x, stone.y);
  await page.keyboard.up('Alt');
  check('Alt-click while placing picks', await page.evaluate(() => styk.drawing.blocks.current?.id) === 'plain/stone');

  // Select (L): a rectangle, a move inside it, then Delete.
  await key('KeyL');
  await drag([[29, 4], [37, 11]]);
  check('Select drags out a rectangle of cells', await page.evaluate(() => { const s = styk.drawing.blocks.selection; return s && s.x0 === 29 && s.y0 === 4 && s.x1 === 37 && s.y1 === 11; }));
  check('the selection\'s commands show in the stage header', await page.locator('.stage-head [data-option="blocks-delete"]').isVisible());
  const from = await cellPoint(33, 7), to = await cellPoint(43, 7);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, {steps: 8});
  await page.screenshot({path: `${output}/moving.png`});
  await page.mouse.up();
  await page.waitForTimeout(80);
  check('a drag inside the selection moves its blocks as one step', await blockId(30, 5) === null && await blockId(40, 5) === 'plain/stone' && await undoLabel() !== 'Place blocks');
  await key('Delete');
  check('Delete clears the selection', await blockId(40, 5) === null && await blockId(43, 7) === null);

  // Auto key: an edit on a later frame makes a key there.
  await key('KeyB');
  await page.evaluate(() => { styk.editorSettings?.commit?.({autoKey: true}); styk.settingsUI.commit({autoKey: true}); });
  await page.waitForFunction(() => styk.editor.autoKey === true);
  await page.evaluate(() => styk.editor.seek(5));
  await drag([[2, 20], [5, 20]]);
  const keys = await page.evaluate(id => styk.editor.report._styk.layerSheet.tracks[id].keys.map(key => key.tick), layer.id);
  check('with Auto key an edit away from a key makes a key at the playhead', keys.includes(5), JSON.stringify(keys));
  await page.evaluate(() => { styk.editor.seek(0); styk.settingsUI.commit({autoKey: false}); });
  check('the key before keeps its world', await blockId(3, 20) === null);
  await page.screenshot({path: `${output}/timeline.png`});

  // A made-up build through File › Import: the dialog, Bring in, one step, a new block layer.
  const bytes = sponge(house());
  const depth = await page.evaluate(() => styk.editor._undo.length);
  await page.setInputFiles('#file-input', {name: 'test-house.schem', mimeType: 'application/octet-stream', buffer: Buffer.from(bytes)});
  await page.waitForSelector('#blocks-build[open]');
  await page.waitForFunction(() => !document.querySelector('#blocks-build-go').disabled, null, {timeout: 20000});
  await page.waitForTimeout(300);
  await page.screenshot({path: `${output}/build-dialog.png`});
  await page.locator('#blocks-build .blocks-build-choice [data-value="back"]').click();
  await page.waitForTimeout(400);
  await page.click('#blocks-build-go');
  await page.waitForFunction(() => !document.querySelector('#blocks-build[open]'), null, {timeout: 20000});
  const brought = await page.evaluate(depth => {
    const layer = styk.editor.getLayer(styk.editor.activeLayerId), world = layer?.blocks;
    return {name: layer?.name, blocks: Boolean(world), steps: styk.editor._undo.length - depth, label: styk.editor.undoLabel,
      palette: styk.editor.report._styk.blockPalette.filter(entry => entry.id.startsWith('block/')).length};
  }, depth);
  check('Bring in makes a block layer named after the build, in one step', brought.blocks && brought.name === 'test-house' && brought.steps === 1, JSON.stringify(brought));
  check('the build\'s blocks join the palette under their catalogue ids', brought.palette > 0, JSON.stringify(brought));
  await page.keyboard.press('Control+KeyZ');
  await page.waitForTimeout(100);
  check('one undo takes the whole build back', await page.evaluate(name => !styk.editor.layers.some(layer => layer.name === name), 'test-house'));

  check('no page errors', errors.length === 0, errors.join('\n'));
  console.log(`blocks-world: ${checks.length} checks passed`);
} finally {
  await browser.close();
}
