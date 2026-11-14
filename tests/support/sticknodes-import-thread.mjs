// A Stick Nodes import on a thread of its own, as the import worker runs it (tests/sticknodes-import.test.mjs): it reports
// its progress, and the shared flag it was given can be set from the thread that started it while the decode runs.
import {parentPort, workerData} from 'node:worker_threads';
import {importStickNodes} from '../../src/sticknodes/adapter.mjs';

const started = performance.now();
try {
  const result = await importStickNodes(workerData.bytes, {filename: workerData.filename, cancel: workerData.cancel,
    onProgress: ({phase}) => parentPort.postMessage({phase})});
  parentPort.postMessage({done: true, keyframes: result.document.keyframes.length, ms: performance.now() - started});
} catch (error) {
  parentPort.postMessage({error: error.name, ms: performance.now() - started});
}
