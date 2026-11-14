import {buildZip, rgbaPNG, writePNG, writeTGA} from './zip-fixture.mjs';

/** Archives laid out like the game's, with made-up blocks, items and pictures that the tests draw themselves: solid
 * colours, so a test can say which picture ended up where. Nothing here comes from the game. */

export const COLORS = Object.freeze({
  stone: [128, 128, 140, 255], dirtSide: [120, 80, 40, 255], grassGrey: [200, 200, 200, 255], logSide: [100, 70, 30, 255],
  logEnd: [180, 150, 90, 255], furnaceFront: [30, 30, 30, 255], furnaceSide: [90, 90, 90, 255], water: [180, 180, 180, 200],
  crate: [160, 120, 60, 255], glass: [210, 230, 240, 120], leaves: [150, 150, 150, 255], sword: [200, 20, 40, 255],
  pie: [230, 160, 60, 255], heart: [220, 20, 20, 255], hotbar: [60, 60, 60, 255], packStone: [10, 200, 10, 255],
  grassMap: [100, 200, 50, 255], foliageMap: [30, 140, 30, 255], frames: [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]],
});
const solid = (color, width = 16, height = 16) => rgbaPNG(width, height, () => color);
const json = value => JSON.stringify(value);

// Minimal parent models of our own: a full cube whose faces name texture variables.
const cube = faces => ({elements: [{from: [0, 0, 0], to: [16, 16, 16], faces}]});
const face = (texture, extra = {}) => ({texture, ...extra});
const SIX = {north: face('#north'), east: face('#east'), south: face('#south'), west: face('#west'), up: face('#up'), down: face('#down')};

/** The files of a made-up client archive. `exotic` stores some pictures as the game sometimes does (indexed, grey,
 * 16-bit), which only the browser's decoder reads. `sheets` keeps the interface on the older shared sheets. */
export function javaGameFiles({exotic = false, sheets = false} = {}) {
  const A = 'assets/minecraft/';
  const files = [
    {name: 'version.json', data: json({id: 'test-1', name: 'test-1'})},
    {name: 'net/minecraft/Main.class', data: 'not a real class', method: 'store'},
    {name: 'pack.mcmeta', data: json({pack: {pack_format: 1, description: 'test'}})},
    // Parents.
    {name: `${A}models/block/block.json`, data: json({textures: {}})},
    {name: `${A}models/block/cube.json`, data: json({parent: 'block/block', ...cube(SIX)})},
    {name: `${A}models/block/cube_all.json`, data: json({parent: 'block/cube', textures: {particle: '#all', north: '#all', east: '#all', south: '#all', west: '#all', up: '#all', down: '#all'}})},
    {name: `${A}models/block/cube_column.json`, data: json({parent: 'block/cube', textures: {particle: '#side', north: '#side', east: '#side', south: '#side', west: '#side', up: '#end', down: '#end'}})},
    {name: `${A}models/block/orientable.json`, data: json({parent: 'block/cube', textures: {particle: '#front', north: '#front', east: '#side', south: '#side', west: '#side', up: '#top', down: '#top'}})},
    {name: `${A}models/item/generated.json`, data: json({parent: 'builtin/generated'})},
    // A plain cube.
    {name: `${A}blockstates/glimmer_stone.json`, data: json({variants: {'': {model: 'minecraft:block/glimmer_stone'}}})},
    {name: `${A}models/block/glimmer_stone.json`, data: json({parent: 'minecraft:block/cube_all', textures: {all: 'minecraft:block/glimmer_stone'}})},
    {name: `${A}textures/block/glimmer_stone.png`, data: exotic
      ? writePNG({width: 16, height: 16, colorType: 3, bitDepth: 4, palette: [COLORS.stone, [0, 0, 0]], samples: () => [0]})
      : solid(COLORS.stone)},
    // A side with a tinted overlay, and a tinted top: the sides compose into one picture.
    {name: `${A}blockstates/meadow_grass_block.json`, data: json({variants: {'snowy=false': {model: 'block/meadow_grass_block'}, 'snowy=true': {model: 'block/glimmer_stone'}}})},
    {name: `${A}models/block/meadow_grass_block.json`, data: json({
      parent: 'block/block', textures: {particle: 'block/meadow_dirt', bottom: 'block/meadow_dirt', top: 'block/meadow_top', side: 'block/meadow_side', overlay: 'block/meadow_overlay'},
      elements: [
        {from: [0, 0, 0], to: [16, 16, 16], faces: {down: face('#bottom'), up: face('#top', {tintindex: 0}), north: face('#side'), south: face('#side'), east: face('#side'), west: face('#side')}},
        {from: [0, 0, 0], to: [16, 16, 16], faces: {north: face('#overlay', {tintindex: 0}), south: face('#overlay', {tintindex: 0}), east: face('#overlay', {tintindex: 0}), west: face('#overlay', {tintindex: 0})}},
      ]})},
    {name: `${A}textures/block/meadow_side.png`, data: solid(COLORS.dirtSide)},
    {name: `${A}textures/block/meadow_top.png`, data: exotic ? writePNG({width: 16, height: 16, colorType: 0, bitDepth: 8, samples: () => [200]}) : solid(COLORS.grassGrey)},
    {name: `${A}textures/block/meadow_overlay.png`, data: exotic
      ? writePNG({width: 16, height: 16, colorType: 6, bitDepth: 16, samples: (x, y) => y < 8 ? [200 * 257, 200 * 257, 200 * 257, 65535] : [0, 0, 0, 0]})
      : rgbaPNG(16, 16, (x, y) => y < 8 ? COLORS.grassGrey : [0, 0, 0, 0])},
    {name: `${A}textures/block/meadow_dirt.png`, data: solid(COLORS.dirtSide)},
    {name: `${A}textures/colormap/grass.png`, data: rgbaPNG(256, 256, (x, y) => x === 127 && y === 127 ? COLORS.grassMap : [0, 0, 0, 255])},
    {name: `${A}textures/colormap/foliage.png`, data: rgbaPNG(256, 256, (x, y) => x === 127 && y === 127 ? COLORS.foliageMap : [0, 0, 0, 255])},
    // A column: upright by default, a different top.
    {name: `${A}blockstates/amber_log.json`, data: json({variants: {'axis=x': {model: 'block/amber_log', x: 90, y: 90}, 'axis=y': {model: 'block/amber_log'}, 'axis=z': {model: 'block/amber_log', x: 90}}})},
    {name: `${A}models/block/amber_log.json`, data: json({parent: 'block/cube_column', textures: {side: 'block/amber_log', end: 'block/amber_log_top'}})},
    {name: `${A}textures/block/amber_log.png`, data: solid(COLORS.logSide)},
    {name: `${A}textures/block/amber_log_top.png`, data: solid(COLORS.logEnd)},
    // Facing variants: the one facing the viewer shows its front.
    {name: `${A}blockstates/ember_furnace.json`, data: json({variants: {'facing=east': {model: 'block/ember_furnace', y: 90}, 'facing=north': {model: 'block/ember_furnace'}, 'facing=south': {model: 'block/ember_furnace', y: 180}, 'facing=west': {model: 'block/ember_furnace', y: 270}}})},
    {name: `${A}models/block/ember_furnace.json`, data: json({parent: 'block/orientable', textures: {front: 'block/ember_furnace_front', side: 'block/ember_furnace_side', top: 'block/ember_furnace_side'}})},
    {name: `${A}textures/block/ember_furnace_front.png`, data: solid(COLORS.furnaceFront)},
    {name: `${A}textures/block/ember_furnace_side.png`, data: solid(COLORS.furnaceSide)},
    // Animated, with its own frame order and one longer frame; no rule places its name.
    {name: `${A}blockstates/glow_slime.json`, data: json({variants: {'': {model: 'block/glow_slime'}}})},
    {name: `${A}models/block/glow_slime.json`, data: json({parent: 'block/cube_all', textures: {all: 'block/glow_slime'}})},
    {name: `${A}textures/block/glow_slime.png`, data: rgbaPNG(16, 48, (x, y) => COLORS.frames[Math.floor(y / 16)])},
    {name: `${A}textures/block/glow_slime.png.mcmeta`, data: json({animation: {frametime: 4, interpolate: true, frames: [2, 0, {index: 1, time: 8}, 7]}})},
    // A liquid: no model elements, a grey picture the game tints.
    {name: `${A}blockstates/water.json`, data: json({variants: {'': {model: 'block/water'}}})},
    {name: `${A}models/block/water.json`, data: json({textures: {particle: 'block/water_still'}})},
    {name: `${A}textures/block/water_still.png`, data: rgbaPNG(16, 32, () => COLORS.water)},
    {name: `${A}textures/block/water_still.png.mcmeta`, data: json({animation: {frametime: 2}})},
    // Drawn by the game's code: only a particle picture stands in.
    {name: `${A}blockstates/crate_chest.json`, data: json({variants: {'facing=north': {model: 'block/crate_chest'}}})},
    {name: `${A}models/block/crate_chest.json`, data: json({textures: {particle: 'block/crate_planks'}})},
    {name: `${A}textures/block/crate_planks.png`, data: solid(COLORS.crate)},
    // A pane post with no upright face: the flat picture of its item.
    {name: `${A}blockstates/thin_glass_pane.json`, data: json({multipart: [{apply: {model: 'block/thin_glass_pane_post'}}, {when: {north: 'true'}, apply: {model: 'block/thin_glass_pane_side'}}]})},
    {name: `${A}models/block/thin_glass_pane_post.json`, data: json({textures: {edge: 'block/thin_glass_edge', particle: 'block/thin_glass'}, elements: [{from: [7, 0, 7], to: [9, 16, 9], faces: {up: face('#edge'), down: face('#edge')}}]})},
    {name: `${A}textures/block/thin_glass.png`, data: solid(COLORS.glass)},
    {name: `${A}textures/block/thin_glass_edge.png`, data: solid([255, 255, 255, 255])},
    {name: `${A}items/thin_glass_pane.json`, data: json({model: {type: 'minecraft:model', model: 'minecraft:item/thin_glass_pane'}})},
    {name: `${A}models/item/thin_glass_pane.json`, data: json({parent: 'minecraft:item/generated', textures: {layer0: 'minecraft:block/thin_glass'}})},
    // Leaves: tinted by the foliage map.
    {name: `${A}blockstates/fancy_leaves.json`, data: json({variants: {'': {model: 'block/fancy_leaves'}}})},
    {name: `${A}models/block/fancy_leaves.json`, data: json({parent: 'block/block', textures: {all: 'block/fancy_leaves'}, elements: [{from: [0, 0, 0], to: [16, 16, 16], faces: {south: face('#all', {tintindex: 0}), up: face('#all', {tintindex: 0})}}]})},
    {name: `${A}textures/block/fancy_leaves.png`, data: rgbaPNG(16, 16, (x, y) => (x + y) % 2 ? COLORS.leaves : [0, 0, 0, 0])},
    // No picture at all.
    {name: `${A}blockstates/air.json`, data: json({variants: {'': {model: 'block/air'}}})},
    // Items: a flat one, one with a selection, one drawn as a block.
    {name: `${A}items/ruby_sword.json`, data: json({model: {type: 'minecraft:model', model: 'minecraft:item/ruby_sword'}})},
    {name: `${A}models/item/ruby_sword.json`, data: json({parent: 'minecraft:item/generated', textures: {layer0: 'minecraft:item/ruby_sword'}})},
    {name: `${A}textures/item/ruby_sword.png`, data: rgbaPNG(16, 16, (x, y) => x === y ? COLORS.sword : [0, 0, 0, 0])},
    {name: `${A}items/apple_pie.json`, data: json({model: {type: 'minecraft:select', property: 'minecraft:display_context', cases: [{when: 'gui', model: {type: 'minecraft:model', model: 'minecraft:item/apple_pie_gui'}}], fallback: {type: 'minecraft:model', model: 'minecraft:item/apple_pie'}}})},
    {name: `${A}models/item/apple_pie.json`, data: json({parent: 'item/generated', textures: {layer0: 'item/apple_pie'}})},
    {name: `${A}textures/item/apple_pie.png`, data: solid(COLORS.pie)},
    {name: `${A}items/glimmer_stone.json`, data: json({model: {type: 'minecraft:model', model: 'minecraft:block/glimmer_stone'}})},
    // Breaking.
    {name: `${A}textures/block/destroy_stage_0.png`, data: rgbaPNG(16, 16, (x, y) => x === 8 ? [0, 0, 0, 255] : [0, 0, 0, 0])},
  ];
  if (sheets) {
    files.push({name: `${A}textures/gui/icons.png`, data: rgbaPNG(256, 256, (x, y) => x >= 52 && x < 61 && y < 9 ? COLORS.heart : [0, 0, 0, 0])});
    files.push({name: `${A}textures/gui/widgets.png`, data: rgbaPNG(256, 256, (x, y) => x < 182 && y < 22 ? COLORS.hotbar : [0, 0, 0, 0])});
  } else {
    files.push({name: `${A}textures/gui/sprites/hud/heart/full.png`, data: solid(COLORS.heart, 9, 9)});
    files.push({name: `${A}textures/gui/sprites/hud/hotbar.png`, data: solid(COLORS.hotbar, 182, 22)});
  }
  return files;
}
export const javaGame = options => buildZip(javaGameFiles(options));

/** A resource pack that changes one picture, zipped inside a folder of its own as people often do. */
export const javaPack = () => buildZip([
  {name: 'My Pack/pack.mcmeta', data: json({pack: {pack_format: 46, description: 'made by a test'}})},
  {name: 'My Pack/assets/minecraft/textures/block/glimmer_stone.png', data: solid(COLORS.packStone)},
  {name: 'My Pack/assets/minecraft/textures/block/cobalt_rock_side.png', data: solid([0, 0, 200, 255])},
  {name: 'My Pack/assets/minecraft/textures/block/cobalt_rock_top.png', data: solid([0, 0, 100, 255])},
  {name: 'My Pack/assets/minecraft/textures/item/ruby_sword.png', data: solid(COLORS.sword)},
]);

/** A made-up Bedrock resource pack: comments in its JSON, a TGA flipbook, renamed ids. */
export const bedrockPack = () => buildZip([
  {name: 'manifest.json', data: json({format_version: 2, header: {name: 'Test Pack', version: [1, 2, 3]}, modules: [{type: 'resources'}]})},
  {name: 'blocks.json', data: json({format_version: [1, 1, 0], grass: {textures: {up: 'grass_top', down: 'dirt', side: 'grass_side'}}, glimmer_stone: {textures: 'glimmer_stone'}})},
  {name: 'textures/terrain_texture.json', data: `{
    // Comments are common in these files.
    "texture_name": "atlas.terrain",
    "texture_data": {
      "grass_top": {"textures": "textures/blocks/grass_top"},
      "grass_side": {"textures": ["textures/blocks/grass_side_carried", "textures/blocks/grass_side"]},
      "dirt": {"textures": "textures/blocks/dirt"},
      "glimmer_stone": {"textures": {"path": "textures/blocks/glimmer_stone"}},
    }
  }`},
  {name: 'textures/flipbook_textures.json', data: json([{flipbook_texture: 'textures/blocks/glimmer_stone', atlas_tile: 'glimmer_stone', ticks_per_frame: 3}])},
  {name: 'textures/item_texture.json', data: json({texture_data: {apple_golden: {textures: 'textures/items/apple_golden'}, ruby_sword: {textures: 'textures/items/ruby_sword'}}})},
  {name: 'textures/blocks/grass_top.png', data: solid(COLORS.grassGrey)},
  {name: 'textures/blocks/grass_side_carried.png', data: solid([90, 140, 60, 255])},
  {name: 'textures/blocks/grass_side.png', data: solid(COLORS.dirtSide)},
  {name: 'textures/blocks/dirt.png', data: solid(COLORS.dirtSide)},
  {name: 'textures/blocks/glimmer_stone.tga', data: writeTGA({width: 16, height: 32, type: 10, color: (x, y) => y < 16 ? COLORS.frames[0] : COLORS.frames[1]})},
  {name: 'textures/items/apple_golden.png', data: solid([250, 210, 40, 255])},
  {name: 'textures/items/ruby_sword.png', data: solid(COLORS.sword)},
  {name: 'textures/ui/heart.png', data: solid(COLORS.heart, 9, 9)},
]);
