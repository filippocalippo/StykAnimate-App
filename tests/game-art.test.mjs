import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {extractGameArt} from '../src/game-art/extract.mjs';
import {categorize, displayName, parseLooseJSON} from '../src/game-art/catalog.mjs';
import {normalizeAnimation} from '../src/game-art/build.mjs';
import {decodeTGA} from '../src/game-art/tga.mjs';
import {decodeDrawingPNGBytes} from '../src/drawing-png.mjs';
import english from '../src/locales/en.mjs';
import {buildZip, rgbaPNG, writeTGA} from './support/zip-fixture.mjs';
import {COLORS, SKIN_COLORS, bedrockPack, javaGame, javaGameFiles, javaPack} from './support/game-art-fixture.mjs';

// Node has no browser decoder: the tests' own pictures are 8-bit RGBA, which the app's PNG reader takes. The browser
// test (tests/game-art.browser.mjs) runs the worker with the browser's decoder on indexed, grey and 16-bit pictures.
const decode = async (bytes, name) => {
  if (/\.tga$/i.test(name)) return decodeTGA(bytes);
  const {width, height, pixels} = await decodeDrawingPNGBytes(bytes);
  return {width, height, data: pixels};
};
const extract = (job, options = {}) => extractGameArt(job, {decode, ...options});
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const pixel = async (pictures, sha, x = 0, y = 0) => {
  const {width, pixels} = await decodeDrawingPNGBytes(pictures.get(sha));
  return [...pixels.subarray((y * width + x) * 4, (y * width + x) * 4 + 4)];
};
const failsWith = (promise, code) => assert.rejects(promise, error => {
  assert.equal(error.code, code, error.message);
  assert.ok(Object.hasOwn(english, error.messageKey));
  return true;
});

test('a client archive becomes a catalogue of blocks, items, sprites and one atlas', async () => {
  const progress = [];
  const game = javaGame();
  const {catalogue, pictures} = await extract({source: new Blob([game]), expect: 'game'}, {onProgress: p => progress.push(p.phase)});
  const entry = key => catalogue.entries.find(e => e.key === key);
  // The source is named by the SHA-256 of its bytes, which the store records for the pack.
  assert.deepEqual(catalogue.source, {edition: 'java', kind: 'game', version: 'test-1', packFormat: 1, bytes: game.length, entries: catalogue.source.entries, sha256: sha256(game)});
  assert.deepEqual(catalogue.tints, {grass: '#64c832', foliage: '#1e8c1e', water: '#3f76e4'}, 'tints come from the colour maps');
  assert.deepEqual(new Set(progress), new Set(['reading', 'blocks', 'items', 'interface', 'atlas', 'done']));

  const stone = entry('block/glimmer_stone');
  assert.deepEqual({name: stone.name, category: stone.category, kind: stone.kind, size: [stone.width, stone.height], transparency: stone.transparency, mean: stone.mean, top: stone.top},
    {name: 'Glimmer Stone', category: 'Stone', kind: 'block', size: [16, 16], transparency: 'opaque', mean: '#80808c', top: undefined});
  assert.deepEqual(await pixel(pictures, stone.picture), COLORS.stone);

  // Side: dirt with the tinted overlay composed in; top: grey, tinted when drawn.
  const grass = entry('block/meadow_grass_block');
  assert.equal(grass.category, 'Natural');
  assert.deepEqual(grass.tint, {map: 'grass', color: '#64c832', baked: true});
  assert.deepEqual(await pixel(pictures, grass.picture, 3, 2), [78, 157, 39, 255], 'the overlay is tinted where it covers the side');
  assert.deepEqual(await pixel(pictures, grass.picture, 3, 12), COLORS.dirtSide);
  assert.deepEqual(grass.top.tint, {map: 'grass', color: '#64c832'});
  assert.deepEqual(await pixel(pictures, grass.top.picture), COLORS.grassGrey);

  const log = entry('block/amber_log');
  assert.deepEqual(await pixel(pictures, log.picture), COLORS.logSide, 'the upright state shows the bark');
  assert.deepEqual(await pixel(pictures, log.top.picture), COLORS.logEnd);
  assert.deepEqual(await pixel(pictures, entry('block/ember_furnace').picture), COLORS.furnaceFront, 'the state facing the viewer shows its front');

  const slime = entry('block/glow_slime');
  assert.deepEqual({frames: slime.frames, frametime: slime.frametime, order: slime.order, times: slime.times, interpolate: slime.interpolate, height: slime.height},
    {frames: 3, frametime: 4, order: [2, 0, 1], times: [4, 4, 8], interpolate: true, height: 16}, 'a frame outside the strip is dropped');
  assert.equal(slime.category, 'Building');
  assert.deepEqual(catalogue.unplaced, ['block/glow_slime'], 'what no rule placed is listed');

  const water = entry('block/water');
  assert.deepEqual({category: water.category, frames: water.frames, tint: water.tint, transparency: water.transparency, approximate: water.approximate},
    {category: 'Liquids', frames: 2, tint: {map: 'water', color: '#3f76e4'}, transparency: 'translucent', approximate: undefined});
  assert.equal(entry('block/crate_chest').approximate, true);
  assert.deepEqual(await pixel(pictures, entry('block/thin_glass_pane').picture), COLORS.glass, 'a pane shows its flat picture');
  assert.deepEqual(entry('block/fancy_leaves').tint, {map: 'foliage', color: '#1e8c1e'});
  assert.equal(entry('block/fancy_leaves').transparency, 'cutout');
  assert.equal(entry('block/air'), undefined);

  assert.deepEqual(['item/ruby_sword', 'item/apple_pie'].map(key => [entry(key).category, entry(key).transparency]), [['Weapons', 'cutout'], ['Food', 'opaque']]);
  assert.deepEqual(await pixel(pictures, entry('item/apple_pie').picture), COLORS.pie, 'a selection shows its fallback model');
  assert.equal(entry('item/glimmer_stone'), undefined, 'an item drawn as a block is the block');
  assert.deepEqual([entry('ui/heart_full').width, entry('ui/hotbar').width, entry('ui/heart_full').category], [9, 182, 'Interface']);
  assert.equal(entry('effect/destroy_stage_0').kind, 'effect');

  // Listing order: kind, then category, then name.
  const kinds = catalogue.entries.map(e => e.kind);
  assert.deepEqual(kinds, [...kinds].sort((a, b) => ['block', 'item', 'ui', 'effect'].indexOf(a) - ['block', 'item', 'ui', 'effect'].indexOf(b)));
  assert.deepEqual(catalogue.counts, {block: 9, item: 3, ui: 2, effect: 1, skin: 0, animated: 2, tinted: 3, approximate: 1, guessed: 0, pictures: pictures.size, pictureBytes: [...pictures.values()].reduce((n, b) => n + b.length, 0)});

  // Every picture is a plain RGBA PNG named by its SHA-256.
  for (const [sha, bytes] of pictures) {
    assert.equal(createHash('sha256').update(bytes).digest('hex'), sha);
    assert.equal(bytes[25], 6, 'colour type RGBA');
  }
  // The atlas: one 16 px cell per block and item, in listing order; animated ones show their first frame, tinted
  // ones their tint.
  const {atlas} = catalogue;
  assert.deepEqual({cell: atlas.cell, columns: atlas.columns, count: atlas.count, width: atlas.width, height: atlas.height}, {cell: 16, columns: 64, count: 12, width: 1024, height: 16});
  const cells = catalogue.entries.filter(e => e.atlas !== undefined);
  assert.deepEqual(cells.map(e => e.atlas), cells.map((_, i) => i));
  assert.ok(cells.every(e => e.kind === 'block' || e.kind === 'item'));
  assert.deepEqual(await pixel(pictures, atlas.picture, slime.atlas * 16, 0), COLORS.frames[2]);
  assert.deepEqual(await pixel(pictures, atlas.picture, entry('block/meadow_grass_block').atlas * 16 + 1, 12), COLORS.dirtSide);
});

test('older versions keep the interface on shared sheets, cut by position', async () => {
  const {catalogue, pictures} = await extract({source: javaGame({sheets: true})});
  const heart = catalogue.entries.find(e => e.key === 'ui/heart_full'), hotbar = catalogue.entries.find(e => e.key === 'ui/hotbar');
  assert.deepEqual([heart.width, heart.height, hotbar.width, hotbar.height], [9, 9, 182, 22]);
  assert.deepEqual(await pixel(pictures, heart.picture, 4, 4), COLORS.heart);
  assert.deepEqual(await pixel(pictures, hotbar.picture, 100, 10), COLORS.hotbar);
});

test("the game's own player skins are listed by name, each with its arm widths; an older version's one skin too", async () => {
  const {catalogue, pictures} = await extract({source: javaGame({skins: true}), expect: 'game'});
  const skins = catalogue.entries.filter(e => e.kind === 'skin');
  assert.deepEqual(skins.map(e => [e.key, e.name, e.arms, Boolean(e.slim)]), [['skin/kit', 'Kit', 'slim', false], ['skin/rowan', 'Rowan', 'classic', false], ['skin/steve', 'Steve', 'classic', true]],
    'one entry a name, after every other kind; a picture that is not a skin is left out');
  assert.equal(catalogue.entries.at(-1).kind, 'skin');
  const steve = skins.find(e => e.id === 'steve');
  assert.deepEqual([steve.width, steve.height, steve.category, catalogue.counts.skin], [64, 64, 'Skins', 3]);
  assert.deepEqual(await pixel(pictures, steve.picture, 8, 8), SKIN_COLORS.steve);
  assert.deepEqual(await pixel(pictures, steve.slim.picture, 8, 8), SKIN_COLORS.steveSlim);
  assert.equal(steve.atlas, undefined, 'skins take no atlas cell');
  // Before the game kept a folder of skins, it had one.
  const older = javaGameFiles().concat({name: 'assets/minecraft/textures/entity/steve.png', data: rgbaPNG(64, 32, () => SKIN_COLORS.rowan)});
  const old = (await extract({source: buildZip(older), expect: 'game'})).catalogue.entries.filter(e => e.kind === 'skin');
  assert.deepEqual(old.map(e => [e.key, e.arms, e.width, e.height]), [['skin/steve', 'classic', 64, 32]]);
});

test('a resource pack read over its game lists what it changes under the game\'s keys', async () => {
  const pack = javaPack(), {catalogue, pictures} = await extract({source: pack, base: new Blob([javaGame({skins: true})]), expect: 'pack'});
  assert.deepEqual(catalogue.source, {edition: 'java', kind: 'pack', packFormat: 46, base: 'test-1', version: undefined, bytes: catalogue.source.bytes, entries: 5, sha256: sha256(pack)});
  assert.deepEqual(catalogue.entries.map(e => e.key), ['block/glimmer_stone', 'item/ruby_sword']);
  assert.deepEqual(await pixel(pictures, catalogue.entries[0].picture), COLORS.packStone);
  assert.ok(catalogue.skipped.unchanged > 0);

  const alone = await extract({source: javaPack(), expect: 'pack'});
  assert.deepEqual(alone.catalogue.entries.map(e => [e.key, e.guessed, Boolean(e.top)]),
    [['block/cobalt_rock', true, true], ['block/glimmer_stone', true, false], ['item/ruby_sword', true, false]], 'read alone, pictures are mapped by file name');
});

test('a Bedrock pack maps onto the same keys, with flipbooks and TGA pictures', async () => {
  const pack = bedrockPack(), {catalogue, pictures} = await extract({source: pack, expect: 'pack'});
  const entry = key => catalogue.entries.find(e => e.key === key);
  assert.deepEqual(catalogue.source, {edition: 'bedrock', kind: 'pack', version: '1.2.3', name: 'Test Pack', bytes: catalogue.source.bytes, entries: catalogue.source.entries, sha256: sha256(pack)});
  const grass = entry('block/grass_block');
  assert.deepEqual(await pixel(pictures, grass.picture), [90, 140, 60, 255], 'the first (ready-coloured) side picture');
  assert.equal(grass.tint, undefined, 'a coloured picture is not tinted again');
  assert.deepEqual(grass.top.tint, {map: 'grass', color: '#91bd59'}, 'a grey one is, with the default colour');
  const stone = entry('block/glimmer_stone');
  assert.deepEqual([stone.frames, stone.frametime, stone.interpolate, stone.width, stone.height], [2, 3, true, 16, 16]);
  assert.deepEqual(await pixel(pictures, stone.picture, 0, 20), COLORS.frames[1], 'TGA rows run from the bottom');
  assert.deepEqual(['item/golden_apple', 'item/ruby_sword', 'ui/heart_full'].map(key => Boolean(entry(key))), [true, true, true]);
  // Checked against the game's own Bedrock pack: a record of several pictures is one item each, named the Java way.
  assert.deepEqual(['item/wooden_sword', 'item/golden_sword', 'item/white_bed', 'item/light_gray_bed', 'item/blade', 'item/bed'].map(key => Boolean(entry(key))), [true, true, true, true, false, false]);
  // A family id that stands for its members is left out; the members are listed with their own pictures.
  assert.deepEqual([entry('block/planks'), catalogue.skipped.family], [undefined, 1]);
  assert.notEqual(entry('block/oak_planks').picture, entry('block/spruce_planks').picture);
});

test('a job fails clearly: not the game, not a pack, too large, cancelled', async () => {
  await failsWith(extract({source: new TextEncoder().encode('not an archive')}), 'not-a-game-archive');
  await failsWith(extract({source: buildZip([{name: 'readme.txt', data: 'hello'}]), expect: 'pack'}), 'not-a-resource-pack');
  await failsWith(extract({source: javaPack(), expect: 'game'}), 'not-a-game-archive');
  await failsWith(extract({source: javaGame(), expect: 'pack'}), 'not-a-resource-pack');
  await failsWith(extract({source: bedrockPack(), expect: 'game'}), 'not-a-game-archive');
  await failsWith(extract({source: javaGame(), budgets: {maxSourceBytes: 1000}}), 'too-large');
  await failsWith(extract({source: javaGame(), budgets: {maxPictures: 3}}), 'too-large');
  const cancelled = new AbortController(); cancelled.abort();
  await failsWith(extract({source: javaGame()}, {signal: cancelled.signal}), 'cancelled');
  const midway = new AbortController();
  await failsWith(extract({source: javaGame()}, {signal: midway.signal, onProgress: p => p.phase === 'blocks' && midway.abort()}), 'cancelled');
});

test('a damaged picture or file is skipped and counted, the rest is read', async () => {
  const files = javaGameFiles().map(file => file.name.endsWith('glimmer_stone.png') ? {...file, data: new Uint8Array([137, 80, 78, 71, 1, 2, 3])}
    : file.name.endsWith('amber_log.png') ? {...file, crc: 1} : file);
  const {catalogue} = await extract({source: buildZip(files)});
  assert.equal(catalogue.entries.find(e => e.key === 'block/glimmer_stone'), undefined);
  assert.deepEqual([catalogue.skipped.damaged, catalogue.skipped.unreadable], [1, 1]);
  assert.deepEqual(catalogue.problems, [{kind: 'damaged', path: 'assets/minecraft/textures/block/glimmer_stone.png'}, {kind: 'unreadable', path: 'assets/minecraft/textures/block/amber_log.png'}]);
  assert.equal(catalogue.entries.find(e => e.key === 'block/amber_log'), undefined, 'a block whose side cannot be read is left out');
});

test('TGA pictures: uncompressed and run-length, 24 and 32 bits, either origin', () => {
  const color = (x, y) => [x * 40, y * 40, 7, x === y ? 128 : 255];
  for (const type of [2, 10]) for (const depth of [24, 32]) for (const topDown of [false, true]) for (const rightToLeft of [false, true]) {
    const {width, height, data} = decodeTGA(writeTGA({width: 4, height: 3, type, depth, topDown, rightToLeft, color}));
    assert.deepEqual([width, height], [4, 3]);
    for (let y = 0; y < 3; y++) for (let x = 0; x < 4; x++) {
      const [r, g, b, a] = color(x, y);
      assert.deepEqual([...data.subarray((y * 4 + x) * 4, (y * 4 + x) * 4 + 4)], [r, g, b, depth === 32 ? a : 255], `type ${type}, ${depth} bit, ${topDown ? 'top' : 'bottom'} origin, ${rightToLeft ? 'right' : 'left'}`);
    }
  }
  const mapped = writeTGA({width: 2, height: 2, color: () => [1, 2, 3]}); mapped[1] = 1;
  assert.throws(() => decodeTGA(mapped), error => error.messageKey === 'errors.gameArt.theTgaPictureIsNotSupportedOrIsDamaged');
  assert.throws(() => decodeTGA(writeTGA({width: 4, height: 4, type: 10, color: () => [1, 2, 3]}).subarray(0, 20)));
  assert.throws(() => decodeTGA(writeTGA({width: 64, height: 64, color: () => [1, 2, 3]}), {maxPixels: 100}), error => error.messageKey === 'errors.gameArt.aPictureIsLargerThanAllowed');
});

test('categories come from the shape of an id; names from its words', () => {
  const placed = (kind, id) => { const {category, placed} = categorize(kind, id); return placed ? category : `${category}?`; };
  assert.deepEqual(['cobalt_ore', 'redstone_ore', 'birch_slab', 'cobalt_bricks', 'lime_wool', 'swamp_tulip', 'mossy_dirt', 'sea_lantern_lamp', 'glass_pane', 'lava', 'zorp'].map(id => placed('block', id)),
    ['Ores', 'Ores', 'Wood', 'Stone', 'Coloured', 'Plants', 'Natural', 'Light', 'Building', 'Liquids', 'Building?']);
  assert.deepEqual(['ruby_sword', 'ruby_pickaxe', 'apple_pie', 'ruby_ingot', 'squid_spawn_egg', 'birch_door', 'zorp'].map(id => placed('item', id)),
    ['Weapons', 'Tools', 'Food', 'Materials', 'Other', 'Other', 'Other?']);
  assert.deepEqual(['diamond_sword', 'jack_o_lantern', 'block_of_the_day', 'ruby_slab2'].map(displayName), ['Diamond Sword', "Jack o'Lantern", 'Block of the Day', 'Ruby Slab 2']);
  // Bedrock packs name pictures noun first; the names say them in the order a person does.
  assert.deepEqual(['egg_ruby_golem', 'spawn_egg_polarbear', 'sign_cobalt_hanging', 'sign_darkoak', 'cobalt_sign_item', 'bundle_lime_open_back', 'harness_light_blue',
    'potion_bottle_splash_heal', 'potion_bottle_lingering', 'potion_bottle_glow', 'tipped_arrow_nightvision', 'record_tune', 'minecart_tnt', 'map_ruby_mine', 'cape_dyed'].map(displayName),
  ['Ruby Golem Spawn Egg', 'Polar Bear Spawn Egg', 'Cobalt Hanging Sign', 'Dark Oak Sign', 'Cobalt Sign', 'Lime Bundle (Open, Back)', 'Light Blue Harness',
    'Splash Potion of Healing', 'Lingering Potion', 'Potion of Glow', 'Arrow of Night Vision', 'Music Disc Tune', 'Minecart with TNT', 'Ruby Mine Map', 'Dyed Cape']);
  assert.deepEqual(['tropicalfish', 'npc', 'evocation_illager', 'zombie_pigman'].map(displayName), ['Tropical Fish', 'NPC', 'Evoker', 'Zombified Piglin'], 'mob ids whose words run together or read wrong');
  assert.deepEqual(parseLooseJSON('{/* a */ "a": [1, 2,], // b\n "b": "//not a comment"}'), {a: [1, 2], b: '//not a comment'});
  assert.equal(normalizeAnimation({frametime: 2}, {width: 16, height: 16}), null, 'one frame is a still picture');
  assert.deepEqual(normalizeAnimation({frameWidth: 8}, {width: 16, height: 8}), {frameWidth: 8, frameHeight: 8, frames: 2, frametime: 1, interpolate: false});
});

test('a picture as large as the budget allows is read, a larger one is skipped', async () => {
  const files = javaGameFiles().map(file => file.name.endsWith('glimmer_stone.png') ? {...file, data: rgbaPNG(64, 64, () => COLORS.stone)} : file);
  const big = async (bytes, name) => { const picture = await decode(bytes, name); if (picture.width * picture.height > 1024) { const error = new Error('big'); error.messageKey = 'errors.gameArt.aPictureIsLargerThanAllowed'; throw error; } return picture; };
  const {catalogue} = await extractGameArt({source: buildZip(files)}, {decode: big});
  assert.equal(catalogue.skipped.tooLarge, 2, 'the large stone and the hotbar');
  assert.equal(catalogue.entries.some(e => e.key === 'block/glimmer_stone'), false);
});
