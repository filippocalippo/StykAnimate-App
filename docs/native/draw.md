# The Draw workspace

The band's Draw switch gives the stage Draw's tool rail and quick bar, Properties the tool's panel, and presses on the
canvas become strokes, fills and shapes on drawing layers. Today's app is the reference (`src/drawing-controller.mjs`,
`src/drawing-view.mjs`, `src/styles/features/draw.css`; `docs/native/INVENTORY.md` rows DR-001 to DR-080).

## Owners

| What | Where |
| --- | --- |
| Tools, tips (one per painting tool), the 14 presets, colours, mirror, pressure curve, fill options, the quick bar's model, the size readout | `styk_core::drawing::studio`, `brush` |
| The cel a gesture paints, its pixels-to-document matrix, a new cel's figure and object | `styk_core::drawing::cel`, the session's `drawingTarget` read |
| The gesture in progress: input rules, wet ink, the drawing worker, the commit, undo and redo of pixels | `styk_core::drawing::live`, `stroke_input`, `worker` |
| Tying them to the core (`Command::Draw`, the stage's pointer and the pen queue in Draw, `Activity::stroke`, history) | `styk_core::drawing::Draw`, `app.rs` |
| The view: rail, quick bar, panel, readout, the ink pass | `engine/trials/rune/src/draw.rs` (the paused Rune trial, on the `native-next` branch) |
| The pen: `WM_POINTER` with history, pressure and tilt, into an `InputQueue` | `styk_platform::input::windows::pointer` |

## The path of a sample

1. The window's `WM_POINTER` subclass pushes the pen's samples (history included) into the queue on the interface
   thread and wakes the loop. Without a source (a headless run) the stage's own pointer events are made mouse samples.
2. The next turn's `Stage(Progress)` drains the queue. In Draw with a painting tool the samples go to `Live`; elsewhere
   they are dropped (the toolkit's promoted mouse events drive everything else, so nothing is doubled).
3. `StrokeInput` applies today's rules (de-duplication, pressure floor, eraser end, palm rejection, modifiers). Each
   sample becomes **ink at once**: a point in document units with the brush's radius and opacity at the pressure,
   through the pressure curve. The same sample goes to the cel's drawing worker.
4. The stage's render pass (`draw::Ink`) draws the ink from the core's points with the view of the frame, over the
   picture on show: one instanced segment per point, a segment never repainting the disc of the one before, so a
   translucent stroke is even. The eraser's ink is the backing's white.
5. On the lift the worker finishes the stroke, keeps its before and after tiles and encodes the cel's tile blob (only
   the tiles that changed, on its own thread). The core then calls `commitDrawingPixels` (one history entry; the first
   stroke on a blank exposure creates the cel in the same entry, and the first pixel edit of a version 1 cel migrates
   it to a version 2 cel in the same entry, its worker starting from the old PNG cut into tiles at its crop) and
   `@publishCel`, which holds the worker's blob as the bytes it is (`Value::Blob`): nothing on the interface thread
   reads, decodes or encodes the cel's pixels, whatever its size (`drawing::cel::Source`). The evaluation reads the
   republished cel over the tiles it had, sharing those the stroke did not change. The ink leaves once the picture on
   show is of a revision that holds the stroke.

Undo and redo read `drawingReplay` before the session moves, apply the record's tiles on the cel's worker and publish
the cel again. Records the session's history no longer names are dropped when it says it retired entries; the history
itself is bounded (80 entries, 48 MiB), and the ink keeps at most 262,144 points.

A press on a layer that cannot be painted paints the topmost visible, unlocked drawing layer, else creates one ("Created
Drawing for your painting."); a layer created at a later frame gets a blank drawing there.

## Measured

`styk-probe --pace 6.9 --pen` (six strokes of 240 Hz pen samples fed from a thread into the platform's queue, a turn per
144 Hz refresh; the workstation was compiling for other tasks):

| | Small scene | Heavy scene (594 frames, up to 378 figures) |
| --- | --- | --- |
| Samples sent, inked, dropped | 2160, 2160, 0 | 2160, 2160, 0 |
| Samples inked by the end of the first turn after their push | 2160 of 2160 | 2160 of 2160 |
| Push to ink on show (end of that turn's render), ms | median 4.1, p95 7.9, p99 11.9 | median 4.2, p95 7.5, p99 12.3 |
| A turn on the interface thread while drawing, ms | median 0.6, p95 1.2 | median 0.6, p95 0.9 |
| Lift to the committed stroke's picture on show, ms | median 68 | median 57 |
| The commit on the interface thread; the cel encoded on the worker, ms | 1.2; 21 | 0.7; 9 |

The milliseconds above the turn count are the probe's own pacing (a thread's sleep overshoots on a loaded machine);
the turn count is the measure: every sample is on the screen at the refresh after it arrived.

## Not built yet

Select pixels (lasso, rectangle, ellipse, wand) with the floating selection and its handles, the Transform tool's pose
drag, the pixel clipboard and filters, Alt-click colour pick, Ctrl-drag resize, the pop-up palette, the pressure curve
editor's handles, custom presets, the colour picker on the colour pair, resolution and resample, the cel ring over the
stage's brush cursor, view rotation and flip, and onion skins of drawings (the stage's). Eraser ink shows the backing's
white until the committed picture arrives; translucent and textured brushes show their exact pixels only then, about
60 ms after the lift. Showing the worker's tiles live (`styk_eval::live` in the stage's painter) is the next step.
