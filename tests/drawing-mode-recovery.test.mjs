import test from 'node:test';
import assert from 'node:assert/strict';
import {DrawingController} from '../src/drawing-controller.mjs';
import {normalizePaint} from '../src/paint.mjs';
import {LiveCels} from '../src/engine/engine-live-cels.mjs';
import {ownedEditorWithDrawings} from './support/owned-editor.mjs';
import {emptyDocument, createFrame, createObject} from '../src/demo.mjs';

function fixture() {
  const report = emptyDocument(), figure = report.figure_types[0];
  report.keyframes = [createFrame([createObject(figure, 1, 100, 100)], 1)];
  const {editor, layers: [{id: drawingLayer}]} = ownedEditorWithDrawings({demo: false, layerTimeline: true, propertyChannels: true}, report);
  const figureLayer = 'layer-1';
  editor.selectSheetLayer(figureLayer); editor.select(1, 0);
  const drawing = Object.assign(Object.create(DrawingController.prototype), {editor,
    state: {tool: 'pose', handles: true, view: {rotation: .2, flip: true}},
    beforeEdit() {}, bind() {}, sync() {}, prepareVisible() {}, onUI() {}, onRender() {}, closePalette() {}, settle() {}, wetInk() {},
    getTimeline: () => ({selectTrack: id => { drawing.timelineLayer = id; }})});
  return {editor, drawing, figureLayer, drawingLayer};
}

test('leaving Draw restores the prior figure layer and joint without changing content or history', () => {
  const {editor, drawing, figureLayer, drawingLayer} = fixture(), before = editor.serialize(), history = editor._undo.length;
  drawing.enter(); assert.equal(editor.activeLayerId, drawingLayer);
  drawing.exit();
  assert.equal(editor.activeLayerId, figureLayer); assert.equal(editor.selectedUid, 1); assert.equal(editor.selectedJoint, 0);
  assert.equal(drawing.timelineLayer, figureLayer); assert.equal(drawing.state.selectedTrackId, figureLayer);
  assert.deepEqual(editor.serialize(), before); assert.equal(editor._undo.length, history);
  assert.equal(drawing.state.tool, 'pose'); assert.equal(drawing.state.handles, true);
  assert.equal(drawing.state.view.rotation, .2); assert.equal(drawing.state.view.flip, true);
});

test('Draw exit preserves a figure layer deliberately selected while drawing', () => {
  const {editor, drawing} = fixture(); drawing.enter();
  const alternate = editor.createLayer('Another figure layer'); editor.selectSheetLayer(alternate.id);
  drawing.exit(); assert.equal(editor.activeLayerId, alternate.id);
});

test('Draw exit preserves an empty figure selection so Build can create a new figure', () => {
  const {editor, drawing, figureLayer} = fixture(); editor.select(null);
  drawing.enter(); drawing.exit();
  assert.equal(editor.activeLayerId, figureLayer); assert.equal(editor.selectedUid, null);
});

test('Draw exit waits for pending pixels before changing selection', async () => {
  const {editor, drawing, figureLayer, drawingLayer} = fixture(); drawing.enter();
  let done; const gate = new Promise(resolve => {done = resolve;});
  drawing.settle = () => {drawing.settle = () => null; return gate;}; drawing.run = fn => fn();
  const leaving = drawing.exit(); assert.equal(editor.activeLayerId, drawingLayer); assert.equal(drawing.active, true);
  done(); await leaving; assert.equal(editor.activeLayerId, figureLayer); assert.equal(drawing.active, false);
});

test('Draw exit does not select a hidden or locked prior layer', () => {
  const {editor, drawing, figureLayer} = fixture(); drawing.enter();
  editor.setLayerVisible(figureLayer, false);
  const alternate = editor.createLayer('Visible figure layer');
  editor.selectSheetLayer(drawing.editor.layers.find(layer => layer.drawing).id);
  drawing.exit(); assert.equal(editor.activeLayerId, alternate.id);
});

test('opening Draw asks the renderer to make room for live cels once, before the first stroke', () => {
  const {drawing} = fixture(); let prepared = 0;
  drawing.state.renderer = {prepareDrawing: () => { prepared++; }};
  drawing.enter(); drawing.enter();
  assert.equal(prepared, 1, 'the engine allocates its drawing texture when Draw opens, not on the first stroke');
});

test('cancelling after a stroke worker dies clears lingering wet ink and in-flight sessions even without an active gesture', () => {
  const {drawing} = fixture();
  let wetCleared = 0, posted = 0, resolved = 0;
  const surface = {store: null, pinned: true};
  const owner = {
    disposed: false, busy: true,
    hold() {}, present() {}, discard() {},
    strokeWorker: {worker: null, post() { posted++; }},
  };
  const session = {
    id: 1, ended: true, cancelled: false, raf: null, before: new Map(),
    owner, surface, target: {figure: {}},
    resolveDone() { resolved++; },
  };
  drawing.owner = owner;
  drawing.gesture = null;
  drawing.sessions = new Map([[1, session]]);
  drawing.wetSession = session;
  drawing.wet = {clear() { wetCleared++; }};
  drawing.overlay = {hasPointerCapture: () => false, releasePointerCapture() {}};
  drawing.cancel({workerDead: true});
  assert.equal(wetCleared, 1, 'wet ink overlay cleared so stroke does not stick to camera');
  assert.equal(drawing.wetSession, null);
  assert.equal(drawing.sessions.size, 0);
  assert.equal(owner.busy, false, 'owner is no longer stuck busy');
  assert.equal(surface.pinned, false);
  assert.equal(resolved, 1);
  assert.equal(posted, 0, 'does not respawn dead worker to send cancel');
});

test('drawing colorPicker supplies valid RGB arrays and falls back on malformed hex', () => {
  const dc = Object.assign(Object.create(DrawingController.prototype), {settings: {color: '#12ab34', color2: 'not-a-color'}});
  const primary = dc.colorPicker({dataset: {drawSetting: 'color'}});
  assert.deepEqual(primary.paint.stops[0].color, [0x12, 0xab, 0x34]);
  assert.deepEqual(normalizePaint(primary.paint).stops[0].color, [0x12, 0xab, 0x34]);
  const fallback = dc.colorPicker({dataset: {drawSetting: 'color2'}});
  assert.deepEqual(fallback.paint.stops[0].color, [37, 37, 37]);
  assert.deepEqual(normalizePaint(fallback.paint).stops[0].color, [37, 37, 37]);
});

test('LiveCels.sync never touches the expensive DrawingResources.stats getter when idle', () => {
  let statsReads = 0;
  const resources = {
    watching: null,
    entries: new Map(),
    get stats() { statsReads++; return {unpublished: 0}; },
  };
  const live = new LiveCels({});
  live.sync(resources);
  assert.equal(statsReads, 0);
});
