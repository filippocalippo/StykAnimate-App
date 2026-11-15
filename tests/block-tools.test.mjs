// The block tools in Draw (docs/BLOCKS.md "In the interface", src/blocks/block-tools.mjs) on an editor the engine owns: each tool's
// gesture, made of the pointer events the stage hands over, is the editor's calls and lands as one history entry that undoes and
// redoes; a block chosen joins the document's palette under the id a build brought in gives it; carriers are never selected and never
// listed as figures. The stage is a stand-in that says where a pointer is in scene units. Blocks are the app's own plain ones, or
// made up for the test: nothing of any game.
import test from 'node:test';
import assert from 'node:assert/strict';
import {ownedEditorSync} from './support/owned-editor.mjs';
import {BlockTools} from '../src/blocks/block-tools.mjs';
import {loadBlocks, plainBlocks, makeSet} from '../src/blocks/block-catalogue.mjs';
import {mapStates} from '../src/blocks/structure-blocks.mjs';
import {createBlockLayer, nextBlockLayerName} from '../src/blocks/block-layers.mjs';
import {figureRow} from '../src/lazy-table.mjs';
import {figureRows} from '../src/figure-types.mjs';
import {normalizeEditorSettings} from '../src/settings.mjs';
import {gameArt} from '../src/blocks/app-context.mjs';

// No game art connected: the plain blocks the app makes.
gameArt({use: {status: async () => ({packs: []}), on: () => () => {}}});

globalThis.requestAnimationFrame ??= () => 0;
globalThis.cancelAnimationFrame ??= () => {};

const CELL = 24;
/** The middle of cell (x, y) of a new block layer (origin 0, cells of 24 units on the demo's 540-unit canvas). */
const at = (x, y) => ({x: x * CELL + CELL / 2, y: y * CELL + CELL / 2});

/** An owned editor with a block layer selected, and the block tools around it with a stand-in stage. */
async function setup({autoKey = false} = {}) {
  const {editor} = ownedEditorSync({demo: true, layerTimeline: true, propertyChannels: true}, null, {recorded: false});
  editor.autoKey = autoKey;
  const overlay = Object.assign(new EventTarget(), {style: {}, setPointerCapture() {}, hasPointerCapture: () => false, releasePointerCapture() {}});
  const state = {tool: 'drawing-brush', settings: normalizeEditorSettings({}), view: {x: 0, y: 0, scale: 1}, playing: false};
  const errors = [], said = [];
  const drawing = {active: true, point: event => ({x: event.x, y: event.y}), onView() {}};
  const tools = new BlockTools({drawing, editor, state, overlay, viewport: {focus() {}, clientWidth: 800, clientHeight: 600},
    onRender() {}, onOverlayRender() {}, onUI() {}, onError: error => errors.push(error), onStatus: (text, key) => said.push(key), beforeEdit() {}});
  await tools.ensureSet();
  const depth = editor._undo.length;
  const layer = createBlockLayer(editor, {tools});
  assert.equal(editor._undo.length, depth + 1, 'the layer and its first block are one step');
  assert.ok(tools.paletteValue(tools.current.id), 'the current block is in the palette with the new layer');
  const track = editor.report._styk.layerSheet.tracks[layer.id];
  assert.deepEqual([track.keys.map(key => key.tick), track.end], [[0], editor.totalTicks], 'its first key holds for the whole animation');
  assert.equal(tools.railMode(), 'blocks', 'a block layer selected in Draw shows the block tools');
  return {editor, tools, state, layer: layer.id, errors, said};
}

let pointer = 0;
const event = (type, point, extra = {}) => ({type, pointerId: extra.pointerId ?? pointer, button: 0, buttons: 1, timeStamp: performance.now() + (++pointer) / 1000,
  x: point.x, y: point.y, shiftKey: false, altKey: false, stopImmediatePropagation() {}, preventDefault() {}, ...extra});
/** A drag along `points` with the tool in use: down, moves, up. */
function drag(tools, points, extra = {}) {
  const id = ++pointer;
  tools.handle(event('pointerdown', points[0], {...extra, pointerId: id}));
  for (const point of points.slice(1)) tools.handle(event('pointermove', point, {...extra, pointerId: id}));
  tools.handle(event('pointerup', points.at(-1), {...extra, pointerId: id}));
}
/** The value of cell (x, y) in the world on show. */
const cell = (editor, layer, x, y) => editor._shown.blockAt({layer, x: x * CELL + CELL / 2, y: y * CELL + CELL / 2})?.value ?? 0;
const idAt = (editor, layer, x, y) => editor._shown.blockAt({layer, x: x * CELL + CELL / 2, y: y * CELL + CELL / 2})?.id ?? null;

/** Runs `gesture`, which must add one history entry, and checks one undo puts the document back and one redo makes it again. */
function oneStep(editor, gesture) {
  const depth = editor._undo.length, before = JSON.stringify(editor.serialize());
  gesture();
  assert.equal(editor._undo.length, depth + 1, 'one entry');
  const after = JSON.stringify(editor.serialize());
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo puts the document back');
  editor.redo();
  assert.equal(JSON.stringify(editor.serialize()), after, 'redo makes it again');
}

test('Place paints a stroke of the current block as one step; right-drag breaks; Shift continues in a straight line', async () => {
  const {editor, tools, layer, errors} = await setup();
  assert.equal(tools.tool, 'place');
  assert.equal(tools.current?.id, 'plain/grass', 'the hotbar starts on plain blocks with no game art');
  await tools.choose(plainBlocks().blocks.find(block => block.id === 'plain/stone'));
  assert.ok(tools.paletteValue('plain/stone'), 'a block chosen joins the palette at once, so the first stroke draws it');
  oneStep(editor, () => drag(tools, [at(1, 5), at(2, 5), at(4, 5)]));
  assert.equal(editor.undoLabel, 'Place blocks');
  for (const x of [1, 2, 3, 4]) assert.equal(idAt(editor, layer, x, 5), 'plain/stone', `cell (${x}, 5): the path walk fills every cell between points`);
  oneStep(editor, () => drag(tools, [at(2, 5), at(3, 5)], {button: 2, buttons: 2}));
  assert.equal(cell(editor, layer, 2, 5), 0, 'a right-drag while placing breaks');
  assert.equal(cell(editor, layer, 4, 5), tools.paletteValue('plain/stone'));
  drag(tools, [at(1, 8)]);
  oneStep(editor, () => drag(tools, [at(6, 8)], {shiftKey: true}));
  for (const x of [1, 3, 6]) assert.ok(cell(editor, layer, x, 8), `Shift drew the straight line from the last stroke (${x}, 8)`);
  assert.deepEqual(errors, []);
});

test('Break, Box, Fill and Pick are one step each, and Fill air leaves blocks alone', async () => {
  const {editor, tools, layer, said} = await setup();
  tools.setTool('box');
  oneStep(editor, () => drag(tools, [at(0, 0), at(3, 2), at(5, 3)]));
  for (const [x, y] of [[0, 0], [5, 3], [2, 1]]) assert.ok(cell(editor, layer, x, y), `the box covers (${x}, ${y})`);
  oneStep(editor, () => drag(tools, [at(1, 1), at(2, 2)], {button: 2, buttons: 2}));
  assert.equal(cell(editor, layer, 1, 1), 0, 'a right-drag box is air');
  tools.setTool('break');
  oneStep(editor, () => drag(tools, [at(4, 0), at(5, 0)]));
  assert.equal(cell(editor, layer, 4, 0), 0);
  // Fill: Replace same turns the joined cells of the one under the pointer; Fill air only fills empty ones.
  tools.setTool('fill');
  await tools.choose(plainBlocks().blocks.find(block => block.id === 'plain/water'));
  oneStep(editor, () => tools.handle(event('pointerdown', at(1, 1))));
  assert.equal(idAt(editor, layer, 2, 2), 'plain/water', 'the joined empty cells of the hole are filled');
  assert.equal(idAt(editor, layer, 0, 0), 'plain/grass', 'the box around it is left');
  tools.fillMode = 'air';
  const depth = editor._undo.length;
  tools.handle(event('pointerdown', at(0, 0)));
  assert.equal(editor._undo.length, depth, 'Fill air on a block changes nothing');
  assert.ok(said.includes('blocksWorld.fillAirOnABlock'), 'and says why');
  // Pick: the block under the pointer becomes the current block, and the active slot holds it.
  tools.setTool('pick');
  tools.handle(event('pointerdown', at(0, 0)));
  assert.equal(tools.current.id, 'plain/grass');
  assert.equal(tools.hotbar.ids[tools.slot], 'plain/grass');
  // Alt while placing picks too.
  tools.setTool('place');
  tools.handle(event('pointerdown', at(2, 2), {altKey: true}));
  assert.equal(tools.current.id, 'plain/water');
});

test('Select drags a rectangle, moves it, copies it with Copy or Alt, flips it and deletes it, each one step', async () => {
  const {editor, tools, layer} = await setup();
  tools.setTool('box');
  drag(tools, [at(0, 0), at(1, 0)]);
  await tools.choose(plainBlocks().blocks.find(block => block.id === 'plain/brick'));
  drag(tools, [at(1, 0), at(1, 0)]);
  tools.setTool('select');
  drag(tools, [at(0, 0), at(1, 0)]);
  assert.deepEqual({...tools.selection, layer: undefined}, {layer: undefined, x0: 0, y0: 0, x1: 1, y1: 0}, 'a rectangle of cells is selected');
  assert.equal(tools.optionsKey(), 'blocks:select:true', 'the selection\'s commands show in the tool options');
  assert.deepEqual(tools.toolOptions().flat().map(item => item.id), ['blocks-copy', 'blocks-flip-x', 'blocks-flip-y', 'blocks-delete']);
  oneStep(editor, () => drag(tools, [at(0, 0), at(2, 3)]));
  assert.equal(cell(editor, layer, 0, 0), 0, 'a move leaves its place empty');
  assert.equal(idAt(editor, layer, 3, 3), 'plain/brick', 'and lands two cells right and three down');
  assert.deepEqual({x0: tools.selection.x0, y0: tools.selection.y0, x1: tools.selection.x1, y1: tools.selection.y1}, {x0: 2, y0: 3, x1: 3, y1: 3}, 'the selection follows');
  oneStep(editor, () => drag(tools, [at(2, 3), at(2, 5)], {altKey: true}));
  assert.equal(idAt(editor, layer, 3, 3), 'plain/brick', 'Alt leaves the blocks where they were');
  assert.equal(idAt(editor, layer, 3, 5), 'plain/brick', 'and lands a copy');
  oneStep(editor, () => tools.toolOptionChange({id: 'blocks-flip-x'}));
  assert.equal(idAt(editor, layer, 2, 5), 'plain/brick', 'Flip horizontally mirrors the selection in place');
  assert.equal(idAt(editor, layer, 3, 5), 'plain/grass');
  oneStep(editor, () => tools.hotkey('delete'));
  assert.equal(cell(editor, layer, 2, 5) + cell(editor, layer, 3, 5), 0, 'Delete clears the selected cells');
  tools.deselect();
  assert.equal(tools.selection, null);
});

test('with Auto key an edit away from a key makes a key at the playhead; off, it edits the key on show', async () => {
  const {editor, tools, layer} = await setup({autoKey: true});
  const keys = () => editor.report._styk.layerSheet.tracks[layer].keys.map(key => key.tick);
  drag(tools, [at(0, 0)]);
  editor.sheetInsertKey([layer], 6, {blank: false});
  editor.seek(3);
  assert.deepEqual(keys(), [0, 6]);
  oneStep(editor, () => drag(tools, [at(5, 5)]));
  assert.deepEqual(keys(), [0, 3, 6], 'the stroke made a key at the playhead');
  assert.match(tools.exposureMessage.key, /exposure/);
  editor.autoKey = false;
  editor.seek(4);
  drag(tools, [at(7, 7)]);
  assert.deepEqual(keys(), [0, 3, 6], 'without Auto key the stroke edits the key on show');
  editor.seek(3);
  assert.ok(cell(editor, layer, 7, 7), 'which shows from its key');
});

test('the hotbar\'s keys choose its slots, the slots and recent blocks are kept as ids, and Fit frames the blocks', async () => {
  const {editor, tools, state, layer} = await setup();
  assert.equal(tools.hotkey('blocks-slot-3'), true);
  assert.equal(tools.current.id, 'plain/stone');
  assert.equal(tools.slot, 2);
  assert.equal(tools.hotkey('blocks-box'), true);
  assert.equal(state.tool, 'blocks-box');
  await tools.choose(plainBlocks().blocks.find(block => block.id === 'plain/lava'));
  assert.equal(state.settings.blocksHotbar[2], 'plain/lava', 'choosing a block puts it in the active slot, as the game\'s inventory does');
  assert.equal(state.settings.blocksRecent[0], 'plain/lava');
  assert.deepEqual(normalizeEditorSettings({blocksHotbar: ['a', 3, null, 'b'], blocksRecent: ['x', 'x', 7]}).blocksHotbar, ['a', null, null, 'b']);
  assert.deepEqual(normalizeEditorSettings({blocksRecent: ['x', 'x', 7]}).blocksRecent, ['x']);
  tools.setTool('place');
  drag(tools, [at(40, 2), at(44, 2)]);
  state.view = {x: 0, y: 0, scale: 1};
  assert.equal(tools.fitWorld(), true);
  const middle = {x: state.view.x + 42.5 * CELL * state.view.scale, y: state.view.y + 2.5 * CELL * state.view.scale};
  assert.ok(Math.abs(middle.x - 400) < 2 && Math.abs(middle.y - 300) < 2, `the blocks are in the middle of the stage: ${JSON.stringify(middle)}`);
  assert.deepEqual(tools.gridCells(), {spacing: CELL, x: 0, y: 0}, 'the grid aligns to the layer\'s cells');
  assert.ok(editor.getLayer(layer).blocks);
});

test('a block from game art joins the palette under the id a build brought in gives it', async () => {
  const entry = {key: 'block/test_rock', kind: 'block', name: 'Test Rock', category: 'Stone', mean: '#808080', picture: 'f'.repeat(64), width: 16, height: 16, pack: 'pack-1', transparency: 'opaque'};
  const service = {status: async () => ({packs: [{id: 'pack-1', kind: 'game'}]}), catalogue: async () => ({packs: [{id: 'pack-1', label: 'Test'}], entries: [entry], get: key => (key === entry.key ? entry : null)}),
    atlas: async () => null, picture: async () => { throw new Error('no pictures in this test'); }, on: () => () => {}};
  const set = await loadBlocks(service);
  assert.equal(set.source, 'game');
  const built = mapStates([{name: 'minecraft:test_rock', properties: {}}], 'front', new Map([[entry.key, entry]])).blocks[0];
  assert.equal(set.byId.get(built.id)?.name, 'Test Rock', 'the palette and a build use one id for one block');
  assert.deepEqual(set.find('rock').map(block => block.id), ['block/test_rock']);
  assert.deepEqual(set.find('', 'Wood'), []);
  assert.deepEqual(makeSet(plainBlocks().blocks).find('', 'recent', ['plain/log', 'plain/dirt']).map(block => block.id), ['plain/log', 'plain/dirt'], 'Recent lists the blocks used last, newest first');
  // Search puts the block named what was typed first, then the names that start with it, among 1,100 a few letters find.
  const named = makeSet(['Infested Stone Bricks', 'Cobblestone', 'Stone Bricks', 'Stone', 'Dark Oak Log', 'Oak Log'].map((name, i) => ({key: `k${i}`, id: `k${i}`, name, category: 'Building'})));
  assert.deepEqual(named.find('stone').map(block => block.name), ['Stone', 'Stone Bricks', 'Infested Stone Bricks', 'Cobblestone']);
  assert.deepEqual(named.find('oak log').map(block => block.name), ['Oak Log', 'Dark Oak Log']);
});

test('the engine\'s refusal of a block edit is said as the person\'s precondition, not an app failure', async () => {
  const {editor, tools, said} = await setup();
  const failures = [];
  tools.onError = error => failures.push(error);
  tools.setTool('fill');
  // A fill in open air reaches past the cap: refused, nothing changed.
  const depth = editor._undo.length;
  tools.handle(event('pointerdown', at(5, 5)));
  assert.equal(editor._undo.length, depth);
  assert.ok(failures.length === 0 || failures.every(error => error.messageKey), JSON.stringify(said));
  const {asUserAction} = await import('../src/blocks/block-tools.mjs');
  const {UserActionError} = await import('../src/user-action-error.mjs');
  const refusal = Object.assign(new Error('too large'), {messageKey: 'errors.blocks.theAreaToFillIsTooLarge', messageParams: {cells: 65536}});
  const made = asUserAction(refusal);
  assert.ok(made instanceof UserActionError && made.messageKey === refusal.messageKey && made.messageParams.cells === 65536);
  const other = new Error('a bug');
  assert.equal(asUserAction(other), other, 'anything else stays what it was');
});

test('a block layer\'s carrier is never selected or listed as a figure', async () => {
  const {editor, tools, layer} = await setup();
  drag(tools, [at(0, 0), at(5, 0)]);
  const carrier = editor.evaluatedFrame.objects.find(object => editor.layerForUid(object.unique_id) === layer).unique_id;
  assert.ok(editor.isBlockCarrier(carrier));
  editor.select(carrier);
  assert.equal(editor.selectedUid, null, 'a click never selects it');
  editor.selectMany(editor.evaluatedFrame.objects.map(object => object.unique_id));
  assert.ok(editor.selectedUids.size > 0 && !editor.selectedUids.has(carrier), 'Select all leaves it out');
  editor.selectMarquee([carrier]);
  assert.equal(editor.selectedUids.size, 0, 'a box selection leaves it out');
  editor.selectSheetLayer(layer);
  assert.equal(editor.selectedUids.size, 0, 'selecting its row selects the layer alone');
  const kinds = figureRows(editor.report.figure_types).map(row => row.kind);
  assert.ok(kinds.includes('Blocks'), 'the engine\'s row names the carrier\'s kind Blocks');
  assert.equal(figureRow({figure_type_id: 9, image_assets: [{}], _styk: {blocks: {version: 1, world: 'world-1'}}}).kind, 'Blocks', 'and so does the interface\'s');
  assert.equal(nextBlockLayerName(editor), 'Blocks 2');
});

test('Animated Break and Place make an effect clip and its key at the playhead from a click, and a drag one for each cell it crosses', async () => {
  const {pictureSummary} = await import('../src/blocks/block-layer-settings.mjs');
  const {editor, tools, layer, errors} = await setup();
  tools.setTool('place');
  drag(tools, [at(1, 5), at(6, 5)]);
  const blocks = editor.report._styk.blockPalette.length, summary = pictureSummary(tools).count;
  // Break, Animated on: the stage header shows it with its length.
  tools.setTool('break');
  assert.deepEqual(tools.toolOptions().flat().map(item => item.id), ['blocks-animated', 'blocks-animated-length']);
  assert.ok(tools.toolOptionChange({id: 'blocks-animated', value: true}) && tools.toolOptionChange({id: 'blocks-animated-length', value: 6}));
  assert.equal(tools.optionsKey(), 'blocks:break:false:true', 'the options are made again when Animated changes');
  editor.seek(2);
  const depth = editor._undo.length;
  drag(tools, [at(2, 5), at(3, 5), at(4, 5)]);
  await new Promise(resolve => setTimeout(resolve, 50));
  assert.deepEqual(errors, []);
  assert.equal(editor._undo.length, depth + 1, 'one step');
  const clips = editor.getVfxClips().filter(clip => clip.target.kind === 'layer' && clip.target.id === layer);
  assert.deepEqual(clips.map(clip => [clip.effects[0].type, clip.start, clip.effects[0].params.x, clip.effects[0].params.y]), [['blockBreak', 2, 2, 5], ['blockBreak', 2, 3, 5], ['blockBreak', 2, 4, 5]]);
  const keys = editor.report._styk.layerSheet.tracks[layer].keys.map(key => key.tick);
  assert.ok(keys.includes(8), `a key where the cracks end: ${keys}`);
  assert.equal(editor.report._styk.blockPalette.length, blocks + 1, 'the cracks joined the palette');
  assert.equal(pictureSummary(tools).count, summary, 'and are not counted as a block');
  editor.seek(8);
  assert.deepEqual([2, 3, 4].map(x => cell(editor, layer, x, 5)), [0, 0, 0], 'the blocks are gone from the key on');
  editor.undo();
  assert.equal(editor.getVfxClips().length, 0, 'one undo takes the clips and the key away');
  // Place with Animated on: the current block, at the playhead; a right-drag with Place still breaks at once.
  tools.setTool('place');
  tools.toolOptionChange({id: 'blocks-animated', value: true});
  editor.seek(1);
  drag(tools, [at(9, 4)]);
  await new Promise(resolve => setTimeout(resolve, 50));
  const placed = editor.getVfxClips().at(-1);
  assert.deepEqual([placed.effects[0].type, placed.start, placed.effects[0].params.x], ['blockPlace', 1, 9]);
  const before = editor.getVfxClips().length;
  drag(tools, [at(1, 5)], {button: 2});
  assert.equal(editor.getVfxClips().length, before, 'a right-drag makes no clip');
});
