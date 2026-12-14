// End to end: the isolated desktop editor, a disposable debug emulator, then a different desktop process.
// This script never installs an APK, clears app storage, uses a default adb device or touches a physical phone.
import assert from 'node:assert/strict';
import {spawn, spawnSync} from 'node:child_process';
import {copyFile, mkdir, readFile, writeFile} from 'node:fs/promises';
import {setTimeout as delay} from 'node:timers/promises';
import {parseArgs} from 'node:util';
import path from 'node:path';
import {inspectMedia} from './media.mjs';
import {confirm, confirmFormats, confirmPivot, confirmProvider, confirmSound, digest, frameName, makeCadence, prepare, root, saveJson, scratch} from './desktop.mjs';

const {values} = parseArgs({options: {
  adb: {type: 'string', default: 'adb'}, port: {type: 'string'}, serial: {type: 'string'}, avd: {type: 'string'},
  desktop: {type: 'string', default: root}, fixture: {type: 'string'}, phase: {type: 'string', default: 'all'},
}});
const {adb, serial, avd, port, phase} = values;
assert.ok(/^\d{1,5}$/.test(port ?? '') && Number(port) > 0 && Number(port) < 65536, 'Pass --port for your dedicated adb server');
const address = ['-P', port, '-s', serial];
assert.match(serial ?? '', /^emulator-[0-9]+$/, 'Pass --serial emulator-PORT (physical phones are not supported)');
assert.match(avd ?? '', /^[a-zA-Z0-9_.-]+$/, 'Pass --avd NAME for your disposable emulator');
assert.ok(['all', 'preferences', 'providers', 'stress', 'graphics', 'edit', 'media', 'formats', 'sound'].includes(phase), 'Unknown --phase');
const app = 'com.stykanimate.app', runner = app + '.test/androidx.test.runner.AndroidJUnitRunner';
const desktop = path.resolve(values.desktop);
const {id, dir} = await scratch();
const remote = 'files/android-qa/' + id;
const adbOptions = {windowsHide: true, timeout: 30000, maxBuffer: 8 * 1024 * 1024};

function device(args, options = {}) {
  const result = spawnSync(adb, [...address, ...args], {...adbOptions, ...options});
  if (result.error) throw result.error;
  assert.equal(result.status, 0, 'adb ' + args.join(' ') + ': ' + (result.stderr?.toString() || result.stdout?.toString()));
  return result.stdout;
}
const command = (...args) => device(args).toString('utf8').trim();
const shell = (...args) => command('shell', ...args);
const runAs = (...args) => shell('run-as', app, ...args);
const pull = name => device(['exec-out', 'run-as', app, 'cat', remote + '/' + name]);

function disposable() {
  assert.equal(command('get-state'), 'device');
  assert.equal(shell('getprop', 'ro.kernel.qemu'), '1', 'Not an emulator');
  const name = command('emu', 'avd', 'name').split(/\r?\n/)[0].trim();
  assert.equal(name, avd, 'Wrong emulator; no actions taken');
  assert.equal(shell('getprop', 'sys.boot_completed'), '1', 'Wait for boot');
  assert.match(runAs('pwd'), /\/com\.stykanimate\.app$/);
  assert.ok(shell('pm', 'list', 'instrumentation', app).includes('instrumentation:' + runner), 'Install both matching debug APKs first');
}

function put(name, bytes) {
  // ADB on Windows can treat a binary 0x1a as EOF even with -T. Transport ASCII only, then
  // validate the entire decoded payload by reading it back. No public shared-storage copy.
  assert.ok(['Walker.styk', 'Long.styk', 'Cadence.styk', 'pose-native.json'].includes(name));
  const remoteWrite = "run-as " + app + " sh -c 'base64 -d > " + remote + '/' + name + "'";
  device(['shell', '-T', remoteWrite], {input: bytes.toString('base64') + '\n'});
  assert.equal(digest(pull(name)), digest(bytes), 'ADB handoff changed ' + name);
}

async function setup() {
  disposable();
  let reference;
  if (values.fixture) {
    // Reuse only a desktop-generated, read-only snapshot from this checkout, never someone's project.
    assert.match(values.fixture, /^[0-9a-f]{16}$/);
    const prior = path.join(root, 'tmp', 'android-qa-' + values.fixture);
    reference = JSON.parse(await readFile(path.join(prior, 'desktop.json'), 'utf8'));
    for (const name of ['Walker.styk', 'Long.styk']) await copyFile(path.join(prior, name), path.join(dir, name));
    await mkdir(path.join(dir, 'original'));
    for (let tick = 0; tick < reference.project.ticks; tick++) {
      const file = path.join('original', frameName(tick));
      await copyFile(path.join(prior, file), path.join(dir, file));
    }
    await saveJson(path.join(dir, 'desktop.json'), reference);
  } else {
    reference = await prepare(desktop, dir);
  }
  assert.equal(reference.version, '1.3.2');
  assert.equal(reference.project.ticks, 48);
  disposable();
  runAs('mkdir', '-p', remote);
  for (const [name, fixture] of [['Walker.styk', reference.saved.small], ['Long.styk', reference.saved.long]]) {
    const bytes = await readFile(path.join(dir, name));
    assert.equal(digest(bytes), fixture.sha256);
    put(name, bytes);
  }
  if (phase === 'media') {
    const second = await makeCadence(desktop, dir);
    assert.deepEqual([second.ticks, second.fps], [144, 30]);
    await saveJson(path.join(dir, 'cadence.json'), second);
    disposable();
    put('Cadence.styk', await readFile(path.join(dir, 'Cadence.styk')));
  }
  const pose = await readFile(path.join(root, 'engine/crates/styk-eval/tests/fixtures/vfx/pose-native.json'));
  put('pose-native.json', pose);
  return {id, serial, avd, port, api: shell('getprop', 'ro.build.version.sdk'), abi: shell('getprop', 'ro.product.cpu.abi'),
    desktop: reference.version, desktopEngine: reference.engine};
}

async function instrument(method, marker = method) {
  disposable();
  const args = [...address, 'shell', 'am', 'instrument', '-w', '-e', 'class', app + '.qa.RoundTripTest#' + method,
    '-e', 'stykQa', id, runner];
  const child = spawn(adb, args, {windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'], timeout: 360000});
  let text = '', stopped = false, ended = false;
  const collect = chunk => { text += chunk.toString('utf8'); };
  child.stdout.on('data', collect);
  child.stderr.on('data', collect);
  const completed = new Promise((resolve, reject) => {
    child.once('error', error => { ended = true; reject(error); });
    child.once('close', code => { ended = true; resolve(code); });
  });
  const file = marker + '.json';
  if (method === 'edit') {
    // Only interrupt the still-running test after the background callback persisted a copy.
    while (!ended) {
      await delay(500);
      if (ended) break;
      const probe = spawnSync(adb, [...address, 'shell', 'run-as', app, 'cat', remote + '/' + file], adbOptions);
      if (probe.status !== 0) continue;
      const report = JSON.parse(probe.stdout.toString('utf8'));
      disposable();
      assert.equal(shell('pidof', app), String(report.pid), 'Instrumentation PID changed before force-stop');
      shell('am', 'force-stop', app);
      stopped = true;
      break;
    }
  }
  const code = await completed;
  await writeFile(path.join(dir, method + '.log'), text);
  if (method === 'edit') {
    assert.ok(stopped, 'Failed before the force-stop handshake: ' + text);
    const probe = spawnSync(adb, [...address, 'shell', 'pidof', app], adbOptions);
    assert.equal(probe.status, 1, 'Force-stop did not remove the test process');
  } else {
    assert.equal(code, 0, text);
    assert.match(text, /OK \(1 test\)/, text);
  }
  const result = JSON.parse(pull(file).toString('utf8'));
  await saveJson(path.join(dir, file), result);
  console.log(method + ': ' + JSON.stringify(result));
  return result;
}

const summary = await setup();
const failures = [];
async function runStage(stage) {
  if (stage === 'sound') {
    const result = await instrument(stage);
    assert.equal(result.clips, 2);
    for (const file of ['Music.styk', 'Music.mp4', 'Tail.mp4']) {
      const bytes = pull(file);
      assert.equal(bytes.length, result[file]);
      await writeFile(path.join(dir, file), bytes, {flag: 'wx'});
    }
    const decoded = (name) => {
      const decode = spawnSync('ffmpeg', ['-v', 'error', '-i', path.join(dir, name), '-map', '0:a:0', '-f', 'f32le', '-ar', '48000', '-ac', '1', 'pipe:1'],
        {windowsHide: true, maxBuffer: 8 * 1024 * 1024});
      assert.equal(decode.status, 0, decode.stderr?.toString());
      return new Float32Array(decode.stdout.buffer, decode.stdout.byteOffset, decode.stdout.length / 4);
    };
    const samples = decoded('Music.mp4');
    const edge = decoded('Tail.mp4');
    const tail = {
      seconds: edge.length / 48000,
      first: edge.findIndex((value, i) => i >= 48000 && Math.abs(value) >= .02) / 48000,
      last: edge.findLastIndex(value => Math.abs(value) >= .02) / 48000,
      final10ms: Math.sqrt(edge.slice(95520, 96000).reduce((sum, n) => sum + n * n, 0) / 480)
    };
    assert.ok(Math.abs(tail.seconds - 2) <= .001 && Math.abs(tail.first - 1.5) <= .002 &&
      Math.abs(tail.last - 2) <= .002 && tail.final10ms > .08,
    'Missing or shifted final AAC samples: ' + JSON.stringify(tail));
    const rms = (a, b) => Math.sqrt(samples.slice(48000 * a, 48000 * b).reduce((s, n) => s + n * n, 0) / ((b - a) * 48000));
    const loud = rms(.32, .91), after = rms(1.3, 1.8), before = rms(.03, .17);
    const tone = samples.slice(48000 * .34, 48000 * .84);
    const hz = tone.reduce((n, v, i) => n + (v > 0 && tone[i - 1] <= 0 ? 2 : 0), 0);
    const first = samples.findIndex(value => Math.abs(value) >= .02) / 48000;
    const last = samples.findLastIndex(value => Math.abs(value) >= .02) / 48000;
    assert.ok(Math.abs(samples.length - 96000) <= 48, 'Expected a two-second audio track within one millisecond');
    assert.ok(Math.abs(first - .25) < .002 && Math.abs(last - 1) < .002,
      'AAC timeline is out of sync: ' + JSON.stringify({first, last}));
    assert.ok(loud > .08 && after < .005 && before < .005 && Math.abs(hz - 440) < 6,
      'Unexpected AAC placement or pitch: ' + JSON.stringify({loud, before, after, hz}));
    const desktopSound = await confirmSound(desktop, dir);
    summary.sound = {result, desktopSound, loud, before, after, hz, first, last, tail, duration: samples.length / 48000};
    await saveJson(path.join(dir, 'audio-comparison.json'), summary.sound);
  } else if (stage === 'formats') {
    const result = await instrument(stage);
    summary.formats = result;
    assert.deepEqual([result.frames, result.selectedTick, result.dirtyTicks], [48, 18, 49]);
    for (const file of ['Frame.png', 'Walker.stkz', 'Selection.stkz', 'Frames.zip', 'Copy.styk', 'Project.styk']) {
      const bytes = pull(file);
      assert.equal(bytes.length, result[file]);
      await writeFile(path.join(dir, file), bytes, {flag: 'wx'});
    }
    assert.deepEqual(pull('Walker.styk'), await readFile(path.join(dir, 'Walker.styk')));
    await mkdir(path.join(dir, 'mobile'));
    for (let tick = 0; tick < result.frames; tick++) {
      const name = frameName(tick);
      await writeFile(path.join(dir, 'mobile', name), pull('wire-2/' + name), {flag: 'wx'});
    }
    summary.desktopFormats = await confirmFormats(desktop, dir);
  } else if (stage === 'media') {
    const result = await instrument(stage);
    summary.media = result;
    assert.deepEqual([result.pivotCards, result.pivotTicks, result.pivotFps], [24, 48, 24]);
    for (const file of ['Walker.gif', 'Walker.mp4', 'Walker.piv', 'Cadence.gif']) {
      const bytes = pull('media/' + file);
      assert.equal(bytes.length, result[file].bytes);
      await writeFile(path.join(dir, file), bytes, {flag: 'wx'});
    }
    const checks = inspectMedia(dir);
    summary.decoded = checks;
    await saveJson(path.join(dir, 'decoded.json'), checks);
    console.log('Decoded: ' + JSON.stringify(checks));
    summary.desktopPivot = await confirmPivot(desktop, dir);
    assert.ok(Object.values(checks).every(item => item.cadence && item.content !== false), 'Media timing or imagery mismatch');
  } else if (stage === 'preferences') {
    summary.preferences = await instrument(stage);
    summary.preferencesReload = await instrument('preferencesReload');
    assert.notEqual(summary.preferences.pid, summary.preferencesReload.pid);
  } else if (stage === 'providers') {
    summary.providers = await instrument(stage);
    assert.equal(summary.providers.refusals, 1);
    assert.equal(summary.providers.providerWrites, 3);
    const saved = [
      ['SavedAs.styk', summary.providers.firstBytes], ['SavedAgain.styk', summary.providers.secondBytes],
      ['RefusedCopy.styk', summary.providers.backupBytes], ['Retried.styk', summary.providers.retryBytes],
    ];
    for (const [file, size] of saved) {
      const bytes = pull(file);
      assert.equal(bytes.length, size);
      await writeFile(path.join(dir, file), bytes, {flag: 'wx'});
    }
    summary.desktopProvider = await confirmProvider(desktop, dir);
  } else if (stage !== 'edit') {
    summary[stage] = await instrument(stage);
  } else {
    summary.edit = await instrument('edit', 'stopped');
    summary.recovery = await instrument('recover', 'recovered');
    assert.notEqual(summary.edit.pid, summary.recovery.pid);
    const edited = pull('Edited.styk');
    assert.equal(edited.subarray(0, 4).toString('ascii'), 'STYK');
    assert.deepEqual(pull('Walker.styk'), edited);
    await writeFile(path.join(dir, 'Edited.styk'), edited);
    await mkdir(path.join(dir, 'mobile'));
    for (let tick = 0; tick < summary.edit.images; tick++) {
      const name = frameName(tick), bytes = pull('images/' + name);
      assert.equal(bytes.subarray(0, 8).toString('hex'), '89504e470d0a1a0a', name);
      await writeFile(path.join(dir, 'mobile', name), bytes);
    }
    await saveJson(path.join(dir, 'device.json'), summary);
    const result = await confirm(desktop, dir);
    summary.reopened = result.reopened;
    summary.comparedFrames = result.draw.ticks;
  }
}
for (const stage of ['media', 'formats', 'sound'].includes(phase) ? [phase] : ['preferences', 'providers', 'stress', 'graphics', 'edit']) {
  if (phase !== 'all' && phase !== stage) continue;
  try {
    await runStage(stage);
  } catch (error) {
    failures.push({stage, message: error.message});
    console.error('Failed ' + stage + ': ' + error.message);
  }
  await saveJson(path.join(dir, 'device.json'), {...summary, failures});
}
assert.equal(failures.length, 0, 'Inspect device.json and per-stage logs in ' + dir);
await saveJson(path.join(dir, 'passed.json'), summary);
console.log('Passed ' + phase + ' on ' + avd + '. Evidence: ' + dir);
