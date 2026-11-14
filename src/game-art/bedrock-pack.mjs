import {DEFAULT_TINTS, tintMapFor, validId} from './catalog.mjs';
import {CatalogBuilder} from './build.mjs';
import {analyse} from './pictures.mjs';
import {readSprites} from './sprites.mjs';

/** Bedrock Edition resource packs: `textures/terrain_texture.json` and `textures/item_texture.json` name the
 * pictures, `blocks.json` (when the pack has it) says which a block shows on which side, and
 * `textures/flipbook_textures.json` animates them (docs/GAME-ART.md). Entries use the Java Edition's keys wherever
 * the two editions name the same thing differently, so one pack can stand in for another by key. */

export const BEDROCK_MARKERS = Object.freeze(['textures/terrain_texture.json', 'textures/item_texture.json']);

// Where Bedrock's name for a block or item differs from the Java Edition id the catalogue keys by. Only renames
// are listed: a name both editions share needs no row.
const BLOCK_ALIASES = Object.freeze({
  grass: 'grass_block', grass_path: 'dirt_path', tallgrass: 'short_grass', web: 'cobweb', snow_layer: 'snow', snow: 'snow_block',
  waterlily: 'lily_pad', reeds: 'sugar_cane', brick_block: 'bricks', noteblock: 'note_block', golden_rail: 'powered_rail',
  lit_pumpkin: 'jack_o_lantern', slime: 'slime_block', mob_spawner: 'spawner', stonebrick: 'stone_bricks', quartz_ore: 'nether_quartz_ore',
  magma: 'magma_block', red_nether_brick: 'red_nether_bricks', nether_brick: 'nether_bricks', end_bricks: 'end_stone_bricks',
  hardened_clay: 'terracotta', deadbush: 'dead_bush', yellow_flower: 'dandelion', red_flower: 'poppy',
  lit_redstone_lamp: 'redstone_lamp', unlit_redstone_torch: 'redstone_torch', wooden_door: 'oak_door',
  trapdoor: 'oak_trapdoor', fence_gate: 'oak_fence_gate', wooden_pressure_plate: 'oak_pressure_plate', wooden_button: 'oak_button',
  melon_block: 'melon', invisiblebedrock: 'barrier', concretepowder: 'white_concrete_powder', seaLantern: 'sea_lantern',
  flowing_water: 'water', flowing_lava: 'lava',
});
const ITEM_ALIASES = Object.freeze({
  wood_sword: 'wooden_sword', wood_pickaxe: 'wooden_pickaxe', wood_axe: 'wooden_axe', wood_shovel: 'wooden_shovel', wood_hoe: 'wooden_hoe',
  gold_sword: 'golden_sword', gold_pickaxe: 'golden_pickaxe', gold_axe: 'golden_axe', gold_shovel: 'golden_shovel', gold_hoe: 'golden_hoe',
  apple_golden: 'golden_apple', carrot_golden: 'golden_carrot', bucket_empty: 'bucket', bucket_water: 'water_bucket', bucket_lava: 'lava_bucket',
  bucket_milk: 'milk_bucket', fish_raw: 'cod', fish_cooked: 'cooked_cod', beef_raw: 'beef', beef_cooked: 'cooked_beef',
  porkchop_raw: 'porkchop', porkchop_cooked: 'cooked_porkchop', chicken_raw: 'chicken', chicken_cooked: 'cooked_chicken',
  mutton_raw: 'mutton', mutton_cooked: 'cooked_mutton', rabbit_raw: 'rabbit', rabbit_cooked: 'cooked_rabbit', potato_baked: 'baked_potato',
  seeds_wheat: 'wheat_seeds', seeds_pumpkin: 'pumpkin_seeds', seeds_melon: 'melon_seeds', book_normal: 'book', book_writable: 'writable_book',
  book_written: 'written_book', book_enchanted: 'enchanted_book', dye_powder_black: 'ink_sac', reeds: 'sugar_cane', slimeball: 'slime_ball',
  fireball: 'fire_charge', map_empty: 'map', fishing_rod_uncast: 'fishing_rod',
  redstone_dust: 'redstone', bed: 'red_bed', door_wood: 'oak_door', door_iron: 'iron_door',
  minecart_normal: 'minecart', boat: 'oak_boat', sign: 'oak_sign', melon: 'melon_slice',
  bow_standby: 'bow', clock_item: 'clock', compass_item: 'compass',
});
// Item pictures Bedrock names by kind first (`bed_white`, `boat_oak`, `bucket_cod`): the Java Edition puts the kind
// last, and calls light grey "light_gray" where Bedrock says "silver". Tried after ITEM_ALIASES.
const KIND_FIRST = /^(bed|boat|chest_boat|bucket|dye_powder)_(\w+)$/;
function javaItemId(file) {
  const match = KIND_FIRST.exec(file);
  return match ? `${match[2]}_${match[1] === 'dye_powder' ? 'dye' : match[1]}`.replace(/(^|_)silver(?=_|$)/, '$1light_gray') : null;
}
const BEDROCK_SPRITES = Object.freeze({
  heart_full: ['textures/ui/heart'], heart_half: ['textures/ui/heart_half'], heart_empty: ['textures/ui/heart_background'],
  heart_hardcore_full: ['textures/ui/hardcore/heart'], heart_hardcore_half: ['textures/ui/hardcore/heart_half'],
  food_full: ['textures/ui/hunger_full'], food_half: ['textures/ui/hunger_half'], food_empty: ['textures/ui/hunger_background'],
  armor_full: ['textures/ui/armor_full'], armor_half: ['textures/ui/armor_half'], armor_empty: ['textures/ui/armor_empty'],
  air: ['textures/ui/bubble'], experience_bar_background: ['textures/ui/experiencebarempty'], experience_bar_progress: ['textures/ui/experiencebarfull'],
  hotbar: [], hotbar_selection: ['textures/ui/selected_hotbar_slot'], hotbar_offhand_left: [],
});
// Ids Bedrock tints at draw time. Its packs also carry ready-coloured ("carried") pictures, so a picture is only
// marked tinted when it is grey.
const BEDROCK_TINTED = /grass|leaves|vine|fern|water|lily|reeds|sugar_cane|tallgrass/;
const GREY_SATURATION = 0.12;

const pathWithExtension = (layers, base) => {
  if (typeof base !== 'string' || !base) return null;
  const clean = base.replace(/^\.?\/+/, '').replace(/\.(?:png|tga)$/i, '');
  return ['.png', '.tga'].map(extension => clean + extension).find(path => layers.has(path)) ?? null;
};
/** Every picture a texture_data record names, in order: one, or one per data value (an item's tiers, a bed's colours). */
function allPaths(record) {
  const value = record?.textures;
  return (Array.isArray(value) ? value : [value]).map(item => firstPath({textures: item})).filter(path => typeof path === 'string');
}
/** The first picture a texture_data record names: a path, an array of them (one per data value), an object with a
 * path, or variations. */
function firstPath(record) {
  let value = record?.textures;
  for (let i = 0; i < 4; i++) {
    if (typeof value === 'string') return value;
    if (Array.isArray(value)) { value = value[0]; continue; }
    if (value && typeof value === 'object') { value = value.path ?? value.variations?.[0]?.path ?? value.variations?.[0]; continue; }
    return null;
  }
  return null;
}
const saturation = ([r, g, b]) => { const max = Math.max(r, g, b), min = Math.min(r, g, b); return max ? (max - min) / max : 0; };

export async function describeBedrock(layers) {
  const manifest = await layers.json('manifest.json'), header = manifest?.header ?? {};
  const version = Array.isArray(header.version) ? header.version.filter(Number.isInteger).join('.') : undefined;
  return {edition: 'bedrock', kind: 'pack', version: version || undefined, name: typeof header.name === 'string' ? header.name.slice(0, 120) : undefined};
}

/** Reads the catalogue of a Bedrock resource pack. Options as `readJavaAssets`. */
export async function readBedrockPack(layers, {decode, pictures, signal, progress = () => {}, what = {}}) {
  const terrain = (await layers.json('textures/terrain_texture.json'))?.texture_data ?? {};
  const items = (await layers.json('textures/item_texture.json'))?.texture_data ?? {};
  const flipbooks = await layers.json('textures/flipbook_textures.json'), blocks = await layers.json('blocks.json');
  const animations = new Map();
  for (const book of Array.isArray(flipbooks) ? flipbooks : []) {
    const path = pathWithExtension(layers, book?.flipbook_texture);
    if (path) animations.set(path, {frametime: book.ticks_per_frame, frames: book.frames, interpolate: book.blend_frames !== false});
  }
  const tints = {...DEFAULT_TINTS};
  const builder = new CatalogBuilder({layers, decode, pictures, tints, animationOf: async path => animations.get(path) ?? null, signal});
  const terrainPath = short => pathWithExtension(layers, firstPath(terrain[short]));
  // A tint is recorded only for a grey picture of a block the game colours.
  const tintFor = async (id, path) => {
    if (!BEDROCK_TINTED.test(id)) return null;
    const texture = await builder.texture(path);
    return texture && saturation(analyse(texture.picture).mean) < GREY_SATURATION ? tintMapFor(id) : null;
  };
  const addBlock = async (bedrockId, sidePath, topPath) => {
    const id = BLOCK_ALIASES[bedrockId] ?? bedrockId;
    if (!validId(id) || !sidePath) return;
    const side = [{path: sidePath, tint: await tintFor(id, sidePath)}];
    const top = topPath && topPath !== sidePath ? [{path: topPath, tint: await tintFor(id, topPath)}] : undefined;
    await builder.add({key: `block/${id}`, kind: 'block', id, side, top, guessed: !blocks});
  };

  if (what.blocks !== false) {
    if (blocks && typeof blocks === 'object') {
      const ids = Object.keys(blocks).filter(id => id !== 'format_version').sort();
      const sideOf = id => { const textures = blocks[id]?.textures; return typeof textures === 'string' ? textures : textures?.side ?? textures?.south ?? textures?.north ?? textures?.east ?? textures?.west; };
      const faces = id => {
        const textures = blocks[id]?.textures;
        return [terrainPath(sideOf(id)), terrainPath(typeof textures === 'string' ? textures : textures?.up)];
      };
      // An old id that stands for a family by data value (`planks`, `wool`, `log`) names one picture per member and
      // shows the first, while the pack lists the members under their own ids (`oak_planks`, `spruce_planks`): such an
      // id, with two or more members named after it that show its pictures, is left out for its members.
      const sides = new Map(ids.map(id => [id, faces(id)[0]]));
      const family = id => {
        if (BLOCK_ALIASES[id]) return false;
        const own = new Set(allPaths(terrain[sideOf(id)]).map(base => pathWithExtension(layers, base)).filter(Boolean));
        return own.size > 1 && ids.filter(other => other !== id && other.endsWith(`_${id}`) && own.has(sides.get(other))).length >= 2;
      };
      for (let i = 0; i < ids.length; i++) {
        progress({phase: 'blocks', done: i, total: ids.length});
        if (family(ids[i])) { builder.skipped.family = (builder.skipped.family ?? 0) + 1; continue; }
        await addBlock(ids[i], ...faces(ids[i]));
      }
    } else {
      const shorts = Object.keys(terrain).sort();
      for (let i = 0; i < shorts.length; i++) {
        progress({phase: 'blocks', done: i, total: shorts.length});
        await addBlock(shorts[i], terrainPath(shorts[i]));
      }
    }
    for (let stage = 0; stage < 10; stage++) {
      const path = pathWithExtension(layers, `textures/environment/destroy_stage_${stage}`);
      if (path) await builder.add({key: `effect/destroy_stage_${stage}`, kind: 'effect', id: `destroy_stage_${stage}`, category: 'Effects', side: [{path, tint: null}]});
    }
  }
  if (what.items !== false) {
    const shorts = Object.keys(items).sort();
    for (let i = 0; i < shorts.length; i++) {
      progress({phase: 'items', done: i, total: shorts.length});
      // A record with one picture per data value (`sword`: wooden to netherite) is one item per picture, each named by
      // its file; a record with one picture keeps its own name.
      const paths = allPaths(items[shorts[i]]).map(base => pathWithExtension(layers, base)).filter(Boolean);
      if (!paths.length) { builder.skipped.noPicture++; continue; }
      for (const path of paths) {
        const file = path.slice(path.lastIndexOf('/') + 1).replace(/\.(?:png|tga)$/i, '');
        const id = ITEM_ALIASES[file] ?? javaItemId(file) ?? (paths.length === 1 ? ITEM_ALIASES[shorts[i]] ?? (validId(shorts[i]) ? shorts[i] : file) : file);
        if (validId(id)) await builder.add({key: `item/${id}`, kind: 'item', id, side: [{path, tint: null}]});
      }
    }
  }
  if (what.ui !== false) {
    progress({phase: 'interface', done: 0, total: 1});
    const add = spec => builder.add(spec);
    await readSprites({layers, builder, add, decode, sprite: key => BEDROCK_SPRITES[key].map(base => pathWithExtension(layers, base)).filter(Boolean),
      sheet: name => pathWithExtension(layers, name === 'icons' ? 'textures/gui/icons' : 'textures/gui/gui')});
  }
  return {builder, tints};
}
