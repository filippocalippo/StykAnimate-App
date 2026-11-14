// Editing the cells of a block layer on an editor the engine owns (docs/engine/blocks.md "Editing", docs/BLOCKS.md "Block layers"): the
// paint and move gestures change nothing the interface holds until they end, every edit is one history entry that undoes and redoes
// (across the key a gesture made and the palette entries it added), in verify mode (the session's document and the read view compared
// after every call); without it, the read view never holds a world: a patch names the worlds an edit changed and carries no cells. A
// world built elsewhere crosses as bytes. The pictures are made for the test: nothing of any game.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {tableOf} from '../src/lazy-table.mjs';
import {ownedEditorSync} from './support/owned-editor.mjs';

const options = {demo: false, layerTimeline: true, propertyChannels: true};
const fixture = JSON.parse(readFileSync(new URL('../engine/tests/edit/sheet-movieclip.document.json', import.meta.url), 'utf8'));
/** A 16 × 16 picture in two greys. */
const STONE = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAALElEQVR4nGPo6en5j4wrKipQMCF5hmFgAKka0OWHgwEDHwsDb8DAx8KAGwAAvUOFHwp2QV4AAAAASUVORK5CYII=';
const block = (id, mean) => ({id: `test:${id}`, name: id, data_url: STONE, mean});
/** Cells of the layer below are 32 scene units square, cell (0, 0) at the origin: the middle of cell (x, y). */
const at = (x, y) => [x * 32 + 16, y * 32 + 16];
const refusedWith = key => error => error.messageKey === key;

/** An owned editor with a block layer (keys at 0 and 4, the second a copy of the first) and a palette of stone (1) and water (2). */
function blockEditor(settings) {
  const {editor} = ownedEditorSync(options, fixture, {recorded: false, ...settings});
  const layer = editor.createBlockLayer('Ground', {cell: 32});
  editor.selectSheetLayer(layer.id);
  editor.addBlockDefinitions([block('stone', [130, 130, 130, 255]), block('water', [40, 80, 170, 180])]);
  editor.sheetInsertKey([layer.id], 4, {blank: false});
  return {editor, layer: layer.id};
}

/** The worlds the keys of `layer` show, with their ticks. */
function keys(editor, layer) {
  const report = editor.report, figures = report.figure_types;
  return report._styk.layerSheet.tracks[layer].keys.map(key => {
    const object = report._styk.frameSources[key.value.frameId].objects[0];
    return {tick: key.tick, world: figures.find(f => f.figure_type_id === object.figure_type_id)._styk.blocks.world};
  });
}

/** The value of cell (x, y) of world `id`, read from its record. */
function cell(editor, id, x, y) {
  const record = editor.report._styk.blockWorlds[id];
  const cx = Math.floor(x / 64), cy = Math.floor(y / 64);
  for (let i = 0; i < record.at.length / 2; i++) {
    if (record.at[2 * i] === cx && record.at[2 * i + 1] === cy) return record.cells[i][(y - cy * 64) * 64 + (x - cx * 64)];
  }
  return 0;
}

/** The document after `run`, undone in one step and redone in one step. */
function undoable(editor, run) {
  const before = JSON.stringify(editor.serialize());
  const depth = editor._undo.length;
  const result = run();
  const after = JSON.stringify(editor.serialize());
  assert.notEqual(after, before, 'the call changed the document');
  assert.equal(editor._undo.length, depth + 1, 'one entry');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo puts the document back');
  editor.redo();
  assert.equal(JSON.stringify(editor.serialize()), after, 'redo makes the change again');
  return result;
}

/** A world in the packed form (`SBW1`, the count of chunks, their places, their cells), as a worker would hand it over. */
function packed(chunks) {
  const bytes = new Uint8Array(8 + chunks.length * (4 + 8192));
  const view = new DataView(bytes.buffer);
  bytes.set([0x53, 0x42, 0x57, 0x31]);
  view.setUint32(4, chunks.length, true);
  chunks.forEach(({cx, cy, cells}, i) => {
    view.setInt16(8 + i * 4, cx, true);
    view.setInt16(10 + i * 4, cy, true);
    for (const [index, value] of cells) view.setUint16(8 + chunks.length * 4 + i * 8192 + index * 2, value, true);
  });
  return bytes;
}

test('a paint stroke changes nothing the interface holds until it ends, then is one entry that undoes and redoes', () => {
  const {editor, layer} = blockEditor();
  const [first, second] = keys(editor, layer);
  editor.seek(1);
  const report = editor.report, revision = editor.revision;
  assert.equal(editor.beginBlockPaint({tool: 'place', block: 1}), true);
  assert.equal(editor.updateBlockPaint({points: [at(2, 2), at(4, 2)]}), true);
  assert.equal(editor.report, report, 'the read view is the one it was');
  assert.equal(editor.revision, revision, 'nothing was published');
  undoable(editor, () => editor.commitBlockPaint());
  assert.equal(editor.undoLabel, 'Place blocks');
  for (const x of [2, 3, 4]) assert.equal(cell(editor, first.world, x, 2), 1, `(${x}, 2)`);
  assert.equal(cell(editor, second.world, 3, 2), 1, 'carried into the later key');
  // Break and Box, and a cancelled stroke.
  undoable(editor, () => { editor.beginBlockPaint({tool: 'break'}); editor.updateBlockPaint({points: [at(3, 2)]}); return editor.commitBlockPaint(); });
  assert.equal(cell(editor, first.world, 3, 2), 0);
  undoable(editor, () => { editor.beginBlockPaint({tool: 'box', block: 2}); editor.updateBlockPaint({corners: [at(10, 10), at(12, 11)]}); return editor.commitBlockPaint(); });
  assert.equal(cell(editor, first.world, 12, 11), 2);
  const depth = editor._undo.length;
  editor.beginBlockPaint({tool: 'place', block: 2});
  editor.updateBlockPaint({points: [at(20, 20)]});
  assert.equal(editor.cancelBlockPaint(), true);
  assert.equal(editor._undo.length, depth);
  assert.equal(cell(editor, first.world, 20, 20), 0);
});

test('with Auto key a stroke away from a key makes a key, and adds a block the palette lacks, in one entry', () => {
  const {editor, layer} = blockEditor();
  editor.autoKey = true;
  editor.seek(2);
  const palette = editor.report._styk.blockPalette.length;
  undoable(editor, () => {
    editor.beginBlockPaint({tool: 'place', block: block('sand', [200, 190, 120, 255])});
    editor.updateBlockPaint({points: [at(5, 5)]});
    return editor.commitBlockPaint();
  });
  const made = keys(editor, layer);
  assert.deepEqual(made.map(key => key.tick), [0, 2, 4], 'a key at the playhead');
  assert.equal(editor.report._styk.blockPalette.length, palette + 1);
  assert.equal(cell(editor, made[1].world, 5, 5), palette + 1, 'the new block, in the new key');
  assert.equal(cell(editor, made[0].world, 5, 5), 0, 'the key before keeps its world');
  assert.equal(cell(editor, made[2].world, 5, 5), palette + 1, 'and the later key takes it');
  editor.undo();
  assert.deepEqual(keys(editor, layer).map(key => key.tick), [0, 4], 'one undo takes the key, its world and the block away');
  assert.equal(editor.report._styk.blockPalette.length, palette);
});

test('fill, clear, replace and a moved selection are one entry each', () => {
  const {editor, layer} = blockEditor();
  const [first] = keys(editor, layer);
  editor.beginBlockPaint({tool: 'box', block: 1});
  editor.updateBlockPaint({corners: [at(0, 0), at(4, 4)]});
  editor.commitBlockPaint();
  editor.beginBlockPaint({tool: 'box'});
  editor.updateBlockPaint({corners: [at(1, 1), at(3, 3)]});
  editor.commitBlockPaint();
  const [x, y] = at(2, 2);
  undoable(editor, () => editor.fillBlocks({x, y, block: 2, mode: 'air'}));
  assert.equal(cell(editor, first.world, 2, 2), 2);
  undoable(editor, () => editor.replaceBlocks({from: 2, to: 1, scope: 'layer'}));
  undoable(editor, () => editor.clearBlocks({cells: {x0: 0, y0: 0, x1: 1, y1: 4}}));
  assert.equal(cell(editor, first.world, 0, 0), 0);
  const moved = undoable(editor, () => {
    assert.deepEqual(editor.beginBlockMove({cells: {x0: 0, y0: 0, x1: 4, y1: 4}, copy: true}), {x0: 0, y0: 0, x1: 4, y1: 4});
    assert.deepEqual(editor.updateBlockMove({dx: 10 * 32, dy: 0}), {x0: 10, y0: 0, x1: 14, y1: 4});
    return editor.commitBlockMove();
  });
  assert.equal(moved, true);
  assert.equal(cell(editor, first.world, 14, 4), 1);
  assert.equal(editor.undoLabel, 'Copy blocks');
  // The cap of a fill is named in the message.
  const [ox, oy] = at(500, 500);
  assert.throws(() => editor.fillBlocks({x: ox, y: oy, block: 1}), error => error.messageKey === 'errors.blocks.theAreaToFillIsTooLarge' && error.messageParams?.cells === 65536);
  editor.setLayerLocked(layer, true);
  assert.throws(() => editor.beginBlockPaint({block: 1}), refusedWith('errors.blocks.showAndUnlockBeforeEditingBlocks'));
});

test('a world built elsewhere crosses as bytes and lands with its own palette turned into the document\'s', () => {
  const {editor, layer} = blockEditor();
  const [first, second] = keys(editor, layer);
  const palette = editor.report._styk.blockPalette.length;
  // The build: chunk (2, 0) with a row of its block 1 (new sand), and its block 2 (the document's water) at (1, 1).
  const bytes = packed([{cx: 0, cy: 0, cells: [[65, 2]]}, {cx: 2, cy: 0, cells: Array.from({length: 64}, (_, x) => [x, 1])}]);
  undoable(editor, () => editor.importBlockWorld({world: bytes, blocks: [block('sand', [200, 190, 120, 255]), {id: 'test:water'}]}));
  assert.equal(cell(editor, first.world, 130, 0), palette + 1);
  assert.equal(cell(editor, first.world, 1, 1), 2);
  assert.equal(cell(editor, second.world, 130, 0), palette + 1, 'carried forward');
  assert.equal(editor.undoLabel, 'Bring in blocks');
  // An ArrayBuffer crosses the same way; a damaged one is refused.
  undoable(editor, () => editor.importBlockWorld({world: packed([{cx: 5, cy: 5, cells: [[0, 1]]}]).buffer, replace: true}));
  assert.equal(Object.values(editor.report._styk.blockWorlds[first.world].at).length, 2, 'the key holds the build alone');
  assert.throws(() => editor.importBlockWorld({world: bytes.subarray(0, 100)}), refusedWith('errors.blocks.invalidBlockWorld'));
});

test('the read view never holds a world: an edit\'s patch names the worlds it changed and carries no cells', () => {
  // Without verify mode, which reads the whole document to compare it, a record the view holds is one a patch brought.
  const {editor} = blockEditor({verify: false});
  editor.beginBlockPaint({tool: 'place', block: 1});
  editor.updateBlockPaint({points: [at(1, 1), at(30, 1)]});
  editor.commitBlockPaint();
  editor.importBlockWorld({world: packed([{cx: 1, cy: 1, cells: [[7, 2]]}])});
  editor.undo();
  editor.redo();
  assert.deepEqual(tableOf(editor.report._styk.blockWorlds).fetched(), [], 'no world was sent to the view');
});
