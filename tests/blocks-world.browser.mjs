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

  // Animated Break and Place (docs/BLOCKS.md "Breaking, placing and drops"): with Animated on, a click makes an effect clip under the
  // block layer at the playhead and the key where the block changes, in one step; the cell is still there on the clip's first frame
  // and gone (or there) after its last, the timeline and the Effects panel show the clip under the layer, and one undo takes both away.
  const blockAt = (x, y, tick) => page.evaluate(([x, y, tick]) => {
    const layer = styk.editor.getLayer(styk.editor.activeLayerId), b = layer.blocks;
    return styk.editor._shown.blockAt({layer: layer.id, tick, x: b.origin.x + (x + .5) * b.cell, y: b.origin.y + (y + .5) * b.cell})?.id ?? null;
  }, [x, y, tick]);
  const effects = () => page.evaluate(id => ({clips: styk.editor.getVfxClips().filter(c => c.target.kind === 'layer' && c.target.id === id).map(c => ({start: c.start, duration: c.duration, type: c.effects[0].type})),
    keys: styk.editor.report._styk.layerSheet.tracks[id].keys.map(k => k.tick), depth: styk.editor._undo.length, label: styk.editor.undoLabel}), layer.id);
  const animated = async (tool, on) => {
    await key(tool === 'break' ? 'KeyE' : 'KeyB');
    if (await page.evaluate(tool => styk.drawing.blocks.effects.settings[tool].on, tool) !== on) await page.click('.stage-head [data-option="blocks-animated"]');
    await page.waitForFunction(([tool, on]) => styk.drawing.blocks.effects.settings[tool].on === on, [tool, on]);
  };
  await page.evaluate(() => styk.vfx.setVisible(true));
  await key('KeyE');
  check('Break offers selection for animation, not an unsynchronised effects lane', await page.locator('.stage-head [data-option="blocks-select-entity"]').isVisible());
  await page.evaluate(() => styk.editor.seek(2));
  const beforeBreak = await effects();
  // Existing projects with an older Break still play and let people edit its card.
  await page.evaluate(async () => styk.editor.addBlockEffect({kind: 'break', length: 12, cells: {x0: 3, y0: 14, x1: 3, y1: 14},
    cracks: await styk.drawing.blocks.effects.cracksEntry()}));
  await page.waitForFunction(n => styk.editor._undo.length === n + 1, beforeBreak.depth);
  const broke = await effects(), breakClip = broke.clips.at(-1);
  check('an animated Break makes one clip under the layer at the playhead', broke.clips.length === beforeBreak.clips.length + 1 && breakClip.type === 'blockBreak' && breakClip.start === 2, JSON.stringify(broke));
  check('and one key, where its cracks end', broke.keys.length === beforeBreak.keys.length + 1 && broke.keys.includes(14), JSON.stringify(broke.keys));
  check('in one step', broke.label === 'Break blocks', broke.label);
  const broken = [await blockAt(3, 14, 2), await blockAt(3, 14, 13), await blockAt(3, 14, 14), await blockAt(3, 14, breakClip.start + breakClip.duration - 1)];
  check('the cell is still there on the clip\'s first frame and until its key, and gone from the key to its last frame', JSON.stringify(broken) === JSON.stringify(['plain/grass', 'plain/grass', null, null]), JSON.stringify(broken));
  await page.evaluate(() => styk.editor.seek(8));
  await page.waitForTimeout(120);
  check('the timeline shows it in an effect lane under the block layer', await page.evaluate(id => styk.timeline.tracks.some(row => row.kind === 'vfx' && row.layerId === id), layer.id));
  const panel = await page.evaluate(() => ({clips: document.querySelectorAll('#vfx-panel .vfx-clip').length, name: document.querySelector('#vfx-panel .ui-target-name')?.textContent, layer: styk.editor.getLayer(styk.editor.activeLayerId)?.name}));
  check('the Effects panel lists it with the layer as its target', panel.clips === 1 && Boolean(panel.layer) && panel.name === panel.layer, JSON.stringify(panel));
  await page.screenshot({path: `${output}/animated-break.png`});
  // Its card: its few values first, and who collects the drop chosen from the figures on the frame.
  await page.click('#vfx-panel .vfx-clip [data-clip-action="select"]');
  await page.waitForSelector('#vfx-panel select[data-clip-collector]');
  const card = await page.evaluate(() => [...document.querySelectorAll('#vfx-panel .vfx-detail .ui-field-label, #vfx-panel .vfx-detail [data-clip-collector] option')].map(node => node.textContent.trim()).filter(Boolean));
  check('the Break card leads with Pieces, Drop and Collected by', ['Pieces', 'Drop', 'Collected by', 'Nobody'].every(word => card.includes(word)), JSON.stringify(card));
  const figure = await page.evaluate(() => styk.editor.evaluatedFrame.objects.find(o => !styk.editor.isBlockCarrier(o.unique_id))?.unique_id);
  await page.selectOption('#vfx-panel select[data-clip-collector]', String(figure));
  await page.waitForTimeout(80);
  check('choosing who collects the drop is one step on the clip', await page.evaluate(() => styk.editor.getVfxClips().at(-1).effects[0].params.collector) === figure && await undoLabel() !== 'Break blocks');
  await page.screenshot({path: `${output}/animated-break-card.png`});
  await page.keyboard.press('Control+KeyZ');
  await page.waitForTimeout(80);
  await page.keyboard.press('Control+KeyZ');
  await page.waitForTimeout(100);
  const unbroken = await effects();
  check('one undo takes the clip and its key away', JSON.stringify(unbroken.clips) === JSON.stringify(beforeBreak.clips) && JSON.stringify(unbroken.keys) === JSON.stringify(beforeBreak.keys) && await blockAt(3, 14, 4) === 'plain/grass', JSON.stringify(unbroken));
  await animated('place', true);
  await page.evaluate(() => styk.editor.seek(6));
  const beforePlace = await effects();
  await drag([[3, 13]]);
  await page.waitForFunction(n => styk.editor._undo.length === n + 1, beforePlace.depth);
  const placed = await effects(), placeClip = placed.clips.at(-1);
  check('an animated Place makes one clip and the key where its block arrives', placeClip?.type === 'blockPlace' && placeClip.start === 6 && placed.keys.length === beforePlace.keys.length + 1 && placed.keys.includes(9), JSON.stringify(placed));
  const current = await page.evaluate(() => styk.drawing.blocks.current?.id), cells = [await blockAt(3, 13, 6), await blockAt(3, 13, placeClip.start + placeClip.duration - 1)];
  check('the cell is empty on the clip\'s first frame and holds the block on its last', Boolean(current) && cells[0] === null && cells[1] === current, JSON.stringify({cells, current}));
  await page.keyboard.press('Control+KeyZ');
  await page.waitForTimeout(100);
  check('one undo takes the Place and its key away', JSON.stringify((await effects()).keys) === JSON.stringify(beforePlace.keys) && await blockAt(3, 13, 4) === null);
  await animated('place', false);
  await page.evaluate(() => { styk.vfx.setVisible(false); styk.editor.seek(0); });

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

  // A single click selects one painted tile. A drag still makes a rectangular selection.
  await page.evaluate(id => { styk.editor.selectSheetLayer(id); styk.timeline.selectTrack(id); styk.editor.seek(0); }, layer.id);
  await key('KeyE');
  await page.click('.stage-head [data-option="blocks-select-entity"]');
  // Use a non-default view so a missing pan or zoom transform cannot accidentally select the right cell.
  await page.evaluate(({cell, ox, oy}) => {
    const scale = 134 / cell;
    Object.assign(styk.state.view, {scale, x: 510 - (ox + 3.5 * cell) * scale, y: 272 - (oy + 14.5 * cell) * scale});
    styk.requestRender();
  }, layer);
  await drag([[3, 14]]);
  await page.waitForSelector('#inspector [data-draw-action="blocks-convert"]');
  const tile = await page.evaluate(() => styk.drawing.blocks.selectedTile);
  check('Select picks the painted cell through the current stage view', tile?.x === 3 && tile.y === 14, JSON.stringify(tile));
  const beforePromote = await effects();
  await page.screenshot({path: `${output}/selected-tile.png`});
  await page.click('#inspector [data-draw-action="blocks-convert"]');
  await page.waitForSelector('#inspector [data-entity-field="progress"]');
  const entity = await page.evaluate(() => ({uid: styk.editor.selectedUid, layer: styk.editor.activeLayerId, track: styk.timeline.selectedTrackId,
    draw: styk.drawing.active, progress: styk.editor.object?._stykBlock?.progress, depth: styk.editor._undo.length}));
  check('conversion selects a normal track in Animate in one undo', !entity.draw && entity.layer !== layer.id && entity.track === entity.layer &&
    entity.progress === 0 && entity.depth === beforePromote.depth + 1, JSON.stringify(entity));
  const slider = await page.locator('#inspector [data-entity-field="progress"]').boundingBox();
  await page.mouse.move(slider.x + 3, slider.y + slider.height / 2);
  await page.mouse.down();
  await page.mouse.move(slider.x + slider.width * 0.6, slider.y + slider.height / 2, {steps: 8});
  await page.mouse.up();
  const after = await page.evaluate(() => ({progress: styk.editor.object._stykBlock.progress, depth: styk.editor._undo.length}));
  check('the crack slider is a single undoable gesture', after.progress > 45 && after.progress < 75 && after.depth === entity.depth + 1, JSON.stringify(after));
  await page.screenshot({path: `${output}/entity-properties.png`});
  await page.click('[data-entity-action="restore"]');
  await page.fill('[data-entity-length]', '4'); await page.press('[data-entity-length]', 'Tab');
  await page.click('[data-entity-action="break"]');
  const shown = await page.evaluate(uid => [0, 2, 4, 2, 0].map(tick => {
    styk.editor.seek(tick);
    return styk.editor.evaluatedFrame.objects.find(o => o.unique_id === uid)?._stykBlock?.progress;
  }), entity.uid);
  check('the two pose keys scrub identically in either direction', JSON.stringify(shown) === '[0,50,100,50,0]', JSON.stringify(shown));
  check('the new action created no effects clip', (await effects()).clips.length === beforePromote.clips.length);
  await page.evaluate(uid => { styk.editor.seek(4); styk.editor.select(uid, -1); }, entity.uid);
  await page.waitForSelector('[data-entity-field="drop"]');
  await page.screenshot({path: `${output}/entity-drop.png`});
  await page.click('[data-entity-field="drop"]');
  check('the floating drop can be switched off', await page.evaluate(() => !styk.editor.object._stykBlock.drop));

  // From Animate, promote the adjacent painted tile on a different track without entering Draw.
  const neighbor = await page.evaluate(({cell, ox, oy}) => {
    const v = styk.state.view, box = document.getElementById('viewport').getBoundingClientRect();
    return {x: box.left + v.x + (ox + 2.5 * cell) * v.scale, y: box.top + v.y + (oy + 14.5 * cell) * v.scale};
  }, layer);
  await page.mouse.click(neighbor.x, neighbor.y, {button: 'right'});
  await page.getByRole('menuitem', {name: 'Convert to block entity'}).click({timeout: 6000});
  await page.waitForFunction(uid => styk.editor.selectedUid && styk.editor.selectedUid !== uid && styk.editor.object?._stykBlock, entity.uid, {timeout: 5000});
  check('Animate can convert a neighboring painted tile directly from the canvas', await page.evaluate(
    id => !styk.drawing.active && styk.timeline.selectedTrackId !== id && styk.editor.object._stykBlock.progress === 0, entity.layer));

  check('no page errors', errors.length === 0, errors.join('\n'));
  console.log(`blocks-world: ${checks.length} checks passed`);
} finally {
  await browser.close();
}
