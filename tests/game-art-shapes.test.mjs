import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync, readdirSync, existsSync} from 'node:fs';
import path from 'node:path';
import {collectGeometries, resolveGeometry, convertGeometry, geometryToBoxModel, ShapeError, gamePoint, gameRotation} from '../src/game-art/shapes.mjs';
import {composeRotation, decomposeRotation, boxFaceRects} from '../src/game-art/shapes-space.mjs';
import {evaluate, namesIn, isReference} from '../src/game-art/shapes-molang.mjs';
import {readMobShapes, mobLook, resolveLook, composeLayers, composeLook, alphaIsMask, visible} from '../src/game-art/shapes-catalogue.mjs';

// Every shape here is made up for the tests; nothing comes from the game.
const modern = (identifier, bones, size = [64, 64]) => ({format_version: '1.12.0', 'minecraft:geometry': [{description: {identifier, texture_width: size[0], texture_height: size[1]}, bones}]});
const convert = (file, id, options) => { const {geometries} = collectGeometries([file]); return convertGeometry(geometries, id, options); };
const part = (model, id) => model.parts.find(p => p.id === id);
const near = (actual, expected, message) => actual.forEach((n, i) => assert.ok(Math.abs(n - expected[i]) < 1e-5, `${message ?? ''} ${actual} ≈ ${expected}`));

test('a two-box figure: the front turns from −Z to +Z, rotations change hand, the feet stand on Y = 0', () => {
  const {model, warnings} = convert(modern('geometry.test_figure', [
    {name: 'body', pivot: [0, 4, 0], cubes: [{origin: [-2, 4, -1], size: [4, 6, 2], uv: [0, 0]}]},
    {name: 'head', parent: 'body', pivot: [0, 10, 0], cubes: [{origin: [-2, 10, -3], size: [4, 4, 4], uv: [12, 0], rotation: [10, 20, 30], pivot: [0, 12, -1]}]},
  ], [64, 32]), 'geometry.test_figure');
  assert.deepEqual(warnings, []);
  assert.deepEqual(model.texture, {w: 64, h: 32});
  assert.equal(model.name, 'Test figure');
  assert.deepEqual(model.parts.map(p => [p.id, p.name, p.parent]), [['body', 'Body', null], ['head', 'Head', 'body']]);
  const body = part(model, 'body'), head = part(model, 'head');
  assert.deepEqual(body.cubes[0], {origin: [-2, 0, -1], size: [4, 6, 2], uv: [0, 0]}, 'z from −1..1 stays −1..1; lowest point to Y = 0');
  assert.deepEqual(head.cubes[0].origin, [-2, 6, -1], 'z −3..1 becomes −1..3');
  assert.deepEqual(head.cubes[0].rotation, [10, -20, -30]);
  assert.deepEqual(head.cubes[0].pivot, [0, 8, 1]);
  assert.deepEqual(body.end, [0, 6, 0], 'a body is grabbed at the far end of its longest side');
  // A cube's sides tie, so the head is grabbed at whichever face centre its own rotation carries farthest from the
  // head's pivot.
  const m = composeRotation([10, -20, -30]), centre = [0, 8, 1];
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
  // The inflated leg reaches half a texel below the others, so everything rises by half a texel.
  assert.deepEqual(part(model, 'leftLeg').cubes[0], {origin: [1, 0.5, -1], size: [2, 6, 2], uv: [16, 0], mirror: true});
  const right = part(model, 'rightLeg').cubes[0];
  assert.deepEqual([right.origin, right.size], [[-3.5, 0, -1.5], [3, 7, 3]]);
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
    {name: 'fleece', pivot: [0, 0, 0], cubes: [{origin: [-4, 0, -4], size: [8, 8, 8], uv: [0, 32]}, {origin: [-4, 0, -4], size: [8, 8, 8], uv: [32, 32], inflate: 1.5}]},
  ]), 'geometry.layers');
  assert.deepEqual(model.parts.map(p => p.id), ['head', 'fleece'], 'an overlay bone joins the part under it');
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
  assert.deepEqual(part(model, 'body').pivot, [0, 12, 0]);
  assert.deepEqual(part(model, 'body').end, [0, 24, 0]);
  assert.deepEqual(part(model, 'head').end, [0, 32, 0]);
  assert.deepEqual(part(model, 'rightArm').end, [-6, 12, 0]);
  assert.deepEqual(part(model, 'rightHand'), {id: 'rightHand', name: 'Right hand', parent: 'rightArm', pivot: [-6, 15, -1], end: [-6, 15, -1], node: true, cubes: []});
  assert.equal(part(model, 'leftHand').name, 'Left hand');
  assert.deepEqual(model.parts.map(p => p.name).slice(-2), ['Right leg', 'Left leg']);
  assert.ok(warnings.some(w => w.code === 'rigged' && w.trunk === 'body'));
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
  assert.deepEqual(part(model, 'body').end, [0, 8, 6], 'a body is grabbed at its front end when its ends tie');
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
  assert.deepEqual(warnings.map(w => w.code).sort(), ['badCube', 'missingParent', 'parentLoop']);
  assert.equal(model.parts.length, 3);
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

// The game's own sample pack, when a developer has it: every shape converts and every mob's default look builds.
const SAMPLES = process.env.STYK_GAME_ART_SAMPLES;
test('the game\'s sample pack converts (STYK_GAME_ART_SAMPLES)', {skip: SAMPLES ? false : 'STYK_GAME_ART_SAMPLES is not set: the path of an unpacked Mojang/bedrock-samples release'}, () => {
  const pack = path.join(SAMPLES, 'resource_pack');
  assert.ok(existsSync(pack), `${pack} exists`);
  const strip = text => text.replace(/^\uFEFF/, '').replace(/("(?:\\.|[^"\\])*")|\/\/[^\n]*|\/\*[\s\S]*?\*\//g, (m, s) => s ?? '').replace(/,(\s*[}\]])/g, '$1');
  const read = dir => readdirSync(path.join(pack, dir)).filter(f => f.endsWith('.json')).sort().map(f => ({name: `${dir}/${f}`, json: JSON.parse(strip(readFileSync(path.join(pack, dir, f), 'utf8')))}));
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
