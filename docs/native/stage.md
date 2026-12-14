# Native stage host

> Written during the paused native desktop port. Where this page names the views of its discarded iced interface
> (`styk-ui`, `styk-app`, `styk-devtools`, `styk_design::widgets`) or the Windows window around them, those are on the
> `native-next` branch; what it says of the core, the services and the host describes the code here.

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
- A press goes to `tools`: its pick selects; if the button is still down, the session edits the drag on every move and
  the stage draws the session's frame on show (`Surface::set_shown`): see "Drags: the contract" below. What a drag
  drew ends with the revision that holds the edit (`release_translations`).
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
`engine/crates/styk-app/automation/stage-reference/screens.mjs` (on the `native-next` branch).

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

The visible loop (`visible-loop.md` on the `native-next` branch) connected the existing runtime, stage widget and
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

## Drags: the contract (2026-11-10, branch `port/drag-ik`)

The Electron editor's drags (`src/app.mjs`: the overlay's `pointerdown`, `beginFigurePointerDrag`, `moveCanvasPointer`,
`endDrag`) are the reference, call for call. The native tools (`styk-core/src/tools.rs`) make the same session calls
with the same arguments in the same order, and on every pointer move the stage draws the session's frame of that move
(`Documents::shown_scene`, `Surface::set_shown`): joined figures, IK chains and the segments beyond them are where the
session puts them on that move's picture, never a picture offset committed on release. `tests/stage_drags.rs` drives
the production press path and a second session called as the Electron editor calls it, and compares the frame after
every move and the document after the release, bit for bit; `styk-probe` checks a joined root and an IK drag on real
scenes.

**The press (Select tool, left button).** The pick is today's `pick(p, {preferSelected: Alt && !R held, artwork: true})`
on the tools worker: visible handles first (nearest, 8 px minimum), then the hidden static endpoints, then the artwork,
where a line's body (`segment-body`) is taken before the figure's artwork. With the Joints switch off only artwork is
picked; with R held, neither artwork nor bodies. A hit is a figure and a joint (`-1`: the figure), its kind (origin,
joint handle, segment body, artwork), its point, and whether it only selects (`action === 'select'`: a static or 3D
joint's handle, and a figure's artwork). Then, in today's order:

1. Empty canvas: Shift or Ctrl draws a marquee that toggles against the selection; a plain press calls
   `select(null)` and, held, draws one that replaces it.
2. Shift (no Alt) on a joint, or on anything with R held: `select(uid, -1, {toggle: true})`, nothing dragged.
3. Ctrl, or Shift on a figure (no Alt, no R): nothing changes yet. A release that did not travel 3 points toggles the
   figure (`select(uid, -1, {toggle: true})`); travel begins the drag of step 5 with the press's modifiers (a hit that
   only selects drags nothing).
4. Alt on an origin (no R): `select(uid, -1, {add: selected})`; travel past 3 points begins step 5 as a duplicate. A
   click inserts nothing.
5. `beginFigurePointerDrag`: `select(uid, joint, {add: (joint < 0 || transform) && selected})`, where `transform` is
   Alt on a joint (no R). A hit that only selects stops here. Then one begin call: Alt-duplicate
   `beginDuplicateDrag({pasteMode: "instance" | "unique"})` (the `altDragDuplicate` setting), R held
   `beginHandleEditDrag({bend: false})`, Alt on a joint `beginFigureHandleDrag(x, y, {rotate: true, scale: true, joint})`
   at the press, a joint `beginDrag("Pose joint")`, a figure `beginTranslationDrag("Move connected figures")`. A press
   on a segment's body keeps `offset = joint − press`, so the joint never jumps to the pointer. Ctrl at the press is
   `constrain`. A press released before its pick answers was a click: it selected and drags nothing.

**Every move** (the modifiers are the move's own) makes one call, then the stage shows the session's frame:

- a joint: `poseJoint(p + offset, {stretch: Ctrl, isolate: CapsLock held or the Isolate switch, snapTolerance: 6 / zoom,
  alternate: Shift, depth: D held, pixel: 1 / zoom, anchor: start + offset})`. IK is the session's: an enabled
  controller moves its target (pinned) or bakes the chain (unpinned) and the segments beyond the chain keep the angles
  their followers hold; Ctrl poses the node directly, as without a controller. A static joint is never posed;
  a connector slides.
- figures: `moveSelection(dx, dy, {fromStart: true, movePins: Shift})` from the press, `dx, dy` locked to the first axis
  travelled past half a unit when `constrain`. The session moves every figure joined to the selection (whole
  connected components), solves pinned IK limbs, and with Shift carries the pinned targets along. The Electron editor
  draws a non-IK figure move as an offset until the release and makes the same `moveSelection` there; the result is
  the same document, and the native stage shows the session's frame on every move instead, so joined figures and IK
  follow live.
- Alt on a joint: `transformFigureHandle(x, y, {ctrlKey, shiftKey})`.
- R held: `editHandlePosition(x, y, {bend: false})`.

**The release** applies its point first when it differs from the last move (not for Alt's transform), then
`commitDrag`: one history entry for the gesture (none if nothing changed). With Edit together on and two or more frames
chosen, a figure move (not a duplicate) is `cancelDrag` and then `moveSelectionInFrames(dx, dy, frames, {movePins})`.
A lost pointer or a blurred window is `cancelDrag`. The holds come from the registry's `handle-edit-hold` (R),
`isolate-hold` (CapsLock) and `depth-hold` (D); `toggle-isolate` is the Isolate switch.

**Bend** (`maybe-bend`): a right press on a joint changes nothing until it travels 4 points (a pen's or a finger's slop if
larger), then `select(uid, joint)`, `beginDrag("Pose joint")` and on every move `bendJoint(p + offset, {stretch, isolate,
snapTolerance, pixel})`, `commitDrag`; Shift bends at once; with R held `beginHandleEditDrag({bend: true})` and
`editHandlePosition(…, {bend: true})`. A still right press does nothing: the context menu is its own event.

**Not built yet** (today's gestures with no native path): Build's own tools bending while they create parts
(`beginRigDrag({bend: true})`), the 3D rig's rotation gizmo (`spatial`), the Rig
tool's drags (`beginRigDrag`), motion-path point drags, camera handle drags, a Shift press or release during a figure
move re-applying it (`refreshOriginDragModifiers`), and keeping a drag across Add frame (`addFrameKeepingDrag`). The
Electron editor coalesces non-IK pose moves to one per display frame (and flushes at a quarter turn of travel to keep
the winding); the native core applies every move it receives, which gives the same poses.

## Touch: fingers, pens and the modifier dock (2026-11-13, branch `android/touch`)

Every rule that changes what the editor does under a finger or a pen is the core's (`styk-core/src/stage/touch.rs`), so a
front end recognises gestures and the core decides their meaning. Today's rules are `src/touch/` and `src/pen-input.mjs`
on the Electron line (`docs/TOUCH.md`).

**What a front end sends.** Every finger's and pen's own events as `Event::Pointer` with their `PointerKind` (`Mouse`,
`Pen`, `Finger`) and their time in milliseconds on the front end's monotonic clock; a pinch as `Zoom` and `Pan`; a long
press as `ContextMenu` while the finger is still down; a double tap as `DoubleClick`; the dock's buttons as
`Event::Modifier { modifier, press }`; and the device as `Event::Device { coarse, width, height }` (again when the window
turns or resizes). `Core::touch()` is the state it draws (the dock's offered and active buttons), `Core::touch_active()`
whether the touch interface is on (Settings › Interface › Touch interface against a coarse primary pointer), and
`Core::form_factor()` the phone or tablet, upright or on its side, that `shell::band::Metrics::for_form` sizes the
controls for (44 px on a phone, 40 and 42 on a tablet).

**One finger** is the tool, as the mouse's left button. A press edits nothing until it leaves its slop (5 points for a
pen, 10 for a finger, none for a mouse), and a release inside the slop applies nothing: a tap on a joint selects it and
moves nothing. Waiting presses (a toggle, a duplicate) and the Tweener use `max(3, slop)`, a marquee needs its slop too.
A press takes the nearest joint within its reach (`PointerKind::reach`): 8 points for a mouse and a pen, as today, and
24 for a finger (half the 48 dp touch target Android asks for), so a fingertip a few millimetres off a joint still takes it
and between two close joints the nearer one wins; a segment's body within 8 points (20 for a finger) of its line. Build's
presses and the effect handles use the same reach. The drawn handles keep the Handle radius setting.

**Tap again for the joint underneath.** In the touch interface, Settings > Gestures > `gestureTapCycle` lets a
short, stationary tap select another handle in the same cluster. The next press must start within 900 ms and
10 logical pixels of the last tap, in the same document, revision, layer focus, frame and viewport. The worker
walks the original visible, unlocked handle order in reverse, wrapping once. It checks projected overlap, not
just the much wider fingertip reach. Selection changes on release, never adding history; a drag stays on the
active joint. A pen, modifier, held tap, second finger or interrupted gesture does not cycle. The stage-drag
tests cover both orderings of the worker reply and release.

**A second finger** ends what the first began, unless the pair is a gesture of its own. Fingers that land and lift
within 360 ms without wandering 15 points are a two-finger tap (Undo) or a three-finger tap (Redo), not while playing
and not while a stroke is down. Otherwise the first finger's press decides:

| The first finger's press | The pair does | History |
| --- | --- | --- |
| Dragging a joint (a handle or a segment's body) | The joint keeps following the first finger and its segment stretches, as with Ctrl, while another finger is down | The one drag: `beginDrag` … `poseJoint({stretch})` … `commitDrag` |
| A figure's origin or artwork (Select and pose) | The line between the two fingers turns and scales the selected figures, and what is joined below them, about the figure's origin; the front end's pinch of the same fingers does not move the view | The move so far is `cancelDrag`; then `beginFigureHandleDrag` at the origin plus that line, `transformFigureHandle` on each move once a finger left its slop, `commitDrag` when a finger lifts |
| Anything else (empty canvas, a pick not answered yet, the Tweener, Build, Draw) | The first finger's edit is undone (a Draw stroke the finger began is taken back, never a pen's); the fingers are ignored until they lift and the front end's pinch moves the view | None |

While the first finger stays down, another finger's quick, still tap toggles the figure under it in the selection
(Shift's click; in Build, Shift's click on the part under it): once the 360 ms of a two-finger tap have passed, or at the
first finger's lift. A finger dragged on empty
canvas draws the marquee that selects the figures in its box.

**A long press** of a lone finger (not in Draw, not while playing, not while a polygon is drafted) undoes the edit its
press began, so nothing moves, then opens the menu of what is under it; the finger is ignored until it lifts. A
pointer the platform cancels (`PointerPhase::Cancel`: a palm, a gesture the system took) undoes its press's edit, the
tools', Build's and an effect handle's alike.

**The modifier dock** is today's `MODIFIER_SETS`: per workspace and tool the buttons a front end shows (Stretch, Add,
Transform, Handles in Animate's Select and pose; Add for the Tweener; Stretch and Add in Build's Select and Rig, Add for
its drawing tools; Line, Pick, Size for Draw's brush and so on). A quick tap (under 350 ms, steering nothing) latches a
button until it is tapped again or the tool changes; a button held while another finger works is a one-off. While a
button is on, a pen's or a finger's events carry its key (Ctrl, Shift, Alt) and the drags read it as the keyboard's;
Handles and Depth set the R and D holds. Bend (the right button) is offered where the tools bend (`stage::touch::bends`:
Select and pose, in Animate and in Build). Depth is offered while the selected figure has 3D parts (the inspector's `spatial_origin`, read
again when the document's revision or the selection changes). In Build the parts selected together are
`builder::Model::selected_parts` (the session's `selected_segment_ids`), and Structure marks each row; with the dock's
Add on, a Structure row joins the selection instead of replacing it.

**Draw with a finger** (`fingerDraw`): Until a pen is used draws with a finger in the touch interface until a pen has
drawn or posed; Always draws; Never, and Until a pen is used outside the touch interface, leave a finger to pan the
view (the middle button's pan). `Draw::set_finger` gives the platform's queued samples the same rule.

`tests/stage_drags.rs` ("Fingers and pens") states each gesture on a real document: the tap that moves nothing, a
figure moved, a segment stretched by the dock and by a resting finger, a figure turned and scaled by two fingers, two
and three fingers undoing and redoing but not during a pen's stroke, the dock's Add as Shift, the tap that adds while a
finger is held, the box, the long press, finger drawing, a fingertip's reach and Depth; `tests/vfx_panel.rs` an effect
handle's drag ended by a lost or a second finger; `tests/stage_surface.rs` (with a GPU) Build's parts selected several
at a time; `stage::touch`'s unit tests state today's gesture rules and
the dock's sets.

## Figures, canvas settings and what applies here (2026-11-14, branch `android/touch`)

**Figures** (`styk-core/src/figures.rs`, the `Figures` row of the routing table): today's handlers in `src/app.mjs`.

- Join (J, and Attach): on a joined figure, `detachFiguresInFrames(frames, {uids, atPlayhead})` at once, "Figure
  unjoined"; on a figure with another to join to, the attach pick (`Core::attaching()`): the next left press (any
  pointer, a finger's reach) takes a joint of one of the figures it may join (today's `joinTargetUids`: not itself or what
  hangs below it, not hidden or locked) and `joinFiguresInFrames(target, handle, frames, {uids, atPlayhead})`, "Figures
  attached". Escape, Join again, another tool or any change of the document ends the pick. Detach only unjoins.
- Combine: the selection's one connected group, `combineJoinedFigure(root)`; another selection says
  `errors.app.selectFiguresInOneConnectedGroup`.
- Disconnect segment: the selected joint of a visible, unlocked figure, outside Build: `disconnectSegment()`, "Segment
  disconnected"; a locked figure says so.
- Exact values (I): `Effect::ShellCommand(SegmentValues)` with a joint selected; the sheet reads
  `Core::segment_values(relative)` and sends `Command::Figures(figures::Event::{SetSegmentValues, CopySegmentValues,
  PasteSegmentValues})` (`setSegmentValues`, the session's values clipboard, or text as `Angle:Bend:Length`).
- Locate previous and next (L, Shift+L): `locateHandle(direction, {uid, jointIndex, editMode: R held})`.

Each edit is one history entry (`tests/stage_drags.rs` states each with its undo).

**Canvas settings** that did nothing take effect. `Core::sync_stage_settings` gives the stage a `HandleLook` (Show
unselected, Auto size, Handle radius) and its `Gestures` (Zoom gesture: Scroll to zoom makes a plain wheel zoom; Smooth
zooming off makes notches zoom at once). The handle request carries them to the frame builder (`HandleRequest::
auto_size`, `min_diameter`, `max_diameter`), and the painter draws each joint within the request's diameters.

**Dense frames** (today's `denseHandles`): the frame builder counts the frame's joints as today's `frameHandleCount`
(`styk_eval::picking::joint_count`); above 12,000 the figures not selected show their origin only, until the frame holds
fewer than 9,000 (`DenseRule`, `Handles::dense`); the first time on a stage the person is told so
(`app.denseFrameShowsOrigins`). The desktop app asks the frame builder for no handles, so its frames are unchanged.
`styk-engine/tests/frame_builder.rs` states the rule and the sizes.

**What applies here** (`styk-core/src/actions.rs`): for a pressed thing (`Pressed::Empty`, `Figure`, `Joint`, `Part`,
`Several`) the commands that apply, in the registry's order, each with its catalogue label, glyph and whether it is
enabled now (the registry's requirements, whether the core answers it, and each command's rule: Join or Unjoin or Cancel
joining, Combine on a joined group, Disconnect on a joint, Edit in Build for one figure). The commands are today's canvas
menu's, its submenus flattened; the layout is the front end's. A long press (or a right press) fills
`Core::stage_actions()` once its pick answered; `Core::actions_for(pressed)` answers for anything, a selection toolbar
included.
