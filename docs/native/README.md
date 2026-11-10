# The native app

StykAnimate is moving from Electron to one native Rust program: the engine running natively, a native interface, no
Chromium and no Node at runtime. The owner decided this on 2026-11-05 and came back to it on 2026-11-10, after a
first attempt on iced and a short Tauri detour (`docs/tauri/README.md` on branch `tauri`).

Work happens on branch `native-next`, in the main checkout. Read this page first.

## Where it stands (2026-11-10)

- **The application core is built and kept.** `styk-core` (state, commands, view models, documents, the stage, the
  timeline, docking, settings, recovery) has no toolkit in it, and neither do `styk-services`, `styk-platform` and the
  engine crates.
- **The iced interface is gone.** `styk-ui`, `styk-app`, `styk-devtools`, `styk-screens`, `styk-text-check`, the
  widgets of `styk-design` and the vendored toolkit were removed in `eccd0368`. They remain on branch `native-app`
  (`4bf3913c`), with the paused branches its pause note lists.
- **The interface is no longer a 1:1 copy of the Electron app.** It is a new interface in the same visual language
  (the tokens, icons and fonts of `styk-design`), free to improve layout and behaviour.
- **Three toolkit trials exist** ([trials.md](trials.md)): the same new shell on egui, Rune and Slint, each on the
  real engine and core. The owner picks one after trying them; then the interface is built out on it.

## Layers

| Layer | Crates | Rule |
| --- | --- | --- |
| Engine | `styk-doc`, `styk-edit`, `styk-eval`, `styk-render`, `styk-raster`, `styk-engine`, … | Unchanged ([../engine/README.md](../engine/README.md)). |
| Services | `styk-services` (traits), `styk-platform` (per OS) | Every OS call is behind a trait. |
| Core | `styk-core` | Every feature: state, commands, undo grouping, view models. No toolkit. Tested without a window. |
| Design | `styk-design` | Tokens, icons, fonts as plain data. |
| Host | `styk-host` | Starts the core on the platform's services and pumps it: `Host::start`, `open`, `send(Command)`, `frame()`. |
| Front end | one crate, on the chosen toolkit | Input to commands, one `frame()` per drawn frame, draw the core's view models. Nothing else. |

A front end never computes a feature. If a view needs something the core does not offer, the core gets it first, with
a test, and the view reads it. That boundary is what lets the interface be built screen by screen on mock data and
wired afterwards: the view model is the contract.

[architecture.md](architecture.md) has the owners, threads and GPU rules.

## How to work here

Kept short on purpose. The first attempt stalled under its own process (a worktree and a 9 GB build per agent,
stacked reviews, a merge train), not under the code.

1. **One checkout, one branch.** No worktree per agent. Two or three agents at most, each on its own crate or module;
   commit small and often on `native-next`.
2. **Build what you change.** `cargo check -p <crate>` and that crate's tests while working; the whole workspace
   before a push. Never copy a `target` folder.
3. **The core first, then the view.** A feature is a core change with a Rust test, then the view that draws it.
4. **Look at it.** Every interface change is run in the real window on a release build and looked at (a screenshot at
   least; pan, zoom, scrub and drag when it touches the stage or the timeline). Tests passing is not the bar: the
   owner judges the app in the hand.
5. **Agents keep runs off the owner's desktop and data.** `STYK_BACKGROUND_WINDOW=1` on every launch; the host attaches
   no settings, recovery or library unless told to.
6. **A try-build for the owner after each visible step**, in `perf/try/` beside the checkout.

## Performance

[performance.md](performance.md): what is measured (the interface thread per frame, the real window's pacing and input
to picture, playback, start-up, memory), how to measure it (`engine/trials/perf/`, `STYK_DRIVE`, `STYK_TURN_LOG`,
`styk-probe`), and the budgets a change on a frame path must keep.

## Commands

```sh
cargo check --manifest-path engine/Cargo.toml -p styk-core          # one crate
npm run engine:test                                                  # the engine suites
cargo xtask check                                                    # generated tokens, icons and locales are current
cd engine/trials && cargo run --release -p trial-egui -- <file>      # a trial (also trial-rune, trial-slint)
```

## What the older pages are

The pages beside this one were written during the iced attempt. The ones about the core still describe code that
exists: `documents.md`, `frames.md`, `stage.md`, `timeline.md`, `docking-core.md`, `commands.md`, `settings.md`,
`recovery.md`, `overlays.md`, `menus.md`, `input.md`, `audio.md`, `video-export.md`, `text-tool.md`, `shell.md`,
`render-memory*.md`, `frame-parity.md`. The ones about iced views and their guards are history, kept for the reasoning:
`patterns.md`, `typography.md`, `design-system.md` (its widget part), `docking-views.md`, `shell-band.md`,
`visible-loop.md`, `devtools-*.md`, `screens/`, `plans/`, `reports/`, and decisions 0002 and 0004.
[INVENTORY.md](INVENTORY.md) still lists every feature of today's app; its "native owner" and status columns predate
the removal.
