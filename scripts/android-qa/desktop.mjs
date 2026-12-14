// A real Desktop editor session, with only the native file chooser replaced.
// Run this module directly for the offline desktop gate; roundtrip.mjs adds Android.
import assert from 'node:assert/strict';
import {createHash, randomBytes} from 'node:crypto';
import {mkdir, mkdtemp, readFile, writeFile} from 'node:fs/promises';
import {pathToFileURL} from 'node:url';
import path from 'node:path';
import {_electron as electron} from '../../tests/support/playwright.mjs';

export const root = path.resolve(import.meta.dirname, '../..');
export const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const json = async file => JSON.parse(await readFile(file, 'utf8'));
export const saveJson = (file, data) => writeFile(file, JSON.stringify(data, null, 2) + '\n');

export async function scratch() {
  const id = randomBytes(8).toString('hex');
  const dir = path.join(root, 'tmp', 'android-qa-' + id);
  await mkdir(path.dirname(dir), {recursive: true});
  await mkdir(dir);
  console.log('QA scratch: ' + dir);
  return {id, dir};
}

async function editor(appRoot, dir, run) {
  const profile = await mkdtemp(path.join(dir, 'profile-'));
  await saveJson(path.join(profile, 'stats-state.json'), {v: 1, enabled: false, noticeSeen: true});
  const env = {...process.env, STYK_BACKGROUND_WINDOW: '1', STYK_USER_DATA_DIR: profile,
    STYK_LIBRARY_DIR: path.join(profile, 'library'), STYK_STARTUP_VIEW: 'editor'};
  delete env.ELECTRON_RUN_AS_NODE;
  const app = await electron.launch({cwd: appRoot, args: [appRoot], env, timeout: 120000});
  const errors = [];
  try {
    await app.evaluate(({dialog}) => {
      dialog.showMessageBox = async () => ({response: 2, checkboxChecked: false});
      dialog.showSaveDialog = async () => {
        if (!globalThis.qaDestination) throw new Error('Unexpected save dialog');
        const filePath = globalThis.qaDestination;
        delete globalThis.qaDestination;
        return {filePath, canceled: false};
      };
    });
    const page = await app.firstWindow({timeout: 120000});
    page.on('pageerror', e => errors.push(e.message));
    await page.waitForFunction(() => window.styk?.ready && !!window.styk.state.documentToken, undefined, {timeout: 120000});
    await page.evaluate(() => {
      const dismiss = () => document.querySelectorAll('dialog.release-splash[open]').forEach(d => d.close());
      dismiss();
      new MutationObserver(dismiss).observe(document.body, {subtree: true, attributes: true, childList: true, attributeFilter: ['open']});
    });
    const result = await run(page, app);
    assert.deepEqual(errors, [], 'Desktop renderer errors: ' + errors.join('; '));
    return result;
  } finally {
    await app.close();
  }
}

async function make(page, app, file, name, cycles, compact = false) {
  await app.evaluate((_, destination) => { globalThis.qaDestination = destination; }, file);
  const output = await page.evaluate(async ({name, cycles, compact}) => {
    const {createDemo, createObject} = await import('/src/demo.mjs');
    const report = createDemo();
    report._styk.name = name;
    report._styk.androidQa = {preserve: 'desktop/mobile/desktop', cycles};
    const keys = report.keyframes;
    // The animation ends at its last key. Put the final hold on the penultimate key so both the
    // raw duration sum and the editor's last-key-inclusive tick count are exactly 48 per cycle.
    keys.at(-2).duration_raw = 3;
    keys.at(-1).duration_raw = 1;
    if (cycles > 1) report.keyframes = Array.from({length: cycles}, () => structuredClone(keys)).flat();
    if (compact) {
      // Use another integer rate with non-integral frame delays on GIF's
      // centisecond clock. Keep it small: a GIF encoder can keep every RGBA frame in RAM.
      report.canvas_width = 320;
      report.canvas_height = 180;
      report.fps = 30;
      for (const key of report.keyframes) key.objects = key.objects.map(obj =>
        createObject(report.figure_types.find(f => f.figure_type_id === obj.figure_type_id), obj.unique_id,
          obj.root_x / 3, obj.root_y / 3, {object_slot: obj.object_slot, scale: 1 / 3, angles: obj.angles}));
    }
    window.styk.editor.load(report, name);
    const saved = await window.styk.actions['save-as']();
    return {saved, repairs: window.styk.state.lastExport?.engine?.repairs ?? 0, dirty: window.styk.editor.dirty};
  }, {name, cycles, compact});
  assert.equal(output.saved, true, 'Desktop Save As did not complete');
  assert.equal(output.dirty, false, 'Desktop Save As left an unsaved project');
  assert.equal(output.repairs, 0, 'Fixture needed a repair');
  const bytes = await readFile(file);
  assert.equal(bytes.subarray(0, 4).toString('ascii'), 'STYK');
  return {...output, bytes: bytes.length, sha256: digest(bytes)};
}

export async function makeCadence(appRoot, dir) {
  const file = path.join(dir, 'Cadence.styk');
  const saved = await editor(appRoot, dir, (page, app) => make(page, app, file, 'Cadence', 3, true));
  const {readNativeDocument} = await import(pathToFileURL(path.join(appRoot, 'scripts/read-native-document.mjs')).href);
  const doc = await readNativeDocument(file);
  assert.deepEqual([doc.canvas_width, doc.canvas_height, doc.keyframes.length], [320, 180, 72]);
  assert.equal(doc.fps, 30);
  return {...saved, fps: doc.fps, ticks: doc.keyframes.reduce((n, k) => n + k.duration_raw, 0)};
}

async function inspect(appRoot, file) {
  const {readNativeDocument} = await import(pathToFileURL(path.join(appRoot, 'scripts/read-native-document.mjs')).href);
  const doc = await readNativeDocument(file);
  assert.deepEqual([doc.canvas_width, doc.canvas_height, doc.fps], [960, 540, 24]);
  assert.ok(doc.keyframes.length > 0);
  return doc;
}

async function open(page, file, doc) {
  const token = await page.evaluate(() => window.styk.state.documentToken);
  await page.locator('#file-input').setInputFiles(file);
  await page.waitForFunction(before => {
    const {editor, state} = window.styk;
    return !state.importing && state.documentToken !== before && editor.report?.keyframes?.length > 0;
  }, token, {timeout: 90000});
  const result = await page.evaluate(() => {
    const {editor} = window.styk;
    return {dirty: editor.dirty, frames: editor.report.keyframes.length, figures: editor.report.figure_types.length, fps: editor.report.fps,
      objectCount: [...new Set(editor.report.keyframes.map(k => k.objects.length))],
      usedTypes: [...new Set(editor.report.keyframes.flatMap(k => k.objects.map(o => o.figure_type_id)))].length,
      ticks: editor.totalTicks, marker: editor.report._styk?.androidQa};
  });
  if (doc) {
    assert.equal(result.dirty, false, 'Opening the desktop document marked it dirty');
    assert.deepEqual(result.marker, doc._styk.androidQa);
    assert.equal(result.figures, 3);
  }
  // The PIV loader can add the editor's unused default figure definition. Check the actual actors.
  assert.deepEqual(result.objectCount, [3], JSON.stringify(result));
  assert.equal(result.usedTypes, 3, JSON.stringify(result));
  assert.equal(result.fps, 24);
  return result;
}

// Keep uncompressed colours in the browser: only PNGs and summary counts cross the Playwright boundary.
async function render(page, dir, stem, ticks, compare) {
  const dest = path.join(dir, stem);
  await mkdir(dest);
  const result = await page.evaluate(async ({ticks, stem, compare}) => {
    const {createExportFrameRenderer} = await import('/src/engine/engine-export.mjs');
    const {editor, state} = window.styk;
    const {canvas_width: width, canvas_height: height} = editor.report;
    const renderer = createExportFrameRenderer({width, height, smoothing: 'edges', getRevision: () => editor.revision},
      {stage: state.renderer, revision: editor.revision, range: [0, ticks - 1]});
    const pixels = async blob => {
      const bitmap = await createImageBitmap(blob);
      if (bitmap.width !== width || bitmap.height !== height) throw new Error('Render size diverged');
      const ctx = new OffscreenCanvas(width, height).getContext('2d', {willReadFrequently: true});
      ctx.drawImage(bitmap, 0, 0); bitmap.close();
      return ctx.getImageData(0, 0, width, height).data;
    };
    const differences = [];
    let darkMin = Infinity;
    try {
      await renderer.load(editor.report);
      for (let tick = 0; tick < ticks; tick++) {
        const {blob} = await renderer.renderNativeTick(tick, {preserveAlpha: true});
        const data = await pixels(blob), bytes = new Uint8Array(await blob.arrayBuffer());
        let binary = '', dark = 0;
        for (let i = 0; i < bytes.length; i += 32768) binary += String.fromCharCode(...bytes.subarray(i, i + 32768));
        for (let i = 0; i < data.length; i += 4) {
          if (data[i] < 100 && data[i + 1] < 100 && data[i + 2] < 100 && data[i + 3] > 128) dark++;
        }
        darkMin = Math.min(darkMin, dark);
        await window.qaFrame(stem, tick, btoa(binary));
        for (const reference of compare) {
          const saved = await window.qaReference(reference, tick);
          const other = await pixels(new Blob([Uint8Array.from(atob(saved), c => c.charCodeAt(0))], {type: 'image/png'}));
          let changed = 0, maximum = 0, raw = 0, beyond = 0, solid = 0;
          const levels = new Uint8Array(width * height);
          for (let i = 0; i < data.length; i += 4) {
            let peak = 0;
            for (let c = i; c < i + 4; c++) {
              const d = Math.abs(data[c] - other[c]);
              peak = Math.max(peak, d);
            }
            if (peak) changed++;
            levels[i / 4] = peak;
            raw += peak;
            if (peak > 2) beyond += peak;
            maximum = Math.max(maximum, peak);
          }
          // D13, exactly as defined in engine/crates/styk-android/src/parity.rs. Report exact mismatches too.
          for (let y = 1; y < height - 1; y++) {
            for (let x = 1; x < width - 1; x++) {
              const i = y * width + x;
              if (levels[i] <= 32) continue;
              let block = true;
              for (let dy = -1; dy <= 1; dy++) {
                for (let dx = -1; dx <= 1; dx++) if (levels[i + dy * width + dx] <= 32) block = false;
              }
              if (block) solid++;
            }
          }
          const mean = beyond / levels.length;
          differences.push({tick, reference, changed, maximum, solid, mean, raw: raw / levels.length,
            passes: solid === 0 && mean <= 0.25});
        }
      }
      return {backend: renderer.stats.engine?.backend, ticks, width, height, darkMin, differences};
    } finally { renderer.dispose(); }
  }, {ticks, stem, compare});
  assert.ok(result.darkMin > 100, 'Missing artwork in a desktop frame');
  return result;
}

export const frameName = tick => String(tick).padStart(4, '0') + '.png';

async function frames(page, dir) {
  const frame = (stem, tick) => {
    assert.ok(['original', 'desktop', 'mobile', 'pivot'].includes(stem) && Number.isInteger(tick));
    return path.join(dir, stem, frameName(tick));
  };
  await page.exposeFunction('qaFrame', (stem, tick, bytes) => writeFile(frame(stem, tick), Buffer.from(bytes, 'base64'), {flag: 'wx'}));
  await page.exposeFunction('qaReference', (stem, tick) => readFile(frame(stem, tick), 'base64'));
}

export async function prepare(appRoot, dir) {
  const version = (await json(path.join(appRoot, 'package.json'))).version;
  assert.equal(version, '1.3.2', 'Use the unmodified v1.3.2 desktop as reference');
  const engine = await json(path.join(appRoot, 'src/engine/pkg/build-info.json'));
  assert.equal(engine.profile, 'wasm', 'Use a release WASM build');
  const file = path.join(dir, 'Walker.styk'), longFile = path.join(dir, 'Long.styk');
  const saved = await editor(appRoot, dir, async (page, app) => ({
    small: await make(page, app, file, 'Walker', 1),
    long: await make(page, app, longFile, 'Long', 50),
  }));
  const doc = await inspect(appRoot, file), long = await inspect(appRoot, longFile);
  assert.deepEqual([doc.keyframes.length, long.keyframes.length], [24, 1200]);
  assert.equal(doc._styk?.androidQa?.cycles, 1, 'Extension marker missing from desktop source');
  const checked = await editor(appRoot, dir, async page => {
    await frames(page, dir);
    const project = await open(page, file, doc);
    const original = await render(page, dir, 'original', project.ticks, []);
    const stress = await open(page, longFile, long);
    return {project, original, stress};
  });
  assert.deepEqual([checked.project.ticks, checked.stress.ticks], [48, 2400]);
  assert.deepEqual([checked.project.frames, checked.stress.frames], [24, 1200]);
  const summary = {version, engine: engine.sha256, saved, ...checked};
  await saveJson(path.join(dir, 'desktop.json'), summary);
  return summary;
}

// Verify topology and the temporal map independently from pixels. A rasterized replacement
// could be visually identical yet no longer be an editable stick animation on the PC.
function editable(doc) {
  return {
    figures: doc.figure_types.map(f => ({id: f.figure_type_id, name: f.name,
      hierarchy: f.segments.map(s => [s.segment_id, s.parent_id, s.segment_kind])})),
    keys: doc.keyframes.map(k => ({duration: k.duration_raw,
      objects: k.objects.map(o => [o.unique_id, o.figure_type_id])})),
  };
}

/** A Save As from a read-only handoff, then a Save to its new destination after undo. */
export async function confirmProvider(appRoot, dir) {
  const source = await inspect(appRoot, path.join(dir, 'Walker.styk'));
  const check = async (page, name, ticks) => {
    const file = path.join(dir, name);
    const doc = await inspect(appRoot, file);
    assert.deepEqual(doc._styk?.androidQa, source._styk.androidQa, 'Provider file lost extension data');
    assert.deepEqual(editable(doc).figures, editable(source).figures, 'Provider file lost an editable rig');
    const opened = await open(page, file, doc);
    // Compare the editor's evaluated duration, not a sum of stored poses.
    // In Advanced mode two tracks can have keys at different times.
    assert.equal(opened.ticks, ticks, JSON.stringify(opened));
    return opened;
  };
  return editor(appRoot, dir, async page => ({
    first: await check(page, 'SavedAs.styk', 49),
    second: await check(page, 'SavedAgain.styk', 48),
    localAfterRefusal: await check(page, 'RefusedCopy.styk', 49),
    retried: await check(page, 'Retried.styk', 49),
  }));
}

/** Validate the phone's embedded clips in an independent desktop process, not the APK's reader. */
export async function confirmSound(appRoot, dir) {
  const file = path.join(dir, 'Music.styk');
  const source = await inspect(appRoot, file);
  const check = ({tracks, assets}) => {
    assert.equal(tracks.length, 1);
    const clips = [...tracks[0].clips].sort((a, b) => a.start - b.start);
    assert.deepEqual(clips.map(c => c.start), [.25, .5]);
    assert.deepEqual(clips.map(c => c.duration), [.25, .5]);
    assert.deepEqual(clips.map(c => c.gain), [.75, .75]);
    assert.equal(Object.keys(assets).length, 1);
    assert.ok(clips.every(c => assets[c.assetId]));
    return {duration: clips.reduce((s, c) => s + c.duration, 0), count: clips.length};
  };
  const expected = check(source._styk.audio);
  await editor(appRoot, dir, async page => {
    await frames(page, dir);
    const reopened = await open(page, file, source);
    assert.equal(reopened.ticks, 48);
    const result = await page.evaluate(() => {
      const {tracks, assets} = window.styk.editor.report._styk.audio;
      return {tracks, assets: Object.fromEntries(Object.keys(assets).map(id => [id, true]))};
    });
    assert.deepEqual(check(result), expected);
  });
  return expected;
}

/** Confirm the direct export, UI bundle and selected figure with the desktop reader/renderer. */
export async function confirmFormats(appRoot, dir) {
  const source = await inspect(appRoot, path.join(dir, 'Walker.styk'));
  const png = await readFile(path.join(dir, 'Frame.png'));
  assert.deepEqual(png, await readFile(path.join(dir, 'mobile', frameName(18))));
  const hierarchy = editable(source).figures[0];
  const expected = source.keyframes[9].objects.find(o => o.unique_id === 1);
  for (const name of ['Walker.stkz', 'Selection.stkz']) {
    const figure = await inspect(appRoot, path.join(dir, name));
    assert.deepEqual([figure._styk.libraryKind, figure.keyframes.length, figure.keyframes[0].objects.length], ['figure', 1, 1]);
    assert.deepEqual(editable(figure).figures, [hierarchy]);
    const pose = figure.keyframes[0].objects[0];
    assert.equal(pose.unique_id, expected.unique_id);
    for (const key of ['root_x', 'root_y']) assert.ok(Math.abs(pose[key] - expected[key]) < 0.001, 'Unexpected selected pose ' + key);
  }
  const result = await editor(appRoot, dir, async page => {
    await frames(page, dir);
    await open(page, path.join(dir, 'Walker.styk'), source);
    const draw = await render(page, dir, 'desktop', 48, ['mobile']);
    const copies = [];
    for (const name of ['Copy.styk', 'Project.styk']) {
      const file = path.join(dir, name), doc = await inspect(appRoot, file);
      assert.deepEqual(doc._styk.androidQa, source._styk.androidQa);
      assert.deepEqual(editable(doc).figures, editable(source).figures);
      const project = await open(page, file, doc);
      assert.equal(project.ticks, 49);
      copies.push(project);
    }
    return {draw, copies};
  });
  await saveJson(path.join(dir, 'format-comparison.json'), result);
  assert.ok(result.draw.differences.length === 48 && result.draw.differences.every(d => d.passes), 'PNG frame parity failed');
  return {copies: result.copies, checkedFrames: 48, figure: hierarchy.name};
}

/** PIV is a format conversion, not a native save. Check the editable timeline and every rendered pose. */
export async function confirmPivot(appRoot, dir) {
  const result = await editor(appRoot, dir, async page => {
    await frames(page, dir);
    const reopened = await open(page, path.join(dir, 'Walker.piv'), null);
    assert.deepEqual([reopened.frames, reopened.ticks, reopened.fps], [24, 48, 24]);
    const draw = await render(page, dir, 'pivot', reopened.ticks, ['original']);
    return {reopened, draw};
  });
  await saveJson(path.join(dir, 'pivot.json'), result);
  assert.ok(result.draw.differences.length === 48 && result.draw.differences.every(d => d.passes), 'Pivot poses failed D13; inspect pivot.json');
  return result.reopened;
}

export async function confirm(appRoot, dir) {
  const file = path.join(dir, 'Edited.styk'), doc = await inspect(appRoot, file);
  const source = await inspect(appRoot, path.join(dir, 'Walker.styk'));
  assert.deepEqual(doc._styk?.androidQa, source._styk.androidQa, 'Extension metadata lost');
  assert.deepEqual(editable(doc), editable(source), 'Editable rig or key timing changed in transit');
  const result = await editor(appRoot, dir, async page => {
    await frames(page, dir);
    const reopened = await open(page, file, doc);
    assert.equal(reopened.ticks, 48);
    const draw = await render(page, dir, 'desktop', reopened.ticks, ['original', 'mobile']);
    return {reopened, draw};
  });
  await saveJson(path.join(dir, 'comparison.json'), result);
  const original = result.draw.differences.filter(d => d.reference === 'original');
  assert.ok(original[0].changed > 100, 'A saved on-stage drag must change visible pixels');
  assert.ok(original.slice(2).every(d => d.changed === 0), 'An untouched frame changed; inspect comparison.json');
  const cross = result.draw.differences.filter(d => d.reference === 'mobile');
  assert.ok(cross.length === result.draw.ticks && cross.every(d => d.passes), 'Mobile/desktop failed D13; inspect comparison.json');
  return result;
}

if (process.argv[1] && path.resolve(process.argv[1]) === import.meta.filename) {
  const {dir} = await scratch();
  console.log(JSON.stringify(await prepare(path.resolve(process.argv[2] ?? root), dir), null, 2));
}
