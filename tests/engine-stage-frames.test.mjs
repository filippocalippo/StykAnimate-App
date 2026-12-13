// The stage (src/engine/engine-stage.mjs) over a stand-in engine: the engine draws every frame, a
// frame it refuses leaves the previous picture (no other renderer exists), and the device, the
// view's turn and the surface limit reach it.
import test from 'node:test';
import assert from 'node:assert/strict';

globalThis.requestAnimationFrame ??= callback => setTimeout(callback, 0);
let instance = 0;
/** A fresh module instance: the engine side is shared by every stage a module creates. */
const freshStage = async () => (await import(`../src/engine/engine-stage.mjs?instance=${++instance}`)).createStage;

/** A stand-in for the engine's `Stage`: it records what the interface asks of it. */
function standInStage(behaviour = {}) {
  const calls = [];
  const record = name => (...args) => { calls.push([name, ...args]); return behaviour[name]?.(...args); };
  const stage = {
    calls,
    backend: () => behaviour.backend ?? 'BrowserWebGpu · Test GPU',
    stats: () => JSON.stringify({prims: 12, groups: 3, passes: 2, effectBytes: 1, layerBytes: 2, depthBytes: 3, materialBytes: 4,
      glyphBytes: 5, uploadBytes: 6, pictures: 7, multisampled: true}),
    take_device_errors: () => behaviour.errors?.() ?? '',
    device_lost: () => behaviour.lost?.() ?? '',
    max_texture: () => 4096,
    edit_uids: () => behaviour.uids ?? [],
    refining: () => false, camera_pending: () => false, pictures_pending: () => behaviour.pictures_pending?.() ?? 0, surface_pending: () => behaviour.pending?.() ?? false,
    ...Object.fromEntries(['resize', 'set_effects', 'set_canvas_drawing', 'set_view_orientation', 'set_multisampled', 'edit_frame', 'set_onions', 'clear_onions', 'lose_device', 'free', 'hint_tick']
      .map(name => [name, record(name)])),
    // The session's frame is taken once the engine holds the session's document (`false` until then).
    edit_session: (...args) => { calls.push(['edit_session', ...args]); return behaviour.edit_session ? behaviour.edit_session(...args) : true; },
    render_edit: (...args) => { calls.push(['render_edit', ...args]); return behaviour.render_edit ? behaviour.render_edit(...args) : true; },
    render_ticket: (...args) => { calls.push(['render_ticket', ...args]); return behaviour.render_ticket ? behaviour.render_ticket(...args) : true; },
  };
  return stage;
}

/** Creates a stage over a stand-in engine, whose session has published `published.revision` of the document. */
async function open(behaviour = {}, options = {}) {
  const stage = standInStage(behaviour);
  const progress = [], published = {revision: Object.hasOwn(behaviour, 'published') ? behaviour.published : 1};
  const drafts = [], draft = {held: false};
  const engine = {handle: {frame_ticket_ready: () => true, try_document_identity: () => published.revision === undefined ? undefined : [1, 1, published.revision],
    draft_held: () => draft.held, set_draft: (token, figures, assignments) => { drafts.push(['set', token, JSON.parse(figures), JSON.parse(assignments)]); draft.held = true; },
    clear_draft: () => drafts.push(['clear'])}, threaded: false, progressSeen: () => 0,
    whenProgress: () => new Promise(resolve => progress.push(resolve)), createStage: async () => stage};
  const createStage = await freshStage();
  const canvas = {width: 300, height: 150};
  const events = {invalidations: 0, errors: [], statuses: []};
  const renderer = await createStage(canvas, {onInvalidate: () => events.invalidations++, onError: error => events.errors.push(error),
    onStatus: message => events.statuses.push(message), ...options}, async () => engine);
  return {renderer, stage, canvas, events, published, progress, engine, drafts, draft};
}

const frame = {objects: [], camera: null};
const report = {};
const request = (overrides = {}) => ({report, frame, geometry: null, view: {scale: 1, x: 0, y: 0}, revision: 1, artworkRevision: 1,
  vfxEnabled: true, cameraEnabled: false, hiddenUids: {has: () => false}, onions: null, ...overrides});

test('an edited frame is drawn by the engine, with or without editor geometry', async () => {
  const {renderer, stage} = await open();
  assert.equal(renderer.render(request()), true);
  const call = stage.calls.find(([name]) => name === 'render_edit');
  assert.ok(call, 'the engine drew the frame');
  assert.equal(renderer.engineSide.stats.frames, 1);
  renderer.destroy();
});

test("the onion skins are the session's: the stage is told which, or that there are none", async () => {
  const {renderer, stage} = await open();
  const onions = {session: {name: 'session'}, view: '{"tick":3,"frameIndex":0}', request: '{"onionBefore":1}'};
  assert.equal(renderer.render(request({onions})), true);
  assert.deepEqual(stage.calls.filter(([name]) => name === 'set_onions' || name === 'clear_onions'), [['set_onions', onions.session, onions.view, onions.request]]);
  stage.calls.length = 0;
  assert.equal(renderer.render(request()), true);
  assert.deepEqual(stage.calls.filter(([name]) => name === 'set_onions' || name === 'clear_onions'), [['clear_onions']]);
  const [render] = stage.calls.filter(([name]) => name === 'render_edit');
  assert.equal(render.length, 9, 'the frame is drawn with the skins the stage holds: no list crosses');
  renderer.destroy();
});

test("the frame on show is the session's: no pose crosses, and the poses sent later are sent whole", async () => {
  const {renderer, stage} = await open();
  const object = {unique_id: 1, root_x: 0};
  const posed = {objects: [object], camera: null}, source = {session: {name: 'session'}, view: '{"tick":3,"frameIndex":0}', motion: false};
  assert.equal(renderer.render(request({frame: posed, source})), true);
  assert.deepEqual(stage.calls.filter(([name]) => name === 'edit_session' || name === 'edit_frame').map(([name, ...args]) => [name, ...args]), [['edit_session', source.session, source.view, false]]);
  // The frame of a gesture the interface composes (a drawing's first stroke) crosses as poses: whole the first time, then what changed.
  const geometry = {objects: new Map([[0, {obj: object}]])};
  stage.calls.length = 0;
  renderer.render(request({frame: posed, geometry}));
  renderer.render(request({frame: posed, geometry}));
  const sent = stage.calls.filter(([name]) => name === 'edit_session' || name === 'edit_frame');
  assert.deepEqual(sent.map(([name]) => name), ['edit_frame'], "the poses the engine held were the session's: sent whole, once");
  assert.equal(JSON.parse(sent[0][1]).objects[0].unique_id, 1);
  // The motion-path edit's display is asked for by the interface.
  stage.calls.length = 0;
  renderer.render(request({frame: posed, source: {...source, motion: true}}));
  assert.equal(stage.calls.find(([name]) => name === 'edit_session')[3], true);
  renderer.destroy();
});

test("a session whose document the engine does not hold yet is drawn when it does", async () => {
  const held = {yes: false};
  const {renderer, stage, progress} = await open({edit_session: () => held.yes});
  const source = {session: {name: 'session'}, view: '{"tick":3,"frameIndex":0}', motion: false};
  assert.equal(renderer.render(request({source})), false, 'nothing is drawn, and the previous picture stays');
  assert.equal(stage.calls.some(([name]) => name === 'render_edit'), false);
  assert.equal(renderer.engineSide.stats.retries, 1, 'it is tried again when the engine has made progress');
  held.yes = true;
  assert.equal(renderer.render(request({source})), true);
  assert.equal(stage.calls.some(([name]) => name === 'render_edit'), true);
  renderer.destroy();
});

test('a turned and mirrored view reaches the engine before an edited or a prepared frame is drawn', async () => {
  const {renderer, stage} = await open();
  const view = {scale: 2, x: 3, y: 4, rotation: Math.PI / 2, flip: true};
  renderer.render(request({view}));
  renderer.renderPrepared('engine:7:2:3', {view, cameraEnabled: true});
  const names = stage.calls.map(([name]) => name);
  const edit = names.indexOf('render_edit'), ticket = names.indexOf('render_ticket');
  assert.ok(edit > 0 && ticket > edit);
  const orientations = stage.calls.filter(([name]) => name === 'set_view_orientation');
  assert.deepEqual(orientations.map(([, rotation, flip]) => [rotation, flip]), [[Math.PI / 2, true], [Math.PI / 2, true]]);
  assert.ok(names.indexOf('set_view_orientation') < edit, 'the turn is set before the edited frame is drawn');
  assert.ok(names.indexOf('set_view_orientation', edit) < ticket, 'and again before the prepared one');
  renderer.render(request({view: {scale: 1, x: 0, y: 0}}));
  assert.deepEqual(stage.calls.filter(([name]) => name === 'set_view_orientation').at(-1).slice(1), [0, false], 'an upright view turns nothing');
  renderer.destroy();
});

test('an edited frame is drawn in device pixels at the size the page asked for', async () => {
  const {renderer, stage, canvas} = await open();
  renderer.resize(100, 50, 2);
  assert.equal(renderer.dpr, 2);
  assert.deepEqual([canvas.width, canvas.height], [200, 100]);
  renderer.render(request({view: {scale: 1.5, x: 10, y: 20}}));
  const [, zoom, panX, panY] = stage.calls.find(([name]) => name === 'render_edit');
  assert.deepEqual([zoom, panX, panY], [3, 20, 40]);
  renderer.destroy();
});

test('a surface larger than the device allows is clamped to it', async () => {
  const {renderer, stage, canvas} = await open();
  renderer.resize(10000, 6000, 1);
  assert.ok(canvas.width <= 4096 && canvas.height <= 4096);
  assert.equal(stage.calls.filter(([name]) => name === 'resize').length, 1);
  assert.equal(renderer.dpr < 1, true, 'the scale shrinks to fit');
  renderer.destroy();
});

test('a frame the engine refuses leaves the previous picture, is reported once, and the next revision is tried again', async () => {
  let refuse = true;
  const {renderer, stage, events, published} = await open({render_edit() { if (refuse) throw new Error('the engine refused the figure'); return true; }});
  assert.equal(renderer.render(request({revision: 1})), false);
  assert.equal(events.errors.length, 1);
  assert.match(events.errors[0].message, /refused the figure/);
  const attempts = () => stage.calls.filter(([name]) => name === 'render_edit').length;
  assert.equal(attempts(), 1);
  assert.equal(renderer.render(request({revision: 1})), false);
  assert.equal(attempts(), 1, 'the same revision of the same document is not tried again');
  assert.equal(events.errors.length, 1, 'and not reported again');
  refuse = false;
  published.revision = 2;
  assert.equal(renderer.render(request({revision: 2})), true, 'the next revision is tried afresh');
  assert.equal(renderer.engineSide.failed, null);
  renderer.destroy();
});

test('a revision the engine has not published yet delays the frame without refusing it', async () => {
  const {renderer, stage, events, progress, published} = await open({published: 0});
  assert.equal(renderer.render(request()), false);
  assert.equal(events.errors.length, 0, 'a revision on its way is not an error');
  assert.equal(progress.length, 1, 'one waiter for the engine to publish');
  assert.equal(renderer.render(request()), false);
  assert.equal(progress.length, 1, 'never more than one');
  assert.equal(stage.calls.some(([name]) => name === 'render_edit'), false, 'nothing was drawn from another revision');
  published.revision = 1;
  progress.shift()();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(events.invalidations, 1, 'the page draws again once the engine moved on');
  assert.equal(renderer.render(request()), true);
  renderer.destroy();
});

test('a revision the engine never publishes is refused, once', async () => {
  const {renderer, events} = await open({published: 0});
  for (let frames = 0; frames < 200; frames++) assert.equal(renderer.render(request()), false);
  assert.equal(events.errors.length, 1);
  assert.match(events.errors[0].message, /does not hold this revision/);
  renderer.destroy();
});

test('a busy engine lock does not exhaust revision retries while publishing', async () => {
  const {renderer, events, published} = await open({published: undefined});
  for (let frames = 0; frames < 200; frames++) assert.equal(renderer.render(request()), false);
  assert.equal(events.errors.length, 0, 'busy lock never triggers a permanent refusal');
  published.revision = 1;
  assert.equal(renderer.render(request()), true, 'draws once the publish finishes');
  renderer.destroy();
});

test("the new-cel preview of a drawing is drawn from its draft while the document stays the engine's", async () => {
  const {renderer, stage, drafts, draft: held, events} = await open();
  const figure = {figure_type_id: 7}, editor = {figure_types: [{figure_type_id: 1}], _styk: {layers: {assignments: {1: 'layer-1'}}}};
  // The draft holds the cel the first stroke is about to create and the layer of its object; the editor's report does not.
  const draft = {figure_types: [...editor.figure_types, figure], _styk: {layers: {assignments: {1: 'layer-1', 2: 'layer-2'}}}};
  assert.equal(renderer.render(request({report: draft, documentReport: editor})), true);
  assert.deepEqual(drafts, [['set', 1, [figure], {2: 'layer-2'}]], 'the engine got the figures and layers the draft adds');
  assert.equal(renderer.render(request({report: draft, documentReport: editor})), true);
  assert.equal(drafts.length, 1, 'a draft the engine holds is not sent again');
  held.held = false;
  assert.equal(renderer.render(request({report: draft, documentReport: editor})), true);
  assert.deepEqual(drafts.at(-1), ['set', 2, [figure], {2: 'layer-2'}], 'one a publication took out is sent again');
  assert.equal(renderer.render(request({report: editor, documentReport: editor})), true);
  assert.deepEqual(drafts.at(-1), ['clear'], 'a frame of the document itself takes it out');
  const count = drafts.length;
  assert.equal(renderer.render(request({report: editor, documentReport: editor})), true);
  assert.equal(drafts.length, count, 'and only once');
  assert.equal(events.errors.length, 0);
  assert.ok(stage.calls.some(([name]) => name === 'render_edit'), 'the preview is a frame the engine draws, never one it refuses');
  renderer.destroy();
});

test("a drawing's first stroke sends the frame it previews as poses once, while it is the same frame", async () => {
  const {renderer, stage} = await open();
  const figure = {figure_type_id: 7}, editor = {figure_types: [{figure_type_id: 1}], _styk: {layers: {assignments: {}}}};
  const draft = {figure_types: [...editor.figure_types, figure], _styk: {layers: {assignments: {2: 'layer-2'}}}};
  // The preview's frame: every figure of the frame on show and the new cel's object, one object for the whole stroke, with no geometry.
  const preview = {objects: [{unique_id: 1, figure_type_id: 1, angles: [0.5]}, {unique_id: 2, figure_type_id: 7, angles: [0]}], camera: null};
  const sent = () => stage.calls.filter(([name]) => name === 'edit_frame').map(([, json]) => JSON.parse(json).objects);
  for (let frame = 0; frame < 3; frame++) assert.equal(renderer.render(request({report: draft, documentReport: editor, frame: preview, geometry: undefined})), true);
  assert.deepEqual(sent().map(objects => objects.map(object => object?.unique_id ?? null)), [[1, 2]], 'its poses crossed once, for every frame of the stroke');
  assert.equal(stage.calls.filter(([name]) => name === 'render_edit').length, 3, 'and every frame was drawn');
  // Another frame object (another stroke's preview) is sent again.
  const next = {...preview, objects: [...preview.objects]};
  assert.equal(renderer.render(request({report: draft, documentReport: editor, frame: next, geometry: undefined})), true);
  assert.equal(sent().length, 2, 'another frame is sent again');
  renderer.destroy();
});

test('live drawing cels are synced before an edited frame and told once it was drawn', async () => {
  const order = [];
  const {renderer} = await open({render_edit() { order.push('render'); return order.filter(name => name === 'render').length > 1; }});
  renderer.engineSide.live = {sync() { order.push('sync'); }, presented() { order.push('presented'); }};
  assert.equal(renderer.render(request()), false);
  assert.equal(renderer.render(request()), true);
  assert.deepEqual(order, ['sync', 'render', 'sync', 'render', 'presented'], 'a frame the engine did not draw presents nothing');
  renderer.destroy();
});

test('a lost device is reported once and draws nothing more', async () => {
  let lost = '';
  const {renderer, stage, events} = await open({lost: () => lost});
  assert.equal(renderer.render(request()), true);
  lost = 'Destroyed: the driver reset';
  assert.equal(renderer.render(request()), false);
  assert.equal(renderer.render(request()), false);
  await Promise.resolve();
  assert.equal(events.statuses.length, 1);
  assert.equal(events.statuses[0].backend, 'WebGPU device lost');
  assert.equal(events.statuses[0].messageKey, 'rendererStatus.deviceDisconnected');
  assert.equal(events.statuses[0].messageParams.detail, 'Destroyed: the driver reset');
  assert.equal(renderer.stats.backend, 'WebGPU device lost');
  assert.equal(stage.calls.filter(([name]) => name === 'render_edit').length, 1);
  renderer.destroy();
});

test('errors the device reports are kept as warnings, not raised', async () => {
  let pending = 'Validation Error: bad bind group';
  const warn = console.warn;
  console.warn = () => {};
  const {renderer} = await open({errors: () => { const out = pending; pending = ''; return out; }});
  renderer.render(request());
  console.warn = warn;
  assert.deepEqual(renderer.stats.warnings, ['Validation Error: bad bind group']);
  renderer.destroy();
});

test('the counters the status label and statistics read come from the engine', async () => {
  const {renderer} = await open();
  renderer.render(request());
  const stats = renderer.stats;
  assert.equal(stats.backend, 'WebGPU');
  assert.equal(stats.adapter, 'Test GPU');
  assert.deepEqual([stats.primitives, stats.objects, stats.drawCalls, stats.gpuBytes, stats.uploadBytes, stats.textureObjects, stats.multisampled], [12, 3, 2, 15, 6, 7, true]);
  renderer.destroy();
});

test('the quality ladder sets the engine\'s edge sampling', async () => {
  const {renderer, stage} = await open();
  renderer.setMsaa(1);
  renderer.setMsaa(4);
  assert.deepEqual(stage.calls.filter(([name]) => name === 'set_multisampled').map(([, on]) => on), [false, true]);
  renderer.destroy();
});

test('a destroyed stage frees its device, draws nothing, and a new stage keeps the engine\'s document', async () => {
  const first = await open();
  first.renderer.render(request());
  first.renderer.destroy();
  assert.equal(first.stage.calls.filter(([name]) => name === 'free').length, 1);
  assert.equal(first.renderer.render(request()), false);
  assert.equal(first.renderer.renderPrepared('engine:7:2:3'), false);
  const second = standInStage();
  const createStage = await freshStage();
  const engine = {handle: {frame_ticket_ready: () => true, try_document_identity: () => [1, 1, 1]}, threaded: false, progressSeen: () => 0, whenProgress: () => new Promise(() => {}), createStage: async () => second};
  const again = await createStage({width: 1, height: 1}, {}, async () => engine);
  assert.equal(again.engineSide.stage, second);
  again.destroy();
});

test('a stage that cannot start rejects with a localized error', async () => {
  const createStage = await freshStage();
  const engine = {createStage: async () => { throw new Error('no adapter'); }};
  await assert.rejects(createStage({width: 1, height: 1}, {}, async () => engine), error => {
    assert.equal(error.messageKey, 'errors.engineStage.theDrawingEngineCouldNotStart');
    assert.match(error.message, /no adapter/);
    return true;
  });
  await assert.rejects((await freshStage())({width: 1, height: 1}, {}, async () => { throw new Error('no WebAssembly threads'); }), error => {
    assert.equal(error.messageKey, 'errors.engineStage.theDrawingEngineCouldNotStart');
    return true;
  });
});

test('after an error the poses are sent again: the engine may not hold what the stage believes it sent', async () => {
  let fail = true;
  const {renderer, stage, events, published} = await open({render_edit() { if (fail) throw new Error('the draw failed'); return true; }});
  assert.equal(renderer.render(request({revision: 1})), false);
  assert.equal(events.errors.length, 1);
  const sent = () => stage.calls.filter(([name]) => name === 'edit_frame').length;
  assert.equal(sent(), 1);
  fail = false;
  published.revision = 2;
  assert.equal(renderer.render(request({revision: 2})), true);
  assert.equal(sent(), 2, 'the unchanged frame went to the engine again');
  assert.equal(renderer.render(request({revision: 2})), true);
  assert.equal(sent(), 2, 'and only once');
  renderer.destroy();
});

test('a stage prepared ahead of its owner is taken once, and a failed start reaches whoever takes it', async () => {
  const {stageHandoff} = await import('../src/engine/engine.mjs');
  const canvas = {}, other = {};
  const started = [];
  const handoff = stageHandoff(surface => { started.push(surface); return Promise.resolve({surface}); });
  handoff.prepare(canvas);
  handoff.prepare(canvas);
  assert.equal(started.length, 1, 'preparing twice starts one stage');
  const stage = await handoff.take(canvas);
  assert.equal(stage.surface, canvas);
  assert.equal(started.length, 1, 'taking the prepared stage starts nothing');
  await handoff.take(canvas);
  assert.equal(started.length, 2, 'a stage is handed over once; the next take starts its own');
  await handoff.take(other);
  assert.equal(started.length, 3);
  // A canvas keeps one context: a start that comes after its owner took the canvas starts nothing.
  handoff.prepare(other);
  assert.equal(started.length, 3, 'a taken canvas is not prepared again');
  // A stage nobody takes (its engine was given up) is freed.
  let freed = 0;
  const releasing = stageHandoff(() => Promise.resolve({free: () => { freed++; }}));
  const loose = {};
  releasing.prepare(loose);
  releasing.release(loose);
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.equal(freed, 1);
  const failing = stageHandoff(() => Promise.reject(new Error('no device')));
  failing.prepare(canvas);
  await assert.rejects(failing.take(canvas), /no device/);
});

test('a frame the engine does not draw while its pictures are loaded is drawn again once the engine finishes something', async () => {
  // A document kept a few sprite pages at a time: the picture on show stays until the pages the frame draws are in.
  let pending = 2, progressed = 0;
  const {renderer, progress, engine, events} = await open({pictures_pending: () => pending, render_edit: () => pending === 0});
  engine.progressSeen = () => progressed;
  const before = events.invalidations;
  assert.equal(renderer.render(request()), false);
  await Promise.resolve();
  assert.ok(progress.length > 0, 'it waits on the engine, not on a timer');
  pending = 0; progressed = 1;
  progress.at(-1)();
  await new Promise(resolve => setTimeout(resolve, 0));
  assert.ok(events.invalidations > before, 'the frame is asked for again');
  renderer.destroy();
});

test('the tick the person went to is told to the engine once, so the pictures around it are loaded', async () => {
  const {renderer, stage} = await open();
  renderer.render(request({tick: 5}));
  renderer.render(request({tick: 5}));
  renderer.render(request({tick: 6}));
  renderer.render(request());
  assert.deepEqual(stage.calls.filter(([name]) => name === 'hint_tick'), [['hint_tick', 5], ['hint_tick', 6]]);
  renderer.destroy();
});

test('the slots of the figures not drawn and dragged come from the engine, and a draw from the session reads no frame', async () => {
  const {renderer, stage} = await open({uids: [5, 7, 9]});
  let read = 0;
  const asked = request({hiddenUids: new Set([7, 9]), dragTranslations: new Map([[7, {x: 3, y: -4}], [9, {x: 0, y: 0}]]), source: {session: {name: 'session'}, view: '{}', motion: false}});
  Object.defineProperty(asked, 'frame', {get() { read++; return frame; }});
  assert.equal(renderer.render(asked), true);
  const [, , , , , , hidden, translations] = stage.calls.find(([name]) => name === 'render_edit');
  assert.deepEqual([...hidden], [1, 2], 'the slots of the ids');
  assert.deepEqual([...translations], [1, 3, -4], 'a figure that did not move is not listed');
  assert.equal(read, 0, 'the frame as poses was not made for a draw the session answers');
  renderer.destroy();
});

test('a stage whose start never settles or fails is started again over a new canvas, and the last failure is the one reported', async () => {
  const {startStage} = await import('../src/engine/engine-stage.mjs');
  const quiet = {waitMs: 20, warn: () => {}};
  // The first start never settles: the second, over the replacement, is the stage.
  let canvases = ['first', 'second', 'third'], at = 0;
  const seen = [];
  const stage = await startStage(canvas => { seen.push(canvas); return canvas === 'first' ? new Promise(() => {}) : Promise.resolve({over: canvas}); },
    canvases[0], {...quiet, replace: () => canvases[++at]});
  assert.deepEqual(stage, {over: 'second'});
  assert.deepEqual(seen, ['first', 'second']);
  // A start that fails is tried again too; a start that settles in time is not.
  at = 0; seen.length = 0;
  assert.deepEqual(await startStage(async canvas => { seen.push(canvas); if (canvas === 'first') throw new Error('no device'); return {over: canvas}; },
    canvases[0], {...quiet, replace: () => canvases[++at]}), {over: 'second'});
  at = 0; seen.length = 0;
  assert.deepEqual(await startStage(async canvas => { seen.push(canvas); return {over: canvas}; }, canvases[0], {...quiet, replace: () => canvases[++at]}), {over: 'first'});
  assert.deepEqual(seen, ['first']);
  // Every start fails: the last one's error, after the restarts allowed.
  at = 0; seen.length = 0;
  await assert.rejects(startStage(async canvas => { seen.push(canvas); throw new Error(`no device for ${canvas}`); }, canvases[0], {...quiet, replace: () => canvases[++at]}),
    /no device for third/);
  assert.deepEqual(seen, ['first', 'second', 'third']);
  // The last start is waited for however long it takes.
  at = 0;
  const slow = await startStage(canvas => canvas === 'third' ? new Promise(resolve => setTimeout(resolve, 80, {over: canvas})) : new Promise(() => {}),
    canvases[0], {...quiet, replace: () => canvases[++at]});
  assert.deepEqual(slow, {over: 'third'});
});

test('a start that was given up on installs nothing when it finishes: its canvas left the page', async () => {
  const stage = standInStage();
  let freed = 0;
  stage.free = () => { freed++; };
  const createStage = await freshStage();
  const engine = {handle: {}, threaded: false, progressSeen: () => 0, whenProgress: () => new Promise(() => {}), createStage: async () => stage};
  await assert.rejects(createStage({width: 300, height: 150, isConnected: false}, {}, async () => engine), /could not start|no longer in the page/i);
  assert.equal(freed, 1);
});

test('a stage starts although the browser never describes its adapter: it takes the engine\'s name of it', async () => {
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const {expectAdapterInfo} = await import('../src/engine/engine.mjs');
  try {
    // The page's early request never answers.
    expectAdapterInfo(new Promise(() => {}));
    assert.equal((await open({}, {adapterNameMs: 20})).renderer.stats.adapter, 'Test GPU');
    // No worker, and the browser's own answer never comes.
    expectAdapterInfo(Promise.resolve(null));
    Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {gpu: {requestAdapter: () => new Promise(() => {})}}});
    assert.equal((await open({}, {adapterNameMs: 20})).renderer.stats.adapter, 'Test GPU');
  } finally {
    expectAdapterInfo(null);
    if (original) Object.defineProperty(globalThis, 'navigator', original); else delete globalThis.navigator;
  }
});

test('a WebGL2 stage is named by the engine and never asks WebGPU, whose answer the start would wait for', async () => {
  let asked = 0;
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  // Where WebGPU was refused, the browser's "no adapter" takes as long as an adapter would.
  Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {gpu: {requestAdapter: () => { asked++; return new Promise(() => {}); }}}});
  const {expectAdapterInfo} = await import('../src/engine/engine.mjs');
  try {
    for (const warm of [Promise.resolve(null), new Promise(() => {}), Promise.resolve({vendor: 'webgpu', architecture: 'other', device: 'card'})]) {
      expectAdapterInfo(warm);
      const started = performance.now();
      assert.equal((await open({backend: 'Gl · ANGLE (NVIDIA)'}, {adapterNameMs: 5000})).renderer.stats.adapter, 'ANGLE (NVIDIA)');
      assert.ok(performance.now() - started < 1000, 'the start did not wait for the adapter name');
    }
    assert.equal(asked, 0);
  } finally {
    expectAdapterInfo(null);
    if (original) Object.defineProperty(globalThis, 'navigator', original); else delete globalThis.navigator;
  }
});

test('the stage names its adapter from the early request\'s description, and asks the browser only when it has none', async () => {
  let asked = 0;
  const original = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {configurable: true, value: {gpu: {requestAdapter: async () => { asked++; return {info: {vendor: 'asked', architecture: '', device: ''}}; }}}});
  const {expectAdapterInfo} = await import('../src/engine/engine.mjs');
  try {
    expectAdapterInfo(Promise.resolve({vendor: 'nvidia', architecture: 'ada', device: 'rtx'}));
    assert.equal((await open()).renderer.stats.adapter, 'nvidia · ada · rtx');
    assert.equal(asked, 0);
    expectAdapterInfo(Promise.resolve(null));
    assert.equal((await open()).renderer.stats.adapter, 'asked');
    assert.equal(asked, 1);
  } finally {
    expectAdapterInfo(null);
    if (original) Object.defineProperty(globalThis, 'navigator', original); else delete globalThis.navigator;
  }
});

test('the effect clips a limit drew reduced reach the interface when they change, not on every frame', async () => {
  let revision = 0, reduced = '[]';
  const heard = [];
  const {renderer, stage} = await open({}, {onReducedEffects: ids => heard.push(ids)});
  stage.reduced_effects_revision = () => revision;
  stage.reduced_effects = () => { stage.calls.push(['reduced_effects']); return reduced; };
  renderer.render(request());
  assert.deepEqual(heard, [], 'nothing reduced, nothing said');
  revision = 1; reduced = '["clip-a"]';
  renderer.render(request());
  renderer.render(request());
  assert.deepEqual(heard, [['clip-a']], 'said once');
  assert.equal(stage.calls.filter(([name]) => name === 'reduced_effects').length, 1, 'the list is read only when it changed');
  revision = 2; reduced = '[]';
  renderer.render(request());
  assert.deepEqual(heard, [['clip-a'], []], 'and when it clears');
  renderer.destroy();
});

test('when WebGPU and WebGL2 both fail to start, startStage retries with WebGL2 and falls back to the CPU stage', async () => {
  const mod = await import(`../src/engine/engine-stage.mjs?instance=${++instance}`);
  const cpuStage = standInStage({backend: 'CPU · styk-raster'});
  cpuStage.shading_runs = () => true;
  cpuStage.set_processor = () => {};
  const attempts = [];
  const engine = {
    handle: {frame_ticket_ready: () => true, try_document_identity: () => [1, 1, 1], draft_held: () => false, set_draft() {}, clear_draft() {}},
    threaded: true, progressSeen: () => 0, whenProgress: () => new Promise(() => {}),
    createStage: async (_canvas, opts) => { attempts.push(Boolean(opts?.preferWebGL)); throw new Error('no webgl2'); },
    createCpuStage: () => cpuStage,
  };
  let canvas = {width: 300, height: 150, isConnected: true, style: {}, after() {}};
  const renderer = await mod.startStage(surface => mod.createStage(surface, {}, async () => engine), canvas, {
    replace: () => { canvas = {width: 300, height: 150, isConnected: true, style: {}, after() {}}; return canvas; },
    restarts: 2, warn() {},
  });
  assert.deepEqual(attempts, [false, true, true], 'first attempt uses default backend, retries ask for WebGL2');
  assert.equal(renderer.stats.backend, 'CPU');
  assert.equal(renderer.stats.adapter, 'styk-raster');
  renderer.destroy();
});
