/**
 * The syntax pass of `npm run check`: parses every file the way Node would load it, without running any of it.
 *
 * `node --check` takes one file, and starting a process for each of 1,400 files was nearly all the time the checks
 * took. A few threads parse them all here with the same V8 parser. A file they refuse is given to `node --check`,
 * whose answer and message are the ones reported.
 */
import {execFile} from 'node:child_process';
import {readFile} from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import vm from 'node:vm';
import {isMainThread, parentPort, Worker, workerData} from 'node:worker_threads';

const CJS_NAMES = ['exports', 'require', 'module', '__filename', '__dirname'];

/** Whether `source` parses: `.cjs` as the body of a CommonJS module, everything else as an ES module (package.json says `type: module`). */
function parses(source, file) {
  try {
    if (file.endsWith('.cjs')) vm.compileFunction(source, CJS_NAMES, {filename: file});
    else new vm.SourceTextModule(source, {identifier: file});
    return true;
  } catch { return false; }
}

/** What `node --check` says about one file: its message, or null when the file is fine. */
const nodeCheck = (root, file) => new Promise(resolve => {
  execFile(process.execPath, ['--check', file], {cwd: root, encoding: 'utf8', windowsHide: true}, (error, _stdout, stderr) => {
    resolve(error ? stderr || error.message || `${file}: check failed.` : null);
  });
});

/** The files of one thread that do not parse. */
const refusedBy = (root, files) => new Promise((resolve, reject) => {
  // Parsing a module without running it is `vm.SourceTextModule`, which Node keeps behind this flag.
  const worker = new Worker(new URL(import.meta.url), {workerData: {root, files}, execArgv: ['--experimental-vm-modules', '--no-warnings']});
  worker.once('message', resolve);
  worker.once('error', reject);
  worker.once('exit', code => reject(new Error(`The syntax check stopped with code ${code}.`)));
});

/**
 * Checks `files` (paths relative to `root`).
 * @returns {Promise<string[]>} one message per file with a syntax error, in the order of `files`
 */
export async function checkSyntax(root, files, threads = Math.min(os.availableParallelism(), 6)) {
  const shares = Array.from({length: Math.min(threads, files.length)}, (_, share) => files.filter((_file, at) => at % threads === share));
  const refused = new Set((await Promise.all(shares.map(share => refusedBy(root, share)))).flat());
  const messages = await Promise.all(files.filter(file => refused.has(file)).map(file => nodeCheck(root, file)));
  return messages.filter(message => message !== null);
}

if (!isMainThread && workerData?.files) {
  const {root, files} = workerData;
  const parsed = await Promise.all(files.map(async file => parses(await readFile(path.join(root, file), 'utf8'), file)));
  parentPort.postMessage(files.filter((_file, at) => !parsed[at]));
}
