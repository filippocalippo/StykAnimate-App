// The rig pass (src/game-art/shapes-rig.mjs; docs/BLOCKS.md, "A model made for posing"): every converted shape is a rig a person
// poses without thinking. Each test states the rules it proves on a shape the test makes up, laid out as the game keeps its own
// (nothing here comes from the game): one trunk at the origin, the centre of weight; no part without boxes but nodes; what hangs
// from what; where the joints are; every end at least a texel from its pivot; `facing`; and the rest pose unchanged, every box
// corner where the game's own placement puts it, to a thousandth of a texel, after the one shift of the origin.
import test from 'node:test';
import assert from 'node:assert/strict';
import {collectGeometries, convertGeometry, gamePoint, gameRotation} from '../src/game-art/shapes.mjs';
import {composeRotation, applyRotation} from '../src/game-art/shapes-space.mjs';
import {restCorners} from '../src/game-art/shapes-rig.mjs';
import {playerShape, PLAYER_ARMS} from '../src/game-art/player-shapes.mjs';

const geometry = (identifier, bones) => ({format_version: '1.12.0', 'minecraft:geometry': [{description: {identifier, texture_width: 64, texture_height: 64}, bones}]});
const convert = file => convertGeometry(collectGeometries([file]).geometries, file['minecraft:geometry'][0].description.identifier);
const cube = (origin, size, extra = {}) => ({origin, size, uv: [0, 0], ...extra});
const part = (model, id) => model.parts.find(entry => entry.id === id);
const close = (actual, expected, message) => assert.ok(actual.every((n, i) => Math.abs(n - expected[i]) < 1e-6), `${message}: ${actual} ≈ ${expected}`);

/** Every box corner of a geometry as the game places it at rest (each bone turned about its pivot, then its parents about theirs, a
 * cube by its own rotation first; `bind_pose_rotation` turns a bone's own cubes about its pivot), in the model's space. Worked out
 * here on its own, from the file, not through the reader. */
function gameCorners(file) {
  const bones = file['minecraft:geometry'][0].bones, byName = new Map(bones.map(bone => [bone.name, bone]));
  const turn = (rotation, about, point) => applyRotation(composeRotation(gameRotation(rotation)), point.map((n, i) => n - about[i])).map((n, i) => n + about[i]);
  const placeUp = (bone, point) => {
    for (let at = bone; at; at = at.parent ? byName.get(at.parent) : null) if (at.rotation) point = turn(at.rotation, gamePoint(at.pivot), point);
    return point;
  };
  const out = [];
  for (const bone of bones) for (const raw of bone.cubes ?? []) {
    const [x, y, z] = raw.origin, [w, h, d] = raw.size;
    for (let i = 0; i < 8; i++) {
      let point = gamePoint([x + (i & 1 ? w : 0), y + (i & 2 ? h : 0), z + (i & 4 ? d : 0)]);
      if (raw.rotation) point = turn(raw.rotation, gamePoint(raw.pivot ?? [x + w / 2, y + h / 2, z + d / 2]), point);
      if (bone.bind_pose_rotation) point = turn(bone.bind_pose_rotation, gamePoint(bone.pivot), point);
      out.push(placeUp(bone, point));
    }
  }
  return out;
}
const sorted = points => [...points].sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
/** The rest pose did not move: the model's corners at rest are the game's, every one, moved by `shift` (the old place of the origin),
 * each matched to a corner of the game's within a thousandth of a texel. */
function restUnchanged(file, model, shift) {
  const before = gameCorners(file), after = [...restCorners(model).values()].flat().map(point => point.map((n, i) => n + shift[i]));
  assert.equal(after.length, before.length, 'every box is still there');
  const left = [...before];
  for (const point of after) {
    const at = left.findIndex(other => other.every((n, k) => Math.abs(n - point[k]) <= 1e-3));
    assert.ok(at >= 0, `corner ${point} is one of the game's`);
    left.splice(at, 1);
  }
}
/** One trunk at the origin: the one root part with boxes whose pivot is exactly the origin, which is also the root part that carries
 * the others (or the only one): what the interface takes for the body (src/blocks/box-turn.mjs `trunkOf`, part-handles.mjs `isTrunk`).
 * No other part turns at the origin; no part without boxes but a node; every end at least a texel from its pivot. */
function rigRules(model) {
  const roots = model.parts.filter(entry => !entry.parent && !entry.node);
  const atOrigin = roots.filter(entry => entry.cubes.length && entry.pivot.every(n => n === 0));
  assert.equal(atOrigin.length, 1, 'one root part with boxes at the origin');
  const carrier = roots.find(root => model.parts.some(entry => entry.parent === root.id)) ?? (roots.length === 1 ? roots[0] : null);
  assert.equal(carrier?.id, atOrigin[0].id, 'the trunk at the origin is the root part that carries the others');
  assert.equal(model.parts[0].id, atOrigin[0].id, 'the trunk comes first');
  const placed = restCorners(model);
  for (const entry of model.parts) {
    if (entry.node) { assert.deepEqual(entry.cubes, [], `${entry.id} is a node`); continue; }
    assert.ok(entry.cubes.length > 0, `${entry.id} has boxes`);
    assert.ok(Math.hypot(...entry.end.map((n, i) => n - entry.pivot[i])) >= 1 - 1e-9, `${entry.id}'s end is at least a texel from its pivot`);
    assert.ok(placed.get(entry.id).length > 0);
  }
  return atOrigin[0];
}

test('a flat humanoid: the body is the trunk at the hips, carrying head and arms; the legs hang from the hips', () => {
  // The game's way: every part loose beside the body, a waist without boxes, the body turning about its neck.
  const file = geometry('geometry.rig_humanoid', [
    {name: 'waist', pivot: [0, 12, 0]},
    {name: 'body', parent: 'waist', pivot: [0, 24, 0], cubes: [cube([-4, 12, -2], [8, 12, 4])]},
    {name: 'head', pivot: [0, 24, 0], cubes: [cube([-4, 24, -4], [8, 8, 8]), cube([-1, 26, -6], [2, 4, 2])]},
    {name: 'nose', parent: 'head', pivot: [0, 26, -4], cubes: [cube([-1, 24, -6], [2, 2, 2])]},
    {name: 'rightArm', pivot: [-5, 22, 0], cubes: [cube([-8, 12, -2], [4, 12, 4])]},
    {name: 'leftArm', pivot: [5, 22, 0], cubes: [cube([4, 12, -2], [4, 12, 4])]},
    {name: 'rightLeg', parent: 'waist', pivot: [-2, 12, 0], cubes: [cube([-4, 0, -2], [4, 12, 4])]},
    {name: 'leftLeg', parent: 'waist', pivot: [2, 12, 0], cubes: [cube([0, 0, -2], [4, 12, 4])]},
  ]);
  const {model, warnings} = convert(file);
  const trunk = rigRules(model);
  assert.equal(trunk.id, 'body');
  assert.deepEqual(model.parts.map(entry => [entry.id, entry.parent]), [['body', null], ['head', 'body'], ['rightArm', 'body'], ['leftArm', 'body'], ['rightLeg', null], ['leftLeg', null]],
    'no waist (it had no boxes); head and arms hang from the body, the legs from the root so the figure bends at the waist');
  assert.deepEqual([trunk.pivot, trunk.end], [[0, 0, 0], [0, 12, 0]], 'the body turns about the middle of its lower face, the hips, and is grabbed at its top');
  assert.deepEqual([part(model, 'head').pivot, part(model, 'head').end], [[0, 12, 0], [0, 20, 0]], 'the head turns at the neck and is grabbed at its top');
  assert.deepEqual([part(model, 'rightArm').pivot, part(model, 'rightArm').end], [[-5, 10, 0], [-6, 0, 0]], 'an arm at its shoulder, where the game turns it');
  assert.deepEqual([part(model, 'rightLeg').pivot, part(model, 'rightLeg').end], [[-2, 0, 0], [-2, -12, 0]], 'a leg at the hip, grabbed at its foot');
  assert.equal(part(model, 'head').cubes.length, 3, 'the nose is a box of the head (it never moves by itself)');
  assert.deepEqual(warnings.filter(w => w.code === 'merged'), [{code: 'merged', bone: 'nose', into: 'head'}]);
  assert.equal(model.facing, undefined, 'an upright figure is first seen from the front');
  restUnchanged(file, model, [0, 12, 0]);
});

test('a flat four-legged animal with a turned body: the body is the trunk at its middle, carrying head and legs, seen from the side', () => {
  // The game's old way: a body box standing on end, laid down by a quarter turn of the bone's own boxes; everything beside it.
  const leg = (name, x, z) => ({name, pivot: [x, 6, z], cubes: [cube([x - 2, 0, z - 2], [4, 6, 4])]});
  const file = geometry('geometry.rig_quadruped', [
    {name: 'body', pivot: [0, 10, 0], bind_pose_rotation: [90, 0, 0], cubes: [cube([-5, 2, -4], [10, 16, 8])]},
    {name: 'head', pivot: [0, 12, -8], cubes: [cube([-4, 8, -16], [8, 8, 8])]},
    leg('leg0', -3, 7), leg('leg1', 3, 7), leg('leg2', -3, -5), leg('leg3', 3, -5),
  ]);
  const {model} = convert(file);
  const trunk = rigRules(model);
  assert.equal(trunk.id, 'body');
  assert.deepEqual(model.parts.filter(entry => entry.id !== 'body').map(entry => entry.parent), ['body', 'body', 'body', 'body', 'body'], 'head and all four legs hang from the body');
  // The body lies along Z from −8 to 8 and from Y 6 to 14 (game): its middle, Y 10, is the origin.
  close(trunk.end, [0, 0, 8], 'the body is grabbed at the face its head is on, its front');
  close(part(model, 'head').pivot, [0, 2, 8], 'the head turns where it meets the body, at the game\'s neck on its back face');
  close(part(model, 'head').end, [0, 2, 16], 'and is grabbed at its snout');
  close(part(model, 'leg2').pivot, [-3, -4, 5], 'a leg turns at its top, under the body');
  close(part(model, 'leg2').end, [-3, -10, 5], 'and is grabbed at its foot');
  assert.equal(model.facing, 90, 'a long animal is first seen from its side');
  restUnchanged(file, model, [0, 10, 0]);
});

test('parts without boxes are left out, with and without a rest of their own, and what hung from them keeps its place', () => {
  // A root turning everything about a point on the ground, and a carrier with no rest between it and the head.
  const file = geometry('geometry.rig_carriers', [
    {name: 'root', pivot: [0, 0, 0], rotation: [0, 0, 10]},
    {name: 'carrier', parent: 'root', pivot: [0, 10, 0]},
    {name: 'body', parent: 'root', pivot: [0, 0, 0], cubes: [cube([-3, 4, -6], [6, 6, 12])]},
    {name: 'head', parent: 'carrier', pivot: [0, 10, -6], cubes: [cube([-2, 8, -10], [4, 4, 4])]},
    {name: 'tail', parent: 'root', pivot: [0, 9, 6], rotation: [-30, 0, 0], cubes: [cube([-0.5, 3, 6], [1, 6, 1])]},
  ]);
  const {model} = convert(file);
  const trunk = rigRules(model);
  assert.deepEqual(model.parts.map(entry => [entry.id, entry.parent]), [['body', null], ['head', 'body'], ['tail', 'body']], 'no root, no carrier');
  assert.ok(model.parts.every(entry => entry.cubes.length), 'every part has boxes');
  // The root's tenth of a turn is carried into the parts: the head keeps the root's rest, the body's boxes hold it (the trunk
  // stands in the figure's frame), the tail keeps both.
  assert.equal(trunk.rest, undefined, 'the trunk stands in the figure\'s frame');
  assert.ok(trunk.cubes[0].rotation && Math.abs(trunk.cubes[0].rotation[2] + 10) < 1e-6, 'its box holds the root\'s turn');
  assert.ok(Math.abs(part(model, 'head').rest[2] + 10) < 1e-6, 'the head keeps it as its rest');
  const before = sorted(gameCorners(file)), lowest = before.reduce((a, b) => a[1] < b[1] ? a : b);
  const after = sorted([...restCorners(model).values()].flat()), lowestAfter = after.reduce((a, b) => a[1] < b[1] ? a : b);
  restUnchanged(file, model, lowest.map((n, i) => n - lowestAfter[i]));
});

test('a decoration with a rest of its own becomes a box of the part it sits on, turned as it was', () => {
  const file = geometry('geometry.rig_decoration', [
    {name: 'body', pivot: [0, 4, 0], cubes: [cube([-3, 4, -6], [6, 6, 12])]},
    {name: 'head', parent: 'body', pivot: [0, 8, -6], cubes: [cube([-3, 6, -12], [6, 6, 6])]},
    {name: 'comb', parent: 'head', pivot: [0, 12, -9], rotation: [0, 0, 20], cubes: [cube([-0.5, 12, -11], [1, 3, 4])]},
    {name: 'jaw', parent: 'head', pivot: [0, 6, -7], cubes: [cube([-2, 5, -12], [4, 1, 5])]},
  ]);
  const {model, warnings} = convert(file);
  rigRules(model);
  assert.deepEqual(model.parts.map(entry => entry.id), ['body', 'head', 'jaw'], 'a comb never moves by itself: no handle; a jaw is posed and stays a part');
  const comb = part(model, 'head').cubes[1];
  assert.deepEqual(comb.rotation.map(n => Math.round(n * 1e6) / 1e6 + 0), [0, 0, -20], 'the comb\'s rest is its box\'s own rotation now');
  assert.deepEqual(warnings.filter(w => w.code === 'merged'), [{code: 'merged', bone: 'comb', into: 'head'}]);
  const before = sorted(gameCorners(file)), after = sorted([...restCorners(model).values()].flat());
  restUnchanged(file, model, before[0].map((n, i) => n - after[0][i]));
});

test('a creature with hanging tentacles: nothing stands below it, so its origin is its body\'s middle and the tentacles hang from it', () => {
  const tentacle = (name, x, z, tilt) => ({name, parent: 'body', pivot: [x, 12, z], rotation: [tilt, 0, 0], cubes: [cube([x - 1, 0, z - 1], [2, 12, 2])]});
  const file = geometry('geometry.rig_tentacles', [
    {name: 'body', pivot: [0, 20, 0], cubes: [cube([-6, 12, -6], [12, 16, 12])]},
    tentacle('tentacle1', -4, -4, 10), tentacle('tentacle2', 4, -4, 10), tentacle('tentacle3', -4, 4, -10), tentacle('tentacle4', 4, 4, -10),
  ]);
  const {model} = convert(file);
  const trunk = rigRules(model);
  assert.deepEqual(model.parts.slice(1).map(entry => entry.parent), ['body', 'body', 'body', 'body'], 'tentacles are not legs: they hang from the body');
  assert.deepEqual([trunk.pivot, trunk.end], [[0, 0, 0], [0, 8, 0]], 'the origin is the body\'s middle; it is grabbed at its top (it has no head)');
  close(part(model, 'tentacle1').pivot, [-4, -8, 4], 'a tentacle turns where it meets the body, at its top');
  assert.ok(part(model, 'tentacle1').end[1] < -15, 'and is grabbed at its tip');
  assert.equal(model.facing, undefined, 'not a long animal');
  restUnchanged(file, model, [0, 20, 0]);
});

test('the player shapes are rigs too: the body at the hips is the trunk the interface takes', () => {
  for (const arms of PLAYER_ARMS) {
    const trunk = rigRules(playerShape(arms));
    assert.equal(trunk.id, 'body', arms);
  }
});
