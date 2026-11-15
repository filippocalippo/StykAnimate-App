import {COLOR_MAP_DEFAULT, DEFAULT_SKIN, DEFAULT_TINTS, displayName, tintMapFor, tintedWithoutIndex, toHex, validId} from './catalog.mjs';
import {CatalogBuilder} from './build.mjs';
import {readSprites} from './sprites.mjs';
import {analyse} from './pictures.mjs';

/** Java Edition: a client archive or a resource pack laid out as `assets/minecraft/…` (docs/GAME-ART.md).
 * Blocks come from their blockstates and models, items from their item models, the interface sprites from the GUI
 * sprites (or, in versions before the sprites, cut from the two shared GUI sheets). */

const NS = 'assets/minecraft/';
export const JAVA_MARKER = NS;
const DIRECTIONS = ['north', 'east', 'south', 'west'];
const MAX_PARENTS = 32;

/** Where current versions keep each interface sprite (docs/GAME-ART.md); older ones use the shared sheets. */
const JAVA_SPRITES = Object.freeze({
  heart_full: 'hud/heart/full', heart_half: 'hud/heart/half', heart_empty: 'hud/heart/container',
  heart_hardcore_full: 'hud/heart/hardcore_full', heart_hardcore_half: 'hud/heart/hardcore_half',
  food_full: 'hud/food_full', food_half: 'hud/food_half', food_empty: 'hud/food_empty',
  armor_full: 'hud/armor_full', armor_half: 'hud/armor_half', armor_empty: 'hud/armor_empty', air: 'hud/air',
  experience_bar_background: 'hud/experience_bar_background', experience_bar_progress: 'hud/experience_bar_progress',
  hotbar: 'hud/hotbar', hotbar_selection: 'hud/hotbar_selection', hotbar_offhand_left: 'hud/hotbar_offhand_left',
});

/** A location `minecraft:block/stone` or `block/stone` as its path inside the namespace; null for another namespace. */
function location(ref) {
  if (typeof ref !== 'string' || !ref) return null;
  const colon = ref.indexOf(':');
  if (colon >= 0 && ref.slice(0, colon) !== 'minecraft') return null;
  return colon >= 0 ? ref.slice(colon + 1) : ref;
}
const texturePath = ref => { const path = location(ref); return path ? `${NS}textures/${path}.png` : null; };

/** Resolves a model through its parents: the textures every level defines (nearest wins), the nearest elements and
 * the chain of parents (to tell flat item models from block models). */
async function resolveModel(layers, ref) {
  const textures = {}, chain = [];
  let elements = null, current = location(ref);
  for (let depth = 0; current && depth < MAX_PARENTS; depth++) {
    chain.push(current);
    if (current.startsWith('builtin/')) break;
    const model = await layers.json(`${NS}models/${current}.json`);
    if (!model || typeof model !== 'object') break;
    for (const [name, value] of Object.entries(model.textures ?? {})) if (!(name in textures) && typeof value === 'string') textures[name] = value;
    if (!elements && Array.isArray(model.elements)) elements = model.elements;
    const parent = location(model.parent);
    if (!parent || chain.includes(parent)) break;
    current = parent;
  }
  return {textures, elements, chain};
}
/** `#side` → the texture it names, through any chain of variables. */
function resolveTexture(textures, value) {
  for (let i = 0; i < 16 && typeof value === 'string'; i++) {
    if (!value.startsWith('#')) return value;
    value = textures[value.slice(1)];
  }
  return null;
}

/** The variant a flat side view shows: the default state, else one facing the viewer (south), else upright, else
 * the first. For a multipart block, the part every state shows. */
function chooseVariant(state) {
  const first = value => Array.isArray(value) ? value[0] : value;
  if (state?.variants && typeof state.variants === 'object') {
    const keys = Object.keys(state.variants);
    if (!keys.length) return null;
    const score = key => {
      if (key === '' || key === 'normal') return 0;
      const props = key.split(',');
      return (props.includes('facing=south') ? 1 : props.includes('axis=y') ? 2 : 4) + (props.some(p => /^(?:half|type)=(?:upper|top)$/.test(p)) ? 4 : 0);
    };
    return first(state.variants[keys.reduce((best, key) => score(key) < score(best) ? key : best, keys[0])]);
  }
  if (Array.isArray(state?.multipart)) {
    const always = state.multipart.find(part => !part.when) ?? state.multipart[0];
    return always ? first(always.apply) : null;
  }
  return null;
}

/** The model face that ends up facing `direction` once the variant's turn about the upright axis is applied. */
const facingAfterTurn = (direction, turn) => DIRECTIONS[(DIRECTIONS.indexOf(direction) - Math.round((turn ?? 0) / 90) % 4 + 8) % 4];

/** The layers of one face of a model: every element's face in that direction that covers the whole block side,
 * bottom first; failing that, the largest one. */
function faceLayers(model, direction, id) {
  const faces = [];
  for (const element of model.elements ?? []) {
    const face = element?.faces?.[direction];
    if (!face || !Array.isArray(element.from) || !Array.isArray(element.to)) continue;
    const [ax, ay] = direction === 'up' || direction === 'down' ? [0, 2] : direction === 'north' || direction === 'south' ? [0, 1] : [2, 1];
    const extent = Math.abs(element.to[ax] - element.from[ax]) * Math.abs(element.to[ay] - element.from[ay]);
    const path = texturePath(resolveTexture(model.textures, face.texture));
    if (path) faces.push({path, tint: face.tintindex !== undefined && face.tintindex !== -1 ? tintMapFor(id) : null, extent});
  }
  if (!faces.length) return null;
  const full = faces.filter(face => face.extent >= 256);
  if (full.length) return full.map(({path, tint}) => ({path, tint}));
  const largest = faces.reduce((best, face) => face.extent > best.extent ? face : best);
  return [{path: largest.path, tint: largest.tint}];
}

async function colorMap(layers, decode, name) {
  const bytes = await layers.read(`${NS}textures/colormap/${name}.png`);
  if (!bytes) return null;
  try {
    const map = await decode(bytes, name);
    const x = Math.min(map.width - 1, Math.round(COLOR_MAP_DEFAULT.x * map.width / 256)), y = Math.min(map.height - 1, Math.round(COLOR_MAP_DEFAULT.y * map.height / 256)), o = (y * map.width + x) * 4;
    return map.data[o + 3] ? toHex([map.data[o], map.data[o + 1], map.data[o + 2]]) : null;
  } catch { return null; }
}

/** What the archive is: a client (game code beside the assets) or a resource pack (`pack.mcmeta`), and its
 * version as the archive states it. */
export async function describeJava(layers) {
  const version = await layers.json('version.json'), pack = await layers.json('pack.mcmeta');
  const client = layers.list('net/minecraft/', {extension: '.class'}).length > 0 || Boolean(version?.id);
  return {
    edition: 'java', kind: client ? 'game' : 'pack',
    version: typeof version?.id === 'string' ? version.id.slice(0, 64) : undefined,
    packFormat: Number.isInteger(pack?.pack?.pack_format) ? pack.pack.pack_format : undefined,
  };
}

/**
 * Reads the catalogue of a Java archive.
 * @param {import('./sources.mjs').ArchiveLayers} layers the archive, or a pack over the game it changes
 * @param {{decode, pictures, signal?, progress?, what?: {blocks?, items?, ui?}, changedOnly?: boolean}} options With
 *   `changedOnly`, only entries that take a picture from the first layer are listed (a pack read over its game). With
 *   `guess` (a pack read alone), pictures that no blockstate or item model claims are mapped by their file names.
 */
export async function readJavaAssets(layers, {decode, pictures, signal, progress = () => {}, what = {}, changedOnly = false, guess = false}) {
  const tints = {...DEFAULT_TINTS};
  for (const name of ['grass', 'foliage']) tints[name] = await colorMap(layers, decode, name) ?? tints[name];
  const animationOf = async path => {
    const meta = await layers.json(`${path}.mcmeta`), animation = meta?.animation;
    if (!animation || typeof animation !== 'object') return null;
    return {frameWidth: animation.width, frameHeight: animation.height, frametime: animation.frametime, frames: animation.frames, interpolate: animation.interpolate};
  };
  const builder = new CatalogBuilder({layers, decode, pictures, tints, animationOf, signal});
  const fromFirstLayer = paths => !changedOnly || paths.some(path => layers.layerOf(path.replace(/#.*$/, '')) === 0);
  const add = async spec => {
    if (!fromFirstLayer([...spec.side, ...(spec.top ?? [])].map(layer => layer.path))) { builder.skipped.unchanged++; return null; }
    return builder.add(spec);
  };

  // Specs are gathered first (only JSON is read), then their pictures decoded several at a time and the entries added.
  const changed = specs => specs.filter(spec => {
    if (fromFirstLayer([...spec.side, ...(spec.top ?? [])].map(layer => layer.path))) return true;
    builder.skipped.unchanged++; return false;
  });
  if (what.blocks !== false) {
    const ids = layers.list(`${NS}blockstates/`, {extension: '.json'}).filter(validId);
    const claimed = new Set(), itemsDefined = layers.list(`${NS}items/`, {extension: '.json'}).length > 0, specs = [];
    for (const id of ids) {
      const spec = await javaBlock(layers, id, itemsDefined);
      if (!spec) { builder.skipped.noPicture++; continue; }
      for (const layer of [...spec.side, ...(spec.top ?? [])]) claimed.add(layer.path);
      specs.push({key: `block/${id}`, kind: 'block', id, ...spec});
    }
    // A pack read alone usually changes pictures only: those no blockstate claims are mapped by file name.
    if (guess) specs.push(...guessedBlocks(layers, claimed));
    for (let stage = 0; stage < 10; stage++)
      specs.push({key: `effect/destroy_stage_${stage}`, kind: 'effect', id: `destroy_stage_${stage}`, category: 'Effects', side: [{path: `${NS}textures/block/destroy_stage_${stage}.png`, tint: null}]});
    await builder.addAll(changed(specs), {phase: 'blocks', progress});
  }
  if (what.items !== false) {
    const itemIds = layers.list(`${NS}items/`, {extension: '.json'}).filter(validId);
    const modelIds = layers.list(`${NS}models/item/`, {extension: '.json'}).filter(validId);
    const ids = itemIds.length ? itemIds : modelIds, claimed = new Set(), specs = [];
    for (const id of ids) {
      const textures = await flatItem(layers, id, itemIds.length > 0);
      if (!textures) { builder.skipped.noPicture++; continue; }
      textures.forEach(path => claimed.add(path));
      specs.push({key: `item/${id}`, kind: 'item', id, side: textures.map(path => ({path, tint: null}))});
    }
    if (guess) for (const name of layers.list(`${NS}textures/item/`, {extension: '.png'}).filter(validId)) {
      const path = `${NS}textures/item/${name}.png`;
      if (!claimed.has(path)) specs.push({key: `item/${name}`, kind: 'item', id: name, side: [{path, tint: null}], guessed: true});
    }
    await builder.addAll(changed(specs), {phase: 'items', progress});
  }
  if (what.ui !== false) {
    progress({phase: 'interface', done: 0, total: 1});
    await readSprites({layers, builder, add, decode, sprite: key => [`${NS}textures/gui/sprites/${JAVA_SPRITES[key]}.png`], sheet: name => `${NS}textures/gui/${name}.png`});
  }
  if (what.skins !== false && !changedOnly) await readPlayerSkins(layers, builder);
  return {builder, tints};
}

const PLAYER_SKINS = `${NS}textures/entity/player/`;
/**
 * The game's own player skins, the ones it gives a player who has none (docs/GAME-ART.md, "The game's own skins"): each
 * name under `entity/player/` once, an entry of kind `skin` whose picture is its skin for classic arms (`wide/`) and,
 * where the game has both, `slim` its skin for slim arms; a skin the game has for slim arms only is that picture, with
 * `arms: 'slim'`. Versions before those folders keep one skin at `entity/<DEFAULT_SKIN>.png`. A picture that is not a
 * skin's size is left out. Names and pictures are read from the archive: the app knows none of them.
 */
async function readPlayerSkins(layers, builder) {
  const names = arms => layers.list(`${PLAYER_SKINS}${arms}/`, {extension: '.png'}).filter(validId);
  const wide = new Set(names('wide')), slim = new Set(names('slim'));
  const skins = [...new Set([...wide, ...slim])].sort().map(id => ({id, classic: wide.has(id) ? `${PLAYER_SKINS}wide/${id}.png` : null, slim: slim.has(id) ? `${PLAYER_SKINS}slim/${id}.png` : null}));
  if (!skins.length) skins.push({id: DEFAULT_SKIN, classic: `${NS}textures/entity/${DEFAULT_SKIN}.png`, slim: null});
  const skinSized = picture => picture.width >= 64 && picture.width % 64 === 0 && (picture.height === picture.width || picture.height * 2 === picture.width);
  for (const {id, classic, slim: thin} of skins) {
    const read = async path => {
      const texture = path ? await builder.texture(path) : null;
      return texture && skinSized(texture.picture) ? texture.picture : null;
    };
    const [wideSkin, slimSkin] = await Promise.all([read(classic), read(thin)]);
    const main = wideSkin ?? slimSkin;
    if (!main || builder.keys.has(`skin/${id}`)) continue;
    const {transparency, mean} = analyse(main);
    const entry = {key: `skin/${id}`, kind: 'skin', id, name: displayName(id), category: 'Skins', picture: await builder.pictures.add(main), width: main.width, height: main.height,
      arms: wideSkin ? 'classic' : 'slim', transparency, mean: toHex(mean)};
    if (wideSkin && slimSkin) entry.slim = {picture: await builder.pictures.add(slimSkin), width: slimSkin.width, height: slimSkin.height};
    builder.keys.add(entry.key); builder.entries.push(entry);
  }
}

/** The pictures of an item drawn flat (its model's layers, bottom first), or null for an item drawn as a block or
 * by the game's code. */
async function flatItem(layers, id, itemsDefined) {
  const ref = itemsDefined ? itemModelRef(await layers.json(`${NS}items/${id}.json`)) : `minecraft:item/${id}`;
  const model = ref ? await resolveModel(layers, ref) : null;
  if (!model?.chain.some(name => name === 'builtin/generated' || name === 'item/generated' || name === 'item/handheld')) return null;
  const textures = Object.keys(model.textures).filter(name => /^layer\d$/.test(name)).sort()
    .map(name => texturePath(resolveTexture(model.textures, model.textures[name]))).filter(Boolean);
  return textures.length ? textures : null;
}

/** The side (and top) layers of one block. The side is the model's face toward the viewer in the chosen state, else
 * another upright face; a block with no upright face that the game shows flat in the hand (a pane post, a coral fan,
 * a sign) shows that picture; else its upper face (a thing lying flat); else its particle picture, marked
 * approximate (a block the game draws in code: a chest, a bed, a banner). A wall-mounted variant looks for its
 * standing block's item. */
async function javaBlock(layers, id, itemsDefined) {
  const state = await layers.json(`${NS}blockstates/${id}.json`), variant = chooseVariant(state);
  if (!variant?.model) return null;
  const model = await resolveModel(layers, variant.model);
  const viewer = facingAfterTurn('south', variant.y);
  const top = model.elements && !variant.x ? faceLayers(model, 'up', id) ?? undefined : undefined;
  const side = model.elements ? faceLayers(model, viewer, id) ?? DIRECTIONS.map(d => faceLayers(model, d, id)).find(Boolean) : null;
  if (side) return {side, top};
  const tint = tintedWithoutIndex(id) ? tintMapFor(id) : null;
  const item = await flatItem(layers, id, itemsDefined) ?? (id.includes('_wall_') ? await flatItem(layers, id.replace('_wall_', '_'), itemsDefined) : null);
  if (item) return {side: item.map(path => ({path, tint}))};
  if (top) return {side: top};
  const particle = texturePath(resolveTexture(model.textures, model.textures.particle));
  // A liquid has no model but its picture, which is no approximation.
  return particle ? {side: [{path: particle, tint}], approximate: !/^(?:lava|water|bubble_column)$/.test(id)} : null;
}

/** Blocks for pictures no blockstate claimed: `x.png` is block x; `x_side` and `x_top` are its side and top. */
function* guessedBlocks(layers, claimed) {
  const names = layers.list(`${NS}textures/block/`, {extension: '.png'}).filter(validId), all = new Set(names);
  const path = name => `${NS}textures/block/${name}.png`;
  for (const name of names) {
    if (claimed.has(path(name)) || /^destroy_stage_\d$/.test(name)) continue;
    const base = name.replace(/_(?:side|top)$/, '');
    if (base !== name && (all.has(base) || name.endsWith('_top') && all.has(`${base}_side`))) continue;
    if (/_(?:bottom|front|back|end|overlay|inner|outer|particle|stage\d+|flow|still|on|off)$/.test(base) && base === name) continue;
    yield {key: `block/${base}`, kind: 'block', id: base, side: [{path: path(name), tint: null}], top: all.has(`${base}_top`) && name !== `${base}_top` ? [{path: path(`${base}_top`), tint: null}] : undefined, guessed: true};
  }
}

/** The model an item definition shows by default: the first plain model in it, conditions and selections taking
 * their fallback or first case. */
function itemModelRef(definition) {
  const visit = (node, depth) => {
    if (!node || typeof node !== 'object' || depth > 16) return null;
    if (typeof node.model === 'string' && /(?:^|:)model$/.test(node.type ?? 'model')) return node.model;
    for (const key of ['model', 'fallback', 'on_false', 'on_true', 'cases', 'entries', 'models']) {
      const value = node[key];
      for (const child of Array.isArray(value) ? value : [value]) { const found = visit(child?.model && typeof child.model === 'object' ? child.model : child, depth + 1); if (found) return found; }
    }
    return null;
  };
  return visit(definition?.model, 0);
}

