# The application core for native front ends

StykAnimate's desktop and browser app is the JavaScript interface in `src/` on the Rust engine compiled to WebAssembly
([../ARCHITECTURE.md](../ARCHITECTURE.md)). Beside it, in the same Cargo workspace, lives a second way to run the same
engine: an **application core** in plain Rust with no interface toolkit, on which a native front end is written. Read
this page first, then [architecture.md](architecture.md).

## Where it stands (2026-11-13)

- **The core is on `main`'s line as the application layer for native front ends.** `styk-core` (documents and tabs,
  selection, tools, the playhead, every command and its undo grouping, the view models panels show, the stage's view,
  frame scheduling, text, drawing, audio, export jobs, recovery, settings, languages, the automation mode),
  `styk-services` (the platform service traits), `styk-platform` (their implementations), `styk-host` (the loop a front
  end drives), `styk-design` (tokens, icons and fonts as data), `styk-trace` (instrumentation) and `xtask` (generators
  and checks) were brought from the paused native line onto `main`'s engine, which they run on unchanged.
- **The first front end is Android**: a Kotlin interface over `styk-host` through a JNI binding. The host takes every
  service it runs on from the front end (`styk_host::Options::services`; `styk_platform::services` builds a target's).
  Files, settings storage, recovery copies, randomness and the machine's memory exist for Windows and, on POSIX calls,
  for Linux and Android (`styk-platform/src/posix/`); a provider's documents (Android's `content://`) come through the
  `ContentProvider` trait the Kotlin half implements. Sound, video and Android's fonts are the next services.
- **The Windows desktop front end and the toolkit trials are paused** on the local branch `native-next` (egui, Rune and
  Slint shells in `engine/trials/`, the developer tools' workers in `styk-devtools-engine`), with the history of the
  discarded iced interface (plans, reports, screens, the widget and pattern pages).
- **The desktop and browser app are unchanged by it.** Nothing in `src/`, `desktop/` or `web/` uses the core, and the
  WebAssembly build compiles none of its crates. The core holds itself to today's app instead: its tests run today's
  JavaScript as the reference, and `cargo xtask check` fails when its copy of the interface's catalogue, design data or
  effect metadata differs from `src/`.

## Layers

| Layer | Crates | Rule |
| --- | --- | --- |
| Engine | `styk-doc`, `styk-edit`, `styk-eval`, `styk-render`, `styk-raster`, `styk-engine`, … | Shared with the desktop app ([../engine/README.md](../engine/README.md)). The core adds reads to it, never a different result. |
| Services | `styk-services` (traits), `styk-platform` (per OS) | Every OS call is behind a trait. A target without an implementation answers through the trait that the service is unavailable. |
| Core | `styk-core` | Every feature: state, commands, undo grouping, view models. No toolkit. Tested without a window. |
| Design | `styk-design` | Tokens, icons, fonts as plain data, generated from `src/`. |
| Host | `styk-host` | Starts the core on the platform's services and pumps it: `Host::start`, `open`, `send(Command)`, `frame()`. |
| Front end | one per platform (Android: Kotlin over a JNI binding) | Input to commands, one `frame()` per drawn frame, draw the core's view models. Nothing else. |

A front end never computes a feature. If a view needs something the core does not offer, the core gets it first, with
a test, and the view reads it. That boundary is what lets an interface be built screen by screen on mock data and wired
afterwards: the view model is the contract.

## Working on it

1. **Build what you change.** `cargo check --manifest-path engine/Cargo.toml -p styk-core` and that crate's tests while
   working; the whole workspace at the end.
2. **The core first, then the view.** A feature is a core change with a Rust test, then the view that draws it.
3. **Today's app is the reference.** Where the core mirrors a behaviour of `src/`, its test runs or records today's code
   (`engine/crates/styk-core/tests/support/*.mjs`). A difference made on purpose is stated in the test.
4. **Keep the generated data current.** A change to `src/locales/`, `src/styles/tokens.css`, `src/icons.mjs` or the
   effect descriptors (`src/vfx-registry.mjs`, `src/vfx-presets.mjs`, `src/vfx-localization.mjs`) is followed by
   `cargo xtask locales generate`, `design generate` or `vfx generate` (run from `engine/`).
5. **Runs stay off the person's desktop and data.** `STYK_BACKGROUND_WINDOW=1` on every launch; the host attaches no
   settings, recovery or library unless told to.

## Commands

```sh
cargo check --manifest-path engine/Cargo.toml -p styk-core                    # one crate
cargo test --manifest-path engine/Cargo.toml -p styk-core                     # its tests (Node runs the JavaScript references)
cargo test --manifest-path engine/Cargo.toml -p styk-core --test suite -- menus::   # one test file (tests/suite.rs lists them)
cd engine && cargo xtask check                                                # generated catalogue, design data, effect metadata
cargo check --manifest-path engine/Cargo.toml --target aarch64-linux-android -p styk-host   # Android (C code: the NDK's clang)
npm run engine:test                                                           # the engine and the core together
```

The stage's tests draw on a Vulkan device; `STYK_ALLOW_NO_GPU=1` says on purpose that a run has none (the CI runners),
and they then say so and pass. The platform's video and audio tests use the bundled FFmpeg
(`build/video-encoder/ffmpeg.exe`, `npm run build:video-encoder`) and skip, naming it, where it is not staged.

## The pages

These describe code on this branch:

| Page | What |
| --- | --- |
| [architecture.md](architecture.md) | Crates, owners, threads, the GPU, the front-end boundary |
| [documents.md](documents.md), [recovery.md](recovery.md), [settings.md](settings.md) | Documents and tabs, the engine host, recovery copies and autosave, settings |
| [commands.md](commands.md), [menus.md](menus.md), [overlays.md](overlays.md) | The command registry and shortcuts, the application menus, menus, dialogs and messages |
| [stage.md](stage.md), [frames.md](frames.md), [frame-parity.md](frame-parity.md), [render-memory.md](render-memory.md) | The stage's view and drags, frame scheduling, the native renderer against today's frames, its memory |
| [timeline.md](timeline.md), [docking-core.md](docking-core.md) | The timeline's transport and navigation, the docking layout model |
| [effects-movieclips-properties.md](effects-movieclips-properties.md) | Effect lanes, the Effects tab, movieclips and Properties' dialogs, and their Kotlin parts |
| [build.md](build.md), [draw.md](draw.md), [text-tool.md](text-tool.md), [text-input.md](text-input.md) | The Build and Draw workspaces, the text tool and fonts, text fields, focus and input methods |
| [input.md](input.md), [audio.md](audio.md), [video-export.md](video-export.md), [shell.md](shell.md) | Pen and tablet input, sound in sync, video export, the window and shell services (Windows) |
| [design-system.md](design-system.md) | Where `styk-design`'s tokens, icons and fonts come from |
| [decisions/](decisions/) | N4 instrumentation, N6 no injected input on a person's screen, N7 the manual IME pass, N9 the signed update feed, N10 the installer's threat model |
| [INVENTORY.md](INVENTORY.md) | Every feature of today's app as of 2026-11-05, with the native owner it had then; the command registry's tests read its Appendix A |
| [scenarios/](scenarios/) | Automation scripts (`styk-auto/1`) the core's tests run |

Pages about the Windows desktop front end and the iced attempt (plans, reports, screens, patterns, typography, the
docking views, the shell band, the visible loop, the developer tools, the toolkit trials, the web build's design and the
performance budgets of the native window) stay on `native-next`, as do decisions N1 to N3, N5 and N8.
