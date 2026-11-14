import test from 'node:test';
import assert from 'node:assert/strict';
import {layerKind, validateLayerState} from '../src/layers.mjs';
import {ownedScope} from './support/owned-scope.mjs';

const open = ownedScope();
const setOf = values => new Set(values);

test('native imports start with one user layer containing all project figure identities', () => {
  const editor = open();
  assert.deepEqual(editor.layers.map(({id, kind, permanent}) => ({id, kind, permanent})), [
    {id: 'scene', kind: 'scene', permanent: true}, {id: 'camera', kind: 'camera', permanent: true},
    {id: 'layer-1', kind: 'layer', permanent: false},
  ]);
  const nativeUids = new Set(editor.report.keyframes.flatMap(frame => frame.objects.map(object => object.unique_id)));
  assert.deepEqual(setOf(editor.getLayerFigureUids('layer-1')), nativeUids);
  assert.equal(editor.activeLayerId, 'layer-1');
  assert.deepEqual(editor.report._styk.layers.assignments, {});
  for (const uid of nativeUids) assert.equal(editor.layerForUid(uid), 'layer-1');
  assert.deepEqual(editor.getLayerFigureUids('scene'), []);
});

test('optional permanent track metadata supplies editable defaults for missing tracks', () => {
  const editor = open(), document = editor.serialize();
  document._styk.layers.fixed = {scene: {visible: false, locked: false}};
  editor.load(document);
  assert.equal(editor.getLayer('camera').visible, true); assert.equal(editor.getLayer('camera').locked, false);
  editor.setLayerLocked('camera', true); assert.equal(editor.getLayer('camera').locked, true);
  editor.undo(); assert.equal(editor.getLayer('camera').locked, false);
  editor.redo(); assert.equal(editor.getLayer('camera').locked, true);
  assert.doesNotThrow(() => validateLayerState(editor.serialize()._styk.layers));
});


test('the record of a block layer is checked as the engine checks it, and the layer kind is read from the record', () => {
  const blocks = {version: 1, cell: 16, origin: {x: -32, y: 8}, shade: {darken: 0.25, tint: '#336699'}, futureField: 'kept'};
  const state = layer => ({version: 1, nextId: 3, order: ['layer-1', 'layer-2'], byId: {'layer-1': {name: 'Layer 1', visible: true, locked: false},
    'layer-2': {name: 'Ground', visible: true, locked: false, ...layer}}, assignments: {}, defaultLayerId: 'layer-1'});
  assert.doesNotThrow(() => validateLayerState(state({blocks})));
  assert.doesNotThrow(() => validateLayerState(state({blocks: {...blocks, shade: {darken: 0, tint: null}}})));
  for (const bad of [{...blocks, version: 2}, {...blocks, cell: 3}, {...blocks, cell: 129}, {...blocks, cell: 16.5}, {...blocks, origin: {x: 0.5, y: 0}},
    {...blocks, origin: {x: 9e6, y: 0}}, {...blocks, shade: {darken: 1.5, tint: null}}, {...blocks, shade: {darken: 0, tint: 'red'}}, {...blocks, shade: undefined}, null, 7])
    assert.throws(() => validateLayerState(state({blocks: bad})), error => error.messageKey === 'errors.layers.invalidBlockLayerMetadata', JSON.stringify(bad));
  assert.throws(() => validateLayerState(state({blocks, drawing: {version: 1}})), error => error.messageKey === 'errors.layers.invalidBlockLayerMetadata', 'never beside a drawing');
  assert.equal(layerKind({blocks}), 'blocks');
  assert.equal(layerKind({drawing: {version: 1}}), 'drawing');
  assert.equal(layerKind({name: 'Layer 1'}), 'figures');
});
