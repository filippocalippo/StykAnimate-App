import {errorMessageData} from '../localized-error.mjs';
import {gameArtError} from './catalog.mjs';
import {downloadClient} from './web-download.mjs';
import {downloadShapes} from './web-shapes.mjs';

/** Module worker for one download of the game in the browser (docs/GAME-ART.md, "Browser"). `{type: 'start',
 * request: {what: 'client', version?, services?}}` or `{what: 'shapes', have?, services?}` starts it and `{type: 'cancel'}`
 * stops it. It posts
 * `{type: 'progress', phase, done, total}` at most every 100 ms, then `{type: 'result', result}` with the archive's
 * bytes moved to the page, or `{type: 'error', code, message, messageKey?, messageParams?}`, and ends itself. */
const PROGRESS_MS = 100;
const controller = new AbortController();
let started = false, lastProgress = 0;

self.onmessage = async ({data}) => {
  if (data?.type === 'cancel') { controller.abort(); return; }
  if (data?.type !== 'start' || started) return;
  started = true;
  try {
    const request = data.request ?? {};
    if (request.what !== 'client' && request.what !== 'shapes') throw gameArtError('unknown-source');
    const onProgress = progress => {
      const now = performance.now();
      if (progress.done && progress.done !== progress.total && now - lastProgress < PROGRESS_MS) return;
      lastProgress = now;
      self.postMessage({type: 'progress', ...progress});
    };
    const options = {services: request.services ?? null, signal: controller.signal, onProgress};
    const result = request.what === 'shapes' ? await downloadShapes({...options, have: request.have ?? null}) : await downloadClient({...options, version: request.version ?? null});
    self.postMessage({type: 'result', result}, result.bytes ? [result.bytes] : []);
  } catch (error) {
    self.postMessage({type: 'error', code: typeof error?.code === 'string' ? error.code : 'failed', message: String(error?.message ?? error), ...errorMessageData(error)});
  } finally {
    self.close();
  }
};
