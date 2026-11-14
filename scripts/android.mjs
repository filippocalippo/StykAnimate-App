/**
 * The Android build and its tests (docs/ANDROID.md):
 *
 *   node scripts/android.mjs engine [--abi arm64-v8a,x86_64]   libstyk_android.so for each ABI (npm run android:engine)
 *   node scripts/android.mjs build [--abi ABI,…] [--skip-engine] the library (both ABIs, or those named), the binding for this computer's JVM, then the Gradle project:
 *                                                               the debug library and test host, the instrumented tests' package and the
 *                                                               JVM tests, which call the binding (npm run android:build)
 *   node scripts/android.mjs test [--serial ID] [--repeat N] [--keep] [--gpu MODE] [--skip-build | --skip-engine] [--tests CLASS]
 *                                                               the instrumented tests on a device (npm run android:test): the library
 *                                                               built and packaged for the device's ABI only; --skip-engine packages the
 *                                                               library already built; --tests runs one class (or class#method)
 *   node scripts/android.mjs jvm [--tests PATTERN]              the binding for this computer's JVM, then every module's JVM tests: the
 *                                                               application core runs in them for real (StykCore.Platform.TEST), no device
 *                                                               (npm run android:jvm)
 *   node scripts/android.mjs native-test -p CRATE [--test NAME] [--lib] [--serial ID] [--abi ABI] [--file PATH]… [-- ARGS…]
 *                                                               a crate's Rust tests built for the device and run on it through adb
 *   node scripts/android.mjs gradle TASK…                       the project's Gradle wrapper, with the SDK set
 *   node scripts/android.mjs ui-test [--tests PATTERN]          the app's interface on the computer with the real core: its presenter and
 *                                                               flow tests (npm run android:ui-test; docs/ANDROID-INTERFACE.md, level 1)
 *   node scripts/android.mjs shots [--record | --compare]       the app's screenshots, every screen at every size and theme, written to
 *                                                               android/app/build/shots/ (npm run android:shots; level 2); --record keeps
 *                                                               them as the pictures --compare compares with
 *   node scripts/android.mjs app-test [--serial ID] …           the app's instrumented tests on a device, with the options of `test`
 *                                                               (npm run android:app-test; level 3)
 *
 * Needs the Android SDK (ANDROID_HOME or ANDROID_SDK_ROOT) with the NDK this file reads from android/gradle/libs.versions.toml
 * (or ANDROID_NDK_HOME pointing at that version), rustup with the toolchain rust-toolchain.toml pins, and a JDK 17 or newer
 * for Gradle. Nothing depends on Android Studio or on where any of them is on this machine.
 *
 * The library: `cargo rustc --crate-type cdylib` of engine/crates/styk-android with the `android` profile, linked by the NDK's
 * own clang for the minimum API level, with 16 KB pages (Google Play requires them; the script checks every LOAD segment of
 * the result). The copy Gradle packages, engine/target/android/jniLibs/<abi>/, has its debug information stripped; the copy
 * with it, for symbolizing a crash report, is engine/target/android/symbols/<abi>/.
 *
 * The tests: a device given by --serial (or ANDROID_SERIAL), else an emulator this script starts without a window from an AVD
 * of its own (android/.emulator/), on port 5584, and stops afterwards (--keep leaves it running for the next run, which uses
 * it again). It never touches a device or emulator it did not start or was not given. On the device it changes four global
 * settings for the run (animations off, the screen kept on while on the cable) and puts back the values it found when the run
 * ends, fails or is interrupted; it never wakes or unlocks a device, and says so when the screen is off or locked.
 */
import {spawn, spawnSync} from 'node:child_process';
import {copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync, rmSync} from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const androidDir = path.join(root, 'android');
const engineDir = path.join(root, 'engine');
const outDir = path.join(engineDir, 'target', 'android');
const windows = process.platform === 'win32';
const exe = name => (windows ? `${name}.exe` : name);

const catalogue = readFileSync(path.join(androidDir, 'gradle', 'libs.versions.toml'), 'utf8');
/** A version the Gradle project's catalogue pins: one place for both builds. */
function pinned(key) {
  const found = catalogue.match(new RegExp(`^${key} = "([^"]+)"`, 'm'));
  if (!found) throw new Error(`android/gradle/libs.versions.toml has no ${key}`);
  return found[1];
}
export const NDK = pinned('ndk');
export const MIN_SDK = pinned('minSdk');
/** The emulator image the tests start when no device is given, and its API level. */
export const EMULATOR_IMAGE = pinned('emulatorImage');

/** The ABIs built: phones (arm64-v8a) and the emulator on an x86-64 computer. 32-bit ARM is not built (docs/ANDROID.md). */
export const TARGETS = {
  'arm64-v8a': {rust: 'aarch64-linux-android', clang: 'aarch64-linux-android'},
  x86_64: {rust: 'x86_64-linux-android', clang: 'x86_64-linux-android'},
};
/** Google Play's page size: every LOAD segment of the library is aligned to it. */
const PAGE = 16384;

/** A failure the script reports in one sentence. It is thrown, never an exit: what a run changed on a device is put back first. */
class Refusal extends Error {}

function fail(message) {
  throw new Refusal(message);
}

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {stdio: 'inherit', ...options});
  if (result.error) fail(`${command} could not be started: ${result.error.message}`);
  if (result.status !== 0) fail(`${path.basename(command)} ${args.slice(0, 3).join(' ')}… failed (exit ${result.status})`);
  return result;
}

function output(command, args, options = {}) {
  const result = spawnSync(command, args, {encoding: 'utf8', ...options});
  return result.error ? null : {status: result.status, stdout: result.stdout ?? '', stderr: result.stderr ?? ''};
}

export function sdkRoot() {
  const sdk = process.env.ANDROID_HOME || process.env.ANDROID_SDK_ROOT;
  if (!sdk) fail('set ANDROID_HOME to the Android SDK (the folder with platform-tools/ and ndk/; Android Studio shows it under Settings, Languages & Frameworks, Android SDK).');
  if (!existsSync(sdk)) fail(`ANDROID_HOME is ${sdk}, which does not exist.`);
  return sdk;
}

function revision(directory) {
  const properties = path.join(directory, 'source.properties');
  if (!existsSync(properties)) return null;
  return readFileSync(properties, 'utf8').match(/^Pkg\.Revision\s*=\s*(\S+)/m)?.[1] ?? null;
}

export function ndkRoot() {
  const given = process.env.ANDROID_NDK_HOME || process.env.ANDROID_NDK_ROOT;
  const ndk = given || path.join(sdkRoot(), 'ndk', NDK);
  const install = `install it with: sdkmanager "ndk;${NDK}" (Android Studio: Settings, Android SDK, SDK Tools, NDK (Side by side), Show Package Details)`;
  if (!existsSync(ndk)) fail(given ? `ANDROID_NDK_HOME is ${ndk}, which does not exist; ${install}.` : `the Android NDK ${NDK} is not installed; ${install}, or set ANDROID_NDK_HOME to it.`);
  const found = revision(ndk);
  if (found !== NDK) fail(`${ndk} is NDK ${found ?? 'of an unknown version'}; this build pins ${NDK} (android/gradle/libs.versions.toml): ${install}.`);
  return ndk;
}

function ndkTools(ndk) {
  const host = {win32: 'windows-x86_64', linux: 'linux-x86_64', darwin: 'darwin-x86_64'}[process.platform];
  if (!host) fail(`the NDK has no tools for ${process.platform}.`);
  const bin = path.join(ndk, 'toolchains', 'llvm', 'prebuilt', host, 'bin');
  const tools = {clang: path.join(bin, exe('clang')), ar: path.join(bin, exe('llvm-ar')), strip: path.join(bin, exe('llvm-strip'))};
  for (const [name, file] of Object.entries(tools)) if (!existsSync(file)) fail(`the NDK at ${ndk} has no ${name} (${file}).`);
  return tools;
}

/** The toolchain rust-toolchain.toml pins, with the Android targets (added once when missing). */
function rustTargets(targets) {
  const toolchain = readFileSync(path.join(root, 'rust-toolchain.toml'), 'utf8').match(/^channel = "([^"]+)"/m)[1];
  const installed = output('rustup', ['target', 'list', '--installed', '--toolchain', toolchain]);
  if (!installed || installed.status !== 0) fail(`rustup is needed, with the toolchain ${toolchain} (https://rustup.rs).`);
  const missing = targets.filter(target => !installed.stdout.split(/\r?\n/).includes(target));
  if (missing.length) {
    console.log(`android: adding the Rust targets ${missing.join(', ')} to ${toolchain}`);
    run('rustup', ['target', 'add', '--toolchain', toolchain, ...missing]);
  }
  return toolchain;
}

/** Every LOAD segment's alignment, read from the ELF program headers (64-bit, little-endian). */
export function loadAlignments(file) {
  const elf = readFileSync(file);
  if (elf.readUInt32BE(0) !== 0x7f454c46 || elf[4] !== 2 || elf[5] !== 1) throw new Error(`${file} is not a 64-bit little-endian ELF file`);
  const phoff = Number(elf.readBigUInt64LE(0x20));
  const phentsize = elf.readUInt16LE(0x36);
  const phnum = elf.readUInt16LE(0x38);
  const alignments = [];
  for (let i = 0; i < phnum; i++) {
    const at = phoff + i * phentsize;
    if (elf.readUInt32LE(at) === 1) alignments.push(Number(elf.readBigUInt64LE(at + 0x30)));
  }
  return alignments;
}

const mib = bytes => `${(bytes / 1048576).toFixed(2)} MiB`;

/** Cargo's environment for building for an ABI: the NDK's clang as the linker and C compiler, for the minimum API level. */
function targetEnv(abi, tools, toolchain) {
  const {rust, clang} = TARGETS[abi];
  const key = rust.toUpperCase().replaceAll('-', '_');
  const cc = rust.replaceAll('-', '_');
  const target = `--target=${clang}${MIN_SDK}`;
  const env = {...process.env, RUSTUP_TOOLCHAIN: toolchain};
  // A RUSTFLAGS of the machine would replace the target's flags below, and with them the page size.
  delete env.RUSTFLAGS;
  delete env.CARGO_ENCODED_RUSTFLAGS;
  return Object.assign(env, {
    [`CARGO_TARGET_${key}_LINKER`]: tools.clang,
    [`CARGO_TARGET_${key}_RUSTFLAGS`]: [`-Clink-arg=${target}`, `-Clink-arg=-Wl,-z,max-page-size=${PAGE}`, '-Clink-arg=-Wl,--build-id=sha1'].join(' '),
    // C the engine compiles (zstd) uses the same compiler and API level.
    [`CC_${cc}`]: tools.clang,
    [`AR_${cc}`]: tools.ar,
    [`CFLAGS_${cc}`]: target,
  });
}

function buildEngine(abis) {
  const ndk = ndkRoot();
  const tools = ndkTools(ndk);
  const toolchain = rustTargets(abis.map(abi => TARGETS[abi].rust));
  for (const abi of abis) {
    const {rust} = TARGETS[abi];
    const env = targetEnv(abi, tools, toolchain);
    console.log(`android: building libstyk_android.so for ${abi} (${rust}, API ${MIN_SDK}, NDK ${NDK})`);
    run('cargo', ['rustc', '--manifest-path', path.join(engineDir, 'Cargo.toml'), '--package', 'styk-android', '--lib', '--crate-type', 'cdylib', '--features', 'jni', '--profile', 'android', '--target', rust, '--locked'], {env});
    const built = path.join(engineDir, 'target', rust, 'android', 'libstyk_android.so');
    if (!existsSync(built)) fail(`cargo reported success but ${built} is missing.`);
    const misaligned = loadAlignments(built).filter(align => align < PAGE);
    if (misaligned.length) fail(`${built} has LOAD segments aligned to ${misaligned.join(', ')} bytes: Google Play requires ${PAGE}.`);
    const symbols = path.join(outDir, 'symbols', abi, 'libstyk_android.so');
    const packaged = path.join(outDir, 'jniLibs', abi, 'libstyk_android.so');
    mkdirSync(path.dirname(symbols), {recursive: true});
    mkdirSync(path.dirname(packaged), {recursive: true});
    copyFileSync(built, symbols);
    run(tools.strip, ['--strip-unneeded', '-o', packaged, built]);
    console.log(`android: ${abi}: ${mib(statSync(packaged).size)} packaged (${mib(statSync(symbols).size)} with symbols), LOAD segments aligned to ${Math.min(...loadAlignments(packaged))} bytes`);
  }
}

/**
 * The binding built for this computer (the `jni` feature, the dev profile), which the library module's JVM tests load: the JNI
 * boundary, its registration and its failures are then tested on every build without a device (android/styk BindingTest).
 */
function buildJvmLibrary() {
  console.log("android: building the binding for this computer's JVM (the JVM tests load it)");
  run('cargo', ['rustc', '--manifest-path', path.join(engineDir, 'Cargo.toml'), '--package', 'styk-android', '--lib', '--crate-type', 'cdylib', '--features', 'jni', '--locked']);
}

function gradle(tasks, extraEnv = {}) {
  const env = {...process.env, ANDROID_HOME: sdkRoot(), ...extraEnv};
  const wrapper = windows ? path.join(androidDir, 'gradlew.bat') : path.join(androidDir, 'gradlew');
  // gradlew.bat is a batch file: Windows runs it through cmd.
  return run(windows ? 'cmd.exe' : wrapper, windows ? ['/d', '/c', wrapper, ...tasks] : tasks, {cwd: androidDir, env});
}

function option(name) {
  const at = process.argv.indexOf(name);
  return at >= 0 ? process.argv[at + 1] : undefined;
}

function chosenAbis() {
  const abis = (option('--abi') ?? Object.keys(TARGETS).join(',')).split(',').filter(Boolean);
  for (const abi of abis) if (!TARGETS[abi]) fail(`there is no ABI ${abi}: ${Object.keys(TARGETS).join(', ')}.`);
  return abis;
}

/**
 * The documents the measurement draws, generated by the performance system's own workload generator (perf/workloads.mjs,
 * which needs the repository's npm packages). Without them the measurement says it was skipped.
 */
async function testDocuments(target = path.join(androidDir, 'shell', 'build', 'test-documents'), ids = ['small', 'large']) {
  let generator;
  try {
    generator = await import('../perf/workloads.mjs');
  } catch (error) {
    console.warn(`android: the measurement's documents cannot be generated (${error.message}): run npm ci first; the measurement is skipped.`);
    return;
  }
  const {file, workload} = generator;
  mkdirSync(target, {recursive: true});
  for (const id of ids) {
    const generated = file(workload(id));
    copyFileSync(generated.path, path.join(target, `workload-${id}.json`));
    console.log(`android: workload ${id}: ${mib(generated.bytes)}`);
  }
}

// --- The device ------------------------------------------------------------------------------------------------------------

const EMULATOR_PORT = 5584;
const EMULATOR_SERIAL = `emulator-${EMULATOR_PORT}`;
const AVD_HOME = path.join(androidDir, '.emulator', 'avd');
const AVD = 'styk-test';
const PID_FILE = path.join(androidDir, '.emulator', 'emulator.pid');

function adb(serial, args, options = {}) {
  return output(path.join(sdkRoot(), 'platform-tools', exe('adb')), serial ? ['-s', serial, ...args] : args, options);
}

function devices() {
  const listed = adb(null, ['devices']);
  return (listed?.stdout ?? '').split(/\r?\n/).slice(1).map(line => line.split(/\s+/)).filter(([serial, state]) => serial && state === 'device').map(([serial]) => serial);
}

function alive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** The AVD the tests start: written here from the pinned image, so that it is the same on every machine. */
function ensureAvd() {
  const [, api, tag, abi] = EMULATOR_IMAGE.split(';');
  const image = path.join(sdkRoot(), ...EMULATOR_IMAGE.split(';'));
  if (!existsSync(image)) fail(`the emulator image ${EMULATOR_IMAGE} is not installed: sdkmanager "${EMULATOR_IMAGE}" (or give a device with --serial).`);
  const folder = path.join(AVD_HOME, `${AVD}.avd`);
  mkdirSync(folder, {recursive: true});
  writeFileSync(path.join(AVD_HOME, `${AVD}.ini`), `avd.ini.encoding=UTF-8\npath=${folder}\ntarget=${api}\n`);
  const config = path.join(folder, 'config.ini');
  if (!existsSync(config)) {
    writeFileSync(config, [
      `AvdId=${AVD}`, 'avd.ini.encoding=UTF-8', `abi.type=${abi}`, `hw.cpu.arch=${abi === 'arm64-v8a' ? 'arm64' : abi}`, 'hw.cpu.ncore=2',
      'hw.ramSize=3072', 'vm.heapSize=256', 'disk.dataPartition.size=3G', `image.sysdir.1=${EMULATOR_IMAGE.split(';').join('/')}/`, `tag.id=${tag}`,
      'hw.lcd.width=1080', 'hw.lcd.height=2400', 'hw.lcd.density=420', 'hw.gpu.enabled=yes', 'hw.keyboard=no', 'hw.audioInput=no', 'hw.audioOutput=no',
      'hw.camera.back=none', 'hw.camera.front=none', 'showDeviceFrame=no', '',
    ].join('\n'));
  }
}

async function startEmulator(gpu) {
  const sdk = sdkRoot();
  const emulator = path.join(sdk, 'emulator', exe('emulator'));
  if (!existsSync(emulator)) fail('the Android emulator is not installed: sdkmanager "emulator" (or give a device with --serial).');
  const accel = output(emulator, ['-accel-check']);
  if (!accel || accel.status !== 0) {
    // Its output brackets the reason with "accel:", a status number and "accel".
    const reason = (accel?.stdout ?? '').split(/\r?\n/).map(line => line.trim()).filter(line => line && !/^accel:?$/.test(line) && !/^\d+$/.test(line)).join(' ');
    fail(`this computer cannot run the Android emulator (${reason || 'no hardware acceleration'}): an x86-64 image needs hardware virtualization, which must be on in the firmware. Connect a device and pass --serial, or run the tests on a computer that has it (docs/ANDROID.md, "Running the tests").`);
  }
  ensureAvd();
  const log = path.join(androidDir, '.emulator', 'emulator.log');
  console.log(`android: starting the emulator ${AVD} without a window (-gpu ${gpu}, ${EMULATOR_IMAGE}); its log is ${path.relative(root, log)}`);
  const child = spawn(emulator, ['-avd', AVD, '-no-window', '-no-audio', '-no-boot-anim', '-no-snapshot', '-gpu', gpu, '-port', String(EMULATOR_PORT)], {
    env: {...process.env, ANDROID_AVD_HOME: AVD_HOME, ANDROID_SDK_ROOT: sdk, ANDROID_HOME: sdk},
    stdio: ['ignore', 'pipe', 'pipe'],
    detached: true,
  });
  const lines = [];
  child.stdout.on('data', chunk => lines.push(chunk));
  child.stderr.on('data', chunk => lines.push(chunk));
  child.unref();
  writeFileSync(PID_FILE, String(child.pid));
  const started = Date.now();
  while (Date.now() - started < 15 * 60 * 1000) {
    if (child.exitCode !== null) {
      writeFileSync(log, Buffer.concat(lines));
      fail(`the emulator stopped while starting (exit ${child.exitCode}); see ${path.relative(root, log)}.`);
    }
    if (devices().includes(EMULATOR_SERIAL) && adb(EMULATOR_SERIAL, ['shell', 'getprop', 'sys.boot_completed'])?.stdout.trim() === '1') {
      writeFileSync(log, Buffer.concat(lines));
      console.log(`android: ${EMULATOR_SERIAL} booted in ${Math.round((Date.now() - started) / 1000)} s`);
      return child.pid;
    }
    await new Promise(resolve => setTimeout(resolve, 3000));
  }
  stopEmulator(child.pid);
  fail('the emulator did not finish booting within 15 minutes.');
}

function stopEmulator(pid) {
  adb(EMULATOR_SERIAL, ['emu', 'kill']);
  const until = Date.now() + 30000;
  while (alive(pid) && Date.now() < until) spawnSync(process.execPath, ['-e', 'setTimeout(() => {}, 500)']);
  if (alive(pid)) process.kill(pid);
  rmSync(PID_FILE, {force: true});
  console.log(`android: stopped the emulator it started (process ${pid})`);
}

/**
 * What the instrumented tests of each module install, and what they leave in the test app's own external storage (no
 * permission needed to read it) to be taken back: the test host's failing comparisons, the app's screenshots.
 */
const DEVICE_MODULES = {
  shell: {gradle: 'shell', packages: ['com.stykanimate.shell.test', 'com.stykanimate.shell'], storage: '/sdcard/Android/data/com.stykanimate.shell/files', pulls: [['parity', 'parity']]},
  app: {gradle: 'app', packages: ['com.stykanimate.app.test', 'com.stykanimate.app'], storage: '/sdcard/Android/data/com.stykanimate.app/files', pulls: [['shots', 'device-shots']], launch: 'com.stykanimate.app/.MainActivity'},
};

/** The settings a test run changes, in the order it sets them, and what it sets them to for the run. */
const RUN_SETTINGS = [
  // Animations off: the lifecycle tests wait for states, not for transitions.
  ['window_animation_scale', '0'],
  ['transition_animation_scale', '0'],
  ['animator_duration_scale', '0'],
  // The screen stays on while the phone is on the cable (AC, USB and wireless), so a long run is not cut by the screen
  // going off, which would destroy the stage's surface under the tests.
  ['stay_on_while_plugged_in', '7'],
];

function setting(device, name) {
  const value = adb(device, ['shell', 'settings', 'get', 'global', name])?.stdout.trim();
  return value === undefined || value === '' || value === 'null' ? null : value;
}

/** Puts back what the run found: a value, or no value at all (`settings delete`). */
function restoreSettings(device, saved) {
  for (const [name, value] of saved) {
    if (value === null) adb(device, ['shell', 'settings', 'delete', 'global', name]);
    else adb(device, ['shell', 'settings', 'put', 'global', name, value]);
  }
  const now = saved.map(([name]) => `${name}=${setting(device, name) ?? 'unset'}`);
  console.log(`android: the device's settings are back: ${now.join(', ')}`);
}

/** Whether the screen is on and unlocked, which the activity tests need. Read only: the script never wakes or unlocks a device. */
function screenReady(device) {
  const power = adb(device, ['shell', 'dumpsys', 'power'])?.stdout ?? '';
  const awake = /mWakefulness=Awake/.test(power);
  const window = adb(device, ['shell', 'dumpsys', 'window'])?.stdout ?? '';
  const locked = /mDreamingLockscreen=true|isKeyguardShowing=true|mShowingLockscreen=true|KeyguardShowing=true/.test(window);
  return {awake, locked};
}

async function testOnDevice(module = DEVICE_MODULES.shell) {
  const serial = option('--serial') ?? process.env.ANDROID_SERIAL;
  const repeat = Number(option('--repeat') ?? 1);
  const keep = process.argv.includes('--keep');
  const gpu = option('--gpu') ?? 'swiftshader_indirect';
  let device = serial;
  let started = null;
  if (device) {
    if (!devices().includes(device)) fail(`${device} is not connected (adb devices).`);
  } else {
    const previous = existsSync(PID_FILE) ? Number(readFileSync(PID_FILE, 'utf8')) : null;
    if (previous && alive(previous) && devices().includes(EMULATOR_SERIAL)) {
      console.log(`android: using the emulator this script started before (process ${previous})`);
      started = previous;
    } else {
      if (devices().includes(EMULATOR_SERIAL)) fail(`${EMULATOR_SERIAL} is running and this script did not start it: stop it, or pass it with --serial.`);
      started = await startEmulator(gpu);
    }
    device = EMULATOR_SERIAL;
  }
  try {
    // Only the device's own ABI is built and packaged (a phone: arm64-v8a).
    const abi = adb(device, ['shell', 'getprop', 'ro.product.cpu.abi'])?.stdout.trim();
    if (!TARGETS[abi]) fail(`${device} runs ${abi || 'an unknown ABI'}, which this build does not make (${Object.keys(TARGETS).join(', ')}).`);
    if (module === DEVICE_MODULES.shell) await testDocuments();
    if (!process.argv.includes('--skip-build')) {
      if (!process.argv.includes('--skip-engine')) buildEngine([abi]);
      gradle(['--console=plain', `-Pstyk.abis=${abi}`, `:${module.gradle}:assembleDebug`, `:${module.gradle}:assembleDebugAndroidTest`]);
    }
    const {awake, locked} = screenReady(device);
    if (!awake || locked) fail(`${device}'s screen is ${awake ? 'locked' : 'off'}: the stage's tests need it on and unlocked. Wake and unlock it, then run again (the script never does it itself).`);
    const board = adb(device, ['shell', 'getprop', 'ro.product.model'])?.stdout.trim();
    const release = adb(device, ['shell', 'getprop', 'ro.build.version.release'])?.stdout.trim();
    const renderer = adb(device, ['shell', 'getprop', 'ro.hardware.egl'])?.stdout.trim();
    console.log(`android: testing on ${device} (${board}, Android ${release}, ${abi}${started ? `, emulator -gpu ${gpu}` : ''}${renderer ? `, EGL ${renderer}` : ''})`);
    const saved = RUN_SETTINGS.map(([name]) => [name, setting(device, name)]);
    // Put back also when the run is interrupted (Ctrl+C, a killed job), not only when it ends.
    const interrupted = signal => {
      restoreSettings(device, saved);
      process.exit(signal === 'SIGINT' ? 130 : 143);
    };
    process.once('SIGINT', interrupted);
    process.once('SIGTERM', interrupted);
    try {
      for (const [name, value] of RUN_SETTINGS) adb(device, ['shell', 'settings', 'put', 'global', name, value]);
      for (let round = 1; round <= repeat; round++) {
        adb(device, ['logcat', '-c']);
        console.log(`android: instrumented tests, round ${round} of ${repeat}`);
        const filter = option('--tests');
        // The packages stay installed until the pictures a failing comparison left are taken (they live in the test
        // app's own storage); the script uninstalls them itself below.
        const instrument = () => gradle(['--console=plain', `-Pstyk.abis=${abi}`, '-Pandroid.injected.androidTest.leaveApksInstalledAfterRun=true', `:${module.gradle}:connectedDebugAndroidTest`, ...(filter ? [`-Pandroid.testInstrumentationRunnerArguments.class=${filter}`] : [])], {ANDROID_SERIAL: device});
        try {
          instrument();
        } finally {
          const measured = adb(device, ['logcat', '-d', '-s', 'StykMeasure:I'])?.stdout ?? '';
          const lines = measured.split(/\r?\n/).filter(line => line.includes('StykMeasure'));
          mkdirSync(path.join(androidDir, module.gradle, 'build'), {recursive: true});
          writeFileSync(path.join(androidDir, module.gradle, 'build', `measurements-${round}.txt`), lines.join('\n') + '\n');
          for (const line of lines) console.log(`  ${line.slice(line.indexOf('StykMeasure'))}`);
          if (module.launch) coldStarts(device, module.launch);
          for (const [remote, local] of module.pulls) {
            const pictures = path.join(androidDir, module.gradle, 'build', `${local}-${round}`);
            rmSync(pictures, {recursive: true, force: true});
            if (adb(device, ['pull', `${module.storage}/${remote}`, pictures])?.status === 0) console.log(`android: the test's pictures (${remote}) are in ${path.relative(root, pictures)}`);
          }
        }
      }
    } finally {
      process.removeListener('SIGINT', interrupted);
      process.removeListener('SIGTERM', interrupted);
      for (const pkg of module.packages) adb(device, ['uninstall', pkg]);
      restoreSettings(device, saved);
    }
  } finally {
    if (started && !keep) stopEmulator(started);
  }
}

/**
 * The app's cold start, three times: its process stopped (only this app's), then started by the activity manager, which
 * waits for its first frame and says how long it took (`am start -W`: TotalTime, from the launch to the first frame drawn).
 */
function coldStarts(device, activity) {
  const pkg = activity.split('/')[0];
  const times = [];
  for (let i = 0; i < 3; i++) {
    adb(device, ['shell', 'am', 'force-stop', pkg]);
    const started = adb(device, ['shell', 'am', 'start', '-W', '-n', activity])?.stdout ?? '';
    const total = started.match(/TotalTime:\s*(\d+)/)?.[1];
    if (total) times.push(Number(total));
  }
  adb(device, ['shell', 'am', 'force-stop', pkg]);
  if (times.length) console.log(`  StykMeasure: cold start to the first frame: ${times.join(', ')} ms (am start -W, TotalTime)`);
}

/** One argument for the device's shell, quoted. */
const shellQuote = text => `'${String(text).replaceAll("'", "'\\''")}'`;

/**
 * Rust tests on a device, without the app or Gradle: `cargo test --no-run` for the device's ABI, the test executables (and
 * any --file) pushed into a folder of their own under /data/local/tmp, run there through adb (their output is the test
 * harness's, arguments after `--` go to it), and the folder removed afterwards whatever happened. What needs the NDK on a
 * real device (sound, the media codec, the system's fonts) is tested this way. It never starts an emulator.
 */
function nativeTest() {
  const all = process.argv.slice(3);
  const split = all.indexOf('--');
  const own = split >= 0 ? all.slice(0, split) : all;
  const harness = split >= 0 ? all.slice(split + 1) : [];
  const values = name => own.flatMap((arg, i) => (arg === name && own[i + 1] ? [own[i + 1]] : []));
  const crates = [...values('-p'), ...values('--package')];
  if (!crates.length) fail('native-test needs the crate to test: -p CRATE (for example -p styk-platform --test android).');
  const abi = values('--abi')[0] ?? 'arm64-v8a';
  if (!TARGETS[abi]) fail(`there is no ABI ${abi}: ${Object.keys(TARGETS).join(', ')}.`);
  const serial = values('--serial')[0] ?? process.env.ANDROID_SERIAL;
  if (!serial) fail('native-test runs on a device given by --serial (or ANDROID_SERIAL): adb devices lists them.');
  if (!devices().includes(serial)) fail(`${serial} is not connected (adb devices).`);
  const files = values('--file');
  for (const file of files) if (!existsSync(file)) fail(`${file} does not exist.`);
  const tools = ndkTools(ndkRoot());
  const toolchain = rustTargets([TARGETS[abi].rust]);
  const cargo = ['test', '--no-run', '--manifest-path', path.join(engineDir, 'Cargo.toml'), '--target', TARGETS[abi].rust, '--locked', '--message-format=json-render-diagnostics'];
  for (const name of crates) cargo.push('--package', name);
  for (const name of values('--test')) cargo.push('--test', name);
  for (const name of values('--features')) cargo.push('--features', name);
  if (own.includes('--lib')) cargo.push('--lib');
  console.log(`android: building the tests of ${crates.join(', ')} for ${abi} (${TARGETS[abi].rust}, API ${MIN_SDK}, NDK ${NDK})`);
  const built = spawnSync('cargo', cargo, {env: targetEnv(abi, tools, toolchain), encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 256 * 1024 * 1024});
  if (built.error) fail(`cargo could not be started: ${built.error.message}`);
  if (built.status !== 0) fail(`cargo test --no-run failed (exit ${built.status})`);
  const executables = built.stdout.split(/\r?\n/).flatMap(line => {
    try {
      const message = JSON.parse(line);
      return message.reason === 'compiler-artifact' && message.profile?.test && message.executable ? [message.executable] : [];
    } catch {
      return [];
    }
  });
  if (!executables.length) fail('cargo built no test executable for these arguments.');
  const adbPath = path.join(sdkRoot(), 'platform-tools', exe('adb'));
  const folder = `/data/local/tmp/styk-native-test-${process.pid}`;
  const must = (result, what) => {
    if (!result || result.status !== 0) fail(`${what} failed on ${serial}: ${(result?.stderr || result?.stdout || '').trim()}`);
  };
  let failed = 0;
  try {
    must(adb(serial, ['shell', 'mkdir', '-p', folder]), `creating ${folder}`);
    for (const file of files) must(adb(serial, ['push', file, `${folder}/${path.basename(file)}`]), `pushing ${file}`);
    for (const executable of executables) {
      const name = path.basename(executable);
      console.log(`android: ${name}: ${mib(statSync(executable).size)}, pushing to ${serial}`);
      must(adb(serial, ['push', executable, `${folder}/${name}`]), `pushing ${name}`);
      must(adb(serial, ['shell', 'chmod', '755', `${folder}/${name}`]), `making ${name} executable`);
      console.log(`android: running ${name} on ${serial}`);
      const command = `cd ${folder} && STYK_NATIVE_TEST_DIR=${folder} RUST_BACKTRACE=1 ./${name} ${harness.map(shellQuote).join(' ')}`;
      const run = spawnSync(adbPath, ['-s', serial, 'shell', command], {stdio: 'inherit'});
      if (run.status !== 0) {
        failed++;
        console.error(`android: ${name} failed on ${serial} (exit ${run.status})`);
      }
    }
  } finally {
    const removed = adb(serial, ['shell', 'rm', '-rf', folder]);
    console.log(removed?.status === 0 ? `android: removed ${folder} from ${serial}` : `android: could not remove ${folder} from ${serial}: remove it by hand`);
  }
  if (failed) process.exit(1);
}

// --- Commands --------------------------------------------------------------------------------------------------------------

try {
  await main(process.argv[2]);
} catch (error) {
  console.error(`android: ${error instanceof Refusal ? error.message : error.stack}`);
  process.exitCode = 1;
}

async function main(command) {
if (command === 'engine') {
  buildEngine(chosenAbis());
} else if (command === 'build') {
  const abis = chosenAbis();
  if (!process.argv.includes('--skip-engine')) buildEngine(abis);
  buildJvmLibrary();
  // Gradle packages, and checks for, the ABIs asked for: one phone's (--abi arm64-v8a) is a whole build.
  gradle(['--console=plain', `-Pstyk.abis=${abis.join(',')}`, ':styk:assembleDebug', ':shell:assembleDebug', ':shell:assembleDebugAndroidTest', ':app:assembleDebug', ':app:assembleDebugAndroidTest', 'testDebugUnitTest', '-Pstyk.tests=flows']);
  for (const apk of ['app/build/outputs/apk/debug/app-debug.apk', 'shell/build/outputs/apk/debug/shell-debug.apk', 'styk/build/outputs/aar/styk-debug.aar']) {
    const file = path.join(androidDir, apk);
    if (existsSync(file)) console.log(`android: ${apk}: ${mib(statSync(file).size)}`);
  }
  // The engine's share of the app: its library, stored uncompressed (16 KB pages), one per ABI.
  const engine = abis.map(abi => path.join(outDir, 'jniLibs', abi, 'libstyk_android.so')).filter(existsSync).reduce((sum, file) => sum + statSync(file).size, 0);
  if (engine) console.log(`android: of the app, the engine (${abis.join(', ')}): ${mib(engine)}`);
} else if (command === 'test') {
  await testOnDevice();
} else if (command === 'jvm') {
  buildJvmLibrary();
  // The measurement of the main thread's cost per frame (CoreCostTest) opens these, the stress scene among them.
  await testDocuments(path.join(androidDir, 'styk', 'build', 'test-documents'), ['small', 'large', 'stress']);
  const tests = option('--tests');
  // The app's screenshots have a command of their own (shots): every JVM test but them.
  gradle(['--console=plain', 'testDebugUnitTest', '-Pstyk.tests=flows', ...(tests ? ['--tests', tests] : [])]);
} else if (command === 'ui-test') {
  buildJvmLibrary();
  const tests = option('--tests');
  gradle(['--console=plain', ':app:testDebugUnitTest', '-Pstyk.tests=flows', ...(tests ? ['--tests', tests] : [])]);
} else if (command === 'shots') {
  buildJvmLibrary();
  const mode = process.argv.includes('--record') ? 'record' : process.argv.includes('--compare') ? 'compare' : 'write';
  const tests = option('--tests');
  const shots = path.join(androidDir, 'app', 'build', 'shots');
  rmSync(shots, {recursive: true, force: true});
  try {
    gradle(['--console=plain', ':app:testDebugUnitTest', '-Pstyk.tests=shots', `-Pstyk.shots=${mode}`, ...(tests ? ['--tests', tests] : [])]);
  } finally {
    const count = existsSync(shots) ? readdirSync(shots).filter(name => name.endsWith('.png')).length : 0;
    const kept = mode === 'record' ? ', kept as the recorded ones (android/app/build/shots-recorded)' : mode === 'compare' ? '; what differs is in android/app/build/shots-diff' : '';
    console.log(`android: ${count} screenshots in ${path.relative(root, shots)}${kept}`);
  }
} else if (command === 'app-test') {
  await testOnDevice(DEVICE_MODULES.app);
} else if (command === 'gradle') {
  gradle(process.argv.slice(3));
} else if (command === 'native-test') {
  nativeTest();
} else {
  fail('usage: node scripts/android.mjs engine | build | test | jvm | ui-test | shots | app-test | native-test -p CRATE … | gradle TASK… (docs/ANDROID.md, docs/ANDROID-INTERFACE.md)');
}
}
