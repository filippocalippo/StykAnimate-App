import {restoreMessageError} from '../localized-error.mjs';
import {BUILD_LIMITS, buildError, buildLimits} from './structure-readers.mjs';

/** Bringing in a build (docs/BUILDS.md): the interface's one call. `readBuild(file, options)` reads a schematic,
 * structure or Litematica file on a worker of its own (one job, then it ends) and answers the slice it was asked for,
 * ready for `importBlockWorld`: the packed world (and a wall's), the blocks it uses with their pictures, the counts,
 * the blocks that have no picture, and a small preview. With `preview: true` it answers the counts and the preview
 * alone, without making a picture or a world, for a dialog to show while the person chooses.
 *
 * Options: `view` (`front`, `back`, `left`, `right`), `slice` (`{mode: 'nearest'}` or `{mode: 'layer', depth}`), `wall`
 * (a second world for the layer behind), `left` and `ground` (the world column of the slice's left edge and the row its
 * lowest blocks sit on), `gameArt` (the game-art service whose catalogue maps the blocks and gives their pictures; null
 * for none, every block then a stand-in; the app's own when not given), `signal`, `onProgress({phase, done, total})`,
 * `limits` (BUILD_LIMITS). Fails with a `BuildError`-coded error that has a message key. */

const CANCEL_GRACE_MS = 2000;
const PICTURE_READS = 8;

export {BUILD_LIMITS};

/** The block entries of the catalogue, as the worker needs them (the pictures stay where they are). */
function catalogueEntries(view) {
  const out = [];
  for (const e of view?.entries ?? []) {
    if (e?.kind !== 'block') continue;
    out.push({key: e.key, pack: e.pack, name: e.name, mean: e.mean, transparency: e.transparency, picture: e.picture, width: e.width, height: e.height,
      frames: e.frames, frametime: e.frametime, order: e.order, tint: e.tint, top: e.top, approximate: e.approximate});
  }
  return out;
}

/** Reads `requests` ([{key, top}]) from the service, a few at a time: `[{key, top, bytes}]`, a picture that fails left out. */
async function readPictures(gameArt, view, requests, signal) {
  const out = [], queue = [...requests];
  const next = async () => {
    for (let request = queue.shift(); request && !signal?.aborted; request = queue.shift()) {
      const entry = view.get?.(request.key);
      if (!entry) continue;
      try {
        const bytes = await gameArt.picture(entry, {top: request.top});
        // Copied: the service keeps its bytes in a cache, and these are moved to the worker.
        const buffer = bytes instanceof ArrayBuffer ? bytes.slice(0) : ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength).slice().buffer : null;
        if (buffer) out.push({key: request.key, top: request.top, bytes: buffer});
      } catch { /* the block is shown as a stand-in, and counted */ }
    }
  };
  await Promise.all(Array.from({length: PICTURE_READS}, next));
  return out;
}

/** Runs one job on a new build worker. `pictures(requests)` answers the catalogue pictures the worker asks for. */
export function runBuildWorker(job, {signal, onProgress = () => {}, pictures = async () => []} = {}) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) { reject(buildError('cancelled')); return; }
    const worker = new Worker(new URL('./builds-worker.mjs', import.meta.url), {type: 'module', name: 'build'});
    let timer = 0, settled = false;
    const finish = (fn, value) => {
      if (settled) return;
      settled = true; clearTimeout(timer); signal?.removeEventListener('abort', cancel); worker.terminate(); fn(value);
    };
    const cancel = () => {
      worker.postMessage({type: 'cancel'});
      timer = setTimeout(() => finish(reject, buildError('cancelled')), CANCEL_GRACE_MS);
    };
    const answer = async requests => {
      let given = [];
      try { given = await pictures(requests); } catch { given = []; }
      if (!settled) worker.postMessage({type: 'pictures', pictures: given}, given.map(p => p.bytes));
    };
    signal?.addEventListener('abort', cancel, {once: true});
    worker.onmessage = ({data}) => {
      if (data?.type === 'progress') onProgress({phase: data.phase, done: data.done, total: data.total});
      else if (data?.type === 'need-pictures') void answer(data.requests ?? []);
      else if (data?.type === 'result') finish(resolve, data.result);
      else if (data?.type === 'error') {
        const error = restoreMessageError(new Error(data.message), data);
        error.code = data.code;
        finish(reject, error.messageKey ? error : buildError(data.code === 'cancelled' ? 'cancelled' : 'failed'));
      }
    };
    worker.onerror = event => { event.preventDefault?.(); finish(reject, buildError('failed')); };
    worker.postMessage({job}, job.source instanceof ArrayBuffer ? [job.source] : []);
  });
}

/** Reads `file` (a `File`, `Blob`, `ArrayBuffer` or `Uint8Array`) into the slice `options` ask for. An `ArrayBuffer`
 * is moved to the worker; give a copy to keep it. `runJob` stands in for the worker in a test. */
export async function readBuild(file, {view = 'front', slice = {mode: 'nearest'}, wall = false, left, ground, preview = false,
  gameArt, signal, onProgress = () => {}, limits = {}, runJob = runBuildWorker} = {}) {
  const budget = buildLimits(limits);
  const size = file?.size ?? file?.byteLength;
  if (typeof size !== 'number') throw buildError('not-a-build');
  if (size > budget.maxFileBytes) throw buildError('file-too-large', {value: budget.maxFileBytes});
  if (signal?.aborted) throw buildError('cancelled');
  const service = gameArt === undefined ? (await import('../game-art/service.mjs')).gameArtService() : gameArt;
  let merged = null;
  if (service) { try { merged = await service.catalogue(); } catch { merged = null; } }
  const source = file instanceof Uint8Array ? file.slice().buffer : file;
  const job = {source, view, slice, wall, left, ground, preview, limits, catalogue: catalogueEntries(merged)};
  const result = await runJob(job, {signal, onProgress, pictures: requests => service && merged ? readPictures(service, merged, requests, signal) : []});
  if (result.world && !(result.world instanceof Uint8Array)) result.world = new Uint8Array(result.world);
  if (result.wall && !(result.wall instanceof Uint8Array)) result.wall = new Uint8Array(result.wall);
  return result;
}
