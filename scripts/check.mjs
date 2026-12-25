import { readFileSync } from 'node:fs';
import { readdir } from 'node:fs/promises';
import { execFile } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkSyntax } from './check-syntax.mjs';

const appRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const sources = [];
async function discover(directory) {
  let entries;
  try { entries = await readdir(path.join(appRoot, directory), { withFileTypes: true }); }
  catch (error) { if (error.code === 'ENOENT') return; throw error; }
  for (const entry of entries) {
    const relative = path.join(directory, entry.name);
    if (entry.isDirectory()) await discover(relative);
    else if (/\.(mjs|cjs|js)$/.test(entry.name)) sources.push(relative);
  }
}
for (const directory of ['src', 'desktop', 'scripts', 'tests', 'perf']) await discover(directory);
/** Runs another check of scripts/ in a process of its own; resolves to its exit status and what it printed. */
const run = (script, ...args) => new Promise((resolve) => {
  execFile(process.execPath, [script, ...args], { cwd: appRoot, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024 }, (error, stdout, stderr) => {
    resolve({ status: error ? 1 : 0, stdout, stderr: stderr || (error && !stdout ? `${error.message}\n` : '') });
  });
});
// None of them needs another's result: they run at the same time and are reported in this order.
const [errors, css, locales, inventory] = await Promise.all([
  checkSyntax(appRoot, sources),
  // Stylesheet lint (layers, tokens, specificity) and its legacy ratchet: scripts/check-css.mjs.
  run('scripts/check-css.mjs'),
  run('scripts/build-locales.mjs', '--check'),
  // Every source module has a row in engine/inventory.tsv (scripts/engine-inventory.mjs): only its problems are printed here.
  run('scripts/engine-inventory.mjs'),
]);
const failures = errors.length;
for (const error of errors) console.error(error);
console.log(`${sources.length} JavaScript files checked; ${failures} syntax errors.`);
for (const { stdout, stderr } of [css, locales]) { process.stdout.write(stdout); process.stderr.write(stderr); }
if (inventory.status !== 0) process.stderr.write(`${inventory.stdout}${inventory.stderr}`);
else console.log('Engine inventory: every source module has a row.');
// src/app.mjs wires the application together and has grown far past what one module should hold. It may shrink, not grow:
// a feature goes in a module of its own that app.mjs calls, and this number goes down when code moves out.
const APP_MODULE_LINES = 5900;
const appLines = readFileSync(path.join(appRoot, 'src/app.mjs'), 'utf8').split('\n').length;
const appGrew = appLines > APP_MODULE_LINES;
if (appGrew) console.error(`src/app.mjs has ${appLines} lines; its limit is ${APP_MODULE_LINES}. Put the new code in its own module (see AGENTS.md) instead of raising the limit.`);
process.exitCode = failures || css.status !== 0 || locales.status !== 0 || inventory.status !== 0 || appGrew ? 1 : 0;
