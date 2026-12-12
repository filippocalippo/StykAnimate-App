/**
 * The stage: the editing canvas, drawn by the engine alone (docs/engine/rendering.md).
 *
 * `createStage` gives the page one stage object over the engine's `Stage` (styk-wasm): the engine
 * draws into the page's scene canvas, edit frames and playback frames alike, and nothing else
 * draws a frame. A frame it cannot draw yet (the document is committing, a camera follow awaits
 * its worker, the surface was just resized) leaves the previous picture and is drawn again when
 * it can be; a frame it refuses leaves the previous picture too, with the reason reported once
 * (`engine-failure.mjs`), and the document's next revision is tried afresh.
 *
 * The frame on show is the session's, inside a movieclip too: the engine evaluates it and draws it
 * (`Stage::edit_session`), nothing crosses from the interface. One frame is the interface's own and crosses as
 * poses (only the objects whose geometry the editor rebuilt since the last frame): the first stroke on a blank
 * exposure, whose new cel the session does not hold yet. The onion skins are the session's as well.
 */
import {loadEngine, expectedAdapterInfo} from './engine.mjs';
import {traceBegin, traceComplete, traceEnd, tracing, tuned} from '../trace.mjs';
import {holdsRevision} from './engine-open.mjs';
import {engineTicket} from './engine-playback.mjs';
import {failEngine, engineRefusal} from './engine-failure.mjs';
import {drawingResourcesFor} from '../drawing-resources.mjs';
import {LiveCels} from './engine-live-cels.mjs';
import {EngineCameraMonitor} from './engine-previews.mjs';
import {viewportBackingSize} from '../preview-quality.mjs';
import {setCanvasSize} from '../ui/dom-write.mjs';
import {createProcessorStage} from './engine-stage-processor.mjs';
import {messageError} from '../localized-error.mjs';

/**
 * The live parameter that overrides how the stage shades its primitives (src/trace.mjs `tuned`): -1 as the device chose
 * (the simpler fragment shaders on a software rasterizer, docs/engine/rendering.md), 0 the general shader, 1 the simpler ones.
 */
const SHADING_SPEC = Object.freeze({min: -1, max: 1, description: 'Fragment shaders of the stage by run of primitives: 1 on, 0 off, -1 as the device chose (on without a graphics card)'});
/** The live parameter that chooses who draws the stage's frames: 1 the processor renderer on the engine's workers, 0 the graphics device, -1 as the device chose (the workers on a software rasterizer). */
const PROCESSOR_SPEC = Object.freeze({min: -1, max: 1, description: 'Stage frames drawn on the engine\'s workers by the processor renderer: 1 on, 0 off (the graphics device), -1 as the device chose (on without a graphics card)'});

/** The engine side of the stage, shared by every stage the app creates (it survives the loss of a canvas or device). */
let shared = null;

/** What belongs to one `Stage` (one canvas and device): a new stage starts without any of it. */
const perStage = () => ({
  /** Geometry groups the engine last received, by slot: an unchanged group is not sent again; and the frame they came in. */
  groups: [], count: -1, fields: null, frameSent: false, posedFrame: null,
  /** The drawing cels the engine holds live: strokes drawn before they are published. */
  live: null,
  /** Counts the frames drawn: a wait for pictures ends when another frame is drawn. */
  pictureWait: 0,
  /** Frames in a row the engine did not yet hold the editor's revision for. */
  waiting: 0,
  /** The session of the edit frame drawn last, told when the frame stays on show (`EditSession.rest`). */
  restSession: null,
  monitor: undefined, monitorCanvas: null, workerMonitor: null,
  thumbnails: undefined, thumbnailCanvas: null,
});

async function engineSide(load) {
  if (shared) return shared;
  const engine = await load();
  return shared = {engine, stage: null, frameReport: null, failed: null, failure: null, lastRefusal: null,
    /** The drawing cel a first stroke is about to create that the engine holds in its document (`draft`): outlives a stage. */
    draft: null,
    stats: {frames: 0, objectsSent: 0, lastSendMs: 0, lastDrawMs: 0, pictureRedraws: 0, retries: 0}, ...perStage()};
}

/**
 * Whether a GPU canvas's picture reaches the page: the engine cleared it to opaque magenta
 * (`probe` in styk-wasm/src/views.rs) in this task. Some setups present nothing from a WebGPU
 * canvas (Xvfb without ANGLE on Vulkan); a second canvas on the device is not used there.
 */
function probed(canvas) {
  const sample = new OffscreenCanvas(1, 1), context = sample.getContext('2d', {willReadFrequently: true});
  context.drawImage(canvas, 0, 0, 1, 1, 0, 0, 1, 1);
  const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
  return r > 200 && g < 60 && b > 200 && a > 200;
}

const STRIP = new Set(['runtime_segments']);
/** How long a thumbnail waits for its frame and pictures before it is given up. */
const THUMBNAIL_WAIT_MS = 60000;
/** How long a frame shown while its pictures decode waits for the engine's workers to finish one. */
const PICTURE_WAIT_MS = 60000;
/** How long an edit frame stays on show before what a pick of it needs is worked out on a worker (`Stage::prepare_pick`): not while frames follow
 * each other (a drag, a scrub), and before a pointer comes back to the stage. Then too the session and the stage let go of the frame before
 * it, which they keep while frames follow each other to build and encode the next one over (`Stage::rest`, `EditSession.rest`). */
const PICK_PREPARE_MS = 60;
/** How often the device is asked whether it was lost (a page that draws nothing would not notice). */
const DEVICE_POLL_MS = 1000;
/** A pose as JSON, without derived caches. */
const poseJSON = object => JSON.stringify(object, (key, value) => STRIP.has(key) ? undefined : value);

/**
 * A frame was just drawn by `side.stage`: when it lacks pictures still on their way
 * (`Stage::pictures_pending`: drawing cels and images decode on the engine's workers and each
 * frame uploads a slice of them), `redraw` is called once they can be shown: on the next
 * microtask for pictures already decoded, else when the engine's progress counter (read as
 * `seen` before drawing) advances. One wait at a time per stage side, dropped when another frame
 * is drawn; waiting is `Atomics.waitAsync` (D7), and a wait that times out with nothing finished
 * waits again without drawing, for at most `PICTURE_WAIT_MS`.
 */
export function waitForPictures(side, seen, redraw) {
  const token = ++side.pictureWait, pending = side.stage.pictures_pending();
  if (!pending) return;
  const again = () => { side.stats.pictureRedraws++; redraw(); };
  if (pending === 1) { queueMicrotask(again); return; }
  const started = performance.now();
  const wait = () => side.engine.whenProgress(seen).then(() => {
    if (token !== side.pictureWait) return;
    if (side.engine.progressSeen() !== seen) again();
    else if (performance.now() - started < PICTURE_WAIT_MS) wait();
  });
  wait();
}

/** How long a stage that draws nothing waits before it takes in the document's remaining pictures. */
const IDLE_UPLOAD_MS = 50;
/** The pause between two slices of pictures taken in while idle. */
const UPLOAD_SLICE_MS = 16;

/**
 * A frame was just drawn: the document's other pictures (the frame shown does not need them) are decoded and
 * uploaded a slice at a time while the stage is idle (`Stage::upload_pictures`), so the engine never holds the
 * decoded pixels of a whole document and decodes the next ones as these go (D7: slices, no waiting). Drawing
 * another frame ends the loop (the frame takes its slice itself); `schedule(callback, ms)` is the timer.
 */
export function uploadRemainingPictures(side, schedule = setTimeout) {
  const token = side.pictureWait, stage = side.stage;
  if (typeof stage?.upload_pictures !== 'function' || stage.pictures_pending()) return;
  const step = () => {
    if (token !== side.pictureWait || side.stage !== stage) return;
    const left = stage.upload_pictures();
    if (left === 1) schedule(step, UPLOAD_SLICE_MS);
    else if (left === 2) side.engine.whenProgress(side.engine.progressSeen()).then(step);
  };
  schedule(step, IDLE_UPLOAD_MS);
}

/** How long a stage's start is waited for before it is started again over a new canvas, and how many times it is started again. */
const STAGE_START_MS = 20000, STAGE_RESTARTS = 2;

/**
 * Starts the page's stage and does not give up at the first start that fails or never settles: the browser's graphics
 * process can fail while the device is being made (machines without a GPU, several editors in one browser), and the
 * request it was answering then never comes back, while a new request is served by the process the browser starts
 * again. A canvas keeps the context type it was first asked for, so each new start gets a new canvas (`replace()`
 * returns it). The last start is waited for without a limit and its failure is the one reported.
 * @param {(canvas: HTMLCanvasElement) => Promise<object>} start starts a stage over a canvas (`createStage`)
 * @param {HTMLCanvasElement} canvas the scene canvas
 * @param {{replace(): HTMLCanvasElement, waitMs?: number, restarts?: number, warn?(message: string): void}} options
 */
let startAttempt = null;

export async function startStage(start, canvas, {replace, waitMs = STAGE_START_MS, restarts = STAGE_RESTARTS, warn = message => console.warn(message)}) {
  for (let attempt = 0; ; attempt++) {
    startAttempt = {attempt, final: attempt >= restarts};
    const started = start(canvas);
    startAttempt = null;
    if (attempt >= restarts) return started;
    let timer;
    const stalled = new Promise(resolve => { timer = setTimeout(resolve, waitMs, startStage); });
    try {
      const stage = await Promise.race([started, stalled]);
      if (stage !== startStage) return stage;
      warn(`The stage did not start in ${waitMs} ms; starting it again.`);
      // The start left behind installs nothing should it ever finish: its canvas has left the page (createStage).
      started.catch(() => {});
    } catch (error) {
      warn(`The stage could not start (${error?.message ?? error}); starting it again.`);
    } finally { clearTimeout(timer); }
    canvas = replace();
  }
}

/** How long the stage's start waits for the browser's description of its adapter before using the engine's name of it. */
const ADAPTER_NAME_MS = 1500;

/**
 * What the status line calls the graphics adapter: the browser's own description of it
 * (vendor, architecture, device) where the stage draws with WebGPU, else the name the engine got from the backend.
 */
async function adapterName(stage, waitMs = ADAPTER_NAME_MS) {
  // A WebGL2 stage is not on a WebGPU adapter: WebGPU's description would name another device, and where WebGPU was
  // refused the browser takes as long to say it has no adapter as it takes to give one, which the start waited for.
  if (!stage.backend().startsWith('BrowserWebGpu')) return stage.backend().split(' · ')[1] ?? '';
  try {
    // The name is a label: the stage exists by now, and a browser whose graphics process never answers the question
    // (seen on machines without a GPU, a later page of one browser) must not keep the editor from starting.
    const described = (async () => (await expectedAdapterInfo()) ?? (await globalThis.navigator?.gpu?.requestAdapter?.())?.info)();
    const info = await Promise.race([described, new Promise(resolve => setTimeout(resolve, waitMs, null))]);
    const name = [info?.vendor, info?.architecture, info?.device].filter(Boolean).join(' · ');
    if (name) return name;
  } catch { /* the engine's own name will do */ }
  return stage.backend().split(' · ')[1] ?? '';
}

/**
 * The stage over `canvas`, the page's scene canvas: the engine's surface for as long as the stage lives.
 * Rejects with a localized error when the engine or its graphics device cannot start.
 * @param {HTMLCanvasElement} canvas the scene canvas (a canvas keeps one context type: a stage replaced after a lost device gets a new canvas)
 * @param {object} options `onInvalidate()` asks for another frame; `onMonitorPicture()` asks for the camera monitor alone to be painted again (its picture arrived); `onStatus(message)` reports the device being lost; `onError(error)` reports a frame the engine refused; `onReducedEffects(clipIds)` says which effect clips a limit drew reduced in the frame on show, when that changes
 * @param {() => Promise<object>} [load] how the engine is loaded (a test stands in its own)
 */
export async function createStage(canvas, options = {}, load = loadEngine) {
  const attempt = startAttempt;
  let side;
  try { side = await engineSide(load); }
  catch (error) { throw messageError(error, 'errors.engineStage.theDrawingEngineCouldNotStart', {reason: error?.message ?? error}); }
  let stage;
  try { stage = await side.engine.createStage(canvas, {preferWebGL: Boolean(attempt && attempt.attempt > 0)}); }
  catch (error) {
    // When neither WebGPU nor WebGL2 can create a surface on the final attempt (or reconnect), fall back to the
    // multi-threaded CPU processor stage (`styk-raster` onto a 2D canvas) instead of locking the editor out.
    const allowCpu = (!attempt || attempt.final) && side.engine.threaded && typeof side.engine.createCpuStage === 'function' && canvas.isConnected !== false;
    if (allowCpu) {
      console.warn(`Graphics device unavailable (${error?.message ?? error}); falling back to CPU stage.`);
      stage = side.engine.createCpuStage(canvas);
    } else {
      throw messageError(error, 'errors.engineStage.theDrawingEngineCouldNotStart', {reason: error?.message ?? error});
    }
  }
  // A start that was given up on (startStage) finishes late: the page has another canvas and stage by now, which stay the engine's.
  if (canvas.isConnected === false) {
    stage.free?.();
    throw messageError(new Error('its canvas is no longer in the page'), 'errors.engineStage.theDrawingEngineCouldNotStart', {reason: 'its canvas is no longer in the page'});
  }
  // The engine keeps the document; a stage on a new device starts from empty poses.
  Object.assign(side, perStage(), {stage, live: new LiveCels(stage), failed: null, failure: null});
  /** The stage's pixels per CSS pixel (the last `resize`), and a frame the stage has drawn. */
  let deviceRatio = 1, engineShown = false, destroyed = false, lost = '', retrying = false, cameraWaiting = false, redrawQueued = false, preparedError = null, pickTimer = 0;
  const EMPTY_U32 = new Uint32Array(0), EMPTY_F64 = new Float64Array(0);
  /** A pick of the frame drawn is prepared once no other frame follows it for a moment. */
  const preparePickSoon = () => {
    if (typeof stage.prepare_pick !== 'function') return;
    clearTimeout(pickTimer);
    pickTimer = setTimeout(() => {
      if (destroyed || lost) return;
      stage.prepare_pick();
      stage.rest?.();
      // The session may have been closed meanwhile (another document): nothing of it is kept then.
      try { side.restSession?.rest?.(); } catch { /* a session already freed holds nothing */ }
      side.restSession = null;
    }, PICK_PREPARE_MS);
  };
  const warnings = [];
  /** The engine's counters, read from the stage once per frame drawn. */
  let statsAt = -1, gpuStats = null;
  const naming = performance.now();
  const isCpuOnly = stage.backend().startsWith('CPU');
  const backend = {name: stage.backend().startsWith('BrowserWebGpu') ? 'WebGPU' : isCpuOnly ? 'CPU' : 'WebGL2', adapter: await adapterName(stage, options.adapterNameMs)};
  traceComplete('stage: adapter name', naming, performance.now() - naming, null, 'engine start');
  /** What the device chose for the shading of runs of primitives, and the live parameter's value last applied over it. */
  const shadingChosen = stage.shading_runs?.() === true;
  let shadingAsked = -1;
  const applyShading = () => {
    const asked = tuned('stage.shadingRuns', -1, SHADING_SPEC);
    if (asked !== shadingAsked) {
      shadingAsked = asked;
      stage.set_shading_runs?.(asked < 0 ? shadingChosen : asked > 0);
    }
    const processorAsked = tuned('stage.processor', -1, PROCESSOR_SPEC);
    if (processorAsked !== processorWanted) {
      processorWanted = processorAsked;
      // As the device chose: on where it is a software rasterizer, with threads to draw on (without them the engine's
      // work would run on this thread), and unless the workers could not draw a frame of this stage.
      processor.set(isCpuOnly || ((processorAsked < 0 ? shadingChosen : processorAsked > 0) && side.engine.threaded && !processorFailed));
    }
  };
  /** Frames drawn on the engine's workers instead of the device (engine-stage-processor.mjs), and the live parameter's value last applied. */
  let processorWanted = null, processorFailed = false;
  const processor = createProcessorStage({stage, engine: side.engine, scene: canvas,
    onPicture: (prepared, at, frame) => options.onPicture?.(prepared, at, frame),
    onFailed: () => {
      if (isCpuOnly) return;
      processorFailed = true; processorWanted = null;
      console.warn('The stage could not draw a frame on the engine\'s threads (a picture did not fit in memory, or a thread stopped); it draws with the graphics device.');
      invalidate();
    }});

  const invalidate = () => options.onInvalidate?.();
  // The effect clips a limit drew reduced in the frame on show: read from the engine only when its count of changes moves.
  let reducedRevision = 0;
  const reportReduced = () => {
    const revision = stage.reduced_effects_revision?.();
    if (revision === undefined || revision === reducedRevision) return;
    reducedRevision = revision;
    options.onReducedEffects?.(JSON.parse(stage.reduced_effects()));
  };
  /** Another attempt at a frame the engine could not draw yet, on the next animation frame. */
  const redrawSoon = () => {
    if (redrawQueued) return;
    redrawQueued = true;
    requestAnimationFrame(() => { redrawQueued = false; if (!destroyed) invalidate(); });
  };
  /** The device was lost, or reported errors nothing captured. */
  const pollDevice = () => {
    if (destroyed) return;
    const errors = stage.take_device_errors();
    if (errors) { for (const line of errors.split('\n')) { warnings.push(line); console.warn('The graphics device reported:', line); } warnings.splice(0, warnings.length - 8); }
    if (lost) return;
    const reason = stage.device_lost();
    if (!reason) return;
    lost = reason;
    // Not inside the frame that noticed it: the page stops what it is doing after the frame.
    queueMicrotask(() => options.onStatus?.({backend: 'WebGPU device lost', reason, message: `Graphics device disconnected: ${reason}. Reinitialize the renderer to continue.`,
      messageKey: 'rendererStatus.deviceDisconnected', messageParams: {detail: reason}}));
  };
  const poller = setInterval(pollDevice, DEVICE_POLL_MS);
  poller.unref?.();
  /** The poses the engine received are in doubt after an error: the next frame sends them all again. */
  const resend = () => {
    side.groups = []; side.count = -1; side.fields = null; side.frameSent = false;
  };
  /** The engine refused this document; reported once, retried with the next revision. */
  const refuse = (error, report, revision) => {
    failEngine(side, String(error?.message ?? error), report, revision);
    resend();
    options.onError?.(error);
  };

  /**
   * A pose as the engine reads it: the frame's own fields, and per object either its
   * pose or `null` when the editor has not rebuilt its geometry since `known` last saw it.
   * `null` when nothing changed since `known` last saw the frame (its fields included:
   * a frame without objects still changes the background and camera). Without a geometry,
   * the frame `known` saw last is unchanged (a drawing's first stroke draws one frame object
   * throughout: its objects are not sent again with every stroke frame).
   */
  const frameJSON = (frame, geometry, known) => {
    const objects = frame.objects ?? [], groups = geometry?.objects, same = known.count === objects.length && (groups || known.posedFrame === frame);
    known.posedFrame = frame;
    let sent = 0;
    const items = objects.map((object, slot) => {
      const group = groups?.get(slot) ?? object;
      if (same && known.groups[slot] === group) return 'null';
      known.groups[slot] = group; sent++;
      return poseJSON(group.obj ?? object);
    });
    known.groups.length = known.count = objects.length;
    const {objects: _objects, ...header} = frame;
    const fields = JSON.stringify(header);
    if (!sent && known.fields === fields) return null;
    known.fields = fields;
    side.stats.objectsSent += sent;
    return `${fields.slice(0, -1)}${Object.keys(header).length ? ',' : ''}"objects":[${items.join(',')}]}`;
  };

  const awaitPictures = seen => { waitForPictures(side, seen, invalidate); uploadRemainingPictures(side); };

  /** The workspace view's turn and mirror (the Draw view), applied to the frame about to be drawn. */
  const orient = view => stage.set_view_orientation(Number.isFinite(view.rotation) ? view.rotation : 0, Boolean(view.flip));

  /**
   * The engine's session publishes every change at the editor's revision, so a frame needs nothing sent but its pose.
   * A revision it has not published yet is waited for (`engine_busy`: drawn when the engine has made progress); one it
   * does not publish at all is a refusal.
   */
  const notYet = (message, {busy = false, revision} = {}) => {
    const error = new Error(message);
    if (revision !== undefined && side.waitingRevision !== revision) { side.waitingRevision = revision; side.waiting = 0; }
    if (!busy && ++side.waiting > 120) { side.waiting = 0; throw error; }
    throw Object.assign(error, {code: 'engine_busy'});
  };
  const holds = revision => {
    const identity = side.engine.handle.try_document_identity();
    if (identity === undefined) notYet('the engine does not hold this revision of the document', {busy: true, revision});
    if (identity[2] !== revision) notYet('the engine does not hold this revision of the document', {revision});
  };

  /**
   * A first stroke on a blank exposure draws a cel the document does not hold yet: the frame is drawn from a draft of
   * the editor's report that holds it (`documentReport` of the request is the report itself). The engine draws its
   * document with the draft's figures added until the next publication, which has the cel for real, or until a frame
   * is drawn without a draft. A publication meanwhile (the engine's document moved) takes the draft out: it is held
   * again here before the frame is drawn.
   */
  const draft = request => {
    const document = request.documentReport ?? request.report, handle = side.engine.handle;
    if (request.report === document) {
      if (side.draft) { side.draft = null; handle.clear_draft(); }
      return;
    }
    if (side.draft?.report === request.report && handle.draft_held(side.draft.token)) return;
    const added = (request.report.figure_types ?? []).slice((document.figure_types ?? []).length), before = document._styk?.layers?.assignments ?? {};
    const assignments = Object.fromEntries(Object.entries(request.report._styk?.layers?.assignments ?? {}).filter(([uid, layer]) => before[uid] !== layer));
    const token = (side.draft?.token ?? 0) + 1;
    handle.set_draft(token, JSON.stringify(added), JSON.stringify(assignments));
    side.draft = {report: request.report, token};
  };

  const drawEdit = request => {
    const started = performance.now(), seen = side.engine.progressSeen();
    holds(request.revision ?? 0);
    draft(request);
    // A pose of another document starts the engine's edit scene over.
    if (side.frameReport !== request.report) { side.groups = []; side.count = -1; side.fields = null; side.frameSent = false; side.frameReport = request.report; }
    // Strokes, fills and floating selections not yet published are drawn from the tiles held live.
    side.live.invalidate = invalidate;
    side.live.sync(drawingResourcesFor(request.documentReport ?? request.report));
    const {geometry, source} = request;
    if (source) {
      // The session publishes what it changed after the call; a frame asked for before that landed is drawn when the engine holds it.
      if (!stage.edit_session(source.session, source.view, source.motion)) notYet('the engine does not hold the document the session edits yet');
      side.restSession = source.session;
      // The poses the engine holds are the session's: the next frame sent as poses is sent whole.
      side.groups = []; side.count = -1; side.fields = null;
    } else {
      const json = frameJSON(request.frame, geometry, side);
      // An unchanged frame is not parsed again; the first frame and every changed one are.
      if (json !== null) { stage.edit_frame(json); side.frameSent = true; }
    }
    side.waiting = 0;
    // The onion skins are the session's: it plans them from its document and the settings, and the stage keeps their poses.
    if (request.onions) stage.set_onions(request.onions.session, request.onions.view, request.onions.request);
    else stage.clear_onions();
    const sendMs = performance.now() - started;
    // The slots of the figures not drawn and of the ones dragged. A frame the session draws is not copied for this: the engine says whose the slots are.
    let hiddenArr = EMPTY_U32, transArr = EMPTY_F64;
    const hasHidden = (request.hiddenUids?.size ?? 0) > 0;
    const hasDrag = (request.dragTranslations?.size ?? 0) > 0;
    if (hasHidden || hasDrag) {
      const uids = source ? stage.edit_uids() : (request.frame.objects ?? []).map(object => object.unique_id);
      const hidden = [], translations = [];
      for (let slot = 0; slot < uids.length; slot++) {
        const uid = uids[slot];
        if (hasHidden && request.hiddenUids.has(uid)) hidden.push(slot);
        if (hasDrag) {
          const move = request.dragTranslations.get(uid);
          if (move && (move.x || move.y)) translations.push(slot, move.x, move.y);
        }
      }
      if (hidden.length) hiddenArr = new Uint32Array(hidden);
      if (translations.length) transArr = new Float64Array(translations);
    }
    const view = request.view ?? {};
    stage.set_effects(request.vfxEnabled !== false);
    // The editor's frame is drawn on the destination pixel grid, as a canvas paints it.
    stage.set_canvas_drawing(true);
    orient(view);
    const drawn = stage.render_edit((view.scale ?? 1) * deviceRatio, (view.x ?? 0) * deviceRatio, (view.y ?? 0) * deviceRatio, request.cameraEnabled !== false,
      request.clipToCanvas !== false, hiddenArr, transArr,
      Number.isFinite(request.editorBackgroundColor) ? request.editorBackgroundColor >>> 0 : -1);
    if (drawn) { side.live.presented(); reportReduced(); }
    // The person went to this tick: a document whose pictures are kept a few pages at a time loads those around it.
    if (Number.isFinite(request.tick) && request.tick !== side.hintedTick) { side.hintedTick = request.tick; const hinted = performance.now(); stage.hint_tick?.(request.tick); side.stats.hintMs = performance.now() - hinted; }
    Object.assign(side.stats, {frames: side.stats.frames + (drawn ? 1 : 0), lastSendMs: sendMs, lastDrawMs: performance.now() - started - sendMs});
    // The draw's two parts as spans of their own (no arguments): the frame's geometry sent to the engine, and its drawing and
    // submission. The profiler shows them; the statistics' stages are measured by them (docs/STATISTICS.md).
    traceComplete('stage geometry', started, sendMs);
    traceComplete('stage submit', started + sendMs, side.stats.lastDrawMs);
    // Generated effects whose trails are still being sampled refine on the next frame
    // (6 ms of sampling a frame).
    if (stage.refining()) queueMicrotask(invalidate);
    const pendingCamera = stage.camera_pending?.() === true;
    side.stats.cameraPending = pendingCamera;
    // The pose is shown through a follow camera whose path a worker is still warming: drawn again when it is done.
    if (pendingCamera && !cameraWaiting) {
      cameraWaiting = true;
      side.engine.whenProgress(seen).then(() => { cameraWaiting = false; if (!destroyed) invalidate(); });
    }
    // A frame not drawn because pictures of its pages are still being loaded (the picture on show stays) is drawn once they are in.
    if (drawn || pendingCamera || stage.pictures_pending?.()) awaitPictures(seen);
    // A surface that was being resized takes the frame on the next animation frame.
    else if (stage.surface_pending()) redrawSoon();
    // The previous picture stays visible while the shared follow path warms.
    return drawn;
  };

  /** A background commit is running (`engine_busy`): the frame is drawn when the engine has published something. */
  const retryWhenIdle = () => {
    if (retrying) return;
    retrying = true;
    side.stats.retries++;
    side.engine.whenProgress(side.engine.progressSeen(), 16).then(() => { retrying = false; if (!destroyed) invalidate(); });
  };

  const renderer = {
    /** The canvas the picture on show is on: the scene canvas, or the one frames drawn on the engine's workers are shown on. */
    get canvas() { return processor.on && processor.canvas ? processor.canvas : canvas; },
    /** Frames are drawn on the engine's workers and shown when they are done: `options.onPicture(prepared, at, {tick, revision})` says when, not the draw that asked. */
    get presentsLater() { return processor.on; },
    get dpr() { return deviceRatio; },
    /** Lightweight backend name without parsing full GPU stats JSON. */
    get backend() { return lost ? 'WebGPU device lost' : backend.name; },
    /** Counters of the last frames, as the status label, the statistics' scene size and the performance report read them. */
    get stats() {
      if (destroyed) return {backend: backend.name, adapter: backend.adapter, warnings: []};
      if (statsAt !== side.stats.frames) { statsAt = side.stats.frames; gpuStats = JSON.parse(stage.stats()); }
      const gpu = gpuStats;
      return {backend: lost ? 'WebGPU device lost' : backend.name, adapter: backend.adapter, reason: lost || undefined,
        primitives: gpu.prims, objects: gpu.groups, drawCalls: gpu.passes, frameMs: side.stats.lastDrawMs + side.stats.lastSendMs,
        gpuBytes: gpu.effectBytes + gpu.layerBytes + gpu.depthBytes + gpu.materialBytes + gpu.glyphBytes, uploadBytes: gpu.uploadBytes,
        textureObjects: gpu.pictures, multisampled: gpu.multisampled, warnings: [...warnings], engine: gpu};
    },
    get engineStats() { return {...side.stats, refusal: side.failed ?? null, backend: stage.backend()}; },
    /** Draws an edited frame. False when it is not drawn (the previous picture stays and it is tried again when it can be). */
    render(request) {
      if (destroyed) return false;
      pollDevice();
      if (lost) return false;
      const revision = request.revision ?? 0;
      if (engineRefusal(side, request.report, revision)) return false;
      applyShading();
      const asked = performance.now(), span = traceBegin('stage draw');
      try {
        const drawn = drawEdit(request);
        // A frame drawn on the engine's workers is only asked for here: its picture has a span of its own when it is shown.
        if (span !== 0) traceEnd(span, tracing ? {tick: request.tick, drawn: drawn && processor.on ? 'asked' : drawn, geometryMs: side.stats.lastSendMs, submitMs: side.stats.lastDrawMs} : undefined);
        if (drawn) { engineShown = true; preparePickSoon(); processor.asked(asked, {tick: request.tick, revision}); }
        return drawn;
      } catch (error) {
        if (span !== 0) traceEnd(span, tracing ? {error: true} : undefined);
        if (error?.code === 'engine_busy') { resend(); retryWhenIdle(); return false; }
        refuse(error, request.report, revision);
        return false;
      }
    },
    /**
     * The figure whose artwork the frame last drawn shows at `point` (scene units), for a click: `{slot, uid}` of the topmost
     * one, with `part` (the index of the part under the point) for a box figure and, where parts overlap, `parts` (every one there,
     * nearest first), or null. `hiddenUids` and `lockedUids` list the
     * figures that cannot be picked (docs/engine/rendering.md, "Picking artwork"; docs/engine/boxes.md).
     */
    pickArtwork(point, {scale = 1, hiddenUids = [], lockedUids = []} = {}) {
      if (destroyed || lost || side.failed || !engineShown) return null;
      try { return JSON.parse(stage.pick_artwork(JSON.stringify({x: point.x, y: point.y, scale, hidden: [...hiddenUids], locked: [...lockedUids]}))); }
      catch (error) { options.onError?.(error); return null; }
    },
    /**
     * The camera of the edit frame the stage drew last, as a frame record holds it (`{is_default, x, y, scale, angle_rad}`), or null when it
     * holds none: what the camera outline reads, without a read of the whole frame.
     */
    shownCamera() {
      if (destroyed || lost || !engineShown || typeof stage.edit_camera !== 'function') return null;
      const [isDefault, x, y, scale, angle] = stage.edit_camera();
      return isDefault === undefined ? null : {is_default: isDefault === 1, x, y, scale, angle_rad: angle};
    },
    // Prepared playback frames: a packet is a ticket for a tick the engine has ready.
    hasPreparedFrame(key) {
      const ticket = engineTicket(key);
      return ticket !== null && side.engine.handle.frame_ticket_ready(ticket.generation, ticket.epoch, ticket.tick);
    },
    renderPrepared(key, frame = {}) {
      if (destroyed || lost) return false;
      const ticket = engineTicket(key);
      if (!ticket) return false;
      const view = frame.view ?? {}, seen = side.engine.progressSeen();
      applyShading();
      const asked = performance.now(), span = traceBegin('stage draw prepared');
      try {
        stage.set_canvas_drawing(false);
        orient(view);
        const drawn = stage.render_ticket(ticket.generation, ticket.epoch, ticket.tick, (view.scale ?? 1) * deviceRatio, (view.x ?? 0) * deviceRatio, (view.y ?? 0) * deviceRatio, frame.cameraEnabled !== false, true);
        if (drawn) { engineShown = true; side.stats.frames++; awaitPictures(seen); processor.asked(asked, {tick: ticket.tick, prepared: true}); reportReduced(); }
        else if (stage.surface_pending()) redrawSoon();
        if (span !== 0) traceEnd(span, tracing ? {tick: ticket.tick, drawn: drawn && processor.on ? 'asked' : drawn} : undefined);
        return drawn;
      } catch (error) {
        // The same refusal on every frame of a playback is reported once.
        if (span !== 0) traceEnd(span, tracing ? {error: true} : undefined);
        if (preparedError !== error?.message) { preparedError = error?.message; options.onError?.(error); }
        return false;
      }
    },
    /** Destroys the graphics device as a driver reset would, for the tests of the recovery. */
    loseDevice() { stage.lose_device(); },
    /** The quality ladder's edge sampling: four samples, or one (`previewMsaaLevels`). */
    setMsaa(count) { stage.set_multisampled(!(Number.isFinite(count) && count < 4)); },
    resize(width, height, dpr = 1) {
      if (destroyed || lost) return;
      const backing = viewportBackingSize(width, height, dpr, stage.max_texture());
      deviceRatio = backing.dpr;
      if (canvas.width === backing.pw && canvas.height === backing.ph) return;
      // Configuring the surface sizes the canvas itself (both dimensions); the canvas is written here only where it did
      // not, as each write of a canvas's size clears it and allocates its buffer again.
      stage.resize(backing.pw, backing.ph);
      setCanvasSize(canvas, backing.pw, backing.ph);
    },
    /** For an export (engine-export.mjs): why the engine cannot draw `report` at `revision`, or null. */
    prepareExport(report, revision) {
      return engineRefusal(side, report, revision) ?? (holdsRevision(side.engine, revision) ? null : 'the engine does not hold this revision of the document');
    },
    /**
     * The camera monitor (camera-monitor.mjs): the frame the engine drew last, seen through the
     * scene camera, drawn on the stage's device into a canvas of the monitor's own and copied onto
     * `target` (the monitor's 2D context) at its device-pixel size `width × height`, `zoom` device
     * pixels per scene unit, the scene's origin at `panX, panY`. False when the engine did not
     * draw the last frame or cannot present to a second canvas whose pictures reach the page
     * (WebGL2): the caller draws it.
     */
    drawCameraMonitor(target, {width, height, zoom, panX, panY, dpr = 1}, afterSourcePaint) {
      if (!engineShown || side.failed) { side.workerMonitor?.destroy(); side.workerMonitor = null; return false; }
      if (side.engine.threaded) {
        side.workerMonitor ??= new EngineCameraMonitor(side.stage, {invalidate: () => options.onMonitorPicture?.()});
        return side.workerMonitor.draw(target, {width, height, zoom, panX, panY, dpr}, afterSourcePaint);
      }
      if (side.monitor === undefined) {
        side.monitorCanvas = new OffscreenCanvas(Math.max(1, width), Math.max(1, height));
        try {
          side.monitor = side.stage.attach_monitor(side.monitorCanvas);
          if (side.monitor && !probed(side.monitorCanvas)) { side.stage.detach_monitor(); side.monitor = false; }
        } catch (error) { console.warn('The camera monitor could not use the engine.', error); side.monitor = false; }
      }
      if (!side.monitor) return false;
      const canvas = side.monitorCanvas;
      if (canvas.width !== width || canvas.height !== height) { canvas.width = width; canvas.height = height; }
      if (!side.stage.render_monitor(width, height, zoom, panX, panY)) return false;
      target.save();
      target.setTransform(1, 0, 0, 1, 0, 0);
      target.drawImage(canvas, 0, 0);
      target.restore();
      afterSourcePaint?.(false);
      return true;
    },
    /**
     * A frame thumbnail (engine-thumbnails.mjs): `tick` of the document at `revision`, on a
     * `width × height` card, drawn on the stage's device into a canvas of the thumbnails' own
     * and copied onto `target` (a 2D canvas of that size). The frame is prepared on the engine's
     * workers; this waits for it on the engine's progress counter, never blocking (D7). A picture that is not in
     * the atlas yet is drawn from its soft copy and asked for sharp (docs/engine/memory.md): that thumbnail resolves
     * `soft`, drawn but not the one to keep, and the caller asks again later. Resolves `drawn` (every picture
     * sharp), `soft`, `stale` (the engine holds another revision: ask again once it follows) or `refused` (a device that cannot present
     * to a second canvas, WebGL2, or a canvas whose pictures do not reach the page); rejects with
     * an AbortError when `signal` aborts.
     */
    async renderThumbnail({revision, tick, width, height}, target, {signal} = {}) {
      if (destroyed || lost || side.failed) return 'refused';
      if (side.thumbnails === undefined) {
        side.thumbnailCanvas = new OffscreenCanvas(Math.max(1, width), Math.max(1, height));
        try {
          side.thumbnails = side.stage.attach_thumbnails(side.thumbnailCanvas);
          if (side.thumbnails && !probed(side.thumbnailCanvas)) { side.stage.detach_thumbnails(); side.thumbnails = false; }
        } catch (error) { console.warn('Thumbnails could not use the engine.', error); side.thumbnails = false; }
      }
      if (!side.thumbnails) return 'refused';
      const engine = side.engine, started = performance.now();
      for (;;) {
        if (signal?.aborted) throw new DOMException('The thumbnail was superseded.', 'AbortError');
        // A frame that never comes (the engine stopped preparing) is given up.
        if (performance.now() - started > THUMBNAIL_WAIT_MS) return 'refused';
        const seen = engine.progressSeen();
        const prepared = side.stage.prepare_thumbnail(revision, tick);
        if (prepared === 2) return 'stale';
        if (prepared === 0) {
          const drawn = side.stage.render_thumbnail(revision, tick, width, height);
          if (drawn === 2) return 'stale';
          if (drawn === 0 || drawn === 3) {
            // In the same task: the canvas holds this picture only until the task ends.
            const context = target.getContext('2d');
            context.setTransform(1, 0, 0, 1, 0, 0);
            context.clearRect(0, 0, target.width, target.height);
            context.drawImage(side.thumbnailCanvas, 0, 0);
            return drawn === 3 ? 'soft' : 'drawn';
          }
        }
        await engine.whenProgress(seen);
      }
    },
    /** The drawing workspace opened: the engine makes room for live cels now, not at the first stroke (a new texture stalls a frame). */
    prepareDrawing() { try { side.stage?.live_cel_reserve(); } catch { /* no document yet: the first stroke makes room */ } },
    /** The engine side of the stage, for the playback adapter and the other engine modules. */
    get engineSide() { return side; },
    destroy() {
      if (destroyed) return;
      destroyed = true; engineShown = false;
      clearInterval(poller); clearTimeout(pickTimer);
      side.pictureWait++;
      side.workerMonitor?.destroy(); side.workerMonitor = null;
      processor.destroy();
      if (side.stage === stage) { side.stage = null; stage.free(); }
    },
  };
  return renderer;
}
