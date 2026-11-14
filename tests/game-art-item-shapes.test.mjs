import test from 'node:test';
import assert from 'node:assert/strict';
import {itemShape, spriteShape, heldKind, defaultGrip, guessKind, inkBounds, slabsOf, ITEM_MAX_SIDE, ITEM_MAX_SLABS} from '../src/game-art/item-shapes.mjs';

// Every picture here is drawn by the test: a made-up sword running from a handle at the lower left to a blade tip at
// the upper right, a block that is ink all over, a checker and stripes.
function picture(width, height) { return {width, height, data: new Uint8ClampedArray(width * height * 4)}; }
const at = (p, x, y) => [...p.data.subarray((y * p.width + x) * 4, (y * p.width + x) * 4 + 4)];
const set = (p, x, y, rgba) => p.data.set(rgba, (y * p.width + x) * 4);
const HANDLE = [120, 80, 40, 255], BLADE = [200, 200, 220, 255], GUARD = [60, 60, 60, 255];

/** 16 × 16, a clear margin of a texel: a handle from (1, 14) up to (4, 11), a guard across (3, 9) to (6, 12), a blade
 * two texels wide from (5, 10) to its tip at (14, 1). */
function sword() {
  const p = picture(16, 16);
  for (let i = 0; i < 4; i++) set(p, 1 + i, 14 - i, HANDLE);
  for (const [x, y] of [[4, 10], [5, 11], [6, 12], [3, 9]]) set(p, x, y, GUARD);
  for (let i = 0; i < 10; i++) { set(p, 5 + i, 10 - i, BLADE); if (i < 9) set(p, 5 + i, 9 - i, BLADE); }
  return p;
}

function block(side = 16) {
  const p = picture(side, side);
  for (let y = 0; y < side; y++) for (let x = 0; x < side; x++) set(p, x, y, [x * 8, y * 8, 90, 255]);
  return p;
}

test('a tool is held at the lower left end of its handle and its bone runs to its tip', () => {
  const p = sword();
  assert.deepEqual(inkBounds(p), [1, 1, 14, 14]);
  assert.equal(guessKind(p), 'item');
  // The handle's end is (1, 14); a sixteenth of the picture along the diagonal is one texel: (2, 13), its centre.
  assert.deepEqual(defaultGrip(p, 'tool'), [2.5, 13.5]);
  const {model} = itemShape(p, {name: 'Test sword', kind: 'tool'});
  const [item, tip] = model.parts;
  assert.equal(model.inherit, true);
  assert.equal(model.item, true, 'marked an item');
  assert.deepEqual(item.pivot, [0, 0, 0], 'the grip is the origin and the pivot');
  // The farthest texel with ink from the grip is the blade's tip at (14, 1): 12 texels right and 12 up.
  assert.deepEqual(item.end, [12, 12, 0]);
  assert.deepEqual([tip.node, tip.parent, tip.pivot, tip.end], [true, 'item', item.end, item.end]);
  // Every slab is one texel deep, centred on the picture's plane, and lies where its texels are: the box of crop texels
  // (x, y, w, h) runs from the grip's left by x − 1.5 and up from the grip by 13.5 − (1 + y + h).
  for (const cube of item.cubes) {
    assert.deepEqual([cube.origin[2], cube.size[2]], [-0.5, 1]);
    const [x, y, w, h] = [cube.uv.front.uv[0], cube.uv.front.uv[1], cube.size[0], cube.size[1]];
    assert.deepEqual(cube.origin.slice(0, 2), [1 + x - 2.5, 13.5 - (1 + y + h)]);
    assert.deepEqual(cube.uv.front.size, [w, h]);
  }
  // Each column's runs of ink: 14 columns, two of them (the guard's ends) with two runs.
  assert.equal(item.cubes.length, 16);
});

test('a block and any other item are held at the middle of their ink, their bone straight up', () => {
  const {model, texture} = itemShape(block(), {name: 'Test block'});
  const [item] = model.parts;
  assert.equal(guessKind(block()), 'block');
  // Ink in one rectangle is one box.
  assert.equal(item.cubes.length, 1);
  assert.deepEqual(item.cubes[0].origin, [-8, -8, -0.5]);
  assert.deepEqual(item.cubes[0].size, [16, 16, 1]);
  assert.deepEqual(item.end, [0, 8, 0]);
  assert.deepEqual([texture.width, texture.height], [16, 16]);
  // A grip a person chose wins.
  assert.deepEqual(itemShape(block(), {grip: [4, 12]}).model.parts[0].cubes[0].origin, [-4, -4, -0.5]);
});

test('each slab shows its own texels: its piece in front, mirrored behind, the texels at each of its edges', () => {
  const p = sword();
  const {model, texture} = itemShape(p, {kind: 'tool'});
  // The texture is the picture cropped to its ink: texel (x, y) of it is (x + 1, y + 1) of the picture.
  assert.deepEqual([texture.width, texture.height], [14, 14]);
  assert.deepEqual(model.texture, {w: 14, h: 14});
  for (let y = 0; y < 14; y++) for (let x = 0; x < 14; x++) assert.deepEqual(at(texture, x, y), at(p, x + 1, y + 1));
  const covered = new Set();
  for (const {uv} of model.parts[0].cubes) {
    const [[x, y], [w, h]] = [uv.front.uv, uv.front.size];
    assert.deepEqual(uv.back, {uv: [x + w, y], size: [-w, h]}, 'seen from behind the picture is mirrored');
    assert.deepEqual(uv.right, {uv: [x, y], size: [1, h]}, "the right edge (the picture's left) shows the slab's first column");
    assert.deepEqual(uv.left, {uv: [x + w - 1, y], size: [1, h]});
    assert.deepEqual(uv.top, {uv: [x, y], size: [w, 1]});
    assert.deepEqual(uv.bottom, {uv: [x, y + h - 1], size: [w, 1]});
    // A slab of one column holds only texels with ink, and no texel is in two slabs.
    for (let ty = y; ty < y + h; ty++) for (let tx = x; tx < x + w; tx++) {
      assert.ok(!covered.has(`${tx},${ty}`));
      covered.add(`${tx},${ty}`);
      if (w === 1) assert.notEqual(at(texture, tx, ty)[3], 0, `${tx}, ${ty}`);
    }
  }
  // Every texel with ink is in a slab: edge-on, every row with ink shows its outline, one texel wide.
  for (let y = 0; y < 14; y++) for (let x = 0; x < 14; x++) if (at(texture, x, y)[3]) assert.ok(covered.has(`${x},${y}`), `${x}, ${y}`);
});

test('a picture of many runs is cut into wider bands, within the limit of cubes in a part', () => {
  // A checker has a run for every other texel of each column: 8 × 16, too many; in bands of two columns every row has ink.
  const checker = picture(16, 16);
  for (let y = 0; y < 16; y++) for (let x = 0; x < 16; x++) if ((x + y) % 2 === 0) set(checker, x, y, BLADE);
  assert.deepEqual(slabsOf(checker, inkBounds(checker)), [[0, 0, 16, 16]]);
  // Stripes of rows with gaps, in alternate columns: 64 runs in column bands of one stay as they are.
  const stripes = picture(16, 16);
  for (let y = 0; y < 16; y += 2) for (let x = 0; x < 16; x += 2) set(stripes, x, y, BLADE);
  const slabs = slabsOf(stripes, inkBounds(stripes));
  assert.equal(slabs.length, ITEM_MAX_SLABS);
  assert.ok(slabs.every(([, , w, h]) => w === 1 && h === 1));
});

test('a picture without ink, too large or of an unknown kind is refused', () => {
  assert.throws(() => itemShape(picture(16, 16)), /no ink/);
  assert.throws(() => itemShape(picture(ITEM_MAX_SIDE + 1, 1)), /at most/);
  assert.throws(() => itemShape(sword(), {kind: 'weapon'}), /Unknown item kind/);
  assert.throws(() => itemShape({width: 2, height: 2, data: new Uint8ClampedArray(3)}), /RGBA/);
});

test('an entry is held as a block, a tool when its id names one, or another item; a flat picture stands on its lower edge', () => {
  assert.deepEqual([{kind: 'block', id: 'ruby_block'}, {kind: 'item', id: 'ruby_sword'}, {kind: 'item', id: 'ruby_pickaxe'}, {kind: 'item', id: 'carrot_on_a_stick'},
    {kind: 'item', id: 'ruby_axe_head'}, {kind: 'item', id: 'bone_meal'}, {kind: 'item', id: 'apple'}].map(heldKind),
  ['block', 'tool', 'tool', 'tool', 'item', 'item', 'item']);
  const flat = picture(9, 5);
  set(flat, 0, 0, BLADE);
  const {model, texture} = spriteShape(flat, {name: 'Heart'});
  assert.deepEqual(model.parts, [{id: 'picture', name: 'Heart', parent: null, pivot: [0, 0, 0], end: [0, 5, 0],
    cubes: [{origin: [-4.5, 0, 0], size: [9, 5, 0], uv: {front: {uv: [0, 0], size: [9, 5]}, back: {uv: [9, 0], size: [-9, 5]}}}]}]);
  assert.equal(model.item ?? model.inherit ?? false, false, 'not an item: it does not take a holder\'s orientation');
  assert.deepEqual([texture.width, texture.height, at(texture, 0, 0)], [9, 5, BLADE], 'the whole picture, margins kept');
  assert.throws(() => spriteShape(picture(ITEM_MAX_SIDE + 1, 1)), /at most/);
});
