<p align="center">
  <img src="assets/brand/svg/stykanimate-horizontal-primary.svg" alt="StykAnimate" width="420">
</p>

<p align="center">
  A free, open-source stick figure animation app for Windows, Linux and the browser.<br>
  Opens Pivot (<code>.piv</code>, <code>.stk</code>) and Stick Nodes projects, and keeps your work on your device.
</p>

<p align="center">
  <a href="https://stykanimate.com"><img alt="Website" src="https://img.shields.io/badge/Website-111111?style=for-the-badge"></a>
  <a href="https://app.stykanimate.com"><img alt="Open in the browser" src="https://img.shields.io/badge/Open%20in%20the%20browser-4285F4?style=for-the-badge&logo=googlechrome&logoColor=white"></a>
  <a href="https://github.com/filippocalippo/styk-animate-releases/releases/latest"><img alt="Download" src="https://img.shields.io/badge/Download-2EA043?style=for-the-badge&logo=github&logoColor=white"></a>
  <a href="https://discord.gg/WTssQKBaJp"><img alt="Discord" src="https://img.shields.io/badge/Discord-5865F2?style=for-the-badge&logo=discord&logoColor=white"></a>
  <a href="https://www.youtube.com/channel/UCZg7hZc23PNufzxnX8mCaCw"><img alt="YouTube" src="https://img.shields.io/badge/YouTube-FF0000?style=for-the-badge&logo=youtube&logoColor=white"></a>
</p>

## Features

- **Pose stick figures** with fixed-length joints, IK for arms and legs, stretchy nodes and 3D figures with depth.
- **Build your own figures** from lines, circles, polygons, text and images, with a shared rig and per-part styles.
- **Two timelines:** a Simple, Pivot-style frame strip and an Advanced timeline with layers, folders, keys and easing.
- **Motion paths, onion skins and camera moves,** including camera follow.
- **Particle effects** (explosions, auras, beams, smoke) and brushes for drawing.
- **Community library:** insert figures and movieclips shared by other animators.
- **Export** MP4, WebM (with transparency), GIF, APNG, PNG/JPEG/SVG frames, and editable `.piv`/`.stk`.
- **27 interface languages**, light and dark themes, a touch interface for phones and tablets.

Everything (decoding, editing, saving and rendering) runs locally.

## Get StykAnimate

- **Windows and Linux:** download Setup, Portable or the AppImage from the [releases page](https://github.com/filippocalippo/styk-animate-releases/releases/latest). Installed apps update themselves.
- **Browser:** open [app.stykanimate.com](https://app.stykanimate.com). It works offline once loaded.

## Privacy

Local projects stay on your computer. If your school runs the optional [private course workspace](docs/COURSES.md), signing in and starting a course project or choosing **Save to my files** saves that copy to the course service. The instructor can see it. Use [supervised first sign-in](docs/COURSES.md#teacher-controls) for classroom batches. Other students see only class templates or their group's shared copies. Signing in does not upload unrelated files.

The desktop app sends anonymous statistics about speed and crashes and which features are used, with no account, no identifier and nothing from your animations. Home says so in one line at first start, and Preferences › Privacy turns them off and shows exactly what was last sent. [docs/STATISTICS.md](docs/STATISTICS.md) lists everything that is sent and why.

## Build from source

Requirements: Node.js 22+ (CI uses 24.11), the Rust toolchain below, and, for development only, Python 3.11+ (CI uses 3.12): it stages the offline video encoder and builds the Windows codec helpers when packaging, and runs the tests of the Python Pivot codec kept as an oracle. The app, desktop and web, contains and needs no Python. Windows and Linux are tested on every change; macOS has an untested build target.

```sh
npm ci
npm run engine:build # the Rust engine and Pivot codec, into src/engine/pkg/
npm start            # desktop app (Electron)
npm run serve        # or the editor in your browser at http://127.0.0.1:47831
```

`npm run engine:build` needs `rustup` with the pinned nightly and its source (`rustup toolchain install nightly-2026-09-15 --component rust-src --target wasm32-unknown-unknown`), the stable Rust that `rust-toolchain.toml` names with the same target (rustup installs it on first use), `wasm-bindgen-cli` 0.2.129 (`cargo install wasm-bindgen-cli --version 0.2.129 --locked`) and clang for the WebAssembly target. Python runs only the codec's development test oracle (`backend/`, `codecs/`) and the packaging scripts; set `STYK_PYTHON` to choose an interpreter.

Packaging, on the matching operating system:

```sh
python -m pip install -r scripts/requirements-build.txt
npm run engine:build
npm run build:video-encoder
npm run pack && npm run verify:package
npm run dist:win     # or dist:linux, dist:mac
```

The browser build: `npm run web:build`, then `npm run web:preview`. See [Web build](docs/WEB.md), [Linux](docs/LINUX.md) and [Touch interface](docs/TOUCH.md).

## Tests

```sh
npm run check        # syntax, stylesheet lint, locales, engine inventory
npm test             # unit tests
python -m unittest discover -s backend -p "test_*.py"   # the Python codec oracle (development only)
```

Browser tests (`tests/*.browser.mjs`) run against `npm run serve` with Chrome or Playwright Chromium, for example `node tests/timeline.browser.mjs`. `npm run test:browser` starts the server and runs them all, or those whose names contain the words you give it (`npm run test:browser -- timeline hotkeys`), and lists which pass, skip or fail. Some tests read a local corpus of Pivot projects that is not distributed; without it they skip and name the missing file (`STYK_REQUIRE_FIXTURES=1` makes them fail instead). Desktop tests and scripts (`tests/*.desktop.mjs`, `scripts/smoke-*.mjs`) open the app in a window; set `STYK_BACKGROUND_WINDOW=1` to open it off-screen without taking focus (packaged builds too). [`.github/workflows/ci.yml`](.github/workflows/ci.yml) shows what runs on every pull request.

## How the code is organized

| Location | Responsibility |
| --- | --- |
| `src/editor*.mjs`, `src/pivot/` | Document model, commands, undo/redo, rigs, native evaluation and validation |
| `src/engine/engine-stage.mjs`, `src/engine/engine-playback.mjs` | The scene canvas drawn by the engine, playback tickets |
| `src/document-transport.mjs` | Bounded document snapshots |
| `engine/` | The Rust engine: document store, Pivot and Stick Nodes codecs, evaluation, rendering, editing (`docs/RUST-ENGINE-PORT.md`) |
| `src/engine/` | How the app reaches the engine (stage, playback, export, editing) |
| `src/import-*.mjs`, `backend/`, `codecs/`, `native/` | Import into the editor, the Python codec kept as a test oracle, native helpers |
| `src/document-export*.mjs`, `src/image-*.mjs`, `src/video-export.mjs` | Saving, recovery and image/video export |
| `src/app.mjs`, `src/shell/`, `src/ui/`, `src/styles/` | Interface, workspaces, timelines and styles |
| `src/locales/`, `src/localization*.mjs` | Translations |
| `desktop/` | Electron main process, preload bridge, file access, updates |
| `web/` | Browser build: service worker and Cloudflare configuration |
| `tests/`, `scripts/` | Tests, smoke tests, build and release scripts |
| `perf/` | Measuring the app's speed: scenarios, environments, reports (`npm run perf`, [docs/PERFORMANCE.md](docs/PERFORMANCE.md)) |
| `docs/` | Feature contracts and architecture |

Start with [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). Feature behavior is documented in `docs/`, for example [the timeline](docs/TIMELINE.md), [scene editing](docs/SCENE-EDITING.md) and [the engine's rendering](docs/engine/rendering.md).

## Contributing

Bug reports, ideas, translations and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately as described in [SECURITY.md](SECURITY.md).

## License

StykAnimate is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE), version 3 or (at your option) any later version. Bundled third-party components keep their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Trademarks

The StykAnimate name and logo identify the official project. The GPL lets you fork and redistribute the code, but please give modified versions a different name and icon so people can tell them apart from official releases.

StykAnimate is an independent project. It is not affiliated with or endorsed by Pivot Animator or Stick Nodes; those names are used only to describe file compatibility.
