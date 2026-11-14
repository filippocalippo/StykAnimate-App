// Joining an item to a box figure's hand with the app's own Join, on an editor the engine owns (docs/engine/boxes.md, Joins and
// Items): the item sits at the hand, turns with it when the holder's view changes, and undo and redo take the join away and back.
// Every figure is made here: the app's own player shape and an item cut from a picture the test draws.
import test from 'node:test';
import assert from 'node:assert/strict';
import {createFrame} from '../src/demo.mjs';
import {playerShape} from '../src/game-art/player-shapes.mjs';
import {itemShape} from '../src/game-art/item-shapes.mjs';
import {ownedScope} from './support/owned-scope.mjs';

const open = ownedScope();
/** A 1 × 1 clear PNG: the geometry never decodes a texture. */
const BLANK_PNG = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=';
const HOLDER = 1, SWORD = 2;

/** A figure's definition made from a box model as the engine's `figure_from_model` makes it: part `i` is segment `i + 1`, a part
 * with cubes an image segment drawing the texture, a node an invisible line, each segment's `_stykBox` the part without its id,
 * name and parent. */
function boxFigure(id, model, unit) {
  const index = new Map(model.parts.map((part, at) => [part.id, at + 1]));
  const segments = model.parts.map((part, at) => {
    const image = part.cubes.length > 0;
    const {id: _id, name, parent, ...stored} = part;
    return {
      segment_id: at + 1, parent_id: parent ? index.get(parent) : 0, length: 10, angle_rad: image ? -Math.PI / 2 : Math.PI / 2,
      thickness: 0, bend_rad: 0, primitive_code: image ? 2 : 0, segment_type: image ? 'image' : 'line', segment_kind: image ? 'image' : 'line',
      ...(image ? {extra_u16: 0, extra_u8_a: 0, extra_u8_b: 0} : {}), aux_code: 0, flags: image ? 2 : 0, color_rgb: [0, 0, 0],
      transparency: 0, visible: image, z_order: at + 1, name, _stykBox: stored,
    };
  });
  return {
    figure_type_id: id, name: model.name, segment_count: segments.length, segments, polyfills: [], text_assets: [],
    image_assets: [{kind: 'image', asset_index: 0, table_index: 0, data_url: BLANK_PNG, width: model.texture.w, height: model.texture.h}],
    _styk: {box: {version: 1, unit, steps: model.steps, texture: model.texture, ...(model.inherit ? {inherit: true} : {})}},
  };
}

function swordPicture() {
  const picture = {width: 16, height: 16, data: new Uint8ClampedArray(16 * 16 * 4)};
  for (let i = 0; i < 14; i++) picture.data.set([200, 200, 220, 255], ((14 - i) * 16 + 1 + i) * 4);
  return picture;
}

/** Two keys of a holder (the classic player shape, facing 0 then 90) and a sword beside it with no facing of its own, not joined. */
function report() {
  const player = playerShape('classic'), sword = itemShape(swordPicture(), {name: 'Test sword', kind: 'tool'}).model;
  const holder = boxFigure(HOLDER, player, 4), item = boxFigure(SWORD, sword, 3);
  const object = (figure, uid, x, pose) => ({object_slot: 0, unique_id: uid, figure_type_id: figure.figure_type_id, root_x: x, root_y: 300,
    scale: 1, color_override_raw: 0, field28: 0, angles: figure.segments.map(s => s.angle_rad), len_flag: 0, lengths: [], bend_flag: 0,
    bends: [], join: null, _stykBox: pose});
  const keys = [0, 90].map(facing => createFrame([object(holder, 1, 200, {facing, steps: 16}), object(item, 2, 400, {facing: 0})], 10));
  return {version: 5, canvas_width: 800, canvas_height: 600, fps: 24, auto_easing: false, backgrounds: [], figure_types: [holder, item], keyframes: keys};
}

const close = (a, b) => Math.abs(a.x - b.x) < 1e-6 && Math.abs(a.y - b.y) < 1e-6;
const rightHand = playerShape('classic').parts.findIndex(part => part.id === 'rightHand') + 1;

test('Join puts an item in a box figure\'s hand, where it turns with the hand, and undo and redo take it away and back', () => {
  const editor = open({demo: false}, report());
  editor.select(2, 0);
  const apart = [0, 10].map(tick => { editor.seek(tick); return {...editor.geometry.objects.get(1).root}; });
  editor.joinFiguresInFrames(1, rightHand, [0, 1], {uids: [2]});
  assert.ok(editor.report.keyframes.every(frame => frame.objects[1].join?.target_unique_id === 1 && frame.objects[1].join.target_handle_id === rightHand));
  const tips = [];
  for (const tick of [0, 10]) {
    editor.seek(tick);
    const holder = editor.geometry.objects.get(0), sword = editor.geometry.objects.get(1);
    // At the hand in both views: the hand moves when the holder turns (its right side toward the viewer), and the sword with it.
    assert.ok(close(sword.root, holder.joints.get(rightHand)), `tick ${tick}: ${JSON.stringify(sword.root)} at ${JSON.stringify(holder.joints.get(rightHand))}`);
    const tip = sword.joints.get(2);
    tips.push({x: tip.x - sword.root.x, y: tip.y - sword.root.y});
  }
  // The sword's own pose is the same at both keys: its tip moves about the grip only because the hand it inherits turned.
  assert.ok(Math.hypot(tips[0].x - tips[1].x, tips[0].y - tips[1].y) > 1, JSON.stringify(tips));
  // With no facing of its own it lies as a held tool does (the hand's rest): in the plane the arm swings in. The tip is drawn
  // along the stored angle at the length the blade shows: seen from the front only its height (edge-on), seen from the holder's
  // side the whole blade, from the grip to the tip at the picture's own angle.
  const [dx, dy] = itemShape(swordPicture(), {kind: 'tool'}).model.parts[1].pivot, unit = 3;
  const length = tip => Math.hypot(tip.x, tip.y);
  assert.ok(Math.abs(length(tips[0]) - unit * Math.abs(dy)) < 1e-3, `edge-on from the front: ${JSON.stringify(tips[0])}`);
  assert.ok(Math.abs(length(tips[1]) - unit * Math.hypot(dx, dy)) < 1e-3, `the whole blade from the side: ${JSON.stringify(tips[1])}`);
  editor.undo();
  assert.ok(editor.report.keyframes.every(frame => !frame.objects[1].join));
  [0, 10].forEach((tick, at) => { editor.seek(tick); assert.ok(close(editor.geometry.objects.get(1).root, apart[at]), `tick ${tick}: back where it stood`); });
  editor.redo();
  assert.ok(editor.report.keyframes.every(frame => frame.objects[1].join?.target_handle_id === rightHand));
  editor.seek(10);
  assert.ok(close(editor.geometry.objects.get(1).root, editor.geometry.objects.get(0).joints.get(rightHand)));
});
