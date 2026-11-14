import {restoreMessageError} from '../localized-error.mjs';
import {gameArtError} from './catalog.mjs';

const CANCEL_GRACE_MS = 2000;

/** Runs one game-art job in a new worker, which ends with the job (docs/GAME-ART.md). Resolves to
 * `{catalogue, pictures: [{sha256, bytes: ArrayBuffer}]}`; rejects with the job's error (its `code` one of
 * `not-a-game-archive`, `not-a-resource-pack`, `too-large`, `cancelled`, or `failed`). Aborting `signal` cancels the
 * job, and ends the worker outright if it does not stop by itself within two seconds. */
export function runGameArtJob(job, {signal, onProgress = () => {}} = {}) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) { reject(gameArtError('cancelled')); return; }
    const worker = new Worker(new URL('./extract-worker.mjs', import.meta.url), {type: 'module', name: 'game-art'});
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
      else if (data?.type === 'result') finish(resolve, {catalogue: data.catalogue, pictures: data.pictures});
      else if (data?.type === 'error') {
        const error = restoreMessageError(new Error(data.message), data);
        error.code = data.code;
        finish(reject, error);
      }
    };
    worker.onerror = event => { event.preventDefault?.(); const error = new Error(event.message || 'The game art worker stopped.'); error.code = 'failed'; finish(reject, error); };
    worker.postMessage({job});
  });
}
