import {messageError} from '../localized-error.mjs';
import {encodeRGBAPNG} from '../drawing-png.mjs';
import {DEFAULT_SKIN, displayName, gameArtError, parseHex, sortEntries} from './catalog.mjs';
import {readsShapes, runGameArtJob} from './extract-client.mjs';
import {desktopPlatform, webPlatform} from './platforms.mjs';
import {sha256Hex} from './sha256.mjs';
import {MOBS_READER, makeLook, normalLook} from './mobs.mjs';
import {playerShape, PLAYER_ARMS} from './player-shapes.mjs';
import {defaultSkin, readSkin, SKIN_MAX_WIDTH} from './skins.mjs';
import {heldKind, itemShape, spriteShape} from './item-shapes.mjs';
import {addMobBlocks, mobBlocks} from './mob-blocks.mjs';
import {browserPictureDecoder, crop, tinted} from './pictures.mjs';

/**
 * The interface's one door to game art (docs/GAME-ART.md, "The service"), the same on the desktop and in the
 * browser: it **connects** a source (reads it, unpacks it on the worker, writes the pack into the store, with
 * progress, cancellation and clear failures), **lists** what is connected, and **gives** catalogues, pictures and
 * shapes to whoever shows or places them. Where the bytes come from and where they are kept is the platform's
 * (platforms.mjs); this module has no branch on it.
 *
 * It also **makes figures**: a mob in any of its looks, or a player from a skin, as a box model and one picture
 * (docs/GAME-ART.md, "Characters"), and an item, a block held as one, or an interface picture the same way
 * ("Items and interface pictures as figures").
 *
 * Events (`on(type, listener)`, which returns a function that stops listening): `progress` {phase, done, total,
 * part, fraction}, `connected` {pack}, `removed` {id}, `order` {order}, and `changed` after any of those or when
 * another tab changed the store.
 */

const PICTURE_CACHE = Object.freeze({bytes: 8 * 1024 * 1024, count: 512});
/** Characters made for a look other than the default, and the parsed files they are made from. */
const CHARACTER_CACHE = Object.freeze({bytes: 4 * 1024 * 1024, count: 16, looks: 16});
/** Items and interface pictures made as figures. */
const FIGURE_CACHE = Object.freeze({bytes: 2 * 1024 * 1024, count: 64});
const WRITES_IN_FLIGHT = 4;
/** Entries the merged view names from their ids again; a mob's name is its reader's (MOBS_READER reads it again). */
const NAMED_KINDS = new Set(['block', 'item']);
/** Files go to the store in batches (one call each on the desktop's bridge). */
const WRITE_BATCH = Object.freeze({files: 64, bytes: 4 * 1024 * 1024});
const encode = value => new TextEncoder().encode(JSON.stringify(value));
const storeError = (key, params) => messageError(new Error(''), `desktop.gameArtStore.errors.${key}`, params);
const mib = bytes => Math.ceil(bytes / (1024 * 1024));

/** How far one part of a connection is, by its phase: the source read or downloaded, unpacked, stored. */
const PHASES = Object.freeze({source: [0, 0.5], base: [0.5, 0.05], reading: [0.55, 0.05], blocks: [0.6, 0.15], items: [0.75, 0.05],
  interface: [0.8, 0.02], atlas: [0.82, 0.03], shapes: [0.6, 0.25], storing: [0.85, 0.15], done: [1, 0]});
/**
 * What the service made, least recently used first, within a count and a total of picture bytes: `get(key, make)`
 * answers the promise made for `key` or makes one (a failed one is forgotten), `prune(keep)` drops the keys `keep`
 * refuses (those of packs no longer in the store).
 */
function madeCache({bytes: maxBytes, count: maxCount}) {
  const made = new Map(); // key -> {made: promise, bytes}
  let bytes = 0;
  const drop = key => { const known = made.get(key); if (known) { made.delete(key); bytes -= known.bytes; } };
  return {
    get(key, make) {
      let known = made.get(key);
      if (known) { made.delete(key); made.set(key, known); return known.made; }
      known = {made: make(), bytes: 0};
      made.set(key, known);
      known.made.then(result => {
        if (made.get(key) !== known) return;
        known.bytes = result.picture.bytes.byteLength; bytes += known.bytes;
        for (const old of made.keys()) { if (bytes <= maxBytes && made.size <= maxCount) break; if (old !== key) drop(old); }
      }, () => { if (made.get(key) === known) made.delete(key); });
      return known.made;
    },
    prune(keep) { for (const key of [...made.keys()]) if (!keep(key)) drop(key); },
  };
}
const partFraction = ({phase, done, total}) => { const [start, width] = PHASES[phase] ?? [0, 0]; return start + width * (total > 0 ? Math.min(1, done / total) : 0); };

/** What the status says of a pack: no more than the interface needs to show and order it. */
const packView = pack => ({id: pack.id, kind: pack.kind, origin: pack.origin, label: pack.label, version: pack.version ?? null,
  sourceHash: pack.sourceHash, bytes: pack.bytes, counts: pack.counts, created: pack.created});

/**
 * @param {{platform: object, runJob?: Function, pictureCache?: {bytes: number, count: number},
 *   decodeBitmap?: (bytes: Uint8Array) => Promise<ImageBitmap>,
 *   decodePicture?: (bytes: Uint8Array, name: string) => Promise<{width, height, data}>}} options `runJob` is
 *   `runGameArtJob` (a worker); tests give one that runs the job in place. `decodePicture` gives a PNG's straight
 *   RGBA pixels (the browser's decoder by default), for characters.
 */
export function createGameArtService({platform, runJob = runGameArtJob, pictureCache = PICTURE_CACHE,
  decodeBitmap = bytes => createImageBitmap(new Blob([bytes], {type: 'image/png'}), {premultiplyAlpha: 'none', colorSpaceConversion: 'none'}),
  decodePicture = null} = {}) {
  const store = platform.store;
  const listeners = new Map();
  let job = null;           // the one connection running
  let revision = 0;         // advanced whenever the store changes
  let merged = null;        // {revision, view} or a promise of one
  const catalogues = new Map(); // pack id -> its parsed catalogue, for the packs in the store only
  const pictures = new Map();   // `${pack}/${sha256}` -> bytes, least recently used first
  let pictureBytes = 0;
  const atlases = new Map();    // pack id -> promise of its atlas bitmap
  const lookFiles = new Map();  // `${pack}/${looks id}` -> promise of a mob's parsed looks file, least recently used first
  const characters = madeCache(CHARACTER_CACHE); // `${pack}/${key}/${look}` -> a made character
  const figures = madeCache(FIGURE_CACHE);        // `${pack}/${key}` -> a made item or interface picture
  let decoder = decodePicture;
  const decode = (bytes, name) => (decoder ??= browserPictureDecoder({maxPixels: SKIN_MAX_WIDTH * SKIN_MAX_WIDTH}))(bytes, name);

  function emit(type, detail) {
    for (const listener of listeners.get(type) ?? []) {
      try { listener(detail); } catch (error) { queueMicrotask(() => { throw error; }); }
    }
  }
  function on(type, listener) {
    if (!listeners.has(type)) listeners.set(type, new Set());
    listeners.get(type).add(listener);
    return () => listeners.get(type)?.delete(listener);
  }

  /** The store changed: the merged view is rebuilt on its next use, and what belongs to packs that left goes. */
  function invalidate(packIds = null) {
    revision++;
    merged = null;
    if (packIds) prune(packIds);
  }
  /** Only the packs in the store keep their catalogues, atlases and pictures. */
  function prune(packIds) {
    const gone = key => !packIds.has(key.slice(0, key.indexOf('/')));
    for (const cache of [catalogues, atlases]) for (const id of [...cache.keys()]) if (!packIds.has(id)) cache.delete(id);
    for (const [key, bytes] of [...pictures]) if (gone(key)) { pictures.delete(key); pictureBytes -= bytes.byteLength; }
    for (const key of [...lookFiles.keys()]) if (gone(key)) lookFiles.delete(key);
    for (const cache of [characters, figures]) cache.prune(key => !gone(key));
  }
  store.subscribe?.(() => { invalidate(); emit('changed', {}); });

  async function status() {
    const current = await store.status();
    return {
      platform: platform.name,
      packs: current.packs.map(packView),
      bytes: current.bytes,
      limits: current.limits,
      can: {installed: platform.can.installed, download: {...platform.can.download}, skinByName: platform.can.skinByName, reveal: platform.can.reveal, shapes: readsShapes && platform.can.download.shapes},
      mobs: await mobsStatus(current.packs),
      busy: Boolean(job),
    };
  }

  /** Whether mobs are connected: the first shapes pack in the order, how many mobs it has, and whether this
   * version of the app read it (`current`; an older reading is read again with the next connection of the game). */
  async function mobsStatus(packs) {
    const pack = packs.find(other => other.kind === 'shapes');
    if (!pack) return {connected: false, pack: null, version: null, count: 0, current: false};
    const own = await packCatalogue(pack.id).catch(() => null);
    return {connected: true, pack: pack.id, version: pack.version ?? null, count: own?.counts?.mob ?? 0, current: own?.source?.reader === MOBS_READER};
  }

  /** What a person can choose now: installed versions, the downloads, a file. */
  async function sources() {
    const installed = platform.can.installed ? await platform.installed() : [];
    return [
      ...installed.map(version => ({type: 'installed', version: version.id, versionType: version.type, size: version.size, released: version.released ?? null})),
      ...['client', 'shapes'].filter(what => platform.can.download[what]).map(what => ({type: 'download', what})),
      {type: 'file', accept: [...platform.fileTypes]},
    ];
  }

  /**
   * The game a Java resource pack is read over (docs/GAME-ART.md, "A pack read over its game"): the first game pack
   * in the order, read again from where it came without asking the person (the installed version, or the same
   * version downloaded again), and used only when its bytes are the ones that pack was unpacked from. Null when
   * there is none, so the pack is read alone.
   */
  async function gameBase({signal, progress}) {
    const game = (await store.status()).packs.find(pack => pack.kind === 'game');
    if (!game?.version) return null;
    let source = null;
    if (platform.can.installed && (await platform.installed()).some(version => version.id === game.version)) source = {type: 'installed', version: game.version};
    else if (game.origin === 'download' && platform.can.download.client) source = {type: 'download', what: 'client', version: game.version};
    if (!source) return null;
    const opened = await platform.open(source, {signal, onProgress: ({done, total}) => progress({phase: 'base', done, total})});
    return opened?.sha256 === game.sourceHash ? opened.data : null;
  }

  /** Writes a finished job into a new pack: pictures, shapes, then the catalogue, and finishes it; nothing on failure.
   * Files go in batches (one bridge call each on the desktop), several batches at a time. */
  async function writePack(result, description, {signal, progress}) {
    const catalogue = encode(result.catalogue);
    const files = [...result.pictures.map(picture => [`t/${picture.sha256}.png`, picture.bytes]), ...shapeFiles(result.shapes)];
    const total = catalogue.byteLength + files.reduce((sum, [, bytes]) => sum + bytes.byteLength, 0);
    const {limits: storeLimits} = await store.status();
    await store.prepare(total);
    signal?.throwIfAborted();
    const {token, limits} = await store.beginPackWrite(description);
    try {
      // Refused before a byte is written, with the store's own words.
      if (total > limits.available)
        throw total > limits.pack ? storeError('thePackIsLargerThanTheLimit', {size: mib(limits.pack)}) : storeError('gameArtIsLimitedTo', {size: mib(storeLimits.total)});
      let done = 0, next = 0;
      const count = files.length + 1;
      progress({phase: 'storing', done, total: count});
      const batches = [];
      for (let at = 0; at < files.length;) {
        const batch = [];
        let bytes = 0;
        while (at < files.length && batch.length < WRITE_BATCH.files && (!batch.length || bytes + files[at][1].byteLength <= WRITE_BATCH.bytes)) { bytes += files[at][1].byteLength; batch.push(files[at++]); }
        batches.push(batch);
      }
      const write = async batch => {
        if (signal?.aborted) throw gameArtError('cancelled');
        if (store.writePackEntries) await store.writePackEntries(token, batch.map(([name, bytes]) => ({name, bytes})));
        else for (const [name, bytes] of batch) await store.writePackEntry(token, name, bytes);
        progress({phase: 'storing', done: done += batch.length, total: count});
      };
      const lane = async () => { while (next < batches.length) await write(batches[next++]); };
      await Promise.all(Array.from({length: Math.min(WRITES_IN_FLIGHT, batches.length)}, lane));
      // The catalogue goes last, once everything it names is in.
      await write([['catalog.json', catalogue]]);
      signal?.throwIfAborted();
      return await store.finishPackWrite(token);
    } catch (error) {
      await store.cancelPackWrite(token).catch(() => {});
      throw error;
    }
  }

  /**
   * The seam where a job's mob shapes are written (docs/GAME-ART.md, "Characters"): each becomes `geo/<id>.json` in
   * the pack: the box models the catalogue lists in `catalogue.shapes`, which `shapes()` merges, and each mob's looks
   * file.
   */
  function shapeFiles(shapes = []) {
    return shapes.map(({id, model}) => [`geo/${id}.json`, encode(model)]);
  }

  /** One source read, unpacked and stored as one pack: its view, null when the person closed the file dialog, or
   * `{skipped: true}` when the platform says the source is the release `have` names (nothing new to read). */
  async function addPack(source, {signal, progress, base, have = null}) {
    const opened = await platform.open(source, {signal, have, onProgress: ({phase, done, total}) => progress({phase: 'source', download: phase === 'downloading', done, total})});
    if (!opened) return null;
    if (opened.skipped) return {skipped: true};
    signal.throwIfAborted();
    const result = await runJob({source: opened.data, expect: opened.expect}, {signal,
      onProgress: event => { if (event.phase !== 'done') progress(event); }, base: base ? () => gameBase({signal, progress}) : null});
    signal.throwIfAborted();
    const catalogue = result.catalogue, sourceHash = catalogue.source.sha256;
    // The platform hashed the bytes it handed over; the worker hashed what it read. They are the same bytes or the job is void.
    if (opened.sha256 && opened.sha256 !== sourceHash) throw gameArtError('source-changed');
    const kind = opened.expect === 'shapes' ? 'shapes' : catalogue.source.kind === 'game' ? 'game' : 'pack';
    const version = opened.version ?? catalogue.source.version ?? null;
    const label = kind === 'pack' ? catalogue.source.name ?? opened.label ?? 'Resource pack' : version ?? opened.label ?? kind;
    const pack = await writePack(result, {kind, origin: opened.origin, label, version, sourceHash}, {signal, progress});
    invalidate(new Set((await store.status()).packs.map(other => other.id)));
    return packView(pack);
  }

  /**
   * The mobs that come with the game (docs/GAME-ART.md, "One consent"): the shapes download read and stored as a
   * pack of its own, unless the store already has that release read by this version of the app. Never throws: a
   * failure, a cancellation included, is answered as `{connected, pack, added: false, error}`, and the game stays.
   */
  async function addMobs({signal, progress}) {
    const current = (await store.status()).packs.find(pack => pack.kind === 'shapes') ?? null;
    const own = current && await packCatalogue(current.id).catch(() => null);
    const have = current && own?.source?.reader === MOBS_READER ? current.version : null;
    try {
      const added = await addPack({type: 'download', what: 'shapes'}, {signal, progress, base: false, have});
      return added?.skipped ? {connected: true, pack: packView(current), added: false} : {connected: true, pack: added, added: true};
    } catch (error) {
      const cause = signal.aborted ? gameArtError('cancelled') : error;
      const failure = gameArtError('mobs-missing', {cause: {messageKey: cause.messageKey ?? 'errors.gameArt.theGameArtStoppedUnexpectedly', messageParams: cause.messageParams ?? {}, diagnosticValue: cause.message}});
      return {connected: Boolean(current), pack: current ? packView(current) : null, added: false,
        error: {code: failure.code, cause: typeof cause.code === 'string' ? cause.code : 'failed', message: failure.message, messageKey: failure.messageKey, messageParams: failure.messageParams}};
    }
  }

  /** Whether a connection of `source` brings the mobs too: the game (installed, downloaded or a picked version
   * archive), on a platform that can get them. */
  const bringsMobs = source => readsShapes && Boolean(platform.can.download.shapes)
    && (source?.type === 'installed' || source?.type === 'file' || (source?.type === 'download' && source.what === 'client'));

  /**
   * One job from a person's choice to a finished pack, and on a platform that can get them, the mobs with the game
   * (`{mobs: false}` leaves them out). Resolves to the new pack (with `mobs`: `{connected, pack, added, error?}` when
   * they came with it), or null when the person closed the file dialog. Only one runs at a time: a second call is
   * refused (code `busy`). Aborting `signal` stops it wherever it is and leaves no part of a pack and no download
   * running; once the game is stored, a stop while the mobs are added keeps the game and answers `mobs.error` with
   * the cause `cancelled`. Progress events carry `part` ('game' or 'mobs') and `fraction`, the whole connection's
   * progress from 0 to 1, so a person sees one progress.
   */
  async function connect(source, {onProgress = () => {}, signal, base = true, mobs = true} = {}) {
    if (job) throw gameArtError('busy');
    const controller = new AbortController(), stop = () => controller.abort();
    if (signal?.aborted) throw gameArtError('cancelled');
    signal?.addEventListener('abort', stop, {once: true});
    job = {controller};
    const withMobs = mobs !== false && bringsMobs(source);
    // The share of the bar each part has: downloading the mobs takes far longer than reading an installed game.
    const share = {game: withMobs ? (source.type === 'download' ? 0.4 : 0.15) : 1};
    share.mobs = 1 - share.game;
    const progress = part => event => {
      const detail = {...event, part, fraction: Math.min(1, (part === 'mobs' ? share.game : 0) + share[part] * partFraction(event))};
      emit('progress', detail);
      try { onProgress(detail); } catch { /* a listener's failure is not the job's */ }
    };
    const own = controller.signal;
    let pack = null;
    try {
      pack = await addPack(source, {signal: own, progress: progress('game'), base});
      if (!pack) return null;
      const result = {...pack};
      if (withMobs && pack.kind === 'game') {
        result.mobs = await addMobs({signal: own, progress: progress('mobs')});
        if (!result.mobs.added) invalidate(new Set((await store.status()).packs.map(other => other.id)));
      }
      progress(result.mobs ? 'mobs' : 'game')({phase: 'done', done: 1, total: 1});
      emit('connected', {pack});
      if (result.mobs?.added) emit('connected', {pack: result.mobs.pack});
      emit('changed', {});
      return result;
    } catch (error) {
      if (controller.signal.aborted) throw gameArtError('cancelled');
      throw error;
    } finally {
      signal?.removeEventListener('abort', stop);
      job = null;
    }
  }

  /** A pack's parsed catalogue, read once while the pack is in the store. */
  async function packCatalogue(id) {
    if (!catalogues.has(id)) {
      const reading = store.readGameArt(id, 'catalog.json').then(bytes => JSON.parse(new TextDecoder().decode(bytes)));
      catalogues.set(id, reading);
      reading.catch(() => catalogues.delete(id));
    }
    return catalogues.get(id);
  }

  /**
   * The merged catalogue: every pack's entries, the first pack in the order winning by key, each entry with the
   * `pack` it came from. Built from the catalogues alone (no picture is opened), kept until the store changes.
   * `{packs: [{id, kind, label, version, atlas, tints}], entries, get(key), shapes: [{id, pack}]}`.
   */
  function catalogue() {
    if (merged?.revision === revision) return merged.view;
    const at = revision;
    const view = (async () => {
      const current = await store.status();
      // A pack another tab removed lets go of its caches here.
      prune(new Set(current.packs.map(pack => pack.id)));
      const packs = [], byKey = new Map(), shapes = new Map();
      for (const pack of current.packs) {
        const own = await packCatalogue(pack.id);
        packs.push({id: pack.id, kind: pack.kind, label: pack.label, version: pack.version ?? null, atlas: own.atlas ?? null, tints: own.tints ?? null});
        // Names are the app's own wording of an id (catalog.mjs), so a pack read by an older version reads as a new one.
        for (const entry of own.entries ?? []) if (!byKey.has(entry.key)) byKey.set(entry.key, {...entry, ...(NAMED_KINDS.has(entry.kind) && typeof entry.id === 'string' ? {name: displayName(entry.id)} : {}), pack: pack.id});
        for (const id of own.shapes ?? []) if (!shapes.has(id)) shapes.set(id, {id, pack: pack.id});
      }
      const entries = sortEntries([...byKey.values()]);
      return {packs, entries, get: key => byKey.get(key) ?? null, shapes: [...shapes.values()]};
    })();
    merged = {revision: at, view};
    view.catch(() => { if (merged?.view === view) merged = null; });
    return view;
  }

  /** A picture's PNG bytes: `entry` is a merged entry (its `picture`, or `top.picture` with `{top: true}`), or
   * `{pack, picture}`. With `{as: 'bitmap'}`, a new ImageBitmap the caller owns and closes. */
  async function picture(entry, {as = 'bytes', top = false} = {}) {
    const sha256 = top ? entry?.top?.picture : entry?.picture, pack = entry?.pack;
    const key = `${pack}/${sha256}`;
    let bytes = pictures.get(key);
    if (bytes) { pictures.delete(key); pictures.set(key, bytes); }
    else {
      bytes = new Uint8Array(await store.readGameArt(pack, `t/${sha256}.png`));
      if (bytes.byteLength <= pictureCache.bytes / 4) {
        pictures.set(key, bytes); pictureBytes += bytes.byteLength;
        for (const [old, value] of pictures) {
          if (pictureBytes <= pictureCache.bytes && pictures.size <= pictureCache.count) break;
          pictures.delete(old); pictureBytes -= value.byteLength;
        }
      }
    }
    return as === 'bitmap' ? decodeBitmap(bytes) : bytes;
  }

  /** A pack's atlas (docs/GAME-ART.md, "The catalogue"): `{description, bitmap}`, the bitmap decoded once and shared
   * while the pack is in the store (do not close it), or `{description, bytes}` with `{as: 'bytes'}`. Null without one. */
  async function atlas(packId, {as = 'bitmap'} = {}) {
    const description = (await packCatalogue(packId)).atlas;
    if (!description) return null;
    if (as === 'bytes') return {description, bytes: await picture({pack: packId, picture: description.picture})};
    if (!atlases.has(packId)) {
      const decoding = picture({pack: packId, picture: description.picture}).then(decodeBitmap);
      atlases.set(packId, decoding);
      decoding.catch(() => atlases.delete(packId));
    }
    return {description, bitmap: await atlases.get(packId)};
  }

  /** The merged shapes (first pack wins by id), and one shape's model. */
  async function shapes() { return (await catalogue()).shapes; }
  async function shape(entry) { return JSON.parse(new TextDecoder().decode(await store.readGameArt(entry.pack, `geo/${entry.id}.json`))); }

  // ---- characters (docs/GAME-ART.md, "Characters")

  const mobEntry = entry => {
    if (entry?.kind !== 'mob' || typeof entry.pack !== 'string' || typeof entry.shape !== 'string') throw gameArtError('not-a-character');
    return entry;
  };
  /** A mob's choices of look, for an interface to show: `[{id, name, kind: 'toggle'|'list'|'colour', default,
   * options: [{value, name?, color?}], requires?}]`, read from the catalogue entry without opening a file. */
  function looks(entry) {
    return structuredClone(mobEntry(entry).choices ?? []);
  }

  /** A mob's looks file, parsed once and kept while it is among the last few used. */
  function looksFile(entry) {
    const key = `${entry.pack}/${entry.looks}`;
    let reading = lookFiles.get(key);
    if (reading) { lookFiles.delete(key); lookFiles.set(key, reading); return reading; }
    reading = store.readGameArt(entry.pack, `geo/${entry.looks}.json`).then(bytes => JSON.parse(new TextDecoder().decode(bytes)));
    lookFiles.set(key, reading);
    reading.catch(() => { if (lookFiles.get(key) === reading) lookFiles.delete(key); });
    for (const old of lookFiles.keys()) { if (lookFiles.size <= CHARACTER_CACHE.looks) break; lookFiles.delete(old); }
    return reading;
  }

  /** The default look is read as the store keeps it; any other is made from the mob's looks file and pictures. With
   * `worn` (blocks the game draws on the mob, mob-blocks.mjs), their pictures are added to what was made. */
  async function makeCharacter(entry, selection, worn = null) {
    let made;
    if (!Object.keys(selection).length) {
      const [model, bytes] = await Promise.all([shape({id: entry.shape, pack: entry.pack}), picture(entry)]);
      if (!worn) return {model, picture: {bytes, sha256: entry.picture, width: entry.width, height: entry.height}};
      made = {model, picture: await decode(bytes, 'character.png')};
    } else {
      made = await makeLook(await looksFile(entry), selection, async sha256 => decode(await picture({pack: entry.pack, picture: sha256}), 'layer.png'));
    }
    let blocks = null;
    if (worn) {
      const pictures = await Promise.all(worn.blocks.map(block => block && entryPicture(block.entry, {top: block.top})));
      const dressed = addMobBlocks(made, {pieces: worn.pieces, pictures});
      if (dressed !== made) {
        made = dressed;
        blocks = [...new Map(worn.blocks.filter(Boolean).map(({entry: block}) => [block.key, {pack: block.pack, key: block.key, sha256: block.picture}])).values()];
      }
    }
    const bytes = encodeRGBAPNG(made.picture.data, made.picture.width, made.picture.height);
    return {model: made.model, picture: {bytes, sha256: await sha256Hex(bytes), width: made.picture.width, height: made.picture.height}, ...(blocks ? {blocks} : {})};
  }

  /** The blocks a mob in a look wears that the game draws in code, found in the merged catalogue: `{pieces, blocks}`,
   * each block `{entry, top}` or null where no pack has it; null when the mob wears none or its first block is missing. */
  async function wornBlocks(entry, selection) {
    const worn = mobBlocks(entry.id, selection);
    if (!worn.pieces.length) return null;
    const view = await catalogue();
    const blocks = worn.blocks.map(({key, top}) => {
      const block = view.get(key);
      return block && (!top || block.top?.picture) ? {entry: block, top: Boolean(top)} : null;
    });
    return blocks[0] ? {pieces: worn.pieces, blocks} : null;
  }

  /**
   * A mob as a character: `{model, picture: {bytes, sha256, width, height}, name, source}`. `entry` is a merged
   * catalogue entry of kind `mob`; `look` its choices (`{"query.is_baby": 1, "tint.wool": 14}`; absent ones take
   * their defaults). `source` is what a figure records: `{pack, key, look, sha256}`, `look` holding only what differs
   * from the defaults. The model is the caller's; the picture's bytes are shared and must not be changed.
   */
  async function character(entry, look = {}) {
    mobEntry(entry);
    const selection = normalLook(entry.choices, look);
    const worn = await wornBlocks(entry, selection);
    // The same look wearing other packs' blocks is another character.
    const wearing = worn ? `/${worn.blocks.map(block => block ? `${block.entry.pack}:${block.top ? block.entry.top.picture : block.entry.picture}` : '-').join(',')}` : '';
    const made = await characters.get(`${entry.pack}/${entry.key}/${JSON.stringify(selection)}${wearing}`, () => makeCharacter(entry, selection, worn));
    return {model: structuredClone(made.model), picture: {...made.picture}, name: entry.name,
      source: {pack: entry.pack, key: entry.key, look: {...selection}, sha256: made.picture.sha256, ...(made.blocks ? {blocks: made.blocks.map(block => ({...block}))} : {})}};
  }

  /**
   * The game's own player skins in the merged view (docs/GAME-ART.md, "The game's own skins"): `[{key, id, name, pack,
   * picture, arms, default}]`, `picture` the SHA-256 of its skin (for `picture()`), `arms` the arm widths the game has
   * a skin for ('classic', 'slim'), the one a new player wears (`default`) first and the rest by name. Empty with no game connected, or a game read by a version of the app that
   * did not read skins.
   */
  async function skins() {
    const listed = (await catalogue()).entries.filter(entry => entry.kind === 'skin').map(entry => ({key: entry.key, id: entry.id, name: entry.name, pack: entry.pack, picture: entry.picture,
      arms: entry.slim ? ['classic', 'slim'] : [entry.arms === 'slim' ? 'slim' : 'classic'], default: entry.id === DEFAULT_SKIN}));
    return listed.sort((a, b) => Number(b.default) - Number(a.default));
  }
  /** The merged entry of the skin a new player wears, or null (no game connected, or a store that cannot be read). */
  async function defaultGameSkin() {
    try { return (await catalogue()).get(`skin/${DEFAULT_SKIN}`); } catch { return null; }
  }

  /**
   * A player as a character, with no game art needed: `skin` is a skin file's bytes (a PNG); one of the game's own
   * skins (a `skins()` item or its merged entry); `'plain'`, the app's own plain skin; or `'default'`, what a new player
   * wears: the game's default skin (Steve) when the game is connected, else the app's plain skin. `{arms}` ('classic' or
   * 'slim') overrides what the skin shows, and picks the game's skin for those arms where it has one. Answers as
   * `character`, with `source` `{kind: 'own-skin', sha256}`, plus `default: true` for the app's skin and `skin` (its
   * key) for one of the game's. A picture that is not a skin is refused with the skin reader's message.
   */
  async function playerCharacter(skin = 'default', {arms = null} = {}) {
    if (arms !== null && !PLAYER_ARMS.includes(arms)) throw new RangeError(`Unknown arms ${arms}`);
    const game = skin === 'default' ? await defaultGameSkin()
      : typeof skin?.key === 'string' && skin.key.startsWith('skin/') ? (await catalogue()).get(skin.key) : null;
    if (skin !== 'default' && skin !== 'plain' && typeof skin?.key === 'string' && !game) throw gameArtError('not-a-skin');
    let decoded, name = null;
    if (game) {
      const wanted = arms ?? game.arms ?? 'classic';
      // The game's skin for the arms wanted where it has one; else its only skin, worn with those arms.
      const picked = wanted === 'slim' && game.slim ? game.slim.picture : game.picture;
      decoded = await decode(await picture({pack: game.pack, picture: picked}), 'skin.png');
      name = game.name;
      arms ??= game.arms === 'slim' ? 'slim' : 'classic';
    } else if (skin === 'default' || skin === 'plain') decoded = defaultSkin();
    else {
      const bytes = skin instanceof ArrayBuffer ? new Uint8Array(skin) : ArrayBuffer.isView(skin) ? new Uint8Array(skin.buffer, skin.byteOffset, skin.byteLength) : null;
      if (!bytes?.byteLength) throw messageError(new Error('Not a picture'), 'errors.skins.notAPicture');
      try { decoded = await decode(bytes, 'skin.png'); }
      catch (error) { throw error?.messageKey === 'errors.gameArt.aPictureIsLargerThanAllowed' ? error : messageError(new Error('Not a picture'), 'errors.skins.notAPicture'); }
    }
    const read = readSkin(decoded);
    const bytes = encodeRGBAPNG(read.picture.data, read.picture.width, read.picture.height), sha256 = await sha256Hex(bytes);
    const model = playerShape(arms ?? read.arms);
    const plain = !game && (skin === 'default' || skin === 'plain');
    return {model, picture: {bytes, sha256, width: read.picture.width, height: read.picture.height}, name: name ?? model.name,
      source: game ? {kind: 'own-skin', sha256, skin: game.key} : plain ? {kind: 'own-skin', sha256, default: true} : {kind: 'own-skin', sha256}};
  }

  // ---- items and interface pictures as figures (docs/GAME-ART.md, "Items and interface pictures as figures")

  /** An entry's picture as the catalogue describes it (its top picture with `{top: true}`): its first frame (an animated
   * picture is a strip of frames), in its tint where the game colours a grey picture. */
  async function entryPicture(entry, {top = false} = {}) {
    const described = top ? entry.top : entry;
    const decoded = await decode(await picture(entry, {top}), 'picture.png');
    const width = Math.min(described.width ?? decoded.width, decoded.width), height = Math.min(described.height ?? decoded.height, decoded.height);
    const frame = width === decoded.width && height === decoded.height ? decoded : crop(decoded, 0, 0, width, height);
    return described.tint?.color && !described.tint.baked ? tinted(frame, parseHex(described.tint.color)) : frame;
  }
  /** A made shape as what a figure is built from: its texture encoded once and named by its SHA-256. */
  async function figureOf({model, texture}) {
    const bytes = encodeRGBAPNG(texture.data, texture.width, texture.height), sha256 = await sha256Hex(bytes);
    return {model, picture: {bytes, sha256, width: texture.width, height: texture.height}};
  }
  const figureAnswer = (entry, made) => ({model: structuredClone(made.model), picture: {...made.picture}, name: entry.name,
    source: {pack: entry.pack, key: entry.key, sha256: made.picture.sha256}});
  const mergedEntry = (entry, kinds, code) => {
    if (!kinds.includes(entry?.kind) || typeof entry.pack !== 'string' || typeof entry.picture !== 'string') throw gameArtError(code);
    return entry;
  };

  /**
   * An item, or a block held as one, as a figure: `{model, picture: {bytes, sha256, width, height}, name, source}`, the
   * model made by `itemShape` (item-shapes.mjs: one part a texel deep that takes its holder's orientation, its origin at
   * the grip, a node at its tip), held as a tool, a block or another item as `heldKind` says. `entry` is a merged
   * catalogue entry of kind `item` or `block` (anything else fails with `not-an-item`); `source` is `{pack, key,
   * sha256}`. The model is the caller's own copy; the picture's bytes are shared and must not be changed.
   */
  async function item(entry) {
    mergedEntry(entry, ['item', 'block'], 'not-an-item');
    const made = await figures.get(`${entry.pack}/${entry.key}`, async () =>
      figureOf(itemShape(await entryPicture(entry), {name: entry.name, kind: heldKind(entry)})));
    return figureAnswer(entry, made);
  }

  /**
   * An interface picture (a heart, the hotbar, its selection) as a figure, answered as `item` answers: a flat model of
   * one part and one box the size of the picture (`spriteShape`), standing on the middle of its lower edge. `entry` is a
   * merged catalogue entry of kind `ui` (anything else fails with `not-a-sprite`).
   */
  async function sprite(entry) {
    mergedEntry(entry, ['ui'], 'not-a-sprite');
    const made = await figures.get(`${entry.pack}/${entry.key}`, async () => figureOf(spriteShape(await entryPicture(entry), {name: entry.name})));
    return figureAnswer(entry, made);
  }

  async function setOrder(order) {
    const next = await store.setPackOrder(order);
    invalidate();
    const ids = next.packs.map(pack => pack.id);
    emit('order', {order: ids});
    emit('changed', {});
    return ids;
  }

  async function remove(id) {
    const next = await store.removePack(id);
    invalidate(new Set(next.packs.map(pack => pack.id)));
    emit('removed', {id});
    emit('changed', {});
    return next.packs.map(packView);
  }

  async function skinByName(name) {
    if (!platform.can.skinByName) throw gameArtError('not-in-this-build');
    return platform.skinByName(name);
  }

  function cancel() { job?.controller.abort(); }

  return {status, sources, connect, cancel, catalogue, picture, atlas, shapes, shape, looks, character, playerCharacter, skins, item, sprite, setOrder, remove, skinByName,
    reveal: () => platform.reveal(), on, get busy() { return Boolean(job); }};
}

let shared = null;
/** The app's one service, on the platform this build runs on. */
export function gameArtService() {
  const bridge = globalThis.window?.stykDesktop;
  shared ??= createGameArtService({platform: typeof bridge?.gameArtStatus === 'function' ? desktopPlatform(bridge) : webPlatform()});
  return shared;
}
