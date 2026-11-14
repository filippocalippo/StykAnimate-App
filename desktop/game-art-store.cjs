'use strict';
const { messageError } = require('./localization.cjs');

const fs = require('node:fs/promises');
const path = require('node:path');
const { createHash, randomUUID, randomBytes } = require('node:crypto');
const { renameWithRetry } = require('./rename-retry.cjs');

// The game art a person connected (docs/GAME-ART.md, "Desktop"): unpacked pictures, shapes and a catalogue per pack,
// kept under user data and outside every project. The page's worker unpacks; this store only keeps what it is
// given, under fixed names, and never takes or gives a path.
//
//   index.json                     {version, order: [packId, ...]}: the packs in priority order, the first wins
//   packs/<id>/pack.json           kind, origin, label, version, the source's SHA-256, byte counts
//   packs/<id>/catalog.json        what the Library lists, read without opening a picture
//   packs/<id>/t/<sha256>.png      each picture, named by its own SHA-256
//   packs/<id>/geo/<shape>.json    each shape
//   staging/<token>/               a pack being written; renamed into packs/ only when complete
//   trash/                         a replaced or removed pack on its way out
const MiB = 1024 * 1024;
const LIMITS = Object.freeze({ total: 512 * MiB, pack: 200 * MiB, entries: 50000, picture: 4 * MiB, shape: 4 * MiB, catalog: 32 * MiB, packs: 32, writes: 2,
  batchEntries: 256, batchBytes: 16 * MiB });
const KINDS = new Set(['game', 'shapes', 'pack']);
const ORIGINS = new Set(['installed', 'download', 'file']);
const PACK_ID = /^[a-f0-9]{16}$/;
const SHA256 = /^[a-f0-9]{64}$/;
const PICTURE = /^t\/([a-f0-9]{64})\.png$/;
// A shape id is one lower-case file name: no separator, no leading dot, and no name Windows reserves.
const SHAPE = /^geo\/([a-z0-9_][a-z0-9_.-]{0,127})\.json$/;
const RESERVED = /^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)/;
const PNG = Buffer.from('89504e470d0a1a0a', 'hex');
const IDLE_MS = 10 * 60 * 1000;

const fail = (key, params = {}) => messageError(new Error(''), `desktop.gameArtStore.errors.${key}`, params);
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
const mib = bytes => Math.ceil(bytes / MiB);

/** What a name the page gives stands for: {type: 'catalog'|'picture'|'shape', file, hash?}, or null for anything else. */
function entryName(name) {
  if (typeof name !== 'string' || name.length > 160) return null;
  if (name === 'catalog.json') return { type: 'catalog', file: name };
  const picture = PICTURE.exec(name);
  if (picture) return { type: 'picture', file: name, hash: picture[1] };
  const shape = SHAPE.exec(name);
  if (shape && !RESERVED.test(shape[1]) && !shape[1].endsWith('.')) return { type: 'shape', file: name };
  return null;
}

function binary(value) {
  if (value instanceof ArrayBuffer) return Buffer.from(value);
  if (ArrayBuffer.isView(value) && !(value instanceof DataView)) return Buffer.from(value.buffer, value.byteOffset, value.byteLength);
  return null;
}

function text(value, max) {
  return typeof value === 'string' && value.trim() && value.length <= max && !/[\x00-\x1f\x7f]/.test(value) ? value.trim() : null;
}

/** The description of a new pack, validated: {kind, origin, label, version, sourceHash}. */
function description(options) {
  const kind = options?.kind, origin = options?.origin, label = text(options?.label, 120);
  const version = options?.version === undefined || options?.version === null ? null : text(options.version, 64);
  const sourceHash = options?.sourceHash;
  if (!KINDS.has(kind) || !ORIGINS.has(origin) || !label || (options?.version != null && !version) || typeof sourceHash !== 'string' || !SHA256.test(sourceHash))
    throw fail('invalidPackDescription');
  return { kind, origin, label, version, sourceHash };
}

async function writeAtomic(file, bytes) {
  const temporary = `${file}.${randomUUID()}.tmp`;
  const handle = await fs.open(temporary, 'wx');
  try { await handle.writeFile(bytes); await handle.sync(); }
  finally { await handle.close(); }
  try { await renameWithRetry(temporary, file); }
  catch (error) { await fs.unlink(temporary).catch(() => {}); throw error; }
}

/** Writes that run out of disk say so in words a person can act on. */
function diskError(error) {
  return error?.code === 'ENOSPC' ? fail('notEnoughDiskSpace') : error;
}

class GameArtStore {
  constructor(root, { limits = {}, idleMs = IDLE_MS } = {}) {
    this.root = path.resolve(root);
    this.limits = { ...LIMITS, ...limits };
    this.idleMs = idleMs;
    this.packs = new Map(); // id -> description from pack.json
    this.order = [];
    this.writes = new Map(); // token -> job
    this.chain = Promise.resolve();
    this.ready = null;
  }

  dir(...parts) { return path.join(this.root, ...parts); }

  /** One index change at a time: finishing, ordering and removing never interleave. */
  serial(operation) {
    const result = this.chain.then(operation);
    this.chain = result.catch(() => {});
    return result;
  }

  /** Opens the store: what a crash left in staging or trash goes, and a pack folder the index does not name is removed. */
  init() {
    this.ready ??= this.serial(async () => {
      for (const folder of ['packs', 'staging', 'trash']) await fs.mkdir(this.dir(folder), { recursive: true });
      for (const folder of ['staging', 'trash'])
        for (const name of await fs.readdir(this.dir(folder))) await fs.rm(this.dir(folder, name), { recursive: true, force: true });
      let order = [];
      try {
        const index = JSON.parse(await fs.readFile(this.dir('index.json'), 'utf8'));
        if (Array.isArray(index?.order)) order = index.order.filter(id => typeof id === 'string' && PACK_ID.test(id));
      } catch (error) { if (error.code !== 'ENOENT' && !(error instanceof SyntaxError)) throw error; }
      this.packs.clear();
      for (const id of new Set(order)) {
        try {
          const pack = JSON.parse(await fs.readFile(this.dir('packs', id, 'pack.json'), 'utf8'));
          if (pack?.format === 1 && KINDS.has(pack.kind) && Number.isSafeInteger(pack.bytes?.total)) this.packs.set(id, pack);
        } catch { /* A pack without a readable description is not listed, and is removed below. */ }
      }
      this.order = [...this.packs.keys()];
      for (const name of await fs.readdir(this.dir('packs')))
        if (!this.packs.has(name)) await fs.rm(this.dir('packs', name), { recursive: true, force: true });
      if (this.order.length !== order.length) await this.saveIndex(this.order);
      return this.status();
    });
    return this.ready;
  }

  async saveIndex(order) {
    await writeAtomic(this.dir('index.json'), Buffer.from(JSON.stringify({ version: 1, order })));
    this.order = order;
  }

  totalBytes(except = null) {
    let total = 0;
    for (const [id, pack] of this.packs) if (id !== except) total += pack.bytes.total;
    return total;
  }

  /** The packs in priority order with their descriptions, and the store's totals and limits. */
  status() {
    return {
      packs: this.order.map(id => ({ id, ...this.packs.get(id) })),
      bytes: this.totalBytes(),
      limits: { total: this.limits.total, pack: this.limits.pack },
    };
  }

  async gameArtStatus() { await this.init(); return this.status(); }

  /** Starts writing a pack into staging. A pack of the same kind and source replaces the existing one when it finishes. */
  async beginPackWrite(options) {
    await this.init();
    const pack = description(options);
    if (this.writes.size >= this.limits.writes) throw fail('anotherPackIsBeingWritten');
    const replaces = this.order.find(id => this.packs.get(id).kind === pack.kind && this.packs.get(id).sourceHash === pack.sourceHash) ?? null;
    if (!replaces && this.packs.size >= this.limits.packs) throw fail('tooManyPacks', { count: this.limits.packs });
    const token = randomUUID(), staging = this.dir('staging', token);
    await fs.mkdir(path.join(staging, 't'), { recursive: true });
    await fs.mkdir(path.join(staging, 'geo'));
    const job = { token, staging, pack, replaces, files: new Map(), bytes: { total: 0, pictures: 0, shapes: 0, catalog: 0 }, counts: { pictures: 0, shapes: 0 },
      inflight: new Set(), cancelled: false, finishing: false, timer: null };
    this.writes.set(token, job);
    this.touch(job);
    return { token, limits: { pack: this.limits.pack, available: Math.max(0, Math.min(this.limits.pack, this.limits.total - this.totalBytes(replaces))) } };
  }

  /** An abandoned write (the page went away mid-unpack) is cancelled after a while without a call. */
  touch(job) {
    clearTimeout(job.timer);
    job.timer = setTimeout(() => void this.cancelPackWrite(job.token).catch(() => {}), this.idleMs);
    job.timer.unref?.();
  }

  job(token) {
    const job = typeof token === 'string' ? this.writes.get(token) : null;
    if (!job || job.cancelled || job.finishing) throw fail('thisPackWriteIsNoLongerActive');
    this.touch(job);
    return job;
  }

  /** Adds one file to a pack being written: the catalogue, a picture named by its SHA-256, or a shape. */
  async writePackEntry(token, name, value) {
    const job = this.job(token), entry = entryName(name), bytes = binary(value);
    if (!entry) throw fail('notAGameArtName');
    if (!bytes || !bytes.length) throw fail('anEntryMustContainBytes');
    if (entry.type === 'picture') {
      if (bytes.length > this.limits.picture) throw fail('aPictureIsTooLarge', { size: mib(this.limits.picture) });
      if (!bytes.subarray(0, 8).equals(PNG)) throw fail('aPictureMustBeAPNG');
      if (sha256(bytes) !== entry.hash) throw fail('aPictureMustBeNamedByItsSHA256');
      // The same picture used by two entries is kept once.
      if (job.files.has(entry.file)) return { written: false, bytes: job.bytes.total };
    } else {
      const limit = entry.type === 'catalog' ? this.limits.catalog : this.limits.shape;
      if (bytes.length > limit) throw fail(entry.type === 'catalog' ? 'theCatalogueIsTooLarge' : 'aShapeIsTooLarge', { size: mib(limit) });
      try { const parsed = JSON.parse(bytes.toString('utf8')); if (!parsed || typeof parsed !== 'object') throw new SyntaxError(); }
      catch { throw fail(entry.type === 'catalog' ? 'theCatalogueIsNotValidJSON' : 'aShapeIsNotValidJSON'); }
    }
    const previous = job.files.get(entry.file) ?? 0, added = bytes.length - previous;
    if (!previous && job.files.size >= this.limits.entries) throw fail('thePackHasTooManyEntries', { count: this.limits.entries });
    // The limits are checked and the bytes reserved before the write, so writes in flight cannot pass them together.
    if (job.bytes.total + added > this.limits.pack) throw fail('thePackIsLargerThanTheLimit', { size: mib(this.limits.pack) });
    let writing = 0;
    for (const other of this.writes.values()) writing += other.bytes.total;
    if (this.totalBytes(job.replaces) + writing + added > this.limits.total) throw fail('gameArtIsLimitedTo', { size: mib(this.limits.total) });
    const group = { catalog: 'catalog', picture: 'pictures', shape: 'shapes' }[entry.type];
    job.files.set(entry.file, bytes.length);
    job.bytes.total += added; job.bytes[group] += added;
    if (!previous && entry.type !== 'catalog') job.counts[group] += 1;
    const write = fs.writeFile(path.join(job.staging, ...entry.file.split('/')), bytes);
    job.inflight.add(write);
    try { await write; }
    catch (error) {
      if (!previous) { job.files.delete(entry.file); if (entry.type !== 'catalog') job.counts[group] -= 1; }
      else job.files.set(entry.file, previous);
      job.bytes.total -= added; job.bytes[group] -= added;
      throw diskError(error);
    } finally { job.inflight.delete(write); }
    return { written: true, bytes: job.bytes.total };
  }

  /** Adds several files in one call, each checked exactly as `writePackEntry` checks one: `entries` is
   * `[{name, bytes}]`, at most 256 files and 16 MiB a call. The first refusal is the call's answer; files of the
   * batch written before it stay in the write, which the page then cancels as a whole. */
  async writePackEntries(token, entries) {
    this.job(token);
    if (!Array.isArray(entries) || !entries.length || entries.length > this.limits.batchEntries) throw fail('aBatchOfEntriesIsNotValid', { count: this.limits.batchEntries });
    let total = 0;
    for (const entry of entries) {
      const bytes = binary(entry?.bytes);
      if (!entry || typeof entry !== 'object' || !bytes) throw fail('aBatchOfEntriesIsNotValid', { count: this.limits.batchEntries });
      total += bytes.length;
    }
    if (total > this.limits.batchBytes) throw fail('aBatchOfEntriesIsTooLarge', { size: mib(this.limits.batchBytes) });
    const results = await Promise.allSettled(entries.map(entry => this.writePackEntry(token, entry.name, entry.bytes)));
    const refused = results.find(result => result.status === 'rejected');
    if (refused) throw refused.reason;
    return { written: results.filter(result => result.value.written).length, bytes: this.writes.get(token)?.bytes.total ?? 0 };
  }

  async settle(job) { while (job.inflight.size) await Promise.allSettled([...job.inflight]); }

  /** Completes a pack: its description is written and the folder is renamed into place, then the index names it. */
  async finishPackWrite(token) {
    const job = this.job(token);
    job.finishing = true;
    clearTimeout(job.timer);
    try {
      await this.settle(job);
      if (job.cancelled) throw fail('thisPackWriteIsNoLongerActive');
      if (!job.files.has('catalog.json')) throw fail('aPackNeedsACatalogue');
      return await this.serial(async () => {
        const id = randomBytes(8).toString('hex');
        const pack = { format: 1, ...job.pack, bytes: { ...job.bytes }, counts: { ...job.counts }, created: new Date().toISOString() };
        try { await writeAtomic(path.join(job.staging, 'pack.json'), Buffer.from(JSON.stringify(pack))); }
        catch (error) { throw diskError(error); }
        await renameWithRetry(job.staging, this.dir('packs', id));
        const replaced = job.replaces && this.packs.has(job.replaces) ? job.replaces : null;
        const order = replaced ? this.order.map(other => other === replaced ? id : other) : [id, ...this.order];
        try { await this.saveIndex(order); }
        catch (error) { await fs.rm(this.dir('packs', id), { recursive: true, force: true }).catch(() => {}); throw diskError(error); }
        this.packs.set(id, pack);
        if (replaced) { this.packs.delete(replaced); await this.discard(replaced); }
        return { id, ...pack };
      });
    } finally {
      this.writes.delete(token);
      await fs.rm(job.staging, { recursive: true, force: true }).catch(() => {});
    }
  }

  /** Stops a pack being written; what it wrote is deleted and the store is as it was. */
  async cancelPackWrite(token) {
    const job = typeof token === 'string' ? this.writes.get(token) : null;
    if (!job || job.finishing) return { cancelled: false };
    job.cancelled = true;
    clearTimeout(job.timer);
    this.writes.delete(token);
    await this.settle(job);
    await fs.rm(job.staging, { recursive: true, force: true });
    return { cancelled: true };
  }

  /** A pack folder leaves through the trash, so a failure halfway never leaves a pack the index still names. */
  async discard(id) {
    const trash = this.dir('trash', `${id}-${randomUUID()}`);
    try { await renameWithRetry(this.dir('packs', id), trash); }
    catch (error) { if (error.code === 'ENOENT') return; throw error; }
    await fs.rm(trash, { recursive: true, force: true }).catch(() => {});
  }

  /** The packs in a new priority order: the same ids, each once. */
  setPackOrder(order) {
    return this.serial(async () => {
      if (!Array.isArray(order) || order.length !== this.order.length || new Set(order).size !== order.length || !order.every(id => this.packs.has(id)))
        throw fail('theOrderMustNameEveryPackOnce');
      await this.saveIndex([...order]);
      return this.status();
    });
  }

  removePack(id) {
    return this.serial(async () => {
      if (typeof id !== 'string' || !this.packs.has(id)) throw fail('thisPackIsNotInTheStore');
      await this.saveIndex(this.order.filter(other => other !== id));
      this.packs.delete(id);
      await this.discard(id);
      return this.status();
    });
  }

  /** One file of a pack: its catalogue, a picture (checked against its name) or a shape. */
  async readGameArt(id, name) {
    await this.init();
    const entry = entryName(name);
    if (typeof id !== 'string' || !PACK_ID.test(id) || !this.packs.has(id)) throw fail('thisPackIsNotInTheStore');
    if (!entry) throw fail('notAGameArtName');
    const limit = { catalog: this.limits.catalog, picture: this.limits.picture, shape: this.limits.shape }[entry.type];
    const file = this.dir('packs', id, ...entry.file.split('/'));
    let bytes;
    try {
      const stat = await fs.lstat(file);
      if (!stat.isFile() || stat.size > limit) throw fail('thisPackIsDamaged');
      bytes = await fs.readFile(file);
    } catch (error) {
      if (error.code === 'ENOENT') throw fail('thisEntryIsNotInThePack');
      throw error;
    }
    if (entry.type === 'picture' && sha256(bytes) !== entry.hash) throw fail('thisPackIsDamaged');
    return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
  }

  async dispose() {
    for (const token of [...this.writes.keys()]) await this.cancelPackWrite(token).catch(() => {});
  }
}

module.exports = { GameArtStore, entryName, LIMITS };
