import {categorize, gameArtError, toHex} from './catalog.mjs';
import {ArchiveLayers} from './sources.mjs';
import {analyse} from './pictures.mjs';
import {collectGeometries, ShapeError} from './shapes.mjs';
import {readMobShapes, mobLook, composeLook, mobLookData, mobFromLookData} from './shapes-catalogue.mjs';

/** Mobs in the game art store (docs/GAME-ART.md, Characters): a shapes archive read in a job, and a mob's look made
 * again from what the store keeps when a person picks it.
 *
 * At connect time, per mob: its catalogue entry (`mob/<id>`: name, category, choices, the default look's picture),
 * the default look's box model (`geo/<id>.json`), what any other look is made from (`geo/<id>.looks.json`:
 * mobLookData, with each picture it can wear named by its SHA-256), and those pictures, each once. A look a person
 * picks is made from these in the page (`makeLook`): a few small pictures composed, nothing read from the archive.
 * 227 looks of 90 mobs, and many more when choices combine, are not stored ahead. */

/** The reader's version: 2 moves the bones the game moves in its code (shapes-poses.mjs) and names mobs by the app's
 * own table; 3 makes every shape a posing rig (shapes-rig.mjs: the origin at the centre of weight). A store read by an
 * older one is read again with the next connection. */
export const MOBS_READER = 3;
const ROOT_MARKERS = Object.freeze(['entity/', 'models/']);
const DECODED_CACHE_BYTES = 48 * 1024 * 1024;

/** The folder of a shapes archive that holds a Bedrock resource pack's client entities and models
 * (`resource_pack/` in the game's sample release), or null. */
export function shapesRoot(archive) {
  let best = null;
  for (const entry of archive.entries) {
    const match = /^(.*?)entity\/[^/]+\.json$/i.exec(entry.name);
    if (!match || (match[1] && !match[1].endsWith('/'))) continue;
    const root = match[1];
    if ((best === null || root.length < best.length) && archive.entries.some(other => other.name.startsWith(root + ROOT_MARKERS[1]))) best = root;
  }
  return best;
}

const lookFile = id => `${id}.looks`;

/**
 * The shapes job's reader (READ_SHAPES in extract.mjs): every mob of the archive, each with its catalogue entry, its
 * default look's model and picture and what its other looks are made from. Pictures go into `pictures` (the job's
 * PictureSet). Throws `not-a-shapes-archive` when the archive holds no mob.
 * @returns {Promise<{shapes: [{id, model}], looks: [{id, data}], entries: object[], problems: object[]}>}
 */
export async function readMobArchive(archive, {decode, pictures, signal, progress = () => {}}) {
  const root = shapesRoot(archive);
  if (root === null) throw gameArtError('not-a-shapes-archive');
  const layers = new ArchiveLayers([{archive, root}], {signal});
  const files = async folder => {
    const out = [];
    for (const name of layers.list(folder, {extension: '.json'})) {
      const json = await layers.json(folder + name + '.json');
      if (json !== undefined) out.push({name: folder + name, json});
    }
    return out;
  };
  progress({phase: 'shapes', done: 0, total: 1});
  const {geometries} = collectGeometries(await files('models/'));
  const {mobs, context} = readMobShapes({entities: await files('entity/'), renderControllers: await files('render_controllers/'),
    animations: await files('animations/'), animationControllers: await files('animation_controllers/'), geometries});

  // Decoded pictures, kept while mobs need them (most are used by one mob), bounded.
  const decoded = new Map(), problems = [];
  let decodedBytes = 0;
  const picture = async path => {
    if (decoded.has(path)) return decoded.get(path);
    const file = ['.png', '.tga'].map(extension => path + extension).find(name => layers.has(name));
    let value = null;
    if (file) {
      try { value = await decode(await layers.read(file), file); }
      catch (error) { if (signal?.aborted) throw error; problems.push({kind: 'damaged', path: file}); }
    }
    decoded.set(path, value);
    decodedBytes += value?.data.length ?? 0;
    for (const [key, old] of decoded) {
      if (decodedBytes <= DECODED_CACHE_BYTES) break;
      decoded.delete(key); decodedBytes -= old?.data.length ?? 0;
    }
    return value;
  };

  const listed = mobs.filter(mob => mob.kind === 'mob');
  const shapes = [], looks = [], entries = [];
  for (let i = 0; i < listed.length; i++) {
    signal?.throwIfAborted();
    progress({phase: 'shapes', done: i, total: listed.length});
    const mob = listed[i];
    let look;
    try { look = mobLook(mob, context, {}); }
    catch (error) { if (!(error instanceof ShapeError)) throw error; problems.push({kind: 'unreadable', path: mob.source}); continue; }
    // Every picture the mob can wear, so any look can be made later without the archive.
    const wears = {}, own = new Map();
    for (const path of new Set(mob.entity.textures.values())) {
      if (typeof path !== 'string') continue;
      const value = await picture(path);
      own.set(path, value);
      if (value) wears[path] = {sha256: await pictures.add(value), width: value.width, height: value.height};
    }
    const composed = composeLook(look, path => own.get(path) ?? null);
    if (!composed) { problems.push({kind: 'unreadable', path: mob.source}); continue; }
    const sha256 = await pictures.add(composed), {transparency, mean} = analyse(composed);
    shapes.push({id: mob.id, model: look.model});
    looks.push({id: lookFile(mob.id), data: {version: MOBS_READER, id: mob.id, name: mob.name, ...mobLookData(mob, context), pictures: wears}});
    entries.push({key: mob.key, kind: 'mob', id: mob.id, name: mob.name, category: categorize('mob', mob.id).category,
      picture: sha256, width: composed.width, height: composed.height, transparency, mean: toHex(mean),
      shape: mob.id, looks: lookFile(mob.id), choices: mob.choices});
  }
  if (!entries.length) throw gameArtError('not-a-shapes-archive');
  progress({phase: 'shapes', done: listed.length, total: listed.length});
  return {shapes, looks, entries, problems};
}

/** The selection a look is recorded by: only what differs from each choice's default, keys in order, so the same
 * look is always the same record. */
export function normalLook(choices, look = {}) {
  const out = {};
  for (const choice of choices ?? []) {
    const value = look?.[choice.id];
    if (value === undefined || value === choice.default) continue;
    if (choice.kind === 'colour' && typeof value === 'string' && /^#[0-9a-f]{6}$/i.test(value)) { out[choice.id] = value.toLowerCase(); continue; }
    if (choice.options.some(option => option.value === value)) out[choice.id] = value;
  }
  return Object.fromEntries(Object.keys(out).sort().map(key => [key, out[key]]));
}

/** A mob's look made from what the store keeps (`readMobArchive`'s looks file): its box model and one composed
 * picture. `pictureOf(sha256)` gives a decoded picture. */
export async function makeLook(data, selection, pictureOf) {
  const {mob, context} = mobFromLookData(data);
  if (!mob) throw new ShapeError('noShape', {mob: data.id});
  const look = mobLook(mob, context, selection);
  const needed = [...new Set(look.pictures.flatMap(region => region.layers))];
  const decoded = new Map();
  await Promise.all(needed.map(async path => { const known = data.pictures[path]; decoded.set(path, known ? await pictureOf(known.sha256) : null); }));
  const picture = composeLook(look, path => decoded.get(path) ?? null);
  if (!picture) throw new ShapeError('noPicture', {mob: data.id});
  return {model: look.model, picture};
}
