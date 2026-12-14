// Joints in dense frames (docs/SCENE-EDITING.md, "Joints in dense frames"): the count that decides the rule, the descriptors
// drawing and picking share under it, and the engine's geometry groups, built only when something reads them.
import test from 'node:test';
import assert from 'node:assert/strict';
import {DENSE_HANDLE_BUDGET, PIVOT_HANDLE_COLORS, definitionHandleCount, denseHandles, frameHandleCount, getPivotHandles, pickCanvasHandle, pickCanvasSegment, rescalePivotHandles, selectedOriginsOnly} from '../src/canvas-interactions.mjs';
import {createDemo, createFrame, createObject} from '../src/demo.mjs';
import {isStatic} from '../src/pivot/read-view.mjs';
import {engineBindings, engineBuilt} from './support/engine-node.mjs';
import {ownedEditor} from './support/owned-editor.mjs';
import {shownLimits} from '../src/engine/engine-shown.mjs';
import {rigExampleDocument} from '../src/engine/engine-build.mjs';

const EAGER_SEGMENTS = shownLimits.eagerSegments;

/** The demo walker, `count` of them in a row over two keyframes that pose them differently. */
function crowd(count) {
  const report = createDemo(), walker = report.figure_types[0];
  report.figure_types = [walker];
  report.keyframes = [0, 1].map(key => createFrame(Array.from({length: count}, (_, i) => {
    const object = createObject(walker, i + 1, 120 + i * 140, 300 + key * 9);
    object.angles = object.angles.map((angle, joint) => angle + key * (joint + 1) * .05);
    return object;
  }), 4));
  return report;
}
/** Whether a group of the engine's geometry has been built (its segments are a value, not the getter that builds them). */
const built = group => Object.hasOwn(group, "segments");
/** A read of the frame on show from nothing held: every group new and not built. */
const freshRead = editor => { editor._shown.release(); return editor._shown.geometry(editor.evaluatedFrame); };
const BUILT = ['joints', 'segments', 'polys', 'drawables', 'solvedAngles', 'solvedLengths'];
const sameGroup = (actual, expected, label) => {
  assert.deepStrictEqual(Object.keys(actual).sort(), Object.keys(expected).sort(), `${label}: the same fields`);
  for (const name of [...BUILT, 'slot', 'obj', 'fig', 'root', 'bounds', 'drawn']) assert.deepStrictEqual(actual[name], expected[name], `${label}: ${name}`);
};

test('a frame\'s joints are counted from the definitions: an origin per free figure and its moving joints, hidden and locked figures left out', () => {
  const report = crowd(3), walker = report.figure_types[0], moving = walker.segments.filter(segment => !isStatic(segment)).length;
  assert.equal(definitionHandleCount(walker), moving);
  const frame = report.keyframes[0], figureOf = () => walker;
  assert.equal(frameHandleCount(frame, figureOf), 3 * (1 + moving));
  assert.equal(frameHandleCount(frame, figureOf, {hiddenUids: new Set([1]), lockedUids: new Set([2])}), 1 + moving);
  const joined = {...frame, objects: frame.objects.map((object, i) => i === 2 ? {...object, join: {target_object_slot: 0, target_handle_id: 1}} : object)};
  assert.equal(frameHandleCount(joined, figureOf), 3 * moving + 2, 'a joined figure has no origin of its own');
  // On above the budget; once on, it holds until the frame has fewer than three quarters of it.
  assert.equal(denseHandles(DENSE_HANDLE_BUDGET), false);
  assert.equal(denseHandles(DENSE_HANDLE_BUDGET + 1), true);
  assert.equal(denseHandles(DENSE_HANDLE_BUDGET * .8, true), true);
  assert.equal(denseHandles(DENSE_HANDLE_BUDGET * .75, true), false);
  assert.equal(denseHandles(DENSE_HANDLE_BUDGET * .8, false), false);
});

test('a group of the engine\'s geometry is built on first read, the same whichever part is read first', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {editor, owner} = await ownedEditor({demo: false}, crowd(4));
  try {
    editor.seek(2);
    const a = freshRead(editor), b = freshRead(editor), walker = editor.report.figure_types[0];
    assert.equal(a.objects.size, 4);
    for (const [slot, group] of a.objects) {
      const other = b.objects.get(slot);
      assert.ok(!built(group) && !built(other), 'nothing is built before it is read');
      // What the handles read of a group does not build it.
      assert.equal(group.segmentCount, walker.segments.length);
      const lengths = Array.from({length: group.segmentCount}, (_, index) => group.segmentLength(index));
      assert.deepEqual([...group.segmentLengths()], lengths);
      assert.deepEqual(Array.from({length: group.segmentCount}, (_, n) => group.segmentIndex(n)), walker.segments.map((_, index) => index));
      const zs = Array.from({length: group.segmentCount}, (_, n) => group.segmentZ(n));
      assert.ok(!built(group), 'counting, posed lengths and order do not build the group');
      assert.deepEqual(zs, group.segments.map(shape => shape.z));
      // One built through its segments, the other through its joints: the same group.
      assert.deepEqual(lengths, group.segments.map(shape => shape.length));
      assert.equal(other.joints.get(0), other.root);
      assert.ok(!built(other), 'reading joints alone leaves the segments lazy');
      assert.deepEqual(other.joints, group.joints);
      void other.segments;
      sameGroup(group, other, `slot ${slot}`);
      assert.equal(group.segmentLength(3), group.segments[3].length, 'a built group answers its posed lengths from its segments');
    }
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('a packet of a few segments is built at once, the same groups as built on first read', {skip: !engineBuilt}, async () => {
  const {editor, owner} = await ownedEditor({demo: false}, crowd(4));
  try {
    editor.seek(2);
    const eager = freshRead(editor);
    assert.ok([...eager.objects.values()].every(group => built(group) && !group.segmentLength), 'a small frame is built at once');
    shownLimits.eagerSegments = 0;
    const lazy = freshRead(editor);
    assert.ok([...lazy.objects.values()].every(group => !built(group)));
    for (const [slot, group] of eager.objects) {
      const other = lazy.objects.get(slot);
      void other.segments;
      for (const name of [...BUILT, 'slot', 'obj', 'fig', 'root', 'bounds', 'drawn']) assert.deepStrictEqual(other[name], group[name], `slot ${slot}: ${name}`);
      assert.deepStrictEqual(Object.keys(other).sort(), Object.keys(group).sort());
    }
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('groups kept from older reads hold their values when they take words of their own', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {editor, owner} = await ownedEditor({demo: false}, crowd(4));
  try {
    editor.seek(2);
    void editor.geometry;
    // Three reads, each sending other groups: the groups on show come from three packets, so the older ones copy their words.
    editor.select(1, -1); editor.beginTranslationDrag(); editor.moveSelection(9, 0, {fromStart: true});
    void editor.geometry;
    editor.cancelDrag();
    void editor.geometry;
    editor.select(2, -1); editor.beginTranslationDrag(); editor.moveSelection(0, 7, {fromStart: true});
    const shown = editor.geometry;
    assert.ok([...shown.objects.values()].filter(group => !built(group)).length >= 2, 'groups carried from older reads are still not built');
    const lengths = new Map([...shown.objects].map(([slot, group]) => [slot, group.segmentLength(4)]));
    const expected = freshRead(editor);
    for (const [slot, group] of shown.objects) {
      assert.equal(lengths.get(slot), expected.objects.get(slot).segmentLength(4), `slot ${slot}: posed length`);
      sameGroup(group, expected.objects.get(slot), `slot ${slot}`);
    }
    editor.cancelDrag();
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('with the figures not selected showing their origin only, a selected figure is whole, picking finds what is drawn and nothing else is built', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {editor, owner} = await ownedEditor({demo: false}, crowd(5));
  try {
    editor.seek(1);
    const walker = editor.report.figure_types[0], moving = definitionHandleCount(walker);
    const geometry = editor.geometry, frame = editor.evaluatedFrame;
    const options = {frame, selectedUid: 3, selectedUids: new Set([3]), showUnselected: false, viewScale: 1};
    const handles = getPivotHandles(geometry, options);
    const of = uid => handles.filter(handle => handle.uid === uid);
    assert.equal(of(3).length, 1 + moving, 'the selected figure shows its origin and every moving joint');
    for (const uid of [1, 2, 4, 5]) assert.deepEqual(of(uid).map(handle => handle.kind), ['origin'], `figure ${uid} shows its origin only`);
    for (const group of geometry.objects.values()) if (group.obj.unique_id !== 3) assert.ok(!built(group), `figure ${group.obj.unique_id} is not built`);
    // The origins are the size they are with every group built.
    const whole = getPivotHandles(freshRead(editor), {...options, showUnselected: true});
    for (const handle of handles.filter(item => item.kind === 'origin'))
      assert.equal(handle.screenRadius, whole.find(item => item.uid === handle.uid && item.kind === 'origin').screenRadius, `figure ${handle.uid}: origin size`);
    // Picking reads the same descriptors: a joint of a figure not selected is not there to grab, the selected figure's are.
    const group = uid => [...geometry.objects.values()].find(item => item.obj.unique_id === uid);
    const far = whole.filter(item => item.uid === 2 && item.kind === 'segment')
      .sort((p, q) => Math.hypot(q.point.x - group(2).root.x, q.point.y - group(2).root.y) - Math.hypot(p.point.x - group(2).root.x, p.point.y - group(2).root.y))[0];
    assert.equal(pickCanvasHandle(geometry, far.point, {handles}), null, 'a joint not drawn is not picked');
    assert.equal(pickCanvasSegment(geometry, far.point, {handles}), null, 'nor its segment');
    const joint = of(3).find(item => item.kind === 'segment' && !item.static);
    const hit = pickCanvasHandle(geometry, joint.point, {handles});
    assert.equal(hit.uid, 3); assert.equal(hit.id, joint.id);
    assert.equal(pickCanvasHandle(geometry, group(2).root, {handles}).kind, 'origin', 'an origin is picked where it is drawn');
    for (const item of geometry.objects.values()) if (item.obj.unique_id !== 3) assert.ok(!built(item), `picking did not build figure ${item.obj.unique_id}`);
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('a selection too large for the budget keeps the joints of the figure pressed, then of those selected last, as far as the budget reaches', () => {
  const joints = new Map([[1, 40], [2, 40], [3, 40], [4, 40], [5, 40], [6, 200]]), jointsOf = uid => joints.get(uid) ?? 0;
  // Within the budget nothing changes.
  assert.equal(selectedOriginsOnly(new Set([1, 2, 3]), 3, jointsOf, 120), null);
  assert.equal(selectedOriginsOnly(new Set(), null, jointsOf, 120), null);
  // Selected in the order 1…5, figure 2 pressed: 2 first, then 5 and 4; 3 does not fit, so it and everything before it show their origin.
  assert.deepEqual([...selectedOriginsOnly(new Set([1, 2, 3, 4, 5]), 2, jointsOf, 120)].sort(), [1, 3]);
  // The order is strict: once one figure does not fit, the figures selected before it show their origin even when one would fit.
  assert.deepEqual([...selectedOriginsOnly(new Set([1, 6, 5]), 5, jointsOf, 120)].sort(), [1, 6]);
  // The figure pressed keeps its joints even when it alone exceeds the budget; it is the one being posed.
  assert.deepEqual([...selectedOriginsOnly(new Set([1, 6]), 6, jointsOf, 120)], [1]);
  // Without a primary among the selected (none pressed), the most recent first.
  assert.deepEqual([...selectedOriginsOnly(new Set([1, 2, 3, 4]), null, jointsOf, 120)], [1]);
});

test('selected figures beyond the budget show their origin as selected, picking finds what is drawn, and a selection within it is unchanged', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {editor, owner} = await ownedEditor({demo: false}, crowd(5));
  try {
    editor.seek(1);
    const walker = editor.report.figure_types[0], moving = definitionHandleCount(walker), selected = new Set([1, 2, 3, 4]);
    const geometry = editor.geometry, frame = editor.evaluatedFrame;
    const options = {frame, selectedUid: 2, selectedUids: selected, showUnselected: false, viewScale: 1};
    // A budget of three figures' joints: 2 (pressed), then 4 and 3; figure 1 shows its origin, as figure 5 (not selected) does.
    const originsOnlyUids = selectedOriginsOnly(selected, 2, () => 1 + moving, 3 * (1 + moving));
    assert.deepEqual([...originsOnlyUids], [1]);
    const handles = getPivotHandles(geometry, {...options, originsOnlyUids});
    const of = uid => handles.filter(handle => handle.uid === uid);
    for (const uid of [2, 3, 4]) assert.equal(of(uid).length, 1 + moving, `figure ${uid} shows every joint`);
    const [origin] = of(1);
    assert.equal(of(1).length, 1); assert.equal(origin.kind, 'origin');
    assert.equal(origin.selected, true); assert.equal(origin.color, PIVOT_HANDLE_COLORS.origin, 'its origin is drawn as a selected figure\'s');
    assert.equal(origin.action, 'move', 'its origin moves the selection');
    assert.deepEqual(of(5).map(handle => handle.kind), ['origin']); assert.equal(of(5)[0].color, PIVOT_HANDLE_COLORS.unselectedOrigin);
    const group = uid => [...geometry.objects.values()].find(item => item.obj.unique_id === uid);
    assert.ok(!built(group(1)), 'a selected figure showing its origin only is not built');
    // Picking reads the same list: figure 1's joints are not there to grab, its origin is.
    const whole = getPivotHandles(freshRead(editor), {...options, showUnselected: true});
    const joint = whole.find(item => item.uid === 1 && item.kind === 'segment' && Math.hypot(item.point.x - group(1).root.x, item.point.y - group(1).root.y) > 20);
    assert.notEqual(pickCanvasHandle(geometry, joint.point, {handles})?.uid, 1, 'a joint not drawn is not picked');
    assert.equal(pickCanvasHandle(geometry, group(1).root, {handles})?.uid, 1);
    assert.equal(pickCanvasHandle(geometry, group(1).root, {handles}).kind, 'origin');
    // A selection within the budget: the same list as without the rule.
    const fits = selectedOriginsOnly(selected, 2, () => 1 + moving, 4 * (1 + moving));
    assert.equal(fits, null);
    const strip = list => list.map(({g, ...handle}) => ({...handle, g: g.obj.unique_id}));
    assert.deepEqual(strip(getPivotHandles(geometry, {...options, originsOnlyUids: fits})), strip(getPivotHandles(geometry, options)));
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('checking for hidden static handles skips joint reads on figures with only moving limbs', {skip: !engineBuilt}, async () => {
  const report = crowd(6);
  const fixed = structuredClone(report.figure_types[0]);
  fixed.figure_type_id = 99;
  fixed.segments[0].aux_code = 1;
  report.figure_types.push(fixed);
  for (const frame of report.keyframes) frame.objects[2].figure_type_id = 99;
  const {editor, owner} = await ownedEditor({demo: false}, report);
  shownLimits.eagerSegments = 0;
  try {
    const geometry = freshRead(editor);
    const handles = getPivotHandles(geometry, {showUnselected: false, selectStatic: true});
    const endpoints = handles.filter(handle => handle.kind === 'segment');
    assert.deepEqual(endpoints.map(h => [h.uid, h.joint, h.action]), [[3, 0, 'select']]);
    assert.equal(pickCanvasHandle(geometry, endpoints[0].point, {handles}).uid, 3);
    for (const group of geometry.objects.values()) {
      assert.equal(Object.hasOwn(group, 'joints'), group.obj.unique_id === 3);
      assert.ok(!built(group));
    }
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('the joints of many selected figures shown light are built with one request of the session, as each would be built alone', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {EditSession} = await engineBindings();
  const {editor, owner} = await ownedEditor({demo: false}, crowd(6));
  const original = EditSession.prototype.query_packet, asked = [];
  EditSession.prototype.query_packet = function counted(kind, ...rest) { asked.push(kind); return original.call(this, kind, ...rest); };
  try {
    editor.seek(1);
    const walker = editor.report.figure_types[0], selected = new Set([2, 3, 5]);
    editor.selectMany([...selected]);
    const geometry = editor.geometry, frame = editor.evaluatedFrame;
    asked.length = 0;
    const handles = getPivotHandles(geometry, {frame, selectedUid: 5, selectedUids: selected, showUnselected: false, viewScale: 1});
    assert.deepEqual(asked, ['geometryJoints'], 'one compact request for the selected figures');
    for (const uid of [1, 2, 3, 4, 5, 6])
      assert.equal(handles.filter(handle => handle.uid === uid).length, selected.has(uid) ? 1 + definitionHandleCount(walker) : 1, `figure ${uid}: its joints`);
    for (const group of geometry.objects.values()) {
      assert.equal(Object.hasOwn(group, 'joints'), selected.has(group.obj.unique_id));
      assert.ok(!built(group), 'even the selected figures leave segments lazy');
    }
    getPivotHandles(geometry, {frame, selectedUid: 5, selectedUids: selected, showUnselected: false, selectStatic: true});
    assert.deepEqual(asked, ['geometryJoints'], 'a miss needs no more coordinates when no figure has static endpoints');
    // The same groups as built one by one, each with a request of its own.
    const alone = freshRead(editor);
    for (const [slot, group] of geometry.objects) if (selected.has(group.obj.unique_id)) {
      void alone.objects.get(slot).segments;
      assert.deepEqual(group.joints, alone.objects.get(slot).joints);
      void group.segments;
      sameGroup(group, alone.objects.get(slot), `slot ${slot}`);
    }
    // Built groups ask nothing more.
    asked.length = 0;
    getPivotHandles(geometry, {frame, selectedUid: 5, selectedUids: selected, showUnselected: false, viewScale: 1});
    assert.deepEqual(asked, []);
  } finally { EditSession.prototype.query_packet = original; owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('a crowd of rigged figures reads the sliders in one batch without fetching their joints twice', {skip: !engineBuilt}, async () => {
  const report = rigExampleDocument('sliding-carriage');
  const first = report.keyframes[0].objects[0];
  report.keyframes = [createFrame(Array.from({length: 6}, (_, i) =>
    ({...first, unique_id: i + 1, object_slot: i, root_x: first.root_x + i * 120})), 4)];
  const {editor, owner} = await ownedEditor({demo: false}, report);
  const session = owner.session(), query = session.query_packet.bind(session), asked = [];
  session.query_packet = (kind, ...args) => { asked.push(kind); return query(kind, ...args); };
  shownLimits.eagerSegments = 0;
  try {
    const geometry = freshRead(editor);
    asked.length = 0;
    const handles = getPivotHandles(geometry, {showUnselected: true});
    const sliders = handles.filter(handle => handle.connector);
    assert.equal(sliders.length, 6);
    for (const handle of sliders) assert.equal(handle.point, handle.g.joints.get(handle.id));
    assert.deepEqual(asked, ['geometryGroups']);
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

test('a zoom resizes the descriptors to what they would be built as at the new scale', {skip: !engineBuilt}, async () => {
  // Small documents, read as a dense frame is: built on first read.
  shownLimits.eagerSegments = 0;
  const {editor, owner} = await ownedEditor({demo: false}, crowd(3));
  try {
    editor.seek(1);
    const options = {frame: editor.evaluatedFrame, selectedUid: 2, selectedUids: new Set([2]), viewScale: 1, maxDiameter: 12};
    const sizes = list => list.map(({baseRadius, ...handle}) => handle);
    for (const showUnselected of [true, false]) {
      const handles = getPivotHandles(editor.geometry, {...options, showUnselected});
      for (const viewScale of [.05, .4, 2.5, 9, -1.5]) {
        const resized = rescalePivotHandles(handles, {viewScale, maxDiameter: 12}), built = getPivotHandles(editor.geometry, {...options, showUnselected, viewScale});
        // baseRadius is the descriptors' bookkeeping: a size worked out once is kept where the scale makes it irrelevant.
        assert.deepEqual(sizes(resized), sizes(built), `scale ${viewScale}`);
        assert.deepEqual(resized.groups.map(group => [group.uid, group.offset, sizes(group.handles)]), built.groups.map(group => [group.uid, group.offset, sizes(group.handles)]));
        assert.ok(resized.groups.every(group => group.handles.every((handle, i) => handle === resized[group.offset + i])), 'the groups hold the descriptors of the list');
      }
    }
    // Seen whole, a crowd's joints are all the smallest size: the segments' lengths are not read.
    const reads = [];
    const fresh = freshRead(editor);
    for (const group of fresh.objects.values()) { const read = group.segmentLengths.bind(group); group.segmentLengths = () => { reads.push(group.slot); return read(); }; }
    const far = getPivotHandles(fresh, {...options, showUnselected: false, viewScale: .05, maxDiameter: 12});
    assert.deepEqual(reads, []); assert.ok(far.every(handle => handle.screenRadius === 2));
    assert.deepEqual(sizes(rescalePivotHandles(far, {viewScale: 1.3, maxDiameter: 12})), sizes(getPivotHandles(fresh, {...options, showUnselected: false, viewScale: 1.3, maxDiameter: 12})), 'sizes are worked out when they matter again');
    assert.ok(reads.length > 0);
  } finally { owner.release(); shownLimits.eagerSegments = EAGER_SEGMENTS; }
});

