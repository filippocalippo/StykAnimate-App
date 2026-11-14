// Bringing in a build (docs/BUILDS.md): the tag reader, the three formats into one neutral form, their limits and damage,
// block states to blocks, slicing a 3D build into a world and a wall, the pictures and worlds handed to importBlockWorld,
// and one imported on an editor the engine owns. Every build is made by the test (tests/support/builds-fixture.mjs);
// nothing of any game. With STYK_BUILD_SAMPLE naming a real build on this computer, it is read too.
import test from 'node:test';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {gzipSync} from 'node:zlib';
import {LongArray, nbtWrapping, parseNbt, readNbt} from '../src/blocks/nbt.mjs';
import {BUILD_LIMITS, parseBlockState, readStructure} from '../src/blocks/structure-readers.mjs';
import {catalogueKey, mapStates, standInColor, variantOf} from '../src/blocks/structure-blocks.mjs';
import {sliceBuild} from '../src/blocks/structure-slice.mjs';
import {packWorld} from '../src/blocks/structure-world.mjs';
import {readBuildJob} from '../src/blocks/builds-job.mjs';
import {readBuild} from '../src/blocks/builds.mjs';
import {decodeDrawingPNGBytes, drawingPNGBytes} from '../src/drawing-png.mjs';
import {TAG, nbt, writeNbt} from './support/nbt-writer.mjs';
import {COLORS, cave, decode, grid, house, litematic, logsAndSlabs, oldSchematic, runInProcess, sponge, structure, testGameArt} from './support/builds-fixture.mjs';
import {ownedEditorSync} from './support/owned-editor.mjs';

const refused = key => error => { assert.equal(error.messageKey, key, error.message); return true; };
/** The neutral form as text: the state of every cell, so two formats can be compared. */
const states = build => Array.from(build.cells, i => {
  const {name, properties} = build.palette[i];
  const keys = Object.keys(properties).sort();
  return !name || name === 'minecraft:air' ? '' : keys.length ? `${name}[${keys.map(k => `${k}=${properties[k]}`).join(',')}]` : name;
});
const expected = scene => scene.cells.map(i => (i ? parseState(scene.palette[i]) : ''));
const parseState = text => { const {name, properties} = parseBlockState(text); const keys = Object.keys(properties).sort(); return keys.length ? `${name}[${keys.map(k => `${k}=${properties[k]}`).join(',')}]` : name; };
/** A world's cells from its packed bytes: a Map from 'x,y' to the value. */
function unpack(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), n = view.getUint32(4, true), cells = new Map();
  assert.equal(String.fromCharCode(...bytes.subarray(0, 4)), 'SBW1');
  assert.equal(bytes.length, 8 + n * 8196);
  for (let i = 0; i < n; i++) {
    const cx = view.getInt16(8 + i * 4, true), cy = view.getInt16(10 + i * 4, true);
    for (let c = 0; c < 4096; c++) {
      const v = view.getUint16(8 + n * 4 + (i * 4096 + c) * 2, true);
      if (v) cells.set(`${cx * 64 + (c % 64)},${cy * 64 + Math.floor(c / 64)}`, v);
    }
  }
  return cells;
}
const pixel = async (dataUrl, x, y) => { const {width, pixels} = await decodeDrawingPNGBytes(drawingPNGBytes(dataUrl)); return [...pixels.subarray((y * width + x) * 4, (y * width + x) * 4 + 4)]; };

test('the tag reader reads every tag type, gzip, zlib or plain', async () => {
  const value = {
    b: nbt.byte(-5), s: nbt.short(-300), i: nbt.int(70000), l: nbt.long(-1n), f: nbt.float(1.5), d: nbt.double(-2.25),
    ba: nbt.byteArray([1, 255, 0]), str: nbt.string('héllo ✓'), ia: nbt.intArray([-1, 2]), la: nbt.longArray([1n, -2n, 2n ** 40n]),
    list: nbt.list(TAG.list, [nbt.list(TAG.int, [1, 2]), nbt.list(TAG.string, [])]), nested: nbt.compound({deep: nbt.compound({x: nbt.int(1)})}),
    empty: nbt.list(TAG.compound, []),
  };
  for (const wrap of ['gzip', 'zlib', 'plain']) {
    const bytes = writeNbt(value, {name: 'root', wrap});
    assert.equal(nbtWrapping(bytes), wrap);
    const {name, value: v} = await readNbt(bytes);
    assert.equal(name, 'root');
    assert.deepEqual([v.b, v.s, v.i, v.l, v.f, v.d, v.str], [-5, -300, 70000, -1, 1.5, -2.25, 'héllo ✓']);
    assert.deepEqual([...v.ba], [1, 255, 0], 'a byte array is unsigned');
    assert.deepEqual([...v.ia], [-1, 2]);
    assert.ok(v.la instanceof LongArray && v.la.length === 3);
    assert.deepEqual([...v.la.words], [1, 0, 0xfffffffe, 0xffffffff, 0, 256], 'longs as 32-bit halves, low first');
    assert.deepEqual(v.list.map(inner => [...inner]), [[1, 2], []]);
    assert.equal(v.nested.deep.x, 1);
    assert.equal(Object.getPrototypeOf(v), null, 'a compound has no prototype');
  }
});

test('the tag reader reads Java\'s modified UTF-8: NUL in two bytes, a character beyond the first plane in six', () => {
  // A root compound "" holding one string "s": NUL, then U+1F600 as two three-byte surrogates.
  const text = [0xc0, 0x80, 0xed, 0xa0, 0xbd, 0xed, 0xb8, 0x80];
  const bytes = Uint8Array.from([10, 0, 0, 8, 0, 1, 0x73, 0, text.length, ...text, 0]);
  assert.equal(parseNbt(bytes).value.s, '\u0000\u{1f600}');
});

test('the tag reader trusts no length it reads, and keeps to its limits', async () => {
  const root = body => Uint8Array.from([10, 0, 0, ...body, 0]);
  // A list that claims two billion ints, a byte array longer than the file, a string past the end.
  assert.throws(() => parseNbt(root([9, 0, 1, 0x61, 3, 0x7f, 0xff, 0xff, 0xff, 0, 0, 0, 1])), refused('errors.builds.theFileIsDamaged'));
  assert.throws(() => parseNbt(root([7, 0, 1, 0x61, 0x7f, 0xff, 0xff, 0xff, 1, 2])), refused('errors.builds.theFileIsDamaged'));
  assert.throws(() => parseNbt(root([7, 0, 1, 0x61, 0xff, 0xff, 0xff, 0xff])), refused('errors.builds.theFileIsDamaged'), 'a negative length');
  assert.throws(() => parseNbt(Uint8Array.from([10, 0, 9, 0x61])), refused('errors.builds.theFileIsDamaged'));
  assert.throws(() => parseNbt(root([13, 0, 0])), refused('errors.builds.theFileIsDamaged'), 'an unknown tag type');
  // Nesting deeper than the limit, more tags than the limit.
  let deep = nbt.compound({});
  for (let i = 0; i < 20; i++) deep = nbt.compound({c: deep});
  assert.throws(() => parseNbt(writeNbt(deep, {wrap: 'plain'}), {maxDepth: 10}), refused('errors.builds.theFileIsDamaged'));
  assert.throws(() => parseNbt(writeNbt({l: nbt.list(TAG.int, [1, 2, 3, 4])}, {wrap: 'plain'}), {maxTags: 3}), refused('errors.builds.theBuildHasMoreDataThanAllowed'));
  // Unpacking stops at its limit: a small file that unpacks to more.
  const bomb = writeNbt({a: nbt.byteArray(new Uint8Array(2 * 1024 * 1024))}, {wrap: 'gzip'});
  assert.ok(bomb.length < 10 * 1024);
  await assert.rejects(readNbt(bomb, {limits: {maxBytes: 1024 * 1024}}), refused('errors.builds.theBuildUnpacksToMoreThanAllowed'));
  // Damaged wrapping, and bytes that are no tags at all.
  const good = writeNbt({a: nbt.int(1)});
  await assert.rejects(readNbt(good.subarray(0, good.length - 6)), refused('errors.builds.theFileIsDamaged'));
  const flipped = good.slice(); flipped[flipped.length - 8] ^= 0xff;
  await assert.rejects(readNbt(flipped), refused('errors.builds.theFileIsDamaged'), 'a gzip checksum that does not match');
  const lying = good.slice(); new DataView(lying.buffer).setUint32(lying.length - 4, 0xffffffff, true);
  await assert.rejects(readNbt(lying, {limits: {maxBytes: 1024}}), refused('errors.builds.theFileIsDamaged'), 'an unpacked size in the trailer that is false');
  await assert.rejects(readNbt(new TextEncoder().encode('hello world')), refused('errors.builds.thisFileIsNotABuild'));
});

test('every format and version reads into the same neutral form', async () => {
  const scene = house(), want = expected(scene);
  const files = {
    'sponge 1': sponge(scene, {version: 1}), 'sponge 2': sponge(scene, {version: 2, pad: true}), 'sponge 3': sponge(scene, {version: 3, wrap: 'zlib'}),
    structure: structure(scene), 'structure, several palettes, air left out': structure(scene, {palettes: 3, skipAir: true}),
    'litematica 5': litematic([{name: 'all', position: {x: 0, y: 0, z: 0}, size: scene.size, build: scene}], {version: 5}),
  };
  for (const [label, bytes] of Object.entries(files)) {
    const build = await readStructure(bytes);
    assert.deepEqual(build.size, scene.size, label);
    assert.deepEqual(states(build), want, label);
    assert.equal(build.palette[0].name, '', `${label}: index 0 is nothing`);
  }
  assert.equal((await readStructure(files['sponge 3'])).version, 3);
  assert.equal((await readStructure(files['structure, several palettes, air left out'])).palettes, 3);
});

test('Litematica regions are placed in one box, a region drawn the other way included, and packed states cross longs', async () => {
  // Two regions: a 5-state palette packs 3 bits a cell, so values cross from one long into the next.
  const a = grid({x: 3, y: 2, z: 2}, (x, y, z) => ['minecraft:pale_rock', 'minecraft:test_boards', 'minecraft:clear_pane', 'minecraft:glow_lamp'][(x + y + z) % 4]);
  const b = grid({x: 2, y: 1, z: 1}, x => (x ? 'minecraft:test_boards' : null));
  // Region b's size is negative along x: it reaches from x = 5 back to x = 4.
  const file = litematic([{name: 'a', position: {x: 0, y: 0, z: 0}, size: {x: 3, y: 2, z: 2}, build: a}, {name: 'b', position: {x: 5, y: 0, z: 0}, size: {x: -2, y: 1, z: 1}, build: b}], {version: 6});
  const build = await readStructure(file);
  assert.deepEqual(build.size, {x: 6, y: 2, z: 2});
  assert.equal(build.regions, 2);
  const at = (x, y, z) => states(build)[(y * 2 + z) * 6 + x];
  assert.equal(at(2, 1, 1), 'minecraft:pale_rock');
  assert.equal(at(1, 0, 1), 'minecraft:clear_pane');
  assert.equal(at(4, 0, 0), '', 'b\'s air');
  assert.equal(at(5, 0, 0), 'minecraft:test_boards');
  assert.equal(at(3, 0, 0), '', 'between the regions');
});

test('an old numeric schematic, an unknown version and damaged builds are refused with their messages', async () => {
  await assert.rejects(readStructure(oldSchematic()), refused('errors.builds.thisIsAnOldSchematic'));
  await assert.rejects(readStructure(writeNbt({Version: nbt.int(9), Width: nbt.short(1), Height: nbt.short(1), Length: nbt.short(1), Palette: nbt.compound({}), BlockData: nbt.byteArray([0])})), refused('errors.builds.thisVersionOfTheFormatIsNotKnown'));
  await assert.rejects(readStructure(writeNbt({Something: nbt.int(1)})), refused('errors.builds.thisFileIsNotABuild'));
  const biomesOnly = await readStructure(writeNbt({Schematic: nbt.compound({Version: nbt.int(3), Width: nbt.short(2), Height: nbt.short(1), Length: nbt.short(1), Biomes: nbt.compound({})})}));
  assert.deepEqual([...biomesOnly.cells], [0, 0], 'a version 3 schematic without blocks is an empty build');
  const scene = house();
  // Block data shorter than the cells, or naming an id the palette lacks.
  const short = writeNbt({Version: nbt.int(2), Width: nbt.short(9), Height: nbt.short(6), Length: nbt.short(7), Palette: nbt.compound({'minecraft:air': nbt.int(0)}), BlockData: nbt.byteArray([0, 0])});
  await assert.rejects(readStructure(short), refused('errors.builds.theFileIsDamaged'));
  const unknown = writeNbt({Version: nbt.int(2), Width: nbt.short(1), Height: nbt.short(1), Length: nbt.short(1), Palette: nbt.compound({'minecraft:air': nbt.int(0)}), BlockData: nbt.byteArray([5])});
  await assert.rejects(readStructure(unknown), refused('errors.builds.theFileIsDamaged'));
  // A structure block outside its size; packed states too short for the region.
  const outside = writeNbt({size: nbt.list(TAG.int, [1, 1, 1]), palette: nbt.list(TAG.compound, [nbt.compound({Name: nbt.string('minecraft:pale_rock')})]),
    blocks: nbt.list(TAG.compound, [nbt.compound({pos: nbt.list(TAG.int, [0, 3, 0]), state: nbt.int(0)})])});
  await assert.rejects(readStructure(outside), refused('errors.builds.theFileIsDamaged'));
  const region = {Position: nbt.compound({x: nbt.int(0), y: nbt.int(0), z: nbt.int(0)}), Size: nbt.compound({x: nbt.int(8), y: nbt.int(8), z: nbt.int(8)}),
    BlockStatePalette: nbt.list(TAG.compound, [nbt.compound({Name: nbt.string('minecraft:air')})]), BlockStates: nbt.longArray([0n])};
  await assert.rejects(readStructure(writeNbt({Version: nbt.int(6), Regions: nbt.compound({r: nbt.compound(region)})})), refused('errors.builds.theFileIsDamaged'));
  // A truncated file.
  const whole = sponge(scene);
  await assert.rejects(readStructure(whole.subarray(0, whole.length >> 1)), refused('errors.builds.theFileIsDamaged'));
});

test('limits are checked before memory is spent: file size, each side, the cells in all, the kinds of block', async () => {
  const scene = house(), file = sponge(scene);
  await assert.rejects(readStructure(file, {limits: {maxFileBytes: 100}}), refused('errors.builds.theFileIsLargerThanAllowed'));
  // A file that claims 4,000 cubed (64 billion cells) with almost no data: refused on its size, not read.
  const huge = writeNbt({Version: nbt.int(2), Width: nbt.short(4000), Height: nbt.short(4000), Length: nbt.short(4000), Palette: nbt.compound({'minecraft:air': nbt.int(0)}), BlockData: nbt.byteArray([0])});
  await assert.rejects(readStructure(huge), refused('errors.builds.theBuildHasMoreCellsThanAllowed'));
  const wide = writeNbt({Version: nbt.int(2), Width: nbt.short(5000), Height: nbt.short(1), Length: nbt.short(1), Palette: nbt.compound({'minecraft:air': nbt.int(0)}), BlockData: nbt.byteArray([0])});
  await assert.rejects(readStructure(wide), refused('errors.builds.aSideOfTheBuildIsLongerThanAllowed'));
  await assert.rejects(readStructure(file, {limits: {maxPalette: 3}}), refused('errors.builds.theBuildHasMoreKindsOfBlockThanAllowed'));
  await assert.rejects(readStructure(litematic([{name: 'a', position: {x: 0, y: 0, z: 0}, size: {x: 9, y: 6, z: 7}, build: scene}]), {limits: {maxCells: 100}}), refused('errors.builds.theBuildHasMoreCellsThanAllowed'));
  await assert.rejects(readStructure(structure(scene), {limits: {maxSide: 8}}), refused('errors.builds.aSideOfTheBuildIsLongerThanAllowed'));
  assert.equal(BUILD_LIMITS.maxCells, 32 * 1024 * 1024);
});

test('a block state maps to its catalogue key and the variant a flat side view shows', () => {
  const state = text => parseBlockState(text);
  assert.deepEqual(parseBlockState('test_log[axis=x, waterlogged=false]'), {name: 'minecraft:test_log', properties: Object.assign(Object.create(null), {axis: 'x', waterlogged: 'false'})});
  assert.equal(catalogueKey('minecraft:pale_rock'), 'block/pale_rock');
  assert.equal(catalogueKey('somemod:pale_rock'), null);
  // Logs: from the front (depth along z), axis z is an end and axis x lies on its side; from the left, the other way round.
  assert.equal(variantOf(state('test_log[axis=z]'), 'front'), 'end');
  assert.equal(variantOf(state('test_log[axis=x]'), 'front'), 'turned');
  assert.equal(variantOf(state('test_log[axis=x]'), 'left'), 'end');
  assert.equal(variantOf(state('test_log[axis=y]'), 'left'), '');
  assert.equal(variantOf(state('rock_slab[type=bottom]'), 'front'), 'lower-half');
  assert.equal(variantOf(state('rock_slab[type=top]'), 'back'), 'upper-half');
  assert.equal(variantOf(state('rock_slab[type=double]'), 'front'), '');
  // Stairs climb toward their facing: east is right from the front, left from the back; a stair facing the viewer is a full face.
  assert.equal(variantOf(state('rock_stairs[facing=east,half=bottom]'), 'front'), 'steps-right');
  assert.equal(variantOf(state('rock_stairs[facing=east,half=bottom]'), 'back'), 'steps-left');
  assert.equal(variantOf(state('rock_stairs[facing=south,half=top]'), 'left'), 'steps-right-upside-down');
  assert.equal(variantOf(state('rock_stairs[facing=south,half=bottom]'), 'front'), '');
  assert.equal(variantOf(state('oak_trapdoor[half=top,open=false]'), 'front'), 'upper-thin');
  assert.equal(variantOf(state('snow[layers=3]'), 'front'), 'layers-3');
  // Air of every kind is empty; blocks share an entry by id; a stand-in's colour comes from its name.
  const palette = ['', 'minecraft:air', 'minecraft:cave_air', 'minecraft:structure_void', 'minecraft:test_log[axis=x]', 'minecraft:test_log[axis=x,waterlogged=true]', 'othermod:gizmo']
    .map(text => (text ? parseBlockState(text) : {name: '', properties: {}}));
  const {out, blocks} = mapStates(palette, 'front');
  assert.deepEqual([...out], [0, 0, 0, 0, 1, 1, 2]);
  assert.deepEqual(blocks.map(b => b.id), ['block/test_log@turned', 'block/othermod:gizmo']);
  assert.deepEqual(standInColor('minecraft:pale_rock'), standInColor('minecraft:pale_rock'));
  assert.notDeepEqual(standInColor('minecraft:pale_rock'), standInColor('minecraft:test_boards'));
});

/** The slice of `scene` as rows of block ids, top row first ('.' empty). */
async function sliceIds(scene, options, catalogue = new Map()) {
  const build = await readStructure(sponge(scene));
  const mapping = mapStates(build.palette, options.view ?? 'front', catalogue);
  const sliced = await sliceBuild(build, mapping, options);
  const rows = grid => grid && Array.from({length: sliced.height}, (_, r) => Array.from(grid.subarray(r * sliced.width, (r + 1) * sliced.width), v => (v ? mapping.blocks[v - 1].id.replace(/^block\//, '') : '.')));
  return {...sliced, main: rows(sliced.main), wall: rows(sliced.wall)};
}
const catalogueOf = async gameArt => new Map((await gameArt.catalogue()).entries.map(e => [e.key, e]));

test('a house seen from the front shows its front wall, and through its window and door the room behind', async () => {
  const catalogue = await catalogueOf(testGameArt());
  const front = await sliceIds(house(), {view: 'front', slice: {mode: 'nearest'}, wall: true}, catalogue);
  assert.equal(front.width, 9);
  assert.equal(front.height, 5, 'the empty top row is trimmed');
  assert.equal(front.bottom, 0);
  assert.deepEqual(front.main[0], Array(9).fill('pale_rock_slab@lower-half'), 'the roof');
  assert.equal(front.main[2][4], 'clear_pane', 'the window, at row 2 from the ground');
  assert.equal(front.wall[2][4], 'test_boards', 'and the back wall behind it');
  assert.equal(front.main[3][2], 'test_boards', 'through the door: the back wall');
  assert.equal(front.wall[3][2], '.', 'behind a solid block: no wall');
  assert.equal(front.main[4][0], 'pale_rock', 'the floor');
  // Cut through the middle: the side walls, floor and roof, the lamp, and the back wall behind the room's air.
  const cut = await sliceIds(house(), {view: 'front', slice: {mode: 'layer', depth: 3}, wall: true}, catalogue);
  assert.deepEqual(cut.slice, {mode: 'layer', depth: 3});
  assert.equal(cut.main[3][0], 'test_boards');
  assert.equal(cut.main[3][4], '.');
  assert.equal(cut.wall[3][4], 'test_boards');
  assert.equal(cut.main[1][4], 'glow_lamp');
  assert.equal(cut.main[0][4], 'pale_rock_slab@lower-half', 'a slab is see-through');
  assert.equal(cut.wall[0][4], '.', 'and nothing is behind the roof');
});

test('a cave cut through its tunnel shows the rock around it and the back wall behind; from outside, rock', async () => {
  const cut = await sliceIds(cave(), {slice: {mode: 'layer', depth: 2}, wall: true});
  assert.deepEqual(cut.main.map(row => row[5]), ['pale_rock', 'pale_rock', 'pale_rock', '.', '.', '.', 'pale_rock', 'pale_rock']);
  assert.deepEqual(cut.wall.map(row => row[5]), ['.', '.', '.', 'pale_rock', 'pale_rock', 'pale_rock', '.', '.']);
  const outside = await sliceIds(cave(), {slice: {mode: 'nearest'}, wall: true});
  assert.ok(outside.main.flat().every(id => id === 'pale_rock'));
  assert.ok(outside.wall.flat().every(id => id === '.'));
  // From the left the build is 5 columns wide; a depth past the end is the farthest layer.
  const left = await sliceIds(cave(), {view: 'left', slice: {mode: 'layer', depth: 99}});
  assert.equal(left.width, 5);
  assert.deepEqual(left.slice, {mode: 'layer', depth: 11});
});

test('the back view mirrors the front, and the side views turn which logs show an end', async () => {
  const scene = logsAndSlabs();
  const front = await sliceIds(scene, {view: 'front'}), back = await sliceIds(scene, {view: 'back'});
  assert.deepEqual(front.main[0], ['test_log', 'test_log@turned', 'test_log@end', 'pale_rock_slab@lower-half', 'pale_rock_slab@upper-half', 'pale_rock_slab', 'pale_rock_stairs@steps-right', 'pale_rock_stairs@steps-left-upside-down']);
  assert.deepEqual(back.main[0], Array(8).fill('pale_rock'), 'from the back, the rock row is nearest');
  const left = await sliceIds(scene, {view: 'left', slice: {mode: 'layer', depth: 1}});
  assert.deepEqual(left.main[0], ['pale_rock', 'test_log@end'], 'from the left, south is to the right, and the log along x shows its end');
});

test('a build is brought in as packed worlds, its blocks with their pictures, counts and a preview', async () => {
  const gameArt = testGameArt();
  const scene = grid({x: 4, y: 2, z: 1}, (x, y) => (y ? [null, 'minecraft:glow_lamp', 'minecraft:no_picture_block', null][x]
    : ['minecraft:test_log[axis=x]', 'minecraft:test_log[axis=z]', 'minecraft:pale_rock_slab[type=bottom]', 'minecraft:meadow_turf'][x]));
  const phases = new Set();
  const result = await readBuild(sponge(scene, {version: 3}), {gameArt, runJob: runInProcess, left: 10, ground: 20, onProgress: p => phases.add(p.phase)});
  assert.deepEqual([...phases], ['reading', 'unpacking', 'cells', 'slicing', 'pictures', 'packing', 'done']);
  assert.equal(result.format, 'sponge');
  assert.deepEqual([result.width, result.height, result.left, result.ground], [4, 2, 10, 20]);
  assert.deepEqual(result.blocks.map(b => b.id), ['block/test_log@turned', 'block/test_log@end', 'block/pale_rock_slab@lower-half', 'block/meadow_turf', 'block/glow_lamp', 'block/no_picture_block']);
  assert.deepEqual(result.counts, {cells: 6, wallCells: 0, blocks: 6, missing: 1, missingCells: 1});
  assert.deepEqual(result.missing, [{name: 'minecraft:no_picture_block', cells: 1}]);
  assert.deepEqual(gameArt.reads.sort(), ['block/glow_lamp', 'block/meadow_turf', 'block/pale_rock_slab', 'block/test_log', 'block/test_log|top'], 'each picture read once');
  // The world: the lowest row on row 20, the left column at 10; values are the blocks list's, from 1.
  const cells = unpack(result.world);
  assert.deepEqual([...cells].sort(), [['10,20', 1], ['11,20', 2], ['12,20', 3], ['13,20', 4], ['11,19', 5], ['12,19', 6]].map(([k, v]) => [k, v]).sort());
  // The pictures: a turned log, an end from the top picture, a lower half, a tint kept for the renderer, frames stacked downwards.
  const [turned, end, slab, turf, lamp, standIn] = result.blocks;
  assert.deepEqual(await pixel(turned.data_url, 3, 2), COLORS.logLeft, 'the left half of the side is the top once turned');
  assert.deepEqual(await pixel(turned.data_url, 3, 12), COLORS.logRight);
  assert.deepEqual(await pixel(end.data_url, 8, 8), COLORS.logEnd);
  assert.equal((await pixel(slab.data_url, 8, 2))[3], 0, 'the upper half of a lower slab is clear');
  assert.deepEqual(await pixel(slab.data_url, 8, 12), COLORS.slab);
  assert.deepEqual(slab.mean, [...COLORS.slab.slice(0, 3), 128], 'the mean: the colour, and the half it covers');
  assert.equal(turf.tint, '#55aa33');
  assert.deepEqual([lamp.frames, lamp.frametime], [2, 5]);
  const frames = await decodeDrawingPNGBytes(drawingPNGBytes(lamp.data_url));
  assert.deepEqual([frames.width, frames.height], [16, 32]);
  assert.deepEqual(await pixel(lamp.data_url, 4, 20), COLORS.lamp[1], 'the second frame below the first');
  assert.deepEqual(lamp.source, {pack: 'test-pack', key: 'block/glow_lamp', sha256: 'lamp'});
  assert.deepEqual(standIn.source, {key: 'block/no_picture_block', standIn: true});
  assert.deepEqual((await pixel(standIn.data_url, 8, 8)).slice(0, 3), standInColor('minecraft:no_picture_block'));
  // The preview: one pixel a cell, top row first.
  assert.deepEqual([result.preview.width, result.preview.height, result.preview.scale], [4, 2, 1]);
  assert.deepEqual([...result.preview.data.subarray(4, 8)], [...COLORS.lamp[0].slice(0, 3), 255]);
  assert.equal(result.preview.data[3], 0, 'an empty cell is clear');
});

test('without game art every block is a stand-in, coloured by its name, and the shape still reads', async () => {
  const result = await readBuild(sponge(house()), {gameArt: null, runJob: runInProcess, wall: true});
  assert.ok(result.blocks.every(b => b.source.standIn));
  assert.equal(result.counts.missing, 4, 'rock, boards, pane and slab have no picture (the lamp is hidden)');
  const boards = result.blocks.find(b => b.id === 'block/test_boards'), color = standInColor('minecraft:test_boards');
  assert.equal(boards.mean[3], 255);
  assert.ok(boards.mean.slice(0, 3).every((v, i) => Math.abs(v - color[i]) <= 6), 'the mean is near the stand-in colour (its edge is darker)');
  // Without game art nothing is known to be see-through but partial shapes: the pane hides what is behind it.
  assert.equal(result.counts.wallCells, 0);
  assert.ok(result.world);
  assert.equal(result.wall, null, 'an empty wall is no world');
});

test('a preview alone makes no pictures and no world; a cancelled read stops; a file too large is refused before it is read', async () => {
  const gameArt = testGameArt();
  const preview = await readBuild(sponge(house()), {gameArt, runJob: runInProcess, preview: true, wall: true});
  assert.equal(preview.world, null);
  assert.equal(preview.blocks, null);
  assert.deepEqual(gameArt.reads, []);
  assert.equal(preview.counts.wallCells, 1, 'the back wall behind the window');
  assert.deepEqual([preview.preview.width, preview.preview.height], [9, 5]);
  const controller = new AbortController();
  controller.abort();
  await assert.rejects(readBuild(sponge(house()), {gameArt, runJob: runInProcess, signal: controller.signal}), refused('errors.builds.readingTheBuildWasCancelled'));
  const later = new AbortController();
  await assert.rejects(readBuild(sponge(house()), {gameArt, runJob: runInProcess, signal: later.signal, onProgress: p => { if (p.phase === 'slicing') later.abort(); }}), refused('errors.builds.readingTheBuildWasCancelled'));
  let read = false;
  const big = {size: BUILD_LIMITS.maxFileBytes + 1, arrayBuffer: () => { read = true; }};
  await assert.rejects(readBuild(big, {gameArt: null, runJob: runInProcess}), refused('errors.builds.theFileIsLargerThanAllowed'));
  assert.equal(read, false);
});

test('a slice beyond the world\'s edge or larger than a world holds is refused', () => {
  const grid1 = new Uint16Array([1]);
  assert.throws(() => packWorld(grid1, 1, 1, {left: 65536, top: 0}), refused('errors.builds.theSliceReachesBeyondTheWorld'));
  assert.equal(packWorld(new Uint16Array(4), 2, 2), null, 'nothing filled is no world');
  const wide = new Uint16Array(64 * 1025).fill(1);
  assert.throws(() => packWorld(wide, 64 * 1025, 1, {left: -32768}), refused('errors.builds.theSliceIsLargerThanAWorldHolds'));
  // A chunk across negative coordinates: cell (−1, −1) is the last cell of chunk (−1, −1).
  const cells = unpack(packWorld(Uint16Array.of(7, 0, 0, 8), 2, 2, {left: -1, top: -1}));
  assert.deepEqual([...cells], [['-1,-1', 7], ['0,0', 8]]);
});

test('a build brought in through importBlockWorld lands in a block layer as the slice showed it, with its wall, and undoes', async () => {
  const fixture = JSON.parse(readFileSync(new URL('../engine/tests/edit/sheet-movieclip.document.json', import.meta.url), 'utf8'));
  const {editor} = ownedEditorSync({demo: false, layerTimeline: true, propertyChannels: true}, fixture, {recorded: false});
  const result = await readBuild(sponge(house(), {version: 3}), {gameArt: testGameArt(), runJob: runInProcess, wall: true, left: 2, ground: 10});
  const wallLayer = editor.createBlockLayer('Wall', {cell: 32});
  editor.selectSheetLayer(wallLayer.id);
  editor.importBlockWorld({world: result.wall, blocks: result.blocks});
  const layer = editor.createBlockLayer('Build', {cell: 32});
  editor.selectSheetLayer(layer.id);
  const depth = editor._undo.length;
  editor.importBlockWorld({world: result.world, blocks: result.blocks});
  assert.equal(editor._undo.length, depth + 1, 'one entry');
  const palette = editor.report._styk.blockPalette;
  assert.equal(palette.length, result.blocks.length, 'the wall\'s import added the blocks; the second found them by id');
  const worldOf = id => {
    const sheet = editor.report._styk.layerSheet.tracks[id].keys[0];
    const object = editor.report._styk.frameSources[sheet.value.frameId].objects[0];
    return editor.report.figure_types.find(f => f.figure_type_id === object.figure_type_id)._styk.blocks.world;
  };
  const cell = (id, x, y) => {
    const record = editor.report._styk.blockWorlds[worldOf(id)];
    for (let i = 0; i < record.at.length / 2; i++) if (record.at[2 * i] === Math.floor(x / 64) && record.at[2 * i + 1] === Math.floor(y / 64)) return record.cells[i][(y % 64) * 64 + (x % 64)];
    return 0;
  };
  const idAt = (id, x, y) => palette[cell(id, x, y) - 1]?.id ?? null;
  assert.equal(idAt(layer.id, 2, 10), 'block/pale_rock', 'the floor\'s left end on the ground row');
  assert.equal(idAt(layer.id, 6, 8), 'block/clear_pane', 'the window');
  assert.equal(idAt(wallLayer.id, 6, 8), 'block/test_boards', 'the back wall behind it, on the wall layer');
  assert.equal(idAt(layer.id, 2, 6), 'block/pale_rock_slab@lower-half', 'the roof');
  assert.equal(idAt(layer.id, 11, 10), null, 'nothing past the right edge');
  editor.undo();
  assert.equal(cell(layer.id, 2, 10), 0, 'undone in one step');
});

test('a real build reads, when STYK_BUILD_SAMPLE names one', {skip: !process.env.STYK_BUILD_SAMPLE && 'set STYK_BUILD_SAMPLE to a .schem, .nbt or .litematic file on this computer to read it'}, async () => {
  const bytes = new Uint8Array(readFileSync(process.env.STYK_BUILD_SAMPLE));
  const started = performance.now();
  const result = await readBuildJob({source: bytes, wall: true}, {decode});
  console.log(JSON.stringify({ms: Math.round(performance.now() - started), format: result.format, version: result.version, size: result.size,
    slice: [result.width, result.height], counts: result.counts, missing: result.missing.slice(0, 10)}));
  assert.ok(result.world || result.counts.cells === 0);
});

