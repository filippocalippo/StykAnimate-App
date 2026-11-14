# Android

StykAnimate's Android app will be a Kotlin interface over the same Rust engine the desktop and browser app run. This page is
the contract for what exists of it so far: the Rust library Kotlin loads (`libstyk_android.so`), the engine's stage drawing a
document's frame on an Android `Surface` through every lifecycle event, a Gradle project with a Kotlin library module and a
test host, their tests and their CI job. The application core (`styk-core`, `styk-host`) is bound to Kotlin by a later task;
the [last section](#what-a-later-task-replaces) says what that task replaces and what it keeps.

Nothing here changes the desktop or browser app: `styk-android` is a crate of its own, and no existing crate changed.

## Layout

| Where | What |
| --- | --- |
| `engine/crates/styk-android/` | The library. `failure.rs` (errors and panics), `registry.rs` (objects Kotlin holds), `stage.rs` (the render thread and the surface lifecycle), `binding/` (the `jni` feature: `glue.rs` the JNI plumbing, `exports.rs` the functions Kotlin calls) and `android/` (Android only: `window.rs` the `ANativeWindow`, `log.rs` logcat) are kept; `document.rs`, `painter.rs` and `parity.rs` are the proof, replaced later. Without the `jni` feature only the plain-Rust parts compile (what `npm run engine:test` builds); with it on the desktop, the binding is the library the Kotlin JVM tests load. |
| `android/` | The Gradle project (Kotlin DSL, `gradle/libs.versions.toml`, the wrapper). |
| `android/styk/` | The library module `com.stykanimate.engine`: `NativeBridge.kt` (the native methods), `StykStage.kt` (the stage, a `SurfaceHolder.Callback`), `StykDocument.kt`, `StageRecords.kt` (status, events, backends), `StykException.kt`, `Threads.kt`, `AudioFocus.kt` (playback's audio focus, [Sound](#sound)); the Android halves of the core's services ([below](#video-export-the-clipboard-sharing-and-the-gallery)): `SystemClipboard.kt`, `ExportProvider.kt`, `ExportShare.kt`, `Gallery.kt`, `ExportService.kt`. No interface toolkit: no Compose, no view but the `Surface` it is handed. JVM tests in `src/test/`; instrumented tests of what needs the framework but not the engine in `src/androidTest/`. |
| `engine/crates/styk-platform/src/android/` | The platform services on Android ([Platform services](#platform-services)): `audio/` (AAudio output, media-codec decoder, resampler), `fonts.rs`, `environment.rs`, and `install`, which `styk_platform::services` calls. Their device tests: `engine/crates/styk-platform/tests/android.rs` and `engine/crates/styk-host/tests/android.rs`. |
| `android/shell/` | The test host `com.stykanimate.shell`: one activity with a `SurfaceView`. **Not the product's interface** ([README](../android/shell/README.md)). Instrumented tests in `src/androidTest/`. |
| `scripts/android.mjs` | Builds the library, runs Gradle, runs the instrumented tests on a device. |
| `.github/workflows/android.yml` | The CI job. |

## Commands

From the repository root. They need the Android SDK (`ANDROID_HOME` or `ANDROID_SDK_ROOT`) with the pinned NDK (or
`ANDROID_NDK_HOME` pointing at that version), rustup, and a JDK 17 or newer for Gradle; nothing depends on Android Studio or
on where these are on a machine, and each says what to install when something is missing.

| Command | Does |
| --- | --- |
| `npm run android:engine` | `libstyk_android.so` for `arm64-v8a` and `x86_64` (`-- --abi x86_64` for one): `cargo rustc --crate-type cdylib` of `styk-android` with the `android` profile, linked by the NDK's clang for API 26 with 16 KB pages, then checked: the script reads every LOAD segment's alignment and fails below 16 KB. Adds the Rust targets to the pinned toolchain when they are missing. Output: `engine/target/android/jniLibs/<abi>/` (stripped, what Gradle packages) and `engine/target/android/symbols/<abi>/` (with debug information, for symbolizing a crash). |
| `npm run android:build` | The library, the binding built for this computer (`cargo rustc --crate-type cdylib --features jni`, the dev profile, into `engine/target/debug/`), then Gradle: the debug library (`styk-debug.aar`), the test host (`shell-debug.apk`), the instrumented tests' package, and the JVM tests, which load that binding. `-- --skip-engine` reuses the Android libraries. |
| `npm run android:test` | The instrumented tests on a device (below). `-- --repeat 3`, `--serial <id>`, `--keep`, `--gpu host`, `--skip-build`. |
| `node scripts/android.mjs gradle <tasks>` | The project's Gradle wrapper with the SDK set. |
| `node scripts/android.mjs native-test -p <crate> [--test <name>] [--lib] --serial <id>` | A crate's Rust tests on a device, without the app or Gradle: `cargo test --no-run` for the device's ABI (`--abi`, `arm64-v8a` by default) with the NDK's linker, each test executable (and every `--file`) pushed into a folder of its own under `/data/local/tmp`, run there through adb (arguments after `--` go to the test harness), and the folder removed afterwards whatever happened. It never starts an emulator. |
| `cargo test --manifest-path engine/Cargo.toml -p styk-android` | The library's Rust tests (also part of `npm run engine:test`). |

Gradle refuses to package the library or the test host when `npm run android:engine` has not run, and says so.

## Versions

| What | Pinned | Where |
| --- | --- | --- |
| Rust | 1.99.1, the repository's (the targets `aarch64-linux-android`, `x86_64-linux-android`) | `rust-toolchain.toml` |
| NDK | 28.2.13676358 (r28c) | `android/gradle/libs.versions.toml` (`ndk`), read by `scripts/android.mjs` and Gradle |
| API levels | `minSdk` 26, `compileSdk` 36, `targetSdk` 36 | `libs.versions.toml` |
| Gradle | 8.14.3, distribution checksum checked | `android/gradle/wrapper/gradle-wrapper.properties` |
| Android Gradle Plugin, Kotlin | 8.13.1, 2.2.21 | `libs.versions.toml` |
| JVM target | 17 | each module's `build.gradle.kts` |
| AndroidX Test, JUnit | core, runner, rules 1.7.0, ext-junit 1.3.0; JUnit 4.13.2 | `libs.versions.toml` |
| Rust crates | `jni` 0.21.1, `ndk-sys` 0.6.0 (exact), `log` 0.4 | `engine/crates/styk-android/Cargo.toml`, `engine/Cargo.lock` |
| The emulator image the tests start | `system-images;android-36.1;google_apis_playstore;x86_64` | `libs.versions.toml` (`emulatorImage`) |
| CI | Node 24.11.0, Temurin 17, `actions/setup-java@v6` and the actions `ci.yml` uses | `.github/workflows/android.yml` |

AGP 9 and Gradle 9 exist (AGP 9 applies Kotlin itself, without the Kotlin plugin): moving to them is a change of its own.

## Decisions

- **The ABIs.** `arm64-v8a` (phones) and `x86_64` (the emulator on an x86-64 computer). Not 32-bit ARM: Google Play requires a
  64-bit library of every app since 2019, the engine's memory (documents of hundreds of MiB, a 2 GiB budget on the web) does
  not fit a 32-bit address space comfortably, and the devices that run 32-bit only are the slowest, without usable Vulkan. A
  row in `TARGETS` of `scripts/android.mjs` adds it should that change.
- **minSdk 26** (Android 8.0). Android Studio's distribution data (October 2026) puts API 26 and newer at 99.0 % of active
  devices, against 99.4 % for API 24 (the first with Vulkan) and 97.0 % for API 28. For 0.4 % the app gets AAudio for the audio
  service, `java.time` without desugaring, `AHardwareBuffer`, and leaves out Android 7's first Vulkan drivers. targetSdk 36,
  which Google Play requires of new apps from August 2026.
- **Names.** The library's namespace is `com.stykanimate.engine`; the test host's application id is `com.stykanimate.shell`,
  which is never released. The product app's id is chosen when its module is made: I suggest `com.stykanimate.app`. **An
  application id cannot change after a first store release: the owner confirms it before any release.**
- **Linking without cargo-ndk.** The script sets cargo's linker to the NDK's `clang` with `--target=<abi>26` (and the same for
  the C the engine compiles, zstd), so nobody installs a tool; calling `clang` itself rather than the NDK's `.cmd` wrappers keeps
  Windows' long link lines in response files. `-z max-page-size=16384` is passed explicitly (NDK r28 aligns to 16 KB already),
  and the script checks the result whatever the NDK does.
- **The `android` profile** writes every setting out (opt-level 3, thin LTO, 4 codegen units, line tables, unwinding) so that a
  machine's `CARGO_PROFILE_RELEASE_*` variables cannot change what ships, and panics unwind so that they can be caught.
- **Debug signing only.** No keystore, signing configuration or secret is in the repository.
- **The test host hands its stage and document over across a rotation** (`onRetainNonConfigurationInstance`), as a real app's
  view model would, so that a rotation tests the surface going and coming back on a device that is kept.

## The boundary

### Loading

`System.loadLibrary("styk_android")` (`NativeBridge`'s initializer) runs `JNI_OnLoad`: it keeps the `JavaVM`, installs the
panic hook and the logcat logger, and registers every native method of `com.stykanimate.engine.NativeBridge` from one table
(`METHODS` in `binding/exports.rs`: name and JNI signature). A method Kotlin declares with another signature fails the load itself
(`UnsatisfiedLinkError` with the JVM's `NoSuchMethodError`), never a call later; `BindingTest` (on the desktop JVM, every build)
and the instrumented `LibraryTest` check the other direction, that every `external` Kotlin declares is registered. Kotlin never holds a pointer: it holds numbers that name
objects in a registry (`registry.rs`); a closed object's number answers "closed", and every call holds its own reference, so
closing an object while another thread is inside a call on it frees it when that call returns.

### Errors and panics

Every native method runs its body inside `failure::catch`. An error the engine reports becomes `StykException` with the
engine's message; a panic becomes `StykPanicException` with the panic's message and file, line and column. The panic hook logs
every panic to logcat (tag `styk`) with its thread and backtrace before it unwinds. The object a panic happened in is marked
failed and answers every later call with that failure: a document whose engine thread panicked (the engine stops, its other
threads end), a stage whose render thread panicked (it releases its device, surface and window first). That is the WebAssembly
side's rule for an engine thread that traps (`docs/engine/threading.md`) where the platform allows more: the failure is
reported to the caller instead of guessed from outside, and one failure never takes the rest of the engine down.

What no handler can catch, here as in any Rust program: a panic while a panic unwinds (in a destructor), running out of memory
(`handle_alloc_error` aborts), a stack overflow, a build with `panic = "abort"` (the `android` profile unwinds). These end the
process; the hook has logged a panic's message first.

### Threads

| Thread | What runs on it |
| --- | --- |
| Android's main thread | Only posts to the other threads. `StykStage.detach` (from `surfaceDestroyed`) waits until the render thread has let go of the surface, at most one frame and never more than two seconds: Android requires that nothing draws on a surface once `surfaceDestroyed` returns. Opening a document, waiting for a frame and drawing on the CPU throw `IllegalStateException` there (`Threads.requireBackground`). |
| `styk-render` (one per stage) | The graphics device, the surface, the painter, every frame. Attaches itself to the JVM the first time it calls the stage's listener, as a daemon (it never keeps the process alive) and under its own name (it shows as `styk-render` in a Java stack trace or an ANR report), and detaches when it ends. |
| `styk-engine-N` (two per document by default, at most four) | The engine's work: pictures decoded, frames prepared. They end when the document is closed, at their next task, and drop what they hold there. |
| `styk-release` | Frees a closed document or stage, so that a large document's memory is never given back on the thread that closed it. |
| The caller's | Decoding a file (`StykDocument.open`), the tests' waits and CPU comparisons. |

## The stage

`stage::Stage` (Kotlin: `StykStage`) owns a render thread that owns everything drawn. A host adds it to its `SurfaceView`'s
holder; what is drawn is a `stage::Painter`'s (the proof's `DocumentPainter`).

**Backends**, in the order the host gives (by default all three): **Vulkan**, then **GLES**, both through wgpu with the limits
the browser's stage asks for (`Limits::downlevel_webgl2_defaults` at the adapter's sizes), then **the CPU**: the painter draws
with `styk-raster` and the stage copies the pixels into the window's buffer (`ANativeWindow_lock`). A backend that cannot be
opened is reported (`StageEvent.Refused`) and not tried again by that stage; one whose device is lost three times within ten
seconds counts as one that cannot be opened. Nothing able to draw is a failure the host reads (`StageStatus.failed`). The
surface takes an 8-bit format that is not sRGB, so the frame's bytes reach the screen unchanged, opaque alpha, and FIFO
presentation. Every backend is tested against the CPU rasterizer's picture (below); the desktop tests run the same stage code
on Vulkan and GLES of the computer's GPU.

**The surface lifecycle.**

| What happens | What the stage does |
| --- | --- |
| `surfaceChanged` (first) | Attach: an `ANativeWindow` with a reference of its own; a surface on the device kept from before when there is one (and its format matches), else the first backend that opens; the frame drawn. |
| `surfaceChanged` (size), a rotation within the activity | Resize: the surface configured again, the frame drawn at the new size. |
| `surfaceDestroyed` (background, rotation, the view hidden) | Detach: the surface dropped, then the window released, before `surfaceDestroyed` returns. The device and what the painter made on it (its renderer, its uploaded pictures) are kept, so returning is fast. |
| `onTrimMemory` (`TRIM_MEMORY_UI_HIDDEN` or more), no surface attached | `trimMemory()`: the device and everything on it released; the next attach makes them again. |
| The surface reports itself outdated or lost | Configured again, or made again on the same window; the frame is drawn on the next turn. |
| **The device is lost** | The desktop stage's rule (`docs/engine/rendering.md`, "A lost device"): reported (`StageEvent.DeviceLost`), nothing more drawn on it, everything made on it dropped, a new device made on the same window, the painter makes its renderer again and the document decodes its pictures again (as `Engine::redecode_images` does for the browser's new stage), and the frame is drawn again. Validation errors nobody captured are logged instead of panicking; running out of memory ends the device. |
| `close()` | The render thread releases the device, the surface and the window and ends; `close` does not wait for it. |

Two rules hold throughout: a frame is drawn only while a window is attached, and a surface texture is acquired only after the
painter said the frame can be drawn, so every texture acquired is presented (an acquired texture that is never presented
stalls Vulkan and Direct3D 12). Memory is bounded: one surface at a time, the device's resources sized by the last frame, and
none of either after `trimMemory` or `close`. `stage::live()` (Kotlin: `LiveResources.now()`) counts the windows, surfaces and
devices alive, for the tests.

## The proof

`document::Document` opens a project from its bytes with `styk-engine` (`.styk`, `.piv`, `.stk`, `.stkz`, `.json`), reports
width, height, frames, frame rate, figures and pictures, and prepares frames on its engine threads: the frames exports and
frame thumbnails draw (`ExportFrames`, the revision pinned when it opens), never evaluated on the render thread, never handed
out before every picture is decoded. `painter::DocumentPainter` draws the frame of a tick fitted and centred on the light grey
card frame thumbnails use (`styk_engine::thumbnails::card`), with `styk-render` (taking every decoded picture into its renderer
first, as the browser's stage does, 8 MiB at a time) or `styk-raster` on the CPU, and keeps what it drew last for the comparison.

## Tests

| Layer | What it states | Where |
| --- | --- | --- |
| Rust, desktop | Errors and panics as failures with their place; the registry; the D13 comparison; the eight fixtures' size, frame count and last frame; a refused file; a panicking engine thread failing its document; the stage on the CPU (the card, a document's frame byte for byte, resizes, twenty attach and detach rounds with no window left, a panic stopping it, a failed document, a refused backend and the next one drawing, nothing able to draw); on the GPU, Vulkan and GLES, seven documents against the CPU by D13, a lost device replaced and the frame right again, three losses giving the backend up, a detached stage keeping its device until trimmed. | `cargo test -p styk-android` |
| JVM | The records the library returns, the backends' numbers, the events, the main-thread guard (`RecordsTest`); and **the binding itself**, built for the desktop (`BindingTest`): loading registers all 21 methods and Kotlin declares no other, a panic in a call and on an engine thread arrive as `StykPanicException`, a refused file as `StykException`, a document reports its size and frames, closed handles answer "closed" on both sides, and a stage's render thread calls its listener as a JVM thread named `styk-render` and reports its panic. It skips, saying so, when the desktop binding is not built. The export provider's addresses: a file under its folders is served, one that leaves them (`..`, a link) names nothing (`ExportProviderTest`). | `android/styk/src/test` |
| Instrumented | The library loads and every declared method is registered; a panic in a call, a refused file and a panicking engine thread arrive as exceptions; opening on the main thread is refused; eight repository projects open with their size and frame count; a closed document's threads end; **the surface against the CPU** on Vulkan, GLES and the CPU backend, eight documents each (a backend the device cannot open is reported and skipped); a lost device; a panic on the render thread; **the lifecycle**: twenty rounds of a rotation, the background and back, and the view hidden and shown, the picture right after every step, one window, surface and device at the end, native heap growth under 16 MiB and PSS growth under 24 MiB (less than one leaked phone-sized surface); the measurement. Without the engine: text and a packet through the clipboard, another app's packet not taken, an oversize one refused unread (`ClipboardTest`); a shared GIF as a readable content address (`ShareTest`); a file saved to the gallery found only once published, a failed copy leaving nothing (`GalleryTest`); the export service in the foreground and its Cancel (`ExportServiceTest`). | `android/shell/src/androidTest` |

**The comparison with the CPU** reads the surface back as the system has it (`PixelCopy` reads the buffer last queued to the
`SurfaceView`'s surface) and compares it with `styk-raster`'s picture of the draw list the stage drew, with the same view, by
the app's parity rule exactly as `styk raster-parity` compares the two renderers (D13,
`docs/engine/decisions/0013-app-parity-rule.md`: no pixel more than 32 levels off together with its eight neighbours, a mean
beyond two levels of at most 0.25, alpha counted). The limits are fixed: a failing comparison means the code or the expectation
is wrong. `parity.rs` holds the rule for this crate; the same rule is written out in `styk-cli` and three tests of `styk-raster`
and `styk-export`, and no library crate offers it to all of them yet.

**The GPU tests on the desktop** follow the engine's rule (`styk-render/tests/support/gpu.rs`, which they include): a computer
without a hardware adapter fails them unless `STYK_ALLOW_NO_GPU=1` says so on purpose.

### Running the tests

`npm run android:test` uses the device `--serial` (or `ANDROID_SERIAL`) names, else starts an emulator of its own without a
window: an AVD it writes under `android/.emulator/` from the pinned image, on port 5584 (`emulator-5584`), stopped afterwards
unless `--keep` (the next run uses it again). It never touches a device or emulator it did not start or was not given. It
generates the measurement's documents with the performance system's workload generator (`perf/workloads.mjs`, small and large;
it needs `npm ci`), turns the device's animations off, runs `:shell:connectedDebugAndroidTest` `--repeat` times and prints the
measurement lines (also kept in `android/shell/build/measurements-N.txt`).

The emulator's graphics mode is `-gpu swiftshader_indirect` by default: the computer's processor draws, the same on every
machine and without loading a GPU other work measures on. `--gpu host` draws with the computer's graphics card through the
emulator's translation. **Neither says anything about a phone**: their numbers describe the computer, and a frame's time on a
phone's GPU must be measured on a phone.

An x86-64 emulator image needs hardware virtualization, which must be on in the computer's firmware; the script says so and
stops when the emulator's own check fails. ARM images do not run on an x86-64 computer with current emulators. On such a
computer, run the tests on a device (`--serial`).

## Platform services

`styk_platform::services` gives the core Android's own services through `styk_platform::android::install`; everything in
`engine/crates/styk-platform/src/android/` reaches the system through the NDK's C libraries (`ndk-sys`), and only functions of
API 26 are linked: the newer ones (the font iterator, API 29; AAudio's usage and content type, API 28) are looked up when used,
so the library loads on every supported version. The parts that call no system function (the resampler, the AAudio endpoint's
bookkeeping, the font roots, the configuration's values) are also built into the desktop's unit tests
(`cargo test -p styk-platform --lib android::`).

### Sound

| Part | How |
| --- | --- |
| Output (`AaudioOutput`) | One AAudio stream, 48 kHz stereo float, shared, low latency, usage media, written with AAudio's blocking write by a thread of the output's own (`styk audio output`, at Android's audio priority when the system allows it) that wakes every burst (2 to 5 ms) while a stream runs and sleeps while none does. The stream keeps 30 ms queued (rounded up to whole bursts). The stream driver of `styk-services` runs on it unchanged (`audio/endpoint.rs`): a reset is a pause and a flush, and the epoch counts from the frames written at that moment, since AAudio never resets its counters. |
| Clock (`MonotonicClock`) | `CLOCK_MONOTONIC`, the base of AAudio's timestamps and of input events. The stream clock's position is the frame AAudio says was presented (`AAudioStream_getTimestamp`), so the output's latency, Bluetooth's included, is in it; a stream that gives no timestamp within 500 ms falls back to the frames read less the queue, so the picture lags rather than leads. |
| A device that goes away | Headphones, Bluetooth or a call change the route and AAudio disconnects the stream. The endpoint opens a new stream on the new default device inside whatever call found it out and, when frames of the running epoch were queued in the old one, reports the driver's own case of a device that ran dry, so the driver anchors a new epoch where the renderer is (at most the 30 ms queued in the old stream are skipped). Only when no stream opens (four tries, 50 ms apart) is it the device loss the core reports, as on Windows. |
| Decoding (`MediaDecoder`) | The recording handed to the media extractor through a shared-memory file (`ASharedMemory`, API 26: nothing written to storage), its first sound track decoded by the phone's media codec (float samples when the codec gives them), then `audio/pipeline.rs`: the encoder's priming and padding cut by the extractor's `encoder-delay` and `encoder-padding` (the codec itself is told of none, so they are cut the same way on every phone; an MP3 decoder that drops its own 529-sample delay is accounted for at the end), FFmpeg's default downmix to stereo, a Kaiser-windowed sinc resampler to 48 kHz (polyphase, exact phases for every ratio of two common rates), FFmpeg's rounding to 16-bit. The desktop decoder's limits: 32 MiB in, one hour out, two minutes, a cancel seen within 10 ms, memory reserved before the output grows. Not byte-equal to FFmpeg's decode; the project keeps the original bytes, and a length that differs plays as the core's rule says (`docs/native/audio.md`, "A decode whose length is not the stored one"). |
| Audio focus (`AudioFocus.kt`) | The Kotlin half: the binding calls `request()` when the core starts playing and `abandon()` when it stops; its listener reports another app taking the sound for good or for a while (a call) and headphones pulled (`ACTION_AUDIO_BECOMING_NOISY`), and the binding sends the core's stop command. Nothing resumes by itself; a loss that only lowers the volume is Android's. |

### Fonts and the text environment

`AndroidFonts` asks the system's font iterator (API 29; below it the conventional folders) which files it has, and walks
their folders with the desktop's own bounded, validated walk (`crate::fonts::SystemFonts`): a face of a collection is repacked
into a standalone font when it is read, and a variable TrueType font lists once, as its default instance, which the text tool's
reader takes as it is (the reader applies no variation, as opentype.js did). CFF2 fonts and colour bitmap fonts (emoji) are
left out: the reader cannot draw them.

`AndroidTextEnvironment::shared()` holds the display's density (the interface scale is density / 160) and the person's language
for the font worker. Android announces a change (a language chosen, the display size, split screen) to the activity, so the
binding sends the configuration at start and on every `onConfigurationChanged`: `apply(densityDpi, locales[0].toLanguageTag())`
from Kotlin, or `apply_assets` with the activity's `AAssetManager`; `revision()` counts the changes. Until the first one the
system's properties stand in.

### Testing on a device

The services' device tests are Rust tests run on the device by `native-test`; on the owner's machine, through the phone's lock:

```
node scripts/android.mjs native-test -p styk-platform -p styk-host --test android --serial <id> --file <a three-minute MP3> -- --test-threads=1 --nocapture
```

`styk-platform`'s: two seconds of a quiet tone (-40 dBFS) with the stream clock against the monotonic clock, a seek, a stream
disconnected and replaced (the disconnect is simulated: the stream acts as AAudio's disconnected one), the MP3, AAC, Ogg Vorbis
and Opus fixtures (length against FFmpeg's, channels, level), a cancelled and a refused decode, a three-minute MP3's decode time
(skipped without the file), the system's fonts listed and read back, the configuration. `styk-host`'s: every listed face
compiled into a text figure by the text tool's reader. Each prints its measurements on lines starting with `measured:`. The
library module's instrumented tests (`AudioFocusTest`) run with `node scripts/android.mjs gradle :styk:connectedDebugAndroidTest`
and `ANDROID_SERIAL` set; packaging the library needs the engine library for both ABIs (`npm run android:engine`).

## What CI runs

`.github/workflows/android.yml`, for changes under `android/`, `engine/`, the script, the toolchain file or itself, on Ubuntu:
the pinned toolchain with both Android targets, the pinned NDK (cached), `cargo test -p styk-android` (with
`STYK_ALLOW_NO_GPU=1`), the library for both ABIs with its 16 KB check, the debug library, the test host, the instrumented
tests' package and the JVM tests, which call the binding built for the runner (so a Kotlin declaration that drifts from the Rust
table fails CI); it uploads the two packages and the library, and writes their sizes to the run's summary.
Compiled Rust dependencies and Gradle's are cached (pull requests read what `main` wrote); the target is under ten minutes warm.
**It does not run the instrumented tests**: they need a device or an emulator with graphics, which the runners do not offer, as
`AGENTS.md` says of the browser suite. Run `npm run android:test` before merging a change to the stage, the binding or the
Gradle project.

## Video export, the clipboard, sharing and the gallery

The core's services for these (`styk_services::video`, `clipboard`, `share`) have their Android implementations in two halves:
what the NDK reaches is Rust in `styk-platform`, what needs the framework's Java API is Kotlin in the library module.

| Service | Android half | What it does |
| --- | --- | --- |
| `VideoService` | Rust: `styk_platform::android::video::MediaCodecVideoService`, installed by `android::install` | MP4 (H.264, AAC) and WebM (VP9 or VP8, Opus) through `AMediaCodec` and `AMediaMuxer`; what the phone offers asked at run time; the file staged beside its destination and renamed when complete (`docs/native/video-export.md`, "Android"). |
| (a long export) | Kotlin: `ExportService` | A foreground service (type media processing on Android 15 and later, data sync on 10 to 14) with a progress notification and a Cancel action, so that Android keeps the process while the person is in another app. It runs nothing itself. |
| `SystemClipboard` | Kotlin: `SystemClipboard`, `AndroidClipboard` | Text through the clipboard manager; the app's packet (the bytes `styk_services::clipboard::Packet` framed) as a file of the cache, written whole and renamed, at the app's own content address under the desktop's format name. Another app's address is not ours; an oversize packet is refused before it is read; the Rust side checks the bytes and refuses a foreign one with today's message. |
| `ExportDestination::share` | Kotlin: `ExportShare`, `AndroidExportShare`, `ExportProvider` | The share sheet's intent with a read grant for a content address of `ExportProvider` (read only, not exported, files under the app's `exports` and its cache's `shared` and `clipboard` folders only). |
| `ExportDestination::save_to_gallery` | Kotlin: `Gallery`, `MediaStoreGallery` | Videos to Movies, pictures to Pictures, in a folder of the app's: a media store item pending (hidden) while its bytes are copied, published in one update; a failure deletes it. Android 8 and 9: a hidden name in the public folder, a rename, the media scanner. |

**Permissions** the library's manifest declares (merged into the app's): `FOREGROUND_SERVICE` and its types
`FOREGROUND_SERVICE_MEDIA_PROCESSING` and `FOREGROUND_SERVICE_DATA_SYNC` (all normal permissions, granted at install) for the
export service; `POST_NOTIFICATIONS` for its progress notification on Android 13 and later (a runtime permission the interface
asks for; the export runs without it, the notification is then not shown); `WRITE_EXTERNAL_STORAGE` and
`READ_EXTERNAL_STORAGE` up to Android 9 only, for saving to the gallery there (Android 10 and later write their own media store
items without a permission). The clipboard, sharing and the provider need none. The provider's authority is
`<application id>.styk.files`.

**Threads.** Writing or reading a clipboard packet, saving to the gallery, and a video export's encoder work happen off the main
thread (`Threads.requireBackground` refuses the main thread); building the share intent, starting the share sheet and starting
or updating the export service are quick calls the interface makes from wherever it is.

**What the binding wires** (agent B's `exports.rs` and `NativeBridge.kt`; nothing here adds a native method):

1. `styk_platform::services` already gives a host the video service on Android (`android::install`).
2. A `SystemClipboard` for `Services` (a field the services bundle does not have yet) that calls `AndroidClipboard` from a worker
   thread attached to the JVM: `write(Payload::Text)` to `writeText(label, text)`, `write(Payload::Packet(p))` to
   `writePacket(label, p.bytes())`, `read(accept, …)` to `read(kinds, clipboard::MAX_BYTES + 36)` with `ClipContent.Packet`
   given to `Packet::from_bytes` (a refusal is the paste's error) and `ClipboardTooLargeException` mapped to
   `ClipboardError::Refused` with `desktop.sharedClipboard.errors.theClipboardExceedsThe256MBLimit`; `null` is `Ok(None)`. A
   read only succeeds while the app is in the foreground (Android 10 and later).
3. An `ExportDestination` for `Services` (another new field): `share` to `AndroidExportShare.share(activity, file, mediaType,
   title)` on the interface's activity, `save_to_gallery` to `MediaStoreGallery.save(file, mediaType, displayName)` from a worker
   thread, its `Uri` as the `GalleryItem`'s address and `IllegalArgumentException` as `ShareError::NotMedia`. The file must be in
   the provider's folders: an export meant for sharing is written to `filesDir/exports` or `cacheDir/shared`.
4. The interface starts `ExportService` with its texts when a video export begins (while the app is in the foreground), sends
   it progress, stops it when the export ends, and sets `ExportService.onCancel` to send the core the export's cancel.

**Running the tests on a phone.** The Rust tests of the video service run on a device with
`node scripts/android.mjs native-test -p styk-platform --test android_video --serial ID` (built for `arm64-v8a`, pushed to
`/data/local/tmp`, run with `adb shell`, removed); the Kotlin halves' instrumented tests are part of `npm run android:test`, or
alone with `node scripts/android.mjs gradle :shell:connectedDebugAndroidTest -x :styk:checkEngineLibraries
-Pandroid.testInstrumentationRunnerArguments.class=com.stykanimate.shell.ClipboardTest,com.stykanimate.shell.ShareTest,com.stykanimate.shell.GalleryTest,com.stykanimate.shell.ExportServiceTest`
with `ANDROID_SERIAL` set (they never load the engine library, so the packaging check for it is skipped and the library need
not be built). The clipboard test reads the person's clipboard first and puts it back, and is skipped rather than
touch one it could not put back; the gallery test saves into Pictures under a name of its own and removes what it saved.

## What a later task replaces

Binding the application core (`styk_host::Host`) replaces what the library **exposes**, not how it is built, loaded, drawn or
tested.

- **Replaced:** `document.rs` and `painter.rs` (the host owns documents and frames; its painter draws the core's stage view with
  `styk_core::stage::Painter` on the device the stage hands it, implementing `stage::Painter`), the `document*`, `stageShow` and
  `stageCompare` functions of `binding/exports.rs` and their Kotlin side (`StykDocument`, `DocumentInfo`, `StykStage.show`, `Parity`).
  The parity test then compares the core's own CPU picture.
- **Kept:** `failure.rs`, `registry.rs`, `stage.rs` (render thread, lifecycle, backends, device loss), `binding/glue.rs`,
  `android/window.rs`, `android/log.rs`, the registration table and its two tests, the desktop build of the binding and
  `BindingTest`'s pattern, `NativeBridge`'s pattern, `StykStage`'s surface handling, `StageStatus` and `StageEvent`,
  `Threads`, the scripts, the Gradle project, the CI job and the lifecycle tests.

How the core's commands and view models should cross (a recommendation; the later task decides):

- **One schema, generated on both sides.** The Rust types of `styk-core`'s commands and view models are the source; a
  generator (an `xtask` beside the core's existing generators) writes the Kotlin side and a hash of the layout that
  `JNI_OnLoad` checks against the one Kotlin was generated with, as the method table is checked now. Hand-written JNI for
  dozens of types is how the two sides drift.
- **View models: a flat binary layout read in place.** `frame()` writes the frame's view models into a buffer the library
  owns and reuses; Kotlin reads it through one direct `ByteBuffer` (`NewDirectByteBuffer`, no copy) with generated accessors
  that read fields at offsets: no object per timeline cell, no garbage per frame, one JNI call per frame. A timeline of
  thousands of cells costs its bytes, not thousands of allocations. Typed records made by JNI calls per field, or a general
  serialization (UniFFI's records, JSON), allocate per cell per frame on Android's collector.
- **Commands: small typed messages** encoded with the same generated codec into a byte array, one `send` call per input;
  they are few and small, so their cost does not matter, their types do.

## What is left

- The instrumented tests have been compiled but not yet run: the computer this was built on has hardware virtualization off in
  its firmware, so no emulator starts there. Their first run on a device or an emulator is the next step.
- On a real phone, before anyone calls the stage fast or correct: Vulkan and GLES on Adreno, Mali and PowerVR drivers (tile-based
  GPUs, their MSAA and float-texture limits, the GLES fallback on devices whose Vulkan is 1.0 only); the swapchain's
  pre-rotation in landscape (wgpu presents unrotated and the compositor turns the picture, which costs a pass); frame pacing and
  thermal throttling; engine threads on big and little cores; picture budgets on 3 and 4 GiB devices; a device booted with 16 KB
  pages loading the library; `onTrimMemory` and the process being killed in the background.
- One library crate holding the D13 comparison for every caller.
