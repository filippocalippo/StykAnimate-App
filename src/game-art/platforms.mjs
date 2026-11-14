import {gameArtError} from './catalog.mjs';
import {readsShapes} from './extract-client.mjs';
import {runWebDownload} from './web-download.mjs';
import {WebGameArtStore} from './web-store.mjs';

/** Where game art comes from and where it is kept, on the desktop and in the browser (docs/GAME-ART.md, "The
 * service"). Each platform is one object of the same shape, so the service has no branch beyond choosing one:
 *
 *   store            status, prepare(bytes), beginPackWrite, writePackEntry, writePackEntries?, finishPackWrite,
 *                    cancelPackWrite, readGameArt, setPackOrder, removePack, subscribe?(listener)
 *   can              {installed, download: {client, shapes}, skinByName, reveal}
 *   fileTypes        what a picked file may be (the desktop's dialog offers packs; a page can be given the game too)
 *   installed()      the installed versions (desktop), newest release first
 *   open(source, {signal, onProgress, have})
 *                    the source's bytes: {data: Blob|ArrayBuffer, size, origin, expect, version?, label?, sha256?},
 *                    or null when the person closed a file dialog; `sha256` when the platform already hashed them.
 *                    For the shapes download, `have` names the release the store already has: when it is still
 *                    the latest, nothing is read and the answer is {skipped: true, version}.
 *   skinByName(name), reveal()
 *
 * A source is `{type: 'installed', version}`, `{type: 'download', what: 'client'|'shapes', version?}` or
 * `{type: 'file', file?}` (a File the page has; on the desktop, without one, the native dialog asks for a pack). */

const fileLabel = name => String(name ?? '').replace(/\.(zip|mcpack|jar)$/i, '').replace(/[\x00-\x1f\x7f]/g, '').slice(0, 120).trim() || null;
const isBlob = value => typeof Blob !== 'undefined' && value instanceof Blob;

function fromFile(file) {
  if (!isBlob(file) || !file.size) throw gameArtError('unknown-source');
  return {data: file, size: file.size, origin: 'file', expect: 'any', label: fileLabel(file.name)};
}

/** The desktop app: everything through the narrow bridge (`window.stykDesktop`, desktop/preload.cjs). */
export function desktopPlatform(bridge) {
  /** Reads a source the main process opened, chunk by chunk as each is asked for, into one Blob. */
  async function readAll(read, {signal, onProgress, phase}) {
    const parts = [];
    let stopped = false;
    const stop = () => { if (!stopped) { stopped = true; void bridge.cancelSourceRead(read.token).catch(() => {}); } };
    signal?.addEventListener('abort', stop, {once: true});
    try {
      for (;;) {
        if (signal?.aborted) throw gameArtError('cancelled');
        let reply;
        try { reply = await bridge.readSourceChunk(read.token); }
        catch (error) { throw signal?.aborted ? gameArtError('cancelled') : error; }
        parts.push(reply.bytes);
        onProgress({phase, done: phase === 'downloading' ? reply.received : reply.read, total: reply.total});
        if (reply.done) return {data: new Blob(parts), size: reply.total, sha256: reply.sha256};
      }
    } catch (error) { stop(); throw error; }
    finally { signal?.removeEventListener('abort', stop); }
  }
  // A read can only start once the source is chosen; a cancel before then ends the read the call returns.
  const begin = async (start, signal) => {
    const read = await start();
    if (read && signal?.aborted) { if (read.token) await bridge.cancelSourceRead(read.token).catch(() => {}); throw gameArtError('cancelled'); }
    return read;
  };
  return {
    name: 'desktop',
    store: {
      status: () => bridge.gameArtStatus(),
      prepare: async () => {}, // the main process says when the disk is full
      beginPackWrite: options => bridge.beginPackWrite(options),
      writePackEntry: (token, name, bytes) => bridge.writePackEntry(token, name, bytes),
      ...(typeof bridge.writePackEntries === 'function' ? {writePackEntries: (token, entries) => bridge.writePackEntries(token, entries)} : {}),
      finishPackWrite: token => bridge.finishPackWrite(token),
      cancelPackWrite: token => bridge.cancelPackWrite(token),
      readGameArt: (id, name) => bridge.readGameArt(id, name),
      setPackOrder: order => bridge.setPackOrder(order),
      removePack: id => bridge.removePack(id),
    },
    can: {installed: true, download: {client: true, shapes: readsShapes}, skinByName: true, reveal: typeof bridge.revealGameArt === 'function'},
    fileTypes: ['.zip', '.mcpack'],
    installed: () => bridge.findInstalledGame(),
    async open(source, {signal, onProgress = () => {}, have = null} = {}) {
      if (source?.type === 'installed') {
        const read = await begin(() => bridge.beginGameRead(source.version), signal);
        return {...await readAll(read, {signal, onProgress, phase: 'reading'}), origin: 'installed', expect: 'game', version: read.version};
      }
      if (source?.type === 'download' && (source.what === 'client' || (source.what === 'shapes' && readsShapes))) {
        onProgress({phase: 'downloading', done: 0, total: 0});
        const read = await begin(() => bridge.beginDownload(source.what === 'client' ? {kind: 'client', version: source.version ?? undefined} : {kind: 'shapes', ...(have ? {have} : {})}), signal);
        // The release the store already has is not downloaded again: the main process stops after asking which is latest.
        if (source.what === 'shapes' && have && read.version === have) { if (read.token) await bridge.cancelSourceRead(read.token).catch(() => {}); return {skipped: true, version: have}; }
        return {...await readAll(read, {signal, onProgress, phase: 'downloading'}), origin: 'download', expect: source.what === 'shapes' ? 'shapes' : 'game', version: read.version};
      }
      if (source?.type === 'file') {
        if (source.file !== undefined) return fromFile(source.file);
        const read = await begin(() => bridge.pickPack(), signal);
        if (!read) return null;
        return {...await readAll(read, {signal, onProgress, phase: 'reading'}), origin: 'file', expect: 'any', label: read.name};
      }
      throw gameArtError('unknown-source');
    },
    skinByName: name => bridge.skinByName(name),
    reveal: () => bridge.revealGameArt(),
  };
}

/** The browser build: the store on IndexedDB (web-store.mjs), a file the person picked, and the downloads of the
 * game and of the mob shapes, fetched by a worker (web-download.mjs, web-shapes.mjs). No installed game and no skin
 * lookup: the browser can reach neither the launcher's folder nor that service (docs/GAME-ART.md, "Browser").
 * `services` stands in for the hosts in tests (a loopback origin only). */
export function webPlatform({store = new WebGameArtStore(), services = null, download = runWebDownload} = {}) {
  return {
    name: 'web',
    store,
    can: {installed: false, download: {client: true, shapes: readsShapes}, skinByName: false, reveal: false},
    fileTypes: ['.zip', '.mcpack', '.jar'],
    installed: async () => [],
    async open(source, {signal, onProgress = () => {}, have = null} = {}) {
      if (source?.type === 'file') return fromFile(source.file);
      if (source?.type === 'download' && source.what === 'shapes' && readsShapes) {
        const result = await download({what: 'shapes', have, services}, {signal, onProgress});
        if (result.skipped) return {skipped: true, version: result.version};
        return {data: result.bytes, size: result.size, sha256: result.sha256, origin: 'download', expect: 'shapes', version: result.version};
      }
      if (source?.type === 'download' && source.what === 'client') {
        const result = await download({what: 'client', version: source.version ?? null, services}, {signal, onProgress});
        return {data: result.bytes, size: result.size, sha256: result.sha256, origin: 'download', expect: 'game', version: result.version};
      }
      throw gameArtError(source?.type === 'installed' || source?.type === 'download' ? 'not-in-this-build' : 'unknown-source');
    },
    skinByName: async () => { throw gameArtError('not-in-this-build'); },
    reveal: async () => { throw gameArtError('not-in-this-build'); },
  };
}

