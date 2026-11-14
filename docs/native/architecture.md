# The application core: architecture

The application core runs the engine natively under a native front end: no Electron, no Chromium and no Node at
runtime. The first front end is Android's. [README.md](README.md) says where the work stands and how to work on it.

## Crates

One Cargo workspace (`engine/`, members `engine/crates/*`) holds the engine and the application. The engine crates
keep their boundaries ([../engine/README.md](../engine/README.md)). The application adds:

| Crate | Owns | Depends on |
| --- | --- | --- |
| `styk-trace` | The instrumentation layer: `span!`, `counter!`, `mark!`. With its `enabled` feature off (the release build) they compile to nothing. | nothing when off |
| `styk-services` | The platform service traits and their plain data types: files, dialogs, the system clipboard (`clipboard`), fonts, storage, recovery, updates, audio output, video encoding, the destinations of a finished export (`share`: another app, the gallery), image codecs, shell, input devices, the updater and installer, and `Services`, every service a host starts the core on in one value. Test fakes for each (`services::fake::services()`: a whole platform of fakes). No OS code. | std |
| `styk-platform` | The implementations of `styk-services` per target, and one constructor of a target's defaults (`styk_platform::services(user_data)`): files, settings storage and recovery copies on Windows calls or on POSIX ones for Linux and Android (`posix/`: `flock` locks the kernel releases when a holder dies, `rename` and `renameat2` that never replace by accident, flushed folders); elsewhere they answer that they are unavailable (`unavailable.rs`). Randomness, the clock, threads, images and fonts are portable; video export is FFmpeg and Video for Windows on Windows and the media codecs on Android (`android::video`, `docs/native/video-export.md`); sound is Windows only so far. | `styk-services`, OS crates |
| `styk-core` | The application: app and view state (documents, tabs, selection, tools, playhead, panels), every command and shortcut and undo grouping, the docking layout model and its solver, settings, the view models panels display, the stage's view (zoom, pan, hit-testing, drag sessions), frame scheduling, the automation mode. Plain Rust, no toolkit. | engine crates, `styk-services`, `styk-trace` |
| `styk-design` | Tokens (both themes), icons and bundled fonts, as plain data generated from `src/styles/tokens.css` and `src/icons.mjs`. | nothing |
| `styk-host` | Starting the core on the services a front end hands in (`Options::services`), and the loop a front end drives: `Host::start`, `open`, `send(Command)`, `frame()`, `progress()`. Names no platform and makes no service of its own; attaches no settings, recovery or library unless handed them. | `styk-core`, `styk-services` |
| `styk-devtools-engine` | Headless developer workers: bounded captures, control dispatch, owner inspection and profiling. On `native-next` with the paused desktop front end. | `styk-core` inspection APIs, `styk-services`, `styk-platform`, `styk-trace` |
| `styk-cli` | The headless tools (`styk` binary). Its tools on the core (`styk audio`, `styk video`, profiling, behind `app-tools`) stay on `native-next`. | engine crates |
| `xtask` | `cargo xtask design generate|check`, `locales generate|check`, `vfx generate|check`, `check`. | std (Node for the generators) |

A front end is one more layer on top of `styk-host`. Android's is Kotlin, through a JNI binding crate; the paused
desktop candidates live in their own workspace, `engine/trials/` (`trials.md`), both on the `native-next` branch, so a toolkit's dependencies never enter
`engine/Cargo.lock`.

Dependencies point one way: front end → `styk-host` → `styk-core` → engine crates and `styk-services`. The engine types
the core passes on are re-exported in one place, `styk_core::engine`. Document data is read and written as JSON only
through `styk_doc::json` (V8-exact numbers and key order).

## One owner per concern

- **The document and its history** live in `styk-edit` sessions, one per project tab and one per movieclip entered,
  called directly in Rust by `styk_core::documents`. There is no second copy of the document: the interface reads the
  session through view models the core builds, cached by document revision ([documents.md](documents.md)).
- **View state** (selection, tools, playhead, layer focus, panels, zoom and pan) lives in `styk-core`.
- **Commands.** Every user action is a `styk_core::Command`. Shortcuts, menus, the command palette, buttons and the
  automation mode all produce commands; one registry names them and gives their labels, shortcuts and enabled state.
  A gesture is one history entry.
- **Arrangement.** The docking layout model is the only owner of where panels are ([docking-core.md](docking-core.md)).
- **Settings** are typed records in the core, read and written through `styk-services::storage`.

## The front-end boundary

A front end owns a `styk_host::Host` on its interface thread and does three things:

1. It turns input into `Command`s and calls `Host::send`.
2. It calls `Host::frame` once per drawn frame, and whenever `Host::progress` wakes it. `frame` never blocks.
3. It reads the core's view models (`core.timeline().model()`, `core.inspector().model()`, `core.dock()`, …) and
   draws them.

It never computes a feature and never writes the core's state in place. Widget state a toolkit keeps for itself
(hover, a scroll offset, a text cursor) stays in the toolkit; anything a feature depends on is the core's. A view that
needs something the core does not offer gets it added to the core first, with a test.

## Threads (D7 holds)

The interface thread runs the toolkit's event loop, the core's `dispatch` and the view. It never waits on a worker.

- **Frames**: `styk_core::frames` asks for frames by (document, revision, tick, view) from a pool of worker threads.
  Results carry the revision they were made for; stale ones are dropped. The frame cache is bounded by bytes
  ([frames.md](frames.md)).
- **Jobs**: opening, saving, autosave, picture decoding, exports, thumbnails and previews run as `styk-engine` jobs on
  worker threads, with bounded queues and cancellation.
- **Audio** has its own output thread; **input** from the pen arrives on the event loop with its timestamps.
- **Wakes**: workers notify one `Progress`; the front end polls it with its own waker and draws one more frame.

## One GPU device

The stage draws on the toolkit's own wgpu device, with no copy and no second device. The core's
`styk_core::stage::Surface` has two entry points ([stage.md](stage.md)):

- `prepare(Place, Gpu)`, before the toolkit's pass: where the stage is, and the device, queue and target format;
- `present(&mut RenderPass)`, inside the toolkit's pass, with the viewport on the stage's rectangle: the last complete
  picture. Nothing waits; the picture is whatever the paint worker last finished.

Any toolkit that gives a wgpu 30 render pass at a place in its painter order can host the stage this way (egui's paint
callback, Rune's effect slot). One that only takes a texture (Slint) gives the stage a texture of its own on the shared
device and shows that (`Surface::with_texture`). A front end whose interface is not drawn with wgpu at all, as Android's
views are not, does the same with a device of the stage's own: one device still, owned by the stage's side of the
binding. GPU caches are bounded by bytes and released by resource lifetime.

## The automation mode

`styk_core::automation` (header `styk-auto/1`) is the one script language: timestamped commands, pointer and pen
samples at stage coordinates, keys, waits, measurements and screenshots, run through the same core commands the
interface sends. The front end that is built out drives it against the real window; the headless tools run the same
scripts where no window is needed.

`STYK_BACKGROUND_WINDOW=1` opens every window off-screen and without focus, so a run by an agent or a script never
covers the desktop of the person at the computer.

## Platforms

Windows was built and verified first. Linux and Android build and run the core today, with their files, storage and
recovery on POSIX calls; their other services are ports, not rewrites: every OS call is behind a `styk-platform` trait, the GPU is
reached only through wgpu, and nothing in the core or the engine assumes what only Windows allows. A service a target
does not have yet answers so through its trait (`FileError::Unsupported`, `RecoveryError::Unavailable`), never with a
panic. Android is the next target; the web build of the core and macOS are not planned now.
