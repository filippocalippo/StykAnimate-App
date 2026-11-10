# Performance of the native application

What is measured, how to measure it, and the budgets a change must keep. The bar is the owner's: on a heavy scene and
a 144 Hz display, every interaction shows on the refresh after it, and nothing stutters, blocks or waits. Numbers here
were taken on this workstation (Windows 11, RTX 4070 SUPER, 2560x1440 at 144 Hz, 12 threads) while other builds shared
the machine; compare runs interleaved on the same workload, never against a number on this page alone.

Scenes: the **heavy scene** is a 21 MB Pivot file of 594 frames and up to 378 figures a frame (the owner's; never named
in the repository). The **heavier scene** is generated from the repository's sample (`perf/heavier.mjs`, below): 40
frames of up to 1,521 figures, four times the heavy scene's densest frame.

## What is measured

| Measure | Tool | What it is |
| --- | --- | --- |
| Interface thread per frame | `RUNE_FRAME_LOG` (headless, `frame-profile`), `STYK_TURN_LOG` | The thread's CPU for one frame: the core's turn, the view (when it runs), layout, paint, encoding. |
| View runs per frame | `RUNE_FRAME_LOG` (`commits`, `why`), `STYK_SEEN_LOG=1` | How often the view ran, and which part of the core changed. |
| Frame pacing | `STYK_DRIVE=1` + `STYK_TURN_LOG` (real window) | Gaps between frames' encodings; over 1.5 refreshes is a missed refresh. |
| Input to picture | `STYK_DRIVE=1` (`picture_ms`), `styk-probe` (turns) | From an input to the frame that shows the picture answering it. |
| Frame build, paint | `styk-probe` (`where it goes`), the overlay (F12) | The scheduler's build of a frame, the paint worker's picture. |
| Playback | `styk-probe` (`playing 3 s`) | Pictures shown in 3 s, alone and while panning on every turn. |
| Start-up | `STYK_TIMING=1` | First frame of the window, first picture of a project, the core's start. |
| Memory | `STYK_TURN_LOG` (`private_mib`, `cache_mib`), `STYK_DRIVE_GPU_REPORT=1`, the overlay | Private bytes, the frame cache, what the GPU allocator holds. |

## How to measure

Build with Rune's phase timings (nothing else changes) and keep the binary of the build you compare against:

```sh
source ../perf/env.sh && export CARGO_BUILD_JOBS=4    # from the repository root
cd engine/trials
cargo build --release -p trial-rune -p trial-probe --features trial-rune/frame-profile
```

**Headless, the interface thread** (the scenario opens the scene, turns the developer tools on, seeks, scrubs, pans,
drags a figure, plays 3 s and rests):

```sh
node perf/scenario.mjs scn                     # scn.json (the script) and scn.phases.json
STYK_USER_DATA_DIR=<fresh scratch folder> STYK_FILE=<scene> RUNE_FRAME_LOG=run1.jsonl \
  ./target/release/styk-rune.exe --script scn.json --snap end.png --at 19.9 --size 1440x900 --scale 1
node perf/frames.mjs scn.phases.json run1.jsonl run2.jsonl run3.jsonl      # interleave the two builds' runs
STYK_TURN_LOG=turns.jsonl ...  &&  node perf/turns.mjs turns.jsonl scn.phases.json    # the app's own parts
```

Use a fresh user data folder per run: a recovery offer left by an earlier run changes what is on screen.

**The real window** drives itself (`STYK_DRIVE=1`, `rune/src/drive.rs`): Rune's own input calls, so nobody's pointer or
keyboard is touched, in a window off-screen (`STYK_BACKGROUND_WINDOW=1`); it quits when done.

```sh
STYK_USER_DATA_DIR=<fresh> STYK_DRIVE=1 STYK_FRAME=30 STYK_FILE=<scene> STYK_TURN_LOG=drive.jsonl ./target/release/styk-rune.exe
node perf/drive.mjs drive.jsonl 144
```

An off-screen window that has rested gets "occluded" from its swap chain and Rune backs off (250 ms to 2 s) before
drawing again, so measure the real window with the driven run, which keeps drawing; an on-screen window does not do
this. Input posted to the window from another process (`PostMessage`) does not work for drags: Windows answers the
first move with `WM_MOUSELEAVE` because the real cursor is elsewhere.

**Without an interface** (`styk-probe`, a turn per refresh): `STYK_FILE=<scene> ./target/release/styk-probe.exe --pace 6.9`
(144 Hz) and `--pace 16.7` (60 Hz). `PROBE_TRACE=1 PROBE_TRACE_ALL=1` prints every playback turn with the transport's
state and the scheduler's cache, queue and builds.

**A heavier scene**: save any project as `.styk` (Save As), `cargo run --release -p styk-cli -- container json in.styk
in.json` (from `engine/`), then `node perf/heavier.mjs in.json heavier.json 8` (nine times the figures).

**That no view is late** (`STYK_STALE_CHECK`, `rune/src/stale.rs`): the view then runs on every frame, and each frame whose
elements (keys, roles, words, resting rectangles) differ from the frame before is written with whether `poll` would have
run the view. Beside Rune's frame log of the same run, `perf/stale.mjs` prints every frame that changed although neither
`poll` nor an input handler would have run the view: something the normal app shows late. Run it on any script:

```sh
STYK_USER_DATA_DIR=<fresh> STYK_FILE=<scene> STYK_STALE_CHECK=stale.jsonl RUNE_FRAME_LOG=frames.jsonl \
  ./target/release/styk-rune.exe --script steps.json --snap end.png --at 10 --size 1440x900 --scale 1
node perf/stale.mjs stale.jsonl frames.jsonl        # "0 late frames" is a clean run
```

It compares resting rectangles, not colours or springs: a spring between two wrong boxes (see the rules below) shows only
in pictures taken during it.

## Budgets a change must keep

On the heavy scene with the developer tools open, at 144 Hz:

- **The view runs only when something it draws changed.** At rest, during a pan, a scrub and between two frames of
  playback it does not run (the tools' own refresh, ten a second, is the exception). `STYK_SEEN_LOG=1` names what made
  it run; a new reason on a frame path is a regression.
- **Interface thread per frame**, real window: under 1.5 ms at the median and 4 ms at the 95th percentile during scrub
  and pan, under 2.5 ms and 6 ms during playback.
- **Every input is on show at the next refresh**: `styk-probe --pace 6.9` 2 turns for seek, scrub, a jump, pan, zoom
  and drag (p95 2, a jump p95 3); in the driven window, scrub and pan input to picture 6.9 ms at the median.
- **Playback shows every frame**: 63 of 63 in 3 s at 21 fps at 144 Hz, alone and while panning; at 60 Hz at least 59
  (the rest is playback's start).
- **No frame waits on a timer**: what the workers wait on is a notification; their timeouts are floors under a missed one.
- Never more instances than the screen needs: shapes drawn every frame are analytic segments, never filled polygons
  (Rune ear-clips those on every frame).
- **A part that comes and goes keeps its place among its siblings.** Rune matches unkeyed children by position: a child
  inserted before them makes each one the next one's element, and Rune springs one box into the other (a separator line
  flew across the layer names when onion skins were turned on). Give the optional part a key and emit it always, empty.
- **What the compositor draws needs a frame, not the view.** The stage's overlay (grid, guides, camera outline, VFX
  handles, the marquee) and Draw's ink are read from the core on every frame; `stage::poll` nudges a live value bound in
  the stage when the overlay changed and nothing else draws a frame. Their GPU buffers are written only when they change.

## What changed, and what it measures (2026-11-10, branch `port/perf`)

Headless scenario, heavy scene, developer tools open, interface thread CPU per frame, three interleaved rounds:

| p50 (p95) ms | Before | After |
| --- | --- | --- |
| At rest | 4.68 (5.78) | 1.09 (3.08) |
| Scrub | 4.77 (5.63) | 1.44 (3.95) |
| Pan | 4.57 (5.23) | 1.25 (3.19) |
| Drag a figure | 6.87 (7.65) | 4.80 (5.97) |
| Play | 6.07 (9.15) | 3.26 (6.63) |
| View runs per frame, scrub / pan / play | 1.0 / 1.0 / 1.0 | 0.15 / 0.15 / 0.29 |
| Instances drawn | 8,551 | 336 |

The 95th percentiles are the tools' ten refreshes a second, which run the view; without the tools a scrub is 2.5 ms
at the median on a loaded machine and the view runs on 6% of its frames.

Real window (driven, off-screen, 144 Hz), heavy scene, two runs:

| | Frames apart p50 | Missed refreshes | Turn p50 / p95 ms | Input to picture p50 / p95 ms |
| --- | --- | --- | --- | --- |
| Scrub | 6.93 ms | 1 to 5 of 360 | 0.95-1.32 / 3.1-3.6 | 6.9 / 9.7-13.9 |
| Pan | 6.94 ms | 0 of 360 | 1.23-1.70 / 2.9-3.4 | 6.9 / 8.7-9.6 |
| Drag a figure | 6.93 ms | 1 to 2 of 500 | 3.4-4.2 / 4.3-5.6 | 13.9 / 14.9-15.2 |
| Play | 6.93 ms | 18 to 26 of 560 | 1.8-2.3 / 4.6-5.6 | |
| Rest | 6.93 ms | 0 to 1 of 360 | 0.80-1.11 / 2.5-2.8 | |

The heavier scene in the same window: turn p50 0.96 ms scrubbing, 1.06 panning, 1.10 playing; scrub input to picture
6.9 ms at the median; its frames take 7 to 14 ms to build, longer than a refresh, and the stage keeps the last picture
until the next one is painted.

`styk-probe`, after:

| | Heavy, 144 Hz | Heavy, 60 Hz | Heavier, 144 Hz | Heavier, 60 Hz |
| --- | --- | --- | --- | --- |
| Seek, jump, pan, zoom, drag (turns, median / p95) | 2 / 2 (jump 3) | 2 / 2 | 2 / 2 | 2 / 2 |
| Scrub, a new frame on turns | 94-95% | 100% | 100% | 100% |
| Playing 3 s (pictures of all) | 63 of 63 | 60-61 of 63 (54-57 before) | 21 of 21 (14 before) | 21 of 21 |
| Playing while panning | 63 of 63 | 62 of 63 (56 before) | 21 of 21 | 21 of 21 |

What each change was:

1. **The timeline's keys, bars and ruler are analytic segments** (`timeline/sheet.rs`). Rune ear-clips every filled
   polygon into triangles on every frame; each key dot and bar was one (about 40 triangles per cell).
2. **The developer tools build only when their numbers refresh** (`devtools/`): the State panel serialised the whole
   application on every view run, the overlay made 300 elements for its graph.
3. **The view runs only when something it draws changed** (`main.rs`): the change check compares the core's models in
   place and ignores what the compositor draws (where the canvas lies, the frame on show); worker wakes draw without
   running the view; the stage's wheel and drag, the ruler's scrub and pointer bookkeeping say `live_only`.
4. **The playhead moves live** (`timeline/mod.rs` `Follow`): its line, tab, number, the time read-out and the cell
   selected while nothing is chosen are Rune live values.
5. **Panels draw from rasters of themselves** when unchanged (`.cache()`): the band, every panel group but the stage
   and the timeline, the timeline's labels, ruler and lane rows. Rune elides a cached subtree only on frames without a
   view run, so this pays because of 3 and 4.
6. **The stage's engine renderer is made with the window's device** (`styk_core::stage::warm`): its shaders compile
   for 1.2 to 1.7 s, which was on the path to a project's first picture. First picture of the heavy scene with the
   window: 3.6-4.2 s to 1.9-2.2 s (loaded machine).
7. **Playback asks for its next frame a turn sooner** (`Surface::submitted`, from Rune's `on_frame_drawn`): the
   acknowledgement of a picture took three turns, longer than a 21 fps frame at 60 Hz.
8. **One frame worker always stays free of frames built ahead** (`State::next_demand`): the next frames and the
   stage's own demand, usually cache hits, no longer wait behind builds of far frames.
9. **Playback's lookahead fits its budget** (`frames.rs`): it asks for no more frames than its 32 MiB hold at the
   measured size of a playback frame, and no longer rewrites cancelled slots on every turn (which took the queue's lock
   from the paint worker).

## The parts added since, under the same rules (2026-11-10, branch `port/integrate-perf`)

`port/perf` branched before the Draw and Build workspaces, the stage's features (marquee, grid, guides, onion skins,
movieclips, menus), the timeline's second part (copy and paste, the easing popover, card pictures, the sound lane), the
shell's second part and playback's grace period. Merged with them, each part now reports this as changed, and nothing
else (`State::changed` in `main.rs` and each part's `poll`):

| Part | What changes without an input, and what reports it |
| --- | --- |
| Timeline | The model, but for what follows the playhead live (`timeline::Follow`): in the Advanced sheet the line, tab, number, time, the cell under the playhead, the line through the sound lane and the onion range (but while that range is clamped at the first frame); in Simple mode the line along the current card's bar (a new current card runs the view). Not drawn, so not compared while the playhead moves: whether the transport is playing or waiting for a frame, and in the sheet the chosen keys' easing and whether they can be copied (read when a menu opens) and the exposure's grip unless the pointer is on its row. |
| Stage | The words while it opens, the canvas size, the zoom in whole percent, the pointer's shape; the movieclip it is inside. The overlay (marquee, grid, guides, camera outline, VFX handles) and Draw's ink are the compositor's: a frame, never the view. |
| Build | The builder's version (`build::poll`); its preview and highlight guides, placed in stage points, with the view's zoom and pan while they show. |
| Draw | The studio's version and the readout's timer (`draw::poll`); the ink of a stroke is the compositor's. |
| Properties | The inspector by what it holds; the field being typed and the paint it asked a picker for; the colour picker's model; the camera monitor's picture (`properties::poll`). |
| VFX | Only while the panel or its popup shows, by what it draws (`vfx::same_drawn`: not its frame identity, not `pending`, which flips on every frame while its worker reads the frame, not its handles, which the compositor draws). |
| Library | The panel's model (made again only when it differs). |
| Shell | The band, tabs, Home, hover; menus, messages, recovery, focus; Home's list (`shell::home`); an export's progress (`shell::export`); a menu waiting for its anchor (`shell::popup`); every setting (theme, language, UI scale). |
| Dock | The solution and the groups; a dragged panel; the tab widths (`dock::poll`). |
| Developer tools | Their own refresh, ten a second (`devtools::poll`). |

Drawn every frame of a gesture or of playback, as the rules above say: Build's rubber band, chain, polygon and circle
and the easing popover's curve are segments (they were stroked paths); the sound lane's waveform is a segment per bar
(were filled polygons) and each clip at rest is drawn from a raster of itself (1,813 instances on a frame with a
four-second clip in view, 439 after); the construction surface's dots are memoized by size and look and cached.
`Surface::submitted` is Rune's `on_frame_drawn`, so every drawn frame (Draw's ink and Build's preview are in the same
frame) acknowledges its picture.

Headless scenario (`perf/scenario.mjs`), heavy scene, developer tools open, interface thread CPU per frame, three
interleaved rounds of each build with Rune's phase timings:

| p50 (p95) ms | `port/perf` (9a255586) | Merged |
| --- | --- | --- |
| At rest | 1.00-1.03 (2.75-2.82) | 1.09-1.13 (2.88-2.96) |
| Scrub | 1.44 (3.95) | 1.59 (3.95) |
| Pan | 1.24 (3.24) | 1.35 (3.27) |
| Drag a figure | 4.78 (5.82) | 4.97 (5.84) |
| Play | 3.36 (6.91) | 3.37 (6.56) |
| View runs per frame, scrub / pan / play | 0.15 / 0.15 / 0.27 | 0.15 / 0.15 / 0.20 |

The 0.1 ms left at rest and while scrubbing is the stage pass's own draws that `native-next` added (the canvas backing,
the ink, the overlay) and its core turn. The same scenario's extra phases (merged, two rounds):

| Phase | p50 (p95) ms | View runs per frame |
| --- | --- | --- |
| Draw, at rest / a stroke | 1.25 (3.02) / 1.44 (3.10) | 0.15 (the tools) |
| Build, a line dragged | 1.52 (2.24) | 1.00 (its preview is the view's) |
| Sound lane open, a clip in view: rest / scrub / play | 1.28 (3.67) / 1.98 (4.59) / 4.18 (7.50) | 0.14 / 0.16 / 0.25 |
| Simple mode, cards with pictures: rest / the strip scrolled / play | 1.81 (3.51) / 3.72 (7.01) / 3.76 (6.27) | 0.14 / 1.00 / 0.45 |

Simple mode's strip is windowed by the core, so a scroll of it runs the view; playing a scene of one-frame cards gives a
new current card on every frame.

Real window (driven, off-screen, 144 Hz), interleaved, turn p50 ms: scrub 0.90 (`port/perf` 0.78-1.03), pan 1.35
(1.19-1.26), drag a figure 3.6 (3.4-3.5), play 1.9-2.4 (1.8-1.9), rest 0.82 (0.68-0.73); scrub and pan input to
picture 6.9 ms at the median in both. Playback missed 22 to 27 refreshes of 565 against 9 to 13 the same hour (18 to
26 when this page was first written): the long turns before them are the tools' refreshes and the sheet's page turns,
which run the view, and a view run costs more with today's panels.

`styk-probe`, heavy scene, interleaved (merged / 9a255586 / d5068d56): seek, pan, zoom, the joint and figure drags 2 turns
at the median and p95 in all three, a frame asked directly 2 (p95 3 at 144 Hz); Build's joint drag and the middle-button
pan (cases 9a255586 does not have) 2 in the other two; scrub a new frame on 98% of turns at
144 Hz and 100% at 60 Hz; Build's line and the marquee on the move's own turn 40 of 40; playing 3 s at 144 Hz 63 of 63
alone and while panning; at 60 Hz 57-61 (median 59) / 54-59 / 55-56, while panning 62-63 / 60-62 / 56-57; the pen
2160 of 2160 inked by the next refresh, merged and d5068d56.

## Start-up (STYK_TIMING=1, real window)

| | Before | After |
| --- | --- | --- |
| The core started, Rune's setup | 8 ms, 35 ms | unchanged |
| First frame of Home | 1.1 to 1.3 s loaded, 0.68 to 0.77 s quieter | unchanged |
| Heavy scene, first picture with the window | 3.6 to 4.2 s | 1.9 to 2.2 s |
| Heavy scene, open to first picture, no window (`styk-probe`) | 1.1 to 1.2 s | unchanged |

Between Rune's setup and the first frame is the window's device, surface and renderer (about 650 ms quieter); our
first view, layout and the compositor's pipelines take about 30 ms of it.

## Memory (heavy scene, developer tools open, real window)

| | Private |
| --- | --- |
| The window up, before the scene | 199 MiB |
| While the scene opens (peak) | 1,428 MiB |
| Open, after scrub, pan and drag | 760 to 785 MiB |
| After playing (frame cache 61 MiB) | 1,005 MiB |

GPU (`STYK_DRIVE_GPU_REPORT=1`): 190 MiB allocated in 284 MiB of heaps, 128 MiB of it the engine's sprite atlas, made
at its full size for a scene of ten pictures; this is video memory, not private bytes. The private bytes are the
document's own forms (records, the editor's session, the evaluation's typed views, the file's bytes) and what playback
adds beyond the frame cache. Nothing was bounded in this pass: see below.

## Not done, and what would do it

- **Window on screen before the GPU is ready** (Home in under 300 ms): the 650 ms are inside Rune's window creation
  (device, DirectComposition surface, renderer). Showing the window with its background first and warming behind it
  needs a change in Rune's Windows window (its cloak waits for the first frame); `rune::warm_gpu_with` alone only moves
  the same work.
- **One refresh less from input to photon**: Rune configures its surfaces with `desired_maximum_frame_latency = 2`;
  with frames drawn continuously that queues up to one more refresh than 1 would. A change in Rune's `surface_config`.
- **A project's first picture in under 500 ms**: the open decodes (0.6 to 0.7 s), prepares the editor's session
  (0.7 s) and then publishes the evaluation's views (0.5 s), in order on the document's worker. Publishing beside the
  editor's preparation would put the first picture after decode and publication.
- **Drag**: a joint's pose and the posed frame (`poseJoint`, then `show`) run on the interface thread, about 1.2 ms a
  move on the heavy scene, and the inspector's values change on every move, so the view runs. Moving the pose to the
  document's worker, coalesced to the newest pointer position, is the next step.
- **Playback with a figure selected** runs the view on every frame (the inspector shows that frame's values).
- **A view run during playback** (the tools' refresh, the sheet turning a page) is long enough with today's panels to
  miss a 144 Hz refresh now and then (about 4% of them while playing in the driven window). Building the tools' panels
  less often, or the sheet's next page ahead, would remove most of them.
- **Simple mode's strip** is windowed by the core, so scrolling it runs the view on every step (3.7 ms); cards placed
  by a live offset within a window wider than the strip would not.
- **Build's preview** is drawn by the view, so a drag in Build runs it on every move (1.5 ms); drawn by the compositor,
  as the marquee is, it would not.
- **Memory**: the document's forms take about 560 MiB for a 21 MB file and the open peaks at 1.4 GiB; the sprite atlas
  could start small and grow. Each needs the owners of `styk-doc`, `styk-edit` and `styk-render`.
- **The lookahead re-asks all its slots when the playhead moves** (a slot is a distance from the playhead): the workers
  re-check about 47 cached frames a step. Slots by frame, as the frames built around a still playhead already have,
  would make a step one request.
- **Resize and dividers in the real window** were not measured: the driven run does not resize, and input posted from
  another process cannot drag. Rune redraws synchronously inside Windows' size-move loop; the docking model learns the
  new size from the last drawn frame, so the panels can be one frame behind the window's edge while it is dragged.
