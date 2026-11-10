# The port to native: plan and rules for implementers

The whole application is being rebuilt as one native Rust program on [Rune](https://github.com/anomalyco/rune). The
result must feel faster and better than the Electron app, look almost the same, and add docking and developer tools.
Read [README.md](README.md), [architecture.md](architecture.md) and the last three sections of [trials.md](trials.md)
first.

## What exists

- `engine/crates/styk-core`: the application (state, commands, view models, documents, stage, timeline, docking,
  settings, recovery). No toolkit. Most features are here already: look before you write.
- `engine/crates/styk-host`: starts the core and pumps it.
- `engine/trials/shell` (`trial-shell`): `Session` around the host, re-exports the core as `trial_shell::core`.
- `engine/trials/rune` (`styk-rune`): **the application's interface**. One module per part, each with its own
  `Local` state and `poll` / `key` hooks called from `main.rs`:
  `band.rs`, `dock.rs`, `stage.rs`, `timeline.rs`, `properties.rs`, `vfx.rs`, `library.rs`, `shell.rs`,
  `devtools.rs`, and the shared `ui.rs`.
- `engine/trials/probe` (`styk-probe`): measures seek, scrub, direct frames and playback with no interface.

## The reference

Today's Electron app is the reference for what every screen looks like and does. Never launch it. Read it:

- the interface's source: `src/` (`src/styles/*.css`, `src/*.mjs`, `src/shell/`, `src/home/`, `index.html`);
- reference pictures: `docs/native/screens/**` (`dock/dock-1440-dark.png` is the whole editor);
- the behaviour, feature by feature: `docs/native/INVENTORY.md`, and the page of each part (`timeline.md`,
  `stage.md`, `docking-core.md`, `shell.md`, `settings.md`, `overlays.md`, `menus.md`, `recovery.md`, …).

"Almost the same" means the same layout, sizes, colours, icons, words and behaviour to the eye. Colours, icons and
fonts come from `styk-design` (`trial_shell::look`, `ui::glyph`). Words come from the core's catalogue
(`ui::msg`, `ui::label`): never write English in a view when the catalogue has the message.

## Rules

1. **Features live in the core.** A view turns input into `Command`s and draws view models. If the core lacks
   something, add it to the core with a Rust test, then draw it. Never compute a feature in a view.
2. **Nothing waits, nothing is refused for being busy.** The interface thread never blocks. What only shows something
   (a frame, a panel, a hover) happens in the turn it is asked. A command the document cannot take yet is queued behind
   what is running, never answered with "Preparing".
3. **Motion where it helps, never where a person is steering.** Panels, popups, switches, the timeline and the
   shell may move as Rune moves them by default (short springs), like a good native app. What a person steers directly
   answers on the frame of the input, with no travel, spring or fade: everything inside the stage (the picture, its
   backing, handles, guides, the tool rail while dragging), a divider being dragged, a panel being dragged, a scrub of
   the playhead while the pointer is down, a value being scrubbed. Mark those subtrees `instant_changes()`.
4. **The view runs only when something changed.** `poll` returns true only then. Never clone a document or build a
   large list per frame: draw what is visible (the timeline's model is already windowed).
5. **Measure.** Anything on the path of a frame, a scrub, a pan, a drag or playback is checked with
   `styk-probe --pace 6.9` before and after, on a heavy scene. A change that makes a number worse is not done.
6. **Look at it.** Build release, render it (`styk-rune --snap out.png --at 6 --size 1440x900 --scale 1`, with
   `--script steps.json` to press, drag, wheel and type), open the PNG and compare with the reference. `--tree` dumps
   the elements. Do this for every screen and state you build, not once at the end.
7. **Never on the owner's screen or data.** Every windowed run sets `STYK_BACKGROUND_WINDOW=1`. No settings, recovery or
   library folder of the person is read or written unless the task is that feature, and then only in a scratch folder
   you pass in. The owner's project files are opened read-only and never named in the repository.
8. **Own your files.** Each task lists the files it owns. Add to `ui.rs` and `trial-shell` only by appending; never
   change or remove what another part uses. Touch `main.rs` only to register something new, in one small commit.
9. **Commit small and often** on your branch, with the noreply identity (`source ../perf/env.sh` from the repository
   root sets it). Never push, never rebase, never touch another branch.
10. **Tests:** every core change has a Rust test that fails without it; run `cargo test -p styk-core --lib` before each
    commit that touches the core. All of them pass today.

## Building and running

```sh
source "../perf/env.sh"                                   # from the repository root: toolchain and commit identity
cd engine/trials
cargo build --release -p trial-rune -p trial-probe        # the first build takes several minutes
STYK_FILE=<project> ./target/release/styk-rune.exe --snap out.png --at 6 --size 1440x900 --scale 1
STYK_FILE=<project> ./target/release/styk-rune.exe --script steps.json --snap out.png --at 8 --size 1440x900 --scale 1
STYK_FILE=<project> ./target/release/styk-probe.exe --pace 6.9
```

A script is `{"events": [{"t": 5.0, "type": "tap", "key": "play"}, {"t": 5.5, "type": "drag", "x": 400, "y": 668,
"dx": 300, "dy": 0, "dur": 0.6}, {"t": 6, "type": "wheel", "dx": 0, "dy": 120, "key": "stage-picture", "cmd": true},
{"t": 6.5, "type": "key", "name": "Enter"}, {"t": 7, "type": "type", "text": "hello"}]}`: times in seconds, a target by
element `key` or by `x`,`y` in points. Headless, the application needs about five seconds to open a project before the
first step. Rune's own documentation is its `crates/rune/README.md` in the cargo git checkout
(`~/.cargo/git/checkouts/rune-*/*/crates/rune/README.md`); read the section for anything you use before using it.

## Done means

- every screen and state of your area is built, wired to the core, and looks like the reference;
- nothing in it blocks, flickers, animates needlessly or answers "Preparing";
- the probe's numbers are no worse than when you started, and you state them;
- the core's tests pass; your work is committed on your branch;
- your final report lists what is built, what is not and why, and the PNGs you looked at.

## Scope (owner, 2026-11-10)

- **Not in the native app:** the tutorials (removed completely: no Home entry, no command, no menu item, no setting)
  and telemetry (nothing is collected, asked or sent; it will be designed again later). Do not port either, and
  remove what the core still carries of them.
- **The bar for speed and feel is night and day against the Electron app**, not parity: every interaction on the
  frame of its input, on heavy scenes too.
- **Release work comes later**, once the code is done: installer, updater, file associations, the release pipeline,
  other platforms.

## Waves

1. Running: the stage and frame pipeline, the timeline, Properties with VFX and Library, the shell, docking with the
   developer tools, audio.
2. After the stage lands (they build on it): a deep performance pass over the whole application; the Draw workspace
   (brushes, cels, pen input); the Build workspace (the rig builder); movieclip editing, the text tool, the camera
   tools and onion skins on the stage.
3. After the shell lands: the online library and asset packs; carrying over an Electron user's settings, library and
   recent projects; a pass over every language.
4. Integration: the branches merged, the owner's hands-on rounds and their fixes, the smoke tests ported.
