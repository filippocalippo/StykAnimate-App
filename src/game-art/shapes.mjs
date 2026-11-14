/** Mob shapes: the game's geometry files (Bedrock Edition's `geometry.json`, every format version the game's
 * sample pack uses) turned into box models, the plain description of a character's shape that the engine builds a
 * box figure from (docs/GAME-ART.md, Shapes; the format is docs/BLOCKS.md's `_stykBox`).
 *
 * Pure functions on parsed JSON: no file is read and no picture is decoded here. The caller parses the files
 * (they may hold comments) and hands the objects over. Every result is the same for the same input, whatever the
 * order of keys in the objects. */

import {composeRotation, decomposeRotation, applyRotation, roundTexel, boxFaceRects, FACE_NAMES} from './shapes-space.mjs';

export const BOX_MODEL_VERSION = 1;
/** Bounds on what one geometry may hold before it is refused: far above any mob of the game (the largest has 60
 * bones and 160 cubes), low enough that a hostile file cannot make the converter do unbounded work, and within what
 * the engine reads (parts, cubes of a part and of a figure, texture side: docs/engine/boxes.md, Limits). */
export const SHAPE_LIMITS = Object.freeze({bones: 256, parts: 256, cubes: 1024, cubesPerPart: 64, inheritance: 16, texture: 1024, coordinate: 4096});

/** Inflation up to this much over a cube of the same box is a second skin layer (a hat over a head, a jacket over a
 * body); anything larger is a bigger box of its own (a sheep's fleece). */
const LAYER_INFLATE = 0.5;
/** The rest a hand gives what it holds (docs/engine/boxes.md, Items), within the hand's own: a quarter turn about the
 * upright axis, so an item joined with no facing of its own lies in the plane the arm swings in, its picture's right
 * (a tool's blade, which runs from the handle at the lower left to the tip at the upper right) forward and up at the
 * picture's own angle; out of a right hand its picture faces out, out of a left hand its mirror side does. */
export const HAND_REST = Object.freeze([0, -90, 0]);
/** A hand's rest: its bone's own, then what it holds turned within it as `HAND_REST` says. */
export const handRest = (rest = [0, 0, 0]) => decomposeRotation(multiply(composeRotation(rest), composeRotation(HAND_REST)));
/** The bones and locators that hold things: a figure joins an item to them. */
const HAND_BONES = /^(?:right|left)_?item$|^held_?item$|^(?:right|left)_?hand$/i;
/** Locators that are places to join a figure to (a hand, a seat). The game's other locators (leash points, particle
 * emitters, camera roots) are not, and are left out. */
const JOIN_LOCATORS = /^(?:(?:right|left)_?hand|(?:driver|back|front|rear|passenger)_?seat(?:_\d+)?|seat(?:_\d+)?)$/i;

const isNumber = value => typeof value === 'number' && Number.isFinite(value);
const vector = (value, fallback) => Array.isArray(value) && value.length === 3 && value.every(isNumber) ? value.slice() : fallback.slice();
const isZero = v => v.every(n => n === 0);

/** The game's coordinates to the model's: the game's front is −Z and ours +Z, and its space is the mirror image of
 * ours, so a point keeps X and Y and changes the sign of Z. A rotation `[rx, ry, rz]` (degrees, X applied first)
 * becomes `[rx, −ry, −rz]`: the game turns about X and Z clockwise seen from the axis, ours counter-clockwise, and
 * the mirror flips the sense about X and Y. */
export const gamePoint = ([x, y, z]) => [x, y, -z];
export const gameRotation = ([rx, ry, rz]) => [rx, -ry, -rz];

/** Every geometry in a set of parsed geometry files, by identifier. Both layouts are read: the format of 1.8 and
 * 1.10 (`"geometry.name": {...}`, with `"geometry.name:geometry.parent"` for inheritance and `texturewidth`) and
 * `minecraft:geometry` with `description` (1.12 and later). When an identifier appears twice, the file with the
 * newer format wins, and the earlier file in the given order when the formats are equal. */
export function collectGeometries(files) {
  const library = new Map(), problems = [];
  files.forEach((file, order) => {
    const json = file?.json ?? file, source = file?.name ?? String(order);
    if (!json || typeof json !== 'object') { problems.push({code: 'notGeometry', source}); return; }
    const format = typeof json.format_version === 'string' ? json.format_version : '';
    const add = (key, body, description = {}) => {
      if (typeof key !== 'string' || !body || typeof body !== 'object') return;
      const [identifier, parent = null, ...rest] = key.split(':').map(part => part.trim());
      if (!identifier.startsWith('geometry.') || rest.length) { problems.push({code: 'badIdentifier', source, identifier: key}); return; }
      const width = description.texture_width ?? body.texturewidth, height = description.texture_height ?? body.textureheight;
      const entry = {identifier, parent: parent || null, format, source, order,
        texture: isNumber(width) && isNumber(height) ? {w: width, h: height} : null,
        bones: Array.isArray(body.bones) ? body.bones : null};
      const known = library.get(identifier);
      if (known) {
        problems.push({code: 'duplicate', source, identifier, kept: newerFormat(format, known.format) ? source : known.source});
        if (!newerFormat(format, known.format)) return;
      }
      library.set(identifier, entry);
    };
    if (Array.isArray(json['minecraft:geometry'])) for (const geometry of json['minecraft:geometry']) add(geometry?.description?.identifier, geometry, geometry?.description ?? {});
    for (const key of Object.keys(json).sort()) if (key.startsWith('geometry.')) add(key, json[key]);
  });
  return {geometries: new Map([...library].sort(([a], [b]) => a < b ? -1 : a > b ? 1 : 0)), problems};
}
const versionParts = version => version.split('.').map(part => Number.parseInt(part, 10) || 0);
function newerFormat(a, b) {
  const x = versionParts(a), y = versionParts(b);
  for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}

/** One geometry with its inheritance applied: `{identifier, texture, bones}`. In the old format a geometry starts
 * as a copy of its parent. A bone it names that the parent has is merged into the parent's: its fields win and its
 * cubes are added (a sheep's fleece over its sheared body), unless it says `reset`, which replaces the parent's
 * bone (an enderman's long arms). Throws a coded error for a missing parent or a loop. */
export function resolveGeometry(geometries, identifier) {
  const chain = [];
  for (let id = identifier; id; id = geometries.get(id)?.parent) {
    const entry = geometries.get(id);
    if (!entry) throw shapeError(chain.length ? 'missingParent' : 'missingGeometry', {identifier: id});
    if (chain.includes(entry) || chain.length >= SHAPE_LIMITS.inheritance) throw shapeError('inheritanceLoop', {identifier});
    chain.push(entry);
  }
  let texture = null, bones = [];
  for (const entry of chain.reverse()) {
    if (entry.texture) texture = entry.texture;
    if (!entry.bones) continue;
    const merged = bones.map(bone => ({...bone}));
    for (const bone of entry.bones) {
      if (!bone || typeof bone.name !== 'string') continue;
      const at = merged.findIndex(known => typeof known?.name === 'string' && known.name.toLowerCase() === bone.name.toLowerCase());
      if (at < 0 || bone.reset === true) { if (at < 0) merged.push({...bone}); else merged[at] = {...bone}; continue; }
      const known = merged[at], cubes = [...(Array.isArray(known.cubes) ? known.cubes : [])];
      for (const cube of Array.isArray(bone.cubes) ? bone.cubes : []) if (!cubes.some(other => sameJSON(other, cube))) cubes.push(cube);
      merged[at] = {...known, ...bone, cubes};
    }
    bones = merged;
  }
  return {identifier, texture, bones};
}
const sameJSON = (a, b) => canonical(a) === canonical(b);
const canonical = value => Array.isArray(value) ? `[${value.map(canonical).join(',')}]`
  : value && typeof value === 'object' ? `{${Object.keys(value).sort().map(key => `${JSON.stringify(key)}:${canonical(value[key])}`).join(',')}}`
  : JSON.stringify(value);

export class ShapeError extends Error {
  constructor(code, details) { super(`Shape ${code}: ${JSON.stringify(details)}`); this.code = code; this.details = details; }
}
const shapeError = (code, details = {}) => new ShapeError(code, details);

/** A geometry as a box model (docs/BLOCKS.md, `_stykBox`), with what was left out or changed on the way.
 *
 * - `name`: the model's display name (the catalogue's mob name).
 * - `hidden(boneName)`: bones the game hides in the look being made (a saddle, a chest); their cubes and their
 *   descendants' are left out.
 * - `pose`: a Map from lower-case bone name to `{rotation}` in the game's terms, the standing pose its animations
 *   give it (shapes-catalogue's restPose), added to the bone's own rotation.
 * - `texture`: the texture size to assume when the geometry does not declare one (the picture's own size).
 * - `steps`: 8 or 16. */
export function geometryToBoxModel(resolved, {name, hidden = () => false, pose = null, texture: fallbackTexture = null, steps = 8} = {}) {
  const warnings = [];
  const warn = (code, details = {}) => warnings.push({code, ...details});
  const texture = resolved.texture ?? fallbackTexture ?? {w: 64, h: 64};
  if (!resolved.texture) warn('textureSizeAssumed', {w: texture.w, h: texture.h});
  if (!(texture.w >= 1 && texture.h >= 1 && texture.w <= SHAPE_LIMITS.texture && texture.h <= SHAPE_LIMITS.texture)) throw shapeError('textureSize', {identifier: resolved.identifier});
  const source = resolved.bones ?? [];
  if (source.length > SHAPE_LIMITS.bones) throw shapeError('tooManyBones', {identifier: resolved.identifier, count: source.length});
  const cubeCount = source.reduce((n, bone) => n + (Array.isArray(bone?.cubes) ? bone.cubes.length : 0), 0);
  if (cubeCount > SHAPE_LIMITS.cubes) throw shapeError('tooManyCubes', {identifier: resolved.identifier, count: cubeCount});

  // 1. Bones, by name, in the file's order; a repeated name keeps the first. The game's bone names do not depend
  //    on case ("leftItem" may hang from "leftarm"); a parent is written with the name of the bone it finds.
  const bones = [], byName = new Map(), byLowerName = new Map();
  for (const raw of source) {
    if (!raw || typeof raw.name !== 'string' || !raw.name) { warn('unnamedBone'); continue; }
    if (byLowerName.has(raw.name.toLowerCase())) { warn('duplicateBone', {bone: raw.name}); continue; }
    const bone = {raw, name: raw.name, parent: typeof raw.parent === 'string' && raw.parent ? raw.parent : null, children: []};
    bones.push(bone); byName.set(bone.name, bone); byLowerName.set(bone.name.toLowerCase(), bone);
  }
  for (const bone of bones) {
    if (!bone.parent) continue;
    const parent = byLowerName.get(bone.parent.toLowerCase());
    if (parent) bone.parent = parent.name; else { warn('missingParent', {bone: bone.name, parent: bone.parent}); bone.parent = null; }
  }
  for (const bone of bones) { // a loop in the parents is cut at the bone that closes it
    const seen = new Set([bone]);
    for (let up = byName.get(bone.parent); up; up = byName.get(up.parent)) {
      if (seen.has(up)) { warn('parentLoop', {bone: bone.name}); bone.parent = null; break; }
      seen.add(up);
    }
  }
  for (const bone of bones) if (bone.parent) byName.get(bone.parent).children.push(bone);
  const hiddenBones = new Set();
  const hide = bone => { hiddenBones.add(bone); bone.children.forEach(hide); };
  for (const bone of bones) if (hidden(bone.name)) hide(bone);

  // 2. Parts in the model's space: cubes with their bone's mirror and inflate, a bind pose folded into the cubes,
  //    the standing pose added to the bone's rotation.
  const parts = [];
  for (const bone of bones) {
    const raw = bone.raw, turned = pose?.get?.(bone.name.toLowerCase())?.rotation;
    for (const key of ['texture_meshes', 'poly_mesh']) if (raw[key] != null) warn(key === 'poly_mesh' ? 'polyMesh' : 'textureMeshes', {bone: bone.name});
    const rotation = vector(raw.rotation, [0, 0, 0]).map((n, i) => n + (turned?.[i] ?? 0));
    const part = {bone, name: bone.name, parent: bone.parent, pivot: gamePoint(vector(raw.pivot, [0, 0, 0])),
      rest: gameRotation(rotation), cubes: [], node: false, hand: HAND_BONES.test(bone.name), locators: []};
    if (part.pivot.some(n => Math.abs(n) > SHAPE_LIMITS.coordinate)) throw shapeError('coordinate', {identifier: resolved.identifier, bone: bone.name});
    const bind = gameRotation(vector(raw.bind_pose_rotation, [0, 0, 0]));
    const drawn = raw.neverRender !== true && !hiddenBones.has(bone);
    if (drawn) for (const rawCube of Array.isArray(raw.cubes) ? raw.cubes : []) {
      const cube = readCube(rawCube, raw, warn, bone.name);
      if (cube) part.cubes.push(isZero(bind) ? cube : foldRotation(cube, bind, part.pivot));
    }
    if (raw.locators && typeof raw.locators === 'object') for (const locator of Object.keys(raw.locators).sort()) {
      const value = raw.locators[locator], at = Array.isArray(value) ? value : value?.offset;
      if (!Array.isArray(at) || !JOIN_LOCATORS.test(locator)) continue;
      part.locators.push({name: locator, pivot: gamePoint(vector(at, [0, 0, 0]))});
    }
    parts.push(part);
  }

  const partOf = new Map(parts.map(part => [part.bone, part]));
  layDownBodies(parts, partOf, warn);
  joinSegments(parts, partOf, warn);
  // 3. Second layers: an overlay a little inflated over a cube of the same box, on the same bone or on a child bone
  //    that only holds overlays (the game's hat, jacket and sleeves), becomes `layer: 1` at the size under it.
  for (const part of parts) markLayers(part.cubes, part.cubes);
  for (const part of parts) {
    const parent = part.parent && partOf.get(byName.get(part.parent));
    if (!parent || !part.cubes.length || part.bone.children.length || !isZero(part.rest) || part.locators.length || part.hand) continue;
    const overlays = part.cubes.map(cube => ({...cube}));
    markLayers(overlays, parent.cubes);
    if (!overlays.every(cube => cube.layerOf)) continue;
    parent.cubes.push(...overlays);
    part.cubes = []; part.mergedInto = parent;
  }
  // 4. Any other inflation is applied to the box. A second layer lies on the closest first-layer cube before it
  //    (docs/engine/boxes.md), so each base is followed by its own layers.
  for (const part of parts) {
    const final = new Map(part.cubes.map(cube => [cube, cube.layerOf ? asLayer(cube) : inflated(cube)]));
    part.cubes = part.cubes.filter(cube => !cube.layerOf).flatMap(base => [base, ...part.cubes.filter(cube => cube.layerOf === base)]).map(cube => final.get(cube));
  }

  // 5. Holding points become nodes; parts with nothing to draw, hold or carry are left out.
  const keeps = part => !part.mergedInto && (part.cubes.length > 0 || part.hand || part.locators.length > 0
    || part.bone.children.some(child => keeps(partOf.get(child))));
  const kept = parts.filter(keeps);
  for (const part of kept) part.node = part.hand && !part.cubes.length;
  // A right or left hand holds a tool as a hand does; a held item (in a mouth, in crossed arms) keeps its bone's rest.
  for (const part of kept) if (part.node && handSide(part)) part.rest = handRest(part.rest);
  const keptByName = new Map(kept.map(part => [part.name, part]));
  for (const part of kept) { // a parent left out hands its children to its own nearest kept ancestor
    let up = part.parent;
    while (up && !keptByName.has(up)) up = byName.get(up)?.parent ?? null;
    part.parent = up;
  }
  for (const part of [...kept]) for (const locator of part.locators) {
    const node = {bone: null, name: locator.name, parent: part.name, pivot: locator.pivot, rest: handSide(locator) ? handRest() : [0, 0, 0], cubes: [], node: true, hand: true, locators: []};
    kept.push(node);
  }
  if (!kept.some(part => part.cubes.length)) throw shapeError('nothingToDraw', {identifier: resolved.identifier});
  if (kept.length > SHAPE_LIMITS.parts) throw shapeError('tooManyParts', {identifier: resolved.identifier, count: kept.length});
  const crowded = kept.find(part => part.cubes.length > SHAPE_LIMITS.cubesPerPart);
  if (crowded) throw shapeError('tooManyCubes', {identifier: resolved.identifier, bone: crowded.name, count: crowded.cubes.length});

  // 6. Rig: a trunk takes the loose parts that hang from its upper half (a humanoid's head and arms) and turns about
  //    its lower end when parts stand below it (the legs), so a figure bends at the waist as people expect.
  adoptLooseParts(kept, warn);
  // 7. Where each part is grabbed, then the feet on Y = 0.
  for (const part of kept) part.end = part.node ? part.pivot.slice() : endOf(part, kept);
  // A lowest point within a twentieth of a texel of the ground is the ground (a leg turned a tenth of a degree).
  const lowest = lowestPoint(kept);
  if (Math.abs(lowest) >= 0.05) shiftY(kept, -lowest);

  // 8. Readable names, unique ids, parents before children.
  const ordered = treeOrder(kept);
  const ids = uniqueIds(ordered);
  const names = readableNames(ordered);
  const out = ordered.map(part => {
    const item = {id: ids.get(part), name: names.get(part), parent: part.parent ? ids.get(kept.find(other => other.name === part.parent)) : null,
      pivot: part.pivot.map(roundTexel), end: part.end.map(roundTexel)};
    if (!isZero(part.rest.map(roundTexel))) item.rest = part.rest.map(roundTexel);
    if (part.node) item.node = true;
    item.cubes = part.cubes.map(cube => writeCube(withinTexture(cube, texture, warn, part.name)));
    return item;
  });
  return {model: {version: BOX_MODEL_VERSION, name: name ?? nameOfIdentifier(resolved.identifier), texture: {w: texture.w, h: texture.h}, steps: steps === 16 ? 16 : 8, parts: out}, warnings};
}

/** A geometry, resolved and converted: `{model, warnings}`. */
export function convertGeometry(geometries, identifier, options = {}) {
  return geometryToBoxModel(resolveGeometry(geometries, identifier), options);
}

/** "geometry.zombie.husk.v1.8" → "Zombie husk": a fallback when the catalogue has no better name. */
export function nameOfIdentifier(identifier) {
  const words = String(identifier).replace(/^geometry\./, '').replace(/[._]v?\d+(?:\.\d+)*$/, '').split(/[._]+/).filter(Boolean);
  const text = words.join(' ');
  return text ? text[0].toUpperCase() + text.slice(1) : 'Shape';
}

// ---- cubes

function readCube(raw, bone, warn, boneName) {
  if (!raw || typeof raw !== 'object') return null;
  if (raw.uv == null) raw = {...raw, uv: [0, 0]}; // the game lays a cube without texture coordinates out from 0, 0
  const size = vector(raw.size, [NaN, NaN, NaN]), origin = vector(raw.origin, [NaN, NaN, NaN]);
  if (!size.every(isNumber) || !origin.every(isNumber) || size.some(n => n < 0 || n > SHAPE_LIMITS.coordinate) || origin.some(n => Math.abs(n) > SHAPE_LIMITS.coordinate)) {
    warn('badCube', {bone: boneName}); return null;
  }
  const mirror = typeof raw.mirror === 'boolean' ? raw.mirror : bone.mirror === true;
  const inflate = isNumber(raw.inflate) ? raw.inflate : isNumber(bone.inflate) ? bone.inflate : 0;
  const cube = {origin: [origin[0], origin[1], -(origin[2] + size[2])], size, inflate, mirror};
  if (Array.isArray(raw.uv)) {
    if (raw.uv.length !== 2 || !raw.uv.every(isNumber)) { warn('badCube', {bone: boneName}); return null; }
    cube.uv = raw.uv.slice();
  } else if (typeof raw.uv === 'object') {
    cube.uv = perFaceUV(raw.uv, size);
    cube.mirror = false; // the game mirrors only the box layout
    if (!Object.keys(cube.uv).length) { warn('cubeWithoutUV', {bone: boneName}); return null; }
  } else { warn('cubeWithoutUV', {bone: boneName}); return null; }
  const rotation = vector(raw.rotation, [0, 0, 0]);
  if (!isZero(rotation)) {
    cube.rotation = gameRotation(rotation);
    cube.pivot = raw.pivot ? gamePoint(vector(raw.pivot, [0, 0, 0])) : centreOf(cube);
  }
  return cube;
}

/** The game's faces by compass names, as the model names them from the character. The game's `east` is the
 * character's right (its box layout puts it first), and its `down` picture is stored upside down relative to the
 * box layout, so it is turned back here: what the model stores always reads as the box layout would. */
const GAME_FACES = Object.freeze({north: 'front', south: 'back', east: 'right', west: 'left', up: 'top', down: 'bottom'});
function perFaceUV(raw, [w, h, d]) {
  const own = {front: [w, h], back: [w, h], right: [d, h], left: [d, h], top: [w, d], bottom: [w, d]};
  const faces = {};
  for (const [game, face] of Object.entries(GAME_FACES)) {
    const entry = raw[game];
    if (!entry || !Array.isArray(entry.uv) || entry.uv.length !== 2 || !entry.uv.every(isNumber)) continue;
    const size = Array.isArray(entry.uv_size) && entry.uv_size.length === 2 && entry.uv_size.every(isNumber) ? entry.uv_size.slice() : own[face].slice();
    const uv = entry.uv.slice();
    if (face === 'bottom') { uv[1] += size[1]; size[1] = -size[1]; }
    faces[face] = {uv, size};
  }
  return Object.fromEntries(FACE_NAMES.filter(face => faces[face]).map(face => [face, faces[face]]));
}

const centreOf = cube => cube.origin.map((n, i) => n + cube.size[i] / 2);

/** Every picture inside the texture, as the engine requires (a figure with one outside is not drawn at all). A
 * face whose picture covers no texel (a flat plane's edge) is kept as it is. One wholly beyond an edge is moved
 * back by whole texture sizes, as the game's repeating sampler reads it (a flat sprite's back face); one that
 * still does not fit is left out (`faceOutsideTexture`). A cube that changes is written face by face. */
function withinTexture(cube, texture, warn, partName) {
  const rects = Array.isArray(cube.uv) ? boxFaceRects(cube.uv, cube.size, cube.mirror)
    : Object.fromEntries(FACE_NAMES.filter(face => cube.uv[face]).map(face => [face, [...cube.uv[face].uv, ...cube.uv[face].size]]));
  const inside = (lo, hi, limit) => lo >= -1e-6 && hi <= limit + 1e-6;
  const out = {};
  let changed = false;
  for (const face of FACE_NAMES) {
    if (!rects[face]) continue;
    let [u, v, w, h] = rects[face];
    if (Math.abs(w) < 1e-9 || Math.abs(h) < 1e-9) { out[face] = [u, v, w, h]; continue; }
    const fit = () => inside(Math.min(u, u + w), Math.max(u, u + w), texture.w) && inside(Math.min(v, v + h), Math.max(v, v + h), texture.h);
    if (!fit()) {
      u -= Math.floor((Math.min(u, u + w) + 1e-6) / texture.w) * texture.w;
      v -= Math.floor((Math.min(v, v + h) + 1e-6) / texture.h) * texture.h;
      changed = true;
      if (!fit()) { warn('faceOutsideTexture', {bone: partName, face}); continue; }
    }
    out[face] = [u, v, w, h];
  }
  if (!changed) return cube;
  return {...cube, mirror: false, uv: Object.fromEntries(FACE_NAMES.filter(face => out[face]).map(face => [face, {uv: [out[face][0], out[face][1]], size: [out[face][2], out[face][3]]}]))};
}

/** A rotation about another point applied after the cube's own: one rotation about a moved pivot, the box moved
 * with it, so the cube lands where both rotations put it. */
function foldRotation(cube, rotation, about) {
  const pivot = cube.pivot ?? centreOf(cube);
  const own = cube.rotation ? composeRotation(cube.rotation) : null;
  const outer = composeRotation(rotation);
  const moved = applyRotation(outer, pivot.map((n, i) => n - about[i])).map((n, i) => n + about[i]);
  const delta = moved.map((n, i) => n - pivot[i]);
  const matrix = own ? multiply(outer, own) : outer;
  return {...cube, origin: cube.origin.map((n, i) => n + delta[i]), pivot: moved, rotation: decomposeRotation(matrix)};
}
function multiply(a, b) {
  const out = new Array(9);
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) out[i * 3 + j] = a[i * 3] * b[j] + a[i * 3 + 1] * b[3 + j] + a[i * 3 + 2] * b[6 + j];
  return out;
}

const sameBox = (a, b) => a.origin.every((n, i) => Math.abs(n - b.origin[i]) < 1e-6) && a.size.every((n, i) => Math.abs(n - b.size[i]) < 1e-6)
  && sameJSON(a.rotation ?? null, b.rotation ?? null) && (!a.rotation || sameJSON(a.pivot, b.pivot));
function markLayers(candidates, bases) {
  for (const cube of candidates) {
    if (cube.layerOf || !(cube.inflate > 0)) continue;
    const base = bases.find(other => other !== cube && !other.layerOf && sameBox(other, cube) && cube.inflate > other.inflate && cube.inflate - other.inflate <= LAYER_INFLATE);
    if (base) cube.layerOf = base;
  }
}
function asLayer(cube) {
  const base = inflated(cube.layerOf);
  return withUV({...cube, origin: base.origin, size: base.size, layer: 1}, cube.size, cube.mirror);
}
function inflated(cube) {
  if (!cube.inflate) return cube;
  const g = cube.inflate;
  return withUV({...cube, origin: cube.origin.map(n => n - g), size: cube.size.map(n => Math.max(0, n + 2 * g))}, cube.size, cube.mirror);
}
/** A box layout is laid out from the box's own size: when a cube's stored size no longer gives the same layout
 * (inflation changed its whole texels), its faces are written out one by one, mirror included. */
function withUV(cube, layoutSize, mirror) {
  if (!Array.isArray(cube.uv) || cube.size.every((n, i) => Math.floor(n) === Math.floor(layoutSize[i]))) return cube;
  const rects = boxFaceRects(cube.uv, layoutSize, mirror);
  const uv = Object.fromEntries(FACE_NAMES.map(face => { const [u, v, w, h] = rects[face]; return [face, {uv: [u, v], size: [w, h]}]; }));
  return {...cube, uv, mirror: false};
}

function writeCube(cube) {
  const out = {origin: cube.origin.map(roundTexel), size: cube.size.map(roundTexel)};
  out.uv = Array.isArray(cube.uv) ? cube.uv.map(roundTexel)
    : Object.fromEntries(FACE_NAMES.filter(face => cube.uv[face]).map(face => [face, {uv: cube.uv[face].uv.map(roundTexel), size: cube.uv[face].size.map(roundTexel)}]));
  if (cube.mirror && Array.isArray(cube.uv)) out.mirror = true;
  if (cube.rotation && !isZero(cube.rotation.map(roundTexel))) { out.rotation = cube.rotation.map(roundTexel); out.pivot = cube.pivot.map(roundTexel); }
  if (cube.layer) out.layer = 1;
  return out;
}

/** Some four-legged shapes keep their body standing on end, with the head in front of it, and the game lays it
 * down in its own code, which no file records. A part whose boxes, none of them turned, are together tallest along
 * Y, while a child's box lies beyond its front by a quarter of that height, beside its lower three quarters (a
 * head), and either another lies beyond its back (a tail) or two hang wholly below it (legs), is such a body: its
 * boxes are turned a quarter turn
 * about X at the part's pivot, as the game's quadruped bodies are (`bind_pose_rotation` [90, 0, 0]). */
function layDownBodies(parts, partOf, warn) {
  for (const part of parts) {
    if (!part.cubes.length || part.cubes.some(cube => cube.rotation) || !isZero(part.rest)) continue;
    const lo = [0, 1, 2].map(i => Math.min(...part.cubes.map(cube => cube.origin[i])));
    const hi = [0, 1, 2].map(i => Math.max(...part.cubes.map(cube => cube.origin[i] + cube.size[i])));
    const [w, h, d] = hi.map((n, i) => n - lo[i]);
    if (!(h > w && h > d)) continue;
    const reach = h / 4;
    let front = false, back = false, below = 0;
    for (const child of part.bone.children) {
      const box = partOf.get(child) && mainCube(partOf.get(child));
      if (!box) continue;
      const centre = box.origin[2] + box.size[2] / 2, level = box.origin[1] + box.size[1] / 2;
      const beside = level < lo[1] + 0.75 * h; // a head on top of an upright body (a bird) does not count
      if (beside && centre >= hi[2] + reach) front = true;
      if (beside && centre <= lo[2] - reach) back = true;
      if (box.origin[1] + box.size[1] <= lo[1] + 1e-6) below++;
    }
    if (!front || (!back && below < 2)) continue;
    part.cubes = part.cubes.map(other => foldRotation(other, gameRotation([90, 0, 0]), part.pivot));
    warn('laidDown', {bone: part.name});
  }
}

/** A chain of segments (a cat's tail) whose first segment the game lays in its code: the segment's box hangs from
 * its pivot, while its one child hangs a segment's length away from that pivot, outside the box, in the plane the
 * segment turns in (about X). Drawn as stored, the child floats away from it. The segment's boxes are turned about X
 * at its pivot until its far end meets the child (`joined`), as `layDownBodies` turns a body; the children stay
 * where the file puts them. */
function joinSegments(parts, partOf, warn) {
  for (const part of parts) {
    if (part.bone.children.length !== 1 || !part.cubes.length || part.cubes.some(cube => cube.rotation) || !isZero(part.rest)) continue;
    const child = partOf.get(part.bone.children[0]);
    const lo = [0, 1, 2].map(i => Math.min(...part.cubes.map(cube => cube.origin[i])));
    const hi = [0, 1, 2].map(i => Math.max(...part.cubes.map(cube => cube.origin[i] + cube.size[i])));
    const length = hi[1] - lo[1];
    // A thin segment hanging from its pivot: the pivot at its top, its length along Y.
    if (!(length > hi[0] - lo[0] && length > hi[2] - lo[2]) || Math.abs(hi[1] - part.pivot[1]) > 0.5) continue;
    const [dx, dy, dz] = child.pivot.map((n, i) => n - part.pivot[i]);
    const inside = child.pivot.every((n, i) => n >= lo[i] - 0.5 && n <= hi[i] + 0.5);
    if (inside || Math.abs(dx) > 0.5 || Math.abs(Math.hypot(dy, dz) - length) > 0.5) continue;
    // The turn about X that carries the segment's downward length onto the child's pivot.
    const angle = Math.atan2(dz, -dy) * 180 / Math.PI;
    part.cubes = part.cubes.map(cube => foldRotation(cube, [-angle, 0, 0], part.pivot));
    warn('joined', {bone: part.name});
  }
}

// ---- rig, ends and placement

/** Corners of a cube in the part's space (its own rotation applied, not the part's). */
function cornersOf(cube) {
  const out = [], matrix = cube.rotation ? composeRotation(cube.rotation) : null;
  for (let i = 0; i < 8; i++) {
    const point = [0, 1, 2].map(axis => cube.origin[axis] + (i >> axis & 1 ? cube.size[axis] : 0));
    out.push(matrix ? applyRotation(matrix, point.map((n, a) => n - cube.pivot[a])).map((n, a) => n + cube.pivot[a]) : point);
  }
  return out;
}
const volume = cube => cube.size[0] * cube.size[1] * cube.size[2];
const area = ([w, h, d]) => w * h + h * d + w * d;
/** The part's main box: the largest by volume (then by surface), first in the file on a tie. */
function mainCube(part) {
  let best = null;
  for (const cube of part.cubes) if (!cube.layer && (!best || volume(cube) > volume(best) + 1e-9 || (Math.abs(volume(cube) - volume(best)) <= 1e-9 && area(cube.size) > area(best.size) + 1e-9))) best = cube;
  return best;
}
const distance = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
/** Where a person grabs a part: the centre of the end face of its main box that lies farthest from the pivot, among
 * the faces across the box's longest side (all sides when they tie, as for a head). Higher, then nearer the front,
 * then the character's right wins a tie. A part without a box reaches for its farthest child. */
function endOf(part, all) {
  const cube = mainCube(part);
  if (!cube) {
    const children = all.filter(other => other.parent === part.name);
    let best = part.pivot;
    for (const child of children) if (distance(child.pivot, part.pivot) > distance(best, part.pivot) + 1e-9) best = child.pivot;
    return best.slice();
  }
  const longest = Math.max(...cube.size);
  const matrix = cube.rotation ? composeRotation(cube.rotation) : null;
  const candidates = [];
  for (let axis = 0; axis < 3; axis++) {
    if (cube.size[axis] < longest - 1e-6) continue;
    for (const side of [0, 1]) {
      const point = cube.origin.map((n, i) => i === axis ? n + side * cube.size[i] : n + cube.size[i] / 2);
      candidates.push(matrix ? applyRotation(matrix, point.map((n, a) => n - cube.pivot[a])).map((n, a) => n + cube.pivot[a]) : point);
    }
  }
  let best = candidates[0];
  for (const point of candidates.slice(1)) {
    const d = distance(point, part.pivot) - distance(best, part.pivot);
    if (d > 1e-6 || (Math.abs(d) <= 1e-6 && (point[1] > best[1] + 1e-6 || (Math.abs(point[1] - best[1]) <= 1e-6 && (point[2] > best[2] + 1e-6 || (Math.abs(point[2] - best[2]) <= 1e-6 && point[0] < best[0] - 1e-6)))))) best = point;
  }
  return best.slice();
}

/** The game keeps a humanoid's head, arms and legs as separate roots, all turning about their own joints, with the
 * body hanging from the neck. For animation the body is the trunk: a root, not turned, with legs (other roots)
 * standing below it and a head centred on its top or arms at both sides of its upper half, none of them taller
 * than it, takes the head and arms as its children and turns about the centre of its lower face, so a figure
 * bends at the waist. Nothing moves in the rest pose. The most adopting trunk wins. */
function adoptLooseParts(parts, warn) {
  const roots = parts.filter(part => !part.parent && !part.node);
  if (roots.filter(part => mainCube(part)).length < 3) return;
  let best = null;
  for (const trunk of roots) {
    const cube = mainCube(trunk);
    if (!cube || cube.rotation || !isZero(trunk.rest)) continue;
    const [x0, y0, z0] = cube.origin, [x1, y1, z1] = cube.origin.map((n, i) => n + cube.size[i]);
    const reach = 2, middle = (y0 + y1) / 2, within = (n, lo, hi) => n >= lo - reach && n <= hi + reach;
    const others = roots.filter(part => part !== trunk);
    const shorter = part => (mainCube(part)?.size[1] ?? 0) <= cube.size[1];
    const heads = others.filter(part => shorter(part) && Math.abs(part.pivot[0] - (x0 + x1) / 2) <= 1 && Math.abs(part.pivot[2] - (z0 + z1) / 2) <= 1 && within(part.pivot[1], y1, y1));
    const arms = others.filter(part => shorter(part) && !heads.includes(part) && within(part.pivot[2], z0, z1) && part.pivot[1] >= middle && part.pivot[1] <= y1 + reach
      && (within(part.pivot[0], x0, x0) || within(part.pivot[0], x1, x1)));
    const sides = new Set(arms.map(arm => Math.sign(arm.pivot[0] - (x0 + x1) / 2)));
    const legs = others.filter(part => !heads.includes(part) && !arms.includes(part) && within(part.pivot[0], x0, x1) && within(part.pivot[1], y0, y0));
    const adopted = [...heads, ...(sides.size === 2 ? arms : [])];
    if (!legs.length || !adopted.length) continue;
    if (!best || adopted.length > best.adopted.length) best = {trunk, cube, adopted};
  }
  if (!best) return;
  const {trunk, cube, adopted} = best;
  for (const part of adopted) part.parent = trunk.name;
  trunk.pivot = [cube.origin[0] + cube.size[0] / 2, cube.origin[1], cube.origin[2] + cube.size[2] / 2];
  warn('rigged', {trunk: trunk.name, adopted: adopted.map(part => part.name).sort()});
}

/** World corners in the rest pose: each cube through its part's rest rotation and every ancestor's. */
function lowestPoint(parts) {
  const byName = new Map(parts.map(part => [part.name, part]));
  const transformOf = new Map();
  const transform = part => {
    if (transformOf.has(part)) return transformOf.get(part);
    const parent = part.parent ? byName.get(part.parent) : null;
    const own = composeRotation(part.rest);
    const up = parent ? transform(parent) : null;
    const apply = point => {
      const local = applyRotation(own, point.map((n, i) => n - part.pivot[i])).map((n, i) => n + part.pivot[i]);
      return up ? up(local) : local;
    };
    transformOf.set(part, apply);
    return apply;
  };
  let lowest = Infinity;
  for (const part of parts) for (const cube of part.cubes) for (const corner of cornersOf(cube)) lowest = Math.min(lowest, transform(part)(corner)[1]);
  return Number.isFinite(lowest) ? lowest : 0;
}
function shiftY(parts, dy) {
  const move = point => { point[1] += dy; };
  for (const part of parts) {
    move(part.pivot); move(part.end);
    for (const cube of part.cubes) { move(cube.origin); if (cube.pivot) move(cube.pivot); }
  }
}

function treeOrder(parts) {
  const out = [], children = new Map();
  for (const part of parts) {
    const key = part.parent ?? null;
    if (!children.has(key)) children.set(key, []);
    children.get(key).push(part);
  }
  const visit = part => { out.push(part); for (const child of children.get(part.name) ?? []) visit(child); };
  for (const root of children.get(null) ?? []) visit(root);
  return out;
}

/** Ids are the game's bone names made safe (letters, digits, underscore), unique in the model; a hand is
 * `rightHand` or `leftHand`. */
function uniqueIds(parts) {
  const ids = new Map(), used = new Set();
  for (const part of parts) {
    const side = handSide(part);
    let base = part.node && side ? `${side}Hand` : part.node && /held/i.test(part.name) ? 'heldItem' : part.name.replace(/[^A-Za-z0-9_]+/g, '_').replace(/^_+|_+$/g, '') || 'part';
    let id = base;
    for (let n = 2; used.has(id); n++) id = `${base}${n}`;
    used.add(id); ids.set(part, id);
  }
  return ids;
}
const handSide = part => /^right/i.test(part.name) ? 'right' : /^left/i.test(part.name) ? 'left' : null;

/** Readable names from the game's bone names: words split and capitalised once ("rightArm" → "Right arm"), hands
 * named as hands, and numbered limbs (`leg0`…`leg3`) named by where they stand when that is clear (front or back,
 * right or left), else numbered from 1. */
function readableNames(parts) {
  const names = new Map(), groups = new Map();
  for (const part of parts) {
    const side = handSide(part);
    if (part.node && (side || /held/i.test(part.name))) { names.set(part, side ? `${side === 'right' ? 'Right' : 'Left'} hand` : 'Held item'); continue; }
    if (part.node && /seat/i.test(part.name)) { names.set(part, sentence(words(part.name))); continue; }
    const match = /^([A-Za-z_]+?)_?(\d+)$/.exec(part.name);
    if (match) {
      const key = match[1].toLowerCase();
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push({part, number: Number(match[2]), stem: match[1]});
      continue;
    }
    names.set(part, sentence(words(part.name)));
  }
  for (const members of groups.values()) {
    const stem = words(members[0].stem);
    if (members.length === 1) { names.set(members[0].part, sentence(stem)); continue; }
    members.sort((a, b) => a.number - b.number);
    const placed = stem.at(-1) === 'leg' || stem.at(-1) === 'legs' ? placeLimbs(members.map(member => member.part)) : null;
    members.forEach((member, index) => names.set(member.part, placed?.get(member.part) ?? sentence([...stem, String(index + 1)])));
  }
  // Two parts with one name are told apart by a number.
  const seen = new Map();
  for (const part of parts) {
    const name = names.get(part), count = (seen.get(name) ?? 0) + 1;
    seen.set(name, count);
    if (count > 1) names.set(part, `${name} ${count}`);
  }
  return names;
}
/** Four legs standing at four corners: front right, front left, back right, back left (the character's right is
 * −X, its front +Z). More legs on two sides: right leg 1 … from the front. Null when the legs do not stand so. */
function placeLimbs(parts) {
  const xs = parts.map(part => part.pivot[0]), zs = parts.map(part => part.pivot[2]);
  const sideOf = x => x < -1e-6 ? 'right' : x > 1e-6 ? 'left' : null;
  if (xs.some(x => !sideOf(x))) return null;
  const out = new Map();
  if (parts.length === 4) {
    const midZ = (Math.min(...zs) + Math.max(...zs)) / 2;
    if (zs.some(z => Math.abs(z - midZ) < 1e-6)) return null;
    const keys = new Set();
    for (const part of parts) {
      const key = `${part.pivot[2] > midZ ? 'Front' : 'Back'} ${sideOf(part.pivot[0])} leg`;
      if (keys.has(key)) return null;
      keys.add(key); out.set(part, key);
    }
    return out;
  }
  for (const side of ['right', 'left']) {
    const row = parts.filter(part => sideOf(part.pivot[0]) === side).sort((a, b) => b.pivot[2] - a.pivot[2]);
    row.forEach((part, index) => out.set(part, `${side === 'right' ? 'Right' : 'Left'} leg${row.length > 1 ? ` ${index + 1}` : ''}`));
  }
  return out;
}
/** Words of a bone name: camel case and digits split, a side glued to the front ("rightarm") split off, and a
 * trailing L or R spelled out where the sides go ("backLegL" is back, left, leg). */
function words(name) {
  const list = String(name).replace(/([a-z])([A-Z])/g, '$1 $2').replace(/([A-Za-z])(\d)/g, '$1 $2').split(/[\s_.\-]+/).filter(Boolean)
    .map(word => word.toLowerCase()).flatMap(word => /^(right|left)(?=[a-z]{2,})/.test(word) ? word.replace(/^(right|left)/, '$1 ').split(' ') : [word]);
  const side = {l: 'left', r: 'right'}[list.at(-1)];
  if (!side || list.length < 2) return list;
  const rest = list.slice(0, -1), at = /^(front|back|hind|fore|upper|lower|top|bottom)$/.test(rest[0]) ? 1 : 0;
  return [...rest.slice(0, at), side, ...rest.slice(at)];
}
const sentence = list => { const text = list.join(' '); return text ? text[0].toUpperCase() + text.slice(1) : 'Part'; };
