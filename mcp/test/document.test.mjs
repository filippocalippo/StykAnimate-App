import test from 'node:test';
import assert from 'node:assert/strict';
import {writeFileSync, readFileSync, mkdtempSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {ensureEngine, AnimationDocument} from '../src/document.mjs';

// The engine opens every document (as the app's unit tests do): load it once for this file.
await ensureEngine();

/** A fresh document with one figure, shared by the tools. */
function fresh({...canvas} = {}) {
  const doc = new AnimationDocument(canvas);
  return {doc, uid: doc.createFigure({x: 400, y: 300})};
}

test('create a figure returns its id and places it', () => {
  const {doc, uid} = fresh();
  assert.equal(typeof uid, 'number');
  const object = doc._object(uid);
  assert.equal(object.root_x, 400);
  assert.equal(object.root_y, 300);
  doc.dispose();
});

test('pose a bone changes the evaluated angle in degrees', () => {
  const {doc, uid} = fresh();
  const result = doc.setBonePose(uid, 'Left forearm', 90);
  assert.equal(result.bone, 'Left forearm');
  assert.ok(Math.abs(result.angleDeg - 90) < 1e-6, `angle ${result.angleDeg}`);
  const object = doc._object(uid);
  const index = doc.editor.figure.segments.findIndex(s => s.name === 'Left forearm');
  assert.ok(Math.abs(object.angles[index] * 180 / Math.PI - 90) < 1e-6);
  doc.dispose();
});

test('pose can target a bone by 0-based index', () => {
  const {doc, uid} = fresh();
  const byName = doc.editor.figure.segments.findIndex(s => s.name === 'Left thigh');
  doc.setBonePose(uid, byName, 45);
  const object = doc._object(uid);
  assert.ok(Math.abs(object.angles[byName] * 180 / Math.PI - 45) < 1e-6);
  doc.dispose();
});

test('an unknown bone raises a readable error', () => {
  const {doc, uid} = fresh();
  assert.throws(() => doc.setBonePose(uid, 'Wing', 30), /No figure/);
  doc.dispose();
});

test('add keyframes captures poses and the timeline grows', () => {
  const {doc, uid} = fresh();
  doc.setBonePose(uid, 'Left forearm', 90);
  doc.addKeyframe(0);
  doc.seek(12);
  doc.setBonePose(uid, 'Left forearm', 180);
  doc.addKeyframe(12);
  const timeline = doc.timeline();
  assert.ok(timeline.ticks >= 13, `ticks ${timeline.ticks}`);
  assert.ok(timeline.keys.includes(0), `keys ${timeline.keys}`);
  assert.ok(timeline.keys.includes(12), `keys ${timeline.keys}`);
  doc.dispose();
});

test('export writes a .styk that reopens as a document', async () => {
  const dir = mkdtempSync(join(tmpdir(), 'stykanimate-mcp-'));
  const {doc, uid} = fresh();
  doc.setBonePose(uid, 'Left forearm', 90);
  doc.addKeyframe(0);
  const path = join(dir, 'out.styk');
  const bytes = doc.saveProject('MCP test');
  writeFileSync(path, bytes);
  assert.ok(bytes.length > 0, 'exported file is non-empty');

  // Reopen the bytes through the engine's open path: it is a valid project.
  const {openBytes} = await import('../../src/engine/engine-open.mjs');
  const read = await openBytes(readFileSync(path), 'out.styk', {layerTimeline: true});
  const view = read.readNow();
  assert.ok(view.report.figure_types.length >= 1, 'reopened file has figure types');
  assert.equal(view.report._styk.name, 'MCP test');
  read.dispose();
  doc.dispose();
});

test('list figure types exposes the Blue bones', () => {
  const {doc} = fresh();
  const types = doc.figureTypes();
  const blue = types.find(t => t.name === 'Blue');
  assert.ok(blue, 'has Blue');
  const names = blue.bones.map(b => b.name);
  assert.ok(names.includes('Left forearm'));
  assert.ok(names.includes('Head'));
  doc.dispose();
});
