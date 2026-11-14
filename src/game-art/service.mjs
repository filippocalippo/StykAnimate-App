import {messageError} from '../localized-error.mjs';
import {gameArtError, sortEntries} from './catalog.mjs';
import {readsShapes, runGameArtJob} from './extract-client.mjs';
import {desktopPlatform, webPlatform} from './platforms.mjs';

/**
 * The interface's one door to game art (docs/GAME-ART.md, "The service"), the same on the desktop and in the
 * browser: it **connects** a source (reads it, unpacks it on the worker, writes the pack into the store, with
 * progress, cancellation and clear failures), **lists** what is connected, and **gives** catalogues, pictures and
 * shapes to whoever shows or places them. Where the bytes come from and where they are kept is the platform's
 * (platforms.mjs); this module has no branch on it.
 *
 * Events (`on(type, listener)`, which returns a function that stops listening): `progress` {phase, done, total},
 * `connected` {pack}, `removed` {id}, `order` {order}, and `changed` after any of those or when another tab
 * changed the store.
 */

const PICTURE_CACHE = Object.freeze({bytes: 8 * 1024 * 1024, count: 512});
const WRITES_IN_FLIGHT = 4;
const encode = value => new TextEncoder().encode(JSON.stringify(value));
const storeError = (key, params) => messageError(new Error(''), `desktop.gameArtStore.errors.${key}`, params);
const mib = bytes => Math.ceil(bytes / (1024 * 1024));

/** What the status says of a pack: no more than the interface needs to show and order it. */
const packView = pack => ({id: pack.id, kind: pack.kind, origin: pack.origin, label: pack.label, version: pack.version ?? null,
  sourceHash: pack.sourceHash, bytes: pack.bytes, counts: pack.counts, created: pack.created});

/**
 * @param {{platform: object, runJob?: Function, pictureCache?: {bytes: number, count: number},
 *   decodeBitmap?: (bytes: Uint8Array) => Promise<ImageBitmap>}} options `runJob` is `runGameArtJob` (a worker);
 *   tests give one that runs the job in place.
 */
export function createGameArtService({platform, runJob = runGameArtJob, pictureCache = PICTURE_CACHE,
  decodeBitmap = bytes => createImageBitmap(new Blob([bytes], {type: 'image/png'}), {premultiplyAlpha: 'none', colorSpaceConversion: 'none'})} = {}) {
  const store = platform.store;
  const listeners = new Map();
  let job = null;           // the one connection running
  let revision = 0;         // advanced whenever the store changes
  let merged = null;        // {revision, view} or a promise of one
  const catalogues = new Map(); // pack id -> its parsed catalogue, for the packs in the store only
  const pictures = new Map();   // `${pack}/${sha256}` -> bytes, least recently used first
  let pictureBytes = 0;
  const atlases = new Map();    // pack id -> promise of its atlas bitmap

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
    for (const cache of [catalogues, atlases]) for (const id of [...cache.keys()]) if (!packIds.has(id)) cache.delete(id);
    for (const [key, bytes] of [...pictures]) if (!packIds.has(key.slice(0, key.indexOf('/')))) { pictures.delete(key); pictureBytes -= bytes.byteLength; }
  }
  store.subscribe?.(() => { invalidate(); emit('changed', {}); });

  async function status() {
    const current = await store.status();
    return {
      platform: platform.name,
      packs: current.packs.map(packView),
      bytes: current.bytes,
      limits: current.limits,
      can: {installed: platform.can.installed, download: {...platform.can.download}, skinByName: platform.can.skinByName, reveal: platform.can.reveal, shapes: readsShapes},
      busy: Boolean(job),
    };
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

  /** Writes a finished job into a new pack: pictures, shapes, then the catalogue, and finishes it; nothing on failure. */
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
      const write = async (name, bytes) => {
        if (signal?.aborted) throw gameArtError('cancelled');
        await store.writePackEntry(token, name, bytes);
        progress({phase: 'storing', done: ++done, total: count});
      };
      const lane = async () => { while (next < files.length) await write(...files[next++]); };
      await Promise.all(Array.from({length: Math.min(WRITES_IN_FLIGHT, files.length)}, lane));
      // The catalogue goes last, once everything it names is in.
      await write('catalog.json', catalogue);
      signal?.throwIfAborted();
      return await store.finishPackWrite(token);
    } catch (error) {
      await store.cancelPackWrite(token).catch(() => {});
      throw error;
    }
  }

  /**
   * The seam where a job's mob shapes are written (docs/GAME-ART.md, "The service"): each becomes `geo/<id>.json`
   * in the pack, and the catalogue lists their ids (`catalogue.shapes`), which `shapes()` merges. The shapes reader
   * joins in extract.mjs (`READ_SHAPES`); nothing here changes when it does.
   */
  function shapeFiles(shapes = []) {
    return shapes.map(({id, model}) => [`geo/${id}.json`, encode(model)]);
  }

  /**
   * One job from a person's choice to a finished pack. Resolves to the new pack, or null when the person closed the
   * file dialog. Only one runs at a time: a second call is refused (code `busy`). Aborting `signal` stops it wherever
   * it is and leaves no part of a pack and no download running.
   */
  async function connect(source, {onProgress = () => {}, signal, base = true} = {}) {
    if (job) throw gameArtError('busy');
    const controller = new AbortController(), stop = () => controller.abort();
    if (signal?.aborted) throw gameArtError('cancelled');
    signal?.addEventListener('abort', stop, {once: true});
    job = {controller};
    const progress = event => { emit('progress', event); try { onProgress(event); } catch { /* a listener's failure is not the job's */ } };
    try {
      const own = controller.signal;
      const opened = await platform.open(source, {signal: own, onProgress: ({phase, done, total}) => progress({phase: 'source', download: phase === 'downloading', done, total})});
      if (!opened) return null;
      own.throwIfAborted();
      const result = await runJob({source: opened.data, expect: opened.expect}, {signal: own,
        onProgress: event => { if (event.phase !== 'done') progress(event); }, base: base ? () => gameBase({signal: own, progress}) : null});
      own.throwIfAborted();
      const catalogue = result.catalogue, sourceHash = catalogue.source.sha256;
      // The platform hashed the bytes it handed over; the worker hashed what it read. They are the same bytes or the job is void.
      if (opened.sha256 && opened.sha256 !== sourceHash) throw gameArtError('source-changed');
      const kind = opened.expect === 'shapes' ? 'shapes' : catalogue.source.kind === 'game' ? 'game' : 'pack';
      const version = opened.version ?? catalogue.source.version ?? null;
      const label = kind === 'pack' ? catalogue.source.name ?? opened.label ?? 'Resource pack' : version ?? opened.label ?? kind;
      const pack = await writePack(result, {kind, origin: opened.origin, label, version, sourceHash}, {signal: own, progress});
      invalidate(new Set((await store.status()).packs.map(other => other.id)));
      const view = packView(pack);
      progress({phase: 'done', done: 1, total: 1});
      emit('connected', {pack: view});
      emit('changed', {});
      return view;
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
        for (const entry of own.entries ?? []) if (!byKey.has(entry.key)) byKey.set(entry.key, {...entry, pack: pack.id});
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

  return {status, sources, connect, cancel, catalogue, picture, atlas, shapes, shape, setOrder, remove, skinByName,
    reveal: () => platform.reveal(), on, get busy() { return Boolean(job); }};
}

let shared = null;
/** The app's one service, on the platform this build runs on. */
export function gameArtService() {
  const bridge = globalThis.window?.stykDesktop;
  shared ??= createGameArtService({platform: typeof bridge?.gameArtStatus === 'function' ? desktopPlatform(bridge) : webPlatform()});
  return shared;
}
