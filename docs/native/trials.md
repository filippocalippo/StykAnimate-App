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
