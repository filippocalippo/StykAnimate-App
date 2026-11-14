import {errorMessageData} from '../localized-error.mjs';
import {extractGameArt, extractLimits} from './extract.mjs';
import {browserPictureDecoder} from './pictures.mjs';

/** Module worker for one game-art job (docs/GAME-ART.md). The first message is the job; `{type: 'cancel'}` stops it.
 * It posts `{type: 'progress', phase, done, total}` at most every 50 ms, then either
 * `{type: 'result', catalogue, pictures: [{sha256, bytes}]}` with every picture's bytes transferred, or
 * `{type: 'error', code, message, messageKey?, messageParams?}`, and ends itself. */
const PROGRESS_MS = 50;
const controller = new AbortController();
let started = false, lastProgress = 0;

self.onmessage = async ({data}) => {
  if (data?.type === 'cancel') { controller.abort(); return; }
  if (started) return;
  started = true;
  try {
    const job = data?.job ?? {};
    const decode = browserPictureDecoder({maxPixels: extractLimits(job.budgets).maxPicturePixels});
    const onProgress = progress => {
      const now = performance.now();
      if (progress.phase !== 'done' && progress.done && now - lastProgress < PROGRESS_MS) return;
      lastProgress = now;
      self.postMessage({type: 'progress', ...progress});
    };
    const {catalogue, pictures} = await extractGameArt(job, {decode, signal: controller.signal, onProgress});
    const files = [...pictures].map(([sha256, bytes]) => ({sha256, bytes: bytes.buffer}));
    self.postMessage({type: 'result', catalogue, pictures: files}, files.map(file => file.bytes));
  } catch (error) {
    self.postMessage({type: 'error', code: error?.code && typeof error.code === 'string' ? error.code : 'failed', message: String(error?.message ?? error), ...errorMessageData(error)});
  } finally {
    self.close();
  }
};
