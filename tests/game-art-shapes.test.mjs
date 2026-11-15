import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync, readdirSync, existsSync} from 'node:fs';
import path from 'node:path';
import {collectGeometries, resolveGeometry, convertGeometry, geometryToBoxModel, ShapeError, gamePoint, gameRotation} from '../src/game-art/shapes.mjs';
import {composeRotation, decomposeRotation, boxFaceRects} from '../src/game-art/shapes-space.mjs';
import {restCorners} from '../src/game-art/shapes-rig.mjs';
import {evaluate, namesIn, isReference} from '../src/game-art/shapes-molang.mjs';
import {readMobShapes, mobLook, resolveLook, composeLayers, composeLook, alphaIsMask, visible, mobLookData, mobFromLookData} from '../src/game-art/shapes-catalogue.mjs';
import {normalLook} from '../src/game-art/mobs.mjs';
import {parseLooseJSON} from '../src/game-art/catalog.mjs';

// Every shape here is made up for the tests; nothing comes from the game.
const modern = (identifier, bones, size = [64, 64]) => ({format_version: '1.12.0', 'minecraft:geometry': [{description: {identifier, texture_width: size[0], texture_height: size[1]}, bones}]});
const convert = (file, id, options) => { const {geometries} = collectGeometries([file]); return convertGeometry(geometries, id, options); };
const part = (model, id) => model.parts.find(p => p.id === id);
const near = (actual, expected, message) => actual.forEach((n, i) => assert.ok(Math.abs(n - expected[i]) < 1e-5, `${message ?? ''} ${actual} ≈ ${expected}`));

test('a two-box figure: the front turns from −Z to +Z, rotations change hand, the origin is the middle of the body', () => {
  const {model, warnings} = convert(modern('geometry.test_figure', [
    {name: 'body', pivot: [0, 4, 0], cubes: [{origin: [-2, 4, -1], size: [4, 6, 2], uv: [0, 0]}]},
    {name: 'head', parent: 'body', pivot: [0, 10, 0], cubes: [{origin: [-2, 10, -3], size: [4, 4, 4], uv: [12, 0], rotation: [10, 20, 30], pivot: [0, 12, -1]}]},
  ], [64, 32]), 'geometry.test_figure');
  assert.deepEqual(warnings, []);
  assert.deepEqual(model.texture, {w: 64, h: 32});
  assert.equal(model.name, 'Test figure');
  assert.deepEqual(model.parts.map(p => [p.id, p.name, p.parent]), [['body', 'Body', null], ['head', 'Head', 'body']]);
  const body = part(model, 'body'), head = part(model, 'head');
  // Nothing stands below the body, so the origin is its middle (game Y 7): every Y is 7 lower than the game's.
  assert.deepEqual(body.cubes[0], {origin: [-2, -3, -1], size: [4, 6, 2], uv: [0, 0]}, 'z from −1..1 stays −1..1');
  assert.deepEqual([body.pivot, body.end], [[0, 0, 0], [0, 3, 0]], 'the body turns about its middle and is grabbed at its top, where its head is');
  assert.deepEqual(head.cubes[0].origin, [-2, 3, -1], 'z −3..1 becomes −1..3');
  assert.deepEqual(head.cubes[0].rotation, [10, -20, -30]);
  assert.deepEqual(head.cubes[0].pivot, [0, 5, 1]);
  assert.deepEqual(head.pivot, [0, 3, 0], 'the head turns where the game turns it, on its box where it meets the body');
  // A cube's sides tie, so the head is grabbed at whichever face centre its own rotation carries farthest from the
  // head's pivot.
  const m = composeRotation([10, -20, -30]), centre = [0, 5, 1];
  const faces = [[2, 0, 0], [-2, 0, 0], [0, 2, 0], [0, -2, 0], [0, 0, 2], [0, 0, -2]].map(d => [0, 1, 2].map(i => m[i * 3] * d[0] + m[i * 3 + 1] * d[1] + m[i * 3 + 2] * d[2] + centre[i]));
  const far = faces.reduce((a, b) => Math.hypot(...b.map((n, i) => n - head.pivot[i])) > Math.hypot(...a.map((n, i) => n - head.pivot[i])) ? b : a);
  near(head.end, far);
});

test('rotations compose X, then Y, then Z and decompose back', () => {
  for (const angles of [[10, -20, 30], [0, 90, 0], [-45, 45, 170], [90, 0, 0]]) {
    near(composeRotation(decomposeRotation(composeRotation(angles))), composeRotation(angles), String(angles));
  }
  // The game's point and turn mapping: a mirror in Z, so turns about X keep their sign and about Y and Z flip it.
  assert.deepEqual(gamePoint([1, 2, 3]), [1, 2, -3]);
  assert.deepEqual(gameRotation([1, 2, 3]), [1, -2, -3]);
});

test('a mirrored limb keeps its box layout and mirror; inflated, its faces are written out mirrored', () => {
  const {model} = convert(modern('geometry.limbs', [
    {name: 'body', pivot: [0, 6, 0], cubes: [{origin: [-3, 6, -1], size: [6, 6, 2], uv: [0, 0]}]},
    {name: 'leftLeg', parent: 'body', mirror: true, pivot: [2, 6, 0], cubes: [{origin: [1, 0, -1], size: [2, 6, 2], uv: [16, 0]}]},
    {name: 'rightLeg', parent: 'body', pivot: [-2, 6, 0], cubes: [{origin: [-3, 0, -1], size: [2, 6, 2], uv: [16, 0], inflate: 0.5, mirror: true}]},
  ]), 'geometry.limbs');
  // The body carries nothing but its legs, so it bends at no waist: the origin is its middle (game Y 9), the legs hang from it.
  assert.deepEqual(part(model, 'leftLeg').cubes[0], {origin: [1, -9, -1], size: [2, 6, 2], uv: [16, 0], mirror: true});
  const right = part(model, 'rightLeg').cubes[0];
  assert.deepEqual([right.origin, right.size], [[-3.5, -9.5, -1.5], [3, 7, 3]], 'inflated by half a texel every way');
  const expected = boxFaceRects([16, 0], [2, 6, 2], true);
  for (const face of ['front', 'back', 'right', 'left', 'top', 'bottom']) assert.deepEqual([...right.uv[face].uv, ...right.uv[face].size], expected[face], face);
  assert.equal(right.mirror, undefined);
  assert.deepEqual(expected.right, [22, 2, -2, 6], 'mirrored: the left picture on the right side, flipped');
});

test('per-face mapping: east is the right side, down is turned to read as the box layout does', () => {
  const {model} = convert(modern('geometry.faces', [{name: 'block', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, -4], size: [8, 8, 8], uv: {
    north: {uv: [8, 8], uv_size: [8, 8]}, east: {uv: [0, 8], uv_size: [8, 8]}, up: {uv: [8, 0], uv_size: [8, 8]}, down: {uv: [16, 8], uv_size: [8, -8]}, west: {uv: [16, 8]},
  }}]}]), 'geometry.faces');
  assert.deepEqual(model.parts[0].cubes[0].uv, {
    front: {uv: [8, 8], size: [8, 8]}, right: {uv: [0, 8], size: [8, 8]}, left: {uv: [16, 8], size: [8, 8]},
    top: {uv: [8, 0], size: [8, 8]}, bottom: {uv: [16, 0], size: [8, 8]},
  }, 'the same rectangles as a box layout from [0, 0]; an absent face is not drawn; a missing size is the face\'s own');
});

test('an inherited geometry of the old format: fields win, cubes add, reset replaces, the texture size carries', () => {
  const file = {format_version: '1.8.0',
    'geometry.test_child:geometry.test_base': {bones: [
      {name: 'body', pivot: [0, 5, 0], cubes: [{origin: [-3, 6, -3], size: [6, 4, 6], uv: [0, 16], inflate: 1}, {origin: [-2, 6, -2], size: [4, 4, 4], uv: [0, 0]}]},
      {name: 'tail', reset: true, parent: 'body', pivot: [0, 8, 2], cubes: [{origin: [-0.5, 7, 2], size: [1, 1, 5], uv: [20, 0]}]},
    ]},
    'geometry.test_base': {texturewidth: 32, textureheight: 32, bones: [
      {name: 'body', pivot: [0, 8, 0], bind_pose_rotation: [90, 0, 0], cubes: [{origin: [-2, 6, -2], size: [4, 4, 4], uv: [0, 0]}]},
      {name: 'tail', parent: 'body', pivot: [0, 8, 2], cubes: [{origin: [-0.5, 0, 2], size: [1, 8, 1], uv: [16, 0]}]},
    ]},
  };
  const {geometries} = collectGeometries([file]);
  assert.equal(geometries.get('geometry.test_child').parent, 'geometry.test_base');
  const resolved = resolveGeometry(geometries, 'geometry.test_child');
  assert.deepEqual(resolved.texture, {w: 32, h: 32});
  const body = resolved.bones.find(b => b.name === 'body');
  assert.deepEqual(body.pivot, [0, 5, 0], 'the child\'s field wins');
  assert.deepEqual(body.bind_pose_rotation, [90, 0, 0], 'a field the child does not name is kept');
  assert.equal(body.cubes.length, 2, 'the fleece is added, the copy of the parent\'s cube is not');
  assert.deepEqual(resolved.bones.find(b => b.name === 'tail').cubes, [{origin: [-0.5, 7, 2], size: [1, 1, 5], uv: [20, 0]}], 'reset replaces');
  const {model} = geometryToBoxModel(resolved);
  // The bind pose turns the body's own boxes a quarter turn about its pivot; the tail does not follow it.
  const box = part(model, 'body').cubes.find(c => c.uv[0] === 0 && c.uv[1] === 0);
  assert.deepEqual(box.rotation, [90, 0, 0]);
  assert.throws(() => resolveGeometry(geometries, 'geometry.nowhere'), error => error instanceof ShapeError && error.code === 'missingGeometry');
  const orphan = collectGeometries([{format_version: '1.8.0', 'geometry.orphan:geometry.gone': {bones: []}}]).geometries;
  assert.throws(() => resolveGeometry(orphan, 'geometry.orphan'), error => error.code === 'missingParent');
  const loop = collectGeometries([{format_version: '1.8.0', 'geometry.a:geometry.b': {bones: []}, 'geometry.b:geometry.a': {bones: []}}]).geometries;
  assert.throws(() => resolveGeometry(loop, 'geometry.a'), error => error.code === 'inheritanceLoop');
});

test('second layers: a slightly inflated copy becomes layer 1 at the size under it; a larger one keeps its size', () => {
  const {model} = convert(modern('geometry.layers', [
    {name: 'head', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, -4], size: [8, 8, 8], uv: [0, 0]}, {origin: [-4, 0, -4], size: [8, 8, 8], uv: [32, 0], inflate: 0.5}]},
    {name: 'hat', parent: 'head', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, -4], size: [8, 8, 8], uv: [0, 16], inflate: 0.25}]},
    {name: 'fleece', pivot: [0, 0, 0], cubes: [{origin: [-4, -10, -4], size: [8, 8, 8], uv: [0, 32]}, {origin: [-4, -10, -4], size: [8, 8, 8], uv: [32, 32], inflate: 1.5}]},
  ]), 'geometry.layers');
  assert.deepEqual(model.parts.map(p => p.id).sort(), ['fleece', 'head'], 'an overlay bone joins the part under it');
  assert.deepEqual(part(model, 'head').cubes.map(c => [c.uv, c.layer ?? 0, c.size]), [[[0, 0], 0, [8, 8, 8]], [[32, 0], 1, [8, 8, 8]], [[0, 16], 1, [8, 8, 8]]]);
  const fleece = part(model, 'fleece').cubes[1];
  assert.equal(fleece.layer, undefined);
  assert.deepEqual(fleece.size, [11, 11, 11]);
  assert.deepEqual(fleece.uv.front, {uv: [40, 40], size: [8, 8]}, 'inflated, its faces keep the layout of its own size');
});

test('holding points become nodes; the trunk takes the loose head and arms and bends at the waist', () => {
  const {model, warnings} = convert(modern('geometry.test_humanoid', [
    {name: 'body', pivot: [0, 24, 0], cubes: [{origin: [-4, 12, -2], size: [8, 12, 4], uv: [16, 16]}]},
    {name: 'head', pivot: [0, 24, 0], cubes: [{origin: [-4, 24, -4], size: [8, 8, 8], uv: [0, 0]}]},
    {name: 'rightArm', pivot: [-5, 22, 0], cubes: [{origin: [-8, 12, -2], size: [4, 12, 4], uv: [40, 16]}]},
    {name: 'rightItem', parent: 'RightArm', pivot: [-6, 15, 1], neverRender: true}, // the game's names do not depend on case
    {name: 'leftArm', pivot: [5, 22, 0], mirror: true, cubes: [{origin: [4, 12, -2], size: [4, 12, 4], uv: [40, 16]}], locators: {left_hand: [6, 12, 0], lead: [0, 0, 0]}},
    {name: 'rightLeg', pivot: [-2, 12, 0], cubes: [{origin: [-4, 0, -2], size: [4, 12, 4], uv: [0, 16]}]},
    {name: 'leftLeg', pivot: [2, 12, 0], mirror: true, cubes: [{origin: [0, 0, -2], size: [4, 12, 4], uv: [0, 16]}]},
    {name: 'waist', pivot: [0, 12, 0], neverRender: true},
  ]), 'geometry.test_humanoid');
  assert.deepEqual(model.parts.map(p => [p.id, p.parent, p.node ?? false]), [
    ['body', null, false], ['head', 'body', false], ['rightArm', 'body', false], ['rightHand', 'rightArm', true],
    ['leftArm', 'body', false], ['leftHand', 'leftArm', true], ['rightLeg', null, false], ['leftLeg', null, false],
  ], 'the waist holds nothing and is left out; the lead is not a place to join');
  // The origin is the hips (game Y 12): the body turns about the middle of its lower face, the legs hang from the root.
  assert.deepEqual(part(model, 'body').pivot, [0, 0, 0]);
  assert.deepEqual(part(model, 'body').end, [0, 12, 0]);
  assert.deepEqual(part(model, 'head').end, [0, 20, 0]);
  assert.deepEqual([part(model, 'rightArm').pivot, part(model, 'rightArm').end], [[-5, 10, 0], [-6, 0, 0]], 'the arm turns at the shoulder, where the game turns it');
  assert.deepEqual([part(model, 'rightLeg').pivot, part(model, 'rightLeg').end], [[-2, 0, 0], [-2, -12, 0]]);
  // A hand holds what is joined to it as a held tool lies: a quarter turn within the hand (HAND_REST), so an item with no
  // facing of its own lies in the plane the arm swings in.
  assert.deepEqual(part(model, 'rightHand'), {id: 'rightHand', name: 'Right hand', parent: 'rightArm', pivot: [-6, 3, -1], end: [-6, 3, -1], rest: [0, -90, 0], node: true, cubes: []});
  assert.deepEqual(part(model, 'leftHand').rest, [0, -90, 0], 'a hand from a locator too');
  assert.equal(part(model, 'leftHand').name, 'Left hand');
  assert.deepEqual(model.parts.map(p => p.name).slice(-2), ['Right leg', 'Left leg']);
  assert.deepEqual(warnings, []);
});

test('numbered legs are named by where they stand; parts the model cannot hold are reported', () => {
  const leg = (name, x, z) => ({name, parent: 'body', pivot: [x, 6, z], cubes: [{origin: [x - 1, 0, z - 1], size: [2, 6, 2], uv: [0, 16]}]});
  const {model, warnings} = convert(modern('geometry.test_quadruped', [
    {name: 'body', pivot: [0, 6, 0], cubes: [{origin: [-3, 6, -6], size: [6, 4, 12], uv: [0, 0]}]},
    leg('leg0', -2, 5), leg('leg1', 2, 5), leg('leg2', -2, -5), leg('leg3', 2, -5),
    {name: 'flower', parent: 'body', pivot: [0, 10, 0], texture_meshes: [{texture: 'x', position: [0, 0, 0]}]},
  ]), 'geometry.test_quadruped');
  // The game's front is −Z: leg2 and leg3 stand at the front.
  assert.deepEqual(model.parts.map(p => p.name), ['Body', 'Back right leg', 'Back left leg', 'Front right leg', 'Front left leg']);
  assert.deepEqual(warnings.filter(w => w.code === 'textureMeshes'), [{code: 'textureMeshes', bone: 'flower'}]);
  assert.deepEqual([part(model, 'body').pivot, part(model, 'body').end], [[0, 0, 0], [0, 0, 6]], 'a long body turns about its middle and is grabbed at its front');
  assert.equal(model.facing, 90, 'a long animal is first seen from its side');
});

test('a body box standing on end between a head and its legs is laid down', () => {
  const {model, warnings} = convert(modern('geometry.test_standing', [
    {name: 'body', pivot: [0, 8, 0], cubes: [{origin: [-2, 0, -2], size: [4, 16, 4], uv: [0, 0]}]},
    {name: 'head', parent: 'body', pivot: [0, 9, -8], cubes: [{origin: [-2, 7, -12], size: [4, 4, 4], uv: [0, 20]}]},
    {name: 'leg0', parent: 'body', pivot: [-1, 4, 4], cubes: [{origin: [-2, -4, 3], size: [2, 4, 2], uv: [20, 0]}]},
    {name: 'leg1', parent: 'body', pivot: [1, 4, -4], cubes: [{origin: [0, -4, -5], size: [2, 4, 2], uv: [20, 0]}]},
  ]), 'geometry.test_standing');
  assert.deepEqual(warnings.filter(w => w.code === 'laidDown'), [{code: 'laidDown', bone: 'body'}]);
  assert.deepEqual(part(model, 'body').cubes[0].rotation, [90, 0, 0]);
});

test('the same files give the same model whatever the order of their keys', () => {
  const bones = [
    {name: 'body', pivot: [0, 0, 0], cubes: [{origin: [-1, 0, -1], size: [2, 2, 2], uv: {up: {uv: [2, 0]}, north: {uv: [2, 2]}, east: {uv: [0, 2]}}}], locators: {driver_seat: [0, 2, 0], left_hand: [1, 1, 0]}},
  ];
  const reversed = value => Array.isArray(value) ? value.map(reversed) : value && typeof value === 'object' ? Object.fromEntries(Object.entries(value).reverse().map(([k, v]) => [k, reversed(v)])) : value;
  const file = {format_version: '1.8.0', 'geometry.order_b': {texturewidth: 16, textureheight: 16, bones}, 'geometry.order_a:geometry.order_b': {bones: []}};
  const one = JSON.stringify(convert(file, 'geometry.order_a'));
  assert.equal(JSON.stringify(convert(reversed(file), 'geometry.order_a')), one);
  assert.deepEqual(JSON.parse(one).model.parts.map(p => p.name), ['Body', 'Driver seat', 'Left hand']);
});

test('what cannot be a shape is refused with a code, never half made', () => {
  assert.throws(() => convert(modern('geometry.empty', [{name: 'root', pivot: [0, 0, 0]}]), 'geometry.empty'), error => error.code === 'nothingToDraw');
  const many = Array.from({length: 300}, (_, i) => ({name: `b${i}`, pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [1, 1, 1], uv: [0, 0]}]}));
  assert.throws(() => convert(modern('geometry.many', many), 'geometry.many'), error => error.code === 'tooManyBones');
  const crowded = [{name: 'crowd', pivot: [0, 0, 0], cubes: Array.from({length: 65}, () => ({origin: [0, 0, 0], size: [1, 1, 1], uv: [0, 0]}))}];
  assert.throws(() => convert(modern('geometry.crowd', crowded), 'geometry.crowd'), error => error.code === 'tooManyCubes' && error.details.bone === 'crowd');
  const {model, warnings} = convert(modern('geometry.odd', [
    {name: 'a', parent: 'b', pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [1, 1, 1], uv: [0, 0]}]},
    {name: 'b', parent: 'a', pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [2, 2, 2], uv: [0, 0]}, {origin: [0, 0, 0], size: [-1, 1, 1], uv: [0, 0]}]},
    {name: 'c', parent: 'gone', pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [1, 1, 1], uv: [0, 0]}]},
  ]), 'geometry.odd');
  assert.deepEqual(warnings.map(w => w.code).filter(code => code !== 'merged').sort(), ['badCube', 'missingParent', 'parentLoop']);
  // The loop is cut at a, which becomes the trunk; c, its parent missing, lies wholly inside a and becomes its box (the rig).
  assert.deepEqual(warnings.filter(w => w.code === 'merged'), [{code: 'merged', bone: 'c', into: 'a'}]);
  assert.equal(model.parts.length, 2);
});

test('every picture lies inside the texture: wholly beyond an edge it repeats, across an edge it is left out', () => {
  const {model, warnings} = convert(modern('geometry.edges', [
    {name: 'sprite', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, 0], size: [8, 8, 0], uv: [0, 0]}]},
    {name: 'block', pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [2, 2, 2], uv: [61, 0]}]},
    {name: 'plane', pivot: [0, 0, 0], cubes: [{origin: [0, 0, 0], size: [12, 0, 16], uv: [16, 0]}]},
  ], [64, 16]), 'geometry.edges');
  // An 8 × 8 × 0 sprite's back picture would start at u 8 on an 8-wide texture; on a 64-wide one it fits as laid out.
  assert.deepEqual(part(model, 'sprite').cubes[0].uv, [0, 0]);
  const block = part(model, 'block').cubes[0].uv;
  assert.deepEqual(Object.keys(block), ['back', 'right', 'left', 'bottom'], 'top and front straddle the edge and are left out');
  assert.deepEqual([block.left, block.bottom, block.back], [{uv: [1, 2], size: [2, 2]}, {uv: [1, 0], size: [2, 2]}, {uv: [3, 2], size: [2, 2]}]);
  assert.deepEqual(warnings.filter(w => w.code === 'faceOutsideTexture'), [{code: 'faceOutsideTexture', bone: 'block', face: 'front'}, {code: 'faceOutsideTexture', bone: 'block', face: 'top'}]);
  assert.deepEqual(part(model, 'plane').cubes[0].uv, [16, 0], 'a face that covers no texel may lie anywhere');
  const narrow = convert(modern('geometry.narrow', [{name: 'sprite', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, 0], size: [8, 8, 0], uv: [0, 0]}]}], [8, 8]), 'geometry.narrow');
  assert.deepEqual(narrow.model.parts[0].cubes[0].uv.back, {uv: [0, 0], size: [8, 8]}, 'the back repeats the texture, as the game reads it');
});

test('a second layer follows the cube it lies on, whatever the order in the file', () => {
  const {model} = convert(modern('geometry.order', [{name: 'body', pivot: [0, 0, 0], cubes: [
    {origin: [0, 0, 0], size: [4, 4, 4], uv: [0, 16], inflate: 0.25},
    {origin: [0, 4, 0], size: [2, 2, 2], uv: [32, 0]},
    {origin: [0, 0, 0], size: [4, 4, 4], uv: [0, 0]},
    {origin: [0, 4, 0], size: [2, 2, 2], uv: [32, 16], inflate: 0.25},
  ]}]), 'geometry.order');
  assert.deepEqual(model.parts[0].cubes.map(c => [c.uv, c.layer ?? 0]), [[[32, 0], 0], [[32, 16], 1], [[0, 0], 0], [[0, 16], 1]]);
});

test('the expression language answers what the entity files ask', () => {
  const scope = {query: name => ({variant: 2, is_baby: 0})[name] ?? 0, arrays: {skins: ['Texture.a', 'Texture.b', 'Texture.c'], baby: ['Texture.x']}, this: 10};
  assert.deepEqual(evaluate('query.is_baby ? Array.baby[query.variant] : Array.skins[query.variant]', scope), {kind: 'texture', name: 'c'});
  assert.equal(evaluate('45.0 - this', scope), 35);
  assert.equal(evaluate('v.x = 3; v.y = v.x * 2; return v.y;', scope), 6);
  assert.equal(evaluate('variable.unset ?? 7', scope), 7);
  assert.equal(evaluate('math.clamp(query.missing + 5, 0, 3) == 3 && !false', scope), 1);
  assert.equal(evaluate("q.property('a:b') == 'x' ? 1 : 2", scope), 2);
  assert.ok(isReference(evaluate('Array.skins[-1]', scope)), 'an index outside an array wraps');
  const names = namesIn('query.is_tamed ? Array.tame[query.variant] : (query.mark_variant == 3 ? Texture.a : Texture.b)');
  assert.deepEqual([...names.reads].sort(), ['query.is_tamed', 'query.mark_variant', 'query.variant']);
  assert.deepEqual([...names.indexes.get('query.variant')], ['tame']);
  assert.deepEqual(names.compares, [['query.mark_variant', 3]]);
  assert.throws(() => evaluate('1 +* 2'));
  assert.throws(() => evaluate('x'.repeat(5000)));
});

// A made-up mob: two coats and a baby, a marking layer from a second controller, a saddle only on the body, a
// glowing overlay shape with its own picture, and a standing pose from an always-on animation.
function testPack() {
  const geometry = {format_version: '1.12.0', 'minecraft:geometry': [
    {description: {identifier: 'geometry.test_beast', texture_width: 32, texture_height: 16}, bones: [
      {name: 'body', pivot: [0, 4, 0], cubes: [{origin: [-2, 2, -3], size: [4, 4, 6], uv: [0, 0]}]},
      {name: 'leg', parent: 'body', pivot: [0, 2, 0], cubes: [{origin: [-1, 0, -1], size: [2, 2, 2], uv: [0, 10]}]},
      {name: 'saddle', parent: 'body', pivot: [0, 6, 0], cubes: [{origin: [-2, 6, -1], size: [4, 1, 2], uv: [8, 10]}]},
    ]},
    {description: {identifier: 'geometry.test_beast_baby', texture_width: 16, texture_height: 16}, bones: [
      {name: 'body', pivot: [0, 2, 0], cubes: [{origin: [-1, 0, -2], size: [2, 2, 4], uv: [0, 0]}]},
    ]},
    {description: {identifier: 'geometry.test_beast_glow', texture_width: 32, texture_height: 16}, bones: [
      {name: 'body', pivot: [0, 4, 0], cubes: [{origin: [-2, 2, -3], size: [4, 4, 6], uv: [0, 0], inflate: 0.25}]},
    ]},
  ]};
  const entity = {format_version: '1.10.0', 'minecraft:client_entity': {description: {
    identifier: 'test:beast', spawn_egg: {},
    textures: {grey: 'pictures/grey', brown: 'pictures/brown', baby: 'pictures/baby', marks: 'pictures/marks', glow: 'pictures/glow'},
    geometry: {default: 'geometry.test_beast', baby: 'geometry.test_beast_baby', glow: 'geometry.test_beast_glow'},
    animations: {stand: 'animation.test_beast.stand'},
    scripts: {animate: ['stand', {walk: 'query.modified_move_speed'}]},
    render_controllers: ['controller.render.test_beast', 'controller.render.test_beast_marks', {'controller.render.test_beast_glow': '!query.is_baby'}],
  }}};
  const controllers = {format_version: '1.8.0', render_controllers: {
    'controller.render.test_beast': {
      arrays: {textures: {'Array.coats': ['Texture.grey', 'Texture.brown']}},
      geometry: 'query.is_baby ? Geometry.baby : Geometry.default',
      textures: ['query.is_baby ? Texture.baby : Array.coats[query.variant]'],
      part_visibility: [{saddle: 'query.is_saddled'}],
    },
    'controller.render.test_beast_marks': {geometry: 'Geometry.default', textures: ['Texture.marks'], part_visibility: [{'*': '!query.is_baby'}]},
    'controller.render.test_beast_glow': {geometry: 'Geometry.glow', textures: ['Texture.glow']},
  }};
  const animations = {format_version: '1.8.0', animations: {'animation.test_beast.stand': {loop: true, bones: {leg: {rotation: ['30 - this', 0, 0]}}}}};
  return {entities: [entity], renderControllers: [controllers], animations: [animations], animationControllers: [], geometries: collectGeometries([geometry]).geometries};
}

test('a mob is named, its choices found, its look resolved into a shape and pictures', () => {
  const pack = testPack(), {mobs, context} = readMobShapes(pack);
  assert.deepEqual(mobs.map(m => [m.key, m.name, m.kind]), [['mob/beast', 'Beast', 'mob']]);
  const [beast] = mobs;
  assert.deepEqual(beast.choices, [
    {id: 'query.is_baby', name: 'Baby', kind: 'toggle', default: 0, options: [{value: 0}, {value: 1}]},
    {id: 'query.is_saddled', name: 'Saddled', kind: 'toggle', default: 0, options: [{value: 0}, {value: 1}]},
    {id: 'query.variant', name: 'Variant', kind: 'list', default: 0, options: [{value: 0, name: 'Grey'}, {value: 1, name: 'Brown'}]},
  ]);
  const look = resolveLook(beast, context, {});
  assert.equal(look.geometry, 'geometry.test_beast');
  assert.deepEqual(look.layers, ['pictures/grey', 'pictures/marks'], 'the marking pass draws over the coat');
  assert.equal(visible(look.visibility, 'saddle'), false);
  assert.deepEqual(resolveLook(beast, context, {'query.is_baby': 1}).layers, ['pictures/baby'], 'a pass that hides every part adds nothing');

  const built = mobLook(beast, context, {'query.variant': 1});
  assert.deepEqual(built.pictures, [
    {layers: ['pictures/brown', 'pictures/marks'], at: {u: 0, v: 0}, size: {w: 32, h: 16}},
    {layers: ['pictures/glow'], at: {u: 0, v: 16}, size: {w: 32, h: 16}},
  ]);
  assert.deepEqual(built.model.texture, {w: 32, h: 32});
  const body = built.model.parts.find(p => p.id === 'body');
  assert.deepEqual(body.cubes.map(c => [c.uv, c.layer ?? 0]), [[[0, 0], 0], [[0, 16], 1]], 'the glow shape is a second layer, its picture below the first');
  assert.deepEqual(built.model.parts.map(p => p.id), ['body', 'leg'], 'the saddle is hidden');
  assert.deepEqual(built.model.parts.find(p => p.id === 'leg').rest, [30, 0, 0], 'the always-on animation stands the leg at 30°');
  assert.deepEqual(mobLook(beast, context, {'query.is_saddled': 1}).model.parts.map(p => p.id), ['body', 'leg', 'saddle']);
});

test('a choice the scripts of an entity work out starts where they leave it; one from a server property at the first picture', () => {
  const shape = {format_version: '1.12.0', 'minecraft:geometry': [{description: {identifier: 'geometry.test_box', texture_width: 16, texture_height: 16}, bones: [{name: 'body', pivot: [0, 0, 0], cubes: [{origin: [-1, 0, -1], size: [2, 2, 2], uv: [0, 0]}]}]}]};
  const entity = (identifier, script) => ({format_version: '1.10.0', 'minecraft:client_entity': {description: {identifier, spawn_egg: {},
    textures: {plain: 'pictures/plain', spotted: 'pictures/spotted', striped: 'pictures/striped'}, geometry: {default: 'geometry.test_box'},
    scripts: {pre_animation: [script]}, render_controllers: ['controller.render.test_box']}}});
  const controllers = {render_controllers: {'controller.render.test_box': {arrays: {textures: {'Array.coats': ['Texture.plain', 'Texture.spotted', 'Texture.striped']}}, geometry: 'Geometry.default', textures: ['Array.coats[variable.coat]']}}};
  const {mobs, context} = readMobShapes({entities: [entity('test:fresh', 'variable.coat = query.is_old ? 0 : 2;'), entity('test:local', "t.c = query.property('test:climate'); variable.coat = t.c == 'mild' ? 0 : 1;")],
    renderControllers: [controllers], geometries: collectGeometries([shape]).geometries});
  const [fresh, local] = mobs;
  assert.deepEqual(resolveLook(fresh, context).layers, ['pictures/striped']);
  assert.deepEqual(fresh.choices, [{id: 'variable.coat', name: 'Coat', kind: 'list', default: 2, options: [{value: 0, name: 'Plain'}, {value: 1, name: 'Spotted'}, {value: 2, name: 'Striped'}]}]);
  assert.deepEqual(resolveLook(local, context).layers, ['pictures/plain'], 'a property only the server knows: the first picture');
  assert.equal(local.choices[0].default, 0);
});

const solid = (width, height, rgba) => ({width, height, data: Uint8ClampedArray.from({length: width * height * 4}, (_, i) => rgba[i % 4])});
test('layered pictures compose into one, the larger size wins, a tint mask in alpha is drawn opaque', () => {
  const base = solid(2, 2, [200, 0, 0, 255]), half = solid(4, 4, [0, 0, 200, 128]);
  const one = composeLayers([base, null, half]);
  assert.equal(one.width, 4);
  assert.deepEqual([...one.data.subarray(0, 4)], [100, 0, 100, 255]);
  const mask = solid(4, 4, [10, 20, 30, 4]);
  mask.data[3] = 255;
  assert.ok(alphaIsMask(mask));
  assert.ok(!alphaIsMask(solid(4, 4, [0, 0, 0, 128])), 'a translucent picture keeps its alpha');
  assert.deepEqual([...composeLayers([mask]).data.subarray(4, 8)], [10, 20, 30, 255]);
  const look = {model: {texture: {w: 2, h: 3}}, pictures: [{layers: ['a'], at: {u: 0, v: 0}, size: {w: 2, h: 2}}, {layers: ['b'], at: {u: 0, v: 2}, size: {w: 2, h: 1}}]};
  const stacked = composeLook(look, name => name === 'a' ? solid(4, 4, [1, 1, 1, 255]) : solid(2, 1, [9, 9, 9, 255]));
  assert.deepEqual([stacked.width, stacked.height], [4, 6], 'regions stacked at the finest density');
  assert.deepEqual([...stacked.data.subarray((5 * 4 + 3) * 4, (5 * 4 + 3) * 4 + 4)], [9, 9, 9, 255]);
});

test('a look is made again from what the store keeps of one mob: the same model and pictures as from the whole pack', () => {
  const {mobs, context} = readMobShapes(testPack()), [beast] = mobs;
  const kept = JSON.parse(JSON.stringify(mobLookData(beast, context)));
  assert.deepEqual(Object.keys(kept.renderControllers), ['controller.render.test_beast', 'controller.render.test_beast_glow', 'controller.render.test_beast_marks']);
  assert.deepEqual(kept.animations, {'animation.test_beast.stand': {bones: {leg: {rotation: ['30 - this', 0, 0]}}}}, 'only what the standing pose reads');
  assert.deepEqual(kept.geometries.map(entry => entry.identifier), ['geometry.test_beast', 'geometry.test_beast_baby', 'geometry.test_beast_glow']);
  const again = mobFromLookData(kept);
  assert.equal(again.mob.key, 'mob/beast');
  for (const selection of [{}, {'query.variant': 1}, {'query.is_baby': 1}, {'query.is_saddled': 1, 'query.variant': 1}]) {
    const whole = mobLook(beast, context, selection), made = mobLook(again.mob, again.context, selection);
    assert.deepEqual([made.model, made.pictures], [whole.model, whole.pictures], JSON.stringify(selection));
  }
  // The selection a figure records holds only what differs from the defaults, in order.
  assert.deepEqual(normalLook(beast.choices, {'query.variant': 1, 'query.is_baby': 0, 'query.is_saddled': 7, 'variable.unknown': 1}), {'query.variant': 1});
});

test('a picture the game scrolls across a shape is left out rather than drawn still', () => {
  const pack = testPack();
  pack.renderControllers[0].render_controllers['controller.render.test_beast_glow'].uv_anim = {offset: ['query.life_time * 0.02', 0], scale: [1, 1]};
  const {mobs, context} = readMobShapes(pack), [beast] = mobs;
  const look = mobLook(beast, context, {});
  assert.deepEqual(look.pictures.map(region => region.layers), [['pictures/grey', 'pictures/marks']], 'no region for the glow');
  assert.ok(look.warnings.some(w => w.code === 'scrollingLeftOut' && w.controller === 'controller.render.test_beast_glow'));
  assert.deepEqual(look.model.parts.find(p => p.id === 'body').cubes.map(c => c.layer ?? 0), [0]);
});

test('tints: a colour multiplied into a whole layer, or into the part its alpha mask marks', () => {
  const masked = solid(2, 1, [200, 100, 50, 255]);
  masked.data.set([200, 100, 50, 8], 4);
  const red = '#ff0000';
  assert.deepEqual([...composeLayers([masked], [{color: red, where: 'mask'}]).data], [200, 0, 0, 255, 200, 100, 50, 255], 'only the marked part, the rest drawn opaque');
  assert.deepEqual([...composeLayers([solid(1, 1, [200, 100, 50, 255])], [{color: '#808080', where: 'all'}]).data], [100, 50, 25, 255]);
  assert.deepEqual([...composeLayers([solid(1, 1, [200, 100, 50, 255])], [{color: red, where: 'mask'}]).data], [200, 100, 50, 255], 'a layer without a mask is left as drawn');
});

test('a tail the game lays in its code is joined: its first segment turns to meet the second', () => {
  const file = modern('geometry.test_cat', [
    {name: 'body', pivot: [0, 6, 0], cubes: [{origin: [-2, 4, -6], size: [4, 4, 12], uv: [0, 0]}]},
    {name: 'tail1', parent: 'body', pivot: [0, 8, 6], cubes: [{origin: [-0.5, 2, 6], size: [1, 6, 1], uv: [0, 20]}]},
    {name: 'tail2', parent: 'tail1', pivot: [0, 8, 12], cubes: [{origin: [-0.5, 2, 12], size: [1, 6, 1], uv: [4, 20]}]},
    {name: 'leg', parent: 'body', pivot: [0, 4, 0], cubes: [{origin: [-1, 0, -1], size: [2, 4, 2], uv: [8, 20]}]},
  ]);
  const {model, warnings} = convert(file, 'geometry.test_cat');
  assert.deepEqual(warnings.filter(w => w.code === 'joined'), [{code: 'joined', bone: 'tail1'}]);
  const tail1 = part(model, 'tail1').cubes[0], tail2 = part(model, 'tail2');
  assert.deepEqual(tail1.rotation, [90, 0, 0]);
  // Its far end is where the second hangs, but for the half texel its box stands beside its pivot.
  assert.ok(Math.hypot(...part(model, 'tail1').end.map((n, i) => n - tail2.pivot[i])) <= 0.5 + 1e-6, `${part(model, 'tail1').end} ≈ ${tail2.pivot}`);
  // A segment whose child already hangs from its end is left as it is.
  const hanging = modern('geometry.test_rope', [
    {name: 'top', pivot: [0, 12, 0], cubes: [{origin: [-0.5, 6, -0.5], size: [1, 6, 1], uv: [0, 0]}]},
    {name: 'bottom', parent: 'top', pivot: [0, 6, 0], cubes: [{origin: [-0.5, 0, -0.5], size: [1, 6, 1], uv: [4, 0]}]},
  ]);
  assert.ok(!convert(hanging, 'geometry.test_rope').warnings.some(w => w.code === 'joined'));
});

test('a tail the game angles in its code takes the angle the game gives it at rest, raised when tamed or angry', () => {
  const pack = testPack();
  pack.animations = [{animations: {'animation.test_beast.stand': {loop: true, bones: {leg: {rotation: ['query.tail_angle * 57.3 - this', 0, 0]}}}}}];
  pack.entities[0]['minecraft:client_entity'].description.render_controllers = ['controller.render.test_beast'];
  const {mobs, context} = readMobShapes(pack), [beast] = mobs, angle = selection => mobLook(beast, context, selection).model.parts.find(p => p.id === 'leg').rest[0];
  assert.ok(Math.abs(angle({}) - 36) < 0.01, `${angle({})}`);
  assert.ok(Math.abs(angle({'query.is_tamed': 1}) - 99) < 0.02, `${angle({'query.is_tamed': 1})}`);
  assert.ok(Math.abs(angle({'query.is_angry': 1}) - 88.2) < 0.02, `${angle({'query.is_angry': 1})}`);
});

test('the dragon, which the game assembles in its code, is put together by hand: one creature', () => {
  const box = (origin, size) => ({origin, size, uv: [0, 0]});
  const limb = (name, pivot, cube) => ({name, pivot, cubes: [cube]});
  const bones = [
    limb('head', [0, 24, 0], box([-8, 16, -10], [16, 16, 16])), {name: 'jaw', parent: 'head', pivot: [0, 20, -8], cubes: [box([-6, 16, -24], [12, 4, 16])]},
    limb('neck', [0, 24, 0], box([-5, 19, -5], [10, 10, 10])), limb('body', [0, 20, 8], box([-12, -4, -8], [24, 24, 64])),
    limb('wing', [-12, 19, 2], box([-68, 15, -2], [56, 8, 8])), limb('wingtip', [-56, 24, 0], box([-112, 22, -2], [56, 4, 4])),
    limb('wing1', [12, 19, 2], box([-44, 15, -2], [56, 8, 8])), limb('wingtip1', [-56, 24, 0], box([-112, 22, -2], [56, 4, 4])),
  ];
  for (const side of ['', '1']) {
    const x = side ? 1 : -1;
    bones.push(limb(`rearleg${side}`, [16 * x, 8, 42], box([16 * x - 8, -20, 34], [16, 32, 16])), limb(`rearlegtip${side}`, [0, -8, -4], box([-6, -38, -4], [12, 32, 12])),
      limb(`rearfoot${side}`, [0, -7, 4], box([-9, -13, -16], [18, 6, 24])), limb(`frontleg${side}`, [12 * x, 4, 2], box([12 * x - 4, -16, -2], [8, 24, 8])),
      limb(`frontlegtip${side}`, [0, 4, -1], box([-3, -19, -4], [6, 24, 6])), limb(`frontfoot${side}`, [0, 1, 0], box([-4, -3, -12], [8, 4, 16])));
  }
  const geometries = collectGeometries([modern('geometry.dragon', bones, [256, 256])]).geometries;
  const entity = {'minecraft:client_entity': {description: {identifier: 'test:dragon', spawn_egg: {}, textures: {default: 'pictures/dragon'},
    geometry: {default: 'geometry.dragon'}, render_controllers: ['controller.render.test_dragon']}}};
  const {mobs, context} = readMobShapes({entities: [entity], renderControllers: [{render_controllers: {'controller.render.test_dragon': {geometry: 'Geometry.default', textures: ['Texture.default']}}}], geometries});
  const look = mobLook(mobs[0], context);
  assert.ok(look.warnings.some(w => w.code === 'assembled'));
  const ids = look.model.parts.map(p => p.id), parentOf = id => look.model.parts.find(p => p.id === id).parent;
  for (const id of ['neck1', 'neck5', 'head', 'jaw', 'tail1', 'tail12', 'wingtip', 'wingtip1', 'rearfoot1']) assert.ok(ids.includes(id), id);
  assert.deepEqual(['neck1', 'neck2', 'head', 'jaw', 'tail1', 'tail2', 'wingtip1', 'rearlegtip', 'rearfoot'].map(parentOf), ['body', 'neck1', 'neck5', 'head', 'body', 'tail1', 'wing1', 'rearleg', 'rearlegtip']);
  const cubeOf = id => look.model.parts.find(p => p.id === id).cubes[0];
  assert.ok(cubeOf('wing').origin[0] > 0 !== cubeOf('wing1').origin[0] > 0, 'the second wing is on the other side');
  assert.ok(cubeOf('head').origin[2] > cubeOf('neck5').origin[2] && cubeOf('tail12').origin[2] < cubeOf('tail1').origin[2], 'the head in front, the tail behind');
  // A geometry of that name that lacks the parts is left as the file has it.
  const partial = collectGeometries([modern('geometry.dragon', bones.slice(0, 4), [256, 256])]).geometries;
  assert.ok(!mobLook(readMobShapes({entities: [entity], renderControllers: [{render_controllers: {'controller.render.test_dragon': {geometry: 'Geometry.default', textures: ['Texture.default']}}}], geometries: partial}).mobs[0], {geometries: partial, renderControllers: context.renderControllers, animations: new Map(), animationControllers: new Map()}).warnings.some(w => w.code === 'assembled'));
});

test('bones the game moves in its code are moved by hand: a wolf\'s mane meets its body, a guardian\'s spikes stand on its edges', () => {
  const box = (origin, size) => ({origin, size, uv: [0, 0]});
  const lookOf = (identifier, bones) => {
    const geometries = collectGeometries([modern(identifier, bones)]).geometries;
    const entity = {'minecraft:client_entity': {description: {identifier: 'test:moved', spawn_egg: {}, textures: {default: 'pictures/moved'},
      geometry: {default: identifier}, render_controllers: ['controller.render.test_moved']}}};
    const {mobs, context} = readMobShapes({entities: [entity], renderControllers: [{render_controllers: {'controller.render.test_moved': {geometry: 'Geometry.default', textures: ['Texture.default']}}}], geometries});
    return mobLook(mobs[0], context);
  };
  const centre = cube => cube.origin.map((n, i) => n + cube.size[i] / 2);
  // Where a part's boxes are at rest, wherever the rig hangs it.
  const middle = (model, id) => { const corners = restCorners(model).get(id); return [0, 1, 2].map(i => (Math.min(...corners.map(c => c[i])) + Math.max(...corners.map(c => c[i]))) / 2); };
  // A made-up body and mane, both hung at the same place as the file has them: the mane goes five texels forward.
  const bones = [{name: 'body', pivot: [0, 10, 2], cubes: [box([-3, 3, -1], [6, 9, 6])]}, {name: 'upperBody', pivot: [-1, 10, 2], cubes: [box([-4, 7, -1], [8, 6, 7])]},
    {name: 'leg0', pivot: [0, 6, 0], cubes: [box([-1, 0, -1], [2, 6, 2])]}];
  const wolf = lookOf('geometry.wolf', bones), other = lookOf('geometry.test_other', bones);
  const mane = model => model.parts.find(p => p.id === 'upperBody');
  assert.deepEqual(wolf.warnings.find(w => w.code === 'moved')?.bones, ['upperBody']);
  near(add3(middle(wolf.model, 'upperBody'), middle(wolf.model, 'body').map(n => -n)), add3(add3(middle(other.model, 'upperBody'), middle(other.model, 'body').map(n => -n)), [0, 0, 5]),
    'its box moves forward from the body (+Z is the front)');
  assert.ok(mane(wolf.model), 'and stays a part');
  assert.ok(!other.warnings.some(w => w.code === 'moved'), 'any other shape is as its file has it');
  // Twelve made-up spikes stacked above a 16-texel body: each goes to the middle of one of the body's edges.
  const spikes = Array.from({length: 12}, (_, i) => ({name: `spikepart${i}`, parent: 'head', pivot: [0, 24, 0], cubes: [box([-1, 19.5, -1], [2, 9, 2])]}));
  const guardian = lookOf('geometry.guardian', [{name: 'head', pivot: [0, 24, 0], cubes: [box([-8, 0, -8], [16, 16, 16])]}, ...spikes]);
  // Measured from the body's centre. A spike never moves by itself: the rig makes it a box of the body (`merged`), in order.
  const host = guardian.model.parts.find(p => p.id === 'head'), body = centre(host.cubes[0]);
  assert.deepEqual(guardian.model.parts.map(p => p.id), ['head']);
  const spike = i => add3(centre(host.cubes[1 + i]), body.map(n => -n));
  near(spike(0), [0, 8, -8], 'top back edge (the game\'s +Z is the back)');
  near(spike(5), [8, 0, 8], 'a front corner edge, half way up');
  near(spike(11), [-8, -8, 0], 'bottom right edge');
});
const add3 = (a, b) => a.map((n, i) => n + b[i]);

// The game's own sample pack, when a developer has it: every shape converts and every mob's default look builds.
const SAMPLES = process.env.STYK_GAME_ART_SAMPLES;
test('the game\'s sample pack converts (STYK_GAME_ART_SAMPLES)', {skip: SAMPLES ? false : 'STYK_GAME_ART_SAMPLES is not set: the path of an unpacked Mojang/bedrock-samples release'}, () => {
  const pack = path.join(SAMPLES, 'resource_pack');
  assert.ok(existsSync(pack), `${pack} exists`);
  const read = dir => readdirSync(path.join(pack, dir)).filter(f => f.endsWith('.json')).sort()
    .map(f => ({name: `${dir}/${f}`, json: parseLooseJSON(readFileSync(path.join(pack, dir, f), 'utf8').replace(/^﻿/, ''))}));
  const {geometries} = collectGeometries([...read('models').filter(f => f.name.endsWith('mobs.json')), ...read('models/entity')]);
  assert.ok(geometries.size > 100);
  let converted = 0;
  for (const id of geometries.keys()) {
    try { convertGeometry(geometries, id); converted++; }
    catch (error) { assert.ok(error instanceof ShapeError && error.code === 'nothingToDraw', `${id}: ${error.message}`); }
  }
  assert.ok(converted / geometries.size > 0.9, `${converted} of ${geometries.size} shapes convert`);
  const {mobs, context} = readMobShapes({entities: read('entity'), renderControllers: read('render_controllers'), animations: read('animations'), animationControllers: read('animation_controllers'), geometries});
  const failed = mobs.filter(mob => mob.kind === 'mob').filter(mob => { try { mobLook(mob, context); return false; } catch { return true; } });
  assert.deepEqual(failed.map(mob => mob.key), []);
});

test('the mooshroom wears the mushrooms the game draws in code: crossed flat pictures on its back and head, none on a baby', async () => {
  const {mobBlocks, addMobBlocks} = await import('../src/game-art/mob-blocks.mjs');
  assert.deepEqual(mobBlocks('mooshroom', {}).blocks, [{key: 'block/red_mushroom'}]);
  assert.deepEqual(mobBlocks('mooshroom', {'query.variant': 1}).blocks, [{key: 'block/brown_mushroom'}]);
  assert.deepEqual(mobBlocks('mooshroom', {'query.is_baby': 1}), {pieces: [], blocks: []});
  assert.deepEqual(mobBlocks('test_beast', {}), {pieces: [], blocks: []});
  // A made-up body and head, a 64 × 32 texture at twice its density, and a made-up mushroom picture.
  const model = {version: 1, name: 'Test', texture: {w: 64, h: 32}, steps: 8, parts: [
    {id: 'body', name: 'Body', parent: null, pivot: [0, 12, 0], end: [0, 22, 0], cubes: [{origin: [-6, 12, -10], size: [12, 10, 18], uv: [0, 0]}]},
    {id: 'head', name: 'Head', parent: null, pivot: [0, 20, 8], end: [0, 24, 14], cubes: [{origin: [-4, 16, 8], size: [8, 8, 6], uv: [0, 0]}]}]};
  const picture = {width: 128, height: 64, data: new Uint8ClampedArray(128 * 64 * 4).fill(200)};
  const mushroom = {width: 16, height: 16, data: new Uint8ClampedArray(16 * 16 * 4).fill(0)};
  mushroom.data.set([220, 30, 30, 255], (12 * 16 + 8) * 4);
  const worn = mobBlocks('mooshroom', {});
  const dressed = addMobBlocks({model, picture}, {pieces: worn.pieces, pictures: [mushroom]});
  const added = dressed.model.parts.slice(2);
  assert.deepEqual(added.map(part => [part.id, part.parent, part.cubes.length]), [['mushroom1', 'body', 2], ['mushroom2', 'body', 2], ['mushroom3', 'head', 2]]);
  for (const part of added) {
    assert.deepEqual(part.cubes.map(cube => cube.size[2]), [0, 0], 'flat pictures');
    assert.equal(Math.abs(part.cubes[0].rotation[1] - part.cubes[1].rotation[1]), 90, 'crossed at right angles');
    assert.deepEqual(part.cubes[0].uv, {front: {uv: [0, 32], size: [16, 16]}, back: {uv: [16, 32], size: [-16, 16]}});
  }
  assert.ok(added[0].pivot[2] < 0 && added[2].pivot[2] > 8, 'on the back, and on the head in front');
  assert.deepEqual([dressed.model.texture, dressed.picture.width, dressed.picture.height], [{w: 64, h: 48}, 128, 96], 'a row below, at the texture\'s density');
  const at = (x, y) => [...dressed.picture.data.subarray((y * 128 + x) * 4, (y * 128 + x) * 4 + 4)];
  assert.deepEqual(at(16, 64 + 24), [220, 30, 30, 255], 'the mushroom\'s picture, scaled by two');
  assert.equal(addMobBlocks({model, picture}, {pieces: worn.pieces, pictures: [null]}).model, model, 'without its picture nothing is added');
});
