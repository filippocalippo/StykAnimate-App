// The engine build script gives back an earlier build of the same sources instead of compiling them again. A wrong answer here would
// run the app on another engine than its sources, so: every source that reaches the modules changes the key, and only whole, unchanged
// builds come back.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import {buildKey, PACKAGE_FILES, restoreBuild, storeBuild} from '../scripts/engine-build-cache.mjs';

const settings = {profile: 'wasm', toolchain: 'nightly-1'};
const git = (root, ...args) => execFileSync('git', ['-c', 'user.name=test', '-c', 'user.email=test@example.invalid', '-c', 'core.autocrlf=false', ...args], {cwd: root, stdio: 'pipe'});
const write = (root, file, text) => { mkdirSync(path.dirname(path.join(root, file)), {recursive: true}); writeFileSync(path.join(root, file), text); };
const makeBuild = (out, text) => { for (const name of PACKAGE_FILES) write(out, name, `${name} ${text}`); };
const readBuild = out => PACKAGE_FILES.map(name => readFileSync(path.join(out, name), 'utf8'));

/** A clone with an engine of a few files. */
function clone(t) {
  const folder = mkdtempSync(path.join(os.tmpdir(), 'styk-engine-builds-')), root = path.join(folder, 'clone');
  t.after(() => rmSync(folder, {recursive: true, force: true, maxRetries: 5}));
  for (const [file, text] of Object.entries({'engine/Cargo.lock': 'lock', 'engine/crates/styk-eval/src/lib.rs': 'fn a() {}', 'engine/crates/styk-eval/tests/ik.rs': 'test',
    'engine/crates/styk-eval/tests/fixtures/sheet.json': '{}', 'engine/crates/styk-render/src/prim.wgsl': 'shader', 'engine/notes.md': 'notes',
    'rust-toolchain.toml': 'channel', 'scripts/engine-build.mjs': 'build', 'src/app.mjs': 'app', '.gitignore': 'pkg/\nengine/target/\n'})) write(root, file, text);
  git(root, 'init', '-q'); git(root, 'add', '.'); git(root, 'commit', '-q', '-m', 'engine');
  return {folder, root, out: path.join(root, 'pkg')};
}

test('the key follows everything that reaches the modules, and nothing else', t => {
  const {root} = clone(t), first = buildKey(root, settings);
  assert.match(first, /^[0-9a-f]{64}$/);
  const changes = (file, text) => {
    let before = null;
    try { before = readFileSync(path.join(root, file), 'utf8'); } catch { /* a new file */ }
    write(root, file, text);
    const key = buildKey(root, settings);
    if (before === null) rmSync(path.join(root, file)); else write(root, file, before);
    return key !== first;
  };
  // A crate's sources may include a fixture of its tests folder, so fixtures count; test code does not.
  for (const file of ['engine/Cargo.lock', 'engine/crates/styk-eval/src/lib.rs', 'engine/crates/styk-render/src/prim.wgsl', 'engine/crates/styk-eval/tests/fixtures/sheet.json',
    'engine/crates/styk-eval/src/added.rs', 'rust-toolchain.toml', 'scripts/engine-build.mjs']) assert.ok(changes(file, 'changed'), `${file} decides the build`);
  for (const file of ['engine/crates/styk-eval/tests/ik.rs', 'engine/notes.md', 'src/app.mjs', 'engine/target/wasm/styk.wasm']) assert.ok(!changes(file, 'changed'), `${file} does not`);
  assert.equal(buildKey(root, settings), first, 'everything put back');
  rmSync(path.join(root, 'engine/crates/styk-render/src/prim.wgsl'));
  assert.notEqual(buildKey(root, settings), first, 'a deleted source');
  git(root, 'checkout', '--', '.');
  assert.notEqual(buildKey(root, {...settings, toolchain: 'nightly-2'}), first, 'another compiler');
  // What was built before a commit is found after it, here and in a worktree of that commit.
  write(root, 'engine/Cargo.lock', 'second lock');
  write(root, 'engine/crates/styk-eval/src/added.rs', 'fn b() {}');
  const edited = buildKey(root, settings);
  assert.notEqual(edited, first);
  git(root, 'add', '.');
  assert.equal(buildKey(root, settings), edited, 'staged');
  git(root, 'commit', '-q', '-m', 'edit');
  assert.equal(buildKey(root, settings), edited, 'committed');
});

test('a build comes back whole in every worktree of the clone, and a damaged one does not', t => {
  const {folder, root, out} = clone(t), key = buildKey(root, settings), other = path.join(folder, 'worktree');
  assert.equal(restoreBuild(root, key, out), false, 'nothing is stored yet');
  makeBuild(out, 'one');
  const built = readBuild(out);
  storeBuild(root, key, out);
  git(root, 'worktree', 'add', '-q', other);
  assert.equal(buildKey(other, settings), key, 'the same sources in another worktree');
  assert.equal(restoreBuild(other, key, path.join(other, 'pkg')), true);
  assert.deepEqual(readBuild(path.join(other, 'pkg')), built);
  assert.equal(git(root, 'status', '--porcelain').toString(), '', 'the store is no file of the checkout');

  const stored = path.join(root, '.git/styk-engine-builds', key);
  writeFileSync(path.join(stored, 'styk_engine_bg.wasm'), 'half a mod');
  makeBuild(out, 'two');
  const kept = readBuild(out);
  assert.equal(restoreBuild(root, key, out), false, 'a damaged build');
  assert.deepEqual(readBuild(out), kept, 'and what was there stays');
  assert.equal(restoreBuild(root, null, out), false, 'sources without a key');
});

test('the store keeps the builds used last', t => {
  const {root, out} = clone(t), keys = Array.from({length: 11}, (_, at) => String(at).padStart(64, '0'));
  makeBuild(out, 'one');
  for (const key of keys.slice(0, 8)) storeBuild(root, key, out);
  assert.equal(restoreBuild(root, keys[0], out), true, 'the oldest, used again');
  for (const key of keys.slice(8)) storeBuild(root, key, out);
  const left = readdirSync(path.join(root, '.git/styk-engine-builds')).sort();
  assert.equal(left.length, 8);
  assert.ok(left.includes(keys[0]) && left.includes(keys[10]) && !left.includes(keys[1]));
});
