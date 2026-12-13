/**
 * The StykAnimate engine (docs/ARCHITECTURE.md): the one module that loads the
 * WebAssembly engine and its worker threads. Nothing else imports `./pkg/`.
 *
 * The engine is one WebAssembly module instantiated once per thread over one
 * shared memory. This thread holds the handle and draws; the workers prepare
 * frames and decode files and images. Shared memory needs a cross-origin
 * isolated page (COOP/COEP headers); without it the engine still runs, doing
 * its background work here between frames.
 */
import init, {EditSession, EngineHandle, Stage, api_version} from './pkg/styk_engine.js';
import {declaredMemoryPages, declaredMemoryPagesFromStream} from './engine-memory.mjs';
import {traceBegin, traceComplete, traceEnd, tracing, tuned} from '../trace.mjs';
import {capturePanics, enginePanicked} from './engine-panic.mjs';

/** The command/query API this loader was written for. */
const API_VERSION = 1;
/** Each worker's stack: evaluation recurses through nested movieclips. */
const WORKER_STACK_BYTES = 2 * 1024 * 1024;

/** The preparation threads a launch starts; `grow()` starts the rest when the first document, playback or export needs them. */
const LAUNCH_WORKERS = 2;

/** How many preparation threads a device gets: its cores minus the interface thread, at most eight. */
function defaultWorkerCount(cores = globalThis.navigator?.hardwareConcurrency || 4) {
  return Math.max(1, Math.min(8, cores - 1));
}

let loading = null;

let adapterInfo = null;
/**
 * Records the promise of the description (vendor, architecture, device) of the adapter the page asked for as it started
 * (engine-start.mjs, engine-adapter.mjs): the stage names its adapter from it instead of asking the browser again, which
 * took over half a second on a first launch.
 */
export function expectAdapterInfo(promise) { adapterInfo = promise; }

/** That promise (it resolves to the description, or null where there is none), or null when the page did not ask. */
export const expectedAdapterInfo = () => adapterInfo;

/**
 * Loads the engine once per page.
 * @param {{workers?: number, deviceMemory?: number, stage?: Promise<HTMLCanvasElement|null>}} [options] `stage`: the scene canvas (when it settles),
 *   whose stage starts as soon as both it and the module are ready (before the engine's threads have joined), for `createStage` to take
 *   (engine-start.mjs). A canvas whose stage was taken already is left alone.
 * @returns {Promise<{handle: EngineHandle, workers: number, threaded: boolean, createStage(canvas: HTMLCanvasElement): Promise<Stage>,
 *   open(bytes: Uint8Array, extension: string, name: string): Promise<object>, whenProgress(seen?: number, timeoutMs?: number): Promise<void>, progressSeen(): number, destroy(): void}>}
 */
export function loadEngine(options = {}) {
  return loading ??= load(options).catch(error => { loading = null; throw error; });
}

/** WebAssembly pages (64 KiB) the engine's shared memory may grow to: 2 GiB, then smaller. */
const MEMORY_MAXIMA = [32768, 16384, 8192];

/**
 * The engine's shared memory. Its maximum is reserved when it is created and can
 * never change (docs/engine/decisions/0014-shared-memory-maximum.md): a device that
 * cannot reserve 2 GiB of address space (mobile WebKit is the risk) gets the largest
 * maximum it accepts.
 * It starts at `initial` pages, the size the module declares (`declaredMemoryPages`):
 * a smaller memory does not link, and the size changes with the module's static data.
 */
function createEngineMemory(initial, maxima = MEMORY_MAXIMA) {
  let failure;
  for (const maximum of maxima) {
    try { return Object.assign(new WebAssembly.Memory({initial, maximum, shared: true}), {maximumBytes: maximum * 65536}); }
    catch (error) { failure = error; }
  }
  throw new Error(`The engine could not reserve its memory: ${failure?.message ?? failure}`);
}

/** The existing progress wait owner. A timeout rechecks readiness, never changes
 * the counter. Interface waits are finite and at most the default 250 ms. */
export function waitForEngineProgress(progress, threaded, seen, timeoutMs = 250) {
  const timeout = Number.isFinite(timeoutMs) ? Math.max(0, Math.min(250, timeoutMs)) : 250;
  if (Atomics.load(progress, 0) !== seen || timeout === 0) return Promise.resolve();
  if (threaded && typeof Atomics.waitAsync === 'function') {
    const waiting = Atomics.waitAsync(progress, 0, seen, timeout);
    return waiting.async ? waiting.value.then(() => {}) : Promise.resolve();
  }
  const deadline = performance.now() + timeout;
  return new Promise(resolve => {
    const check = () => {
      const remaining = deadline - performance.now();
      if (Atomics.load(progress, 0) !== seen || remaining <= 0) resolve();
      else setTimeout(check, Math.min(4, remaining));
    };
    setTimeout(check, Math.min(4, timeout));
  });
}

/** Live parameters' ranges (src/trace.mjs `tuned`): constants, so reading a parameter allocates nothing. */
const WORKERS_SPEC = Object.freeze({min: 0, max: 16, description: 'Preparation threads (applies when the app reloads; 0 runs without workers)'});
const ATLAS_PAGES_SPEC = Object.freeze({min: 0, max: 64, description: 'Sprite layout pages kept in the texture (documents opened from now on; 0: the default)'});
const MEMORY_MAXIMUM_SPEC = Object.freeze({min: 0, max: 2048, description: 'The most the engine memory may reserve, in MiB: 512, 1024 or 2048, as a device with little address space gets (applies when the app reloads; 0: the largest the device accepts)'});

async function load({workers = tuned('engine.workers', defaultWorkerCount(), WORKERS_SPEC),
  deviceMemory = globalThis.navigator?.deviceMemory, stage = null} = {}) {
  const span = traceBegin('engine load');
  // A panic on this thread, or one a worker forwards, reaches statistics as an engine problem (docs/STATISTICS.md).
  capturePanics();
  const source = new URL('./pkg/styk_engine_bg.wasm', import.meta.url);
  const {module, pages} = await compile(source);
  // A profiling run can hold the memory to what a small device reserves; the shipping build always asks for the largest.
  const most = tuned('engine.memoryMaximumMiB', 0, MEMORY_MAXIMUM_SPEC) * 16;
  const reserved = createEngineMemory(pages, most > 0 && MEMORY_MAXIMA.some(maximum => maximum <= most) ? MEMORY_MAXIMA.filter(maximum => maximum <= most) : MEMORY_MAXIMA);
  const wasm = await init({module_or_path: module, memory: reserved});
  if (api_version() !== API_VERSION) throw new Error(`The engine module has API ${api_version()}, this page expects ${API_VERSION}. Reload the page.`);
  const memory = wasm.memory;
  // Caches are budgeted by device memory; a memory that could reserve 1 GiB or less budgets like a 2 GiB device.
  const budget = reserved.maximumBytes <= 2 ** 30 ? Math.min(deviceMemory ?? 2, 2) : deviceMemory;
  const handle = new EngineHandle(budget ?? undefined, reserved.maximumBytes);
  // Threads need the memory to be shareable with workers, which a page that is not cross-origin isolated cannot do.
  const threaded = workers > 0 && globalThis.crossOriginIsolated !== false && typeof Worker === 'function';
  const pool = [];
  /** Starts one more preparation thread; resolves when it has joined the engine. */
  const spawn = () => new Promise((resolve, reject) => {
    const worker = new Worker(new URL('./engine-worker.mjs', import.meta.url), {type: 'module', name: 'styk-engine'});
    let ready = false;
    // A worker's first message says it joined; a later one is a panic it caught before it traps.
    worker.onmessage = ({data}) => { if (data?.panic) { enginePanicked(data.panic); return; } ready = true; resolve(); };
    // A thread that traps cannot say so itself: the engine is told, and what waits for a job on it (a save) gives up.
    worker.onerror = event => { if (ready) handle.worker_lost(); else reject(new Error(`An engine worker failed to start: ${event.message}`)); };
    worker.postMessage({module, memory, address: handle.address(), stack: WORKER_STACK_BYTES});
    pool.push(worker);
  });
  // The sprite pages a document's pictures keep resident; 0 leaves the engine's own default.
  const atlasPages = tuned('engine.atlasPages', 0, ATLAS_PAGES_SPEC);
  if (atlasPages > 0) handle.set_atlas_pages(atlasPages);
  const stages = stageHandoff(canvas => {
    const started = performance.now(), created = Stage.create(canvas, handle);
    created.then(() => traceComplete('stage create', started, performance.now() - started, null, 'engine start'), () => {});
    return created;
  });
  // The stage needs the engine's handle, not its threads: its graphics device is asked for while they start.
  const preparing = stage ? Promise.resolve(stage).then(canvas => { if (canvas) stages.prepare(canvas); return canvas; }, () => null) : null;
  try {
    const joining = performance.now();
    if (threaded) await Promise.all(Array.from({length: Math.min(workers, LAUNCH_WORKERS)}, spawn));
    traceComplete('engine threads join', joining, performance.now() - joining, null, 'engine start');
  } catch (error) {
    // This engine is given up (the application's call loads another): the stage it started is nobody's.
    preparing?.then(canvas => canvas && stages.release(canvas));
    throw error;
  }
  if (span !== 0) traceEnd(span, tracing ? {workers, threaded} : undefined);
  let growing = null, stopped = false;
  const progress = new Int32Array(memory.buffer, handle.progress_address(), 1);
  let pumping = false;
  /** Without workers, background work runs here in slices that leave the frame its time. */
  const pump = () => {
    if (threaded || pumping) return;
    pumping = true;
    const slice = () => {
      const started = performance.now();
      let more = true;
      while (more && performance.now() - started < 6) more = handle.step();
      if (more) setTimeout(slice, 0); else pumping = false;
    };
    setTimeout(slice, 0);
  };
  /** The progress counter now: read it before checking for a result, then wait with it. */
  const progressSeen = () => Atomics.load(progress, 0);
  /**
   * Resolves when background work has finished something since the counter read `seen`
   * (by default, since the call). Pass a value read before checking for a result, or work
   * finishing in between is only noticed at the timeout (default 250 ms).
   * A shorter timeout also retries Busy admission when no progress was published.
   */
  const whenProgress = (seen = progressSeen(), timeoutMs = 250) => {
    pump();
    return waitForEngineProgress(progress, threaded, seen, timeoutMs);
  };
  return {
    handle, get workers() { return pool.length; }, threaded, pump, whenProgress, progressSeen,
    /**
     * Starts the preparation threads a launch left unstarted (once): a document is about to open, play or export.
     * Work already queued runs on the threads there are until the others join; a thread that cannot start leaves the pool as it is.
     */
    grow() {
      return growing ??= Promise.all(Array.from({length: threaded && !stopped ? workers - pool.length : 0}, spawn))
        .then(() => {}, error => console.warn(error.message));
    },
    /**
     * What another thread needs to join the engine (the export worker, engine-export.mjs):
     * the compiled module, the shared memory, a worker's stack size and the address of
     * the progress counter. Call `handle.address()` for the engine itself, once per thread.
     */
    join: {module, memory, stack: WORKER_STACK_BYTES, progress: handle.progress_address()},
    /** The generated classes whose methods are this thread's calls into the engine: the developer tools meter them (src/devtools/boundary.mjs). */
    boundary: {EditSession, EngineHandle, Stage},
    /** The engine's memory now, and the most it may grow to (chosen by createEngineMemory). */
    get memoryBytes() { return memory.buffer.byteLength; },
    memoryMaximumBytes: reserved.maximumBytes,
    /** Where the memory is: linear memory, bytes the allocator handed out, and what the engine holds of it. */
    memory: () => JSON.parse(handle.memory()),
    /** The stage over `canvas`: the one the load started ahead of its owner (the `stage` option), else a new one. */
    createStage: (canvas, {preferWebGL = false} = {}) => preferWebGL ? Stage.create_webgl(canvas, handle) : stages.take(canvas),
    /** A CPU-only stage backed by `styk-raster` on worker threads, used when neither WebGPU nor WebGL2 is available. */
    createCpuStage: canvas => Stage.create_cpu(canvas?.width || 1, canvas?.height || 1, handle),
    /** An edit session on the document `json` exactly as the editor holds it (D19). */
    editSession: (json, state, revision) => EditSession.from_document(json, state, revision),
    destroy() {
      stopped = true;
      handle.stop();
      for (const worker of pool) worker.terminate();
      loading = null;
    },
  };
}

/**
 * Stages started ahead of their owner: `prepare(canvas)` starts the stage over a canvas, and `take(canvas)` hands that stage
 * over once (starting one when none was prepared), so a canvas never gets two.
 */
export function stageHandoff(start) {
  const prepared = new WeakMap(), taken = new WeakSet();
  return {
    prepare(canvas) {
      // A canvas keeps one context: once its owner has a stage over it, nothing else starts one.
      if (prepared.has(canvas) || taken.has(canvas)) return;
      const stage = start(canvas);
      // The owner that takes the stage reports its failure; until then it is not an unhandled rejection.
      stage.catch(() => {});
      prepared.set(canvas, stage);
    },
    take(canvas) {
      const stage = prepared.get(canvas);
      prepared.delete(canvas);
      taken.add(canvas);
      return stage ?? start(canvas);
    },
    /** Frees the stage prepared over `canvas` that nobody took (its engine was given up). */
    release(canvas) {
      const stage = prepared.get(canvas);
      prepared.delete(canvas);
      stage?.then(started => started.free?.(), () => {});
    },
  };
}

/** The compiled module and the pages of memory it declares. */
async function compile(source) {
  // Node (unit tests) reads the file; browsers compile while downloading.
  if (source.protocol === 'file:') {
    const {readFile} = await import('node:fs/promises');
    const bytes = await readFile(source);
    return {module: await WebAssembly.compile(bytes), pages: declaredMemoryPages(bytes)};
  }
  const response = await fetch(source, {credentials: 'same-origin'});
  // Read only the tiny leading import section from a cloned stream (cancelled immediately once
  // found) instead of buffering a full multi-megabyte duplicate ArrayBuffer on startup.
  if (response.body && typeof WebAssembly.compileStreaming === 'function') {
    const pagesPromise = declaredMemoryPagesFromStream(response.clone().body);
    pagesPromise.catch(() => {});
    try {
      const [module, pages] = await Promise.all([WebAssembly.compileStreaming(response), pagesPromise]);
      return {module, pages};
    } catch {
      const fallback = await fetch(source, {credentials: 'same-origin'});
      const buf = await fallback.arrayBuffer();
      return {module: await WebAssembly.compile(buf), pages: declaredMemoryPages(buf)};
    }
  }
  const buf = await response.arrayBuffer();
  return {module: await WebAssembly.compile(buf), pages: declaredMemoryPages(buf)};
}
