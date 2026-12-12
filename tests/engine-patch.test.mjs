import test from 'node:test';
import assert from 'node:assert/strict';
import {readdirSync, readFileSync} from 'node:fs';
import {applyDocumentPatch} from '../src/engine/engine-patch.mjs';
import {lazyTable, lazyKeyedTable} from '../src/lazy-table.mjs';
import {engineBuilt, sessionFromDocument} from './support/engine-node.mjs';
import {asRecorded, recordedCall} from './support/recorded.mjs';

const folder = new URL('../engine/tests/edit/', import.meta.url);
const documentText = report => JSON.stringify(report, (key, value) => key === 'runtime_segments' ? undefined : value);

test('applying a patch keeps unchanged records and the root', () => {
  const root = {a: {x: 1}, b: [{y: 1}, {y: 2}], c: {keep: true}};
  const {a, b, c} = root, second = b[1];
  assert.deepEqual(applyDocumentPatch(root, [{p: ['b', 0, 'y'], v: 5}, {p: ['a', 'z'], v: 2}]), ['b', 'a']);
  assert.equal(root.c, c); assert.notEqual(root.a, a); assert.notEqual(root.b, b); assert.equal(root.b[1], second);
  assert.deepEqual(a, {x: 1}, 'the record before is not changed');
  applyDocumentPatch(root, [{p: ['b'], a: [1, {v: {y: 9}}, 0]}, {p: ['c'], o: [['later', 1], ['keep']]}, {p: ['a', 'x'], x: 1}]);
  assert.equal(JSON.stringify(root), '{"a":{"z":2},"b":[{"y":2},{"y":9},{"y":5}],"c":{"later":1,"keep":true}}');
  assert.equal(root.b[0], second);
});

test('applying object and array rebuild patches into lazy tables updates the table slot instead of assigning a getter', () => {
  const figures = [{figure_type_id: 1, name: 'Before', segments: [{segment_id: 1}]}, {figure_type_id: 2, name: 'Keep', segments: []}];
  const frameSources = {f1: {objects: [{unique_id: 1}], _styk: {frameId: 'f1'}}};
  const records = {
    fetch(table, key) { return table === 'figure_types' ? structuredClone(figures[key]) : structuredClone(frameSources[key]); },
  };
  const root = {
    figure_types: lazyTable('figure_types', figures.length, figures.map(f => ({id: f.figure_type_id, name: f.name, cel: null, kind: 'Figure', segments: f.segments.length, pictures: false})), records),
    _styk: {frameSources: lazyKeyedTable('_styk.frameSources', ['f1'], records)},
  };
  // Touch index 0 and key f1 so they are fetched (matches strict session patch).
  assert.equal(root.figure_types[0].name, 'Before');
  assert.equal(root._styk.frameSources.f1.objects.length, 1);
  // Rebuild object inside lazy Table and lazy KeyedTable: previously threw TypeError (getter-only property).
  applyDocumentPatch(root, [
    {p: ['figure_types', 0], o: [['figure_type_id'], ['name', 'After'], ['segments']]},
    {p: ['_styk', 'frameSources', 'f1'], o: [['objects', [{unique_id: 2}]], ['_styk']]},
  ]);
  assert.equal(root.figure_types[0].name, 'After');
  assert.equal(root.figure_types[0].figure_type_id, 1);
  assert.equal(root.figure_types[1].name, 'Keep');
  assert.equal(root._styk.frameSources.f1.objects[0].unique_id, 2);
});

// Every recorded tape whose steps are plain calls: the engine's patches rebuild the
// editor's document at every step.
const viewOf = state => ({tick: state.tick, frameIndex: state.frameIndex, selectedUid: state.selectedUid ?? null, selectedUids: state.selectedUids ?? [],
  selectedJoint: state.selectedJoint ?? -1, ...Object.fromEntries(['activeLayerId', 'sheetSelection', 'polygonSelection', 'segmentIds', 'branch'].filter(key => Object.hasOwn(state, key)).map(key => [key, state[key]]))});
const tapes = readdirSync(folder).filter(name => name.endsWith('.reference.json')).sort();
test('engine patches rebuild every recorded document', {skip: !engineBuilt}, async () => {
  let checked = 0, steps = 0;
  for (const name of tapes) {
    const reference = JSON.parse(readFileSync(new URL(name, folder), 'utf8'));
    if (reference.initialHistory || reference.steps.slice(1).some(step => !Array.isArray(step.call) || (/^@/.test(step.call[0]) && !['@seek', '@select'].includes(step.call[0])) || step.interleavings?.length || step.boundsArgs)) continue;
    const first = reference.steps[0];
    const report = JSON.parse(first.document);
    const state = {...first.state, propertyChannels: Boolean(reference.editor?.propertyChannels), layerTimeline: Boolean(reference.editor?.layerTimeline), autoKey: Boolean(reference.editor?.autoKey)};
    let session;
    session = await sessionFromDocument(report, state);
    assert.equal(session.report_json(), first.document, `${reference.scenario}: the session starts from the exact document`);
    let expected = first.document, view = first.state;
    try {
      for (const step of reference.steps.slice(1)) {
        const [method, ...args] = step.call;
        const answer = JSON.parse(session.call(method.replace(/^@/, ''), JSON.stringify(recordedCall(method, args)), JSON.stringify({...viewOf(view), autoKey: state.autoKey, patch: true, draws: step.draws ?? []})));
        view = answer.state ?? view;
        if (answer.status === 'unported') break;
        if (answer.patch) applyDocumentPatch(report, answer.patch);
        if (step.document) expected = step.document;
        let actual = documentText(report);
        // The effect parameters added since the recordings, at their defaults, are not in them (support/recorded.mjs).
        if (actual !== expected) actual = asRecorded(actual);
        if (actual !== expected) {
          let at = 0; while (actual[at] === expected[at]) at++;
          assert.fail(`${reference.scenario} step ${step.step} (${method}): at ${at} engine …${actual.slice(at - 80, at + 80)}… editor …${expected.slice(at - 80, at + 80)}… patch ${JSON.stringify(answer.patch).slice(0, 300)}`);
        }
        steps++;
      }
    } finally { session.free(); }
    checked++;
  }
  assert.ok(checked > 200, `checked ${checked} tapes`);
  console.log(`# ${checked} tapes, ${steps} steps`);
});
