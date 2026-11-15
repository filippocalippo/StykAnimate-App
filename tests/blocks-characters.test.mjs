// Block characters in the app (docs/BLOCKS.md, "Box figures" and "Items"; src/blocks/characters.mjs, box-turn.mjs, box-sections.mjs):
// on an editor the engine owns, in verify mode, what the interface does with the game art service and the box commands. A player from
// a skin and a mob are added, each one history step; Q and E turn the selection a view and a held key is one step; with the depth
// key held the point of a part under the pointer follows it (turn and tilt together, in whole views, worked out from the engine's read
// and checked against it), the body turning the whole figure; a mob's look is changed in one step that keeps its pose; an item dropped on a hand is inserted and held in one step
// that undo takes back whole, at rest in a rolled hand, and goes to the other hand when its holder flips; Properties shows Facing, Turn
// and Looks for box figures only, and a box figure's roll as its Angle. The service reads the made-up game and mob
// shapes of tests/support/game-art-fixture.mjs, and the skin is drawn by the test: nothing of any game.
import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {createGameArtService} from '../src/game-art/service.mjs';
import {webPlatform} from '../src/game-art/platforms.mjs';
import {MemoryBackend, WebGameArtStore} from '../src/game-art/web-store.mjs';
import {extractGameArt} from '../src/game-art/extract.mjs';
import {decodeTGA} from '../src/game-art/tga.mjs';
import {decodeDrawingPNGBytes} from '../src/drawing-png.mjs';
import {gameArt} from '../src/blocks/app-context.mjs';
import {placeFigure} from '../src/blocks/characters.mjs';
import {createTurnTracker, installBoxTurning, pressTargetAt, seenView, signedDegrees, stepOptions, tiltWordsKey, trunkOf, turnFor, turnSetting, turnTarget, turnWordsKey} from '../src/blocks/box-turn.mjs';
import {createGrabTracker, grabFrame} from '../src/blocks/box-grab.mjs';
import {viewDegrees, viewIndex} from '../src/blocks/box-dial.mjs';
import {boxLookSections, boxSections, forgetSources, nextLook} from '../src/blocks/box-sections.mjs';
import {looksLikeSkin} from '../src/blocks/skin-dialog.mjs';
import {inspectorDescriptor} from '../src/inspector-view.mjs';
import {applyInspectorChange, inspectorBindings} from '../src/inspector-bindings.mjs';
import {listedFigureRows} from '../src/figure-types.mjs';
import {modifiersFor} from '../src/touch/modifier-dock.mjs';
import {PIVOT_HANDLE_COLORS, getPivotHandleRadius, getPivotHandles, pickCanvasHandle, pickCanvasSegment, rescalePivotHandles} from '../src/canvas-interactions.mjs';
import {appendBaseHandle, isTrunk, offsetFor, partOffsets, positionOf, resetPart, selectedBase, selectedPart} from '../src/blocks/part-handles.mjs';
import {HOTKEY_BY_ID, HotkeyManager} from '../src/hotkeys.mjs';
import {javaGame, mobShapes} from './support/game-art-fixture.mjs';
import {rgbaPNG} from './support/zip-fixture.mjs';
import {ownedEditorSync} from './support/owned-editor.mjs';
import './support/engine-node.mjs';

const options = {demo: false, layerTimeline: true, propertyChannels: true};
const fixture = JSON.parse(readFileSync(new URL('../engine/tests/edit/sheet-movieclip.document.json', import.meta.url), 'utf8'));
const editorOn = () => ownedEditorSync(options, fixture, {recorded: false}).editor;

// ---- A game art service on a store in memory, its downloads the made-up game and mob shapes (as tests/game-art-service.test.mjs).

const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const decode = async (bytes, name) => {
  if (/\.tga$/i.test(name)) return decodeTGA(bytes);
  const {width, height, pixels} = await decodeDrawingPNGBytes(bytes);
  return {width, height, data: pixels};
};
const inPlace = () => async (job, {signal, onProgress, base}) => {
  const {catalogue, pictures, shapes} = await extractGameArt(job, {decode, signal, onProgress, base});
  return {catalogue, pictures: [...pictures].map(([sha, bytes]) => ({sha256: sha, bytes})), shapes: [...shapes].map(([id, model]) => ({id, model}))};
};
const GAME = javaGame(), SHAPES = mobShapes();
let connecting = null;
/** One service for the file (connecting reads the archives once): the made-up game and its mobs, the one the interface asks. */
function connected() {
  connecting ??= (async () => {
    const store = new WebGameArtStore({backend: new MemoryBackend(), channel: null, storage: null});
    const platform = webPlatform({store, download: async request => request.what === 'shapes'
      ? {bytes: SHAPES.slice().buffer, size: SHAPES.length, sha256: sha256(SHAPES), version: 'v-test'}
      : {bytes: GAME.slice().buffer, size: GAME.length, sha256: sha256(GAME), version: 'test-1', type: 'release'}});
    const service = createGameArtService({platform, runJob: inPlace(), decodePicture: decode});
    await service.connect({type: 'download', what: 'client'}, {mobs: false});
    await service.connect({type: 'download', what: 'shapes'});
    gameArt({use: service});
    return service;
  })();
  return connecting;
}

/** A skin made for the test: each 8 × 8 block its own colour. */
const skin = () => rgbaPNG(64, 64, (x, y) => [x * 4 % 256, y * 4 % 256, 128, 255]);

/** The document's state after `run`, undone, and redone: one history entry. */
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
const definition = (editor, typeId) => editor.report.figure_types.find(figure => figure.figure_type_id === typeId);
const shown = (editor, uid) => editor.evaluatedFrame.objects.find(object => object.unique_id === uid);
const partNamed = (editor, name) => editor.getBoxPose().parts.find(entry => entry.name === name);
const segmentIndex = (editor, name) => editor.figure.segments.findIndex(segment => segment.name === name);

/**
 * The player's model moved so that its body's pivot is the origin, as the rigs stand every figure (docs/BLOCKS.md, "A model made for
 * posing": the origin at the hips). A model already standing that way is returned as it is.
 */
function atHips(model) {
  const body = model.parts.find(part => part.parent == null && model.parts.some(other => other.parent === part.id));
  const shift = point => point.map((value, axis) => value - body.pivot[axis]);
  return {...model, parts: model.parts.map(part => ({...part, pivot: shift(part.pivot), end: shift(part.end),
    cubes: part.cubes.map(cube => ({...cube, origin: shift(cube.origin), ...(cube.pivot ? {pivot: shift(cube.pivot)} : {})}))}))};
}

/** A player added to a new editor, selected; `atHips`: its model standing as the rigs stand every figure. */
async function withPlayer({atHips: hips = false} = {}) {
  const service = await connected(), editor = editorOn(), made = await service.playerCharacter(skin());
  const object = placeFigure(editor, hips ? {...made, model: atHips(made.model)} : made, {name: 'Steve'});
  return {service, editor, uid: object.unique_id};
}

test('a player from a skin and a mob are added, each one history step, at the centre or where they were dropped', async () => {
  const service = await connected(), editor = editorOn();
  const player = await service.playerCharacter(skin());
  const added = undoable(editor, () => placeFigure(editor, player, {name: 'Steve', steps: 16}));
  assert.equal(editor.selectedUid, added.unique_id, 'the new figure is selected');
  const own = definition(editor, added.figure_type_id);
  assert.equal(own.name, 'Steve');
  assert.equal(own._styk.box.source.kind, 'own-skin', 'a skin is the person\'s own');
  assert.equal(editor.getBoxPose().ownSteps, 16, 'the turn step the setting asks for (blocksTurnSteps)');
  assert.deepEqual([shown(editor, added.unique_id).root_x, shown(editor, added.unique_id).root_y], [editor.report.canvas_width / 2, editor.report.canvas_height / 2], 'at the stage\'s centre');

  const beast = (await service.catalogue()).get('mob/beast');
  const made = await service.character(beast);
  const mob = undoable(editor, () => placeFigure(editor, made, {at: {x: 120, y: 340}, steps: 8}));
  assert.deepEqual([shown(editor, mob.unique_id).root_x, shown(editor, mob.unique_id).root_y], [120, 340], 'where it was dropped');
  const header = definition(editor, mob.figure_type_id)._styk.box;
  assert.deepEqual([definition(editor, mob.figure_type_id).name, header.source.key, header.source.look], ['Beast', 'mob/beast', {}]);
  assert.equal(editor.getBoxPose().ownSteps, null, 'eight views is the figure\'s own count: nothing is stored on the pose');
});

test('Q and E turn the selection a view, Shift tilts a part, the body turns the whole figure, and a held key is one history step', async () => {
  const {editor, uid} = await withPlayer();
  const app = fakeApp(editor);
  const turning = installBoxTurning(app);
  // The figure: E turns it right a view, as one step of history, said in the message slot.
  undoable(editor, () => { turning.run('box-turn-right', {timeStamp: 0}); turning.release('box-turn-right'); });
  assert.equal(editor.getBoxPose().view.turnDegrees, 45);
  // A held Q: the press turns at once, repeats faster than a view's time are not views, the release commits all of it as one step.
  const before = JSON.stringify(editor.serialize());
  turning.run('box-turn-left', {timeStamp: 1000});
  assert.equal(turning.message().message, '· front · 0°', 'the message slot names the view while the key is down');
  turning.run('box-turn-left', {timeStamp: 1050});
  turning.run('box-turn-left', {timeStamp: 1160});
  turning.run('box-turn-left', {timeStamp: 1320});
  turning.release('box-turn-left');
  assert.equal(signedDegrees(editor.getBoxPose().view.turnDegrees), -90, 'three views: the repeat 50 ms after the press is none');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo takes the whole hold back');

  // The head: E turns it, Shift+E tilts it up; the body (which carries the head and arms) turns the whole figure.
  editor.select(uid, segmentIndex(editor, 'Head'));
  turning.run('box-turn-right', {timeStamp: 2000}); turning.release('box-turn-right');
  turning.run('box-turn-right', {timeStamp: 3000}, {shift: true}); turning.release('box-turn-right');
  assert.deepEqual([partNamed(editor, 'Head').view.turnDegrees, partNamed(editor, 'Head').view.tiltDegrees], [45, 45]);
  editor.select(uid, segmentIndex(editor, 'Body'));
  const target = turnTarget(editor);
  assert.equal(target.whole, true, 'the body is the figure');
  assert.deepEqual(stepOptions(target, 1), {turn: 1});
  assert.deepEqual(stepOptions(target, -1, true), {segment: partNamed(editor, 'Body').segment, tilt: -1}, 'its tilt is its own: a lean');
  // Nothing to turn says so for a moment.
  editor.select(null);
  turning.run('box-turn-right', {timeStamp: 4000});
  assert.equal(turning.message().titleKey, 'blocksCharacters.turn.selectFirst');
  turning.cancel();
});

/**
 * Where the engine puts a part's handle (docs/engine/boxes.md, "The joint") once its points are drawn as `frame.place` says, its
 * turn and tilt `turn` and `tilt` views on: along its bone as drawn, at least 0.4 of the bone's length, along the model's axis most
 * across it for a bone seen end-on (up, then the character's left, then its front).
 */
function handleOf(frame, box, turn, tilt) {
  const base = frame.place(turn, tilt, box.pivot), far = frame.place(turn, tilt, box.end), bone = box.end.map((n, i) => n - box.pivot[i]);
  const [a, b, c, d] = frame.linear, full = Math.hypot(...bone) * Math.sqrt(Math.abs(a * d - b * c));
  let dx = far.x - base.x, dy = far.y - base.y;
  const length = Math.hypot(dx, dy);
  if (!(length > full * 1e-9)) {
    const across = [Math.abs(bone[1]), Math.abs(bone[0]), Math.abs(bone[2])];
    const axis = across[0] <= across[1] && across[0] <= across[2] ? [0, 1, 0] : across[1] <= across[2] ? [1, 0, 0] : [0, 0, 1];
    const tip = frame.place(turn, tilt, box.pivot.map((n, i) => n + axis[i]));
    dx = tip.x - base.x; dy = tip.y - base.y;
  }
  const norm = Math.hypot(dx, dy), handle = Math.max(length, 0.4 * full);
  return {x: base.x + dx / norm * handle, y: base.y + dy / norm * handle};
}

test('where a point of a part lands in another view is where the engine draws it: each part\'s end after a real step, in many poses', async () => {
  const {editor, uid} = await withPlayer();
  const figure = definition(editor, shown(editor, uid).figure_type_id), boxOf = segment => figure.segments.find(s => Number(s.segment_id) === segment)._stykBox;
  const poses = [
    {facing: 0},
    {facing: 90, parts: {Head: [45, 45]}},
    {facing: -135, parts: {Body: [0, 45], 'Left arm': [90, -45]}, roll: 0.6, mirror: true, scale: 1.5},
    {facing: 45, parts: {'Right leg': [45, 90], Head: [-90, 0]}, roll: -1.2},
  ];
  let checked = 0;
  for (const setup of poses) {
    editor.select(uid, -1); editor.resetPose(); editor.setBoxFacing({facing: setup.facing});
    for (const [name, [turn, tilt]] of Object.entries(setup.parts ?? {})) editor.setBoxPart({segment: partNamed(editor, name).segment, turn, tilt});
    // Every part swung away from its rest: a change of view keeps its swing, which `linear` carries.
    editor.updateObject({angles: shown(editor, uid).angles.map((angle, i) => angle + 0.15 * ((i % 3) - 1))});
    if (setup.mirror) editor.updateObject({image_text_flags: 1});
    if (setup.scale) editor.scaleSelection(setup.scale, {});
    if (setup.roll) editor.rotateFigure(setup.roll);
    const pose = editor.getBoxPose(), trunk = trunkOf(pose).segment;
    for (const part of pose.parts.filter(entry => !entry.node)) {
      const whole = part.segment === trunk;
      for (const [turn, tilt] of [[1, 0], [0, 1], [-1, 1], [2, -1]]) {
        const frame = grabFrame(pose, figure, {grab: part.segment, whole, tilt: part.segment});
        const expected = handleOf(frame, boxOf(part.segment), turn, tilt);
        editor.beginDrag('Turn');
        // The body turns the whole figure (its facing) and leans by its own tilt; any other part turns about its parent.
        if (whole) { editor.stepBoxTurn({turn}); editor.stepBoxTurn({segment: part.segment, tilt}); } else editor.stepBoxTurn({segment: part.segment, turn, tilt});
        const end = editor.getBoxPose().parts.find(entry => entry.segment === part.segment).end;
        editor.cancelDrag();
        assert.ok(Math.hypot(end.x - expected.x, end.y - expected.y) < 1e-3, `${part.name} in ${JSON.stringify(setup)}, ${turn} and ${tilt} views on: the engine draws its end at ${JSON.stringify(end)}, not ${JSON.stringify(expected)}`);
        checked++;
      }
    }
  }
  assert.equal(checked, 4 * 6 * 4);
});

/** The player turned to `facing` with every part at rest, selected as a whole. */
function standing(editor, uid, facing) {
  editor.select(uid, -1); editor.resetPose(); editor.setBoxFacing({facing});
  for (const part of editor.getBoxPose().parts) editor.setBoxPart({segment: part.segment, turn: 0, tilt: 0});
}
/** A point (scene units) `t` of the way from part `name`'s base to its end, moved `dx, dy`. */
const along = (editor, name, t, dx = 0, dy = 0) => {
  const part = partNamed(editor, name);
  return {x: part.base.x + (part.end.x - part.base.x) * t + dx, y: part.base.y + (part.end.y - part.base.y) * t + dy};
};
/** With D held over part `name` (the artwork pick finds it), a drag from `at` by `dx, dy` in twelve moves, slow enough not to be a flick. */
function dragPart(app, editor, uid, name, at, dx, dy, time) {
  app.art = name ? {uid, part: segmentIndex(editor, name)} : null;
  pointer(app.overlay, 'pointerdown', at.x, at.y, time);
  for (let step = 1; step <= 12; step++) pointer(app.overlay, 'pointermove', at.x + dx * step / 12, at.y + dy * step / 12, time + 300 + step * 20);
  pointer(app.overlay, 'pointerup', at.x + dx, at.y + dy, time + 600);
}
const viewOf = (editor, name) => { const view = partNamed(editor, name).view; return [signedDegrees(view.turnDegrees), signedDegrees(view.tiltDegrees)]; };

test('holding D, the point of a part under the pointer follows it: seen from the front sideways turns a head, up tilts it, a diagonal does both, each drag one history step', async () => {
  const {editor, uid} = await withPlayer();
  const app = fakeApp(editor), turning = installBoxTurning(app);
  await turning.ready;
  app.held = true;
  standing(editor, uid, 0);
  // While D is held the message slot names what a drag turns, in words that fit the rule.
  app.art = {uid, part: segmentIndex(editor, 'Head')};
  pointer(app.overlay, 'pointermove', along(editor, 'Head', 0.5).x, along(editor, 'Head', 0.5).y, 100);
  assert.deepEqual([turning.message().title, turning.message().message], ['Head', '· front · 0° · drag to turn it']);
  // Sideways across the middle of the face: the face follows the pointer to the side, two views, and never tilts.
  const before = JSON.stringify(editor.serialize());
  app.art = {uid, part: segmentIndex(editor, 'Head')};
  const face = along(editor, 'Head', 0.5);
  pointer(app.overlay, 'pointerdown', face.x, face.y, 1000);
  for (const [x, time] of [[face.x + 8, 1300], [face.x + 14, 1320]]) pointer(app.overlay, 'pointermove', x, face.y, time);
  assert.deepEqual([turning.message().title, turning.message().message], ['Head', '· turned right · 45°'], 'while it turns, what turns and its view');
  for (const [x, time] of [[face.x + 30, 1340], [face.x + 90, 1360], [face.x + 30, 1380]]) pointer(app.overlay, 'pointermove', x, face.y, time);
  pointer(app.overlay, 'pointerup', face.x + 30, face.y, 1400);
  assert.deepEqual(viewOf(editor, 'Head'), [90, 0], 'turned to the side, as far as the face can follow, and not tilted');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo takes the whole drag back');
  // Up from the face tilts it up; a diagonal turns and tilts it in one drag, said in one line.
  dragPart(app, editor, uid, 'Head', along(editor, 'Head', 0.5), 0, -20, 2000);
  assert.deepEqual(viewOf(editor, 'Head'), [0, 45], 'up tilts it up');
  editor.undo();
  const diagonal = JSON.stringify(editor.serialize());
  app.art = {uid, part: segmentIndex(editor, 'Head')};
  pointer(app.overlay, 'pointerdown', face.x, face.y, 3000);
  for (let step = 1; step <= 12; step++) pointer(app.overlay, 'pointermove', face.x + step * 1.5, face.y - step * 1.5, 3300 + step * 20);
  assert.equal(turning.message().message, '· turned right · 45° · tilted up · 45°');
  pointer(app.overlay, 'pointerup', face.x + 18, face.y - 18, 3600);
  assert.deepEqual(viewOf(editor, 'Head'), [45, 45], 'a diagonal turns and tilts');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), diagonal, 'in one step of history');
  // Esc during a drag puts it back, with no step of history.
  const untouched = {undo: editor.undoLabel, document: JSON.stringify(editor.serialize())};
  pointer(app.overlay, 'pointerdown', face.x, face.y, 4000);
  for (const [x, time] of [[face.x + 20, 4300], [face.x + 30, 4320]]) pointer(app.overlay, 'pointermove', x, face.y, time);
  turning.cancel();
  assert.deepEqual({undo: editor.undoLabel, document: JSON.stringify(editor.serialize())}, untouched);
  pointer(app.overlay, 'pointerup', face.x + 30, face.y, 4400);
  // A quick flick turns one view along the way it went, however far.
  pointer(app.overlay, 'pointerdown', face.x, face.y, 5000);
  pointer(app.overlay, 'pointermove', face.x + 60, face.y, 5040);
  pointer(app.overlay, 'pointerup', face.x + 70, face.y, 5060);
  assert.deepEqual(viewOf(editor, 'Head'), [45, 0], 'one view');
  // A limb hanging down twists when its surface is dragged sideways.
  editor.undo();
  dragPart(app, editor, uid, 'Right arm', along(editor, 'Right arm', 0.5, 1), 20, 0, 6000);
  assert.ok(viewOf(editor, 'Right arm')[0] !== 0 && viewOf(editor, 'Right arm')[1] === 0, `the arm twists: ${viewOf(editor, 'Right arm')}`);
  app.held = false;
  assert.equal(turning.message(), null, 'and nothing once D is up');
});

test('seen from the side, a drag up at the face raises it and at the back of the head lowers it, forward over the top nods it, and a hanging arm pulled forward comes forward', async () => {
  const {editor, uid} = await withPlayer();
  const app = fakeApp(editor);
  await installBoxTurning(app).ready;
  app.held = true;
  // Facing right: the face is toward the screen's right, 8 texels of 4 units across.
  standing(editor, uid, 90);
  dragPart(app, editor, uid, 'Head', along(editor, 'Head', 0.5, 13), 0, -60, 1000);
  assert.ok(viewOf(editor, 'Head')[1] > 0, `up at the face tilts it up: ${viewOf(editor, 'Head')}`);
  editor.undo();
  dragPart(app, editor, uid, 'Head', along(editor, 'Head', 0.5, -13), 0, -60, 2000);
  assert.ok(viewOf(editor, 'Head')[1] < 0, `up at the back of the head tilts it down: ${viewOf(editor, 'Head')}`);
  editor.undo();
  dragPart(app, editor, uid, 'Head', along(editor, 'Head', 0.97), 30, 0, 3000);
  assert.deepEqual(viewOf(editor, 'Head'), [0, -45], 'forward over the top nods it, and does not turn it');
  editor.undo();
  dragPart(app, editor, uid, 'Right arm', along(editor, 'Right arm', 0.9), 40, 0, 4000);
  assert.ok(viewOf(editor, 'Right arm')[1] > 0, `the hand pulled forward brings the arm forward: ${viewOf(editor, 'Right arm')}`);
});

test('over the body the whole figure turns and leans, over the origin or beside the selection a point in front of it is held, and D stays a 3D rig\'s', async () => {
  const {editor, uid} = await withPlayer();
  const app = fakeApp(editor);
  const turning = installBoxTurning(app);
  await turning.ready;
  app.held = true;
  standing(editor, uid, 0);
  // Over the body: sideways turns the whole figure (its facing), and the message names the figure.
  const chest = along(editor, 'Body', 0.5);
  app.art = {uid, part: segmentIndex(editor, 'Body')};
  pointer(app.overlay, 'pointermove', chest.x + 1, chest.y, 500);
  assert.deepEqual([turning.message().title, turning.message().message], ['Steve', '· front · 0° · drag to turn it']);
  dragPart(app, editor, uid, 'Body', chest, 40, 0, 1000);
  assert.equal(signedDegrees(editor.getBoxPose().view.turnDegrees), 90, 'the figure turned to face right');
  assert.deepEqual(viewOf(editor, 'Body'), [0, 0], 'the body itself neither turned nor leaned');
  editor.undo();
  // Seen from the side, the chest pulled forward leans the body forward (its front lowered), and everything it carries with it.
  standing(editor, uid, 90);
  dragPart(app, editor, uid, 'Body', along(editor, 'Body', 0.85), 40, 0, 2000);
  assert.ok(viewOf(editor, 'Body')[1] < 0 && signedDegrees(editor.getBoxPose().view.turnDegrees) === 90, `the body leans forward: ${viewOf(editor, 'Body')}`);
  editor.undo();
  // Over the origin, and over nothing with the figure selected: the whole figure, held by a point in front of its body.
  standing(editor, uid, 0);
  const origin = shown(editor, uid);
  app.art = null; app.handle = {uid, joint: -1, kind: 'origin'};
  dragPart(app, editor, uid, null, {x: origin.root_x, y: origin.root_y}, 30, 0, 3000);
  assert.ok(signedDegrees(editor.getBoxPose().view.turnDegrees) > 0, 'over the origin a drag to the right turns the figure right');
  editor.undo();
  app.handle = null;
  editor.select(uid, -1);
  dragPart(app, editor, uid, null, {x: origin.root_x + 300, y: origin.root_y}, 0, 40, 4000);
  assert.ok(viewOf(editor, 'Body')[1] !== 0 && editor.selectedJoint === -1, `over nothing the selected figure leans its body, and stays selected whole: ${viewOf(editor, 'Body')}`);
  editor.undo();
  // Without the key, or over a figure that is not a box figure, the stage's own handling is left alone.
  app.held = false;
  assert.equal(pointer(app.overlay, 'pointerdown', 100, 100, 5000).defaultPrevented, false);
  app.held = true;
  const stick = editor.evaluatedFrame.objects.find(object => object.unique_id !== uid).unique_id;
  app.art = {uid: stick};
  assert.equal(pointer(app.overlay, 'pointerdown', 100, 100, 5100).defaultPrevented, false, 'a stick figure under the pointer keeps D for depth posing');
  app.art = null; app.handle = {uid: stick, joint: 1, kind: 'segment'};
  editor.select(null);
  assert.equal(pointer(app.overlay, 'pointerdown', 100, 100, 5200).defaultPrevented, false, 'and so does its joint, with no block character selected');
});

/** A made-up head (an 8-texel cube on a body) seen at `facing`, drawn 4 scene units a texel: the frame a drag of it works in. */
function headFrame(facing, steps = 8) {
  const r = degrees => { const c = Math.cos(degrees * Math.PI / 180), s = Math.sin(degrees * Math.PI / 180); return [c, 0, s, 0, 1, 0, -s, 0, c]; };
  const pose = {steps, orient: r(facing), linear: [4, 0, 0, -4], parts: [
    {segment: 1, parent: null, orient: r(facing), linear: [4, 0, 0, -4], base: {x: 0, y: 0}, view: {turnDegrees: 0}},
    {segment: 2, parent: 1, orient: r(facing), linear: [4, 0, 0, -4], base: {x: 0, y: -48}, view: {turnDegrees: 0}}]};
  const figure = {segments: [
    {segment_id: 1, _stykBox: {pivot: [0, 0, 0], end: [0, 12, 0], cubes: [{origin: [-4, 0, -2], size: [8, 12, 4]}]}},
    {segment_id: 2, _stykBox: {pivot: [0, 12, 0], end: [0, 20, 0], cubes: [{origin: [-4, 12, -4], size: [8, 8, 8]}]}}]};
  return grabFrame(pose, figure, {grab: 2, tilt: 2});
}

test('a turning drag: views come from where the pointer is, past half a view, a lever on the axis of a turn turns nothing, and a flick is one view', () => {
  const frame = headFrame(0);
  const tracker = (point, options = {}) => {
    const held = point.normal ? point : {point, normal: [0, 0, 1]};
    return createGrabTracker({place: (turn, tilt) => frame.place(turn, tilt, held.point), shows: (turn, tilt) => frame.shows(turn, tilt, held.normal), at: frame.place(0, 0, held.point), time: 0, views: 8, ...options});
  };
  // The middle of the face (4 texels in front of the turn's axis): a view each 15 px or so, the second as the face reaches the side.
  const face = [0, 16, 4], start = frame.place(0, 0, face), drag = tracker(face);
  assert.deepEqual(drag.move(start.x + 9, start.y, 300), {turn: 0, tilt: 0}, 'not yet past half a view');
  assert.deepEqual(drag.move(start.x + 12, start.y, 320), {turn: 1, tilt: 0});
  for (const [x, time] of [[11.5, 340], [12.5, 360], [11, 380]]) assert.equal(drag.move(start.x + x, start.y, time).turn, 1, 'a pointer resting between two views keeps its view');
  assert.equal(drag.move(start.x + 60, start.y, 400).turn, 2, 'a fast move passes the views on the way');
  assert.equal(drag.move(start.x + 400, start.y, 420).turn, 2, 'and no further than the point can follow: past the side, the face would turn away');
  assert.deepEqual(drag.move(start.x, start.y, 440), {turn: 0, tilt: 0}, 'back where it started, the views come back');
  assert.deepEqual(drag.move(start.x - 30, start.y - 30, 460), {turn: -2, tilt: 2}, 'a diagonal turns and tilts');
  // A flick: a young drag passes no more than a view, and what it travels further is let go of.
  const flick = tracker(face);
  assert.equal(flick.move(start.x + 200, start.y, 50).turn, 1, 'a young drag passes no more than a view');
  assert.equal(flick.move(start.x + 205, start.y, 400).turn, 1, 'and goes on from where the pointer is');
  assert.equal(flick.move(start.x + 230, start.y, 420).turn, 2);
  const short = tracker(face);
  short.move(start.x + 7, start.y, 40);
  assert.deepEqual(short.end(60), {turn: 1, tilt: 0}, 'a flick too short to reach a view still turns the one it went toward');
  // Seen from the side: over the top, forward nods it and the turn (which moves the point alike) stays out.
  const side = headFrame(90), sideways = (held, options = {}) => createGrabTracker({place: (turn, tilt) => side.place(turn, tilt, held.point),
    shows: (turn, tilt) => side.shows(turn, tilt, held.normal), at: side.place(0, 0, held.point), time: 0, views: 8, ...options});
  const edge = {point: [-4, 19.9, 0], normal: [-1, 0, 0]}, over = side.place(0, 0, edge.point);
  assert.deepEqual(sideways(edge).move(over.x + 40, over.y, 300), {turn: 0, tilt: -1});
  // Pressed on the axis of the turn (the middle of the top) a drag every way turns nothing: no leverage; the tilt still follows, and
  // a fast drag every way never spins it.
  const onAxis = {point: [0, 20, 0], normal: [0, 1, 0]}, top = side.place(0, 0, onAxis.point), still = sideways(onAxis);
  assert.deepEqual(still.move(top.x + 20, top.y, 300), {turn: 0, tilt: -1}, 'forward, the tilt follows: it nods');
  for (let i = 0, was = still.tilt; i < 40; i++) {
    const views = still.move(top.x + 500 * Math.cos(i), top.y + 500 * Math.sin(i), 340 + i);
    assert.ok(views.turn === 0 && Math.abs(views.tilt - was) <= 4, `no leverage for the turn, and at most four views a move: ${JSON.stringify(views)} after ${was}`);
    was = views.tilt;
  }
});

test('Properties\' Tilt label scrubs a view every 24 px sideways, a boundary needs 4 px past it either way, and a flick is one view', () => {
  const tracker = createTurnTracker({x: 0, y: 0, time: 0});
  assert.equal(tracker.move(15, 30, 320).steps, 0, 'the first view at 12 + 4 px, up or down counting for nothing');
  assert.equal(tracker.move(17, 0, 340).steps, 1);
  assert.equal(tracker.move(9, 0, 360).steps, 1, 'back to 9 px keeps the view');
  assert.equal(tracker.move(7, 0, 380).steps, 0, 'and 7 px leaves it');
  assert.equal(tracker.move(-100, 0, 400).steps, -4);
  const flick = createTurnTracker({x: 0, y: 0, time: 0});
  assert.equal(flick.move(200, 0, 50).steps, 1, 'a young scrub passes no more than a view');
  assert.equal(flick.move(222, 0, 420).steps, 2, 'and what it travelled further is let go of');
  const short = createTurnTracker({x: 0, y: 0, time: 0});
  short.move(8, 0, 40);
  assert.deepEqual(short.end(60), {axis: 'x', steps: 1}, 'a flick too short for a boundary still turns its view');
});

test('what a press with D held turns: the origin, the part under the pointer (the selected one where parts overlap), else the selection', () => {
  const isBox = uid => uid === 1 || uid === 2;
  const selected = {uid: 1, joint: 3, count: 1};
  assert.deepEqual(pressTargetAt({handle: {uid: 1, joint: -1, kind: 'origin'}, artwork: {uid: 1, part: 2}, selected, isBox}), {uid: 1, joint: -1, from: 'origin'});
  assert.deepEqual(pressTargetAt({handle: {uid: 1, joint: 4, kind: 'segment'}, artwork: {uid: 1, part: 2}, selected, isBox}), {uid: 1, joint: 2, from: 'part'},
    'a hand\'s joint on the arm is not what turns: the arm\'s faces are');
  assert.deepEqual(pressTargetAt({artwork: {uid: 1, part: 2, parts: [2, 3]}, selected, isBox}), {uid: 1, joint: 3, from: 'part'}, 'the selected part behind keeps the press');
  assert.deepEqual(pressTargetAt({artwork: {uid: 2, part: 2, parts: [2, 3]}, selected, isBox}), {uid: 2, joint: 2, from: 'part'}, 'on another figure, the nearest');
  assert.deepEqual(pressTargetAt({artwork: {uid: 2}, selected, isBox}), {uid: 2, joint: -1, from: 'part'}, 'a box figure without a part there: the figure');
  assert.deepEqual(pressTargetAt({selected, isBox}), {uid: 1, joint: 3, from: 'selection'});
  assert.equal(pressTargetAt({selected: {uid: 1, joint: -1, count: 2}, isBox}), null, 'not for a selection of several');
  assert.equal(pressTargetAt({artwork: {uid: 7, part: null}, selected, isBox}), null, 'another figure\'s artwork keeps D');
  assert.equal(pressTargetAt({handle: {uid: 7, joint: 2, kind: 'segment'}, selected, isBox, posesInDepth: uid => uid === 7}), null, 'and so does a joint of a 3D rig');
  assert.deepEqual(pressTargetAt({handle: {uid: 7, joint: 2, kind: 'segment'}, artwork: {uid: 1, part: 2}, selected, isBox}), {uid: 1, joint: 2, from: 'part'},
    'the joint of a flat stick figure over a part is passed over');
});

test('the trunk is the root part that carries others, or a lone root part; the whole figure tilts by leaning it', async () => {
  const part = (segment, parent, extra = {}) => ({segment, parent, node: false, ...extra});
  assert.equal(trunkOf({parts: [part(1, null), part(7, null), part(2, 1)]}).segment, 1, 'a torso with legs hanging from the root too');
  assert.equal(trunkOf({parts: [part(5, null)]}).segment, 5, 'a slime: one part that carries nothing');
  assert.equal(trunkOf({parts: [part(1, null), part(2, null)]}), null, 'two loose parts: no trunk');
  assert.equal(trunkOf({parts: [part(1, null), part(2, null, {node: true})]}).segment, 1, 'a node is no part');
  const {editor, uid} = await withPlayer();
  const app = fakeApp(editor), turning = installBoxTurning(app);
  editor.select(uid, -1);
  turning.run('box-turn-right', {timeStamp: 0}, {shift: true}); turning.release('box-turn-right');
  assert.equal(partNamed(editor, 'Body').view.tiltDegrees, 45, 'Shift+E on the figure leans its body');
  const facing = boxSections(editor)[0];
  assert.equal(facing.rows[1].rows[0].key, 'box_tilt', 'Facing shows the body\'s Tilt');
  assert.equal(facing.rows[1].rows[0].value, 45);
  assert.equal(facing.rows[1].rows[0].data['box-segment'], partNamed(editor, 'Body').segment);
});

test('views are named as the viewer sees them, and the dial counts them from the front toward the viewer\'s right', () => {
  assert.deepEqual([0, 45, 90, 135, 180, -45, -90, 270, 22.5].map(degrees => turnWordsKey(degrees).split('.').at(-1)),
    ['front', 'turnedRight', 'facingRight', 'awayRight', 'back', 'turnedLeft', 'facingLeft', 'facingLeft', 'turnedRight']);
  assert.equal(turnWordsKey(45, 'viewLabel'), 'blocksCharacters.viewLabel.turnedRight');
  assert.deepEqual([0, 45, -22.5].map(degrees => tiltWordsKey(degrees).split('.').at(-1)), ['level', 'tiltedUp', 'tiltedDown']);
  assert.deepEqual([0, 1, 4, 7].map(index => viewDegrees(index, 8)), [0, 45, 180, -45]);
  assert.deepEqual([0, 44, -45, 100, 22.5, -22.5].map(degrees => viewIndex(degrees, 8)), [0, 1, 7, 2, 1, 7], 'the nearest view, a half away from zero');
  assert.equal(viewIndex(33.75, 16), 2);
});

/**
 * A pose as `getBoxPose` reads it: `steps` views a turn, the figure facing `facing` views, and parts `[segment, parent, turn, tilt]`
 * (their own turn and tilt in views, in their parent's frame).
 */
function posed(steps, facing, parts) {
  const wrap = n => ((n % steps) + steps) % steps, degrees = n => signedDegrees(n * 360 / steps);
  return {steps, facing: degrees(facing), view: {turn: wrap(facing), tilt: 0, steps, turnDegrees: degrees(facing), tiltDegrees: 0},
    parts: parts.map(([segment, parent, turn = 0, tilt = 0]) => ({segment, parent, name: `Part ${segment}`, turn: degrees(turn), tilt: degrees(tilt),
      view: {turn: wrap(turn), tilt: wrap(tilt), steps, turnDegrees: degrees(turn), tiltDegrees: degrees(tilt)}}))};
}
const seenDegrees = (pose, segment, options) => seenView(pose, segment, options).turnDegrees;

test('a part shows the view it is seen in: the facing plus every turn from the root down to it, and setting it is the inverse', () => {
  // A body (1) at the root, a head (2) on it: facing front, right, back and left, the head at rest and turned one view.
  for (const facing of [0, 2, 4, 6]) {
    assert.equal(seenDegrees(posed(8, facing, [[1, null], [2, 1]]), 2), signedDegrees(facing * 45), `the head at rest, facing ${facing * 45}°`);
    assert.equal(seenDegrees(posed(8, facing, [[1, null], [2, 1, 1]]), 2), signedDegrees(facing * 45 + 45), `the head turned a view, facing ${facing * 45}°`);
  }
  assert.equal(seenDegrees(posed(8, 2, [[1, null], [2, 1]]), null), 90, 'the whole figure shows its facing');
  // A chain of three, each turned a view, on a figure facing right: seen turned away to the left.
  const chain = posed(8, 2, [[1, null, 1], [2, 1, 1], [3, 2, 1]]);
  assert.deepEqual([1, 2, 3].map(segment => seenDegrees(chain, segment)), [135, 180, -135]);
  // A lean above changes no turn: a head on a body leaning a quarter turn faces where the body faces plus its own turn.
  assert.equal(seenDegrees(posed(8, 2, [[1, null, 0, 2], [2, 1, 1]]), 2), 135);
  // Sixteen views: 90° and 67.5° are 157.5°.
  assert.equal(seenDegrees(posed(16, 4, [[1, null], [2, 1, 3]]), 2), 157.5);
  // Drawn mirrored (its mirror flag), every view shows the other way round; a flip, which negates the facing and every turn, needs nothing.
  assert.equal(seenDegrees(posed(8, 2, [[1, null], [2, 1, 1]]), 2, {mirrored: true}), -135);
  assert.equal(seenDegrees(posed(8, -2, [[1, null], [2, 1, -1]]), 2), -135, 'the flipped figure reads as its picture does');
  // Setting is the inverse: the stored turn is the chosen view less what the parent shows.
  assert.equal(turnFor(posed(8, 2, [[1, null], [2, 1]]), 2, 0), -90, 'facing right, the head seen from the front is turned a quarter left');
  assert.equal(turnFor(posed(8, 2, [[1, null], [2, 1]]), null, 3), 135, 'the facing is the view itself');
  for (const steps of [8, 16]) for (const mirrored of [false, true]) for (let index = 0; index < steps; index++) {
    const pose = posed(steps, 3, [[1, null, 1, 1], [2, 1, 2], [3, 2, -1]]);
    const part = pose.parts[2], stored = turnFor(pose, 3, index, {mirrored}), n = viewIndex(stored, steps);
    part.turn = stored; part.view = {...part.view, turn: n, turnDegrees: viewDegrees(n, steps)};
    assert.equal(seenView(pose, 3, {mirrored}).turn, index, `${steps} views${mirrored ? ', mirrored' : ''}: chosen ${index}, seen in it`);
  }
});

test('Properties, the dial and the message slot say the view a part is seen in, and what is chosen there is what is seen', async () => {
  const {editor, uid} = await withPlayer();
  const head = segmentIndex(editor, 'Head');
  // At every view of the figure, every part of an upright chain shows where the engine sees it from.
  for (let index = 0; index < 8; index++) {
    editor.select(uid, -1);
    editor.setBoxFacing({facing: index * 45});
    if (index % 2) editor.setBoxPart({segment: partNamed(editor, 'Head').segment, turn: -45});
    const pose = editor.getBoxPose();
    // A hand rests at an angle to its arm: below a rest the engine's `seen` is not all of the turn (`upright` false), so it is not compared.
    const upright = pose.parts.filter(part => part.seen.upright);
    assert.deepEqual(upright.map(part => part.name).filter(name => /Head|Body|arm|leg/.test(name)).length, 6, 'the head, body, arms and legs are upright');
    for (const part of upright) {
      assert.equal(seenView(pose, part.segment).turnDegrees, signedDegrees(part.seen.turnDegrees), `${part.name}, facing ${index * 45}°`);
    }
  }
  editor.select(uid, -1);
  editor.setBoxPart({segment: partNamed(editor, 'Head').segment, turn: 0});
  editor.setBoxFacing({facing: 90});
  editor.select(uid, head);
  const pose = () => boxSections(editor, {joint: true})[0], html = () => pose().rows[0].html;
  assert.match(html(), /aria-valuenow="2"[^>]*aria-valuetext="Facing right, 90°"/, 'the head of a figure facing right is seen from its right');
  assert.match(html(), /data-i18n="blocksCharacters\.viewLabel\.facingRight"/, 'and the words beside the dial say so');
  // The front notch chosen: the head is stored turned a quarter left, seen from the front, as one history step.
  undoable(editor, () => editor.setBoxPart(turnSetting(turnTarget(editor), 0)));
  assert.equal(partNamed(editor, 'Head').turn, -90);
  assert.equal(partNamed(editor, 'Head').seen.turnDegrees, 0, 'the engine sees it from the front');
  assert.match(html(), /aria-valuenow="0"[^>]*aria-valuetext="Front, 0°"/);
  editor.undo();
  assert.equal(partNamed(editor, 'Head').turn, 0, 'undo puts the head back');
  // A step turns a view from where it is seen, and the message slot names that view.
  const turning = installBoxTurning(fakeApp(editor));
  turning.run('box-turn-right', {timeStamp: 0});
  assert.equal(turning.message().message, '· turned away, right · 135°');
  turning.release('box-turn-right');
  editor.undo();
  // Rolled a quarter turn (lying down), the head is still seen from its right: the roll turns the picture, not the view.
  editor.rotateFigure(-Math.PI / 2);
  assert.match(html(), /aria-valuetext="Facing right, 90°"/);
  editor.undo();
  // A lean above: the head's turn still adds to the facing, and its Tilt (its own) says whose tilt it rides on.
  editor.setBoxPart({segment: partNamed(editor, 'Body').segment, tilt: 45});
  assert.match(html(), /aria-valuetext="Facing right, 90°"/);
  assert.deepEqual(pose().rows.find(row => row.textKey === 'blocksCharacters.tiltAddsTo')?.text, "Head's tilt adds to Body's (tilted up · 45°)");
  assert.equal(pose().rows[1].rows[0].value, 0, 'the head\'s own tilt');
  editor.undo();
  assert.ok(!pose().rows.some(row => row.textKey === 'blocksCharacters.tiltAddsTo'), 'no note while nothing above leans');
  // Drawn mirrored, its front points to the screen's left: the dial and a step go the way the picture does.
  editor.select(uid, -1);
  editor.updateObject({image_text_flags: 1});
  editor.select(uid, head);
  assert.match(html(), /aria-valuetext="Facing left, 90°"/);
  turning.run('box-turn-right', {timeStamp: 1000});
  assert.equal(turning.message().message, '· turned left · 45°', 'E turns it toward the screen\'s right');
  turning.release('box-turn-right');
  editor.setBoxPart(turnSetting(turnTarget(editor), 0));
  assert.equal(partNamed(editor, 'Head').seen.turnDegrees, 0, 'the front chosen is the front seen');
  turning.cancel();

  // A long four-legged animal starts seen from its side (its model's facing): every part reads so from the first moment.
  const service = await connected(), beast = placeFigure(editor, await service.character((await service.catalogue()).get('mob/beast')), {});
  const animal = editor.getBoxPose({object: beast.unique_id});
  assert.equal(animal.facing, 90);
  for (const part of animal.parts.filter(entry => !entry.node)) {
    assert.equal(seenView(animal, part.segment).turnDegrees, 90, `${part.name} is seen from its right`);
    if (part.seen.upright) assert.equal(part.seen.turnDegrees, 90, `and the engine sees ${part.name} so`);
  }
  editor.select(beast.unique_id, segmentIndex(editor, 'Head'));
  assert.match(html(), /aria-valuetext="Facing right, 90°"/, "its head's dial says so");
  undoable(editor, () => editor.setBoxPart(turnSetting(turnTarget(editor), 0)));
  assert.equal(partNamed(editor, 'Head').seen.turnDegrees, 0, 'and the front chosen on it is the front seen');
});

test('a turn is part of the pose key: it holds between keys even when they ease, and Auto key keys it at the playhead', async () => {
  const {editor, uid} = await withPlayer();
  const layer = editor.layerForUid(uid), facing = tick => { editor.seek(tick, {allowBeyondEnd: true}); editor.select(uid, -1); return editor.getBoxPose().view.turnDegrees; };
  const keys = () => editor.layerFrameKeys(layer).map(key => key.tick);
  // The player was added to the key at 0; a copy of that key at 4 holds it too (the fixture's next key is at 6).
  editor.sheetInsertKey([layer], 4, {blank: false});
  editor.sheetSetEasing([layer], 0, 4, {interpolation: 'linear'});
  editor.seek(4); editor.select(uid, -1);
  editor.setBoxFacing({facing: 90});
  assert.deepEqual([facing(0), facing(2), facing(3), facing(4)], [0, 0, 0, 90], 'the view holds until the next key, never sliding');
  editor.autoKey = true;
  editor.seek(2); editor.select(uid, -1);
  const before = JSON.stringify(editor.serialize());
  editor.stepBoxTurn({turn: -1});
  assert.ok(keys().includes(2), `Auto key made a key at the playhead: ${JSON.stringify(keys())}`);
  assert.deepEqual([facing(0), facing(2), facing(4)], [0, 315, 90], 'the key before keeps its view');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo step');
});

test('a mob\'s look changes in one history step that re-skins it and keeps its pose', async () => {
  const service = await connected(), editor = editorOn();
  const beast = (await service.catalogue()).get('mob/beast');
  const mob = placeFigure(editor, await service.character(beast), {});
  editor.setBoxFacing({facing: 90});
  const typeId = mob.figure_type_id, source = definition(editor, typeId)._styk.box.source;
  const coat = service.looks(beast).find(choice => choice.id === 'query.variant');
  const look = nextLook(source, coat, '1');
  assert.deepEqual(look, {'query.variant': 1}, 'a select\'s text is the choice\'s number');
  const made = await service.character(beast, look);
  undoable(editor, () => editor.replaceBoxModel({figure: typeId, model: made.model, picture: made.picture.bytes, source: made.source}));
  assert.deepEqual(definition(editor, typeId)._styk.box.source.look, {'query.variant': 1});
  assert.equal(editor.getBoxPose().facing, 90, 'the pose is kept');
  assert.deepEqual(nextLook({look: {'query.variant': 1}}, {id: 'tint.leather', default: 0}, '#ff0000'), {'query.variant': 1, 'tint.leather': '#ff0000'}, 'a colour typed stays a colour');
});

test('an item dropped on a hand is inserted and held there in one history step, and undo takes both away', async () => {
  const {service, editor, uid} = await withPlayer();
  const hand = editor.getBoxPose().parts.find(entry => entry.node && entry.name === 'Right hand');
  const sword = await service.item((await service.catalogue()).get('item/ruby_sword'));
  const before = JSON.stringify(editor.serialize());
  const held = placeFigure(editor, sword, {at: {x: 50, y: 50}, hold: {uid, id: hand.segment}});
  const join = shown(editor, held.unique_id).join;
  assert.equal(join?.target_handle_id, hand.segment, 'joined to the hand');
  assert.equal(editor.evaluatedFrame.objects[join.target_object_slot].unique_id, uid);
  assert.deepEqual(shown(editor, held.unique_id)._stykBox ?? {}, {}, 'no facing of its own: the hand holds it as a tool');
  const holder = editor.geometry.objects.get(join.target_object_slot), item = [...editor.geometry.objects.values()].find(g => g.obj?.unique_id === held.unique_id);
  const at = holder.joints.get(hand.segment);
  assert.ok(Math.hypot(item.root.x - at.x, item.root.y - at.y) < 1e-6, 'its grip is at the hand');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo takes the item and its join away');
  editor.redo();
  assert.equal(shown(editor, held.unique_id)?.join?.target_handle_id, hand.segment);

  // Dropped on the hand of a figure lying down, an item lies at rest in that hand as one held before the fall does.
  const slotOfHolder = () => editor.evaluatedFrame.objects.findIndex(object => object.unique_id === uid);
  const pointing = id => { const g = [...editor.geometry.objects.values()].find(entry => entry.obj?.unique_id === id); return g.segments[0].angle; };
  editor.select(uid, -1);
  editor.rotateFigure(Math.PI / 2);
  const second = placeFigure(editor, sword, {at: {x: 300, y: 50}, hold: {uid, id: hand.segment}});
  assert.ok(Math.abs(Math.atan2(Math.sin(pointing(second.unique_id) - pointing(held.unique_id)), Math.cos(pointing(second.unique_id) - pointing(held.unique_id)))) < 1e-9,
    'at rest in the hand of a rolled figure, whatever way it pointed before');
  editor.undo();
  editor.select(uid, -1);
  editor.rotateFigure(-Math.PI / 2);

  // Flipped, the holder holds it in the other hand, which the flip gives the first hand's pose: the picture's mirror image.
  const leftHand = editor.getBoxPose({object: uid}).parts.find(entry => entry.node && entry.name === 'Left hand');
  editor.select(uid, -1);
  editor.mirrorFigure('horizontal');
  assert.equal(shown(editor, held.unique_id).join.target_handle_id, leftHand.segment, 'in the left hand after a flip');
  const flipped = editor.geometry.objects.get(slotOfHolder()), grip = [...editor.geometry.objects.values()].find(g => g.obj?.unique_id === held.unique_id).root;
  assert.ok(Math.hypot(grip.x - flipped.joints.get(leftHand.segment).x, grip.y - flipped.joints.get(leftHand.segment).y) < 1e-6, 'its grip at that hand');
  editor.undo();

  // Turned so that the sword points away, the holder draws it behind itself (as playback does): its joints are drawn and
  // picked under the holder's too. Turned the other way it is drawn in the order the key gives, in front.
  const slotOf = id => editor.evaluatedFrame.objects.findIndex(object => object.unique_id === id);
  const seen = [0, 90, 180, 270].map(facing => {
    editor.select(uid, -1);
    editor.setBoxFacing({facing});
    const order = editor.geometry.drawOrder;
    const handles = getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: uid});
    const firstOf = id => handles.findIndex(handle => handle.uid === id);
    return {facing, behind: Boolean(order) && order.indexOf(slotOf(held.unique_id)) < order.indexOf(slotOf(uid)), order, jointsUnder: firstOf(held.unique_id) < firstOf(uid)};
  });
  assert.ok(seen.some(view => view.behind) && seen.some(view => view.order === null), `behind in some views, in front in others: ${JSON.stringify(seen)}`);
  assert.ok(seen.every(view => view.jointsUnder === view.behind), 'its joints lie under the holder\'s exactly where its picture does');
});

test('Properties shows Facing for a box figure, Turn and Tilt for its part, Looks for a mob, and nothing for a stick figure', async () => {
  const service = await connected(), editor = editorOn();
  editor.select(editor.evaluatedFrame.objects[0].unique_id, -1);
  assert.deepEqual(boxSections(editor), [], 'a stick figure has none');
  const beast = (await service.catalogue()).get('mob/beast');
  const mob = placeFigure(editor, await service.character(beast), {});
  const facing = boxSections(editor);
  assert.deepEqual(facing.map(section => section.id), ['box-turn']);
  assert.equal(facing[0].titleKey, 'blocksCharacters.facing');
  // The made-up beast is a long four-legged animal: it starts seen from its side (its model's facing).
  assert.match(facing[0].rows[0].html, /role="slider"[^>]*aria-valuemax="7"[^>]*aria-valuenow="2"[^>]*aria-valuetext="Facing right, 90°"/, 'one slider, a screen reader hears its view');
  editor.select(mob.unique_id, segmentIndex(editor, 'Head') >= 0 ? segmentIndex(editor, 'Head') : 1);
  const turn = boxSections(editor, {joint: true});
  assert.equal(turn[0].titleKey, 'blocksCharacters.pose', 'a part has its whole pose in one section');
  assert.equal(turn[0].rows[1].rows[0].key, 'box_tilt', 'Tilt in the stepper\'s grammar');
  // In Properties, the part's Pose holds its Angle (its swing) beside Tilt; the Joint section and what a box part does not have (draw order,
  // shape) are left out, and its quick row flips the character and resets the part instead of Front and Back.
  const part = inspectorDescriptor({editor}), sectionsOf = descriptor => descriptor.sections.filter(Boolean);
  const pose = sectionsOf(part).find(section => section.id === 'box-turn');
  assert.deepEqual(pose.rows[1].rows.map(row => row.key), ['box_tilt', 'box_swing']);
  assert.ok(sectionsOf(part).find(section => section.id === 'joint').hidden, 'no Joint section beside Pose');
  const style = sectionsOf(part).find(section => section.id === 'style').rows[0].rows.filter(Boolean);
  assert.ok(!style.some(row => row.key === 'segment_z_order' || row.id === 'segment-shape'), 'no draw order or shape for a box part');
  assert.equal(part.quick.context, 'box-part');
  editor.select(mob.unique_id, -1);
  assert.equal(inspectorDescriptor({editor}).quick.context, 'box', "a character's quick row says On top and Behind");
  // Looks are read from the service once, then shown: the choices this mob has.
  editor.select(mob.unique_id, -1);
  forgetSources();
  assert.deepEqual(boxLookSections(editor), [], 'nothing until the service answered');
  await new Promise(resolve => setTimeout(resolve, 50));
  const [looks] = boxLookSections(editor);
  assert.equal(looks.id, 'box-looks');
  const fields = looks.rows.flatMap(row => row.rows ?? [row]).map(row => row.label).filter(Boolean);
  assert.deepEqual(fields.slice(0, 3), service.looks(beast).filter(choice => !choice.requires).map(choice => choice.name).slice(0, 3));

  // Transform's Angle of a box figure is its roll, whatever its body's own swing; typed, it rolls the figure through Rotate figure.
  const angle = () => inspectorDescriptor({editor}).sections.find(section => section?.id === 'transform').rows[0].rows.find(row => row?.key === 'rotation').value;
  const body = segmentIndex(editor, 'Body');
  editor.updateObject({angles: editor.object.angles.map((value, index) => index === body ? value + 0.4 : value)});
  assert.equal(angle(), 0, "the body's swing is not the figure's angle");
  const ctx = {editor, state: {}, stats: {feature() {}}, guarded: run => run, pause() {}, finishCurrentEdit() {}, queueUI() {}, requestRender() {},
    rangeFrames: () => undefined, builderActive: () => false, usesBuilderBranch: () => false};
  const field = value => ({id: '', name: '', dataset: {field: 'rotation'}, value: String(value), get valueAsNumber() { return Number(this.value); },
    matches: selector => selector === '[data-field]'});
  applyInspectorChange(inspectorBindings(ctx), {target: field(90)});
  assert.ok(Math.abs(editor.getBoxPose().roll - 90) < 1e-9 && Math.abs(angle() - 90) < 1e-9, 'typed 90, it lies down clockwise');
  applyInspectorChange(inspectorBindings(ctx), {target: field(-30)});
  assert.ok(Math.abs(editor.getBoxPose().roll + 30) < 1e-9, 'and leans back');
});

test('a selected part shows where it hangs as an orange handle, and a press keeps the selected part where parts overlap', async () => {
  const {editor, uid} = await withPlayer();
  const arm = segmentIndex(editor, 'Right arm'), body = segmentIndex(editor, 'Body'), hand = segmentIndex(editor, 'Right hand');
  // The engine's part offsets, as the interface sees them once a build has them (this test's engine may not yet).
  const calls = [], moving = new Proxy(editor, {get: (target, key) => key === 'moveBoxPart' || key === 'resetBoxPart' ? options => calls.push([key, options]) : Reflect.get(target, key, target)});
  const handlesOf = joint => { editor.select(uid, joint); return getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: uid, selectedJoint: joint}); };
  const appended = (joint, view = moving, options = {}) => {
    const handles = handlesOf(joint), before = handles.length;
    appendBaseHandle(handles, editor.geometry, {editor: view, tool: 'select', builder: false, ...options});
    return handles.length > before ? handles : null;
  };
  if (!partOffsets(editor)) assert.equal(appended(arm, editor), null, 'no base handle where the engine cannot move parts');
  const handles = appended(arm), base = handles.at(-1), slot = editor.evaluatedFrame.objects.findIndex(object => object.unique_id === uid);
  const start = editor.geometry.objects.get(slot).segments[arm].start;
  assert.equal(base.kind, 'base');
  assert.equal(base.joint, arm);
  assert.deepEqual([base.point.x, base.point.y], [start.x, start.y], 'where the arm hangs: its shoulder');
  assert.equal(base.color, PIVOT_HANDLE_COLORS.origin, 'the orange that moves what it belongs to');
  assert.notEqual(base.color, handles.find(handle => handle.uid === uid && handle.joint === arm && handle.kind === 'segment').color, 'unlike the red end that swings it');
  assert.equal(handles.groups.at(-1).handles[0], base, 'in a group of its own, drawn last and found first');
  assert.equal(appended(-1), null, 'not for the whole figure: a small character stays calm');
  assert.equal(appended(hand), null, 'not for a hand, which is its own end');
  assert.equal(appended(arm, moving, {builder: true}), null, 'not in Build');
  assert.equal(appended(arm, moving, {tool: 'pen'}), null, 'only while posing');
  editor.select(uid, arm);
  assert.equal(selectedBase(moving, editor.geometry).segment, editor.figure.segments[arm].segment_id);
  // Position is shown in scene pixels, y down as the app's Y, and written back in texels (x right, y up).
  assert.deepEqual(positionOf({offset: [2, 1]}, 4), {x: 8, y: -4});
  assert.deepEqual(offsetFor(8, -4, 4), [2, 1]);
  // With the engine's offsets: the arm moved as a drag moves it is one step, Pose shows where it went, and Put back undoes it.
  const offsets = partOffsets(editor);
  assert.ok(offsets, 'this engine moves parts');
  editor.select(uid, arm);
  const before = JSON.stringify(editor.serialize()), segment = editor.figure.segments[arm].segment_id;
  editor.beginDrag('Move part');
  offsets.move(uid, segment, 6, 0); offsets.move(uid, segment, 6, 8);
  editor.commitDrag();
  const moved = editor.getBoxPose().parts.find(entry => entry.segment === segment);
  assert.ok(Math.abs(moved.base.x - start.x - 12) < 1e-6 && Math.abs(moved.base.y - start.y - 8) < 1e-6, 'the base went where the pointer went');
  const number = (label, key, value, unit, extra = {}) => ({kind: 'number', key, label, unit, value, ...extra});
  const pose = boxSections(editor, {joint: true, number})[0], fields = pose.rows.flatMap(row => row.rows ?? [row]);
  const position = key => fields.find(row => row.key === key)?.value;
  assert.ok(Math.abs(position('box_offset_x') - 12) < 1e-6 && Math.abs(position('box_offset_y') - 8) < 1e-6, 'Position in scene pixels, y down');
  assert.ok(pose.rows.some(row => row.kind === 'markup' && /box-part-put-back(?![^>]*disabled)/.test(row.html)), 'Put back is there to press');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo takes the whole drag back');
  editor.redo();
  resetPart(editor, 'offset');
  assert.deepEqual(editor.getBoxPose().parts.find(entry => entry.segment === segment).offset, [0, 0], 'put back where it hangs');

  // Where the arm and the body overlap, a press takes the nearest, unless the selected part is under the pointer too.
  const all = handlesOf(arm), pick = keep => pickCanvasSegment(editor.geometry, {x: 0, y: 0}, {handles: all, uid, part: arm, parts: [arm, body], keep});
  assert.equal(pick(-1).joint, arm);
  assert.equal(pick(body).joint, body, 'the selected body stays the one a press takes, behind the arm');
  assert.equal(pick(segmentIndex(editor, 'Head')).joint, arm, 'a selected part elsewhere does not');
  assert.deepEqual(pick(-1).parts, [arm, body], 'the parts there go with the hit, for a click again');
});

test('a part\'s Angle in Pose is its swing: 0 at rest in every view, mirrored and lying down, and a typed one swings it, one step', async () => {
  const {editor, uid} = await withPlayer();
  const head = segmentIndex(editor, 'Head'), id = editor.figure.segments[head].segment_id;
  const number = (label, key, value, unit, extra = {}) => ({kind: 'number', key, label, unit, value, ...extra});
  const angleRow = () => boxSections(editor, {joint: true, number})[0].rows.flatMap(row => row.rows ?? [row]).find(row => row?.key === 'box_swing');
  const close = (a, b, what) => assert.ok(Math.abs(a - b) < 1e-9, `${what}: ${a} against ${b}`);
  for (const facing of [0, 90, 135, 270]) {
    editor.select(uid);
    editor.setBoxFacing({facing});
    editor.select(uid, head);
    assert.equal(angleRow().field, false, 'written as a swing, not as the joint\'s stored angle');
    close(angleRow().value, 0, `facing ${facing}: the head at rest`);
  }
  // Facing right the head's stored angle is its rest direction, not 0; the Angle is still 0.
  assert.ok(Math.abs(editor.object.angles[head]) > 0.1, 'the stored angle holds the rest direction');
  // Typed 30: one step, the head swung 30 degrees in the picture, read back as 30; undone, 0 again.
  const stored = editor.object.angles[head];
  undoable(editor, () => assert.equal(editor.setBoxPart({segment: id, swing: 30}), true));
  close(angleRow().value, 30, 'the Angle reads what was typed');
  close(editor.object.angles[head] - stored, Math.PI / 6, 'the head swung 30 degrees');
  editor.undo();
  close(angleRow().value, 0, 'undone');
  // Flipped and lying down, at rest it still reads 0.
  editor.select(uid);
  editor.mirrorFigure('horizontal');
  editor.rotateFigure(Math.PI / 2);
  editor.select(uid, head);
  close(angleRow().value, 0, 'flipped and lying down');
});

test('every handle of a box figure is a joint\'s full size, a hand of no length or a bone seen end-on beside it, and a stick figure\'s are sized as before', async () => {
  const {editor, uid} = await withPlayer();
  const arm = segmentIndex(editor, 'Right arm');
  const sizes = (viewScale, joint = arm) => {
    editor.select(uid, joint);
    const handles = getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: uid, selectedJoint: joint, viewScale});
    appendBaseHandle(handles, editor.geometry, {editor, tool: 'select', builder: false});
    return handles.filter(handle => handle.uid === uid).map(handle => ({name: handle.kind === 'origin' ? 'origin' : `${editor.figure.segments[handle.joint].name} ${handle.kind}`, size: 2 * handle.screenRadius}));
  };
  // The right arm's end hangs a hand (a part of no length) and once came out at the smallest size; seen from the side, a long
  // animal's bones point at the viewer. Every handle is the size the app's joints have at that zoom, the base the arm's end's.
  for (const facing of [0, 90]) {
    editor.select(uid, -1); editor.setBoxFacing({facing});
    for (const [viewScale, size] of [[0.5, 5], [1, 10], [2, 10]]) {
      const shown = sizes(viewScale);
      assert.ok(shown.length >= 7 && shown.every(handle => handle.size === size), `facing ${facing} at ${viewScale * 100}%: ${JSON.stringify(shown)}`);
      if (partOffsets(editor)) assert.ok(shown.some(handle => handle.name === 'Right arm base'), 'the arm\'s base is among them');
    }
  }
  // A stick figure's joints keep their sizes: a short segment still makes the joints at its ends smaller.
  const stick = editor.evaluatedFrame.objects.find(object => object.unique_id !== uid), g = editor.geometry.objects.get(editor.evaluatedFrame.objects.indexOf(stick));
  const handles = getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: stick.unique_id, viewScale: 1}).filter(handle => handle.uid === stick.unique_id);
  for (const handle of handles) assert.equal(handle.screenRadius, getPivotHandleRadius(g, handle.id, {viewScale: 1}), 'sized from the segments around it, as it always was');
});

test('the trunk has no base of its own, and a base that would cover another handle is drawn and found a handle-width along its bone', async () => {
  const {editor, uid} = await withPlayer({atHips: true});
  const [body, head, leg, arm] = ['Body', 'Head', 'Right leg', 'Right arm'].map(name => segmentIndex(editor, name));
  const slot = editor.evaluatedFrame.objects.findIndex(object => object.unique_id === uid), start = joint => editor.geometry.objects.get(slot).segments[joint].start;
  const handlesOf = (joint, viewScale = 1) => {
    editor.select(uid, joint);
    return appendBaseHandle(getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: uid, selectedJoint: joint, viewScale}), editor.geometry, {editor, tool: 'select', builder: false});
  };
  const baseOf = handles => handles.filter(handle => handle.kind === 'base');
  const endOf = (handles, joint) => handles.find(handle => handle.uid === uid && handle.joint === joint && handle.kind === 'segment');
  const distance = (a, b) => Math.hypot(a.x - b.x, a.y - b.y);

  // The body hangs from the root with its pivot at the model's origin: moving it is moving the figure, which its origin does.
  assert.ok(isTrunk(editor.figure.segments[body]) && !isTrunk(editor.figure.segments[leg]) && !isTrunk(editor.figure.segments[head]), 'the trunk is told from the model, not its name');
  assert.deepEqual(baseOf(handlesOf(body)), [], 'no base on the body');
  editor.select(uid, body);
  assert.equal(selectedBase(editor, editor.geometry), null);
  assert.equal(selectedPart(editor).movable, false, 'Put back in place is not offered for it');
  const number = (label, key, value, unit, extra = {}) => ({kind: 'number', key, label, unit, value, ...extra});
  const fieldsOf = () => boxSections(editor, {joint: true, number})[0].rows.flatMap(row => row.rows ?? [row]);
  assert.ok(!fieldsOf().some(row => row?.key === 'box_offset_x'), 'nor Position in its Pose');
  // A leg hangs from the root beside it and keeps its base, its Position and Put back.
  assert.equal(baseOf(handlesOf(leg)).length, 1, 'a leg keeps its base');
  assert.ok(fieldsOf().some(row => row?.key === 'box_offset_x') && selectedPart(editor).movable);

  // The head hangs where the body ends: its base would cover the body's end handle, so it sits a handle-width up its own bone.
  const handles = handlesOf(head), [base] = baseOf(handles), neck = start(head), bodyEnd = endOf(handles, body), headEnd = endOf(handles, head);
  assert.ok(distance(neck, bodyEnd.point) < 1e-6, 'the head hangs at the body\'s end');
  const along = Math.min(2 * headEnd.radius, distance(neck, headEnd.point) / 2);
  assert.ok(Math.abs(distance(base.point, neck) - along) < 1e-6 && Math.abs(distance(base.point, neck) + distance(base.point, headEnd.point) - distance(neck, headEnd.point)) < 1e-6,
    `a handle-width from the neck, toward the head's own end: ${JSON.stringify({base: base.point, neck, along})}`);
  const pick = point => pickCanvasHandle(editor.geometry, point, {handles, nearest: true});
  assert.equal(pick(base.point).kind, 'base', 'a press on the base takes the base');
  assert.equal(pick(bodyEnd.point).joint, body, 'and one on the body\'s end swings the body');
  // Zoomed, the joints are resized, not built again (canvas-handles.mjs): the base is placed afresh for its new size, once.
  const zoomed = appendBaseHandle(rescalePivotHandles(handles, {viewScale: 4, maxDiameter: 10}), editor.geometry, {editor, tool: 'select', builder: false});
  const [again] = baseOf(zoomed), zoomedEnd = endOf(zoomed, head);
  assert.equal(baseOf(zoomed).length, 1);
  assert.ok(zoomedEnd.radius < headEnd.radius && Math.abs(distance(again.point, neck) - Math.min(2 * zoomedEnd.radius, distance(neck, headEnd.point) / 2)) < 1e-6, 'closer in scene units when zoomed in');
  // A base that touches nothing is where the part hangs: the arm's shoulder.
  const shoulder = baseOf(handlesOf(arm))[0];
  assert.deepEqual([shoulder.point.x, shoulder.point.y], [start(arm).x, start(arm).y]);
});

test('a hand is a place to hold, not a handle to pose: a press on the arm\'s end takes the arm, and joining still offers the hand', async () => {
  const {editor, uid} = await withPlayer();
  const [arm, hand] = ['Right arm', 'Right hand'].map(name => segmentIndex(editor, name));
  const slot = editor.evaluatedFrame.objects.findIndex(object => object.unique_id === uid), joints = () => editor.geometry.objects.get(slot);
  const handId = editor.figure.segments[hand].segment_id, armId = editor.figure.segments[arm].segment_id;
  assert.ok(Math.hypot(joints().joints.get(handId).x - joints().joints.get(armId).x, joints().joints.get(handId).y - joints().joints.get(armId).y) < 1e-6, 'the hand is where the arm ends');
  // Read as static from its shape (nothing written): while posing, the whole figure selected or its arm, no handle is drawn at
  // the hand, and a press on the arm's end takes the arm.
  assert.ok(joints().segments[hand].static && !joints().segments[arm].static, 'the read view says the hand is static');
  assert.equal(editor.figure.segments[hand].aux_code ?? 0, 0, 'nothing is written to the definition');
  for (const joint of [-1, arm]) {
    editor.select(uid, joint);
    const handles = getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: uid, selectedJoint: joint});
    assert.ok(!handles.some(handle => handle.uid === uid && handle.joint === hand), `no handle at the hand while posing (selected joint ${joint})`);
    const end = handles.find(handle => handle.uid === uid && handle.joint === arm);
    assert.equal(end.action, 'pose');
    assert.equal(pickCanvasHandle(editor.geometry, end.point, {handles, nearest: true}).joint, arm, 'a press on the arm\'s end takes the arm');
  }
  // Joining (the Join tool) still offers the hand as a target, white as join targets are.
  const joining = getPivotHandles(editor.geometry, {frame: editor.evaluatedFrame, selectedUid: null, attaching: true});
  const target = joining.find(handle => handle.uid === uid && handle.joint === hand);
  assert.ok(target && target.color === PIVOT_HANDLE_COLORS.joined, 'the hand is a join target');
  // Posing the hand does nothing; swinging the arm carries it.
  editor.select(uid, hand);
  const before = JSON.stringify(editor.serialize());
  assert.equal(editor.poseJoint(joints().joints.get(handId).x + 20, joints().joints.get(handId).y), false);
  assert.equal(JSON.stringify(editor.serialize()), before, 'a hand is not posed');
});

test('a skin is told from a picture by its header, the Add menu lists no carrier or cel, Turn is in the touch dock and Q and E are Animate\'s', async () => {
  const file = (bytes, name = 'skin.png') => new File([bytes], name, {type: name.endsWith('.png') ? 'image/png' : 'text/plain'});
  assert.equal(await looksLikeSkin(file(skin())), true);
  assert.equal(await looksLikeSkin(file(rgbaPNG(64, 32, () => [1, 2, 3, 255]))), true, 'the old 64 × 32 layout');
  assert.equal(await looksLikeSkin(file(rgbaPNG(128, 128, () => [1, 2, 3, 255]))), true, 'a finer skin');
  assert.equal(await looksLikeSkin(file(rgbaPNG(64, 48, () => [1, 2, 3, 255]))), false);
  assert.equal(await looksLikeSkin(file(rgbaPNG(100, 100, () => [1, 2, 3, 255]))), false);
  assert.equal(await looksLikeSkin(file(skin(), 'notes.txt')), false);

  const rows = [{figure_type_id: 1, name: 'Bubble', segments: [{}]}, {figure_type_id: 2, name: 'Cel', _styk: {drawing: {celId: 'c1'}}}, {figure_type_id: 3, name: 'World', _styk: {blocks: {version: 1, world: 'w'}}}];
  assert.deepEqual(listedFigureRows(rows).map(row => row.name), ['Bubble'], 'a drawing\'s cels and a block layer\'s carriers are no figures to add or find');

  assert.deepEqual(modifiersFor('animate', 'select', {box: true}).at(-1), 'turn');
  assert.ok(!modifiersFor('draw', 'drawing-brush', {box: true}).includes('turn'));
  assert.ok(!modifiersFor('animate', 'select').includes('turn'));

  assert.equal(HOTKEY_BY_ID.get('box-turn-right').scope, 'animate');
  const keys = new HotkeyManager({mac: false});
  const press = code => ({code, key: code.at(-1).toLowerCase(), shiftKey: false, ctrlKey: false, metaKey: false, altKey: false});
  assert.equal(keys.resolve(press('KeyE'), ['drawing', 'animate'])?.id, 'drawing-eraser', 'Draw keeps E for its eraser');
  assert.equal(keys.resolve(press('KeyE'), ['canvas', 'animate'])?.id, 'box-turn-right');
  assert.equal(keys.resolve(press('KeyQ'), ['builder'])?.id ?? null, null, 'Build has no Q of its own and gets no turn');
});

// ---- A stand-in of what box-turn.mjs reaches of the app, with the stage's overlay as an event target.

function fakeApp(editor) {
  const overlay = new EventTarget();
  overlay.setPointerCapture = () => {}; overlay.releasePointerCapture = () => {}; overlay.hasPointerCapture = () => false;
  const app = {
    editor, overlay, viewport: {focus() {}}, held: false, hit: null,
    worldPoint: event => ({x: event.clientX, y: event.clientY}),
    // The stage's handle under the pointer, and the artwork pick there (`{uid, part, parts}`).
    pick: () => app.handle, pickArtwork: () => app.art, handle: null, art: null,
    depthHeld: () => app.held, workspace: () => 'animate', hasBoxFigures: () => true,
    pause() {}, finishEdit() {}, requestRender() {}, queueUI() {}, syncModeMessage() {}, guarded: fn => fn,
  };
  return app;
}
/** A pointer event of the primary button at `x, y` (client pixels) and `time` (ms), dispatched on `target`. */
function pointer(target, type, x, y, time) {
  const event = new Event(type, {cancelable: true});
  Object.defineProperties(event, {button: {value: 0}, isPrimary: {value: true}, pointerId: {value: 1}, clientX: {value: x}, clientY: {value: y}, timeStamp: {value: time}});
  target.dispatchEvent(event);
  return event;
}
