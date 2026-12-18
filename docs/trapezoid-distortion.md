# Trapezoid distortion of figure nodes

Feature spec for GitHub issue [#55 — *Trapezoid "conversion"*](https://github.com/filippocalippo/StykAnimate-App/issues/55): distorting a figure's nodes so a stick segment reads as a trapezoid, "like sprite distortion but on nodes", to fake 3D/trapezoid perspective on complicated figures without exporting and re-importing a sprite.

This document pins the behavior down enough to implement. It is a **spec**, not the change. It does not implement the feature.

## What the issue asks, and what it does not say

The reporter wants a way to give a complicated figure trapezoid perspective. Today they "export it as a sprite then reimport". The issue names two existing inspirations:

- *sprite distortion*: a flat picture bent so one edge is wider than the other;
- *Stick Nodes trapezoid segments*: a single segment already supports per-end thickness (`_sticknodesShapes`, `trapezoid_thickness_start`/`trapezoid_thickness_end`, expanded to a filled polygon).

The issue leaves open the most important things: **what** gets distorted, **how** the person controls it, whether it is authored per node/segment on the figure definition or per pose, whether it animates, and how it combines with the figure's existing 3D spatial pose.

The existing engine already has two closely related mechanisms the new feature must not duplicate or fight:

1. **3D spatial shape per bone** — `_stykSpatial.shape[handle]` (`SpatialShape { width, taper }` in `styk-eval/src/doc.rs`). `width` scales the bone's radial width and `taper` narrows it toward the far end, as part of the 3D rig evaluation (`styk_eval/src/spatial.rs`, `Bone::point`, and `styk_eval/src/rig.rs` `shape_offset`). This is exactly a trapezoid-like narrowing, but it is tied to the 3D spatial rig: it narrows vertices around the bone's axis in the perspective path, and applies to rig meshes and joints, not to ordinary 2D segment stroke width.
2. **Stick Nodes trapezoid segments** — a Stick Nodes sprite's segment with per-end thickness (`styk-eval/src/sticknodes.rs`, `Shape::top_ratio`/`thickness_start`/`thickness_end`) is expanded to a filled polygon (`ItemKind::Poly` with `ITEM_SEG_BRUSH`) where the start half-width and end half-width differ. This gives a literal trapezoid, but only for imported Stick Nodes figures, and it is part of the imported sprite's baked shape, not an editable native node property.

## Pinned-down behavior (recommendation)

The feature that best fits both the issue and the engine is:

**A per-segment authored "trapezoid" on an ordinary native figure definition: two edge half-widths (start and end), or a width and a single "taper" amount, that expand the segment's stroke into a filled trapezoid when the two differ.** It is a property of the segment (like thickness, colour, shape), shared by instances through the definition, authored once in Build, and animated like any segment property when the engine's editing supports it. When the taper is zero the segment draws exactly as a plain stroked segment does today, byte for byte, so older files and untouched figures never change.

More precisely, the recommendation:

- **Target: segments (the stroke between two joints), not the joints themselves.** A "node" has no area of its own to distort; the figure's visible area is its segments' strokes (and fills). Trapezoid-distorting a figure means widening/narrowing each segment stroke from its start joint to its end joint. Joints are the anchors of each segment's two edges.
- **Control: per selected segment**, a `Trapezoid` value holding a start half-width and an end half-width (or, equivalently, a base width and a taper ratio). The natural UI is the existing segment thickness plus a separate "end thickness" (as Stick Nodes does with `trapezoid_thickness_start`/`trapezoid_thickness_end`). Reversing the segment swaps the two edges (this is why they are authored per *end*, not as "which side").
- **Authoring level: the figure definition**, like thickness and colour. A shared definition edit propagates to every instance and stays undoable (the existing shared-definition edit path).
- **Rendering: the segment's stroke expands to a filled quad/polygon** whose two cross-section half-widths are the start and end values, with the segment's existing paint, opacity, outline and caps semantics preserved so far as they can be (see Open decisions). This is the `K_POLYLINE`/`K_TRI` shape, not a new primitive, unless a new kind is required (Phase 3 explores a true quad with miter joins).

### Why this, and not the other readings

- *Not a whole-figure transform.* Sprite distortion bends a rectangular sprite into a trapezoid. On a stick figure there is no rectangle; distorting "the nodes" only makes sense per segment, and a whole-figure trapezoid would be a single affine/perspective transform of the whole object, which is closer to the existing 3D camera than to per-node distortion. The reporter's own "on nodes" wording and their per-segment Stick Nodes reference both point to per-segment.
- *Builds on, rather than competes with, the 3D spatial shape.* `_stykSpatial.shape` already narrows rig geometry. The new feature is the ordinary, editable, 2D equivalent that works on plain native figures (including ones with no spatial rig at all), which is what the reporter wants for "complicated figures" without building a 3D rig. It is a separate stored field and a separate draw path; it does not reuse the spatial taper. (Whether it *should* also feed the 3D rig's meshes is an Open decision.)

### Ambiguity to confirm with the owner

The issue is one sentence. Before implementation, confirm with the owner:

1. **Segment-end widths vs. a joint-based edge pair.** The recommendation authors per-segment end widths. The owner may instead want to author *per joint* the width of the two edges that meet there (so two connected trapezoids share a clean edge). This is a real design fork: per-segment ends give discontinuities at a joint unless the two segments agree; per-joint edges keep joins watertight but change the data model. Recommend per-segment ends first (simplest, matches Stick Nodes), add miter/smooth joins later.
2. **Whether it is authored on the definition (shared) or per pose.** The recommendation is definition-scoped. If the owner wants it to animate (e.g. a limb that foreshortens), it must also become a per-pose property and a scalar channel; that is Phase 2+.
3. **Caps at the two ends.** A plain segment has round caps. A trapezoid's wide end and narrow end need defined caps (round on both, flat on both, or matching the existing cap kind). Recommend round caps scaled to each end's half-width, matching how `K_CAPSULE` caps a constant-width stroke; confirm.
4. **How it composes with the 3D spatial rig and Stick Nodes sprites.** At minimum a plain native figure. Whether to apply it inside a spatial-perspective figure, and whether to let it drive `SpatialShape.taper`, is an Open decision.
5. **Range of the end-width value** (minimum > 0, maximum — match Stick Nodes' and `SpatialShape`'s 0.1–5.0 convention, or allow 0 for a wedge point). Recommend min `1e-3`, max unbounded-ish but clamped for the control; confirm the bounds.

## Fit in the engine ownership model

The engine owns the document and every edit and draw (D19). This feature follows the existing "new primitive or flag" and "new file field" paths from `AGENTS.md`:

### 1. File field and typed view — `styk-eval::load` and `styk-eval/src/doc.rs`

- A new stored field on the segment definition, e.g. `_styk.trapezoid` `{ startWidth, endWidth }` (or under the segment record). It lives where thickness and colour live today (`Segment` in `styk-eval/src/doc.rs`, `styk-eval/src/load.rs` `segment`).
- Read it leniently into a typed `Trapezoid` (unknown fields already survive in the store), like `SpatialShape` is read. A missing/invalid trapezoid is `None` → draws exactly as today.
- The store (`styk-doc`) already keeps unknown fields; nothing new is needed there for old files to keep a trapezoid's raw bytes. Stored arithmetic that computes edge positions must use `styk-math` (`D16`), see below.

### 2. Evaluation — `styk-eval/src/geometry.rs`

- When a segment carries a trapezoid, its `Item` is a filled polygon with two distinct edge half-widths instead of a `K_CAPSULE`/`K_BOX` stroke. The closest existing model is `styk-eval/src/sticknodes.rs` `expand` (`Kind::Trapezoid`), which builds a closed polygon from a start and end half-width across the segment's points (including a curved sagitta path). Reuse that shape math for ordinary segments.
- `RawSegment` already carries a `thickness`; the trapezoid adds the per-end thickness on the geometry item.

### 3. Draw-list encoding — `styk_eval::drawlist`

- Per `AGENTS.md`, "a new primitive or flag: define it in `styk-draw`, encode it in `styk_eval::drawlist`, draw it in `prim.wgsl` and in `styk-raster`".
- Two options, to be chosen in Phase 1/3:
  - **Reuse `K_POLYLINE`/`K_TRI`**: encode the trapezoid as a closed polyline of four corner points (like the Stick Nodes polygon expansion). No new draw-list kind. The two renderers already draw filled polylines/triangles. Lowest risk, and the natural first step.
  - **A new primitive** (e.g. a `K_TRAPEZOID` that stores start, end, and two half-widths) so the renderer shades it exactly (miter corners, capped wide end) without tessellating a polyline on the interface side. This is the Phase 3 path.
- Depth runs: a trapezoid is not a 3D face, so it does not join `K_DEPTH_RESET`/`F_DEPTH`. It stays in ordinary painter order.

### 4. Rendering — `styk-render` and `styk-raster`

- **`styk-render`**: add the kind to `prim.wgsl` if a new primitive is chosen (the `fs_flat`/`fs_stroke`/`fs_main` fragment entry points and their `_plain` forms — see `shading.rs`, D20). If `K_POLYLINE`/`K_TRI` is reused, the existing shaders already handle it.
- **`styk-raster`**: the CPU rasterizer must match the GPU exactly (D13). Reusing a filled polyline means the existing `shade.rs` coverage covers it; a new `K_TRAPEZOID` needs its own distance/coverage in `shade.rs`.

### 5. Editing — `styk-edit`

- A new command (e.g. `setSegmentTrapezoid`/`updateSegment` extension) in `styk-edit`, listed in `src/engine/engine-commands.mjs`, tested on an owned editor (`tests/support/owned-editor.mjs`) with undo and redo. It writes the definition's segment field through the existing definition-edit/history path (`styk-edit/src/builder.rs` is where `updateSegment`/`convertSegment` and shape edits live; the `shape_patch`/`Entry` model already edits segment shape). It must journal only the changed records (`commands record for record`, D15).
- The interface reads/edits it through the existing read view and command surface; the editor never changes the read view in place.

## Stored arithmetic and `styk-math`

The geometry of a trapezoid (the four corner points of a segment's stroke, especially a curved segment, and any angle computed from the pointer) produces numbers that end up in the document if they are stored. Per `AGENTS.md` and D16, **any arithmetic whose result is stored must use `styk-math`'s `sin`, `cos`, `atan2`, `hypot`, `pow`, not `f64::*`**. Concretely:

- Building the two edge polylines across a segment uses `sin`/`cos` of the segment's angle (`it.angle.sin_cos()`) and `hypot` of edge deltas — exactly the functions the Stick Nodes `expand` already uses (the codebase's convention is that these match the editor bit for bit).
- If the trapezoid end widths are authored (stored) as the four corner points or as angles, those must come from `styk-math`.
- Plain geometry positions are rounded to single precision and may use the platform functions; the stored authored values (the widths) are what must be `styk-math`-exact where derived.

`styk-eval/src/sticknodes.rs` is the reference: it uses `it.angle.sin_cos()` and `.hypot()` — the `styk-math`-backed versions — to build the trapezoid polygon. Follow it.

## File-format compatibility, undo/redo, responsiveness

- **Old files open, new field survives.** The trapezoid is a new optional field read leniently in `styk_eval::load`; a file without it evaluates exactly as today. The store keeps unknown fields, so a trapezoid written by a newer build stays intact through an older app's open/save round-trip (the "what the app cannot read survives" contract). A new edit command is a normal definition edit in the existing history; undo/redo go through the engine session's chronological history and restore the same records.
- **No full-document copy.** The edit journals only the changed segment records (sparse, like the existing `updateSegment`/`shape_patch` definition edits), not the whole figure or document.
- **Responsiveness on large scenes.** Evaluation is a pure function of the frame (no per-pose cache to grow), and the trapezoid adds one small per-segment computation. The draw list gains a polygon only for segments whose trapezoid is non-degenerate (start ≠ end width); the 64-byte `Prim` budget means each trapezoid is a `K_POLYLINE` + 4 points (or a compact new kind). Caches and scene budgets are unchanged; a dense scene's draw-list size grows only by the polygons actually distorted.

## Phased breakdown

### Phase 1 — definition-scoped trapezoid, static (recommended first step)

- **Data**: `_styk.trapezoid` `{ startWidth, endWidth }` on the segment definition; typed `Trapezoid` read in `styk_eval::load`/`doc.rs`; `None` when absent.
- **Evaluation**: in `styk-eval/src/geometry.rs`, a segment with a non-degenerate trapezoid builds a filled polygon (`K_POLYLINE`, four corners, `ITEM_SEG_BRUSH`) from its two end half-widths, reusing the `sticknodes.rs` `expand`/`Kind::Trapezoid` shape math; `styk-math` for angle/corner arithmetic.
- **Draw list**: reuse `K_POLYLINE` (no new primitive). Both renderers already draw filled polylines; no `prim.wgsl` change.
- **Editing**: a `setSegmentTrapezoid`-style command (or an `updateSegment` patch field) in `styk-edit`, listed in `src/engine/engine-commands.mjs`, writing only the changed definition records, tested on an owned editor with undo/redo.
- **Interface**: a Build/inspector control (end-width field next to thickness) that calls the command; reads the value through the read view.
- **Tests**:
  - Rust, `styk-eval` (`tests/`): the typed read of the field; the geometry of a straight and a curved trapezoid (corner positions) — and that removing the trapezoid returns the segment to its prior stroke byte-for-byte. New test file added to `tests/suite.rs`.
  - Rust renderers (`styk-render`, `styk-raster`): a trapezoid scene draws the same pixels on GPU and CPU (reuse the existing renderer-parity tests for a filled polygon).
  - Owned-editor test (`tests/support/owned-editor.mjs`): the command, undo, redo, shared-definition propagation to instances, refusal on invalid values.
  - A Rust test stating the `styk-math` result for a stored trapezoid angle/width.
- **New modules**: none (add rows to `engine/inventory.tsv` only for any new source module; Phase 1 should not need one). If a new `Trapezoid` typed view is its own module, add its row and run `node scripts/engine-inventory.mjs --render`.

### Phase 2 — animated trapezoid (per-pose / scalar channel)

- Make the trapezoid a per-pose property (like scale/rotation) with a scalar channel keyed over the native timeline, and a per-pose authored value in a pose record. This requires a new property in `styk_eval/src/channels/` (`Property::Trapezoid`), reading/writing keys, and a pose-source capture in `styk-edit`.
- Tests: channel fixtures (each fixture, the channel changes the result when removed — see `docs/engine/evaluation.md`), record-level frames in both forms, property-edit entries.

### Phase 3 — a dedicated trapezoid primitive (quality)

- Add a `K_TRAPEZOID`-style primitive in `styk-draw`, encode it in `styk_eval::drawlist`, draw it in `prim.wgsl` (`fs_stroke`-family entry points) and in `styk-raster/src/shade.rs`. Purpose: proper miter/cap corners at the two ends and exact CPU/GPU parity, instead of a tessellated polyline. Test the encoding and both renderers' output, as `AGENTS.md` requires for a new primitive.

### Phase 4 — optionally drive the 3D spatial taper

- If the owner wants the trapezoid to also narrow the 3D rig's meshes, feed its end widths into `SpatialShape`/`Bone::point` (`styk_eval/src/spatial.rs`). This ties the ordinary trapezoid to the existing spatial-shape path and is the natural end state of "3D perspective on nodes". Separate because it touches the 3D evaluation and its frozen `tests/spatial.rs` fixtures.

## Risks and open decisions for the owner

- **Joint continuity.** Per-segment end widths can leave a visible kink where two segments meet if their shared-edge widths disagree. Mitigate later with a per-joint edge model or miter/smooth joins. Decide whether Phase 1 accepts the kink.
- **Caps.** Round vs flat vs existing cap kind at a trapezoid's two ends. Recommend round, scaled per end.
- **Composition with existing shapes.** How a trapezoid interacts with a segment's existing primitive kinds (Line vs SquareLine vs Circle), its outline, and Stick Nodes' own trapezoid. Recommend: applies only to line/square-line stroke segments, ignored (or refused) elsewhere; Stick Nodes' own trapezoid keeps its path.
- **Composition with the 3D spatial pose.** Whether a trapezoid applies inside a perspective-projected figure, and whether it feeds `SpatialShape`. Keep Phase 1 to figures with no spatial pose and to `styk-edit` documents whose pose is non-spatial; refuse or ignore a trapezoid on a spatial figure until Phase 4.
- **Value bounds and reversal.** Reversing a segment must swap the two widths (the `top_ratio`/`reversed` handling in `sticknodes.rs`). Bounds (min > 0, max) and whether endWidth 0 is a wedge point.
- **Draw-list cost.** Phase 1's polyline is 4 points + record vs one capsule record. For a scene with many trapezoids this grows the draw list; a dedicated compact primitive (Phase 3) or culling that skips degenerate (start == end) trapezoids bounds it. Measure a dense scene before/after with `npm run perf -- run --label before/after --compare` if this becomes a hot path.
- **The interface text.** Any new inspector labels/strings go through the localization files; moving lines that hold interface text makes the message index stale (`npm run check`/`npm run locales:build`).
- **Engine inventory.** Add any new source module to `engine/inventory.tsv`.

## How this was checked (this task)

This document is a spec; it changes no code, so the engine build and test suite were not run for it. It is grounded in the current engine layout read from `docs/ARCHITECTURE.md`, `docs/engine/{README,evaluation,spatial,rendering,editing}.md`, `docs/engine/decisions/0016-v8-exact-math.md`, `docs/SCENE-EDITING.md`, `docs/DRAWING.md`, `AGENTS.md`, and the engine source: `styk-draw/src/lib.rs` (the `K_*` primitives and 64-byte `Prim`), `styk-eval/src/doc.rs` (`SpatialShape`), `styk-eval/src/spatial.rs` and `rig.rs` (the spatial width/taper), `styk-eval/src/sticknodes.rs` (the existing Stick Nodes trapezoid polygon), `styk-eval/src/geometry.rs` (segment items and `RawSegment`), `styk-eval/src/drawlist/mod.rs`, and `styk-edit/src/builder.rs` + `styk-edit/src/spatial_shape.rs` (the editing-command path).
