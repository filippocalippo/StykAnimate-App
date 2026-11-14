import {messageError} from '../localized-error.mjs';
import {gameArtError} from './catalog.mjs';

/** The game-art store of the browser build (docs/GAME-ART.md, "Browser"): the contract of the desktop's store
 * (desktop/game-art-store.cjs) over IndexedDB, with the same calls, names, limits and messages, so the service
 * (service.mjs) does not know which one it has. Its own database, `stykanimate-game-art`, as My library has its own
 * (src/web-library.mjs):
 *
 *   meta    'index' -> {version: 1, order: [packId, ...]}     the packs in priority order, the first wins
 *   packs   <id> -> the pack's description (pack.json on the desktop)
 *   files   '<id>/catalog.json', '<id>/t/<sha256>.png', '<id>/geo/<shape>.json' -> ArrayBuffer
 *   writes  <token> -> {token, id, touched}                   a pack being written
 *
 * A write puts its files under the id its pack will have, which no index names until the write finishes: finishing
 * writes the description, the order and (for a pack that replaces another) the removal of the old one in one
 * transaction, so a pack is complete or absent. A cancelled or failed write deletes its files; one a closed tab
 * left behind is deleted the next time the store opens, ten minutes after its last call. Files are ArrayBuffers,
 * as My library keeps them (WebKit cannot keep a Blob in IndexedDB reliably). */
const MiB = 1024 * 1024;
export const LIMITS = Object.freeze({total: 512 * MiB, pack: 200 * MiB, entries: 50000, picture: 4 * MiB, shape: 4 * MiB, catalog: 32 * MiB, packs: 32, writes: 2,
  batchEntries: 256, batchBytes: 16 * MiB});
const KINDS = new Set(['game', 'shapes', 'pack']);
const ORIGINS = new Set(['installed', 'download', 'file']);
const SHA256 = /^[a-f0-9]{64}$/;
const PICTURE = /^t\/([a-f0-9]{64})\.png$/;
const SHAPE = /^geo\/([a-z0-9_][a-z0-9_.-]{0,127})\.json$/;
const RESERVED = /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/;
const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
const IDLE_MS = 10 * 60 * 1000;
// Pictures are many and small: they are written a batch at a time, in one transaction each.
const BATCH = {entries: 128, bytes: 8 * MiB};
export const DATABASE = 'stykanimate-game-art';
const CHANNEL = 'stykanimate-game-art';

const fail = (key, params = {}) => messageError(new Error(''), `desktop.gameArtStore.errors.${key}`, params);
const mib = bytes => Math.ceil(bytes / MiB);
const hex = buffer => [...new Uint8Array(buffer)].map(byte => byte.toString(16).padStart(2, '0')).join('');

/** What a name stands for: {type: 'catalog'|'picture'|'shape', file, hash?}, or null. The desktop store's rule. */
export function entryName(name) {
  if (typeof name !== 'string' || name.length > 160) return null;
  if (name === 'catalog.json') return {type: 'catalog', file: name};
  const picture = PICTURE.exec(name);
  if (picture) return {type: 'picture', file: name, hash: picture[1]};
  const shape = SHAPE.exec(name);
  if (shape && !RESERVED.test(shape[1]) && !shape[1].endsWith('.')) return {type: 'shape', file: name};
  return null;
}

/** Bytes as a fresh ArrayBuffer of their own (a view is copied out), or null. */
function ownBytes(value) {
  if (value instanceof ArrayBuffer) return value.slice(0);
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) return value.buffer.slice(value.byteOffset, value.byteOffset + value.byteLength);
  return null;
}

function text(value, max) {
  return typeof value === 'string' && value.trim() && value.length <= max && !/[\x00-\x1f\x7f]/.test(value) ? value.trim() : null;
}

function description(options) {
  const kind = options?.kind, origin = options?.origin, label = text(options?.label, 120);
  const version = options?.version === undefined || options?.version === null ? null : text(options.version, 64);
  const sourceHash = options?.sourceHash;
  if (!KINDS.has(kind) || !ORIGINS.has(origin) || !label || (options?.version != null && !version) || typeof sourceHash !== 'string' || !SHA256.test(sourceHash))
    throw fail('invalidPackDescription');
  return {kind, origin, label, version, sourceHash};
}

const randomId = () => hex(crypto.getRandomValues(new Uint8Array(8)));
const fileKey = (id, name) => `${id}/${name}`;

// --- Storage backends -------------------------------------------------------------------------------------------

/**
 * Both backends give `transaction(work, {write})`: `work` receives a tx with get(store, key), put(store, key, value),
 * remove(store, key), removePrefix(store, prefix) and all(store) ([key, value] pairs), and runs as one atomic step.
 * Stores: meta, packs, files, writes.
 */
export class MemoryBackend {
  constructor() { this.stores = {meta: new Map(), packs: new Map(), files: new Map(), writes: new Map()}; this.chain = Promise.resolve(); }
  transaction(work) {
    const run = async () => {
      const saved = Object.fromEntries(Object.entries(this.stores).map(([name, map]) => [name, new Map(map)]));
      const tx = {
        get: async (store, key) => this.stores[store].get(key),
        put: async (store, key, value) => { this.stores[store].set(key, value); },
        remove: async (store, key) => { this.stores[store].delete(key); },
        removePrefix: async (store, prefix) => { for (const key of [...this.stores[store].keys()]) if (key.startsWith(prefix)) this.stores[store].delete(key); },
        all: async store => [...this.stores[store]],
      };
      try { return await work(tx); } catch (error) { this.stores = saved; throw error; }
    };
    const result = this.chain.then(run);
    this.chain = result.catch(() => {});
    return result;
  }
}

const settle = request => new Promise((resolve, reject) => { request.onsuccess = () => resolve(request.result); request.onerror = () => reject(request.error); });

export class IndexedDbBackend {
  constructor({factory = globalThis.indexedDB, name = DATABASE} = {}) { this.factory = factory; this.name = name; this.opening = null; }
  open() {
    this.opening ??= new Promise((resolve, reject) => {
      if (!this.factory) { reject(gameArtStoreError('thisBrowserCannotKeepGameArt')); return; }
      let request;
      try { request = this.factory.open(this.name, 1); } catch { this.opening = null; reject(gameArtStoreError('thisBrowserCannotKeepGameArt')); return; }
      request.onupgradeneeded = () => { for (const store of ['meta', 'packs', 'files', 'writes']) request.result.createObjectStore(store); };
      request.onsuccess = () => {
        const db = request.result;
        // Another tab upgrading or the browser closing the connection: reopen on the next use.
        db.onversionchange = () => { db.close(); this.opening = null; };
        db.onclose = () => { this.opening = null; };
        resolve(db);
      };
      request.onerror = () => { this.opening = null; reject(request.error ?? gameArtStoreError('thisBrowserCannotKeepGameArt')); };
      request.onblocked = () => { this.opening = null; reject(gameArtStoreError('closeTheOtherTabsToOpenGameArt')); };
    });
    return this.opening;
  }
  async transaction(work, {write = false} = {}) {
    const db = await this.open();
    return new Promise((resolve, reject) => {
      let transaction;
      try { transaction = db.transaction(['meta', 'packs', 'files', 'writes'], write ? 'readwrite' : 'readonly'); } catch (error) { this.opening = null; reject(error); return; }
      const store = name => transaction.objectStore(name);
      const tx = {
        get: (name, key) => settle(store(name).get(key)),
        put: (name, key, value) => settle(store(name).put(value, key)),
        remove: (name, key) => settle(store(name).delete(key)),
        removePrefix: (name, prefix) => settle(store(name).delete(IDBKeyRange.bound(prefix, `${prefix}￿`))),
        all: async name => { const [keys, values] = await Promise.all([settle(store(name).getAllKeys()), settle(store(name).getAll())]); return keys.map((key, i) => [key, values[i]]); },
      };
      let value, failure;
      transaction.oncomplete = () => resolve(value);
      transaction.onabort = () => reject(failure ?? transaction.error ?? fail('notEnoughDiskSpace'));
      transaction.onerror = () => { failure ??= transaction.error; };
      // The work must only wait on the tx's own requests, or the transaction would finish under it.
      Promise.resolve().then(() => work(tx)).then(result => { value = result; }, error => { failure = error; try { transaction.abort(); } catch { /* already finished */ } });
    });
  }
}

function gameArtStoreError(key) { return messageError(new Error(''), `errors.gameArt.${key}`, {}); }

/** A full browser says so in words a person can act on; everything else passes through. */
const friendly = error => error?.name === 'QuotaExceededError' ? fail('notEnoughDiskSpace') : error;

// --- The store --------------------------------------------------------------------------------------------------

export class WebGameArtStore {
  constructor({backend = new IndexedDbBackend(), limits = {}, idleMs = IDLE_MS, now = Date.now, storage = globalThis.navigator?.storage,
    channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel(CHANNEL) : null} = {}) {
    this.backend = backend; this.limits = {...LIMITS, ...limits}; this.idleMs = idleMs; this.now = now; this.storage = storage;
    this.writes = new Map(); // token -> job, this tab's writes
    this.ready = null;
    this.listeners = new Set();
    this.channel = channel;
    if (channel) channel.onmessage = () => { for (const listener of this.listeners) listener(); };
  }

  run(work, {write = false} = {}) { return this.backend.transaction(work, {write}).catch(error => { throw friendly(error); }); }

  /** Opens the store: what a closed tab's write left behind is removed once it has been idle long enough. */
  init() {
    this.ready ??= this.run(async tx => {
      for (const [token, write] of await tx.all('writes')) {
        if (this.writes.has(token) || this.now() - (write?.touched ?? 0) < this.idleMs) continue;
        await tx.removePrefix('files', `${write?.id}/`);
        await tx.remove('writes', token);
      }
    }, {write: true}).catch(error => { this.ready = null; throw error; });
    return this.ready;
  }

  /** Another tab changed the store (a pack added, removed or reordered). Returns an unsubscribe function. */
  subscribe(listener) { this.listeners.add(listener); return () => this.listeners.delete(listener); }
  announce() { try { this.channel?.postMessage({type: 'changed'}); } catch { /* a closed channel */ } }

  async read(tx) {
    const index = await tx.get('meta', 'index');
    const order = [], packs = new Map();
    for (const id of Array.isArray(index?.order) ? index.order : []) {
      const pack = await tx.get('packs', id);
      if (pack && !packs.has(id)) { packs.set(id, pack); order.push(id); }
    }
    return {order, packs};
  }
  statusOf({order, packs}) {
    return {packs: order.map(id => ({id, ...packs.get(id)})), bytes: order.reduce((sum, id) => sum + packs.get(id).bytes.total, 0), limits: {total: this.limits.total, pack: this.limits.pack}};
  }

  async status() { await this.init(); return this.statusOf(await this.run(tx => this.read(tx))); }

  /**
   * Checks, before a job writes `bytes`, that the browser has room for them, and asks it to keep the store
   * (`navigator.storage.persist()`) where it offers that. Refuses with a message that says how much is needed.
   */
  async prepare(bytes) {
    if (this.storage?.persist && !this.persistAsked) {
      this.persistAsked = true;
      try { if (!await this.storage.persisted?.()) await this.storage.persist(); } catch { /* the browser decides */ }
    }
    let estimate = null;
    try { estimate = await this.storage?.estimate?.(); } catch { estimate = null; }
    if (!Number.isFinite(estimate?.quota) || !Number.isFinite(estimate?.usage)) return;
    const free = Math.max(0, estimate.quota - estimate.usage);
    if (bytes > free) throw gameArtError('no-room', {size: mib(bytes), free: Math.floor(free / MiB)});
  }

  async beginPackWrite(options) {
    await this.init();
    const pack = description(options);
    if (this.writes.size >= this.limits.writes) throw fail('anotherPackIsBeingWritten');
    const id = randomId(), token = crypto.randomUUID();
    const state = await this.run(async tx => {
      const state = await this.read(tx);
      await tx.put('writes', token, {token, id, touched: this.now()});
      return state;
    }, {write: true});
    const replaces = state.order.find(other => state.packs.get(other).kind === pack.kind && state.packs.get(other).sourceHash === pack.sourceHash) ?? null;
    if (!replaces && state.order.length >= this.limits.packs) { await this.dropWrite(token, id); throw fail('tooManyPacks', {count: this.limits.packs}); }
    const used = state.order.reduce((sum, other) => other === replaces ? sum : sum + state.packs.get(other).bytes.total, 0);
    const job = {token, id, pack, replaces, used, files: new Map(), bytes: {total: 0, pictures: 0, shapes: 0, catalog: 0}, counts: {pictures: 0, shapes: 0},
      batch: [], batchBytes: 0, flushing: Promise.resolve(), failure: null, cancelled: false, finishing: false, timer: null, touched: this.now()};
    this.writes.set(token, job);
    this.touch(job);
    return {token, limits: {pack: this.limits.pack, available: Math.max(0, Math.min(this.limits.pack, this.limits.total - used))}};
  }

  touch(job) {
    clearTimeout(job.timer);
    job.timer = setTimeout(() => void this.cancelPackWrite(job.token).catch(() => {}), this.idleMs);
    job.timer?.unref?.();
  }

  job(token) {
    const job = typeof token === 'string' ? this.writes.get(token) : null;
    if (!job || job.cancelled || job.finishing) throw fail('thisPackWriteIsNoLongerActive');
    if (job.failure) throw job.failure;
    this.touch(job);
    return job;
  }

  async writePackEntry(token, name, value) {
    const job = this.job(token), entry = entryName(name), bytes = ownBytes(value);
    if (!entry) throw fail('notAGameArtName');
    if (!bytes || !bytes.byteLength) throw fail('anEntryMustContainBytes');
    if (entry.type === 'picture') {
      if (bytes.byteLength > this.limits.picture) throw fail('aPictureIsTooLarge', {size: mib(this.limits.picture)});
      const head = new Uint8Array(bytes, 0, Math.min(8, bytes.byteLength));
      if (!PNG.every((byte, i) => head[i] === byte)) throw fail('aPictureMustBeAPNG');
      if (hex(await crypto.subtle.digest('SHA-256', bytes)) !== entry.hash) throw fail('aPictureMustBeNamedByItsSHA256');
      if (job.files.has(entry.file)) return {written: false, bytes: job.bytes.total};
    } else {
      const limit = entry.type === 'catalog' ? this.limits.catalog : this.limits.shape;
      if (bytes.byteLength > limit) throw fail(entry.type === 'catalog' ? 'theCatalogueIsTooLarge' : 'aShapeIsTooLarge', {size: mib(limit)});
      try { const parsed = JSON.parse(new TextDecoder().decode(bytes)); if (!parsed || typeof parsed !== 'object') throw new SyntaxError(); }
      catch { throw fail(entry.type === 'catalog' ? 'theCatalogueIsNotValidJSON' : 'aShapeIsNotValidJSON'); }
    }
    if (job.cancelled) throw fail('thisPackWriteIsNoLongerActive');
    const previous = job.files.get(entry.file) ?? 0, added = bytes.byteLength - previous;
    if (!previous && job.files.size >= this.limits.entries) throw fail('thePackHasTooManyEntries', {count: this.limits.entries});
    if (job.bytes.total + added > this.limits.pack) throw fail('thePackIsLargerThanTheLimit', {size: mib(this.limits.pack)});
    let writing = 0;
    for (const other of this.writes.values()) writing += other.bytes.total;
    if (job.used + writing + added > this.limits.total) throw fail('gameArtIsLimitedTo', {size: mib(this.limits.total)});
    const group = {catalog: 'catalog', picture: 'pictures', shape: 'shapes'}[entry.type];
    job.files.set(entry.file, bytes.byteLength);
    job.bytes.total += added; job.bytes[group] += added;
    if (!previous && entry.type !== 'catalog') job.counts[group] += 1;
    job.batch.push([fileKey(job.id, entry.file), bytes]); job.batchBytes += bytes.byteLength;
    if (job.batch.length >= BATCH.entries || job.batchBytes >= BATCH.bytes) await this.flush(job);
    return {written: true, bytes: job.bytes.total};
  }

  /** Several files in one call, each checked as `writePackEntry` checks one, under the desktop store's limits for a
   * batch (256 files, 16 MiB). */
  async writePackEntries(token, entries) {
    this.job(token);
    if (!Array.isArray(entries) || !entries.length || entries.length > this.limits.batchEntries) throw fail('aBatchOfEntriesIsNotValid', {count: this.limits.batchEntries});
    let total = 0;
    for (const entry of entries) {
      const value = entry && typeof entry === 'object' ? entry.bytes : null;
      if (!(value instanceof ArrayBuffer) && !(ArrayBuffer.isView(value) && !(value instanceof DataView))) throw fail('aBatchOfEntriesIsNotValid', {count: this.limits.batchEntries});
      total += value.byteLength;
    }
    if (total > this.limits.batchBytes) throw fail('aBatchOfEntriesIsTooLarge', {size: mib(this.limits.batchBytes)});
    let written = 0;
    for (const entry of entries) if ((await this.writePackEntry(token, entry.name, entry.bytes)).written) written++;
    return {written, bytes: this.writes.get(token)?.bytes.total ?? 0};
  }

  /** Writes the queued files of a job in one transaction; a failure stays with the job and ends it. */
  flush(job) {
    const batch = job.batch.splice(0);
    job.batchBytes = 0;
    job.flushing = job.flushing.then(async () => {
      if (!batch.length || job.cancelled || job.failure) return;
      try {
        await this.run(async tx => {
          for (const [key, bytes] of batch) await tx.put('files', key, bytes);
          await tx.put('writes', job.token, {token: job.token, id: job.id, touched: this.now()});
        }, {write: true});
      } catch (error) { job.failure = error; }
    });
    return job.flushing.then(() => { if (job.failure) throw job.failure; });
  }

  async finishPackWrite(token) {
    const job = this.job(token);
    job.finishing = true;
    clearTimeout(job.timer);
    try {
      await this.flush(job);
      if (job.cancelled) throw fail('thisPackWriteIsNoLongerActive');
      if (!job.files.has('catalog.json')) throw fail('aPackNeedsACatalogue');
      const pack = {format: 1, ...job.pack, bytes: {...job.bytes}, counts: {...job.counts}, created: new Date(this.now()).toISOString()};
      await this.run(async tx => {
        const {order, packs} = await this.read(tx);
        const replaced = job.replaces && packs.has(job.replaces) ? job.replaces : null;
        if (!replaced && order.length >= this.limits.packs) throw fail('tooManyPacks', {count: this.limits.packs});
        // Checked again here: another tab may have added a pack since this write began.
        const used = order.reduce((sum, id) => id === replaced ? sum : sum + packs.get(id).bytes.total, 0);
        if (used + pack.bytes.total > this.limits.total) throw fail('gameArtIsLimitedTo', {size: mib(this.limits.total)});
        await tx.put('packs', job.id, pack);
        await tx.put('meta', 'index', {version: 1, order: replaced ? order.map(id => id === replaced ? job.id : id) : [job.id, ...order]});
        await tx.remove('writes', job.token);
        if (replaced) { await tx.remove('packs', replaced); await tx.removePrefix('files', `${replaced}/`); }
      }, {write: true});
      this.writes.delete(token);
      this.announce();
      return {id: job.id, ...pack};
    } catch (error) {
      this.writes.delete(token);
      await this.dropWrite(job.token, job.id).catch(() => {});
      throw error;
    }
  }

  async dropWrite(token, id) {
    await this.run(async tx => { await tx.removePrefix('files', `${id}/`); await tx.remove('writes', token); }, {write: true});
  }

  async cancelPackWrite(token) {
    const job = typeof token === 'string' ? this.writes.get(token) : null;
    if (!job || job.finishing) return {cancelled: false};
    job.cancelled = true;
    clearTimeout(job.timer);
    this.writes.delete(token);
    await job.flushing.catch(() => {});
    await this.dropWrite(job.token, job.id);
    return {cancelled: true};
  }

  setPackOrder(order) {
    return this.change(async (tx, {order: current}) => {
      if (!Array.isArray(order) || order.length !== current.length || new Set(order).size !== order.length || !order.every(id => current.includes(id)))
        throw fail('theOrderMustNameEveryPackOnce');
      return [...order];
    });
  }

  removePack(id) {
    return this.change(async (tx, {order}) => {
      if (typeof id !== 'string' || !order.includes(id)) throw fail('thisPackIsNotInTheStore');
      await tx.remove('packs', id);
      await tx.removePrefix('files', `${id}/`);
      return order.filter(other => other !== id);
    });
  }

  /** One change of the order in one transaction; answers the new status. */
  async change(work) {
    await this.init();
    const status = await this.run(async tx => {
      const state = await this.read(tx);
      const order = await work(tx, state);
      await tx.put('meta', 'index', {version: 1, order});
      return this.statusOf({order, packs: state.packs});
    }, {write: true});
    this.announce();
    return status;
  }

  async readGameArt(id, name) {
    await this.init();
    const entry = entryName(name);
    if (!entry) throw fail('notAGameArtName');
    const bytes = await this.run(async tx => {
      const {packs} = await this.read(tx);
      if (typeof id !== 'string' || !packs.has(id)) throw fail('thisPackIsNotInTheStore');
      return tx.get('files', fileKey(id, entry.file));
    });
    if (!(bytes instanceof ArrayBuffer)) throw fail(bytes === undefined ? 'thisEntryIsNotInThePack' : 'thisPackIsDamaged');
    if (entry.type === 'picture' && hex(await crypto.subtle.digest('SHA-256', bytes)) !== entry.hash) throw fail('thisPackIsDamaged');
    return bytes;
  }

  async dispose() {
    for (const token of [...this.writes.keys()]) await this.cancelPackWrite(token).catch(() => {});
    this.channel?.close();
  }
}
