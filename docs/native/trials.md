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
