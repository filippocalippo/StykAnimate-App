import {openZip, ZipError} from '../zip-reader.mjs';
import {CATALOG_VERSION, DEFAULT_TINTS, gameArtError, sortEntries, validId} from './catalog.mjs';
import {ArchiveLayers, findRoot} from './sources.mjs';
import {PictureSet} from './pictures.mjs';
import {JAVA_MARKER, describeJava, readJavaAssets} from './java-assets.mjs';
import {BEDROCK_MARKERS, describeBedrock, readBedrockPack} from './bedrock-pack.mjs';
import {buildAtlas} from './atlas.mjs';
import {blobSha256, sha256Hex} from './sha256.mjs';
import {MOBS_READER, readMobArchive} from './mobs.mjs';

/** One extraction job: an archive a person owns in, the catalogue and its pictures out (docs/GAME-ART.md). Pure
 * apart from the picture decoder it is given, so the worker runs it with the browser's decoder and the unit tests
 * with their own. */

export const EXTRACT_LIMITS = Object.freeze({
  maxSourceBytes: 512 * 1024 * 1024,    // a client archive is about 30 to 45 MB
  maxEntries: 65535,                     // no ZIP64, so no more can be listed
  maxEntryBytes: 32 * 1024 * 1024,       // one file inside it
  maxReadBytes: 1024 * 1024 * 1024,      // everything inflated during the job
  maxPictures: 16384,
  maxPictureBytes: 256 * 1024 * 1024,    // the PNGs handed back
  maxPicturePixels: 4096 * 4096,         // one decoded picture (an animated strip included)
});
// A read of a Blob costs about half a millisecond and a job makes thousands, most of a job's time on a client
// archive; an archive up to this size is read in one go instead, and released with the job (docs/GAME-ART.md).
const WHOLE_READ_BYTES = 64 * 1024 * 1024;
const TOO_LARGE = new Set(['ZIP_SIZE', 'ZIP_COUNT', 'ZIP_ENTRY_LIMIT', 'ZIP_OUTPUT_LIMIT']);

/**
 * Where mob shapes join a job (docs/GAME-ART.md, "Characters"). A job that expects `shapes` (the mob shapes
 * archive) calls this reader with the opened archive; it returns `{shapes: [{id, model}], looks?: [{id, data}],
 * entries?: [Entry], problems?}`: each shape a JSON-safe box model that the store keeps as `geo/<id>.json`, each
 * looks file what a mob's other looks are made from, kept as `geo/<id>.json` too but not listed as a shape; the
 * reader adds the pictures its entries and looks name to `pictures`. Tests pass a reader of their own as
 * `context.readShapes`.
 */
export const READ_SHAPES = readMobArchive;

export function extractLimits(budgets = {}) {
  const limits = {...EXTRACT_LIMITS};
  for (const [name, value] of Object.entries(budgets ?? {}))
    if (name in limits && Number.isSafeInteger(value) && value > 0) limits[name] = Math.min(value, EXTRACT_LIMITS[name] * 4);
  return limits;
}

// The SHA-256 of a job's source archive, a promise per opened archive: taken where its bytes pass (the whole read),
// or from slices of a large Blob alongside the job.
const sourceHashes = new WeakMap();

/** Opens the job's archive; with `hash`, its SHA-256 is taken too (`sourceHashes`). */
async function open(source, limits, signal, notThis, {hash = false} = {}) {
  try {
    let sha256 = null;
    if (typeof Blob !== 'undefined' && source instanceof Blob && source.size > limits.maxSourceBytes) throw gameArtError('too-large');
    if (typeof Blob !== 'undefined' && source instanceof Blob && source.size <= WHOLE_READ_BYTES) source = new Uint8Array(await source.arrayBuffer());
    if (hash) sha256 = typeof Blob !== 'undefined' && source instanceof Blob ? blobSha256(source, {signal}) : source ? sha256Hex(source) : null;
    sha256?.catch(() => {});
    const archive = await openZip(source, {signal, unsafeNames: 'skip', maxSourceBytes: limits.maxSourceBytes, maxEntries: limits.maxEntries, maxEntryBytes: limits.maxEntryBytes, maxTotalBytes: limits.maxReadBytes});
    if (sha256) sourceHashes.set(archive, sha256);
    return archive;
  } catch (error) {
    if (error?.code === 'too-large') throw error;
    if (signal?.aborted) throw gameArtError('cancelled');
    if (error instanceof ZipError) throw gameArtError(TOO_LARGE.has(error.code) ? 'too-large' : notThis);
    throw error;
  }
}

/**
 * @param {{source: Blob|Uint8Array|ArrayBuffer, base?: Blob|Uint8Array|ArrayBuffer, expect?: 'game'|'pack'|'any',
 *   what?: {blocks?: boolean, items?: boolean, ui?: boolean, atlas?: boolean}, budgets?: object}} job `base` is the
 *   game a Java resource pack changes: with it the pack's catalogue lists exactly what the pack changes, under the
 *   game's own keys.
 * @param {{decode: (bytes: Uint8Array, name: string) => Promise<{width, height, data}>, signal?: AbortSignal,
 *   onProgress?: (progress: {phase: string, done: number, total: number}) => void,
 *   base?: () => Promise<Blob|Uint8Array|ArrayBuffer|null>, readShapes?: Function}} context `base` is asked for
 *   the game only when the job has none and its source turns out to be a Java resource pack, so a caller can fetch
 *   the game lazily (the service reads it again from where it came). `readShapes` replaces `READ_SHAPES`.
 * @returns {Promise<{catalogue: object, pictures: Map<string, Uint8Array>, shapes: Map<string, object>}>}
 *   `catalogue.source.sha256` is the SHA-256 of the job's source archive.
 */
export async function extractGameArt(job, {decode, signal, onProgress = () => {}, base: askBase = null, readShapes = READ_SHAPES}) {
  const expect = job?.expect ?? 'any', what = job?.what ?? {}, limits = extractLimits(job?.budgets);
  const notThis = {pack: 'not-a-resource-pack', shapes: 'not-a-shapes-archive'}[expect] ?? 'not-a-game-archive';
  const started = performance.now();
  try {
    onProgress({phase: 'reading', done: 0, total: 1});
    const archive = await open(job?.source, limits, signal, notThis, {hash: true});
    const pictures = new PictureSet({maxPictures: limits.maxPictures, maxBytes: limits.maxPictureBytes});
    if (expect === 'shapes') return await extractShapes(archive, {decode, pictures, signal, onProgress, readShapes, started});
    const javaRoot = findRoot(archive, JAVA_MARKER);
    const bedrockRoot = javaRoot === null ? BEDROCK_MARKERS.map(marker => findRoot(archive, marker)).find(root => root !== null) ?? null : null;
    let source, result;
    if (javaRoot !== null) {
      const own = new ArchiveLayers([{archive, root: javaRoot}], {signal});
      source = await describeJava(own);
      if ((expect === 'game' && source.kind !== 'game') || (expect === 'pack' && source.kind !== 'pack')) throw gameArtError(notThis);
      let layers = own, changedOnly = false;
      const baseSource = source.kind === 'pack' ? job.base ?? (askBase ? await askBase() : null) : null;
      signal?.throwIfAborted();
      if (baseSource) {
        const base = await open(baseSource, limits, signal, 'not-a-game-archive'), baseRoot = findRoot(base, JAVA_MARKER);
        if (baseRoot === null) throw gameArtError('not-a-game-archive');
        layers = new ArchiveLayers([{archive, root: javaRoot}, {archive: base, root: baseRoot}], {signal});
        changedOnly = true; source.base = (await describeJava(new ArchiveLayers([{archive: base, root: baseRoot}]))).version;
      }
      result = await readJavaAssets(layers, {decode, pictures, signal, progress: onProgress, what, changedOnly, guess: source.kind === 'pack' && !changedOnly});
    } else if (bedrockRoot !== null) {
      if (expect === 'game') throw gameArtError('not-a-game-archive');
      const layers = new ArchiveLayers([{archive, root: bedrockRoot}], {signal});
      source = await describeBedrock(layers);
      result = await readBedrockPack(layers, {decode, pictures, signal, progress: onProgress, what});
    } else throw gameArtError(notThis);

    const {builder, tints} = result;
    if (!builder.entries.some(entry => entry.kind === 'block' || entry.kind === 'item')) throw gameArtError(notThis);
    const entries = sortEntries(builder.entries);
    onProgress({phase: 'atlas', done: 0, total: 1});
    const atlas = what.atlas === false ? null : await buildAtlas(entries, builder.cells, pictures);
    const count = predicate => entries.filter(predicate).length;
    const catalogue = {
      version: CATALOG_VERSION,
      source: {...source, bytes: archive.sourceBytes, entries: archive.entries.length, sha256: await sourceHashes.get(archive)},
      tints,
      counts: {
        block: count(e => e.kind === 'block'), item: count(e => e.kind === 'item'), ui: count(e => e.kind === 'ui'), effect: count(e => e.kind === 'effect'), skin: count(e => e.kind === 'skin'),
        animated: count(e => e.frames > 1), tinted: count(e => e.tint || e.top?.tint), approximate: count(e => e.approximate), guessed: count(e => e.guessed),
        pictures: pictures.files.size, pictureBytes: pictures.bytes,
      },
      entries, atlas, unplaced: builder.unplaced.sort(), skipped: {...builder.skipped, unreadable: builder.layers.damaged.length, unsafeNames: archive.skipped},
      problems: [...builder.problems, ...builder.layers.damaged.map(path => ({kind: 'unreadable', path}))],
      timings: {extract_ms: Math.round(performance.now() - started)},
    };
    onProgress({phase: 'done', done: 1, total: 1});
    return {catalogue, pictures: pictures.files, shapes: new Map()};
  } catch (error) {
    if (signal?.aborted) throw gameArtError('cancelled');
    if (error instanceof ZipError) throw gameArtError(TOO_LARGE.has(error.code) ? 'too-large' : notThis);
    throw error;
  }
}

/** A job over the mob shapes archive: its shapes through the joined reader, and the entries it lists (docs/GAME-ART.md). */
async function extractShapes(archive, {decode, pictures, signal, onProgress, readShapes, started}) {
  if (!readShapes) throw gameArtError('not-a-shapes-archive');
  onProgress({phase: 'shapes', done: 0, total: 1});
  const read = await readShapes(archive, {decode, pictures, signal, progress: onProgress});
  const files = new Map(), listed = [];
  const add = (id, value) => { if (validId(id) && value && typeof value === 'object' && !files.has(id)) { files.set(id, value); return true; } return false; };
  for (const {id, model} of read?.shapes ?? []) if (add(id, model)) listed.push(id);
  if (!listed.length) throw gameArtError('not-a-shapes-archive');
  for (const {id, data} of read.looks ?? []) add(id, data);
  const entries = sortEntries(read.entries ?? []);
  const catalogue = {
    version: CATALOG_VERSION,
    source: {edition: 'bedrock', kind: 'shapes', reader: MOBS_READER, bytes: archive.sourceBytes, entries: archive.entries.length, sha256: await sourceHashes.get(archive)},
    tints: {...DEFAULT_TINTS},
    counts: {block: 0, item: 0, ui: 0, effect: 0, mob: entries.filter(entry => entry.kind === 'mob').length, animated: 0, tinted: 0, approximate: 0, guessed: 0,
      shapes: listed.length, entries: entries.length, pictures: pictures.files.size, pictureBytes: pictures.bytes},
    entries, atlas: null, shapes: listed.sort(), unplaced: [], skipped: {unsafeNames: archive.skipped}, problems: read.problems ?? [],
    timings: {extract_ms: Math.round(performance.now() - started)},
  };
  onProgress({phase: 'done', done: 1, total: 1});
  return {catalogue, pictures: pictures.files, shapes: files};
}
