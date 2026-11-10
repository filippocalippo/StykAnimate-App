# Interface trials: egui, Rune, Slint

The same new shell, built three times on three Rust UI toolkits, each on the real engine and core
(`engine/trials/`, a workspace of its own). The owner tries them and picks one; the interface is then built out on it
and the other two are deleted.

## What each trial is

All three sit on `trial-shell`, which starts the application through `styk-host` and hands the toolkit plain data
(`View`: the project, the timeline's layers and exposures, the Properties sections, the zoom, where the canvas lies)
and the design's colours and measures (`look`). A trial is one file of toolkit code:

| Trial | Program | Code | How the stage is drawn |
| --- | --- | --- | --- |
| `trial-egui` | `styk-egui` | `egui/src/main.rs`, about 500 lines | In egui's own render pass, through a paint callback. |
| `trial-rune` | `styk-rune` | `rune/src/main.rs`, about 390 lines | In Rune's own render pass, at an effect slot of its compositor hook. |
| `trial-slint` | `styk-slint` | `slint/ui/shell.slint` (markup, about 500 lines) and `slint/src/main.rs` (about 350) | Into a texture on Slint's device, shown as an image. |

The shell: a band (project tab, the Animate/Draw/Build switch, undo, redo, save, Export), the stage with a floating
tool rail, a scene chip and a zoom pill, the Properties panel as cards, and the timeline (transport, layer names,
frames, playhead). The stage, the timeline and Properties show the open document; play, step, scrub, pan and zoom
are wired to the core. Menus, text fields, docking, saving and the other panels are not built.

## Running one

```sh
cd engine/trials
cargo run --release -p trial-egui -- [file] [--frame <n>] [--play] [--screenshot out.png]
cargo run --release -p trial-slint -- [file] [--frame <n>] [--play] [--screenshot out.png]
STYK_FILE=<file> STYK_FRAME=<n> cargo run --release -p trial-rune -- [--snap out.png --at 5 | --script steps.json | --tree tree.json]
```

Without a file each opens `samples/Goku_Broly_Movie_by_Killer1.piv`. `STYK_BACKGROUND_WINDOW=1` opens the window
off-screen and without focus. Rune reads its own command line (its headless tooling), so its project comes from
`STYK_FILE` or from a file dropped on the program.

## What was found (2026-11-10, Windows 11, this workstation)

Checked: each trial built, opened the sample, and its picture was looked at (the `--screenshot` or `--snap` output).
On Rune a script drove Ctrl+wheel (the stage zoomed to 135 %), a click on the frames (the playhead moved to frame 21)
and two switches, and playback was seen to advance. Nobody has yet used any of them by hand: pan, zoom, scrub and
resize in the hand are the owner's test.

| | egui 0.37 | Rune (`2bc3179d`) | Slint 1.18 |
| --- | --- | --- | --- |
| Shares the engine's wgpu 30 device | yes | yes | yes |
| Stage drawn in the toolkit's pass | yes | yes | no: a texture and one more pass |
| Compiled on the first attempt | yes | yes | yes (one fault at run time, mine) |
| Program size | 40.9 MB | 48.5 MB | 44.4 MB |
| Memory with the sample open (working set / private) | 211 / 688 MB | 133 / 173 MB | 191 / 392 MB |
| CPU at rest, off-screen | 0 % | 0 % | about 3 % of a core (the trial polls on a timer) |
| Animation between states | none: written by hand | built in (springs on keyed elements) | declared per property |
| Text fields, IME, accessibility | yes | yes | yes |
| A way for an agent to see and drive it | a screenshot command | headless render, element tree, input scripts, fixed clock | a window snapshot |
| Maturity | years, widely used | three weeks old, pre-release, pinned to a revision, no pull requests taken | years, commercial backing |
| Licence | MIT / Apache-2.0 | MIT | GPL-3.0 (fits this GPL-3.0 project) or commercial |

Memory was read once per program, seven seconds after start, in an off-screen window; treat the figures as a rough
order, not a benchmark. CPU while playing could not be compared: a window off-screen is not drawn by every toolkit.

Ruled out before building: GPUI (it does not draw with wgpu, so the stage would need a copy between two devices),
Floem (wgpu 22) and Xilem/Masonry (Vello 0.6, behind the engine's wgpu).

## A defect found in the core on the way

`styk_core::timeline::Panel::update` answers every wake with `Effect::RequestFrame`
(`timeline/panel.rs`, the last push). A front end that redraws on that effect never rests: both egui and Slint sat
at 55 to 90 % of a core with nothing happening until `styk-host` stopped waking on it. The iced interface took the
same effect as a reason to poll again. The request should be made only when the timeline changed the frame on show.

## Why it feels slow: the core takes several drawn frames to show one (2026-11-10)

The owner's first minutes with the trials: "PREPARING" on every scrub, frames arriving late, the timeline flickering
while it plays. `engine/trials/probe` (`styk-probe`) measures the application with no toolkit at all: a real GPU
device, an offscreen target, and the loop a front end runs (`--pace <ms>` waits a display refresh between turns).

| On the sample file | As fast as the loop turns | A turn per 144 Hz refresh | A turn per 60 Hz refresh |
| --- | --- | --- | --- |
| One seek, to the picture on show | 6 ms | 33 ms (4 to 6 turns) | 74 ms (4 turns) |
| The stage asked directly for a frame | | 22 ms (3 turns) | 52 ms (3 turns) |
| Scrub, distinct frames shown per second | 209 | 24 | 15 |
| Seeks sent one per turn that were refused | 239 of 240 | 239 of 240 | 239 of 240 |
| Turns the timeline's layer list was empty while playing | | on every frame change | on every frame change |

The work for a frame is about a millisecond; the engine is not the limit, and neither is a toolkit. The core is
a chain of workers whose results are only picked up when the interface thread next turns, and a turn is a drawn
frame:

1. **A seek is a queued call on the document's exclusive worker** (`timeline/panel.rs`, `seek` and `flush_calls`):
   call, republish, timeline projection, frame, paint, each a turn apart. A second seek while one is on its way is
   refused with "Preparing" instead of replacing it (the scrub command does keep the newest target; the trials sent
   seeks).
2. **The stage needs three drawn frames for one picture** (`stage/surface.rs`, `stage/painter.rs`, `frames.rs`): the
   demand is made at one `prepare`, the frame's result is collected at the next and handed to the paint worker, and
   the picture is presented at the third. Turning the application between drawn frames (`--pump`) does not shorten
   this: the hand-over is tied to `prepare`.
3. **The timeline's model is emptied while its worker rebuilds it** (`timeline/panel.rs`, `refresh`): its rows vanish
   for a turn on every playhead change. That is the flicker.

What fixes it, in order of effect: the frame's result goes from the scheduler straight to the paint worker, so a
picture is one drawn frame behind its demand; a scrub asks the stage for the frame at once (as playback does) and
tells the document when it settles; the timeline keeps its last rows until the new ones arrive; a seek replaces the
one before it. `styk-probe --pace 6.9` is the gate: one seek to picture within two turns, and a scrub showing a
frame on nearly every turn.

## The fix, and what it measures now (2026-11-10)

Changed in `styk-core` (`timeline/panel.rs`, `stage/surface.rs`, `stage/painter.rs`, `frames.rs`, `app.rs`):

- **The playhead is the interface's.** A seek, a scrub and playback show their frame in the turn they arrive, from the
  frames of the revision on show. The document is told by one call when its session is free (once at the end of a
  scrub, once when playback stops), ahead of any call that depends on the frame.
- **Nothing that only shows a frame is refused or waits for the document** (`settle` instead of `finish` for seek,
  go-to-frame, scrub, first, previous, next, last).
- **The timeline keeps its rows** while the session is busy or a newer projection is on its way.
- **The frame scheduler wakes the paint worker itself**; the paint worker no longer asks every 4 ms, and asks the GPU
  for completion every 0.3 ms instead of every 4.
- **A picture that is being painted is finished and shown.** A newer demand waits its turn (the newest only) instead of
  aborting it, so a scrub or a pan whose pictures take longer than the gap between two inputs no longer starves.
- **A republication that changes no frame** (the playhead moved, nothing was edited) no longer throws away the picture
  on its way.

On a 21 MB scene of 594 frames and up to 378 figures a frame, with a turn per 144 Hz refresh (`styk-probe --pace 6.9`;
the workstation was also compiling for another task, so the figures moved between runs):

| | Before | After |
| --- | --- | --- |
| One seek, to the picture on show | 38 ms, 5 to 6 turns | 15 to 26 ms, 2 to 3 turns (the last of them only ends the measurement) |
| Scrub, distinct frames shown per second | 20 | 38 to 117 |
| Seeks sent one per turn that were refused | 239 of 240 | 0 |
| Turns the timeline's rows were empty while playing | on every frame change | 0 |
| Playback at 21 fps, pictures shown of 63 | | 62 or 63 |

The Electron app's recorded figures for the same scene (`perf/baseline`, branch `engine-rust`): scrub latency 20 ms at
the median and 44 ms at the 95th percentile, 1,697 MiB settled. The native application holds 437 MB with the scene
open and uses no CPU at rest.

Pipelining is now built (next section).

## The application on Rune

`engine/trials/rune` grew from the trial into the interface: about 1,000 lines in seven files, drawn straight from the
core's view models.

- **Docking is the core's.** `styk_core::dock` already solves today's layout (the stage, the Properties group with its
  tabs, the timeline, the dividers, the tool rail). `dock.rs` places elements on its rectangles and sends it what the
  person did: a tab pressed, a header dragged (with the model's own drop preview), a divider moved, the workspace
  changed.
- **Properties is the inspector's model**, every kind of row; buttons, switches, choices and section folds are the
  core's commands. Typing in a field is not built.
- **The timeline is the timeline's model and geometry**: the mode switch, Add frame, the transport, the system rows and
  the layers, the ruler, the exposures, the playhead; scrubbing, scrolling and selecting a layer are the core's
  commands.
- **No motion** except what a control needs to answer: every press, scrub and switch lands on its frame.
- The joint handles over the stage are not there: that work is on the paused branch `t3/stage-tools`.

## Pipelining (2026-11-10, branch `port/stage`)

A frame being built is finished when a newer one is asked for, the paint worker paints the newest finished frame
without waiting for the interface to take the last, publishes at submission, and spare workers build the frames
around the one on show ([frames.md](frames.md), [stage.md](stage.md)). `styk-probe --pace 6.9` on the heavy scene;
the probe counts the input's own turn, so 2 turns is a picture on show at the very next refresh (≈7 ms at 144 Hz).
The previous build was run interleaved with the new one under the same load.

| | Before | After |
| --- | --- | --- |
| Scrub, turns showing a new frame | 36 to 46% | 96 to 99% |
| One seek, to the picture on show | 2 turns, p95 3 to 4 | 2 turns, p95 2 (≈15 ms incl. the input's own turn) |
| A random jump (the stage asked directly) | 3 turns | 2 turns |
| Pan, zoom | not measured | 2 turns, p95 2; a new view on 119 to 120 of 120 turns panning every turn |
| Drag a joint, drag a figure | not built | 2 turns, p95 2; one history entry per gesture |
| Playback while panning every turn, turns the view moved | 160 to 184 of 385 | 384 to 401 of 390 to 401 |
| Playback at 21 fps, pictures of 63 | 60 to 63 | 63 |
| Open to first picture | 3.4 to 5.9 s (loaded machine) | 2.2 to 3.7 s; 1.1 s on a quiet machine |

Where a random jump's time goes (quiet machine): its frame is built in about 4 ms, painted and submitted in about
1 ms, and shown at the next refresh. The open is the engine's decode (~0.7 s), editor preparation (~0.7 s) and typed
views (~0.5 s), now with the engine's second worker helping.
