# Native stage host

`styk_core::stage::Host` owns one document's view and stage demand in `Frames`.
`Painter` is the presentation boundary for the later iced shader widget (N2).
Views send navigation messages and borrow the resulting GPU picture; they never
read an engine scene, hold a renderer, or prepare a frame themselves.

## View and input

Coordinates are logical window or stage pixels. `Viewport` supplies the stage's
window origin, size, DPR and layout clearances. `View` maps document points through
the scene camera, zoom/pan, rotation about the artboard centre and horizontal flip;
its inverse preserves the reference's arithmetic order. Backing density is DPR
times preview quality, applied to size, zoom and pan only at the frame request.

Zoom commands use factor 1.2 and clamp to 0.001..100. Fit canvas uses the layout
clearances (24/28/24/28 by default), scale 0.01..2 and JavaScript's rounding rule.
`set_canvas` accepts scene-size changes from the document owner. The fitted snapshot
follows resizes while scale matches and offsets differ by
less than half a pixel, with no rotation/flip. Fit selection uses projected bounds,
120/150 pixel clearance and the reference's 15 pixel upward offset; missing bounds
fall back to Fit canvas. Wheel easing preserves the reference's gains, 40 ms time
constant, 16 ms first step, 64 ms stalled-step cap and 100 ms idle interval.
`advance` receives application clock time; no view timer or OS clock is created.

`pointer` handles captured middle-button, Space and Pan-tool drags. Other presses
are routed back to the tool owner. Cancellation names the captured pointer.
`pen_sample` preserves pressure, tool, provenance, timestamps and terminal events
while adding stage/document coordinates. Automation enters through the same route
after converting stage coordinates to the platform's physical-window convention.
`wheel_pan` preserves the reference's axis swap with Shift. The command/input owner
chooses pan versus zoom from settings and modifiers; it passes the smoothing policy.

`picking::Prepared` is a core-only borrowed query seam over already-prepared scene,
frame and handle data. Handle, hover and segment queries call `styk_eval::picking`
without a second picker or preparation on hover. Tool chunks own producing those
descriptors, selection policy and async artwork picking.

## Painter integration

1. Compose `Frames` with K-doc's `FrameDocument`, injected `Spawner`, `Clock` and
   a coalescing event-loop wake. The document service owns revision/resource epochs.
2. Give `Painter::new` the **same device, queue and target format as iced**. It
   starts one worker through the supplied spawner; reserve that worker in the app's
   global worker budget. It belongs to this document lifetime, not to a widget draw.
3. After navigation, request the tick through `Host::request`, then `Painter::request`.
   Call `Frames::flush` on progress/event-loop turns. View changes invalidate
   painter tickets immediately while leaving the world-space preparation request
   intact. The painter key combines that prepared identity with backing size,
   density, zoom/pan, rotation, flip, quality and sample count.
4. Call `Painter::update` after submitting the previous presentation encoder. It
   consumes at most one reply. `present` records three commands into the widget's
   pass; the widget supplies viewport/scissor. Pending or failed candidates leave
   the last complete picture available. Surface recreation requires a new painter.
5. Close/drop the painter and host when the document closes. Neither joins a worker.
   `worker_exited` is a diagnostic, never something the interface waits for.

After submitting a frame, the paint worker reads at most one cached successor in
playback consumer order (including reverse requests and loop boundaries). While
the submitted frame is drawing, it prepares at most one successor upload slice.
There is at most one outstanding pixel/metadata upload submission, plus one atlas
growth copy when needed. A warm slice submits nothing. Current and next pages are protected together, within
the existing sprite and working-byte limits; atlas capacity stays until teardown.
After that slice the worker parks between completion polls; the GPU callback wakes
it. No second slice is taken while completion is outstanding, on a replaced ticket,
or on refusal. It never waits for a future decode after the current draw finishes,
and a future decode/budget refusal does not discard the current complete picture.
No new UI work, thread, frame cache or decode queue is introduced.

The worker borrows a scheduler ticket, takes an immutable ready-list handle under
a short try-lock, then obtains the matching document generation outside that lock.
Sprite decoding runs ahead on the document engine's existing workers; the paint
worker drains bounded batches, uploads, prepares effects/glyphs and polls GPU completion. The UI exchanges owning pointers in bounded
single-item slots; it never locks the renderer or receives dense CPU scene data.
Only a current, completely rendered candidate is published. A cancelled error is
discarded just like cancelled pixels. Returning the previous picture acknowledges
the handoff and allows the next publication. The renderer's output texture is moved
into `RenderedFrame`, then recycled on its worker; it is never copied or overwritten
while displayed. Detached presentation blends premultiplied alpha over the host;
the browser surface retains its copy pipeline. A close
during GPU polling wakes and exits without waiting for a map/readback.

`PaintLimits` admits bytes before allocations: output pictures (default 192 MiB,
at most three), resident sprite pixels (512 MiB), and working textures/buffers
(1 GiB, including picture lookup tables, upload staging and old/new replacement overlap).
Upload admission includes decoded pixels, padded staging, table copies and the old
atlas retained by a growth copy. The reservation lasts through GPU completion.
An unchanged sprite map is not rewritten. Cancelled/refused owners are dropped on
the worker; an unsubmitted batch is flushed once, an in-flight batch is never
resubmitted, and completion is drained before another renderer is created. Close
drops the owners and exits without waiting for GPU progress; wgpu retains backend
references until its submitted commands retire. The renderer records one owned `FramePlan`
(group placement, isolation rounds and effect recipes). Admission inspects it and
drawing consumes that same plan after resource readiness; driver/pipeline bookkeeping is outside it.
Document/assets and decode reservations remain engine-owned. The scheduler cache
keeps its own byte bound; the worker/renderer may additionally retain at most two
cache-sized lists (previous renderer list plus candidate) until replacement/close.
Refusal is explicit and preserves the previous picture; no partial sprite set is
published. Exact-size render targets preserve export's sizing independently of
previous views. This is admission and lifetime accounting, not a process-RSS limit.

Sprite residency uses document lineage and asset placements, never document revision.
Unchanged cel payloads keep placement serials and texels through pose edits; new
placements explicitly invalidate only replaced slots. Bounds/resource-epoch changes
invalidate prepared geometry without discarding unchanged pixels. The engine's
picture queue supplies bounded batches, including refusal provenance. A refused
replacement is never acknowledged as complete; the last rendered picture remains.
Evicted resources re-enter that same queue. The painter owns its resident page set,
not another decoder or renderer. K-doc provides `FrameDocument::picture_engine`
and runs those workers through the injected service spawner.

The app installs a generic policy hook in vendored `iced_wgpu` before creating a
compositor. Both windowed and headless creation try the engine's `native_gpu`
backend/compiler descriptors, including fallback after device negotiation fails.
iced still owns surface, device, features and limits. See `vendor/iced/VENDOR.md`.

## Pipelining, handles and drags (2026-11-10)

- The paint worker no longer waits for the interface to take a picture: it publishes into the one `ready` slot, and a
  picture the interface never took comes back to it for reuse (three outputs rotate). It publishes a picture when it
  is submitted, since the interface draws it on the same queue, and then waits for the GPU before painting anything
  else. Picture decoders wake it (`Engine::listen_pictures`).
- `Surface::request` sends every demand at once and asks for the frames around the tick when not playing.
- The picture carries its joint handles and the matrix it was painted with; `Surface::marks` places the handles with
  that matrix, so a front end drawing them in the stage's pass right after the picture cannot show them a frame apart
  (the Rune front end: `trials/rune/src/marks.rs`, beside the canvas backing). No handles while playing; none for
  figures the pick leaves out (hidden or locked layers, outside the layer focus).
- A press goes to `tools`: its pick selects; if the button is still down, a joint is posed by the session on every
  move (`poseJoint`) and the stage draws the session's frame on show (`Surface::set_shown`), and figures are drawn
  moved (`Surface::set_translations`) and committed on release (`moveSelection` from the start, `commitDrag`). What a
  drag drew ends with the revision that holds the edit (`release_translations`).
- Editing shows the canvas itself; only playback looks through the scene camera. A new stage opens on the
  document's playhead.
- The header's switches are the stage's (`Event::Switch`); the rail's tools are `Event::Tool` and the registry's
  `tool-select`, `tool-pose`, `tool-hand`; the zoom commands (`zoom-in`, `zoom-out`, `zoom-reset`, `zoom-25`..`200`)
  are stage events.

## Automation and verification

The shared K-shell `styk_core::automation` parser owns the line-oriented
`styk-auto/1` language. Stage steps are `pan dx dy`, `zoom factor x y`,
`pointer id down|move|up|cancel left|middle|right x y`,
`pen id hover|down|move|up pen|eraser x y pressure`, `frame tick`,
`play from count` and `measure label`. `advance nanoseconds` supplies input time
with `--clock fixed`; runners timestamp pen samples from that clock. File access,
pacing and measurements remain runner responsibilities. There is no parallel parser.

`scenarios/stage.styk-auto` uses local aliases `scene_a`/`scene_b`; the runner binds
private inputs read in place. No private contents, names or paths belong in reports.
The ignored `stage_benchmark_scenario` is its offscreen runner. Set local
`STYK_STAGE_INPUT_A` and `STYK_STAGE_INPUT_B`, then use the machine queue:
`cargo test --manifest-path engine/Cargo.toml -p styk-core --release --test stage_painter stage_benchmark_scenario -- --ignored --nocapture`.
It reports cold request and open-to-first-ready time separately, every steady
step latency, and per-operation p50/p95 from 120 pan, 120 zoom and 120 playback
samples per input (nearest-rank p95). Settings: 1280x720, DPR/quality 1, 4x MSAA.
Input time is fixed; latency uses an independent real measurement clock. Playback
wraps at the document end. Each candidate completes before the next request:
these are directional worker latencies, not display deadlines or playback FPS.
K-dev owns paced automation and exclusive comparative measurements.

`tests/stage.rs` checks transforms at odd DPRs, fitted/zoom limits, wheel and pointer
semantics, request supersession and frozen browser picking answers. `stage_painter`
draws through the real production worker and presenter to an offscreen target,
compares vector, cel and effect fixtures with `styk export` pixels, exercises repeated replacements, refuses output
and working-byte budgets, and observes worker resource reclamation after close.
No frozen fixture or parity threshold is changed. N2 owns visible screenshots (see "The stage widget").

## The stage widget

`styk_ui::stage` is the iced shader widget; `styk_core::stage::Surface` is everything it would otherwise decide. A
surface is one document's `Host`, its `Painter` and the input policy; `Core` holds one per open document
(`set_stage`, `stage`, `close_stage`) and runs its events as `Command::Stage(Event)` through `Core::dispatch`.

- **Input.** The widget turns toolkit events into `Event`s and publishes them as messages: the mouse and fingers become
  `Pointer` events (stage coordinates, one pointer identity each; middle button, Space and the Pan tool pan through
  `Host::pointer`, other presses come back as `Outcome::routed` for the tool owner, which does not exist yet), the
  wheel becomes `Wheel` (the surface converts lines to today's 100 px notch and the toolkit's sign to the browser's,
  then picks zoom or pan from Ctrl/Cmd and the Zoom gesture setting, with the setting's smoothing), Space becomes `Space`
  and a lost focus `Blur`; pen samples are drained from the surface's queue by `Progress`. Events outside the stage, and moves with no button down, are not sent.
  Each redraw while `Surface::moving` sends `Tick`, which advances wheel easing on the application clock.
  Automation steps (`pan`, `zoom`, `pointer`, `frame`) are the same events (`Event::from_step`).
- **Size and density** are read where they are known: the primitive's `prepare` gives `Surface::prepare` the widget's
  logical bounds and the window's scale factor, and the surface resizes the host (a fitted view follows).
- **The frame loop** is the contract of "Painter integration": `prepare` is called after the previous frame's encoder was
  submitted and does, in order, resize, painter creation for a new graphics context (a new `Pipeline` has a new
  `GpuId`: surface recreation means a new painter), the demand (`Host::request`, `Painter::request`), scheduler
  `flush`, `Painter::update`; `draw` first records the artboard backing, then `Painter::present` into the widget's
  pass. A pending or failed candidate leaves the last complete picture on show. The surface's lock is only ever taken
  with `try_lock` and by the interface thread alone; nothing waits on it, on the worker or on the GPU.
- **Redraws follow the work, and nothing polls.** The scheduler, the paint worker and the platform's pen queue
  (`Surface::set_input`) wake the stage from their own threads through one coalescing `Progress` (any number of wakes
  between two polls is one answer; `stage/progress.rs`). `styk_ui::stage::subscription` turns each answer into one
  `Event::Progress` message, whose handling collects the scheduler's results and drains the pen queue, and the message
  is the one redraw (`prepare` then takes the new picture). The widget itself never asks for a redraw for a pending
  picture. Only while the view eases (`Surface::moving`, the core's decision) does each redraw send a `Tick`, which keeps
  the redraws display-paced for exactly as long as the easing lasts.
- **Focus.** `Event::Blur` (the window lost focus) clears Space and ends a captured pan drag; the widget forgets its own
  held keys, modifiers and buttons with it, so nothing stays down that was released in another window.
- **Failure and recovery.** A paint worker that cannot start is kept as `Surface::fault` and `PaintStatus::Failed`: the
  stage shows its last picture or nothing, and nothing retries by itself. A new graphics context is the retry: the vendored
  iced's compositor drops every custom primitive pipeline when it creates a window's surface again (a lost swap chain;
  `vendor/iced/VENDOR.md`), the stage's `Pipeline::new` runs again with a new `GpuId`, and the surface makes a new painter.
- **Close.** `Core::refresh` drops (and so closes) the stage of every document the documents host closed or replaced
  (`Effect::Closed`, `ClosedSaved`, the last tab's replacement, quit), and `Core::stage` never answers for one.
- **The artboard backing** (today's `#artboard`: an 8 px checkerboard seen where the scene is transparent, a 1 px ring
  and a soft drop) is drawn by the widget's own small pipeline (`stage/backing.wgsl`) at `Surface::artboard()`, the canvas as the picture on show has it.
- **Not here:** tools, handles, the marquee, grids and guides, the HUD, the header and the rail. The surface keeps
  the stage's tick (`Event::Frame`) until the timeline owns it.

`tests/stage_surface.rs` (styk-core) covers the input policy through `Core::dispatch`, the render path on a real device
(call order, one update and one present per frame, the picture kept while a demand is pending, a new painter for a new
context) and the automated interaction `docs/native/scenarios/stage-interaction.styk-auto`, whose last frame equals
`styk export`'s byte for byte. `styk-app/src/stage_widget_tests.rs` drives the widget itself in the toolkit's headless
renderer. Screens `stage-fit` and `stage-fit-dark` (`styk_core::screens::stage`) are compared with today's stage by
`engine/crates/styk-app/automation/stage-reference/screens.mjs`.

## Inventory boundary

Core support exists for ST-003, ST-016..018, ST-020..024, ST-034..036, ST-090..091;
their inventory rows remain `wip` until the widget/tool integration is checked.
ST-001..002, ST-004..015, ST-019, ST-025..033, ST-037..089 and ST-092..104 are left
for their existing owners: chrome, settings/playback integration, tablet/touch
gesture arbitration, grids/guides, selection and artwork queries, handles,
marquee, pose/IK/3D tools, previews and HUD. This host does not edit documents or
introduce live pose/drawing mutation paths. K-doc publication, N2's widget and the
Animate/Draw chunks must connect those existing services before the stage is usable.


## V0 application integration

[The visible loop](visible-loop.md) connects the existing runtime, stage widget and
Inspector. Surface's routed presses now reach `styk_core::tools`; its bounded worker
uses this module's picking queries and the existing artwork picker. Only Select's
figure/joint/empty click is implemented here. Selection decorations and broader tools
remain outside this slice. Inspector edits, undo and redo explicitly start document
publication through the production UI effect adapter.

## What the stage does in Animate (2026-11-10, branch `port/stage-features`)

- **The playhead on show.** When the interface is not steering the playhead (no playback, scrub or seek on its way:
  `timeline::Panel::steering`), the stage shows the document's (`Core::sync_stage_settings`): an undo, a redo, an open or
  any edit that moved the playhead is on show at once. Before, only the timeline's own seeks told the stage, and an
  undo of Add frame left the deleted frame on show until the playhead moved. `styk-probe` has the case.
- **Presses wait their turn.** A stage press the document cannot take yet (the timeline telling it the playhead, an edit
  on its worker) waits in `Core`'s pointer queue, in order, a move replacing the move before it; it is never answered
  with a refusal. Build's construction presses share this queue (`Core::route_pointer` sends each to Build or the tools
  when it runs), so their order is one; the waiting presses run before the waiting commands on each wake, keeping a
  gesture whole. A press on a VFX handle drives the VFX panel's handle gesture instead of the tools. In Build and with a
  paint tool in Draw, the canvas menu and the double click into a movieclip do nothing (Build's own menu is not built).
- **The tools worker** (`tools.rs`) answers four jobs on its one bounded lane, each keyed by document revision, tick and
  view: a press's pick, a released marquee (Origins or Bounds, Shift/Ctrl toggles), the selection's bounds for Fit
  selection, and the pick under a right press (the canvas menu) or a double click (a movieclip is entered).
- **Selection commands** (`selection_actions.rs`): Delete, Duplicate, Copy, Cut, Paste (in place, instance, unique),
  Flip, Center, Reset pose, Front/Back, one step up/down, Select all/Invert/Same, cycle figures, Alt+arrows, arrow
  nudges, Add figure; each one session call, one history entry, over Edit together's frames when on.
- **The Tweener** (`tools.rs`): the press selects (Shift toggles on release), a 3 px sideways drag begins the tween
  (`beginTween`), each move updates it (`updateTween`, dx/300 or dx/3000 with Shift) and the stage draws the session's
  frame; release commits one entry; a tween that never moved is cancelled. Its type comes from the rail's type menu.
- **Movieclips**: Edit clip and a double click enter the clip's scope (`Request::EnterMovieclip`), the header shows
  "Scene › name", and Scene is Done (`LeaveMovieclip`, publishing the edit).
- **Drawn in the picture's pass, from the picture on show** (`stage::overlay`, `Core::stage_overlay`; the Rune
  compositor reads it once after `prepare`): the grid (clipped to the visible canvas, coarsened below 8 px) and guides,
  the camera's dotted outline (placed with the painted picture's matrix and camera: `Painter::camera_corners`), the VFX
  handles, and the marquee. The backing is today's 8 px checkerboard. Onion skins are planned by the core
  (`stage::onion::plan_with`: the keyframes, or every N frames, around the frame on show, with the onion settings
  window's strength, Fade, Tint and colours, Show on top and Selected scope) and composed into the picture by the frame
  workers. Joined and the camera's ghost of the settings window are not drawn on the stage yet.
- **Settings**: the header's Joints, Paths and Grid, and the grid and guides, are canvas settings (saved).
- **Not built here**: motion-path trails (the session's `trails` read samples many frames on its caller; it needs a
  worker before the stage can draw it without a stall), the text tool's dialog, the camera tools and camera keys,
  snapping feedback, the project's own figures in the Add menu, the guides' draggable labels.
