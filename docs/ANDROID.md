# Android

StykAnimate's Android app (application id `com.stykanimate.app`) is a Kotlin interface over the same Rust engine and
application core the desktop and browser app run. This page is the contract for what exists of it so far: the Rust library
Kotlin loads (`libstyk_android.so`), the application core (`styk-core` on `styk-host`) running on a thread of its own with
the stage it draws on an Android `Surface`, the Kotlin API an interface is written against ([The Kotlin API](#the-kotlin-api)),
a Gradle project with a Compose app, library module and test host, their tests and their CI job.

Start with [the Android preview and parity matrix](ANDROID-PORT.md) for what can be tried, its limits and evidence.
[Interface](ANDROID-INTERFACE.md) describes the screens. [Editor](ANDROID-EDITOR-PARITY.md) covers the panels.
[Verification](ANDROID-VERIFICATION.md) describes the live desktop → Android → desktop checks.

`styk-android` owns the binding. File formats, editable state and rendering stay in the shared crates. Changes to
shared behavior (for example GIF cadence and touch selection) need desktop regression checks as well.

## Layout

| Where | What |
| --- | --- |
| `engine/crates/styk-android/` | The library. `app/` (the application core on its thread: `painter.rs` the host as the stage's painter, `facts/` one encoder per section, `incoming/` one handler per part, `state.rs`), `schema/` (what crosses, one file per part) and `wire.rs` (its writer and reader), `failure.rs` (errors and panics), `registry.rs` (objects Kotlin holds), `stage.rs` (the render thread and the surface lifecycle), `binding/` (the `jni` feature: `glue.rs` the JNI plumbing, `exports.rs` the library's and the stages' functions, `app.rs` the core's) and `android/` (Android only: `window.rs` the `ANativeWindow`, `log.rs` logcat). `document.rs`, `painter.rs` and `parity.rs` are [the proof](#the-proof), kept for the stage's tests. Without the `jni` feature only the plain-Rust parts compile (what `npm run engine:test` builds); with it on the desktop, the binding is the library the Kotlin JVM tests load. |
| `android/` | The Gradle project (Kotlin DSL, `gradle/libs.versions.toml`, the wrapper). |
| `android/styk/` | The library module `com.stykanimate.engine`: `StykCore.kt` (the application core), `generated/` (what crosses, written by `cargo xtask android generate`: never edited by hand), `Motion.kt` (a `MotionEvent` as samples), `StykText.kt` (the catalogue's texts, the icons), `NativeBridge.kt` (the native methods), `StykStage.kt` (a stage, a `SurfaceHolder.Callback`), `StykDocument.kt`, `StageRecords.kt` (status, events, backends), `StykException.kt`, `Threads.kt`, `AudioFocus.kt` (playback's audio focus, [Sound](#sound)); the Android halves of the core's services ([below](#video-export-the-clipboard-sharing-and-the-gallery)): `SystemClipboard.kt`, `ExportProvider.kt`, `ExportShare.kt`, `Gallery.kt`, `ExportService.kt`. No interface toolkit: no Compose, no view but the `Surface` it is handed. JVM tests in `src/test/`; instrumented tests of what needs the framework but not the engine in `src/androidTest/`. |
| `engine/crates/styk-platform/src/android/` | The platform services on Android ([Platform services](#platform-services)): `audio/` (AAudio output, media-codec decoder, resampler), `fonts.rs`, `environment.rs`, and `install`, which `styk_platform::services` calls. Their device tests: `engine/crates/styk-platform/tests/android.rs` and `engine/crates/styk-host/tests/android.rs`. |
| `android/app/` | The app `com.stykanimate.app`: the Kotlin interface (Jetpack Compose) over `android/styk`. Its contract is [ANDROID-INTERFACE.md](ANDROID-INTERFACE.md). |
| `android/shell/` | The test host `com.stykanimate.shell`: one activity with a `SurfaceView`. **Not the product's interface** ([README](../android/shell/README.md)). Instrumented tests in `src/androidTest/`. |
| `scripts/android.mjs` | Builds the library, runs Gradle, runs the instrumented tests on a device. |
| `.github/workflows/android.yml` | The CI job. |

## Commands

From the repository root. They need the Android SDK (`ANDROID_HOME` or `ANDROID_SDK_ROOT`) with the pinned NDK (or
`ANDROID_NDK_HOME` pointing at that version), rustup, and a JDK 21 for Gradle (the app's screenshot plugin is built for it); nothing depends on Android Studio or
on where these are on a machine, and each says what to install when something is missing.

| Command | Does |
| --- | --- |
| `npm run android:engine` | `libstyk_android.so` for `arm64-v8a` and `x86_64` (`-- --abi x86_64` for one): `cargo rustc --crate-type cdylib` of `styk-android` with the `android` profile, linked by the NDK's clang for API 26 with 16 KB pages, then checked: the script reads every LOAD segment's alignment and fails below 16 KB. Adds the Rust targets to the pinned toolchain when they are missing. Output: `engine/target/android/jniLibs/<abi>/` (stripped, what Gradle packages) and `engine/target/android/symbols/<abi>/` (with debug information, for symbolizing a crash). |
| `npm run android:build` | The library, the binding built for this computer (`cargo rustc --crate-type cdylib --features jni`, the dev profile, into `engine/target/debug/`), then Gradle: the debug library (`styk-debug.aar`), the app (`app-debug.apk`), the test host (`shell-debug.apk`), the instrumented tests' packages, and the JVM tests (not the app's screenshots), which load that binding; it prints the app's size and the engine's share of it. `-- --skip-engine` reuses the Android libraries. |
| `npm run android:test` | The instrumented tests on a device (below). `-- --repeat 3`, `--serial <id>`, `--keep`, `--gpu host`, `--skip-build`. |
| `npm run android:jvm` | The binding for this computer, then every module's JVM tests but the app's screenshots: the application core runs in them, no device (`-- --tests '*CoreTest*'` for some). |
| `npm run android:ui-test` | The app's JVM tests on the real core (its presenters and flows): [ANDROID-INTERFACE.md](ANDROID-INTERFACE.md), "Testing". |
| `npm run android:shots` | The app's screenshots at every size and theme, into `android/app/build/shots/` (`-- --record`, `-- --compare`). |
| `npm run android:app-test` | The app's instrumented tests on a device, with the options of `android:test`; its screenshots come back to `android/app/build/device-shots-N/`. |
| `cargo xtask android generate` (from `engine/`) | The Kotlin side of the schema (`android/styk/.../generated/`); `check` fails when it is stale. |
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
| Android Gradle Plugin, Kotlin | 8.13.2, 2.2.21 | `libs.versions.toml` |
| The app's interface | Compose BOM 2026.06.01 (Compose 1.11.4, Material 3 1.4.0), activity-compose 1.13.0, Lifecycle 2.10.0, core-ktx 1.18.0: the newest that AGP 8.13 and compileSdk 36 build (Compose 1.12 and Lifecycle 2.11 ask for compileSdk 37) | `libs.versions.toml` |
| Screenshot tests | Paparazzi 2.0.0-alpha05 (test only; its tests need Java 21) | `libs.versions.toml` |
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

A core's `styk-render` thread is the core's thread: it runs the host (`styk_host::Host`) and its painter, encodes and publishes
the facts, and calls the core's listener there. The core's own workers (frames, pictures, recovery, exports) are the host's.

## The Kotlin API

The interface is written against `com.stykanimate.engine.StykCore` (the application core) and the classes generated beside
it (`com.stykanimate.engine.generated`). A screen never holds a document or edits one: it **reads facts** and **sends
messages**, and the core on its own thread does the rest, as the desktop's core does.

### Starting, and the threads

```kotlin
// In a ViewModel or the Application, on a background thread (it blocks until the core has started, tens of milliseconds):
val core = StykCore.start(StykCore.Config(dataDir = context.filesDir.resolve("styk")), object : StykCore.Listener {
    override fun onFacts(serial: Long) { mainHandler.post(::render) }   // on the core's thread: post, never wait
})
surfaceView.holder.addCallback(core.surfaceCallback)                     // the stage: handed over, resized, lost
core.setDensity(resources.displayMetrics.density)
core.device(coarse = true, width = widthDp, height = heightDp)            // at start and on every resize or rotation
```

| Call | Thread | Cost |
| --- | --- | --- |
| `StykCore.start` | a background thread (refused on the main thread) | blocks until the core has started |
| `facts()` | any | never waits; copies and decodes only the sections that changed (none: the same object back) |
| `send { … }` and every message call (`run`, `seek`, `open`, `pointer`, `motion`, `background`, …) | any | never waits: copies its bytes and posts them, microseconds |
| `surfaceCallback.surfaceDestroyed` | the main thread (Android's) | waits until the core's thread has let go of the surface: one frame at most, two seconds at the very most |
| `close()` | not the main thread, unless the activity is finishing | waits for the core's thread to end, a few seconds at most |
| `testing.awaitFacts`, `testing.paint` | a test's thread (refused on the main thread) | blocks |

The core's thread owns the core, the stage's device and its surface; nothing it does waits for the main thread, and the main
thread never waits for it: a slow command delays the next facts, never a frame of the interface (`CoreTest`,
`aSlowCommandNeverMakesTheCallerWait`). **Never on the main thread:** `start`, `close` (outside `onDestroy` of a finishing
activity), the `testing` waits, and any loop that polls `facts()` waiting for a change: render when `onFacts` says so.

### Reading facts

`facts()` returns a `Facts`: every section of the core as an immutable Kotlin value (data classes, generated), each section a
property (`registry`, `documents`, `playhead`, `selection`, `timeline`, `notices`, `dialogs`, `jobs`, `stage`, `build`, `home`,
`effects`, `properties`, …). A section that
did not change since the previous `Facts` is **the same object**, so a screen compares by reference and skips its work:

```kotlin
fun render() {
    val facts = core.facts()
    if (facts.playhead !== shown.playhead) timeline.scrubTo(facts.playhead.tick)
    if (facts.registry !== shown.registry) toolbar.show(facts.registry.commands.filter { !it.hidden })
    shown = facts
}
```

What crosses is bounded by what a screen shows, never by the document: the timeline crosses as the window of rows and frames
the screen asked for (`setTimelineWindow(firstRow, rows, firstFrame, frames)`), the Properties panel as the selection's
sections. During a scrub only the `playhead` section changes, so only it is copied and decoded. A screen that draws many
cells itself can skip the values and read a section in place, allocating nothing (`TimelineRowView` and the other `…View`
readers over `facts.buffer(TimelinePart.SECTION)`).

Labels in the facts are already in the interface's language (`setLanguage("it")`); each command also carries its catalogue
key (`CommandState.labelKey`), its enabled state and why not (`reason`: its feature not there yet, another workspace, the
selection), whether it is hidden in this workspace, whether it is a toggle and checked, whether it destroys work, and its
icon. Undo and Redo are enabled whenever the workspace allows them, as on the desktop: the core does not tell whether there is
anything to undo.

### What a frame costs the main thread

Measured by `CoreCostTest` (`npm run android:jvm`), on the performance system's small, large and stress scenes (240, 30,000
and 200,000 segments a frame), the stage at a phone's 1080 × 2340 pixels: what crosses during a scrub is the playhead's 48
bytes a frame, the same for every scene, and during a drag about 710 bytes (the selection's facts); warm, decoding a frame's
changed sections takes a few microseconds whatever the scene (the playhead 0.2 to 2 µs, the selection 1 to 18 µs, the
12-row timeline window 1 to 25 µs on this computer, which other builds were loading); a read with nothing new costs about
0.3 µs and a send about 0.5 µs. From a frame's wake-up to its facts, the main thread spent 70 to 230 µs at the median
and at most 0.35 ms at the 95th percentile on a desktop computer, most of it the wake itself. **The budget is 1 ms at the 95th
percentile on a phone**, whatever the document; the phone's own numbers come from the instrumented measurement. One section
is heavy: the command registry (about 36 KB, 110 to 200 µs to decode here) crosses whenever a command's state changes, which a
selection or a workspace change does once per gesture, never once per frame.

### Sending a command

A button runs a registry command by its id: `core.run("undo")`; one that takes a number, `core.run("timeline-seek", 12.0)`.
Everything else a screen does is a message of its part, written by the generated writers into one batch:

```kotlin
core.send { seek(12.0); timelineWindow(0, 12, 0, 48) }
```

A message the core cannot run (an unknown command, a property edit not wired yet) becomes a notice for the person in the
`notices` facts, never a crash. Work that takes time shows in the `jobs` facts (an opening, a save, an export with its
progress; `cancelJob`). A file picker the core asks for shows in `dialogs` with its MIME types: show the system's picker and
answer with `answerDialog(id, address, name)` (or a `File` in the app's storage, or `null` when the person dismissed it).

### Following a drag

Hand every `MotionEvent` of the stage's view to `core.motion(event)`, from `onTouchEvent` (and `onGenericMotionEvent` for a
pen's hover). One call per event carries its whole history: every sample's position, pressure, tilt, orientation, tool
(finger, pen, eraser, mouse), the pen's buttons and its time; a pointer the system cancels (a rejected palm) is marked so,
and its gesture leaves nothing. The core decides what the event means (a tap on a joint selects it, a drag past the slop
moves it, two fingers lifted together undo, a long press opens the menu: `docs/native/stage.md`, "Touch"), Draw's strokes
read the samples with their pressure, and the stage draws the result on its own thread. A screen that recognises a gesture
itself (a pinch on the stage) sends the result instead: `zoom(factor, x, y)`, `pan(dx, dy)`, in logical pixels; the modifier
dock's buttons send `modifier(DockModifier.ADD, Press.DOWN, time)`. Nothing waits: the main thread spends a copy of the
event's samples, nothing else.

### Build

`facts.build` is the whole Build workspace (`docs/native/build.md`): the session (`active`, `mode`, the exit `question`
answered with `buildAnswer`), Structure as the window the screen asked for (`structureWindow(firstRow, rows)`; a row's
`index` is what `structureSelect`, `structureBranch`, `structureFold` and `structureMove` name), the tool and aids
(`buildTool`, `buildToggle`), the stage header's message (`hintTitle`, `hintMessage`, `hintCancel` → `buildDraft(1)`), and
what Build draws over the stage's picture in stage points (`path`, `band`, `circle_*`, `markers`, `highlightLines`, the rig
guides `connector`, `rings`, `driven`, the parts selected together `marks`, Test rig's `testHandles`): draw it on a canvas
over the surface, nothing else computes it. Properties' `rig` section is a slot row (`selection` part, kind 16) whose rows
are `facts.build.rig`, edited with `rigEdit(id, kind, number, choice, on)`; its pick buttons and Link's buttons run their
command with `run(...)`. A long press answers `facts.build.menu` (what applies to the joint, part, fill or canvas under it,
`menuOn`, at `menuX`, `menuY`): run the chosen row's `command`. While `test` is on, the stage shows the copy Test rig poses;
`rigTest(action, number)` sets its joint, length and angle, resets, fits and closes it. Build's commands (split, delete, the
order, the rig's, `rig-test`) run by id like any other.

### The lifecycle

`onStart` → `core.foreground()`, `onStop` → `core.background()` (unsaved work gets its recovery copy now), `onTrimMemory(level)`
→ `core.trimMemory(level)`, `onConfigurationChanged` → `core.configurationChanged(configuration)` (the display's density and
the person's language for the text tool's fonts). The surface needs nothing more than `core.surfaceCallback`: handed over,
the stage draws on it and the core hears the surface is ready; destroyed, the stage lets go of it before `surfaceDestroyed`
returns and the core hears it is lost. A lost graphics device is made again by the stage, and the core's stage paints again
on the new one. The shell's `CoreActivity` is wired exactly so, and is the pattern.

**What the core does with the app's `Context`** (`Config.context`, on the device), through `AndroidBridge`: the documents the
person picks through the system's pickers are read and written (registered once: a `content://` address given to `open` or to
`answerDialog` then works, permissions kept across restarts as `docs/native/documents.md` says); the system clipboard
(`AndroidClipboard`) and where a finished export goes (`AndroidExportShare`'s share sheet over the activity
`setActivity` named, `MediaStoreGallery`) are the core's services (`Host::clipboard`, `Host::export_destination`); playback
holds the audio focus while it plays, and another app taking the sound or headphones pulled out pause it (`AudioFocus`); the
display's density and language reach the fonts at start. A long export keeps the app alive with D2's `ExportService`: the
interface starts it when the `jobs` facts show an export, sends it the progress, stops it when the export ends, and sets
`ExportService.onCancel` to `cancelJob`.

**Backends.** The stage tries Vulkan, then GLES, then the CPU. A device whose Vulkan fails to start (a driver that refuses
it) is reported (`StageEvent.Refused`) and the next backend draws, with no crash: `SurfaceTest` forces the refusal on a
phone (`aVulkanThatFailsToStartFallsThroughToTheNextBackend`) and the stage's Rust tests on a computer.

**Workspaces.** `setWorkspace(Workspace.DRAW)` (Animate, Draw, Build); the `stage` facts say which is on.

### Texts and icons

`StykText.get(key, locale, args)` gives a text of the core's catalogue (the desktop's keys and translations, its plural rules
and number formatting), from any thread, in microseconds. A text the interface needs that the catalogue lacks is added to the
catalogue (`docs/LOCALIZATION.md`), never written in Kotlin. `StykIcons.drawable(name)` gives the design system's glyph by the
name or alias a command's `icon` carries: `cargo xtask android generate` writes every glyph of `styk-design`'s icon table as
an Android vector drawable (`res/drawable/styk_icon_<name>.xml`, black on a 24-unit grid: tint it) and `generated/Icons.kt`
maps names and aliases to them, so the phone draws the desktop's glyphs (Compose: `painterResource(StykIcons.drawable(id))`).
A vector drawable has no dashes: the five dashed glyphs are drawn solid.

`com.stykanimate.engine.generated.DesignTokens` is the design system's tokens, written by `cargo xtask design generate` from
`src/styles/tokens.css` (`design check` fails when stale): both themes (`DesignTokens.LIGHT`, `DARK`: colours as
`0xAARRGGBB` `Long`s, `Color(value)` in Compose), the palette's constants, and a phone's and a tablet's whole scale
(`DesignTokens.PHONE`, `TABLET`: the CSS's touch rules, so targets of 44 and 40, type a step up), with the safe areas
named as the platform's (`FROM_PLATFORM`). Where the phone's mockup keeps a value of its own, the interface keeps it on
top of these (`docs/native/design-system.md`, "The Kotlin form").

### Settings and the front-end preferences

The `settings` facts list every front-end preference with its value (`docs/native/settings.md`, "Front-end
preferences"): the hand, the bar, the quick tools per kind of selection, each gesture's switch, haptics, teaching and the
hints seen, the timeline at start, dimming at night. Read one with its typed key and write it with the generated message
writers, never with storage of the interface's own:

```kotlin
val left = Preferences.HAND.of(facts.settings) == "left"
core.send { set(Preferences.QUICK_FIGURE, listOf("mirror", "copy")); addWord(Preferences.HINTS_SEEN, "pose") }
```

`setSetting(key, value)` sets any setting of Settings by its key in the text form a `SettingValue` carries; a value the
setting cannot hold is refused with a notice. `resetSetting(key)` puts one back to its default. `SettingsTest` is the
pattern.

**The Settings page** is the core's one declarative table (`styk_core::settings::page`): `showSettings(section, query)`
fills `facts.settings.sections` (Interface, Canvas, Animation and, in the touch interface, Gestures) and `rows` (a
section's, or a search's best first), each row with its label, hint, control (switch, choice, slider, numbers, colour,
language), value, options and whether it holds its default; `hideSettings()` stops them crossing. Rows only a mouse or a
window has (the wheel's zoom, the touch interface's own switch) are not on a phone; the phone's own (the hand, haptics,
teaching, the timeline at start, dimming) and Gestures are not on a desktop.

### All tools, Home, and the menus a long press shows

**All tools** (`facts.tools`, `showTools(query)`, `runTool(id)`) is the command palette of a phone
(`styk_core::palette`): the recent commands first, then every command by the registry's category in today's order, each
tile with its label, glyph, state, why it cannot run now, and how a phone does it besides the tile (a gesture, a place:
it follows Settings › Gestures); the commands a phone does not have (windows, updates, a keyboard's keys, docking,
Tutorials and Privacy, which are product decisions) are the last group, disabled, with the reason. A search ranks
commands, Settings rows and Go to frame as today's palette ranks; a command run from the page is remembered (the
`recentCommands` setting).

**Home** (`facts.home`, filled while Home is in front) is the project list as Home shows it (`styk_core::home`): the
scopes with their counts, the search and the order (`homeView`, the `homeSort` setting), the window of cards the screen
asked for (`homeWindow`), each card with its origin, when it was opened and changed, how long it plays, its size, whether
its file is gone and whether it is open already, and the path of its picture (a PNG in the app's storage: decode it off
the main thread). `openProject`, `pinProject`, `fileProject` and `removeProject` arrange it. A folder's name is asked
through the core's generic ask (`askFolder`, `facts.home.ask`, `answerAsk`): a refused name comes back with today's
message under the field. `starts_here` says whether Home shows at start; `canvases` are Start's (a tap sends
`homeNew(id)`); `homeShow(shown)` shows Home over the open projects or leaves it; `homeZone(minutes)` gives the core the
person's UTC offset. A card's `open` is the tab it is open in (0 when not), and opening it brings that tab to the front;
`picture_stamp` changes when its picture does.

**Menus.** A long press on the selection's name or its pill's more button shows the selection's menu, and one on a
project in the switcher its tab menu: `styk_core::menus::object` and `menus::tab` (today's `objectMenuItems` and
`projectMenuItems`); the stage's own long press is `actions.rs` ("what applies here"). `ShellTest` drives Settings, All
tools and Home as an interface does.

### Tests on a computer

`npm run android:jvm` (`node scripts/android.mjs jvm [--tests PATTERN]`) builds the binding for this computer and runs every
module's JVM tests, with no device and no emulator. In them the core runs for real: `StykCore.start(Config(folder,
Platform.TEST, listOf(Backend.CPU)))` starts it on in-memory files, settings, palettes, recovery and project list (the data and projects folders are the
scratch folder's paths, in memory), without sound, with a
clock that moves only when a test says so (`testing.advanceClock(ms)`), so the same messages give the same facts on every run.
A test opens a repository fixture by its path (read from disk into the core's memory; nothing is written to disk), sends
messages and touch input, gives the stage a phone's surface in memory with `testing.attach(width, height, density)` (its view,
picking and drags then work), waits with `testing.awaitFacts { … }`, and reads the stage's picture as ARGB words with
`testing.paint(width, height)` for a screenshot test: the core's frame drawn on the CPU (`styk_core::stage::CpuPictures`, the
same view as the GPU painter's), over the pasteboard. Closing a core ends its thread, so Gradle's test worker exits.
`android/styk/src/test/kotlin/com/stykanimate/engine/CoreTest.kt` is the pattern.

### Adding to the API

Facts and messages are written once, in `engine/crates/styk-android/src/schema/`, one file per *part*: the facts of one area
(at most one section), the records they are made of, and the messages a screen sends about it. A part owns a *block* number
given once in the table in `schema/mod.rs` (its section's index, and its messages' codes `block × 100 + 1`, `+ 2`, … in file
order), so agents adding parts at the same time never pick the same number. Adding an area is adding `schema/<part>.rs`, its
encoder `app/facts/<part>.rs` and its handler `app/incoming/<part>.rs`, one line in each of the three lists, and running
`cargo xtask android generate` (from `engine/`), which writes `generated/<Part>Wire.kt` and regenerates `Wire.kt`'s `Facts`.
`cargo xtask android check` (part of `cargo xtask check`) fails when a generated file is stale, and the library refuses to
load with a Kotlin side generated from another schema (it compares the schema's hash in `JNI_OnLoad`).

## The stage

`stage::Stage` (Kotlin: `StykStage`) owns a render thread that owns everything drawn. A host adds it to its `SurfaceView`'s
holder; what is drawn is a `stage::Painter`'s: the application core's (`app::painter::CorePainter`, which prepares and presents the core's own stage, `styk_core::stage::Surface`, on the device the stage hands it) or the proof's `DocumentPainter`.

**Backends**, in the order the host gives (by default all three): **Vulkan**, then **GLES**, both through wgpu with the limits
the browser's stage asks for (`Limits::downlevel_webgl2_defaults` at the adapter's sizes), then **the CPU**: the painter draws
with `styk-raster` and the stage copies the pixels into the window's buffer (`ANativeWindow_lock`). A backend that cannot be
opened is reported (`StageEvent.Refused`) and not tried again by that stage; one whose device is lost three times within ten
seconds counts as one that cannot be opened. Nothing able to draw is a failure the host reads (`StageStatus.failed`). The
surface takes an 8-bit format that is not sRGB, so the frame's bytes reach the screen unchanged, opaque alpha, and FIFO
presentation. Every backend is tested against the CPU rasterizer's picture (below); the desktop tests run the same stage code
on Vulkan and GLES of the computer's GPU.

**Wake and coalescing.** The stage waits for the earliest pending editor clock, surface retry or device health
deadline. The transport must progress without another tap or a periodic GPU check. Explicit test clocks are not
advanced by this timer. During one render turn, only consecutive, isolated absolute seeks can supersede each other.
An edit, relative step, message batch, inspection or lifecycle command flushes the pending target before it runs.
A sequence of resize notifications returning to the original dimensions must still post a fresh surface image.
A failed GPU surface configuration is never used for acquisition.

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

Before the core was bound, a proof drew one document's frame on the stage (`document.rs`, `painter.rs`, the `document*`,
`stageShow` and `stageCompare` functions, `StykDocument`, `StykStage.show`, `Parity`). It stays for the stage's own tests:
the surface against the CPU rasterizer on every backend, the lifecycle rounds, the lost device and the measurement exercise the
render thread with a document the test controls. An interface never uses it: it uses `StykCore`.

`document::Document` opens a project from its bytes with `styk-engine` (`.styk`, `.piv`, `.stk`, `.stkz`, `.json`), reports
width, height, frames, frame rate, figures and pictures, and prepares frames on its engine threads: the frames exports and
frame thumbnails draw (`ExportFrames`, the revision pinned when it opens), never evaluated on the render thread, never handed
out before every picture is decoded. `painter::DocumentPainter` draws the frame of a tick fitted and centred on the light grey
card frame thumbnails use (`styk_engine::thumbnails::card`), with `styk-render` (taking every decoded picture into its renderer
first, as the browser's stage does, 8 MiB at a time) or `styk-raster` on the CPU, and keeps what it drew last for the comparison.

## Tests

| Layer | What it states | Where |
| --- | --- | --- |
| Rust, desktop | Errors and panics as failures with their place; the registry; the D13 comparison; the eight fixtures' size, frame count and last frame; a refused file; a panicking engine thread failing its document; the stage on the CPU (the card, a document's frame byte for byte, resizes, twenty attach and detach rounds with no window left, a panic stopping it, a failed document, a refused backend and the next one drawing, nothing able to draw); on the GPU, Vulkan and GLES, seven documents against the CPU by D13, a lost device replaced and the frame right again, three losses giving the backend up, a detached stage keeping its device until trimmed, a Vulkan that fails to start falling through to the next backend, a document shown at the tick of the one before drawing its own frame; **the application core as Kotlin binds it** (`app/tests.rs`): a pen stroke with pressure through the binding becoming one stroke of a new drawing layer, a cancelled palm on a drawing leaving nothing, a slow command never making the caller wait, the core's stage on the GPU against its CPU picture (D13), a project opened after another at the same tick drawing its own pictures; the wire both ways (`wire/sample.rs`), every part with its encoder and handler. | `cargo test -p styk-android` |
| JVM | The records the library returns, the backends' numbers, the events, the main-thread guard (`RecordsTest`); **the wire both ways** (`WireTest`): every section the Rust writer makes by a rule reads back as the generated values, every message the generated writers make reads back in Rust, and the Kotlin side was generated from the library's schema; **what a frame costs** (`CoreCostTest`, above); **the application core through its Kotlin API** (`CoreTest`): it starts at Home with every command labelled and tells its listener; a project opens by its path, a command changes it and Undo restores it; the timeline crosses as the window asked for and the selection with its Properties sections; a slow command never makes the caller wait; an unknown command is a notice; closing ends the core's thread; and **the binding itself**, built for the desktop (`BindingTest`): the registered native methods exactly match the Kotlin declarations, a panic in a call and on an engine thread arrive as `StykPanicException`, a refused file as `StykException`, a document reports its size and frames, closed handles answer "closed" on both sides, and a stage's render thread calls its listener as a JVM thread named `styk-render` and reports its panic. It skips, saying so, when the desktop binding is not built. The export provider's addresses: a file under its folders is served, one that leaves them (`..`, a link) names nothing (`ExportProviderTest`). | `android/styk/src/test` |
| Instrumented | The library loads and every declared method is registered; a panic in a call, a refused file and a panicking engine thread arrive as exceptions; opening on the main thread is refused; eight repository projects open with their size and frame count; a closed document's threads end; **the surface against the CPU** on Vulkan, GLES and the CPU backend, eight documents each (a backend the device cannot open is reported and skipped); a lost device; a panic on the render thread; **the lifecycle**: twenty rounds of a rotation, the background and back, and the view hidden and shown, the picture right after every step, one window, surface and device at the end, native heap growth under 16 MiB and PSS growth under 24 MiB (less than one leaked phone-sized surface); the measurement; a Vulkan the test makes fail falling through; `mesh-instances.json` on GLES with four samples and with one (the Mali experiment); **the application core on the phone** (`CoreDeviceTest`): a project opened with the device's services, its stage on the surface against its CPU picture, a pen's `MotionEvent`s making one stroke and a cancelled palm nothing, the main thread's cost per frame with the core behind the stage. Without the engine: text and a packet through the clipboard, another app's packet not taken, an oversize one refused unread (`ClipboardTest`); a shared GIF as a readable content address (`ShareTest`); a file saved to the gallery found only once published, a failed copy leaving nothing (`GalleryTest`); the export service in the foreground and its Cancel (`ExportServiceTest`). | `android/shell/src/androidTest` | `android/shell/src/androidTest` |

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
the pinned toolchain with both Android targets, the pinned NDK (cached), `cargo xtask android check` (the generated Kotlin side and icons are current: a schema changed without `cargo xtask android generate` fails here), `cargo test -p styk-android` (with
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

## What is left

- **Mali's GLES draws none of `mesh-instances.json`'s 3D faces** (Vulkan on the same GPU does; an engine finding, scheduled
  separately). The best guess: the one part only the faces use, a 4-sample `Depth24Plus` depth buffer in a layer pass whose
  4-sample colour resolves into a page of an array texture. The next phone run tells: `SurfaceTest`'s
  `glesDrawsTheMeshFacesWithOneSampleAndWithFour` draws the same frame on GLES with four samples and with one
  (`StykStage.singleSampleForTest`) and prints both comparisons. `SurfaceTest` lists the four-sample case as a known gap and
  fails when it starts to pass.
- **Closed:** the "renderer difference" on `project-images.styk` was the proof's stage keeping the previous document's frame
  when a new document was shown at the same tick (`DocumentPainter::show`); fixed with its test. The core's stage does not
  have it: each project has its own stage and frames, and the CPU picture keeps its pictures by document and generation
  (`a_project_opened_after_another_at_the_same_tick_draws_its_own_pictures`).
- **Closed:** Draw defers making the first drawing layer until a real stroke. An interrupted or
  cancelled first contact must leave no layer, dirty flag or undo entry. Dedicated pointer tests also cover keeping
  queued ink on the tool that received it when a later command switches tools in the same engine turn.
- **Now projected:** selected joints, touch modifiers, Undo/Redo, simple and advanced timeline selections,
  the preview camera, properties and picker state, private Library pages, sound clips, project and share status.
  Full desktop command coverage is not implied. See the [parity matrix](ANDROID-PORT.md) before enabling another control.
- **The registry is the one heavy section** (about 36 KB): it crosses whole when any command's state changes. Splitting the
  labels, which change only with the language, from the states would cut that to about 1 KB if the phone shows it matters.
- On a real phone, before anyone calls the stage fast or correct: Vulkan and GLES on Adreno and PowerVR drivers as well as Mali;
  the swapchain's pre-rotation in landscape; frame pacing and thermal throttling; engine threads on big and little cores;
  picture budgets on 3 and 4 GiB devices; a device booted with 16 KB pages loading the library; the process being killed in
  the background with unsaved work.
- One library crate holding the D13 comparison for every caller.
