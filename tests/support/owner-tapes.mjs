// The recorded edit tapes replayed on an owned editor (tests/engine-owner.test.mjs), and the helpers the owner tests compare with.
// Hundreds of tapes, none of which needs another: a few processes replay them, each taking the next one when it is done with the last.
import '../../engine/tools/v8-pin.mjs';
import assert from 'node:assert/strict';
import {fork} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readdirSync, readFileSync} from 'node:fs';
import os from 'node:os';
import {fileURLToPath} from 'node:url';
import {holdsRevision, registeredEngine} from '../../src/engine/engine-open.mjs';
import {hasPinnedIK} from '../../src/ik.mjs';
import {recordedBounds} from './edit-bounds-callbacks.mjs';
import {ownedEditor} from './owned-editor.mjs';
import {CLOCKS} from './owner-references.mjs';
import {snapshotPoseFrame} from './pose-snapshot.mjs';
import {limitTestRecords, testRecordLimit} from './record-limit.mjs';
import {asRecorded, recordedCall} from './recorded.mjs';
import {withDraws} from './with-draws.mjs';

export const folder = new URL('../../engine/tests/edit/', import.meta.url);
/** Recordings of commands the session took over from the editor (the same format as the tapes in `folder`). */
const otherFolders = ['movieclip-sheet-extension'].map(name => new URL(`../../engine/tests/${name}/`, import.meta.url));
export const json = value => JSON.stringify(value, (key, item) => key === 'runtime_segments' || key === '_movieclipSample' || CLOCKS.includes(key) ? undefined : item);
export const frameText = frame => { const {object_count, ...rest} = frame ?? {}; return json(rest); };
export const state = editor => ({tick: editor.tick, frameIndex: editor.frameIndex, selectedUid: editor.selectedUid ?? null,
  selectedUids: [...editor.selectedUids], selectedJoint: editor.selectedJoint ?? -1, canUndo: editor.canUndo, canRedo: editor.canRedo,
  undoLabel: editor.undoLabel, redoLabel: editor.redoLabel, dirty: editor.dirty});
/** What the interface reads of an open motion-path edit (the trails sample `report` over `range`,
 * the arc's overlay and the pinned-origin modifier read the rest), as text; `null` with none open. */
/** The document a motion-path edit shows: its virtual report while one is open (the trails sample it), else the editor's. */
export const motionReport = editor => editor._drag?.motionPath ? editor._drag.report : editor.report;
export const motionState = (editor, text) => {
  const drag = editor._drag;
  if (!drag?.motionPath) return 'null';
  const {kind, uid, handleId, joint} = drag.target, arc = editor.motionPathFalloff();
  const own = drag.report === editor.report;
  return text({target: {kind, uid, handleId, joint}, tick: drag.tick, falloff: drag.falloff ?? null, moved: Boolean(drag.moved), range: drag.range,
    pinned: (drag.grab?.baseline ?? drag.baseline).some(hasPinnedIK), arc: arc && {...arc, changed: [...arc.changed]},
    report: own ? 'the document' : drag.report, reported: motionReport(editor) === drag.report});
};
/** What the interface reads of an open figure-handle, Handle Edit Mode or segment-value gesture (the stage's
 * pivot marker reads the transform's origin; the segment-values dialog the options), as text; `null` with none open. */
export const handleState = (editor, text) => {
  const drag = editor._drag;
  if (!drag || drag.motionPath) return 'null';
  const {figureHandle: figure, handleEdit: edit, segmentValueOptions: options} = drag;
  return text({figureHandle: figure && {uid: figure.uid, rotate: figure.rotate, scale: figure.scale, transform: figure.transform},
    handleEdit: edit && {uid: edit.uid, index: edit.index, point: edit.point, bend: edit.bend}, segmentValueOptions: options});
};
// The app's bounds callback is the only function the owner can take (the engine measures for itself); the
// other recorded callbacks are functions it refuses.
export const decode = value => Array.isArray(value) ? value.map(decode) : value === null || typeof value !== 'object' ? value
  : Object.hasOwn(value, '@boundsCallback') ? recordedBounds(value) : Object.hasOwn(value, '@array') ? Object.assign(decode(value['@array']), Object.fromEntries(Object.entries(value).filter(([key]) => key !== '@array')))
  : Object.fromEntries(Object.entries(value).map(([key, item]) => [key, decode(item)]));
/** Change events as the interface sees them: the recording keeps what the editor emitted when it emitted it, the
 * owner emits them once the playhead is where the call left it (so the playhead's own fields are not compared),
 * and a flag that is off is the same as one that is missing. */
const eventText = events => JSON.stringify(events.map(event => Object.fromEntries(Object.entries(event ?? {}).filter(([key, value]) => value !== false && key !== 'tick' && key !== 'frameIndex'))));
/** Event details as plain data, as the recording keeps them. */
export const plain = (value, depth = 4) => {
  if (value === null || ['number', 'string', 'boolean'].includes(typeof value)) return value;
  if (value instanceof Set) return plain([...value], depth);
  if (typeof value !== 'object' || depth <= 0) return undefined;
  if (Array.isArray(value)) return value.map(item => plain(item, depth - 1)).filter(item => item !== undefined);
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, plain(item, depth - 1)]).filter(([, item]) => item !== undefined));
};

export const sameText = (actual, wanted, message) => {
  if (actual === wanted) return;
  let at = 0; while (actual[at] === wanted[at]) at++;
  assert.fail(`${message} at ${at}: engine …${actual.slice(Math.max(0, at - 70), at + 50)}… wanted …${wanted.slice(Math.max(0, at - 70), at + 50)}…`);
};
export const same = (actual, wanted, message) => {
  const differing = Object.keys(wanted).filter(key => JSON.stringify(actual[key]) !== JSON.stringify(wanted[key]));
  if (differing.length) assert.fail(`${message}: ${differing.map(key => `${key} ${JSON.stringify(actual[key])} (wanted ${JSON.stringify(wanted[key])})`).join(', ')}`);
};
const scenarios = [folder, ...otherFolders].flatMap(where => readdirSync(where).filter(name => name.endsWith('.scenario.json') && (!process.env.OWNER_TAPE || name.startsWith(`${process.env.OWNER_TAPE}.`))).sort().map(name => ({where, name})));
// Legacy Pivot poses carry an empty `runtime_segments` cache (styk-piv's legacy decoder):
// the same tapes with it on every pose.
const withCache = document => {
  const copy = structuredClone(document);
  for (const frame of [...copy.keyframes ?? [], ...Object.values(copy._styk?.frameSources ?? {})]) for (const object of frame.objects ?? []) object.runtime_segments ??= [];
  return copy;
};
/** The steps a tape records for an editor to run: the probes that read the editor's own views are run too,
 * and compared with what the recording read. */
const probes = {
  '@frame': editor => JSON.stringify(snapshotPoseFrame(editor.evaluatedFrame)),
  '@motionFrame': editor => JSON.stringify(snapshotPoseFrame((editor._drag?.motionPath ? editor._drag.display?.frame : null) ?? editor.evaluatedFrame)),
  '@selection': editor => JSON.stringify(editor._selectionState()),
  '@restoreSelection': (editor, selection) => editor._restoreSelection(selection),
  // The camera the frame on show is shot through: the session's `shot`, else the frame's own.
  '@cameraAtTime': editor => editor._shown.shot() ?? editor.evaluatedFrame.camera,
};
/** A step of a tape on `editor`: `["@batch", label, steps]` groups its steps in one `movieclipBatch`. */
export const run = (editor, [name, ...args]) => {
  if (name === '@batch') {
    let last;
    return editor.movieclipBatch(args[0], () => { for (const step of args[1]) last = run(editor, step); return last; });
  }
  if (Object.hasOwn(probes, name)) return probes[name](editor, ...args.map(decode));
  return editor[name.replace(/^@/, '')](...recordedCall(name, args).map(decode));
};
const supported = scenario => scenario.steps.every(call => Array.isArray(call) && (!call[0].startsWith('@') || ['@seek', '@select', '@batch', ...Object.keys(probes)].includes(call[0])));
const sha = text => createHash('sha256').update(text).digest('hex');
/** The display frame of a saved origin motion on a native document differs from the editor's by an ulp. */
const floatsDiffer = new Set(['origin-motion-saved-layout-native', 'origin-motion-saved-support-native']);

/** What a replay counts. */
const nothing = () => ({tapes: 0, steps: 0, native: 0, refusedSteps: 0, refusedCalls: {}, frontiers: {}, unnamedErrors: {}, failures: []});
/** Adds the counts of one replay to `total`. */
const add = (total, part) => {
  for (const [key, value] of Object.entries(part)) {
    if (Array.isArray(value)) total[key].push(...value);
    else if (typeof value === 'number') total[key] += value;
    else for (const [name, count] of Object.entries(value)) total[key][name] = (total[key][name] ?? 0) + count;
  }
};

/** Replays one tape in this process. `legacy`: with Pivot's cache on every pose (the recordings' poses have none: the engine's own document
 * is checked against the read view there). */
async function replay({where, name}, legacy) {
  let tapes = 0, steps = 0, native = 0, refusedSteps = 0;
  const refusedCalls = {}, frontiers = {}, unnamedErrors = {};
  const failures = [];
  const scenario = JSON.parse(readFileSync(new URL(name, where), 'utf8'));
  if (!supported(scenario)) return nothing();
  const reference = JSON.parse(readFileSync(new URL(name.replace('.scenario.json', '.reference.json'), where), 'utf8'));
  const loaded = typeof scenario.document === 'string' ? JSON.parse(readFileSync(new URL(scenario.document, where), 'utf8')) : scenario.document;
  const document = legacy ? withCache(loaded) : loaded;
  const options = {demo: false, ...scenario.editor};
  let made;
  try { made = await ownedEditor(options, document); } catch { return nothing(); }
  const {editor: owned, owner, setDraws} = made;
  owned.autoKey = Boolean(scenario.editor?.autoKey);
  const events = [];
  owned.addEventListener('change', event => events.push(plain(event.detail ?? null)));
  const label = step => `${scenario.name ?? name} step ${step}`;
  const frontier = [], unnamed = [];
  // The recorded document of the step: kept as text only where it changed.
  let recorded = reference.steps[0].document, previous = reference.steps[0];
  const check = (index, call, wanted) => {
    const where = `${label(index)} ${call?.[0] ?? 'start'}`;
    if (wanted.document !== undefined) recorded = wanted.document;
    // A pose with the legacy cache is edited by materializing what it holds (lengths, bends): another
    // document than the recording's, whose poses have none. The engine's own is checked against the read view.
    if (legacy) return;
    let text = json(owned.report);
    // The effect parameters added since the recordings, at their defaults, are not in them (support/recorded.mjs).
    if (sha(text) !== wanted.documentSha) text = asRecorded(text);
    if (sha(text) !== wanted.documentSha) sameText(text, recorded, `${where}: document`);
    same({...state(owned), layerRevision: owned.layerRevision, nextFrameIdentity: owned._nextFrameIdentity, nextUid: owned._nextUid,
      ...Object.fromEntries(Object.entries(owned._selectionState()).filter(([key]) => ['polygonSelection', 'segmentIds', 'branch'].includes(key)))}, wanted.state, `${where}: state`);
  };
  try {
    check(0, null, reference.steps[0]);
    for (const [index, call] of scenario.steps.entries()) {
      const wanted = reference.steps[index + 1];
      let ownedError, ownedMessage, result, drawn = 0;
      const draws = wanted.draws ?? [];
      setDraws(draws.map(pair => [...pair]));
      events.length = 0;
      let refused = null;
      try { ({result} = withDraws(() => run(owned, call), () => draws[drawn++]?.[1])); } catch (error) {
        // Beyond what the engine edits (a state it refuses): the recording says what the editor did there.
        if (error.reason) {
          refusedSteps++;
          const idle = wanted.document === undefined && JSON.stringify(wanted.state) === JSON.stringify(previous.state) && !(wanted.events ?? []).length;
          if (!idle) { frontier.push(error.reason); break; }
          refused = error.reason;
        } else {
          ownedError = error.unnamed ?? error.messageKey ?? error.message;
          ownedMessage = error.message;
          if (error.unnamed) unnamed.push(error.unnamed);
        }
      }
      if (refused) {
        // The recording changed nothing there, and neither did the refusal.
        check(index + 1, call, wanted);
        previous = wanted; steps++;
        continue;
      }
      previous = wanted;
      const wantedError = wanted.error ? wanted.error.key ?? wanted.error.message : undefined;
      assert.equal(ownedError, wantedError, `${label(index + 1)} ${call[0]}: error`);
      if (wanted.error && !legacy && !unnamed.length && ownedMessage !== wanted.error.message) assert.fail(`${label(index + 1)} ${call[0]}: the error says "${ownedMessage}", the recording "${wanted.error.message}"`);
      check(index + 1, call, wanted);
      // The stage, playback and exports draw what the engine holds: it holds the editor's revision after every call.
      assert.ok(holdsRevision(registeredEngine(), owned.revision), `${label(index + 1)} ${call[0]}: the engine holds revision ${owned.revision}`);
      steps++;
      if (legacy) continue;
      sameText(eventText(events), eventText(wanted.events), `${label(index + 1)} ${call[0]}: change events`);
      if (Object.hasOwn(probes, call[0]) && !(call[0] === '@motionFrame' && floatsDiffer.has(scenario.name))) sameText(JSON.stringify(plain(result ?? null)), JSON.stringify(wanted.result), `${label(index + 1)} ${call[0]}: what it read`);
    }
    for (const key of unnamed) unnamedErrors[`${scenario.name}: ${key}`] = (unnamedErrors[`${scenario.name}: ${key}`] ?? 0) + 1;
    for (const reason of frontier) frontiers[`${scenario.name}: ${reason}`] = (frontiers[`${scenario.name}: ${reason}`] ?? 0) + 1;
    // Undoing everything reaches the start of the history, and redoing everything its end.
    let guard = 1000;
    while (owned.canUndo && guard--) owned.undo();
    assert.equal(owned.canUndo, false, `${label('undo all')}: the engine's history is as long`);
    while (owned.canRedo && guard--) owned.redo();
    assert.equal(owned.canRedo, false, `${label('redo all')}: the engine's history is as long`);
    assert.ok(holdsRevision(registeredEngine(), owned.revision), `${label('redo all')}: the engine holds revision ${owned.revision}`);
    tapes++;
  } catch (error) {
    if (process.env.OWNER_TAPE) console.log(error.stack, JSON.stringify(owner.refused));
    failures.push(`${String(error.message).includes(scenario.name ?? name) ? '' : (scenario.name ?? name) + ': '}${String(error.message).split('\n')[0].slice(0, 420)}` + (owner.broken ? ` [session: ${owner.broken.slice(0, 300)}]` : ''));
  } finally {
    native += owner.native;
    for (const [key, count] of Object.entries(owner.refused ?? {})) refusedCalls[key] = (refusedCalls[key] ?? 0) + count;
    owner.release();
  }
  return {tapes, steps, native, refusedSteps, refusedCalls, frontiers, unnamedErrors, failures};
}

/** Replays every tape in a few processes and adds up what they counted. */
export async function replayTapes({legacy}) {
  const total = nothing(), processes = Math.max(2, Math.min(6, Math.floor(os.availableParallelism() / 2), scenarios.length));
  let next = 0, answered = 0;
  // `node --test` tells its files to report in its own format; these processes are no test files.
  const {NODE_TEST_CONTEXT, ...env} = process.env;
  await Promise.all(Array.from({length: processes}, () => new Promise((resolve, reject) => {
    const child = fork(fileURLToPath(import.meta.url), [], {env, stdio: ['ignore', process.env.OWNER_TAPE ? 'inherit' : 'ignore', 'inherit', 'ipc'],
      execArgv: ['--import', new URL('./register-engine.mjs', import.meta.url).href]});
    const give = () => { if (next < scenarios.length) child.send({replay: next++, legacy, recordLimit: testRecordLimit()}); else child.disconnect(); };
    child.on('message', part => { if (part.counts) { answered++; add(total, part.counts); } give(); });
    child.once('error', reject);
    child.once('exit', code => { if (code === 0) resolve(); else reject(new Error(`A process replaying tapes stopped with code ${code}.`)); });
  })));
  assert.equal(answered, scenarios.length, 'every tape was replayed');
  return total;
}

if (process.send && process.argv[1] === fileURLToPath(import.meta.url)) {
  process.on('message', async ({replay: at, legacy, recordLimit}) => {
    if (recordLimit !== testRecordLimit()) limitTestRecords(recordLimit);
    process.send({counts: await replay(scenarios[at], legacy)});
  });
  process.send({ready: true});
}
