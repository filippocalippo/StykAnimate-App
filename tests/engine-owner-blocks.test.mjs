// Block layers on an editor the engine owns (docs/engine/blocks.md, docs/BLOCKS.md "Block layers"): every structure command is one history
// entry that undoes and redoes, in verify mode (the session's document and the read view are compared after every call), and the read view
// never holds a world: the worlds are a lazy table whose records the interface does not read, and a patch names the worlds a call changed.
// The pictures are made for the test: nothing of any game.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {tableOf} from '../src/lazy-table.mjs';
import {ownedEditorSync} from './support/owned-editor.mjs';
import {nodeEngine} from './support/engine-node.mjs';

const options = {demo: false, layerTimeline: true, propertyChannels: true};
const fixture = JSON.parse(readFileSync(new URL('../engine/tests/edit/sheet-movieclip.document.json', import.meta.url), 'utf8'));
/** A 16 × 16 picture in two greys, and a strip of four 16 × 16 frames. */
const STONE = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAALElEQVR4nGPo6en5j4wrKipQMCF5hmFgAKka0OWHgwEDHwsDb8DAx8KAGwAAvUOFHwp2QV4AAAAASUVORK5CYII=';
const WATER = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAABACAYAAAATffeWAAAAPElEQVR4nO3MMREAIBADwZeDHIQhAhEnAlmISJe5YtudtR+JMTAwKAogYWBg0BRcEgYGBk3BIWFgYFATfOsAWGof//yiAAAAAElFTkSuQmCC';

/** The document's state after `run`, undone, and redone: undo puts back the state before, redo the state after. */
function undoable(editor, run) {
  const before = JSON.stringify(editor.serialize());
  const result = run();
  const after = JSON.stringify(editor.serialize());
  assert.notEqual(after, before, 'the call changed the document');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'undo puts the document back');
  editor.redo();
  assert.equal(JSON.stringify(editor.serialize()), after, 'redo makes the change again');
  return result;
}

/** The world each key of the layer `id` shows, by reading the carrier its frame holds. */
function keyedWorlds(editor, id) {
  const report = editor.report, figures = report.figure_types;
  return report._styk.layerSheet.tracks[id].keys.map(key => {
    const object = key.value?.frameId ? report._styk.frameSources[key.value.frameId]?.objects?.[0] : null;
    const figure = object && figures.find(f => f.figure_type_id === object.figure_type_id);
    return figure?._styk?.blocks?.world ?? null;
  });
}

const refusedWith = key => error => error.messageKey === key;

test('a block layer is made with its first key showing an empty world, its settings change, and its keys copy and paste, each one entry', () => {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false});
  const layer = undoable(editor, () => editor.createBlockLayer('Wall', {cell: 32, darken: 0.5}));
  assert.deepEqual(layer.blocks, {version: 1, cell: 32, origin: {x: 0, y: 0}, shade: {darken: 0.5, tint: null}});
  assert.equal(editor.getLayer(layer.id).name, 'Wall');
  assert.deepEqual(editor.report._styk.layers.byId[layer.id].blocks, layer.blocks);
  const [first] = keyedWorlds(editor, layer.id);
  assert.ok(first, 'the first key shows a world');
  assert.deepEqual(Object.keys(editor.report._styk.blockWorlds), [first]);
  assert.deepEqual(JSON.parse(JSON.stringify(editor.report._styk.blockWorlds[first])), {version: 1, layer: layer.id, at: [], cells: []});

  undoable(editor, () => editor.setBlockLayer(layer.id, {cell: 24, origin: {x: 8, y: -16}, tint: '#aabbcc'}));
  assert.deepEqual(editor.report._styk.layers.byId[layer.id].blocks, {version: 1, cell: 24, origin: {x: 8, y: -16}, shade: {darken: 0.5, tint: '#aabbcc'}});
  assert.throws(() => editor.setBlockLayer(layer.id, {cell: 200}), refusedWith('errors.blocks.invalidBlockLayerSettings'));

  // A copy inside the first key's hold, a blank key after it, the next frame as a copy, and a copy moved along the timeline.
  undoable(editor, () => editor.sheetInsertKey([layer.id], 3, {blank: false}));
  undoable(editor, () => editor.sheetInsertKey([layer.id], 5, {blank: true}));
  editor.seek(5);
  undoable(editor, () => editor.sheetDuplicateFrameAfter([layer.id], 5));
  undoable(editor, () => editor.sheetMoveFrames([layer.id], 0, 0, 7, {copy: true}));
  const worlds = keyedWorlds(editor, layer.id);
  assert.equal(new Set(worlds).size, worlds.length, `every key shows a world of its own: ${worlds}`);
  assert.ok(worlds.every(world => world && editor.report._styk.blockWorlds[world] !== undefined));
  assert.throws(() => editor.sheetSetEasing([layer.id], 0, 0, {interpolation: 'linear'}), refusedWith('errors.blocks.blockKeysHoldTheirWorld'));

  // The timeline's copy and paste onto a second block layer: the worlds land on it.
  const other = editor.createBlockLayer('Back');
  editor.sheetCopyFrames([layer.id], 0, 7);
  undoable(editor, () => editor.sheetPasteFrames([other.id], 10));
  const pasted = keyedWorlds(editor, other.id).filter(Boolean);
  assert.ok(pasted.length >= 2, `${pasted}`);
  for (const world of pasted) assert.equal(editor.report._styk.blockWorlds[world].layer, other.id);
  assert.throws(() => editor.sheetPasteFrames(['layer-1'], 10), refusedWith('errors.blocks.pasteBlockKeysIntoBlockLayers'));

  // Deleting a block layer takes its worlds; undo brings them back.
  const own = keyedWorlds(editor, other.id).filter(Boolean);
  undoable(editor, () => editor.deleteLayer(other.id));
  for (const world of own) assert.equal(Object.hasOwn(editor.report._styk.blockWorlds, world), false, `${world} went with its layer`);
});

test('blocks join the palette by id and change pack by id, each one entry', () => {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false});
  const values = undoable(editor, () => editor.addBlockDefinitions([
    {id: 'test:stone', name: 'Stone', data_url: STONE, mean: [130, 130, 130, 255]},
    {id: 'test:water', name: 'Water', data_url: WATER, frames: 4, frametime: 2, order: [0, 1, 2, 3, 2, 1], tint: '#3366cc', mean: [40, 80, 170, 180]},
  ]));
  assert.deepEqual(values, [1, 2], 'a cell holds a block\'s place plus one');
  assert.deepEqual(editor.addBlockDefinitions([{id: 'test:water', name: 'Water', data_url: STONE, mean: [0, 0, 0, 0]}]), [2], 'a block the palette has keeps its place');
  undoable(editor, () => editor.replaceBlockPictures([{id: 'test:stone', data_url: WATER, frames: 4, frametime: 3, mean: [9, 9, 9, 255]}]));
  assert.deepEqual(editor.report._styk.blockPalette[0], {id: 'test:stone', name: 'Stone', data_url: WATER, frames: 4, frametime: 3, mean: [9, 9, 9, 255]});
  assert.throws(() => editor.replaceBlockPictures([{id: 'test:none', data_url: STONE}]), refusedWith('errors.blocks.blockNotInPalette'));
  assert.throws(() => editor.addBlockDefinitions([{id: 'test:bad', name: 'Bad', data_url: 'data:image/gif;base64,R0', mean: [0, 0, 0, 0]}]), refusedWith('errors.blocks.invalidBlock'));
});

test('the figure count leaves out block layers\' carriers, at rest and while a gesture composes the frame on show', () => {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false});
  const before = editor.frameSummary.figures;
  const layer = editor.createBlockLayer('Ground');
  assert.equal(editor.frameSummary.figures, before, 'a new block layer adds no figure');
  const carrier = editor.getLayerFigureUids(layer.id)[0];
  assert.ok(editor.isBlockCarrier(carrier) && editor.selectionFrame.objects.some(object => object.unique_id === carrier), 'the frame on show holds the carrier');
  const figure = editor.selectionFrame.objects.find(object => !editor.isBlockCarrier(object.unique_id)).unique_id;
  editor.select(figure, -1);
  editor.beginTranslationDrag();
  editor.moveSelection(9, 0, {fromStart: true});
  assert.ok(editor._authoredPoseEdit, 'the drag composes the frame on show');
  assert.equal(editor.frameSummary.figures, editor._authoredPoseEdit.frame.objects.filter(object => !editor.isBlockCarrier(object.unique_id)).length);
  assert.ok(editor._authoredPoseEdit.frame.objects.some(object => object.unique_id === carrier), 'the composed frame holds the carrier');
  editor.cancelDrag();
});

test('a block layer refuses figures and, for now, effects on its blocks', () => {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false});
  const layer = editor.createBlockLayer('Ground');
  const figure = editor.report.figure_types.find(f => !f._styk?.movieclip && !f._styk?.blocks);
  editor.selectSheetLayer(layer.id);
  assert.throws(() => editor.addFigure(figure.figure_type_id), refusedWith('errors.blocks.blockLayersHoldOnlyBlocks'));
  const carrier = editor.report._styk.frameSources[editor.report._styk.layerSheet.tracks[layer.id].keys[0].value.frameId].objects[0].unique_id;
  assert.throws(() => editor.assignFiguresToLayer([carrier], 'layer-1'), refusedWith('errors.blocks.blocksStayOnTheirBlockLayer'));
  assert.throws(() => editor.addVfx({kind: 'figure', uid: carrier}, 'glow'), refusedWith('errors.blocks.blockLayersHaveNoEffectsYet'));
});

test('the read view never reads a world: a patch names the worlds a call made and carries none of their cells', () => {
  // Without verify mode, which reads the whole document to compare it, a record the view holds is one a patch brought.
  const {editor} = ownedEditorSync(options, fixture, {verify: false, recorded: false});
  const layer = editor.createBlockLayer('Wall');
  editor.sheetInsertKey([layer.id], 4, {blank: false});
  editor.sheetInsertKey([layer.id], 8, {blank: true});
  editor.undo();
  editor.redo();
  const table = tableOf(editor.report._styk.blockWorlds);
  assert.ok(table, 'the worlds are a lazy table of the view');
  assert.equal(Object.keys(editor.report._styk.blockWorlds).length, 3);
  assert.deepEqual(table.fetched(), [], 'no world was sent to the view');
});

test('a world made through the commands is drawn by the engine and read at a point and at its key', async () => {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false});
  const layer = editor.createBlockLayer('Ground', {cell: 16, origin: {x: -32, y: 8}});
  assert.deepEqual(editor.addBlockDefinitions([
    {id: 'test:stone', name: 'Stone', data_url: STONE, mean: [130, 130, 130, 255]},
    {id: 'test:water', name: 'Water', data_url: WATER, frames: 4, frametime: 2, mean: [40, 80, 170, 180]},
  ]), [1, 2]);
  // The world of the layer's first key holds cells as a painted world stores them (painting is a change of its own): a row of
  // stone and a cell of water in chunk (0, 0), and a stone in chunk (1, 0). The document is saved and opened again.
  const [world] = keyedWorlds(editor, layer.id), document = editor.serialize();
  const cells = new Array(4096).fill(0), right = new Array(4096).fill(0);
  for (let x = 0; x < 10; x++) cells[10 * 64 + x] = 1;
  cells[5 * 64 + 5] = 2;
  right[0] = 1;
  document._styk.blockWorlds[world] = {version: 1, layer: layer.id, at: [0, 0, 1, 0], cells: [cells, right]};
  const reopened = ownedEditorSync(options, document, {recorded: false}).editor;
  // The engine draws the world: a chunk record for each of its two chunks, each chunk once.
  const {engine} = await nodeEngine();
  const drawn = JSON.parse(engine.handle.frame_info(0));
  assert.equal(drawn.blocks, 2, `two chunk records: ${JSON.stringify(drawn)}`);
  assert.equal(drawn.chunks, 2);
  // What is at a point: cell (5, 5) holds water, 16 units a cell from (-32, 8); its neighbour is empty.
  const water = reopened._shown.blockAt({layer: layer.id, tick: 0, x: -32 + 5 * 16 + 8, y: 8 + 5 * 16 + 8});
  assert.deepEqual(water, {cell: [5, 5], value: 2, id: 'test:water', name: 'Water', rect: [48, 88, 16, 16], world, parallax: [0, 0]});
  assert.equal(reopened._shown.blockAt({layer: layer.id, tick: 0, x: -32 + 6 * 16 + 8, y: 8 + 5 * 16 + 8}).value, 0);
  // At the first key every cell appears.
  const changes = reopened._shown.blockChanges({layer: layer.id, tick: 0});
  assert.equal(changes.key, true);
  assert.equal(changes.total, 12);
  assert.throws(() => reopened._shown.blockAt({layer: 'layer-1', x: 0, y: 0}), /chooseABlockLayer|block layer/);
});
