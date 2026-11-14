/** The mobs of a Bedrock resource pack: what each is called, which shapes it has, which pictures it can wear and
 * how they layer, read from its client entity files, render controllers and animations (docs/GAME-ART.md, Shapes).
 *
 * A mob is listed once, under `mob/<id>`, from the newest of its entity files. Its look is chosen by `choices`
 * (a baby, a sheared sheep, a villager's biome, profession and level, a horse's coat and markings), each a query
 * or variable of the game's own expressions with the values that change what is drawn. A look resolves to one
 * shape (a geometry, its hidden parts and its standing pose) and the pictures the game draws on it, bottom first;
 * `composeLayers` makes them one picture, so a character is one texture. Pure functions on parsed JSON. */

import {evaluate, truthy, isReference, namesIn, MolangError} from './shapes-molang.mjs';
import {resolveGeometry, geometryToBoxModel, ShapeError} from './shapes.mjs';
import {assembledShape, movedShape} from './shapes-poses.mjs';
import {displayName as catalogName, parseHex} from './catalog.mjs';
import {over, scaleNearest, tinted} from './pictures.mjs';

const MAX_CONTROLLER_DEPTH = 4, MAX_OPTIONS = 64;

const lower = value => typeof value === 'string' ? value.toLowerCase() : value;
const lowerKeys = object => new Map(object && typeof object === 'object' ? Object.entries(object).map(([key, value]) => [lower(key), value]) : []);
/** Sections (`render_controllers`, `animations`, `animation_controllers`) of many files, by lower-case id. */
function sections(files, key) {
  const out = new Map();
  for (const file of files) {
    const json = file?.json ?? file;
    const section = json?.[key];
    if (section && typeof section === 'object') for (const id of Object.keys(section).sort()) out.set(lower(id), section[id]);
  }
  return out;
}
const versionKey = version => (typeof version === 'string' ? version : '').split('.').map(part => Number.parseInt(part, 10) || 0);
const newer = (a, b) => { const x = versionKey(a), y = versionKey(b); for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0); return false; };

/** A game id named as the catalogue names blocks and items (catalog.mjs): "zombie_villager" → "Zombie Villager",
 * camel case and digits split first ("base2" → "Base 2"). */
export function displayName(id) {
  return catalogName(String(id).replace(/^[a-z0-9_.-]+:/, '').replace(/([a-z])([A-Z])/g, '$1_$2').replace(/([A-Za-z])(\d)/g, '$1_$2').replace(/[.\s]+/g, '_').toLowerCase());
}

/** Reads the mobs of a pack. `entities`, `renderControllers`, `animations` and `animationControllers` are parsed
 * files (`{name, json}` or the JSON itself); `geometries` is collectGeometries' map. */
export function readMobShapes({entities = [], renderControllers = [], animations = [], animationControllers = [], geometries}, {choices = true} = {}) {
  const context = {
    renderControllers: sections(renderControllers, 'render_controllers'),
    animations: sections(animations, 'animations'),
    animationControllers: sections(animationControllers, 'animation_controllers'),
    geometries,
  };
  const problems = [], chosen = new Map();
  entities.forEach((file, order) => {
    const json = file?.json ?? file, name = file?.name ?? String(order);
    const description = json?.['minecraft:client_entity']?.description;
    if (!description || typeof description.identifier !== 'string') { problems.push({code: 'notAnEntity', source: name}); return; }
    const entity = readEntity(description, name);
    const known = chosen.get(entity.identifier);
    if (!known || newer(entity.minEngine, known.minEngine)) chosen.set(entity.identifier, entity);
  });
  // An id ending in _v2 is the newer form of the id without it: only the newer is listed.
  for (const identifier of [...chosen.keys()]) {
    const base = identifier.replace(/_v\d+$/, '');
    if (base !== identifier && chosen.has(base)) chosen.delete(base);
  }
  const mobs = [];
  for (const entity of [...chosen.values()].sort((a, b) => a.id < b.id ? -1 : a.id > b.id ? 1 : 0)) {
    if (!entity.geometry.size || !entity.renderControllers.length) continue;
    const mob = {key: `mob/${entity.id}`, id: entity.id, identifier: entity.identifier, name: displayName(entity.identifier.replace(/_v\d+$/, '')),
      kind: entity.spawnEgg ? 'mob' : 'other', source: entity.source, entity};
    const {domains, pinned} = namesOfLooks(mob, context);
    // A variable worked out from the entity's properties (a climate), which only the game's server knows, starts
    // at its array's first picture; one the scripts work out from queries keeps their resting answer.
    entity.pinned = entity.scripts.some(script => /\bq(?:uery)?\.property\s*\(/i.test(String(script))) ? pinned : new Set();
    mob.choices = choices ? choicesOf(mob, context, domains) : null;
    mobs.push(mob);
  }
  return {mobs, problems, context};
}

function readEntity(description, source) {
  const identifier = description.identifier.toLowerCase();
  const scripts = description.scripts && typeof description.scripts === 'object' ? description.scripts : {};
  const list = value => Array.isArray(value) ? value : typeof value === 'string' ? [value] : [];
  return {
    identifier, source, id: identifier.replace(/^[^:]*:/, '').replace(/_v\d+$/, ''), description,
    minEngine: description.min_engine_version ?? '',
    textures: lowerKeys(description.textures), geometry: lowerKeys(description.geometry), animations: lowerKeys(description.animations),
    renderControllers: list(description.render_controllers), animate: list(scripts.animate),
    animationControllers: list(description.animation_controllers),
    scripts: [...list(scripts.initialize), ...list(scripts.pre_animation)],
    spawnEgg: description.spawn_egg != null,
  };
}

// ---- looks

/** Queries whose resting answer is not 0: a mob at full health, alive, standing on the ground. */
const RESTING = Object.freeze({health: 1000, max_health: 1000, is_alive: 1, is_on_ground: 1,
  // The angle the game gives a tail in its code (a wolf's): down and back at rest, raised when tamed or angry.
  tail_angle: query => query('is_angry') ? 1.5393804 : query('is_tamed') ? 0.55 * Math.PI : Math.PI / 5});
/** What the game draws when an entity names a render controller it does not define. */
const DEFAULT_CONTROLLER = Object.freeze({geometry: 'Geometry.default', textures: ['Texture.default']});

const entryOf = entry => typeof entry === 'string' ? [entry, null] : entry && typeof entry === 'object' ? Object.entries(entry)[0] ?? [null, null] : [null, null];

/** The state a look is evaluated in: queries and variables from the selection (`{"query.is_baby": 1}`), every
 * other query at rest, the entity's own scripts run first. A variable that picks a picture from an array and that
 * the scripts work out from the entity's properties (which only the game's server knows, such as a climate)
 * starts at the array's first picture. */
function scopeFor(entity, selection) {
  const values = new Map(Object.entries(selection).map(([key, value]) => [lower(key).replace(/^q\./, 'query.').replace(/^v\./, 'variable.'), value]));
  const variables = new Map();
  const query = name => { const own = values.get(`query.${name}`) ?? RESTING[name] ?? 0; return typeof own === 'function' ? own(query) : own; };
  for (const script of entity.scripts) { try { evaluate(script, {query, variables}); } catch (error) { if (!(error instanceof MolangError)) throw error; } }
  for (const name of entity.pinned ?? []) variables.set(name.slice(9), 0);
  for (const [key, value] of values) if (key.startsWith('variable.')) variables.set(key.slice(9), value);
  return {query, variables};
}
const safely = (source, scope, fallback) => { try { return evaluate(source, scope); } catch (error) { if (error instanceof MolangError) return fallback; throw error; } };

/** What the game draws for a selection, without building the shape: `{geometry, layers, visibility, overlays,
 * warnings}`. `layers` are texture paths, bottom first; `visibility` the main controller's part rules;
 * `overlays` the other shapes drawn with it, `{geometry, layers, visibility}` (`layers` null when they wear the
 * main picture). */
export function resolveLook(mob, context, selection = {}) {
  const {entity} = mob, scope = scopeFor(entity, selection), warnings = [];
  const passes = [];
  for (const entry of entity.renderControllers) {
    const [name, condition] = entryOf(entry);
    if (!name || (condition != null && !truthy(safely(condition, scope, 0)))) continue;
    let controller = context.renderControllers.get(lower(name));
    if (!controller) { warnings.push({code: 'missingRenderController', name}); controller = DEFAULT_CONTROLLER; }
    // A picture the game scrolls across its shape every frame (a breeze's wind, a charged creeper's glow) cannot be
    // drawn still without reading as something else: it is left out.
    if (controller.uv_anim) { warnings.push({code: 'scrollingLeftOut', controller: name}); continue; }
    const local = {...scope, arrays: arraysOf(controller)};
    const geometryRef = safely(controller.geometry ?? 'Geometry.default', local, null);
    const geometry = isReference(geometryRef) && geometryRef.kind === 'geometry' ? entity.geometry.get(geometryRef.name) : null;
    const textures = [];
    for (const source of Array.isArray(controller.textures) ? controller.textures : []) {
      const ref = safely(source, local, null);
      const path = isReference(ref) && ref.kind === 'texture' ? entity.textures.get(ref.name) : null;
      if (typeof path === 'string') textures.push(path); else warnings.push({code: 'missingTexture', expression: String(source).slice(0, 120)});
    }
    const visibility = [];
    for (const rule of Array.isArray(controller.part_visibility) ? controller.part_visibility : []) {
      for (const [pattern, expression] of Object.entries(rule ?? {})) visibility.push([pattern, truthy(safely(expression, local, 1))]);
    }
    if (!hidesEverything(visibility)) passes.push({name, geometry, own: geometryRef?.name === 'default' || geometryRef?.name === 'baby', textures, visibility});
  }
  // The mob is the first pass that draws a whole shape, its own (`Geometry.default` or the baby's) before any
  // other: a pass that hides all but a few parts is an overlay (a saddle), and so is a second shape (clothes over a
  // skeleton, a slime's outer body). Passes over the same shape add their pictures on top (a villager's profession
  // and level, a horse's markings, a saddle); another shape is merged onto the parts of the same name.
  const whole = pass => typeof pass.geometry === 'string' && !pass.visibility.some(([pattern, shown]) => pattern === '*' && !shown);
  const main = passes.find(pass => whole(pass) && pass.own) ?? passes.find(whole) ?? passes.find(pass => typeof pass.geometry === 'string');
  if (!main) return {geometry: null, layers: [], visibility: [], overlays: [], warnings: [...warnings, {code: 'noShape'}]};
  const layers = [...main.textures], overlays = [];
  for (const pass of passes) {
    if (pass === main) continue;
    if (pass.geometry === main.geometry || pass.geometry == null) {
      if (pass.visibility.some(([, shown]) => !shown)) warnings.push({code: 'partialLayer', controller: pass.name});
      for (const path of pass.textures) if (layers.at(-1) !== path) layers.push(path);
    } else {
      const same = pass.textures.length > 0 && pass.textures.every(path => main.textures.includes(path));
      overlays.push({geometry: pass.geometry, layers: same ? null : pass.textures, visibility: pass.visibility});
    }
  }
  return {geometry: main.geometry, layers, visibility: main.visibility, overlays, warnings};
}

/** A main shape and the shapes drawn over it as one geometry wearing one picture. An overlay with a picture of
 * its own gets a region of the picture below the ones before it (its texture coordinates moved down); its bones
 * join the main bones of the same name, so a slightly larger copy of a box becomes a second layer. `pictures`
 * says where each picture goes: `[{layers, at: {u, v}, size: {w, h}}]` in the shape's texels. */
export function mergeOverlays(main, overlays) {
  const base = main.texture ?? {w: 64, h: 64};
  const pictures = [{layers: null, at: {u: 0, v: 0}, size: {w: base.w, h: base.h}}];
  let height = base.h, width = base.w;
  const bones = main.bones.filter(bone => bone && typeof bone.name === 'string').map(bone => ({...bone, cubes: Array.isArray(bone.cubes) ? [...bone.cubes] : []}));
  const byName = new Map(bones.map(bone => [bone.name.toLowerCase(), bone]));
  for (const {resolved, layers, visibility} of overlays) {
    let shift = 0;
    if (layers) {
      const size = resolved.texture ?? base;
      shift = height;
      pictures.push({layers, at: {u: 0, v: shift}, size: {w: size.w, h: size.h}});
      height += size.h; width = Math.max(width, size.w);
    }
    for (const bone of resolved.bones) {
      if (!bone || typeof bone.name !== 'string' || !visible(visibility, bone.name)) continue;
      // A cube keeps the mirror and inflation its own bone gave it when it joins another bone.
      const cubes = (Array.isArray(bone.cubes) ? bone.cubes : []).filter(cube => cube && typeof cube === 'object')
        .map(cube => ({...(shift ? movedUV(cube, shift) : cube), mirror: typeof cube.mirror === 'boolean' ? cube.mirror : bone.mirror === true,
          inflate: typeof cube.inflate === 'number' ? cube.inflate : typeof bone.inflate === 'number' ? bone.inflate : 0}));
      const known = byName.get(bone.name.toLowerCase());
      if (known) { if (bone.neverRender !== true) known.cubes.push(...cubes); continue; }
      const added = {...bone, cubes, parent: bone.parent && byName.has(String(bone.parent).toLowerCase()) ? byName.get(String(bone.parent).toLowerCase()).name : null};
      bones.push(added); byName.set(bone.name.toLowerCase(), added);
    }
  }
  return {resolved: {...main, texture: pictures.length > 1 ? {w: width, h: height} : main.texture, bones}, pictures};
}
function movedUV(cube, shift) {
  if (!cube || typeof cube !== 'object') return cube;
  if (Array.isArray(cube.uv)) return {...cube, uv: [cube.uv[0], cube.uv[1] + shift]};
  if (cube.uv && typeof cube.uv === 'object') return {...cube, uv: Object.fromEntries(Object.entries(cube.uv).map(([face, value]) => [face, Array.isArray(value?.uv) ? {...value, uv: [value.uv[0], value.uv[1] + shift]} : value]))};
  return cube;
}

/** A controller's arrays of textures, geometries and materials, by lower-case name without `array.`. */
function arraysOf(controller) {
  const arrays = {};
  for (const group of Object.values(controller.arrays ?? {})) for (const [key, value] of Object.entries(group ?? {})) arrays[lower(key).replace(/^array\./, '')] = Array.isArray(value) ? value : [];
  return arrays;
}

/** Rules that end by hiding every bone (`"*": false` with nothing shown after it). */
const hidesEverything = rules => {
  const at = rules.findLastIndex(([pattern]) => pattern === '*');
  return at >= 0 && !rules[at][1] && !rules.slice(at + 1).some(([, shown]) => shown);
};

/** Whether a bone is drawn under a controller's part rules: the last rule whose pattern (with `*` wildcards)
 * matches its name wins; a bone no rule names is drawn. */
export function visible(rules, bone) {
  let shown = true;
  for (const [pattern, value] of rules) if (wildcard(pattern).test(bone)) shown = value;
  return shown;
}
const patterns = new Map();
function wildcard(pattern) {
  if (!patterns.has(pattern)) {
    if (patterns.size > 256) patterns.clear();
    patterns.set(pattern, new RegExp(`^${String(pattern).split('*').map(part => part.replace(/[.+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`, 'i'));
  }
  return patterns.get(pattern);
}

/** A look as a box model: `{key, name, selection, geometry, pictures, model, warnings}`. `pictures` are the
 * texture paths to compose and where each goes (composeLook). Throws ShapeError when the look has no shape that
 * can be drawn. */
export function mobLook(mob, context, selection = {}, {steps = 8} = {}) {
  const look = resolveLook(mob, context, selection);
  if (!look.geometry) throw new ShapeError('noShape', {mob: mob.key});
  const overlays = [], warnings = [...look.warnings];
  for (const overlay of look.overlays) {
    try { overlays.push({...overlay, resolved: resolveGeometry(context.geometries, overlay.geometry)}); }
    catch (error) { if (!(error instanceof ShapeError)) throw error; warnings.push({code: 'overlayLeftOut', geometry: overlay.geometry, reason: error.code}); }
  }
  const merged = mergeOverlays(resolveGeometry(context.geometries, look.geometry), overlays), pictures = merged.pictures;
  pictures[0].layers = look.layers;
  // A shape the game assembles in its code is put together by hand, with a rest pose of its own; bones the game
  // moves in its code are moved by hand (shapes-poses.mjs).
  const assembled = assembledShape(merged.resolved), moves = assembled ? {resolved: assembled, moved: []} : movedShape(merged.resolved), resolved = moves.resolved;
  if (moves.moved.length) warnings.push({code: 'moved', geometry: look.geometry, bones: moves.moved});
  for (const region of pictures) {
    const tints = tintsOf(mob, region.layers, selection);
    if (tints.some(Boolean)) region.tints = tints;
  }
  const pose = assembled ? {bones: new Map(), warnings: [{code: 'assembled', geometry: look.geometry}]} : restPose(mob, context, selection, resolved);
  const converted = geometryToBoxModel(resolved, {name: mob.name, steps, pose: pose.bones, hidden: bone => !visible(look.visibility, bone)});
  return {key: mob.key, name: mob.name, selection, geometry: look.geometry, pictures, model: converted.model, warnings: [...warnings, ...pose.warnings, ...converted.warnings]};
}

/** The one picture of a look: each region's layers composed, the regions stacked at the finest density any of
 * them has. `decoded(path)` gives a decoded picture or null. Null when no layer could be read. */
export function composeLook(look, decoded) {
  const regions = look.pictures.map(region => ({region, picture: composeLayers(region.layers.map(decoded), region.tints)}));
  const texture = look.model.texture;
  const density = Math.max(1, ...regions.filter(r => r.picture).map(({region, picture}) => Math.max(picture.width / region.size.w, picture.height / region.size.h)));
  if (!regions.some(r => r.picture)) return null;
  const width = Math.round(texture.w * density), height = Math.round(texture.h * density);
  const out = new Uint8ClampedArray(width * height * 4);
  for (const {region, picture} of regions) {
    if (!picture) continue;
    const x0 = Math.round(region.at.u * density), y0 = Math.round(region.at.v * density);
    const scaled = scaleNearest(picture, Math.round(region.size.w * density), Math.round(region.size.h * density));
    const row = Math.min(scaled.width, width - x0) * 4;
    for (let y = 0; y < scaled.height && y0 + y < height; y++) out.set(scaled.data.subarray(y * scaled.width * 4, y * scaled.width * 4 + row), ((y0 + y) * width + x0) * 4);
  }
  return {width, height, data: out};
}

// ---- what a mob needs

/** Everything of a pack that one mob's looks are made from, as plain JSON: its entity description, the render
 * controllers it names, the animations and animation controllers it plays (only what the standing pose reads: each
 * bone's rotation at the start), and its geometries with their parents. `readMobShapes` on it, with these as the
 * only files, gives the same mob and the same looks as on the whole pack; a store keeps it so a look can be made
 * when a person picks it (docs/GAME-ART.md, Characters). Texture paths are left as they are. */
export function mobLookData(mob, context) {
  const {entity} = mob, pick = (map, ids) => Object.fromEntries([...new Set(ids)].filter(id => map.has(id)).sort().map(id => [id, map.get(id)]));
  const controllerIds = entity.renderControllers.map(entry => lower(entryOf(entry)[0])).filter(Boolean);
  const playable = [...entity.animations.values(), ...entity.animate.map(entry => entryOf(entry)[0]), ...entity.animationControllers.map(entry => entryOf(entry)[1])].filter(id => typeof id === 'string').map(lower);
  const animations = Object.fromEntries(Object.entries(pick(context.animations, playable)).map(([id, animation]) => [id, {bones: Object.fromEntries(
    Object.entries(animation?.bones ?? {}).map(([bone, channels]) => [bone, firstFrame(channels?.rotation)]).filter(([, rotation]) => rotation != null).map(([bone, rotation]) => [bone, {rotation}]))}]));
  const animationControllers = Object.fromEntries(Object.entries(pick(context.animationControllers, playable)).map(([id, controller]) => [id, {
    ...(controller.initial_state ? {initial_state: controller.initial_state} : {}),
    states: Object.fromEntries(Object.entries(controller.states ?? {}).map(([name, state]) => [name, {animations: state?.animations ?? [], transitions: state?.transitions ?? []}]))}]));
  const geometries = [];
  for (const start of entity.geometry.values()) for (let id = start; typeof id === 'string' && !geometries.some(known => known.identifier === id);) {
    const known = context.geometries.get(id);
    if (!known) break;
    geometries.push(known); id = known.parent;
  }
  return {entity: entity.description, renderControllers: pick(context.renderControllers, controllerIds), animations, animationControllers,
    geometries: geometries.sort((a, b) => a.identifier < b.identifier ? -1 : 1)};
}
/** The mob and the context to make its looks, from `mobLookData`. */
export function mobFromLookData(data, {choices = false} = {}) {
  const {mobs, context} = readMobShapes({entities: [{'minecraft:client_entity': {description: data.entity}}],
    renderControllers: [{render_controllers: data.renderControllers}], animations: [{animations: data.animations}],
    animationControllers: [{animation_controllers: data.animationControllers}], geometries: new Map(data.geometries.map(entry => [entry.identifier, entry]))}, {choices});
  return {mob: mobs[0] ?? null, context};
}

// ---- choices

const humanChoice = name => displayName(name.replace(/^(?:query|variable)\./, '').replace(/^(?:is|has)_/, '').replace(/(?:^|_)(?:index|id)$/, '')) || 'Variant';
/** The queries and variables an entity's controllers read, each with the values worth trying: booleans
 * (`query.is_baby`), the indices of the picture and shape arrays they pick from (named after the pictures, an
 * array of baby pictures only when there is no other), and values an expression compares them with. `pinned` are
 * the variables that index an array. */
function namesOfLooks(mob, context) {
  const {entity} = mob, sources = [];
  const domains = new Map(), pinned = new Set();
  const want = (name, value, label) => {
    if (!domains.has(name)) domains.set(name, new Map([[0, null]]));
    const options = domains.get(name);
    if (options.size < MAX_OPTIONS && (!options.has(value) || (label && !options.get(value)))) options.set(value, label ?? options.get(value) ?? null);
  };
  for (const entry of entity.renderControllers) {
    const [name, condition] = entryOf(entry);
    if (condition != null) sources.push({source: condition, arrays: {}});
    const controller = name && context.renderControllers.get(lower(name));
    if (!controller) continue;
    const arrays = arraysOf(controller);
    for (const source of [controller.geometry, ...(Array.isArray(controller.textures) ? controller.textures : []), ...(Array.isArray(controller.part_visibility) ? controller.part_visibility.flatMap(rule => Object.values(rule ?? {})) : [])]) {
      if (typeof source === 'string') sources.push({source, arrays});
    }
  }
  for (const {source, arrays} of sources) {
    let names;
    try { names = namesIn(source); } catch (error) { if (error instanceof MolangError) continue; throw error; }
    for (const [name, used] of names.indexes) {
      if (name.startsWith('variable.')) pinned.add(name);
      const named = [...used].sort((a, b) => /baby/.test(a) - /baby/.test(b) || (a < b ? -1 : 1));
      const array = arrays[named[0]] ?? [];
      array.forEach((element, index) => want(name, index, typeof element === 'string' && /^texture\.\w+$/i.test(element) ? displayName(element.slice(8)) : null));
    }
    for (const name of names.reads) if (/^(?:query|variable)\.(?:is|has)_/.test(name)) want(name, 1, null);
    for (const [name, value] of names.compares) want(name, value, null);
  }
  return {domains, pinned};
}

/** The choices that change what is drawn. A value that draws the same as the default, or nothing at all (a
 * spectator, a mob shown in a menu), is not offered. */
function choicesOf(mob, context, domains) {
  const signature = selection => {
    const look = resolveLook(mob, context, selection);
    if (!look.geometry) return null;
    try { mobLook(mob, context, selection); } catch (error) { if (error instanceof ShapeError) return null; throw error; }
    return JSON.stringify([look.geometry, look.layers, look.visibility, look.extra]);
  };
  const base = signature({}), resting = scopeFor(mob.entity, {});
  const choices = [];
  for (const [name, options] of [...domains].sort(([a], [b]) => a < b ? -1 : 1)) {
    // The value a look has when nothing is chosen: a query's resting answer, or what the scripts make a variable.
    const own = name.startsWith('variable.') ? resting.variables.get(name.slice(9)) : resting.query(name.slice(6));
    const fallback = typeof own === 'number' && Number.isFinite(own) ? own : 0;
    if (!options.has(fallback)) options.set(fallback, null);
    const kept = [...options].sort(([a], [b]) => a - b).filter(([value]) => {
      if (value === fallback) return true;
      const other = signature({[name]: value});
      return other !== null && other !== base;
    });
    if (kept.length < 2) continue;
    const toggle = /^(?:query|variable)\.(?:is|has)_/.test(name) && kept.every(([value]) => value === 0 || value === 1);
    const named = kept.map(([value, label]) => {
      const picked = toggle ? null : pictureName(mob, context, {[name]: value}, kept.find(([other]) => other !== value)?.[0]);
      return picked ?? label ? {value, name: picked ?? label} : {value};
    });
    choices.push({id: name, name: humanChoice(name), kind: toggle ? 'toggle' : 'list', default: fallback, options: named});
  }
  return [...choices, ...tintRules(mob).map(rule => {
    const requires = rule.requires ?? (rule.texture ? wornWith(mob, context, choices, rule.texture) : null);
    return {id: rule.id, name: rule.name, kind: 'colour', default: rule.default, options: rule.options.map(option => ({...option})), ...(requires ? {requires: {...requires}} : {})};
  })];
}
/** The choice that puts a picture named for a tint on the mob (a horse's leather armour), when its default look
 * does not wear one: what must be chosen for that colour to show. */
function wornWith(mob, context, choices, pattern) {
  const keys = [...mob.entity.textures].filter(([key]) => pattern.test(key)).map(([, path]) => path);
  const wears = selection => resolveLook(mob, context, selection).layers.some(path => keys.includes(path));
  if (wears({})) return null;
  for (const choice of choices) for (const option of choice.options) if (option.value !== choice.default && wears({[choice.id]: option.value})) return {[choice.id]: option.value};
  return null;
}

/** An option named after what it picks: the entity's own name for the picture (or shape) that differs between
 * this option and another of the same choice ("farmer", "warm"); null when nothing names it. */
function pictureName(mob, context, selection, otherValue) {
  const {entity} = mob, [name] = Object.keys(selection);
  const look = resolveLook(mob, context, selection), other = resolveLook(mob, context, {[name]: otherValue ?? 0});
  const keyOf = (map, value) => [...map].filter(([, path]) => path === value).map(([key]) => key).sort()[0] ?? null;
  const changed = look.layers.find((path, index) => path !== other.layers[index]);
  if (changed) return displayName(keyOf(entity.textures, changed) ?? changed.split('/').at(-1)) || null;
  if (look.geometry !== other.geometry) return displayName(keyOf(entity.geometry, look.geometry) ?? look.geometry) || null;
  return null;
}

// ---- standing pose

/** The pose the game gives a mob standing still: the animations it always plays (its `animate` scripts and the
 * state its animation controllers settle in), evaluated at their start with every query at rest. Their rotations
 * add to the geometry's (`this` is the geometry's value, so "45 - this" sets 45). Their `position` and `scale`
 * are left out: drawn, the offsets the game's files give put a parrot's feet below its body and a wolf's head
 * beside it (the trial in docs/GAME-ART.md), while shapes without them read right. */
export function restPose(mob, context, selection, resolved) {
  const {entity} = mob, scope = scopeFor(entity, selection), warnings = [], bones = new Map();
  const geometryRotation = new Map(resolved.bones.filter(bone => bone && typeof bone.name === 'string').map(bone => [lower(bone.name), Array.isArray(bone.rotation) ? bone.rotation : [0, 0, 0]]));
  const visited = new Set();
  const play = (name, weight, depth) => {
    const id = entity.animations.get(lower(name)) ?? (lower(name).startsWith('controller.') ? name : null);
    if (!id || weight <= 0) return;
    const key = lower(id);
    if (visited.has(key)) return;
    visited.add(key);
    const animation = context.animations.get(key);
    if (animation) { apply(animation, weight); return; }
    const controller = context.animationControllers.get(key);
    if (!controller || depth >= MAX_CONTROLLER_DEPTH || !controller.states || typeof controller.states !== 'object') return;
    // The state the controller settles in: from its first, take each transition the default state allows.
    let stateName = controller.initial_state ?? 'default';
    for (const seen = new Set([stateName]); ;) {
      const transitions = Array.isArray(controller.states[stateName]?.transitions) ? controller.states[stateName].transitions : [];
      const next = transitions.map(entryOf).find(([target, condition]) => target && controller.states[target] && !seen.has(target) && truthy(safely(condition, scope, 0)))?.[0];
      if (!next) break;
      seen.add(next); stateName = next;
    }
    const state = controller.states[stateName];
    for (const entry of Array.isArray(state?.animations) ? state.animations : []) {
      const [child, condition] = entryOf(entry);
      if (child) play(child, condition == null ? 1 : weightOf(condition), depth + 1);
    }
  };
  const weightOf = condition => { const value = safely(condition, scope, 0); return typeof value === 'number' ? Math.max(0, Math.min(1, value)) : truthy(value) ? 1 : 0; };
  const apply = (animation, weight) => {
    for (const [boneName, channels] of Object.entries(animation.bones ?? {})) {
      const bone = lower(boneName), base = geometryRotation.get(bone) ?? [0, 0, 0];
      const value = firstFrame(channels?.rotation);
      if (value == null) continue;
      const vector = Array.isArray(value) ? value : [value, value, value];
      const numbers = vector.slice(0, 3).map((part, axis) => {
        const result = safely(part, {...scope, this: base[axis]}, 0);
        return typeof result === 'number' && Number.isFinite(result) ? result : 0;
      });
      if (!bones.has(bone)) bones.set(bone, {rotation: [0, 0, 0]});
      numbers.forEach((n, axis) => { bones.get(bone).rotation[axis] += n * weight; });
    }
  };
  for (const entry of entity.animate) {
    const [name, condition] = entryOf(entry);
    if (name) play(name, condition == null ? 1 : weightOf(condition), 0);
  }
  for (const entry of entity.animationControllers) { // the older list: {local name: controller id}
    const [, id] = entryOf(entry);
    if (typeof id === 'string') play(id, 1, 0);
  }
  for (const [bone, value] of [...bones]) if (value.rotation.every(n => Math.abs(n) < 1e-9)) bones.delete(bone);
  return {bones, warnings};
}
/** A channel's value at the animation's start: the value itself, or its earliest keyframe. */
function firstFrame(channel) {
  if (channel == null || typeof channel === 'number' || typeof channel === 'string' || Array.isArray(channel)) return channel ?? null;
  if (typeof channel !== 'object') return null;
  const times = Object.keys(channel).map(Number).filter(Number.isFinite).sort((a, b) => a - b);
  if (!times.length) return channel.post ?? channel.pre ?? channel.vector ?? null;
  const frame = channel[Object.keys(channel).find(key => Number(key) === times[0])];
  return Array.isArray(frame) || typeof frame !== 'object' ? frame : frame.post ?? frame.pre ?? null;
}

// ---- tints

/** The sixteen colours a mob's wool, collar or scales can be dyed, as the game draws them. */
export const DYE_COLOURS = Object.freeze([
  ['White', '#f9fffe'], ['Orange', '#f9801d'], ['Magenta', '#c74ebd'], ['Light blue', '#3ab3da'], ['Yellow', '#fed83d'], ['Lime', '#80c71f'],
  ['Pink', '#f38baa'], ['Grey', '#474f52'], ['Light grey', '#9d9d97'], ['Cyan', '#169c9c'], ['Purple', '#8932b8'], ['Blue', '#3c44aa'],
  ['Brown', '#835432'], ['Green', '#5e7c16'], ['Red', '#b02e26'], ['Black', '#1d1d21'],
].map(([name, color], value) => Object.freeze({value, name, color})));
const dyed = (offset = 0) => DYE_COLOURS.map(dye => ({...dye, value: dye.value + offset}));
/** Where the game multiplies a colour into a layer. Its materials do this, and no pack file says so: these rules are
 * the app's own. A rule applies to a mob by its id or by the name of one of its pictures, and to a layer either
 * where the layer keeps a tint mask in its alpha (`mask`: a sheep's wool, a tamed cat's or wolf's collar, leather
 * armour; only the masked part is coloured) or wholly (a tropical fish's body and pattern). `requires` says what
 * must be chosen for the colour to show. */
const TINT_RULES = Object.freeze([
  {id: 'tint.wool', name: 'Wool colour', mob: /^sheep$/, where: 'mask', options: dyed(), default: 0},
  {id: 'tint.collar', name: 'Collar colour', mob: /^(?:wolf|cat)$/, where: 'mask', options: dyed(), default: 14, requires: {'query.is_tamed': 1}},
  {id: 'tint.leather', name: 'Leather colour', texture: /leather/, where: 'mask', options: [{value: 0, name: 'Undyed', color: '#a06540'}, ...dyed(1)], default: 0},
  {id: 'tint.body', name: 'Body colour', mob: /^tropicalfish$/, layer: 0, where: 'all', options: dyed(), default: 1},
  {id: 'tint.pattern', name: 'Pattern colour', mob: /^tropicalfish$/, layer: 1, where: 'all', options: dyed(), default: 0},
]);
/** The tint rules that apply to a mob. */
export function tintRules(mob) {
  const keys = [...mob.entity.textures.keys()];
  return TINT_RULES.filter(rule => (rule.mob && rule.mob.test(mob.id)) || (rule.texture && keys.some(key => rule.texture.test(key))));
}
/** A chosen colour: an option's value, or any `#rrggbb`; anything else is the rule's default. */
function tintColour(rule, chosen) {
  if (typeof chosen === 'string' && /^#[0-9a-f]{6}$/i.test(chosen)) return chosen.toLowerCase();
  return (rule.options.find(option => option.value === chosen) ?? rule.options.find(option => option.value === rule.default)).color;
}
/** For each layer of a region, the tint the look gives it (`{color, where}`) or null. */
function tintsOf(mob, layers, selection) {
  const rules = tintRules(mob);
  return layers.map((path, index) => {
    const keys = [...mob.entity.textures].filter(([, value]) => value === path).map(([key]) => key);
    const rule = rules.find(r => r.layer !== undefined ? r.layer === index : r.texture ? keys.some(key => r.texture.test(key)) : true);
    return rule ? {color: tintColour(rule, selection[rule.id]), where: rule.where} : null;
  });
}
/** A layer with its tint multiplied in: wholly, or where its alpha mask marks the part the game colours (alpha
 * above half; the rest, kept at an alpha of 16 or less, is left as drawn). */
function tintLayer(picture, tint) {
  if (!tint) return picture;
  if (tint.where === 'all') return tinted(picture, parseHex(tint.color));
  if (!alphaIsMask(picture)) return picture;
  const [r, g, b] = parseHex(tint.color), data = new Uint8ClampedArray(picture.data);
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] < 128) continue;
    data[i] = data[i] * r / 255; data[i + 1] = data[i + 1] * g / 255; data[i + 2] = data[i + 2] * b / 255;
  }
  return {width: picture.width, height: picture.height, data};
}

// ---- pictures

/** Layered pictures as one: each drawn over the ones before it ("over" with straight alpha), every layer brought to
 * the size of the largest by nearest texel, with the tint the look gives it (`tints`, one per layer or null).
 * A picture is `{width, height, data}`, straight RGBA. */
export function composeLayers(pictures, tints = []) {
  const layers = pictures.map((layer, index) => layer && tintLayer(layer, tints[index])).filter(Boolean).map(layer => alphaIsMask(layer) ? opaqueWhereInked(layer) : layer);
  if (!layers.length) return null;
  const width = Math.max(...layers.map(p => p.width)), height = Math.max(...layers.map(p => p.height));
  return layers.reduce(over, {width, height, data: new Uint8ClampedArray(width * height * 4)});
}
function opaqueWhereInked(picture) {
  const data = new Uint8ClampedArray(picture.data);
  for (let i = 3; i < data.length; i += 4) if (data[i]) data[i] = 255;
  return {...picture, data};
}
/** Some of the game's pictures keep a tint mask in their alpha, which their material reads instead of
 * transparency: a sheep's wool is 255 (dyed) and its skin 1 to 16 (left alone), a tamed cat's collar 255 and the
 * rest 4. Such a picture, one with a twentieth or more of its visible pixels at an alpha of 16 or less and almost
 * none between 17 and 254 (which a translucent picture has), is drawn opaque wherever its alpha is not 0. */
export function alphaIsMask(picture) {
  let faint = 0, between = 0, visible = 0;
  for (let i = 3; i < picture.data.length; i += 4) {
    const a = picture.data[i];
    if (!a) continue;
    visible++;
    if (a <= 16) faint++; else if (a < 255) between++;
  }
  return visible > 0 && faint * 20 >= visible && between * 20 <= visible;
}
