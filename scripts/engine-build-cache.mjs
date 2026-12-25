/**
 * Earlier engine builds, kept so that sources which were compiled before are not compiled again.
 *
 * A build of the WebAssembly modules takes minutes, and a new worktree or a branch switched back and forth asks for
 * bytes this clone has already made. Each build is stored under a key of everything that decides its bytes; the same
 * key gets the same files back. The store is in the clone's Git folder, so its worktrees share it, it is never
 * committed, and it goes away with the clone. It keeps the few builds used last.
 *
 * Releases do not read it: scripts/engine-build.mjs compiles whenever it runs in CI or must use wasm-opt.
 */
import {execFileSync} from 'node:child_process';
import {createHash, randomUUID} from 'node:crypto';
import {copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, utimesSync, writeFileSync} from 'node:fs';
import path from 'node:path';

/** What a build leaves in src/engine/pkg/ (scripts/engine-verify-pkg.mjs requires them all). */
export const PACKAGE_FILES = ['styk_engine.js', 'styk_engine_bg.wasm', 'styk_codec.js', 'styk_codec_bg.wasm', 'styk_drawing.js', 'styk_drawing_bg.wasm', 'build-info.json'];
/** About 15 MB each. */
const KEPT = 8;
const MANIFEST = 'sha256.json';

const sha256 = data => createHash('sha256').update(data).digest('hex');
const git = (root, args, input = '') => execFileSync('git', args, {cwd: root, input, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true});

/** Paths whose content can reach the modules. A crate's sources may include a file of its tests folder, so only test code is left out there. */
const SOURCES = ['engine', 'rust-toolchain.toml', 'scripts/engine-build.mjs'];
const reachesTheModules = file => !/\.(md|tsv)$/.test(file) && !/^engine\/(crates\/[^/]+\/)?tests\/.*\.rs$/.test(file) && !/^engine\/(viewer|licenses|tools)\//.test(file);

/**
 * The key of a build of the sources as they are on disk, or null outside a Git checkout (nothing is reused then).
 * @param {string} root the checkout
 * @param {object} settings everything else that decides the bytes: the profile, the tools' versions, the flags
 */
export function buildKey(root, settings) {
  try {
    // Git has the hash of every committed file; only what differs from the index is read, and hashed the same way, so a build made
    // before a commit is found after it.
    const files = new Map();
    for (const line of git(root, ['ls-files', '-s', '-z', '--', ...SOURCES]).split('\0').filter(Boolean)) {
      const [entry, file] = line.split('\t');
      files.set(file, entry.split(' ')[1]);
    }
    const differ = git(root, ['ls-files', '--modified', '--deleted', '--others', '--exclude-standard', '-z', '--', ...SOURCES]).split('\0').filter(Boolean);
    const there = [...new Set(differ)].filter(file => existsSync(path.join(root, file)));
    for (const file of differ) files.delete(file);
    const hashes = there.length ? git(root, ['hash-object', '--no-filters', '--stdin-paths'], there.join('\n') + '\n').trim().split('\n') : [];
    if (hashes.length !== there.length) return null;
    for (const [at, file] of there.entries()) files.set(file, hashes[at].trim());
    const sources = [...files].filter(([file]) => reachesTheModules(file)).sort(([a], [b]) => (a < b ? -1 : 1));
    return sha256(JSON.stringify([settings, sources]));
  } catch { return null; }
}

const storeOf = root => path.resolve(root, git(root, ['rev-parse', '--git-common-dir']).trim(), 'styk-engine-builds');

/** Puts the build stored under `key` into `out`. False when there is none, or when a stored file is not what was stored. */
export function restoreBuild(root, key, out) {
  if (!key) return false;
  const stored = path.join(storeOf(root), key);
  try {
    const sums = JSON.parse(readFileSync(path.join(stored, MANIFEST), 'utf8'));
    if (!PACKAGE_FILES.every(name => sums[name] === sha256(readFileSync(path.join(stored, name))))) throw new Error('damaged');
    mkdirSync(out, {recursive: true});
    for (const name of PACKAGE_FILES) copyFileSync(path.join(stored, name), path.join(out, name));
    const now = new Date();
    utimesSync(stored, now, now);
    return true;
  } catch {
    rmSync(stored, {recursive: true, force: true});
    return false;
  }
}

/** Stores the build in `out` under `key` and drops the ones used longest ago. A store that cannot be written costs the next build its time, nothing else. */
export function storeBuild(root, key, out) {
  if (!key) return;
  try {
    const store = storeOf(root), stored = path.join(store, key), partial = path.join(store, `partial-${randomUUID()}`);
    mkdirSync(partial, {recursive: true});
    try {
      const sums = {};
      for (const name of PACKAGE_FILES) {
        copyFileSync(path.join(out, name), path.join(partial, name));
        sums[name] = sha256(readFileSync(path.join(partial, name)));
      }
      writeFileSync(path.join(partial, MANIFEST), JSON.stringify(sums, null, 2));
      rmSync(stored, {recursive: true, force: true});
      // Renamed when complete: another worktree never sees half a build.
      renameSync(partial, stored);
    } finally { rmSync(partial, {recursive: true, force: true}); }
    const builds = readdirSync(store).filter(name => !name.startsWith('partial-')).map(name => ({name, used: statSync(path.join(store, name)).mtimeMs}));
    for (const {name} of builds.sort((a, b) => b.used - a.used).slice(KEPT)) rmSync(path.join(store, name), {recursive: true, force: true});
  } catch (error) { console.warn(`The engine build was not kept for reuse: ${error.message}`); }
}
