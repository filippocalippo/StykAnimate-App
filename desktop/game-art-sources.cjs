'use strict';
const { messageError } = require('./localization.cjs');

const fs = require('node:fs/promises');
const path = require('node:path');
const { createHash, randomUUID } = require('node:crypto');
const { pathToFileURL } = require('node:url');

// Where the game art comes from (docs/GAME-ART.md, "Desktop"): the game a person installed, a download from the game's
// own servers, a resource pack they choose, and a player's skin by name. Everything here runs in the main process;
// the page receives version ids, display names and bytes, never a path, and reads a source in acknowledged chunks
// through a token, as native files are streamed (file-streams.cjs).
//
// Only these hosts are contacted, over HTTPS, with every redirect refused except GitHub's release download, which
// the service answers with one redirect to its fixed asset host. Every answer is size-bounded, a download that
// stops receiving data is stopped, and a file reaches the page only after its size and hash match what the
// service states (for the mob shapes, every file of the release's tree its git hash).
const HOSTS = Object.freeze({
  meta: 'piston-meta.mojang.com',
  data: 'piston-data.mojang.com',
  githubApi: 'api.github.com',
  raw: 'raw.githubusercontent.com',
  github: 'github.com',
  assets: ['release-assets.githubusercontent.com', 'objects.githubusercontent.com'],
  profiles: 'api.minecraftservices.com',
  oldProfiles: 'api.mojang.com',
  sessions: 'sessionserver.mojang.com',
  textures: 'textures.minecraft.net',
});
const KiB = 1024, MiB = 1024 * KiB;
const LIMITS = Object.freeze({ manifest: 4 * MiB, version: 2 * MiB, client: 128 * MiB, release: 512 * KiB, shapes: 192 * MiB, file: 256 * MiB,
  profile: 16 * KiB, session: 64 * KiB, skin: 256 * KiB, versionFolders: 500 });
const CHUNK_BYTES = 4 * MiB;
const MAX_READS = 4;
// The mob shapes come from Mojang's bedrock-samples, the files of its latest release's tree that the mobs need (about
// 4 MB in some 1,400 files, each checked against its git hash), read by the same code the browser runs
// (src/game-art/web-shapes.mjs) and packed into one archive here. GitHub's API, which lists the tree, allows 60
// requests an hour without signing in and the tree takes about ten; when it asks to wait, the release's full archive
// (170 MB, one verified request that continues where it broke off) is read instead, which needs none: the small one
// (14.6 MB) holds no mob pictures. When the API cannot say which release is latest, this release, measured on
// 2026-11-14, is read.
const SHAPES_REPOSITORY = 'Mojang/bedrock-samples';
const PINNED_SHAPES = Object.freeze({ tag: 'v1.26.60.5', size: 169569258, sha256: 'd93dea9aa1fb241a3184cc9f9a074a2ff34bd1b3c00d859b09c24b4b9e4e9adf' });
const shapesAsset = tag => `bedrock-samples-${tag}-full.zip`;
const VANILLA_MAIN = 'net.minecraft.client.main.Main';
const PLAYER_NAME = /^[A-Za-z0-9_]{1,16}$/;
const SHA1 = /^[a-f0-9]{40}$/;
const SHA256 = /^[a-f0-9]{64}$/;
const PNG = Buffer.from('89504e470d0a1a0a', 'hex');

const fail = (key, params = {}) => messageError(new Error(''), `desktop.gameArtSources.errors.${key}`, params);
const hash = (algorithm, bytes) => createHash(algorithm).update(bytes).digest('hex');
const arrayBuffer = bytes => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);

/** Tests and the smoke script may serve every host from one loopback server (`<origin>/<host>/<path>`); nothing else. */
function servicesFrom(value) {
  if (!value) return null;
  const url = new URL(value);
  if (url.protocol !== 'http:' || !['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) || url.username || url.password)
    throw fail('theGameServicesCanOnlyBeReplacedByALoopbackServer');
  return url.origin;
}

/** Where the standard launcher keeps the game on this system: `%APPDATA%\.minecraft`, `~/.minecraft` and its Flatpak. */
function defaultGameDirs({ platform = process.platform, appData, home, override } = {}) {
  if (override) return [path.resolve(override)];
  if (platform === 'win32') return appData ? [path.join(appData, '.minecraft')] : [];
  if (platform === 'darwin') return home ? [path.join(home, 'Library', 'Application Support', 'minecraft')] : [];
  return home ? [path.join(home, '.minecraft'), path.join(home, '.var', 'app', 'com.mojang.Minecraft', '.minecraft')] : [];
}

/** A URL a service named, accepted only on one of `hosts` over HTTPS with no credentials or port. */
function serviceUrl(value, hosts, base) {
  let url;
  try { url = new URL(value, base); } catch { return null; }
  return url.protocol === 'https:' && !url.username && !url.password && !url.port && hosts.includes(url.hostname) ? url : null;
}

/** A timer that aborts a request when the service is silent for `ms`; `touch()` after each piece of data. */
function silence(controller, ms) {
  let timer = null;
  const touch = () => { clearTimeout(timer); timer = setTimeout(() => controller.abort(new Error('stalled')), ms); timer.unref?.(); };
  touch();
  return { touch, stop: () => clearTimeout(timer) };
}

function versionType(description) {
  const vanilla = description.mainClass === VANILLA_MAIN && !description.inheritsFrom;
  if (!vanilla) return 'modded';
  if (description.type === 'release') return 'release';
  if (description.type === 'snapshot') return 'snapshot';
  return ['old_beta', 'old_alpha'].includes(description.type) ? 'old' : 'modded';
}
const TYPE_RANK = { release: 0, snapshot: 1, old: 2, modded: 3 };
const isoDate = value => typeof value === 'string' && !Number.isNaN(Date.parse(value)) ? new Date(value).toISOString() : null;

class GameArtSources {
  /**
   * `downloads` is a folder for downloads in progress (one partial file per kind, kept for resuming); `gameDirs` are
   * the launcher folders to look in; `services` an optional loopback server standing in for every host; `webRoot` the
   * folder holding the page's `src/`, whose shapes reader the main process runs too.
   */
  constructor({ downloads, gameDirs = [], services, fetcher = globalThis.fetch, now = Date.now, timeouts = {}, limits = {}, chunkBytes = CHUNK_BYTES, ttlMs = 5 * 60 * 1000, lookupGapMs = 1000,
    webRoot = path.join(__dirname, '..'), progressMs = 100, pinnedShapes = PINNED_SHAPES } = {}) {
    if (typeof downloads !== 'string' || !path.isAbsolute(downloads)) throw new TypeError('A downloads folder is required.');
    this.downloads = downloads;
    this.gameDirs = gameDirs.map(dir => path.resolve(dir));
    this.services = servicesFrom(services);
    this.fetcher = fetcher;
    this.now = now;
    this.timeouts = { answer: 20000, silence: 30000, ...timeouts };
    this.limits = { ...LIMITS, ...limits };
    this.chunkBytes = chunkBytes;
    this.ttlMs = ttlMs;
    this.lookupGapMs = lookupGapMs;
    this.progressMs = progressMs;
    this.pinnedShapes = pinnedShapes;
    this.reads = new Map();
    this.webRoot = webRoot;
    this.shapesCode = null;
    this.skins = new Map();
    this.lookups = Promise.resolve();
    this.lastLookup = 0;
    this.coolUntil = 0;
  }

  /** The address a request really goes to: the host itself, or its path on the loopback stand-in. */
  address(url) { return this.services ? `${this.services}/${url.hostname}${url.pathname}${url.search}` : url.href; }

  /**
   * One GET with redirects refused, except one to `redirectHosts` when given. Resolves to the response once its
   * headers arrived (`final` is the URL that answered), with a silence timer the body reader keeps touching.
   */
  async open(url, { headers = {}, redirectHosts = null, controller = new AbortController() } = {}) {
    const timer = silence(controller, this.timeouts.answer);
    try {
      let target = url, response;
      for (let hop = 0; ; hop++) {
        try { response = await this.fetcher(this.address(target), { redirect: 'manual', headers: { 'user-agent': 'StykAnimate', ...headers }, signal: controller.signal }); }
        catch { throw fail('couldNotReach', { host: target.hostname }); }
        if (response.status < 300 || response.status >= 400) break;
        await response.body?.cancel().catch(() => {});
        const next = hop === 0 && redirectHosts ? serviceUrl(response.headers.get('location') ?? '', redirectHosts, target) : null;
        if (!next) throw fail('aRedirectWasRefused', { host: target.hostname });
        target = next;
      }
      timer.stop();
      return { response, final: target, controller };
    } catch (error) { timer.stop(); throw error; }
  }

  /** A whole answer in memory, at most `limit` bytes. */
  async fetchBytes(url, limit, options = {}) {
    const { response, final, controller } = await this.open(url, options);
    if (options.status ? !options.status.includes(response.status) : response.status !== 200) {
      await response.body?.cancel().catch(() => {});
      throw Object.assign(fail('theServiceDidNotAnswerAsExpected', { host: final.hostname }), { status: response.status, retryAfter: response.headers.get('retry-after') });
    }
    if (Number(response.headers.get('content-length')) > limit) { await response.body?.cancel().catch(() => {}); throw fail('theServiceSentMoreThanExpected', { host: final.hostname }); }
    // A "no content" answer has no body at all.
    if (!response.body) return { status: response.status, bytes: Buffer.alloc(0), final };
    const reader = response.body.getReader(), parts = [], timer = silence(controller, this.timeouts.silence);
    let size = 0;
    try {
      for (;;) {
        let part;
        try { part = await reader.read(); } catch { throw fail(controller.signal.aborted ? 'theDownloadStoppedReceivingData' : 'couldNotReach', { host: final.hostname }); }
        if (part.done) break;
        timer.touch();
        size += part.value.byteLength;
        if (size > limit) throw fail('theServiceSentMoreThanExpected', { host: final.hostname });
        parts.push(Buffer.from(part.value.buffer, part.value.byteOffset, part.value.byteLength));
      }
    } finally { timer.stop(); await reader.cancel().catch(() => {}); }
    return { status: response.status, bytes: Buffer.concat(parts, size), final };
  }

  async fetchJSON(url, limit, options) {
    const answer = await this.fetchBytes(url, limit, options);
    try { return { ...answer, value: answer.bytes.length ? JSON.parse(answer.bytes.toString('utf8')) : null }; }
    catch { throw fail('theAnswerCouldNotBeRead', { host: answer.final.hostname }); }
  }

  // ---- The installed game ----

  /** The versions the launcher installed whose archive is the game's own client, newest release first. No paths. */
  async findInstalledGame() {
    const found = [], seen = new Set();
    for (const entry of await this.installed()) {
      if (seen.has(entry.sha1)) continue;
      seen.add(entry.sha1);
      found.push({ id: entry.id, type: entry.type, size: entry.size, released: entry.released, modified: entry.modified, sha1: entry.sha1 });
    }
    return found;
  }

  async installed() {
    const entries = [];
    for (const root of this.gameDirs) {
      let folders;
      try { folders = (await fs.readdir(path.join(root, 'versions'), { withFileTypes: true })).filter(item => item.isDirectory()).slice(0, this.limits.versionFolders); }
      catch { continue; }
      for (const folder of folders) {
        const id = folder.name, base = path.join(root, 'versions', id);
        try {
          const descriptionFile = path.join(base, `${id}.json`), jar = path.join(base, `${id}.jar`);
          const [info, stat] = await Promise.all([fs.stat(descriptionFile), fs.stat(jar)]);
          if (!info.isFile() || info.size > this.limits.version || !stat.isFile() || stat.size > this.limits.file) continue;
          const description = JSON.parse(await fs.readFile(descriptionFile, 'utf8'));
          const client = description?.downloads?.client;
          // Only an archive of exactly the size the game's description states is taken for the game's own client.
          if (!SHA1.test(client?.sha1 ?? '') || client.size !== stat.size || entries.some(other => other.id === id)) continue;
          entries.push({ id, type: versionType(description), size: stat.size, released: isoDate(description.releaseTime), modified: stat.mtime.toISOString(), sha1: client.sha1, file: jar });
        } catch { /* A folder without a readable description and archive is not a version. */ }
      }
    }
    entries.sort((a, b) => TYPE_RANK[a.type] - TYPE_RANK[b.type] || (b.released ?? '').localeCompare(a.released ?? '') || a.id.localeCompare(b.id));
    return entries;
  }

  /** Starts reading an installed version's archive; the last chunk is checked against the description's SHA-1. */
  async beginGameRead(versionId) {
    if (typeof versionId !== 'string' || !versionId || versionId.length > 255) throw fail('thisVersionIsNotInstalled');
    const entry = (await this.installed()).find(item => item.id === versionId);
    if (!entry) throw fail('thisVersionIsNotInstalled');
    const read = await this.beginFileRead(entry.file, { sha1: entry.sha1, limit: this.limits.client, missing: 'thisVersionIsNotInstalled' });
    return { ...read, version: entry.id, type: entry.type, sha1: entry.sha1 };
  }

  /** Starts reading a resource pack the person chose in the native dialog: {token, size, name}. */
  async beginPackRead(file) {
    if (typeof file !== 'string' || !path.isAbsolute(file)) throw fail('notAFile');
    const read = await this.beginFileRead(file, { limit: this.limits.file });
    const name = path.basename(file).replace(/\.(zip|mcpack)$/i, '').replace(/[\x00-\x1f\x7f]/g, '').slice(0, 120).trim() || 'Resource pack';
    return { ...read, name };
  }

  async beginFileRead(file, { sha1 = null, limit, missing = 'notAFile' }) {
    if (this.reads.size >= MAX_READS) throw fail('tooManyReadsAreActive');
    let handle;
    try { handle = await fs.open(file, 'r'); }
    catch (error) { throw error.code === 'ENOENT' ? fail(missing) : error; }
    try {
      const stat = await handle.stat();
      if (!stat.isFile()) throw fail('notAFile');
      if (stat.size > limit || stat.size === 0) throw fail('theFileIsTooLarge', { size: Math.round(limit / MiB) });
      return this.register({ mode: 'file', handle, size: stat.size, received: stat.size, complete: true, expected: sha1 ? { sha1 } : {}, hashers: this.hashers(sha1 ? ['sha1', 'sha256'] : ['sha256']) });
    } catch (error) { await handle.close(); throw error; }
  }

  hashers(algorithms) { return Object.fromEntries(algorithms.map(name => [name, createHash(name)])); }

  register(job) {
    const token = randomUUID();
    Object.assign(job, { token, position: 0, busy: false, failure: null, waiters: [] });
    this.reads.set(token, job);
    this.touch(job);
    return { token, size: job.size, maxChunkBytes: this.chunkBytes };
  }

  /** A read left without a request for a while (the page went away) is closed; the timer waits while a chunk is read. */
  touch(job) {
    clearTimeout(job.timer);
    job.timer = setTimeout(() => void this.cancelSourceRead(job.token).catch(() => {}), this.ttlMs);
    job.timer.unref?.();
  }

  // ---- Downloads ----

  /** Starts a download: `{kind: 'client', version?}` (the latest release when no version is named) or `{kind: 'shapes',
   * have?}` (`have`: the release the store already has, which is not read again). */
  async beginDownload(options) {
    if (options?.kind === 'client') return this.beginClientDownload(options.version);
    if (options?.kind === 'shapes') {
      const have = options.have ?? null;
      if (have !== null && (typeof have !== 'string' || !/^v\d{1,4}(\.\d{1,6}){1,4}$/.test(have))) throw fail('unknownDownload');
      return this.beginShapesDownload(have);
    }
    throw fail('unknownDownload');
  }

  async beginClientDownload(version) {
    if (version !== undefined && version !== null && (typeof version !== 'string' || !/^[\w.+ -]{1,64}$/.test(version))) throw fail('thisGameVersionIsNotAvailable');
    const manifestUrl = new URL(`https://${HOSTS.meta}/mc/game/version_manifest_v2.json`);
    const { value: manifest } = await this.fetchJSON(manifestUrl, this.limits.manifest);
    const wanted = version ?? manifest?.latest?.release;
    const entry = Array.isArray(manifest?.versions) ? manifest.versions.find(item => item?.id === wanted) : null;
    const descriptionUrl = entry && serviceUrl(entry.url, [HOSTS.meta]);
    if (!entry || !descriptionUrl || !SHA1.test(entry.sha1 ?? '')) throw fail('thisGameVersionIsNotAvailable');
    const { bytes } = await this.fetchBytes(descriptionUrl, this.limits.version);
    // The manifest states each description's SHA-1, and the description states the client's.
    if (hash('sha1', bytes) !== entry.sha1) throw fail('theDownloadDidNotMatch');
    let description;
    try { description = JSON.parse(bytes.toString('utf8')); } catch { throw fail('theAnswerCouldNotBeRead', { host: HOSTS.meta }); }
    const client = description?.downloads?.client, clientUrl = client && serviceUrl(client.url, [HOSTS.data]);
    if (!clientUrl || !SHA1.test(client.sha1 ?? '') || !Number.isSafeInteger(client.size) || client.size <= 0 || client.size > this.limits.client) throw fail('thisGameVersionIsNotAvailable');
    const read = await this.beginFetch({ slot: 'client', url: clientUrl, size: client.size, expected: { sha1: client.sha1 } });
    return { ...read, version: typeof description.id === 'string' ? description.id.slice(0, 64) : wanted, type: versionType(description), sha1: client.sha1 };
  }

  /** The latest release of the shapes, as GitHub's API names it, or the pinned one when the API cannot answer. */
  async latestShapes() {
    try {
      const { value } = await this.fetchJSON(new URL(`https://${HOSTS.githubApi}/repos/${SHAPES_REPOSITORY}/releases/latest`), this.limits.release,
        { headers: { accept: 'application/vnd.github+json', 'x-github-api-version': '2022-11-28' } });
      const tag = value?.tag_name;
      if (typeof tag !== 'string' || !/^v\d{1,4}(\.\d{1,6}){1,4}$/.test(tag)) return this.pinnedShapes;
      const asset = Array.isArray(value.assets) ? value.assets.find(item => item?.name === shapesAsset(tag)) : null;
      const digest = /^sha256:([a-f0-9]{64})$/.exec(asset?.digest ?? '')?.[1];
      if (!digest || !Number.isSafeInteger(asset.size) || asset.size <= 0 || asset.size > this.limits.shapes) return this.pinnedShapes;
      return { tag, size: asset.size, sha256: digest };
    } catch { return this.pinnedShapes; }
  }

  /** The release's full archive: one verified download, continued where it broke off (the fallback, above). */
  shapesArchive(release) {
    const url = new URL(`https://${HOSTS.github}/${SHAPES_REPOSITORY}/releases/download/${release.tag}/${shapesAsset(release.tag)}`);
    return { slot: 'shapes', url, size: release.size, expected: { sha256: release.sha256 }, redirectHosts: HOSTS.assets };
  }

  /** The page's own shapes reader (src/game-art/web-shapes.mjs) and its downloader, loaded once. */
  shapesReader() {
    this.shapesCode ??= Promise.all(['web-shapes.mjs', 'web-download.mjs'].map(name => import(pathToFileURL(path.join(this.webRoot, 'src', 'game-art', name)).href)))
      .then(([shapes, download]) => ({ ...shapes, Downloader: download.Downloader }));
    return this.shapesCode;
  }

  /**
   * Starts reading the mob shapes: the latest release's tag first (one request), then, unless it is `have`, the files
   * the mobs need, read in the background and packed into one archive in memory, which the page then reads in chunks.
   * Until it is whole, `readSourceChunk` answers with the progress alone (files read of files known), so the page
   * reads the source as it reads any other. Answers `{skipped: true, version}` for `have`.
   */
  async beginShapesDownload(have = null) {
    for (const job of [...this.reads.values()]) if (job.slot === 'shapes') await this.cancelSourceRead(job.token);
    if (this.reads.size >= MAX_READS) throw fail('tooManyReadsAreActive');
    const { Downloader, latestShapesTag, assembleShapes } = await this.shapesReader();
    const job = { mode: 'assembling', slot: 'shapes', size: 0, total: 0, received: 0, complete: false, expected: {}, controller: new AbortController() };
    const download = new Downloader({ fetcher: this.fetcher, services: this.services, signal: job.controller.signal, timeouts: this.timeouts, headers: { 'user-agent': 'StykAnimate' },
      onProgress: ({ done, total }) => { if (job.mode === 'assembling') { job.received = done; job.total = total; this.wake(job); } } });
    let tag;
    try { tag = await latestShapesTag(download, { signal: job.controller.signal }); }
    catch (error) {
      if (!asksToWait(error)) throw error;
      // GitHub's API asks to wait: the pinned release's archive needs none of it.
      const pinned = this.pinnedShapes, read = await this.beginFetch(this.shapesArchive(pinned));
      return { ...read, version: pinned.tag, sha256: pinned.sha256 };
    }
    if (have && have === tag) return { token: null, skipped: true, version: tag };
    const read = this.register(job);
    void this.assemble(job, download, tag, assembleShapes);
    return { ...read, resumedFrom: 0, version: tag, sha256: null };
  }

  /** Packs the release's files into one archive for the page, or, when GitHub's API asks to wait partway, continues
   * the same read with the pinned release's full archive (a newer release's archive has no hash the app knows). */
  async assemble(job, download, tag, assembleShapes) {
    const pinned = this.pinnedShapes;
    try {
      const result = await assembleShapes(download, tag);
      if (job.cancelled) return;
      job.data = Buffer.from(result.bytes);
      Object.assign(job, { mode: 'memory', size: job.data.length, total: job.data.length, received: job.data.length, sha256: hash('sha256', job.data), complete: true });
    } catch (error) {
      if (job.cancelled) return;
      if (asksToWait(error) && tag === pinned.tag) {
        try {
          Object.assign(job, { mode: 'download', size: pinned.size, total: pinned.size, received: 0 });
          await this.fetchInto(job, this.shapesArchive(pinned));
          return;
        } catch (fallback) { job.failure = fallback; }
      } else job.failure = error;
    } finally { this.wake(job); }
  }

  /**
   * Starts a verified download into `<downloads>/<slot>.part` and returns its read token at once; the page's reads
   * wait for the bytes. A partial file left by an earlier attempt at the same file is continued from where it
   * stopped when the server allows it.
   */
  async beginFetch(request) {
    for (const job of [...this.reads.values()]) if (job.slot === request.slot) await this.cancelSourceRead(job.token);
    if (this.reads.size >= MAX_READS) throw fail('tooManyReadsAreActive');
    const job = { mode: 'download', slot: request.slot, size: request.size, received: 0, complete: false, controller: new AbortController() };
    try { await this.fetchInto(job, request); }
    catch (error) {
      this.reads.delete(job.token);
      job.controller.abort();
      await job.handle?.close().catch(() => {});
      throw error;
    }
    return { token: job.token, size: request.size, maxChunkBytes: this.chunkBytes, resumedFrom: job.resumedFrom };
  }

  /** Downloads into `job` (registered now if it is not yet), continuing a partial file of the same download. */
  async fetchInto(job, { slot, url, size, expected, redirectHosts = null }) {
    await fs.mkdir(this.downloads, { recursive: true });
    const part = path.join(this.downloads, `${slot}.part`), metaFile = path.join(this.downloads, `${slot}.json`);
    const identity = JSON.stringify({ size, expected });
    const algorithms = Object.keys(expected).includes('sha256') ? ['sha256'] : ['sha1', 'sha256'];
    const hashers = this.hashers(algorithms);
    let have = 0;
    try {
      if (await fs.readFile(metaFile, 'utf8') === identity) {
        const stat = await fs.stat(part);
        // A refused request can leave an empty .part. There is nothing to rehash; opening a stream
        // with end: -1 throws during setup and can strand the file descriptor until garbage collection.
        if (stat.isFile() && stat.size > 0 && stat.size <= size) {
          have = stat.size;
          const handle = await fs.open(part, 'r');
          try { for await (const piece of handle.createReadStream({ end: have - 1, autoClose: false })) for (const hasher of Object.values(hashers)) hasher.update(piece); }
          finally { await handle.close(); }
        }
      }
    } catch { have = 0; }
    if (!have) {
      for (const hasher of Object.keys(hashers)) hashers[hasher] = createHash(hasher);
      await fs.writeFile(metaFile, identity);
    }
    // A fallback archive can be cancelled while the stream is being prepared. Do not leave
    // a late descriptor on an already removed read, or start a request for it.
    if (job.cancelled) throw fail('theDownloadWasCancelled');
    const handle = await fs.open(part, have ? 'r+' : 'w+');
    if (job.cancelled) { await handle.close(); throw fail('theDownloadWasCancelled'); }
    Object.assign(job, { mode: 'download', slot, part, metaFile, handle, size, received: have, complete: false, expected, hashers, resumedFrom: have });
    const enlist = () => { if (!job.token) this.register(job); };
    if (have < size) {
      const { response, final } = await this.open(url, { redirectHosts, controller: job.controller, headers: have ? { range: `bytes=${have}-` } : {} });
      const range = /^bytes (\d+)-(\d+)\/(\d+)$/.exec(response.headers.get('content-range') ?? '');
      if (have && response.status === 206 && range && Number(range[1]) === have && Number(range[3]) === size) { /* continued */ }
      else if (response.status === 200) {
        if (have) { have = 0; job.received = 0; await handle.truncate(0); for (const name of Object.keys(hashers)) hashers[name] = createHash(name); }
      } else {
        await response.body?.cancel().catch(() => {});
        throw fail('theServiceDidNotAnswerAsExpected', { host: final.hostname });
      }
      if (Number(response.headers.get('content-length')) > size - have) { await response.body?.cancel().catch(() => {}); throw fail('theServiceSentMoreThanExpected', { host: final.hostname }); }
      job.host = final.hostname;
      enlist();
      job.resumedFrom = have;
      void this.pump(job, response);
    } else {
      enlist();
      await this.verify(job);
    }
  }

  /** Writes the answer into the partial file as it arrives, then checks its size and hash. */
  async pump(job, response) {
    const reader = response.body.getReader(), timer = silence(job.controller, this.timeouts.silence);
    try {
      for (;;) {
        let part;
        try { part = await reader.read(); }
        catch { throw job.cancelled ? fail('theDownloadWasCancelled') : fail(job.controller.signal.aborted ? 'theDownloadStoppedReceivingData' : 'couldNotReach', { host: job.host }); }
        if (part.done) break;
        timer.touch();
        const bytes = Buffer.from(part.value.buffer, part.value.byteOffset, part.value.byteLength);
        if (job.received + bytes.length > job.size) throw fail('theServiceSentMoreThanExpected', { host: job.host });
        let offset = 0;
        while (offset < bytes.length) offset += (await job.handle.write(bytes, offset, bytes.length - offset, job.received + offset)).bytesWritten;
        for (const hasher of Object.values(job.hashers)) hasher.update(bytes);
        job.received += bytes.length;
        this.wake(job);
      }
      if (job.received !== job.size) throw fail('theDownloadStoppedReceivingData');
      await this.verify(job);
    } catch (error) {
      job.failure ??= error?.code === 'ENOSPC' ? fail('notEnoughDiskSpace') : error;
      this.wake(job);
    } finally { timer.stop(); await reader.cancel().catch(() => {}); }
  }

  async verify(job) {
    const digests = Object.fromEntries(Object.entries(job.hashers).map(([name, hasher]) => [name, hasher.digest('hex')]));
    if (Object.entries(job.expected).some(([name, value]) => digests[name] !== value)) {
      // A file that does not match is not kept for a later attempt.
      await fs.rm(job.part, { force: true }).catch(() => {});
      await fs.rm(job.metaFile, { force: true }).catch(() => {});
      throw fail('theDownloadDidNotMatch');
    }
    job.sha256 = digests.sha256;
    job.complete = true;
    this.wake(job);
  }

  wake(job) { for (const resolve of job.waiters.splice(0)) resolve(); }

  // ---- Reading a source ----

  /**
   * The next chunk of a source: {bytes, done, read, total, received}. `received` says how much of a download has
   * arrived (the progress to show); the last chunk also carries the source's SHA-256 and is only given once the
   * whole file matched its expected hash.
   */
  async readSourceChunk(token) {
    const job = typeof token === 'string' ? this.reads.get(token) : null;
    if (!job || job.cancelled) throw fail('thisReadIsNoLongerActive');
    if (job.busy) throw fail('waitForThePreviousChunk');
    job.busy = true;
    clearTimeout(job.timer);
    job.idle = new Promise(resolve => { job.resolveIdle = resolve; });
    try {
      // A source still being assembled answers with how far it is, at most every `progressMs`.
      if (job.mode === 'assembling') {
        const seen = job.received;
        while (!job.failure && !job.cancelled && job.mode === 'assembling' && job.received === seen) await new Promise(resolve => job.waiters.push(resolve));
        if (job.cancelled) throw fail('theDownloadWasCancelled');
        if (job.failure) throw job.failure;
        if (job.mode === 'assembling') {
          const wait = (job.lastProgress ?? 0) + this.progressMs - Date.now();
          if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
          job.lastProgress = Date.now();
          return { bytes: new ArrayBuffer(0), done: false, read: 0, total: job.total, received: job.received };
        }
      }
      const count = Math.min(this.chunkBytes, job.size - job.position);
      const last = job.position + count === job.size;
      while (!job.failure && !job.cancelled && (job.received < job.position + count || (last && !job.complete)))
        await new Promise(resolve => job.waiters.push(resolve));
      if (job.cancelled) throw fail('theDownloadWasCancelled');
      if (job.failure) throw job.failure;
      const bytes = Buffer.allocUnsafe(count);
      if (job.mode === 'memory') job.data.copy(bytes, 0, job.position, job.position + count);
      let offset = job.mode === 'memory' ? count : 0;
      while (offset < count) {
        const { bytesRead } = await job.handle.read(bytes, offset, count - offset, job.position + offset);
        if (!bytesRead) throw fail('theFileChangedWhileItWasRead');
        offset += bytesRead;
      }
      if (job.mode === 'file') for (const hasher of Object.values(job.hashers)) hasher.update(bytes);
      job.position += count;
      const result = { bytes: arrayBuffer(bytes), done: job.position === job.size, read: job.position, total: job.size, received: job.received };
      if (result.done) {
        if (job.mode === 'file') {
          const digests = Object.fromEntries(Object.entries(job.hashers).map(([name, hasher]) => [name, hasher.digest('hex')]));
          if (job.expected.sha1 && digests.sha1 !== job.expected.sha1) throw fail('theGameFileDoesNotMatchItsDescription');
          job.sha256 = digests.sha256;
        }
        result.sha256 = job.sha256;
        await this.close(job, { handedOver: true });
      }
      return result;
    } catch (error) {
      if (this.reads.get(token) === job && !job.cancelled) await this.close(job, { handedOver: false });
      throw error;
    } finally { job.busy = false; job.resolveIdle(); if (this.reads.get(token) === job) this.touch(job); }
  }

  /** Ends a read. A download in progress stops; what it received stays for the next attempt to continue. */
  async cancelSourceRead(token) {
    const job = typeof token === 'string' ? this.reads.get(token) : null;
    if (!job) return { cancelled: false };
    job.cancelled = true;
    this.wake(job);
    // A chunk being read finishes (or gives way) before the file is closed under it.
    if (job.busy) await job.idle;
    if (this.reads.get(token) === job) await this.close(job, { handedOver: false });
    return { cancelled: true };
  }

  async close(job, { handedOver }) {
    this.reads.delete(job.token);
    clearTimeout(job.timer);
    job.controller?.abort();
    await job.handle?.close().catch(() => {});
    job.handle = null;
    job.data = null;
    // A download the page has read to the end is not kept: the store holds what was unpacked from it.
    if (job.mode === 'download' && handedOver) {
      await fs.rm(job.part, { force: true }).catch(() => {});
      await fs.rm(job.metaFile, { force: true }).catch(() => {});
    }
  }

  // ---- A skin by player name ----

  /**
   * A player's skin from the game's services: {name, slim, width, height, bytes}. Only the typed name is sent. Lookups
   * run one at a time, at most one a second, answers are kept for ten minutes, and a "too many requests" answer stops
   * lookups for as long as the service asks.
   */
  skinByName(name) {
    if (typeof name !== 'string' || !PLAYER_NAME.test(name)) return Promise.reject(fail('aPlayerNameHas1To16LettersDigitsOrUnderscores'));
    const key = name.toLowerCase(), cached = this.skins.get(key);
    if (cached && this.now() - cached.at < 10 * 60 * 1000) return Promise.resolve({ ...cached.skin, bytes: cached.skin.bytes.slice(0) });
    const result = this.lookups.then(async () => {
      if (this.now() < this.coolUntil) throw fail('tooManyPlayerLookups');
      const wait = this.lastLookup + this.lookupGapMs - this.now();
      if (wait > 0) await new Promise(resolve => setTimeout(resolve, wait));
      this.lastLookup = this.now();
      const skin = await this.lookupSkin(name);
      this.skins.set(key, { at: this.now(), skin });
      while (this.skins.size > 16) this.skins.delete(this.skins.keys().next().value);
      return { ...skin, bytes: skin.bytes.slice(0) };
    });
    this.lookups = result.catch(() => {});
    return result;
  }

  /**
   * A failure of a player lookup in the words a person reads. A "too many requests" answer stops lookups for as long as
   * the service asks (a minute when it does not say); a server error keeps "try again later"; any other answer this
   * version cannot read (another status, a redirect, an answer of another shape or size) means the service changed. Not
   * reaching the host keeps its own words.
   */
  playerFailure(error) {
    if (error?.status === 429) {
      const seconds = Math.min(600, Math.max(1, Number(error.retryAfter) || 60));
      this.coolUntil = this.now() + seconds * 1000;
      return fail('tooManyPlayerLookups');
    }
    if (error?.status >= 500) return error;
    const key = String(error?.messageKey ?? '').replace(/^desktop\.gameArtSources\.errors\./, '');
    return error?.status || ['theAnswerCouldNotBeRead', 'aRedirectWasRefused', 'theServiceSentMoreThanExpected'].includes(key) ? fail('thePlayerServiceHasChanged') : error;
  }

  /**
   * The profile `{id, name}` a name belongs to, or null when no player has it. Asked of the profile service the game's
   * documentation names now, and of the older address once when that answers anything but a profile, "no such player"
   * or "too many requests" (the older address is documented to answer a stray 403 now and then).
   */
  async playerProfile(name) {
    const ask = async host => {
      const route = host === HOSTS.profiles ? `/minecraft/profile/lookup/name/${name}` : `/users/profiles/minecraft/${name}`;
      const answer = await this.fetchJSON(new URL(`https://${host}${route}`), this.limits.profile, { status: [200, 204, 404] });
      if (answer.status !== 200) return null;
      if (!/^[a-f0-9]{32}$/.test(answer.value?.id ?? '')) throw fail('thePlayerServiceHasChanged');
      return answer.value;
    };
    const limited = error => error.messageKey === 'desktop.gameArtSources.errors.tooManyPlayerLookups';
    try { return await ask(HOSTS.profiles); }
    catch (error) {
      const failure = this.playerFailure(error);
      if (limited(failure)) throw failure;
      try { return await ask(HOSTS.oldProfiles); }
      catch (other) { const second = this.playerFailure(other); throw limited(second) ? second : failure; }
    }
  }

  async lookupSkin(name) {
    const profile = await this.playerProfile(name);
    if (!profile) throw fail('noPlayerHasThisName');
    let session;
    try { session = await this.fetchJSON(new URL(`https://${HOSTS.sessions}/session/minecraft/profile/${profile.id}`), this.limits.session, { status: [200, 204] }); }
    catch (error) { throw this.playerFailure(error); }
    // "No content": the service knows no player by that profile.
    if (session.status === 204) throw fail('noPlayerHasThisName');
    const property = Array.isArray(session.value?.properties) ? session.value.properties.find(item => item?.name === 'textures') : null;
    let textures;
    try { textures = typeof property?.value === 'string' && property.value.length <= 16 * KiB ? JSON.parse(Buffer.from(property.value, 'base64').toString('utf8'))?.textures : undefined; }
    catch { textures = undefined; }
    if (!textures || typeof textures !== 'object') throw fail('thePlayerServiceHasChanged');
    const skin = textures.SKIN;
    if (!skin) throw fail('thisPlayerUsesADefaultSkin');
    let url = null;
    try {
      const named = new URL(skin.url);
      if (['http:', 'https:'].includes(named.protocol) && named.hostname === HOSTS.textures && !named.port && !named.username && /^\/texture\/[a-f0-9]{16,128}$/.test(named.pathname) && !named.search)
        url = new URL(`https://${HOSTS.textures}${named.pathname}`);
    } catch { url = null; }
    if (!url) throw fail('theSkinIsNotASkinPicture');
    let bytes;
    try { ({ bytes } = await this.fetchBytes(url, this.limits.skin)); }
    catch (error) { throw this.playerFailure(error); }
    const width = bytes.length >= 24 ? bytes.readUInt32BE(16) : 0, height = bytes.length >= 24 ? bytes.readUInt32BE(20) : 0;
    if (!bytes.subarray(0, 8).equals(PNG) || bytes.subarray(12, 16).toString('latin1') !== 'IHDR' || width !== 64 || (height !== 64 && height !== 32))
      throw fail('theSkinIsNotASkinPicture');
    const shown = typeof profile.name === 'string' && PLAYER_NAME.test(profile.name) ? profile.name : name;
    return { name: shown, slim: skin.metadata?.model === 'slim', width, height, bytes: arrayBuffer(bytes) };
  }

  async dispose() {
    for (const token of [...this.reads.keys()]) await this.cancelSourceRead(token).catch(() => {});
  }
}

const asksToWait = error => error?.messageKey === 'desktop.gameArtSources.errors.gitHubAsksToWait';

module.exports = { GameArtSources, defaultGameDirs, servicesFrom, HOSTS, PINNED_SHAPES, LIMITS };
