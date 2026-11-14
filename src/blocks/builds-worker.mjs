import {errorMessageData} from '../localized-error.mjs';
import {browserPictureDecoder} from '../game-art/pictures.mjs';
import {readBuildJob} from './builds-job.mjs';

/** Module worker for one build (docs/BUILDS.md): the first message is `{job}`; `{type: 'cancel'}` stops it. It posts
 * `{type: 'progress', phase, done, total}` at most every 50 ms; `{type: 'need-pictures', requests: [{key, top}]}` once,
 * when the slice uses blocks the catalogue has, and waits for `{type: 'pictures', pictures: [{key, top, bytes}]}`;
 * then `{type: 'result', result}` with the worlds' and the preview's bytes transferred, or `{type: 'error', code,
 * message, messageKey?, messageParams?}`, and ends itself. */
const PROGRESS_MS = 50;
const controller = new AbortController();
let started = false, lastProgress = 0, answerPictures = null;

self.onmessage = async ({data}) => {
  if (data?.type === 'cancel') { controller.abort(); answerPictures?.(new Map()); return; }
  if (data?.type === 'pictures') {
    const pictures = new Map((data.pictures ?? []).map(p => [`${p.key}${p.top ? '|top' : ''}`, p.bytes]));
    answerPictures?.(pictures); answerPictures = null;
    return;
  }
  if (started) return;
  started = true;
  try {
    const onProgress = progress => {
      const now = performance.now();
      if (progress.phase !== 'done' && progress.done && now - lastProgress < PROGRESS_MS) return;
      lastProgress = now;
      self.postMessage({type: 'progress', ...progress});
    };
    const pictures = requests => new Promise(resolve => { answerPictures = resolve; self.postMessage({type: 'need-pictures', requests}); });
    const result = await readBuildJob(data?.job ?? {}, {decode: browserPictureDecoder(), signal: controller.signal, onProgress, pictures});
    const transfer = [result.preview.data.buffer];
    if (result.world) transfer.push(result.world.buffer);
    if (result.wall) transfer.push(result.wall.buffer);
    self.postMessage({type: 'result', result}, transfer);
  } catch (error) {
    self.postMessage({type: 'error', code: typeof error?.code === 'string' ? error.code : 'failed', message: String(error?.message ?? error), ...errorMessageData(error)});
  } finally {
    self.close();
  }
};
