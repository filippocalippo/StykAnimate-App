import {messageError, restoreMessageError} from '../localized-error.mjs';
import {gameArtError} from './catalog.mjs';

/** The browser's download of the game (docs/GAME-ART.md, "Browser"), with the care the desktop's main process takes
 * (desktop/game-art-sources.cjs): GET only, to two fixed hosts over HTTPS, no redirect followed, every answer
 * bounded before and while it is read, a host silent for too long given up on, and the archive handed over only
 * after its size and SHA-1 match what the version's description states. It runs in a worker
 * (web-download-worker.mjs); `runWebDownload` starts one from the page.
 *
 * The mob shapes come another way: GitHub serves release files from a host that does not let a web page read them
 * (no CORS header), so web-shapes.mjs reads the files of the release's tree, through the same `Downloader`. */
export const WEB_HOSTS = Object.freeze({meta: 'piston-meta.mojang.com', data: 'piston-data.mojang.com'});
const MiB = 1024 * 1024;
export const WEB_DOWNLOAD_LIMITS = Object.freeze({manifest: 4 * MiB, version: 2 * MiB, client: 128 * MiB});
const TIMEOUTS = Object.freeze({answer: 20000, silence: 30000});
const SHA1 = /^[a-f0-9]{40}$/;

export const fail = (key, params = {}) => messageError(new Error(''), `desktop.gameArtSources.errors.${key}`, params);
const hex = buffer => [...new Uint8Array(buffer)].map(byte => byte.toString(16).padStart(2, '0')).join('');

/** Tests may serve every host from one loopback server (`<origin>/<host>/<path>`), as on the desktop; nothing else. */
export function servicesFrom(value) {
  if (!value) return null;
  const url = new URL(value);
  if (url.protocol !== 'http:' || !['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname) || url.username || url.password)
    throw fail('theGameServicesCanOnlyBeReplacedByALoopbackServer');
  return url.origin;
}

/** A URL a service named, accepted only on `host` over HTTPS with no credentials or port. */
function serviceUrl(value, host) {
  let url;
  try { url = new URL(value); } catch { return null; }
  return url.protocol === 'https:' && !url.username && !url.password && !url.port && url.hostname === host ? url : null;
}

/** GET requests with the care described above, bounded and cancellable (`signal`); one per download. */
export class Downloader {
  /** `headers` go with every request (the desktop's main process names itself; a page cannot). */
  constructor({fetcher = globalThis.fetch.bind(globalThis), services = null, signal, timeouts = {}, limits = {}, headers = {}, onProgress = () => {}} = {}) {
    this.fetcher = fetcher; this.services = servicesFrom(services); this.signal = signal; this.onProgress = onProgress; this.headers = headers;
    this.timeouts = {...TIMEOUTS, ...timeouts}; this.limits = {...WEB_DOWNLOAD_LIMITS, ...limits};
  }
  address(url) { return this.services ? `${this.services}/${url.hostname}${url.pathname}${url.search}` : url.href; }

  /** One GET; resolves to the whole answer, at most `limit` bytes (`size`, when known, exactly). */
  async get(url, limit, {size = null, progress = false} = {}) {
    const controller = new AbortController(), host = url.hostname;
    let stalled = false, timer = 0;
    const quiet = ms => { clearTimeout(timer); timer = setTimeout(() => { stalled = true; controller.abort(); }, ms); };
    const stop = () => controller.abort();
    this.signal?.addEventListener('abort', stop, {once: true});
    try {
      if (this.signal?.aborted) throw gameArtError('cancelled');
      quiet(this.timeouts.answer);
      let response;
      // A redirect is refused: these hosts answer directly. No credentials and no referrer leave the page.
      try { response = await this.fetcher(this.address(url), {redirect: 'error', credentials: 'omit', referrerPolicy: 'no-referrer', signal: controller.signal, ...(Object.keys(this.headers).length ? {headers: this.headers} : {})}); }
      catch { throw this.signal?.aborted ? gameArtError('cancelled') : stalled ? fail('theDownloadStoppedReceivingData') : fail('couldNotReach', {host}); }
      if (response.status !== 200) {
        await response.body?.cancel().catch(() => {});
        // GitHub's API answers a page that has asked too often with when it may ask again.
        if ((response.status === 403 || response.status === 429) && (response.headers.get('x-ratelimit-remaining') === '0' || response.headers.has('retry-after')))
          throw fail('gitHubAsksToWait');
        throw fail('theServiceDidNotAnswerAsExpected', {host});
      }
      // A declared length counts the bytes as sent, which may be compressed (GitHub's API is): it can refuse an answer
      // early, never size one. What arrives is bounded by `size` or `limit` as it is read.
      const declared = Number(response.headers.get('content-length'));
      if (declared > limit || (size !== null && declared > size)) { await response.body?.cancel().catch(() => {}); throw fail('theServiceSentMoreThanExpected', {host}); }
      // A known length is read straight into its place; an unknown one in parts, joined once at the end.
      const known = size, most = known ?? limit;
      const into = known ? new Uint8Array(known) : null, parts = into ? null : [], reader = response.body.getReader();
      let received = 0;
      try {
        for (;;) {
          quiet(this.timeouts.silence);
          let part;
          try { part = await reader.read(); }
          catch { throw this.signal?.aborted ? gameArtError('cancelled') : stalled ? fail('theDownloadStoppedReceivingData') : fail('couldNotReach', {host}); }
          if (part.done) break;
          if (received + part.value.length > most) throw fail('theServiceSentMoreThanExpected', {host});
          if (parts) parts.push(part.value); else into.set(part.value, received);
          received += part.value.length;
          if (progress) this.onProgress({phase: 'downloading', done: received, total: size ?? limit});
        }
      } finally { await reader.cancel().catch(() => {}); }
      if (size !== null && received !== size) throw fail('theDownloadStoppedReceivingData');
      if (parts) { const whole = new Uint8Array(received); let at = 0; for (const part of parts) { whole.set(part, at); at += part.length; } return whole; }
      return received === into.length ? into : into.subarray(0, received);
    } finally {
      clearTimeout(timer);
      this.signal?.removeEventListener('abort', stop);
    }
  }
  async json(url, limit) {
    const bytes = await this.get(url, limit);
    try { return {bytes, value: JSON.parse(new TextDecoder().decode(bytes))}; }
    catch { throw fail('theAnswerCouldNotBeRead', {host: url.hostname}); }
  }
}

/**
 * Downloads the game's client archive: the launcher's version list, the version's description (checked against the
 * SHA-1 the list states), then the archive (checked against the size and SHA-1 the description states).
 * Resolves to `{bytes: ArrayBuffer, size, version, type, sha1, sha256}`.
 */
export async function downloadClient({version = null, ...options} = {}) {
  try { return await fetchClient(version, options); }
  catch (error) { throw options.signal?.aborted ? gameArtError('cancelled') : error; }
}

async function fetchClient(version, options) {
  if (version !== null && (typeof version !== 'string' || !/^[\w.+ -]{1,64}$/.test(version))) throw fail('thisGameVersionIsNotAvailable');
  const download = new Downloader(options), limits = download.limits;
  download.onProgress({phase: 'downloading', done: 0, total: 0});
  const {value: manifest} = await download.json(new URL(`https://${WEB_HOSTS.meta}/mc/game/version_manifest_v2.json`), limits.manifest);
  const wanted = version ?? manifest?.latest?.release;
  const entry = Array.isArray(manifest?.versions) ? manifest.versions.find(item => item?.id === wanted) : null;
  const descriptionUrl = entry && serviceUrl(entry.url, WEB_HOSTS.meta);
  if (!entry || !descriptionUrl || !SHA1.test(entry.sha1 ?? '')) throw fail('thisGameVersionIsNotAvailable');
  const {bytes, value: description} = await download.json(descriptionUrl, limits.version);
  if (hex(await crypto.subtle.digest('SHA-1', bytes)) !== entry.sha1) throw fail('theDownloadDidNotMatch');
  const client = description?.downloads?.client, clientUrl = client && serviceUrl(client.url, WEB_HOSTS.data);
  if (!clientUrl || !SHA1.test(client.sha1 ?? '') || !Number.isSafeInteger(client.size) || client.size <= 0 || client.size > limits.client) throw fail('thisGameVersionIsNotAvailable');
  const archive = await download.get(clientUrl, limits.client, {size: client.size, progress: true});
  const [sha1, sha256] = await Promise.all([crypto.subtle.digest('SHA-1', archive), crypto.subtle.digest('SHA-256', archive)]);
  if (hex(sha1) !== client.sha1) throw fail('theDownloadDidNotMatch');
  const type = description.type === 'release' || description.type === 'snapshot' ? description.type : 'old';
  return {bytes: archive.buffer, size: client.size, version: typeof description.id === 'string' ? description.id.slice(0, 64) : wanted, type, sha1: client.sha1, sha256: hex(sha256)};
}

const CANCEL_GRACE_MS = 2000;

/** Runs a download in a new worker, which ends with it: `{what: 'client', version?}` (`downloadClient`) or
 * `{what: 'shapes', have?}` (web-shapes.mjs). The archive's bytes are moved to the page. Aborting `signal` stops
 * the download; a worker that does not stop within two seconds is ended. */
export function runWebDownload(request, {signal, onProgress = () => {}} = {}) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) { reject(gameArtError('cancelled')); return; }
    const worker = new Worker(new URL('./web-download-worker.mjs', import.meta.url), {type: 'module', name: 'game-art-download'});
    let timer = 0, settled = false;
    const finish = (fn, value) => {
      if (settled) return;
      settled = true; clearTimeout(timer); signal?.removeEventListener('abort', cancel); worker.terminate(); fn(value);
    };
    const cancel = () => {
      worker.postMessage({type: 'cancel'});
      timer = setTimeout(() => finish(reject, gameArtError('cancelled')), CANCEL_GRACE_MS);
    };
    signal?.addEventListener('abort', cancel, {once: true});
    worker.onmessage = ({data}) => {
      if (data?.type === 'progress') onProgress({phase: data.phase, done: data.done, total: data.total});
      else if (data?.type === 'result') finish(resolve, data.result);
      else if (data?.type === 'error') {
        const error = restoreMessageError(new Error(data.message), data);
        error.code = data.code;
        finish(reject, error);
      }
    };
    worker.onerror = event => { event.preventDefault?.(); const error = new Error(event.message || 'The download stopped.'); error.code = 'failed'; finish(reject, error); };
    worker.postMessage({type: 'start', request});
  });
}
