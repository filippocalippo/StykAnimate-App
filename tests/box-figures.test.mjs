// Box figures on an editor the engine owns (docs/engine/boxes.md "Commands", docs/BLOCKS.md "Box figures"): a figure made from a box
// model and its picture, turned, tilted, stepped, a part moved from where it hangs and put back, flipped, given a new skin or shape,
// each one history entry that undoes and redoes in verify mode (the session's document and the read view are compared after every
// call), read back as the interface reads the frame on show; what would break one is refused with its message; and it is saved and
// opened again as a project, a figure file, a library item and a clipboard another document pastes; IK on a leg pins its foot where it
// is drawn and the leg follows its pin. The picture crosses as its bytes.
// Shapes and pictures are made by the test: nothing of any game.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {crc32, deflateSync} from 'node:zlib';
import {figureRow, holdingAll, tableOf} from '../src/lazy-table.mjs';
import {snapshotDocument} from '../src/engine/engine-owner.mjs';
import {makeProjectFile} from '../src/engine/engine-document-export.mjs';
import {openBytes} from '../src/engine/engine-open.mjs';
import {SESSION_READS} from '../src/engine/engine-commands.mjs';
import {clipboardSnapshot, restoreClipboard} from '../src/shared-clipboard.mjs';
import {librarySnapshot} from '../src/library-files.mjs';
import {BuilderSession} from '../src/builder-session.mjs';
import {ikSection} from '../src/ik-view.mjs';
import {figureDocument, pivotDocument} from './support/engine-export.mjs';
import {ownedEditorSync} from './support/owned-editor.mjs';
import './support/engine-node.mjs';

const options = {demo: false, layerTimeline: true, propertyChannels: true};
const fixture = JSON.parse(readFileSync(new URL('../engine/tests/edit/sheet-movieclip.document.json', import.meta.url), 'utf8'));

/** A character whose parts all rest upright (every bone along the up axis): no turn of it changes a rest direction. */
const part = (id, name, parent, pivot, end, cube, extra = {}) => ({id, name, parent, pivot, end, cubes: cube ? [cube] : [], ...extra});
const MODEL = {version: 1, name: 'Upright', texture: {w: 64, h: 64}, steps: 8, parts: [
  part('body', 'Body', null, [0, 12, 0], [0, 24, 0], {origin: [-4, 12, -2], size: [8, 12, 4], uv: [16, 16]}),
  part('head', 'Head', 'body', [0, 24, 0], [0, 32, 0], {origin: [-4, 24, -4], size: [8, 8, 8], uv: [0, 0]}),
  part('rightArm', 'Right arm', 'body', [-6, 22, 0], [-6, 12, 0], {origin: [-8, 12, -2], size: [4, 12, 4], uv: [40, 16]}),
  part('leftArm', 'Left arm', 'body', [6, 22, 0], [6, 12, 0], {origin: [4, 12, -2], size: [4, 12, 4], uv: [40, 16], mirror: true}),
  part('rightHand', 'Right hand', 'rightArm', [-6, 12, 0], [-6, 12, 0], null, {node: true}),
  part('rightLeg', 'Right leg', null, [-2, 12, 0], [-2, 0, 0], {origin: [-4, 0, -2], size: [4, 12, 4], uv: [0, 16]}),
  part('leftLeg', 'Left leg', null, [2, 12, 0], [2, 0, 0], {origin: [0, 0, -2], size: [4, 12, 4], uv: [0, 16], mirror: true}),
]};
/** The same character with slim arms, three texels wide: a new shape with the same parts. */
const SLIM = structuredClone(MODEL);
SLIM.parts[2].cubes[0] = {origin: [-7, 12, -2], size: [3, 12, 4], uv: [40, 32]};
SLIM.parts[3].cubes[0] = {origin: [4, 12, -2], size: [3, 12, 4], uv: [32, 48]};

/** An RGBA PNG of `width` × `height` pixels, `pixel(x, y)` each. */
function png(width, height, pixel) {
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y++) for (let x = 0; x < width; x++) raw.set(pixel(x, y), y * (width * 4 + 1) + 1 + x * 4);
  const chunk = (kind, data) => {
    const body = Buffer.concat([Buffer.from(kind, 'latin1'), data]);
    const out = Buffer.alloc(body.length + 8);
    out.writeUInt32BE(data.length, 0); body.copy(out, 4); out.writeUInt32BE(crc32(body), body.length + 4);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4); header.set([8, 6, 0, 0, 0], 8);
  return new Uint8Array(Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', header), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]));
}
/** A skin made for the test: each 8 × 8 block its own colour. */
const skin = (width = 64, height = 64, blue = 128) => png(width, height, (x, y) => [x * 4 % 256, y * 4 % 256, blue, 255]);
const pictureBytes = url => Buffer.from(String(url).slice('data:image/png;base64,'.length), 'base64');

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

const refusedWith = key => error => error.messageKey === key;
const shown = (editor, uid) => editor.evaluatedFrame.objects.find(object => object.unique_id === uid);
const definition = (editor, typeId) => editor.report.figure_types.find(figure => figure.figure_type_id === typeId);
const editorOn = document => ownedEditorSync(options, document, {recorded: false});
const insert = (editor, extra = {}) => editor.insertBoxFigure({model: MODEL, picture: skin(), at: {x: 300, y: 260}, ...extra});

test('a box figure is made from its model and picture, turned, tilted, stepped and flipped, each one entry the interface reads', () => {
  const {editor, owner} = editorOn(fixture);
  const object = undoable(editor, () => insert(editor, {name: 'Hero', facing: 45, source: {pack: 'test', key: 'hero'}}));
  const uid = object.unique_id;
  assert.equal(editor.selectedUid, uid, 'the new figure is selected');
  assert.deepEqual(shown(editor, uid)._stykBox, {facing: 45});
  assert.deepEqual([shown(editor, uid).root_x, shown(editor, uid).root_y], [300, 260]);
  const figure = definition(editor, object.figure_type_id);
  assert.deepEqual(figure._styk.box, {version: 1, unit: 4, steps: 8, texture: {w: 64, h: 64}, source: {pack: 'test', key: 'hero'}});
  assert.equal(figure.name, 'Hero');
  assert.deepEqual(pictureBytes(figure.image_assets[0].data_url), Buffer.from(skin()), 'the picture is the bytes handed over');
  // The row tells a box figure apart without the definition, and the rows the session sends are the rows of the records.
  assert.equal(figureRow(figure).kind, 'Box');
  const table = tableOf(editor.report.figure_types);
  if (table) assert.deepEqual(holdingAll(() => editor.report.figure_types.map(figureRow)), table.rows());

  undoable(editor, () => assert.equal(editor.setBoxFacing({facing: 100}), true));
  assert.equal(shown(editor, uid)._stykBox.facing, 100, 'stored as given');
  undoable(editor, () => editor.setBoxPart({segment: 2, turn: 45, tilt: 22.5}));
  assert.deepEqual(shown(editor, uid)._stykBox.parts, {2: {turn: 45, tilt: 22.5}});
  const pose = editor.getBoxPose();
  assert.equal(pose.object, uid);
  assert.deepEqual(pose.view, {turn: 2, tilt: 0, steps: 8, turnDegrees: 90, tiltDegrees: 0}, '100 degrees shows the side');
  const head = pose.parts.find(entry => entry.segment === 2);
  assert.deepEqual([head.name, head.node, head.turn, head.tilt, head.view.turn, head.view.turnDegrees], ['Head', false, 45, 22.5, 1, 45], 'its own turn');
  assert.equal(head.view.tilt, 1, '22.5 degrees is half a step, which rounds to a whole one');
  assert.deepEqual(head.seen, {turnDegrees: 135, upright: false}, 'seen a step round from the side, as its body carries it, and tilted');
  assert.equal(pose.parts.find(entry => entry.segment === 5).node, true, 'the hand is a place to join to');

  // A dragged turn of several steps is one undo.
  const before = JSON.stringify(editor.serialize());
  assert.equal(editor.beginDrag('Turn'), true);
  for (let step = 0; step < 3; step++) editor.stepBoxTurn({turn: 1});
  editor.commitDrag();
  assert.equal(shown(editor, uid)._stykBox.facing, -135, 'whole steps from the view on show, within half a turn');
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before);

  undoable(editor, () => editor.setBoxSteps({steps: 16}));
  assert.equal(editor.getBoxPose().steps, 16);
  assert.throws(() => editor.setBoxSteps({steps: 12}), refusedWith('errors.boxFigures.chooseEightOrSixteenViews'));
  assert.throws(() => editor.setBoxPart({segment: 40, turn: 45}), refusedWith('errors.boxFigures.chooseAPartOfTheBoxFigure'));

  // Flipped, it faces the other way with its skin the right way round; upside down, it is that turned a half turn more.
  undoable(editor, () => editor.mirrorFigure('horizontal'));
  assert.equal(shown(editor, uid)._stykBox.facing, -100);
  assert.ok(!shown(editor, uid).image_text_flags, 'the skin is not mirrored');
  undoable(editor, () => editor.mirrorFigure('vertical'));
  assert.deepEqual([shown(editor, uid)._stykBox.facing, shown(editor, uid)._stykBox.roll], [100, 180]);
  assert.ok(!shown(editor, uid).image_text_flags, 'the skin is not mirrored');
  assert.deepEqual(owner.refused, {}, 'the session refused nothing it should run');
});

test('a whole box figure rotates, scales, flips and stands up again as one piece: its roll turns with its angles', () => {
  const {editor, owner} = editorOn(fixture);
  const {unique_id: uid, figure_type_id: typeId} = insert(editor, {facing: 90});
  const object = () => shown(editor, uid);
  const standing = object().angles.slice();
  // Rotate figure (what the inspector's Angle calls) a quarter turn back: it lies on its back, every stored angle turned with it, so
  // every part keeps its swing (all at rest here) and the parts that hang from the root stay together.
  undoable(editor, () => editor.rotateFigure(-Math.PI / 2));
  assert.equal(object()._stykBox.roll, -90, 'counter-clockwise as the viewer sees it is a negative roll');
  assert.equal(editor.getBoxPose().roll, -90);
  object().angles.forEach((angle, at) => assert.ok(Math.abs(angle - (standing[at] - Math.PI / 2)) < 1e-12, `part ${at}`));
  // The inspector's Angle (the first segment's angle less its definition's) shows the roll while the body rests.
  const first = definition(editor, typeId).segments[0].angle_rad;
  assert.ok(Math.abs((object().angles[0] - first) * 180 / Math.PI + 90) < 1e-9);
  // Scaled about its origin, its pose kept.
  undoable(editor, () => editor.scaleSelection(2));
  assert.deepEqual([object().scale, object().root_x, object().root_y, object()._stykBox.roll], [2, 300, 260, -90]);
  // Flipped sideways it faces the other way lying the same way (the roll mirrored with the facing); upside down, a half turn more.
  undoable(editor, () => editor.mirrorFigure('horizontal'));
  assert.deepEqual([object()._stykBox.facing, object()._stykBox.roll], [-90, 90]);
  undoable(editor, () => editor.mirrorFigure('vertical'));
  assert.deepEqual([object()._stykBox.facing, object()._stykBox.roll], [90, 90]);
  // Reset pose stands it up again, every part at rest in the view it has.
  undoable(editor, () => editor.resetPose());
  assert.equal(object()._stykBox.roll, undefined, 'no roll is stored');
  assert.equal(object()._stykBox.facing, 90);
  object().angles.forEach((angle, at) => assert.ok(Math.abs(angle - standing[at]) < 1e-12, `part ${at} at rest`));
  assert.deepEqual(owner.refused, {}, 'the session refused nothing it should run');
});

test('a part is moved as a whole by its base, follows the pointer rolled and scaled, flips and is put back, each one entry the interface reads', () => {
  const {editor, owner} = editorOn(fixture);
  const {unique_id: uid} = insert(editor, {facing: 45});
  const part = (pose, segment) => pose.parts.find(entry => entry.segment === segment);
  const near = (a, b, what) => assert.ok(Math.abs(a.x - b.x) < 1e-3 && Math.abs(a.y - b.y) < 1e-3, `${what}: ${JSON.stringify(a)} against ${JSON.stringify(b)}`);
  // A head lifted three texels: stored as given, read back, drawn twelve scene units higher (four a texel), its handle with it.
  const standing = editor.getBoxPose();
  undoable(editor, () => assert.equal(editor.setBoxPart({segment: 2, offset: [0, 3]}), true));
  assert.deepEqual(shown(editor, uid)._stykBox.parts, {2: {offset: [0, 3]}});
  const lifted = editor.getBoxPose();
  assert.deepEqual([part(lifted, 2).offset, part(lifted, 1).offset], [[0, 3], [0, 0]]);
  for (const key of ['base', 'end']) near(part(lifted, 2)[key], {x: part(standing, 2)[key].x, y: part(standing, 2)[key].y - 12}, `the head's ${key}`);
  near(part(lifted, 1).base, part(standing, 1).base, 'the body stays');

  // Rotated and scaled, an arm dragged by its base follows the pointer exactly, its hand with it; the drag is one undo.
  editor.rotateFigure(0.6);
  editor.scaleSelection(1.5);
  const was = editor.getBoxPose();
  const before = JSON.stringify(editor.serialize());
  assert.equal(editor.beginDrag('Move part'), true);
  for (const [dx, dy] of [[6, -4], [3.5, 9]]) assert.equal(editor.moveBoxPart({segment: 3, dx, dy}), true);
  editor.commitDrag();
  const now = editor.getBoxPose();
  for (const [segment, moves] of [[3, true], [5, true], [1, false], [2, false], [4, false]]) {
    for (const key of ['base', 'end']) {
      const from = part(was, segment)[key];
      near(part(now, segment)[key], moves ? {x: from.x + 9.5, y: from.y + 5} : from, `part ${segment}'s ${key}`);
    }
  }
  const after = JSON.stringify(editor.serialize());
  editor.undo();
  assert.equal(JSON.stringify(editor.serialize()), before, 'one undo takes the whole drag back');
  editor.redo();
  assert.equal(JSON.stringify(editor.serialize()), after);
  // Esc during a drag (cancelDrag): the part is back where the press found it, in the document and in what the interface reads, and
  // no history entry was made.
  const undoLabel = editor.undoLabel;
  editor.beginDrag('Move part');
  editor.moveBoxPart({segment: 3, dx: 20, dy: -7});
  assert.notEqual(JSON.stringify(part(editor.getBoxPose(), 3).base), JSON.stringify(part(now, 3).base), 'the step reached what the interface reads');
  editor.cancelDrag();
  assert.equal(JSON.stringify(editor.serialize()), after, 'a cancelled drag leaves the document as it was');
  near(part(editor.getBoxPose(), 3).base, part(now, 3).base, 'and the arm where it was');
  assert.equal(editor.undoLabel, undoLabel, 'with no entry of its own');

  // Flipped, the arm pulled out on one side is pulled out on the other.
  const offset = shown(editor, uid)._stykBox.parts[3].offset;
  undoable(editor, () => editor.mirrorFigure('horizontal'));
  assert.deepEqual(shown(editor, uid)._stykBox.parts[4].offset, [-offset[0], offset[1]]);
  assert.equal(shown(editor, uid)._stykBox.parts[3], undefined);
  editor.mirrorFigure('horizontal');

  // Put back: the arm's offset, then every part of the figure at rest where it hangs, its facing and roll kept.
  undoable(editor, () => assert.equal(editor.resetBoxPart({segment: 3, what: 'offset'}), true));
  assert.deepEqual(Object.keys(shown(editor, uid)._stykBox.parts), ['2']);
  undoable(editor, () => assert.equal(editor.resetBoxPart({}), true));
  assert.equal(shown(editor, uid)._stykBox.parts, undefined);
  assert.equal(shown(editor, uid)._stykBox.facing, 45);
  assert.ok(Math.abs(shown(editor, uid)._stykBox.roll - 0.6 * 180 / Math.PI) < 1e-9, 'the roll is the figure\'s');
  assert.throws(() => editor.resetBoxPart({what: 'everything'}), refusedWith('errors.boxFigures.chooseWhatToPutBack'));
  assert.throws(() => editor.moveBoxPart({segment: 40, dx: 1}), refusedWith('errors.boxFigures.chooseAPartOfTheBoxFigure'));
  assert.throws(() => editor.setBoxPart({segment: 3, offset: [0, 1e6]}), refusedWith('errors.boxFigures.movePartsByANumberOfTexels'));
  assert.deepEqual(owner.refused, {}, 'the session refused nothing it should run');
});

test('a new skin and a new shape reach every instance in one entry, keeping poses by part', () => {
  const {editor} = editorOn(fixture);
  const {unique_id: uid, figure_type_id: typeId} = insert(editor, {facing: 90});
  editor.setBoxPart({segment: 3, turn: 45});
  editor.duplicateSelection();
  const copies = editor.evaluatedFrame.objects.filter(object => object.figure_type_id === typeId);
  assert.equal(copies.length, 2, 'two instances of one definition');
  undoable(editor, () => assert.equal(editor.replaceBoxPicture({figure: typeId, picture: skin(128, 128, 9), source: {pack: 'other'}}), true));
  assert.deepEqual(pictureBytes(definition(editor, typeId).image_assets[0].data_url), Buffer.from(skin(128, 128, 9)), 'a picture drawn twice as fine');
  assert.deepEqual(definition(editor, typeId)._styk.box.source, {pack: 'other'});
  assert.throws(() => editor.replaceBoxPicture({figure: typeId, picture: skin(32, 32)}), refusedWith('errors.boxFigures.thePictureIsNotAPngOfTheShapesSize'));
  undoable(editor, () => editor.replaceBoxModel({figure: typeId, model: SLIM, picture: skin()}));
  const arm = definition(editor, typeId).segments.find(segment => segment.segment_id === 3);
  assert.deepEqual(arm._stykBox.cubes[0].size, [3, 12, 4], 'slim arms');
  assert.deepEqual(shown(editor, uid)._stykBox.parts, {3: {turn: 45}}, 'the arm keeps its turn');
});

test('what would break a box figure is refused with its message and changes nothing', () => {
  const {editor} = editorOn(fixture);
  const {unique_id: uid} = insert(editor);
  const unchanged = run => {
    const before = JSON.stringify(editor.serialize());
    assert.throws(run, refusedWith('errors.boxFigures.aBoxFiguresJointsComeFromItsShape'));
    assert.equal(JSON.stringify(editor.serialize()), before);
  };
  editor.select(uid, 2);
  unchanged(() => editor.setOrigin(3));
  unchanged(() => editor.addSegment({}));
  unchanged(() => editor.deleteSegment());
  unchanged(() => editor.disconnectSegment());
  editor.selectBranch(uid, 2);
  assert.throws(() => editor.copySelection(), refusedWith('errors.boxFigures.copyTheWholeBoxFigure'));
  editor.select(uid, -1);
  assert.throws(() => pivotDocument(editor), refusedWith('errors.documentExportWorker.pivotCannotKeepBoxFigures'));
  assert.ok(SESSION_READS.includes('getBoxPose'));
  // A drawing layer holds no figure.
  const layer = editor.createDrawingLayer('Ink');
  editor.selectSheetLayer(layer.id);
  assert.throws(() => insert(editor), refusedWith('errors.editorLayerSheet.drawingLayersAcceptOneDrawingCelAtA'));
});

test('a box figure is saved and opened again as a project, a figure file, a library item and a clipboard another document pastes', async () => {
  const {editor} = editorOn(fixture);
  const {unique_id: uid, figure_type_id: typeId} = insert(editor, {facing: -45});
  editor.setBoxPart({segment: 2, tilt: 45});
  const pose = structuredClone(shown(editor, uid)._stykBox), header = structuredClone(definition(editor, typeId)._styk.box);
  const picture = pictureBytes(definition(editor, typeId).image_assets[0].data_url);

  // The project file.
  const file = makeProjectFile({join: null, cancelled: () => false, request: {snapshots: [snapshotDocument(editor.report)], scopes: [], name: 'Saved'}});
  const opening = await openBytes(new Uint8Array(file.bytes), 'saved.styk', {layerTimeline: true});
  try {
    assert.equal(opening.repairs, 0);
    const reopened = editorOn((await opening.read()).report).editor;
    assert.deepEqual(definition(reopened, typeId)._styk.box, header);
    assert.deepEqual(shown(reopened, uid)._stykBox, pose);
    assert.deepEqual(pictureBytes(definition(reopened, typeId).image_assets[0].data_url), picture);
  } finally { opening.dispose(); }

  // The figure file and the library: the figure with its pose as a document of its own, put into another document.
  for (const saved of [figureDocument(editor, {figureUid: uid}), librarySnapshot(editor)]) {
    const other = editorOn(fixture).editor;
    const imported = other.importFigure(saved);
    assert.deepEqual(imported._stykBox, pose);
    assert.deepEqual(definition(other, imported.figure_type_id)._styk.box, header);
    assert.equal(other.getBoxPose().facing, -45);
  }

  // The clipboard: copied in this document, pasted in another.
  editor.select(uid, -1);
  assert.equal(editor.copySelection(), 1);
  const other = editorOn(fixture).editor;
  await restoreClipboard(other, JSON.parse(JSON.stringify(clipboardSnapshot(editor, 'figures'))));
  other.pasteSelection();
  const pasted = shown(other, other.selectedUid);
  assert.deepEqual(pasted._stykBox, pose);
  assert.deepEqual(definition(other, pasted.figure_type_id)._styk.box, header);
});

test('Build opens a box figure without changing it, refuses its joints, and leaves it as it was or as a copy', () => {
  const {editor} = editorOn(fixture);
  const {unique_id: uid, figure_type_id: typeId} = insert(editor, {facing: 45});
  editor.select(uid, -1);
  const before = JSON.stringify(editor.serialize());
  const session = new BuilderSession(editor).begin();
  assert.equal(session.mode, 'edit');
  assert.equal(session.typeId, typeId);
  assert.equal(JSON.stringify(editor.serialize()), before, 'opening Build changes nothing');
  editor.select(uid, 2);
  assert.throws(() => editor.addSegment({}), refusedWith('errors.boxFigures.aBoxFiguresJointsComeFromItsShape'));
  assert.equal(session.changed, false);
  session.resolve('discard');
  assert.equal(JSON.stringify(editor.serialize()), before, 'leaving it changes nothing');
  const copy = new BuilderSession(editor).begin().resolve('import-new');
  assert.notEqual(copy.unique_id, uid);
  assert.deepEqual(copy._stykBox, {facing: 45}, 'a copy keeps its pose');
  assert.deepEqual(definition(editor, copy.figure_type_id)._styk.box, definition(editor, typeId)._styk.box);
});

test('IK on a leg pins its foot where it is drawn and the foot stays on its pin as the figure moves, turns and crouches, each step one entry the interface reads', () => {
  const {editor, owner} = editorOn(fixture);
  const {unique_id: uid} = insert(editor, {facing: 45});
  const part = (pose, segment) => pose.parts.find(entry => entry.segment === segment);
  const near = (a, b, what) => assert.ok(Math.hypot(a.x - b.x, a.y - b.y) < 1e-3, `${what}: ${JSON.stringify(a)} against ${JSON.stringify(b)}`);
  // The leg points straight from its base at its pin: its handle on the pin while it reaches, short of it past that.
  const pointsAt = (pose, segment, pin, what) => {
    const {base, end} = part(pose, segment), reach = Math.hypot(pin.x - base.x, pin.y - base.y), length = Math.hypot(end.x - base.x, end.y - base.y);
    near(end, {x: base.x + (pin.x - base.x) / reach * length, y: base.y + (pin.y - base.y) / reach * length}, what);
  };
  const leg = 6, slot = () => editor.evaluatedFrame.objects.findIndex(object => object.unique_id === uid);
  editor.select(uid, leg - 1);
  // A leg drives itself alone; the inspector leaves out what a rigid part cannot have and offers its Reach in Stretch's place.
  const settings = editor.getIKSettings();
  assert.deepEqual([settings.chainLength, settings.maxLength, settings.canStretch, settings.canBend, settings.reach, settings.maxReach], [1, 1, false, false, 0.25, 1]);
  const section = JSON.stringify(ikSection({...settings, enabled: true, target: {rotation: 0}}));
  assert.ok(section.includes('node-ik-pinned') && !section.includes('node-ik-stretch') && !section.includes('node-ik-bend'), 'no stretch and no bend for a leg');
  assert.ok(section.includes('"id":"node-ik-reach"') && section.includes('"value":25') && section.includes('"max":100'), 'Reach as a percentage of the leg');
  const stick = JSON.stringify(ikSection({enabled: true, pinned: true, allowStretch: false, bendDirection: 0, chainLength: 2, maxLength: 2, target: {rotation: 0}}));
  assert.ok(stick.includes('node-ik-stretch') && !stick.includes('node-ik-reach'), 'a stick figure keeps both and has no Reach');

  // Switched on: pinned where the foot is drawn, nothing moves; the stage's joint is on the pin.
  const standing = editor.getBoxPose();
  undoable(editor, () => assert.equal(editor.setNodeIK({enabled: true}), true));
  const pin = shown(editor, uid)._stykIK[leg].target;
  near(pin, part(standing, leg).end, 'the pin is where the foot was drawn');
  const pinned = editor.getBoxPose();
  for (const {segment} of standing.parts) for (const key of ['base', 'end']) near(part(pinned, segment)[key], part(standing, segment)[key], `part ${segment}'s ${key}`);
  near(editor.geometry.objects.get(slot()).joints.get(leg), pin, 'the stage draws the joint on its pin');
  assert.throws(() => editor.setNodeIK({allowStretch: true}), refusedWith('errors.boxFigures.aPartCannotStretch'));
  assert.throws(() => editor.setNodeIK({bendDirection: -1}), refusedWith('errors.boxFigures.aSinglePartHasNoBend'));

  // Moved by its origin, rolled and turned to another view: the foot keeps to its pin, which stays where it is.
  editor.select(uid, -1);
  for (const [what, run] of [['moved', () => editor.moveSelection(24, -3, {})], ['rolled', () => editor.rotateFigure(0.3)], ['turned', () => editor.setBoxFacing({facing: 90})]]) {
    undoable(editor, () => assert.equal(run(), true));
    const now = editor.getBoxPose();
    pointsAt(now, leg, pin, `${what}: the leg points at its pin`);
    assert.deepEqual(shown(editor, uid)._stykIK[leg].target, pin, `${what}: the pin stays`);
    near(editor.geometry.objects.get(slot()).joints.get(leg), part(now, leg).end, `${what}: the stage draws the joint where the read says`);
  }

  // Crouched (the hips moved down by half a leg): the leg slides up into the body, its foot exactly on its pin and the stage's
  // joint there; the stored offset stays the person's (the slide is the solver's).
  undoable(editor, () => assert.equal(editor.moveSelection(0, 24, {}), true));
  const crouched = editor.getBoxPose();
  near(part(crouched, leg).end, pin, 'crouched: the foot is on its pin');
  near(editor.geometry.objects.get(slot()).joints.get(leg), pin, 'crouched: the stage draws the joint on its pin');
  assert.deepEqual(part(crouched, leg).offset, [0, 0], 'crouched: the stored offset is untouched');
  // Its Reach is set in one entry; one that is not a share from 0 to 100% is refused.
  editor.select(uid, leg - 1);
  undoable(editor, () => assert.equal(editor.setNodeIK({reach: 0.5}), true));
  assert.equal(editor.getIKSettings().reach, 0.5);
  assert.throws(() => editor.setNodeIK({reach: 2}), refusedWith('errors.boxFigures.reachIsAShareOfThePart'));

  // Switched off, the leg stays as drawn: its slide is now its offset.
  editor.select(uid, leg - 1);
  const shownNow = editor.getBoxPose();
  undoable(editor, () => assert.equal(editor.setNodeIK({enabled: false}), true));
  for (const key of ['base', 'end']) near(part(editor.getBoxPose(), leg)[key], part(shownNow, leg)[key], `IK off: the leg's ${key}`);
  assert.notDeepEqual(part(editor.getBoxPose(), leg).offset, [0, 0], "IK off: the slide is kept as the leg's offset");
  assert.equal(shown(editor, uid)._stykIK, undefined);
  assert.deepEqual(owner.refused, {}, 'the session refused nothing it should run');
});
