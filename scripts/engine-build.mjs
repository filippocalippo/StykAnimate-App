/**
 * Builds the engine's three WebAssembly modules into src/engine/pkg/ (git-ignored):
 *
 *   node scripts/engine-build.mjs            release build (wasm-opt when it is installed; releases require it)
 *   node scripts/engine-build.mjs --dev      iteration build (profile wasm-dev): seconds, for diagnosis, never for a measured result
 *   node scripts/engine-build.mjs --names    release build that keeps the function names, for a CPU profile of the app (the code is the
 *                                            release build's; only the name section is kept)
 *   node scripts/engine-build.mjs --fresh    compiles even when these sources were built before in this clone
 *
 * - The engine (`styk-wasm`, styk_engine.js) uses WebAssembly threads over one shared
 *   memory, which needs the standard library rebuilt with atomics: the pinned nightly
 *   toolchain below, with `rust-src` and the wasm32 target (see docs/engine/wasm.md).
 * - The Pivot codec (`styk-codec-wasm`, styk_codec.js), which src/codec-web-worker.mjs
 *   runs, has no threads: stable Rust with the wasm32 target builds it.
 * - The drawing raster engine (`styk-drawing-wasm`, styk_drawing.js), which every drawing
 *   worker and the brush model load through src/engine/engine-drawing.mjs, has no threads
 *   either (docs/engine/decisions/0017-drawing-raster-engine.md).
 *
 * Both need wasm-bindgen-cli at the version below.
 *
 * Sources that this clone or one of its worktrees has built before are not compiled again: their modules come back from
 * scripts/engine-build-cache.mjs in about a second. CI and release builds (STYK_REQUIRE_WASM_OPT=1) always compile.
 */
import {spawnSync} from 'node:child_process';
import {existsSync, mkdirSync, statSync, writeFileSync, readFileSync, copyFileSync} from 'node:fs';
import {createHash} from 'node:crypto';
import os from 'node:os';
import path from 'node:path';
import {buildKey, restoreBuild, storeBuild} from './engine-build-cache.mjs';

const root = path.resolve(import.meta.dirname, '..');
const engine = path.join(root, 'engine');
const out = path.join(root, 'src/engine/pkg');
export const TOOLCHAIN = 'nightly-2026-09-15';
export const WASM_BINDGEN = '0.2.129';
// The codec and the drawing engine need no atomics: the repository's pinned stable Rust builds them (rust-toolchain.toml).
export const CODEC_TOOLCHAIN = readFileSync(path.join(root, 'rust-toolchain.toml'), 'utf8').match(/^channel = "([^"]+)"/m)[1];
// WebAssembly SIMD (+simd128) is on in all three modules: it is in every browser the editor already needs (Chrome 91,
// Firefox 89, Safari 16.4, the version OffscreenCanvas sets), and the compiler only uses it where IEEE results stay
// exact (docs/engine/threading.md, Build). The codec and drawing modules take it through RUSTFLAGS: they need nothing else.
const SIMD_RUSTFLAGS = ['-C', 'target-feature=+simd128'].join('');
// 2 GiB of address space: every thread shares it, and a shared memory's maximum is fixed when it links.
const MAX_MEMORY = 2147483648;
const dev = process.argv.includes('--dev');
const profile = dev ? 'wasm-dev' : 'wasm';
// The names a profiler shows: wasm-bindgen keeps the name section, and wasm-opt keeps it with `-g`.
const names = dev || process.argv.includes('--names');
const keepNames = dev ? ['--keep-debug'] : names ? [] : ['--remove-name-section', '--remove-producers-section'];
const optNames = names ? ['-g'] : [];
// Worktrees share one target directory through CARGO_TARGET_DIR: build caches are what fills the disk.
const target = process.env.CARGO_TARGET_DIR ? path.resolve(process.env.CARGO_TARGET_DIR) : path.join(engine, 'target');

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {stdio: 'inherit', cwd: engine, ...options});
  if (result.error) throw new Error(`${command}: ${result.error.message}`);
  if (result.status !== 0) process.exit(result.status ?? 1);
}
function has(command, args = ['--version']) {
  const result = spawnSync(command, args, {encoding: 'utf8'});
  return result.status === 0 ? result.stdout.trim() : null;
}

// A release asks for wasm-opt (the engine-build action): it fails here instead of shipping the larger modules silently.
if (!dev && process.env.STYK_REQUIRE_WASM_OPT === '1' && !has('wasm-opt')) throw new Error('wasm-opt is required for this build (STYK_REQUIRE_WASM_OPT=1): install binaryen.');

// What decides the modules' bytes besides the sources. Cargo's own configuration and profile overrides are part of it.
const cargoHome = process.env.CARGO_HOME ?? path.join(os.homedir(), '.cargo');
const cargoConfig = ['config.toml', 'config'].map(name => path.join(cargoHome, name)).filter(existsSync).map(file => readFileSync(file, 'utf8'));
const settings = {profile, names, platform: `${process.platform}-${process.arch}`, toolchain: TOOLCHAIN, codecToolchain: CODEC_TOOLCHAIN, wasmBindgen: WASM_BINDGEN,
  wasmOpt: dev ? null : has('wasm-opt'), cargoConfig, profileOverrides: Object.entries(process.env).filter(([name]) => name.startsWith('CARGO_PROFILE_')).sort()};
const reusable = !process.env.CI && process.env.STYK_REQUIRE_WASM_OPT !== '1';
const key = reusable ? buildKey(root, settings) : null;
if (!process.argv.includes('--fresh') && restoreBuild(root, key, out)) {
  const {sha256} = JSON.parse(readFileSync(path.join(out, 'build-info.json'), 'utf8'));
  console.log(`engine: these sources were built before; reused that build (${sha256.slice(0, 12)}, profile ${profile}). --fresh compiles them again.`);
  process.exit(0);
}

const bindgen = has('wasm-bindgen');
if (!bindgen?.endsWith(WASM_BINDGEN))
  throw new Error(`wasm-bindgen ${WASM_BINDGEN} is required (found ${bindgen ?? 'none'}): cargo install wasm-bindgen-cli --version ${WASM_BINDGEN} --locked`);

const rustflags = ['-C', 'target-feature=+atomics,+bulk-memory,+mutable-globals,+simd128', '-C', 'link-arg=--shared-memory', '-C', 'link-arg=--import-memory',
  '-C', `link-arg=--max-memory=${MAX_MEMORY}`, '-C', 'link-arg=--export=__wasm_init_tls', '-C', 'link-arg=--export=__tls_size',
  '-C', 'link-arg=--export=__tls_align', '-C', 'link-arg=--export=__tls_base'];
run('cargo', [`+${TOOLCHAIN}`, 'build', '--profile', profile, '-p', 'styk-wasm', '--target', 'wasm32-unknown-unknown', '-Z', 'build-std=std,panic_abort'],
  {env: {...process.env, CARGO_ENCODED_RUSTFLAGS: rustflags.join('\x1f'), CARGO_TARGET_DIR: path.join(target, 'wasm-threads')}});

mkdirSync(out, {recursive: true});
const built = path.join(target, 'wasm-threads/wasm32-unknown-unknown', profile, 'styk_wasm.wasm');
run('wasm-bindgen', ['--target', 'web', '--out-dir', out, '--out-name', 'styk_engine', '--no-typescript', ...keepNames, built]);
const wasm = path.join(out, 'styk_engine_bg.wasm');
const before = statSync(wasm).size;
if (!dev && has('wasm-opt')) {
  run('wasm-opt', ['-O3', ...optNames, '--enable-threads', '--enable-bulk-memory', '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-sign-ext', '--enable-simd', '-o', wasm, wasm]);
}

// The codec: no shared memory, no threads. `--experimental-reset-state-function` lets the
// worker replace an instance that trapped (a panic aborts) with a fresh one.
run('cargo', [`+${CODEC_TOOLCHAIN}`, 'build', '--profile', profile, '-p', 'styk-codec-wasm', '-p', 'styk-drawing-wasm', '--target', 'wasm32-unknown-unknown'],
  {env: {...process.env, CARGO_ENCODED_RUSTFLAGS: SIMD_RUSTFLAGS, CARGO_TARGET_DIR: path.join(target, 'wasm-codec')}});
const codecBuilt = path.join(target, 'wasm-codec/wasm32-unknown-unknown', profile, 'styk_codec_wasm.wasm');
run('wasm-bindgen', ['--target', 'web', '--out-dir', out, '--out-name', 'styk_codec', '--no-typescript', '--experimental-reset-state-function',
  ...keepNames, codecBuilt]);
const codecWasm = path.join(out, 'styk_codec_bg.wasm');
const codecBefore = statSync(codecWasm).size;
if (!dev && has('wasm-opt')) {
  run('wasm-opt', ['-O3', ...optNames, '--enable-bulk-memory', '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-sign-ext',
    '--enable-reference-types', '--enable-multivalue', '--enable-simd', '-o', codecWasm, codecWasm]);
}

// The drawing engine: built with the codec (same toolchain and target directory).
const drawingBuilt = path.join(target, 'wasm-codec/wasm32-unknown-unknown', profile, 'styk_drawing_wasm.wasm');
run('wasm-bindgen', ['--target', 'web', '--out-dir', out, '--out-name', 'styk_drawing', '--no-typescript', '--experimental-reset-state-function',
  ...keepNames, drawingBuilt]);
const drawingWasm = path.join(out, 'styk_drawing_bg.wasm');
const drawingBefore = statSync(drawingWasm).size;
if (!dev && has('wasm-opt')) {
  run('wasm-opt', ['-O3', ...optNames, '--enable-bulk-memory', '--enable-mutable-globals', '--enable-nontrapping-float-to-int', '--enable-sign-ext',
    '--enable-reference-types', '--enable-multivalue', '--enable-simd', '-o', drawingWasm, drawingWasm]);
}

const sha256 = (data) => createHash('sha256').update(data).digest('hex');
const bytes = readFileSync(wasm), codecBytes = readFileSync(codecWasm), drawingBytes = readFileSync(drawingWasm);
const info = {profile, toolchain: TOOLCHAIN, wasmBindgen: WASM_BINDGEN, maxMemory: MAX_MEMORY, wasmBytes: bytes.length, wasmBytesBeforeOpt: before,
  jsBytes: statSync(path.join(out, 'styk_engine.js')).size, sha256: sha256(bytes),
  codec: {toolchain: CODEC_TOOLCHAIN, rustc: has('rustc', [`+${CODEC_TOOLCHAIN}`, '--version']), wasmBytes: codecBytes.length,
    wasmBytesBeforeOpt: codecBefore, jsBytes: statSync(path.join(out, 'styk_codec.js')).size, sha256: sha256(codecBytes)},
  drawing: {toolchain: CODEC_TOOLCHAIN, wasmBytes: drawingBytes.length, wasmBytesBeforeOpt: drawingBefore,
    jsBytes: statSync(path.join(out, 'styk_drawing.js')).size, sha256: sha256(drawingBytes)}};
writeFileSync(path.join(out, 'build-info.json'), JSON.stringify(info, null, 2));
// Sources edited while they compiled are not what this key names.
if (key && key === buildKey(root, settings)) storeBuild(root, key, out);
const unoptimized = !dev && !has('wasm-opt') ? ' — wasm-opt not found, module not size-optimized' : '';
console.log(`engine: ${path.relative(root, wasm)} ${(bytes.length / 1024).toFixed(0)} KiB (${info.sha256.slice(0, 12)})${unoptimized}`);
console.log(`codec: ${path.relative(root, codecWasm)} ${(codecBytes.length / 1024).toFixed(0)} KiB (${info.codec.sha256.slice(0, 12)})${unoptimized}`);
console.log(`drawing: ${path.relative(root, drawingWasm)} ${(drawingBytes.length / 1024).toFixed(0)} KiB (${info.drawing.sha256.slice(0, 12)})${unoptimized}`);
