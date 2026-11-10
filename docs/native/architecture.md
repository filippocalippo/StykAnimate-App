# The native app: architecture

StykAnimate becomes one native Rust program per platform: the engine running natively, a native interface, no
Electron, no Chromium and no Node at runtime. [README.md](README.md) says where the work stands and how to work on it.

## Crates

One Cargo workspace (`engine/`, members `engine/crates/*`) holds the engine and the application. The engine crates
keep their boundaries ([../engine/README.md](../engine/README.md)). The application adds:

| Crate | Owns | Depends on |
| --- | --- | --- |
| `styk-trace` | The instrumentation layer: `span!`, `counter!`, `mark!`. With its `enabled` feature off (the release build) they compile to nothing. | nothing when off |
| `styk-services` | The platform service traits and their plain data types: files, dialogs, clipboard, fonts, storage, recovery, updates, audio output, video encoding, image codecs, telemetry, shell, input devices, network. Test fakes for each. No OS code. | std |
| `styk-platform` | The implementations of `styk-services` per target: `windows/`, `macos/`, `linux/`, `web/`. | `styk-services`, OS crates |
| `styk-core` | The application: app and view state (documents, tabs, selection, tools, playhead, panels), every command and shortcut and undo grouping, the docking layout model and its solver, settings, the view models panels display, the stage's view (zoom, pan, hit-testing, drag sessions), frame scheduling, the automation mode. Plain Rust, no toolkit. | engine crates, `styk-services`, `styk-trace` |
| `styk-design` | Tokens (both themes), icons and bundled fonts, as plain data generated from `src/styles/tokens.css` and `src/icons.mjs`. | nothing |
| `styk-host` | Starting the core on the platform's services, and the loop a front end drives: `Host::start`, `open`, `send(Command)`, `frame()`, `progress()`. Attaches no settings, recovery or library unless handed them. | `styk-core`, `styk-platform`, `styk-services` |
| `styk-devtools-engine` | Headless developer workers: bounded captures, control dispatch, owner inspection and profiling. No views. | `styk-core` inspection APIs, `styk-services`, `styk-platform`, `styk-trace` |
| `styk-cli` | The headless tools (`styk` binary). | engine crates; the core behind `app-tools` |
| `xtask` | `cargo xtask design generate|check`, `locales generate|check`, `check`. | std |

The front end is one more crate on top of `styk-host`, on the toolkit the owner chooses. Until then the candidates
live in their own workspace, `engine/trials/` ([trials.md](trials.md)), so a toolkit's dependencies never enter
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
device and shows that. GPU caches are bounded by bytes and released by resource lifetime.

## The automation mode

`styk_core::automation` (header `styk-auto/1`) is the one script language: timestamped commands, pointer and pen
samples at stage coordinates, keys, waits, measurements and screenshots, run through the same core commands the
interface sends. The front end that is built out drives it against the real window; the headless tools run the same
scripts where no window is needed.

`STYK_BACKGROUND_WINDOW=1` opens every window off-screen and without focus, so a run by an agent or a script never
covers the desktop of the person at the computer.

## Platforms

Windows is built and verified first ([N8](decisions/0008-windows-only-review-by-risk.md)). macOS, Linux, the web build
and mobile come later as ports, not rewrites: every OS call is behind a `styk-platform` trait, the GPU is reached only
through wgpu, and nothing in the core or the engine assumes what only Windows allows. Constraints found for the web
build are in `web.md`.
