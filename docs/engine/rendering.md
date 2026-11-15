# Engine: rendering

How a draw list becomes pixels: the format (`engine/crates/styk-draw`), the GPU
renderer (`engine/crates/styk-render`), the CPU rasterizer
(`engine/crates/styk-raster`), the stage in the app (`src/engine/engine-stage.mjs`),
thumbnails, library previews and the camera monitor (`engine/crates/styk-wasm/src/views.rs`,
`preview.rs`, `src/engine/engine-thumbnails.mjs`, `engine-previews.mjs`) and export frames
(`engine/crates/styk-export`, `src/engine/engine-export.mjs`).

## The draw list (`styk-draw`)

One `Prim` record (64 bytes) per primitive, in world units, so a list is view
independent: pan and zoom change one uniform. Kinds (`K_*`) and flags (`F_*`)
are documented on their constants. Isolation `Group`s (translucent figures,
outlines, onion skins) draw into layers composited by a `K_COMPOSITE` record
at their place in the parent's painter order; group ids are given depth first.
A group whose artwork is filtered has a raster **layer** (`Group::layer` into
`DrawList::layers`, an `EffectLayer`): the rectangles the editor filters on and
the effect stack, opaque to the format ([vfx.md](vfx.md#rendering)). Top-level
artwork holding 3D faces or text has one too, without effects (`LayerKind::Raster`):
the editor draws it from a raster of its own ([Text](#text)). 3D faces are **depth runs**: a
`K_DEPTH_RESET`, then `K_TRI` records with `F_DEPTH` and their corner depths, depth
tested against each other and placed as a whole in painter order
([spatial.md](spatial.md#drawing)).
Paint records live in `DrawList::paints`; `sample_paint` is the reference
evaluation every renderer reproduces. The same table holds rows that are not paints: a drawing tile's parent, a
face's rectangle, a generated effect's draw and a block palette (`Prim::paint_record` says which records name a paint).
A picture **face** (`F_FACE` on a `K_IMAGE`: a side of a box part, [BLOCKS.md](../BLOCKS.md)) draws one rectangle
of its picture over any parallelogram (`u` and `v` are free vectors). Its `c` still names the whole picture, so the
picture table, residency, the soft copies and the CPU's atlas key are the picture's as for any image; its `paint`
names a row `[u0, v0, u1, v1]`, the rectangle in the picture's texels (`face_rect` gives its atlas rectangle), shared
within a list, a reversed pair mirroring it. Two faces that meet are written so the corners they share are the same
`f32` points in both records (`(o + s·u) + t·v`, the order both renderers place a corner in). A face's colour multiplies its
picture channel by channel, as a chunk of blocks' colour does: a box part's faces are white, and a piece of a broken block
([BLOCKS.md](../BLOCKS.md#breaking-placing-and-drops)) takes its layer's shade and its block's tint (`styk-raster/tests/gpu_parity.rs`
holds both renderers to the same pixels).
Generated effects are `K_PARTICLE` records
(one per particle, in the shape bits of its kind, in its draw's local units) and
`K_BEAM` records; each points at its draw's rows in `paints` (its transform to the
world and its constants) and says how much of it is light (it blends premultiplied,
with less alpha than colour), and `DrawList::materials` names the noise materials it samples
([vfx.md](vfx.md#generated-effects-on-screen)). An object that is one solid glyph
is a `K_GLYPH` record drawn from a mask of the glyph, followed by the glyph's own
triangles flagged `F_GLYPH_VECTOR`; `DrawList::glyphs` holds each record's
`GlyphMask` and triangles ([Text](#text)). A chunk of a block layer ([BLOCKS.md](../BLOCKS.md)) is one `K_BLOCKS`
record: 64 by 64 cells, its cell array in `DrawList::blocks` (shared with the document, never copied), its blocks in
palette rows of `paints` ([Blocks](#blocks)).

## GPU (`styk-render`)

| Module | Holds |
| --- | --- |
| `pipeline.rs` | the one WGSL shader (`prim.wgsl`) for every kind and its pipelines, bind layouts ([D8](decisions/0008-renderer-without-storage-buffers.md)) |
| `shading.rs` | which of the shader's fragment entry points draws each run of primitives on a software rasterizer ([Without a graphics card](#without-a-graphics-card), [D20](decisions/0020-software-rasterizer-shading-runs.md)) |
| `frame.rs` | one frame: isolation layer passes by round and depth, each depth's effect stacks after its passes, then the frame pass (MSAA ×4, resolved once) |
| `isolation.rs` | the layer atlas (8 pages of at least the frame's size, grown for larger effect layers, two for depth parity) and `plan_rounds`: layers that do not fit render in full-resolution rounds, the frame drawn between rounds |
| `images.rs`, `pictures.rs` | the sprite atlas (texture array of 4,096² pages laid out by `styk_eval::assets`: shelves, and the free space an earlier page left before a new page opens), uploads of decoded images (in bands of rows) and drawing tiles; the table that maps a layout page to its layer for drawing cel tiles, and the picture table (a hash table of which pictures are in the sprite texture, in which layer) with the soft atlas (a texel to 8 of the page's, 20 MiB for 116 large pictures) that a picture not in it is drawn from: a renderer holding the whole layout has every picture in, the stage's, for a document with more pages than it keeps, does not ([memory.md](memory.md#pages-kept-against-a-budget-soft-copies-in-their-place)) |
| `resources.rs` | GPU record layouts, lookup tables in float textures, buffers, and `warm_texture` ([Uploads](#uploads)) |
| `present.rs` | copy into the host's surface, read-back |
| `view.rs` | world → output transform, artboard |
| `effects/` | effect layers ([vfx.md](vfx.md#rendering)): `plan.rs` places each group for the view (density, crop, composite), `mod.rs` writes its group record, `recipe.rs` records an effect stack as passes over images, `executor.rs` runs them on pooled textures with a pipeline per operation, made from its family's small shader (`shaders/`) the first time a frame needs it |
| `materials.rs` | the noise materials of generated effects: a placeholder texel until a list names one, then one two-channel texture (density, light) of 1,024 texels square with its reduced levels (2.7 MB), filled as the engine's workers finish them, sampled trilinearly |
| `glyphs.rs`, `glyph.wgsl` | the masks of lone glyphs ([Text](#text)): each glyph filled once per mask size into an atlas of one-channel pages kept across frames (at most 64 MiB), and the per-frame table that tells each `K_GLYPH` record where its mask is |
| `blocks.rs` | the cells of block layers' chunks ([Blocks](#blocks)): an integer texture kept across frames by the cell array's identity (at most 4,096 chunks, 32.5 MiB), uploaded for the chunks a frame draws, and the frame's table of their slots |

Drawing cels: every display level's tiles are in the list; the vertex shader
keeps the level `floor(-log2(pixels per cel pixel))` (0–8), using exact comparisons
of the selected tile's pixel density with 0.5 and 1 rather than the GPU's approximate
logarithm at powers of two. The fragment shader premultiplies straight-alpha texels
before filtering across tile borders; each 64×64 tile has two real neighbour texels
on every side (a 68×68 atlas slot), and halo tiles fade past the last occupied tile.
The frame, plain groups on it and camera image use bilinear filtering, as the
editor's GPU drawing display does.

In entry, nested and raster layers, including plain groups inside them, the editor
paints cels with Canvas 2D's `high` smoothing. `effects::plan::Placement::canvas`
marks that sampling rule for both renderers. At exactly 1×, including fractional
translations, it is bilinear; above 1× it is separable Mitchell-Netravali (B=C=1/3,
16 premultiplied taps, colour clamped to its alpha before opacity and blending).
When shrinking, the residual level of detail past 0.5 blends up to half of the
parent reduction into the tile's bilinear sample. An `F_DRAWING` primitive's `paint`
names the parent slot and quadrant in one lookup row; negative tile coordinates use
Euclidean division. A tile on a page the sprite texture has no layer for draws
nothing, and a parent on such a page is not blended in, on the GPU as on the CPU
(`styk-raster` holds no tile of that page): WGSL leaves `textureLoad` with layer -1
to the implementation, and one that clamps it to layer 0 would draw another page's
tiles in its place (`tests/sprite_pages.rs`). The decoder publishes all levels together and the upload queue
takes higher levels first, so a child never samples an unuploaded parent. Crisp
edges keep nearest sampling, and onion tint uses the filtered coverage.

Effect rectangles follow the drawing's tight ink bounds, as `objectBounds` does,
rather than its whole tile coverage. The loader reads the published rectangle;
the existing PNG worker derives authoritative alpha bounds while it already holds
the level-0 pixels. Each immutable `DrawingTiles` retains only that rectangle in
`decoded_bounds`; empty decoded ink keeps the published fallback. `decoded_bounds` and `tile_ink` are shared by every view made from one tile payload
(`Loader` hands them out with the payload's tiles), so the correction survives any edit that leaves the pixels alone, and a decode that finishes for an
earlier revision resolves them for the revision in front. A changed rectangle invalidates cached
effect lists and requeues requested ticks; a cache epoch rejects earlier workers
and inline preparations. Export preparation holds at most `AHEAD` requests until
its image preload finishes, without waiting on a thread. Cancellation drops those
requests and rejects any earlier completion. Translation follows actual gradient
references once, leaving parent-atlas and generator rows unchanged.

Public crate changes for consumers moving their pin: `DrawingTiles` adds `bounds`,
`decoded_bounds` and `artwork_bounds()`; `Placement` adds `canvas`;
`styk_eval::drawing::BORDER` is 2, so decoded drawing slots are 68×68 instead of
66×66 (6.2% more slot bytes). Sprites retain their one-texel gutter, primitive
records remain 64 bytes, and these changes have no browser-only dependencies.

Verified in Electron on ANGLE/Vulkan at 1440×900, with D13 unchanged: the editor-built
`drawing-cels` document passes fitted, 0.3×, 2× and 3× views (mean beyond two levels
0.0004–0.0049, no solid differences). The five previously failing private-scene
ticks 46 and 61–64 all pass (mean 0.0002–0.0441, maximum 22, no differences above
32). The old whole-tile effect bounds were confirmed by a failing regression before
the correction. Headless web captures are now held until real cel decoding and
preview jobs finish, but the same synthetic document still fails against the
software Canvas fallback at all four views (mean 0.3473–1.3455; up to four solid
differences). Native CPU/GPU comparisons pass all 132 private frame-start thumbnails
and the synthetic document's three thumbnails plus smooth export (mean at most 0.0004,
max 3). Its crisp export still fails exactly as on the pre-change CLI (mean 0.2999,
max 222, no solid pixels). Private web captures timed out twice in animation-frame
settling with tracked resources ready; they remain unverified. These remain open
backend-parity gaps. The final diagnostic timing attempt ran at load 10.27–12.77 and
was too variable to support a cost claim; the idle engine-1 matrix is pending.

The later destination-grid correction passes those same four software-web stage views
on the final main build: mean 0.0682–0.1261, zero solid differences. Default Electron GPU
passes all four views and its engine RGBA output is byte-identical to the retained
original captures; all four software-web legacy captures are also byte-identical.
The draw-list entry marks exactly one published drawing image before tile expansion.
`DrawingGrid::Destination` uses the existing nested placement/filter owner for direct
software edit frames and thumbnails, including a single drawing
inside a movieclip with child/outer effects. Multiple children and ordinary onion
entries retain their existing policy. `DrawingGrid::World` remains the portable default
for prepared playback and ordinary GPU rendering. The private monitor request carries
this policy beside the same captured `MonitorFrame`; it does not rebuild a snapshot.

Final main acceptance additionally passes the real dense single-child movieclip and
the serialized child-Blur/outer-Tint fixture (mean 0.0682 and 0.001352 respectively,
zero solids). Shared-type validation passes 632 native tests and 31 focused JavaScript
tests; both new editor-built fixtures matched when recorded. Eligibility and plan
regressions expose the relevant actual source mutations. The shipping engine is
9,584 KiB (`79ce084e8d9d`); no cost comparison is certified by these loaded runs.

Auxiliary software-WebGL onion views at 320×192 still fail (mean 0.288346), as does
the 278×139 edit monitor (0.714171). An actual empty-background editor monitor
independently reproduces 278 fractional-border pixels (mean 0.352518): Canvas applies
the rectangular clip before background painting, whereas the engine draws one edge.
Native CPU World and Destination outputs are byte-identical to each other and captured
WebGL for that empty scene. This isolates a separate clip/paint owner issue; removing
those border pixels alone would leave the full cel monitor above D13. CPU diagnostics
are not substituted for browser acceptance. Private web and crisp export remain open.

Mobile pin additions: `LayerKind::Entry.single_drawing: bool` in `styk-draw`;
`DrawingGrid::{World, Destination}` and `effects::plan::plan_with_grid` in `styk-render`;
`Renderer::set_drawing_grid` and `Raster::set_drawing_grid` (the latter reuses that same
portable enum). Update exhaustive entry construction. Primitive records remain 64
bytes and no shader/sampler format changed. `Stage::set_canvas_drawing` and the private
monitor wrapper are confined to `styk-wasm`; native callers keep the world-grid default.

Regression coverage lives in the eval and engine `tests/drawing_bounds.rs`, the eval
drawing/translation tests, and `styk-raster/tests/drawing_sampling.rs` (24 CPU/GPU
sampling cases). Bounds tests include late shared-cel decoding, stale same-tick
completions, cancellation and the export queue limit.

Picture faces (`F_FACE`): `shade_image` reads the face's row and samples inside it exactly as a whole picture is
sampled inside its own rectangle: the nearest texel, clamped half a texel inside the rectangle (whichever way round
its pair is), never smoothed (`F_SMOOTH` is ignored), times the colour's alpha (with `F_TINT`, an onion skin's
coverage in the tint, as for any picture). The picture is still found in the picture table by `c`; where it is not
in the sprite texture, the soft copy is sampled inside the face's rectangle, so it shows the face's part of the
picture (`tests/sprite_pages.rs`). A face's row is not a paint, so faces stay in the pictures' run on a software
rasterizer (`fs_image`, [D20](decisions/0020-software-rasterizer-shading-runs.md); `tests/shading.rs` draws them
with the runs on and off). What a face costs against a whole picture: the same 64-byte record and one 16-byte row
per distinct face rectangle in the list (shared by every record that draws it); in the shader one read of the paint
table, a multiply-add and a minimum and maximum per fragment, behind a branch (a software rasterizer, which runs
both sides of a branch, pays the read for every picture's fragment). Isolated groups, onion skins and layers drawn on
a raster of their own draw a face as the image record it is (`styk-raster/tests/gpu_parity.rs` draws one in each).

Faces that meet: neither renderer covers a picture's quad by distance. Both cover it by its samples with the top-left
rule (the GPU's rasterizer, `styk-raster`'s `coverage.rs`), and each fragment takes the texel under the pixel's centre,
clamped inside its own face. So two faces whose shared corners are the same `f32` points cover every sample of
their edge exactly once, and each sample takes its own face's edge texel: no gap, no line of a neighbouring texel,
and nothing drawn twice. Extending the face drawn first a quarter texel under the next (the first idea) was rejected:
it draws the edge twice, a darker line on a translucent face, and shows the first face's edge texel through a
transparent texel of the next (a skin's second layer). `styk-raster/tests/gpu_parity.rs` draws a box of three faces
from a picture whose texels outside the faces are another colour, a skewed, a squeezed, a mirrored and an upside-down
face, in 60 views (five zooms from 0.6 to 11, upright, turned and mirrored, four fractional offsets), with smooth and
crisp edges, on the CPU and on every adapter of the machine (on the development machine an RTX 4070 SUPER through
Vulkan, Direct3D 12 (listed twice) and GL, and WARP): every pixel inside the box is opaque and free of that colour, every pixel inside one face is
the texel under its centre, and the CPU's frames match the GPU's by D13. Corners each rounded from `f64` on their own
(not shared) left no gap either in 7,200 frames drawn while deciding this (the CPU, Vulkan and Direct3D 12, forty
positions of the box); sharing them makes it certain rather than likely.

Depth runs: a list with faces gets a multisampled `depth24plus` buffer per pass
and two variants of the one shader's pipeline (painter order writing depth; faces
tested `less-equal`), switched where faces begin and end; the vertex shader maps a
corner's depth to its window depth with the editor's expression.

Generated effects: runs of `K_PARTICLE` and `K_BEAM` records draw with their own
entry points (`vs_particle`, `fs_particle`) and pipeline, which the stage creates when
it is made (`Renderer::prepare_effects`: its compile would otherwise hold the first
frame with a particle for up to a second on Direct3D) and other renderers with their
first list that has one. The vertex shader
expands a record in its draw's local units and places it by the draw's transform; the
fragment shader measures its shape as a distance or samples its material, erodes it,
and outputs premultiplied colour with alpha reduced by its share of light
([vfx.md](vfx.md#generated-effects)).

Lone glyphs: before the passes, `GlyphMasks::prepare` lays out each `K_GLYPH`
record's mask for the view's raster density and writes the glyph table (three
texels per record: the texel axes in the world, the origin and mask size, the
mask's place in the atlas); a mask no frame has filled yet is filled then, in the
same command buffer, so no frame waits for one. The vertex shader places the
record's quad from the table and collapses its `F_GLYPH_VECTOR` triangles, or the
other way round where the view gives it no mask; the fragment shader samples the
mask bilinearly, clamped to its own texels, times the record's colour and opacity.

Invariants: no per-frame allocation in steady state; the no-effect path draws
one pass per depth and round and creates no effect resource; a list without 3D
faces creates no depth buffer and a list without generated effects no generated-effects
pipeline, and either draws one instanced draw per pass (on a software rasterizer, one per run
of primitives a simpler fragment shader holds, at most 64 runs besides the background's:
[Without a graphics card](#without-a-graphics-card)); the material atlas is a
placeholder texel until a list names a material, and the glyph atlas until a list has a
lone glyph, and the cells of blocks are their table alone (16 KiB) until a frame draws a chunk; glyph masks are filled
only when first needed; WebGL2 limits (no storage buffers, one sampler
per texture, array textures of at least two layers, [D11](decisions/0011-array-textures-two-layers.md)).

### Uploads

Every texture the renderer writes with `Queue::write_texture` (the sprite atlas and its soft copy, the picture table, the particle
material atlas, and every lookup table: the paint, group, polyline point and glyph tables and the sprite texture's page map, when they
are made and when they grow, all in `resources::Table::allocate`) is **warmed** when it is made: `resources::warm_texture` writes one zero
texel to every layer and mip level of it, not waited for. The texels were zero already; the write is what makes the browser initialize
the texture before the first large write into it. The page map matters most: it is written only when the layout changes, so a first
write the browser lost would have sent every drawing tile to the wrong layer until the next change.

Why: in a browser, `writeTexture` into a texture nothing has used yet is unreliable. Measured 2026-11-01 (Electron 39.8.10, Chromium
142.0.7444.265, Windows 11, RTX 4070 SUPER), by the engine and by a page with no engine
(`scripts/probe-webgpu-shared-writes.mjs`: a worker writes 116 pictures of 802×452 noise into a new 4096×4096×3 texture with `writeTexture`,
reads them back and compares, 12 times a condition):

| Source of the bytes | Pictures wrong | Trials with one | Which picture |
| --- | ---: | ---: | --- |
| an ordinary `ArrayBuffer` | 4 and 2 of 1,392 | 4 and 2 of 12 | the first written |
| an ordinary `ArrayBuffer`, overwritten with 0xAA right after each call | 2 of 1,392 (one run) | 2 of 12 | the first written |
| a `SharedArrayBuffer` (the engine's memory is one) | 1 and 5 of 1,392 | 1 and 5 of 12 | the first written |
| a `SharedArrayBuffer`, overwritten with 0xAA right after each call | 13 and 12 | 12 and 11 of 12 | the first written |
| a `SharedArrayBuffer`, three other threads writing beside it | 7 and 9 | 7 and 7 of 12 | the first written |
| either, after one zero texel was written to each layer first (waited for, or not) | 0 of 4,176 | 0 of 36 | |
| either, copied from a buffer made mapped (`copyBufferToTexture`) | 0 of 2,784 | 0 of 24 | |

(Two runs of the probe, in order, where two numbers are given; the warmed and copied conditions ran in the second.) So the fault is the
browser's, not a race in the engine's code: it shows with an ordinary `ArrayBuffer` in a page that has no engine. The first write into a
new texture is sometimes lost (the picture then reads back wrong in every row), and from shared memory the browser reads the bytes after
the call has returned (the 0xAA reached the texture in 11 or 12 of 12 trials), on that path only: the pictures written after the first
were right. Native adapters (wgpu on this GPU) never lost a write. In the engine it showed as one picture of the
sprite atlas, whichever was uploaded first (tdd2's 116 pictures, 1.4 MB each, uploaded as the decoders finish), wrong in about two exports of
five, so the same export twice gave frames that differed, in the worst case by a frame of garbage streaks the size of the picture. The
draw list was identical in every run (hashed per frame), and the CPU rasterizer gave the same bytes in every run.

What did not help: banding a write into 4 MiB pieces, and keeping the source memory alive after the call. What did: warming (chosen: it
costs a texel a layer once, where the texture is made, and no write after it differs from before), and copying every large write from a
staging buffer the renderer fills itself (`copyBufferToBuffer` / `copyBufferToTexture`; it cost a buffer, a copy and a submit on the draw
thread for each, and bytes held in the GPU process until the queue finished them, so it was dropped). Whether the fault is Chromium's or
Dawn's lazy initialization of textures is not known: the probe is the reproduction to report.

`scripts/smoke-export-determinism.mjs` (the desktop app on a real GPU, also with `STYK_BUNDLE_DIR` or `--packaged`) exports 64 pictures
of noise, one to a frame, 14 times and fails when a frame differs between runs: without the warming 9 frames differed in 14 runs, with it,
none; `--file <document> --first N --last M` does the same for a document of yours (tdd2 ticks 120–190: the frames of garbage went with the
warming in 32 runs). `cargo test -p styk-render` checks what warming writes and that pictures land row for row in their atlas
places; neither can show the browser's fault, which native adapters do not have.

What remains: the engine's other writes (the draw list's primitives and tables, uniforms) are plain `Queue::write_buffer` / `write_texture`
into resources that already hold data or were warmed (a buffer written 280 frames in a row, read back, equalled the draw list every time), and a
tdd2 export still differs by one level in a few pixels of about one render in 25 of the particle frames, ticks 183–188 (the
same output as before the warming; native wgpu gave the same bytes in 3,200 renders; `styk export <file> <ticks> <out> --verify N`).

**Clip position and backends.** The vertex stage's clip position is written as a division followed by a doubling
(`clip_pos`, `tests/clip_position.rs`): the DX12 compiler folded `t / size * 2` into a reciprocal product, which moved the edges of
thin triangles by a sample against Vulkan and Chromium's WebGPU. The test draws thousands of thin triangles on Direct3D 12 (FXC)
and on Vulkan and requires equal frames. Native hosts take Direct3D 12 with FXC first on Windows and fall back to the other
backends (`styk_render::native_gpu`). What is left against Chromium's frames, and how it was measured: `docs/native/frame-parity.md`.

### Without a graphics card

Where there is no usable graphics card Chromium draws WebGL2 on the processor with SwiftShader, which runs a quad of
fragments through both sides of every branch of a shader with the lanes masked: each pixel pays for the code of every kind
the fragment function holds, whatever the primitive drawn. Through the one general function the document's background (one
rectangle over the frame) cost 61 of a 78 ms frame on the small scene, and an early return for its kind gained nothing.

So `prim.wgsl` has fragment entry points over the same functions, each holding fewer kinds: `fs_flat` (triangles and the
view's fill in their own colour), `fs_stroke` (those and segments, discs and rings: what stick figures are drawn with),
`fs_vector` (those and the other shapes covered by distance: boxes, arcs, polylines), `fs_image` (pictures and drawing
tiles), `fs_composite` (isolated groups' layers composited into their parents: translucent figures, onion skins, effects),
`fs_blocks` (chunks of block layers) and `fs_main` (every kind). Each simpler one has a `_plain` form for an upright view with the native painter, the stage's,
which leaves out the turned artboard's clip and the Canvas painter's masks: both are off there, but a software rasterizer
ran their code for every fragment all the same. The vertex stage is split the same way (`vs_flat`, `vs_stroke`,
`vs_vector`, `vs_image`, `vs_composite` beside `vs_main`, over shared corner functions): with every primitive off screen
the 3,200-segment scene still took 41 of its 60 ms a frame, a third of the frame running every kind's vertex code. On a software rasterizer (`wgpu::DeviceType::Cpu`, which wgpu reports for
SwiftShader and llvmpipe from the WebGL renderer string, and for lavapipe and WARP) a pass draws each run of primitives with
the simplest one that holds every kind in it (`shading.rs`): a paint record (a gradient), a face of a depth run, an additive
record, lone glyphs, the background picture and generated effects take `fs_main`, and so does a run that mixes the kinds of
two simpler ones (a picture and a segment). The root's background is a run of its own; the other runs of a
list are at most 64, the shortest drawn with the shader their neighbours need when a list's kinds alternate. The runs are
worked out when a list is set (`Renderer::derive`), again where a list drawn over the one before changes a primitive's
shader, and shared with each frame without a copy. Each simpler pipeline is made with the first frame that draws with it.

On a graphics card every primitive draws with `fs_main`, one draw a pass, as before: the general function is as fast
there, and one shader keeps a frame the same whatever compiler builds it (on Direct3D 12 with FXC one pixel of the Canvas
painter moved by one level between the two shaders). `Renderer::set_shading_runs` overrides the device's choice; in the
app the developer tools' live parameter `stage.shadingRuns` does (1 on, 0 off, -1 the device's choice), and the stage's
stats say which is in use (`shadingRuns`). Decision: [D20](decisions/0020-software-rasterizer-shading-runs.md).

`tests/shading.rs` draws every vector kind over opaque, translucent and no backgrounds and six repository documents (gradients,
text, isolated groups with effects, 3D faces, generated effects, a drawing cel) in six
views (fitted, the canvas smaller than the view, partly off screen, through the camera, turned and mirrored, the Canvas
painter), smooth and crisp, with the runs on and off, and requires the same bytes on each software rasterizer and on a
graphics card's Vulkan; a second test changes a primitive's kind in a list drawn over the one before.

Measured 2026-11-13 in the desktop app without a graphics card (`--disable-gpu`, SwiftShader; the machine 87–100% busy with
other work, so read the ratios), playing three seconds in one launch with `stage.shadingRuns` 0 and then the device's
choice, frame time seen: the small scene (240 segments) 109 → 24 ms, the busy one (3,200) 165 → 48 ms, with a moving
camera 139 → 39 ms, translucent filled shapes 241 → 71 ms, labels 294 → 124 ms, pictures on the limbs 173 → 107 ms; the
effects scene stays over a second (its filter passes were the cost; the filters have been rebuilt since: [vfx.md](vfx.md#the-filter-core)). The stage's picture was the same
with the runs on and off in all 28 views compared (seven scenes, four views, device pixels of the composited page). What
was measured on the way: on the busy scene the segments' draw was 40 of 71 ms, of which a constant-colour fragment shader
saved 10 and sending every vertex off screen showed the vertex shader at about a third of the frame; turning
multisampling off changed nothing measurable.

### The stage on the processor

Even with the narrower shaders a busy scene stayed at 36 to 52 ms a frame on SwiftShader, and the interface thread spent
most of that inside the browser's own rendering step, waiting: with software compositing a WebGL canvas is read back
into a bitmap for the compositor every frame, and the page's thread is held until SwiftShader has rasterized it. So on a
stage whose device is a software rasterizer (the same detection, `Renderer::shading_runs`) and whose engine has worker
threads, the stage's frames are drawn by the CPU rasterizer on the engine's workers instead, and shown from a bitmap
([D21](decisions/0021-processor-stage.md)):

- **Every draw goes through the stage as before.** `Stage::draw` takes the same list, view, pictures, live cels and
  orientation for an edit frame, a prepared playback or scrub frame, onion skins, the camera view, effects, pictures and
  drawing cels; only its last step changes: with `Stage::set_processor` on it asks `styk_engine::stage_raster` for the
  frame instead of drawing it on the device, and returns true (asked). A frame the stage cannot draw yet is a condition of
  the frame as before ([Every document](#every-document)), never an empty picture.
- **The frame is drawn in bands on the workers** (`styk_engine::stage_raster`): a job readies what the frame needs (the
  decoded pictures the stage took from the engine for its atlas, shared, not copied, but not their soft copies, which are
  the device's placeholders and have no place on the CPU; any picture the frame samples that is not held, decoded there from
  the document; the live cels' slots; the lone glyphs' masks, `Raster::bands`), then queues a
  task per band of 64 rows. Each band is the same view moved up by its first row (`styk_raster::Bands::render`, as an
  export's tiles are drawn), each layer cropped to the band, and writes its rows, straight RGBA, into the frame's buffer.
- **The page shows the newest finished frame** (`src/engine/engine-stage-processor.mjs`): it copies the frame out of the
  engine's memory into an `ImageData` and puts it on a 2D canvas laid over the scene canvas (`putImageData`: shown with the
  next frame. Through `createImageBitmap` and `transferFromImageBitmap` each frame reached its canvas 1.5 to 1.8 ms later at
  the median, up to 3.3 ms at the 95th percentile, and the interface thread did a little more a frame: 6.3 against 4.9 ms
  dragging a joint on the busy scene). It looks when the engine's progress counter moves (`whenProgress`, D7); the picture on show stays
  meanwhile. One frame is drawn at a time; a newer request replaces the one waiting for it (a gesture never piles up
  frames), and a frame let go of (the stage freed, the processor switched off) ends between its primitives.
- **What a picture shown later means for the measurements.** The draw's span (`stage draw`, `stage draw prepared`) is the
  interface's part and says `drawn: 'asked'`; the picture has a span of its own from the draw that asked for it to its
  showing (`stage picture`, `stage picture prepared`). The capture's `shown` series, playback's delivered frames and the
  developer tools' `settle` count pictures shown; gestures are judged on the pictures too (`picture.felt`,
  `picture.input.p95`, [PERFORMANCE.md](../PERFORMANCE.md#metrics-and-grades)).
- **What does not change.** The device and its renderer stay: the stage keeps uploading pictures and live cels to it, so
  `pictures_pending`, residency and the soft copies work as before and the device draws again at once when the processor is
  switched off. The camera monitor and thumbnails on a WebGL2 stage were drawn on the CPU in their workers already.
  Picking was always the CPU rasterizer's. The quality ladder's edge sampling (`set_multisampled`) does not apply: the
  processor always draws four samples a pixel.
- **The fallback is the device.** Without engine threads (a page that is not cross-origin isolated) the processor is not
  used, because its tasks would run on the interface thread; when a frame's job cannot hold a picture it samples (the
  memory is full), or the page reports an engine thread lost (a trap: a job or band it was running never ends, and a lock it
  held stays held), the stage switches to the device for good (`Stage::processor_failed`) and says so in the console. For
  the same reason one job at a time uses the pictures and the CPU renderer, a frame's or one taking pictures in without a
  frame, and none waits for their lock ([threading.md](threading.md#when-an-engine-thread-traps)). The
  live parameter `stage.processor` (developer tools: 1 on, 0 off, -1 the device's choice) switches between the two so they
  can be compared in the app; the stage's stats report the processor's frame (`engine.processor`: its time from request to
  last band, its work, its bands and buffers).

Bounded: at most three frame buffers of the canvas's size (the one being drawn, one finished and not yet shown, one kept
for the next frame), the page's one `ImageData` and the canvas's own backing; the pictures the job holds stay within
`styk_raster::Images`' budget (a sixteenth of the memory), least recently used first out, except the live cels' slots,
which nothing could decode again: they count against the budget and go only when the live pages move; all of it is let
go of with the stage, on a worker ([memory.md](memory.md#what-is-bounded-now)).

The pictures are the CPU rasterizer's ([CPU](#cpu-styk-raster)), held to the GPU renderer's by D13 for exports already.
The stage adds paint contexts of its own; each is covered: the canvas background drawn directly and the view's fill
(`K_FILL_VIEW` on the root), the artboard's edge and clip, device-pixel ratio, pan and zoom (the view matrix), the
destination drawing grid of edit frames (`set_drawing_grid`), the scene camera, and the turned or mirrored Draw view,
which the CPU rasterizer follows as the GPU does (`Raster::set_orientation`: the artboard's quad, its fills and the
root's per-pixel clip; `styk-raster/tests/bands.rs` against the GPU renderer: 0 solid pixels, mean at most 0.004).
`styk-raster/tests/bands.rs` draws seven repository documents in bands of several heights against the whole frame (at
most one level on a few edge pixels, where a band's moved view rounds a vertex differently in single precision);
`styk-engine/tests/stage_raster.rs` draws them on real worker threads against the whole frame, and checks the queue, the
buffers and the live cels' slots.

Measured 2026-11-13 in the desktop app (`npm run perf`, the busy scene of 3,200 segments a frame unless said; before: the
WebGL2 stage of `perf/speed`, after: this; the machine's other load 6 to 15% for these pairs), the frame time seen and, after,
the picture's own (`picture.felt`, input to picture at the 95th percentile):

| Without a graphics card | Before | After |
| --- | --- | --- |
| Playing, delivered | 88.2% | 100% |
| Step, key press to picture (p95) | 45 ms (poor) | 13.6 ms |
| Scrub, the picture behind the pointer (p95) | 84.5 ms | 26.4 ms |
| Pan, frame / picture | 41.2 ms | 7.1 / 8.9 ms |
| Zoom, input to frame / picture | 96.5 ms | 27.1 / 24.8 ms (picture seen 17.8 ms: fair) |
| Drag a joint, frame / input to picture | 36.0 / 63.6 ms | 7.2 / 12.8 ms |
| Move many, inspector drag | 41 to 43 ms frames | 7 to 9 ms frames, pictures within 15 ms |
| The small scene (240 segments) | fair to poor | every core scenario good |
| Pictures on the limbs, playing / step | 40.8% / 93.5 ms | 100% / 13.9 ms |
| Effects on every figure, playing / step | 4.1% / 1,184 ms | 100% / 59.9 ms |
| A brush stroke, busy scene | 39.4 ms frames (poor) | 11.2 ms, picture within 24 ms |

The browser's own rendering step on the interface thread fell from 33 to about 2 ms a frame (dragging a joint), the page's
copy and `putImageData` of a frame take about 0.5 ms, and the engine's workers spend a few milliseconds a frame between them.
On a graphics card (`gpu`, `webgl`) nothing changed: the processor is never used there and every scenario stayed within
its noise. The start without a graphics card is no slower (1,057 ms, 1,020 to 1,124, against 1,487 before on a busier machine).

The old-laptop environment (`low-end`: the page and its two engine threads four times slower) gains less and loses in places:
playing 99.7% (99.4% with the device in the same build), moving a figure or many and stepping become fair (from poor), and
the frame time of every gesture falls, but a zoom's pictures stand still 37 ms (poor, against a fair 26.6 ms frame with the
device), a step's picture comes within 92 ms (the device's frame within 132 ms but its seek within 76) and the scrub trails by
111 ms (98). Two things limit it: the interface thread's own work, about 50 ms a frame in an inspector drag whichever draws (31
of them the browser's style, layout and paint of the interface), and the picture's way through two slowed threads (25 to 34
ms from request to showing for the small scene, a few of them drawing). The environment cannot slow the graphics process, so
there SwiftShader keeps the machine's full speed while the processor renderer runs slowed: on a real slow computer, where
SwiftShader is slowed too, the processor stage gains more than this says.

## Blocks

A block layer ([BLOCKS.md](../BLOCKS.md), [blocks.md](blocks.md)) is drawn as one `K_BLOCKS` record a chunk of 64 by 64
cells that is not empty, in its carrier's place (the encoder, `styk-eval/src/drawlist/blocks.rs`: [blocks.md](blocks.md#drawn)).
What a record names (styk-draw `K_BLOCKS`, `Blocks`):

- **Where.** The world's corner `o`, its edges of one chunk `u` (along a row of cells) and `v` (down a column), any
  parallelogram (a layer's or a movieclip's transform), and the chunk's place in chunks `(cx, cy)`. A corner `(s, t)` is
  `(o + (cx + s)·u) + (cy + t)·v` in `f32` in both renderers (`Blocks::corner`), so a corner several chunks share is the
  same arithmetic on the same numbers in each: chunks meet exactly under any transform. (Writing a chunk's corner from
  its neighbour's, the rule faces follow, cannot do this for a grid: the corner four chunks share would be summed in four
  orders.)
- **What.** The chunk's index in `DrawList::blocks`: an array of 4,096 `u16` (0 empty, otherwise a palette index plus
  one) that the list shares with the document's typed view (`BlockCells`, any `Arc` of an owner of `[u16]`), at most
  4,096 a list (`BLOCK_LIST_CHUNKS`, each chunk once however many records draw it). The palette: `paint` names its first
  row in `paints`, three rows a block (`BlockRow`): `[page, x, y, side]` (where the block's picture starts in the atlas,
  which finds it in the picture table, and the side of a frame), its mean colour premultiplied, and `[tint, frame row]`
  (a colour map's tint, and where the current frame starts: an animated block advances by its rows, so a list at another
  tick shares every cell array). `b.w` holds the palette's size.
- **How.** `c.x`: the cell size in target pixels, along the chunk's shorter edge, under which cells draw their blocks'
  mean colours (`BLOCK_MEAN_BELOW`, 2); `color`: a multiply (a layer's darken and tint) and the opacity; `F_TINT` an
  onion skin's coverage in that colour.

Each pixel the chunk covers takes, at its centre, its place in the chunk, then the cell there, the block's rows, and the
texel of the block's frame there, read exactly (`textureLoad`, no filter), clamped inside the chunk, the cell and the
frame: no seam between cells at any zoom, offset or turn, an empty cell (or a value past the palette) draws nothing, and
a block whose picture is not in the sprite texture draws its mean colour, not nothing (`tests/sprite_pages.rs`). The
place is moved by a 256th of a target pixel along both edges first (`BLOCK_TIE`, `Blocks::tie`): a world on whole units
at a whole zoom puts pixel centres exactly on texel edges, and there a graphics card (which interpolates the place from
corners snapped to a 256th of a pixel), WARP (from the corners as placed) and the CPU took different texels (D13 failed
in the views of zoom 0.6, 1 and 1.7 at whole offsets until it was added).

**On the GPU** (`blocks.rs`). The cells live in one `R16Uint` array texture of 512-texel layers, 64 slots of 64 by 64 a
layer, kept across frames by the cell array's allocation (the renderer holds the handle, so the address stays the
chunk's). Before the passes, `BlockStore::prepare` finds the chunks the frame draws (a record whose quad meets the target
of its group by two pixels: the frame, or the place of an isolation layer, an effect layer or the camera image in its
atlas, through that group's map), uploads those not kept (8 KiB each, `write_texture`), and writes the frame's table into
slot 0: the slot of each chunk of the list by its index, 0 for one not drawn. The texture starts as the table alone (64
by 64 texels, two layers: [D11](decisions/0011-array-textures-two-layers.md), 16 KiB) and grows by doubling its layers
(the copy submitted before the frame's uploads, so they land over it); it holds at most 4,096 chunks (32.5 MiB, 65
layers), as many as a list may name, so a frame always finds room: a chunk not kept takes the slot of the least recently
drawn chunk this frame does not draw. Another document's sprite texture lets it all go, and so does
`Renderer::release_blocks` ([memory.md](memory.md#gpu-memory)). The texture is bound beside the sprites (`@group(1)
@binding(8)`); with the table inside it the shader binds 12 textures (four tables in group 0, which the vertex stage
reads too, seven in group 1, the layers in group 2; 11 before) and two samplers: 12 of the 16 texture units WebGL2
guarantees the fragment stage, and the GL backend reads the integer texture (`gpu_parity.rs` draws every view on GL). On a software rasterizer chunks draw in a run of their own
(`fs_blocks`, `vs_blocks`: [D20](decisions/0020-software-rasterizer-shading-runs.md)), not the pictures', whose drawing
tiles' filters each pixel of a chunk would otherwise run.

**On the CPU** (`styk-raster/src/blocks.rs`). The same arithmetic per pixel: each of the chunk's two triangles covers
its samples by the rasterization rules and shades each pixel at its centre with the place it interpolates from its
corners snapped to a 256th of a pixel, as a card does; a palette's pictures are looked up once a frame (a band), not once
a pixel, and a run of pixels on one texel of one block (about three a texel at 45 pixels a cell), or on one block drawn in
its mean colour, takes the colour worked out for the pixel before it. `Images::places` (what a frame must hold) names the
pictures of the blocks the list's chunks hold (`DrawList::block_pictures`), and so do residency, the stage's check that a
frame's pictures are in (`Uploaded::lacks`) and the table of what each tick draws (`styk_engine::pictures_of`): a block
whose picture is on a page that has left draws its mean colour until the page is back, and a frame waits for it as for any
picture. An SVG of a frame with blocks is one picture of the frame (`styk_export::svg`), drawn by the CPU.

**What a chunk costs.** In the list: its 64-byte record and a 16-byte handle in `DrawList::blocks`; 48 bytes a block of
the palette, shared by every chunk of the world. On the GPU: 8 KiB of the cell texture while it is kept, uploaded once.
A fragment reads the table, the cell, the block's three rows, the picture table (a hash, usually one probe) and one
texel: about seven texture reads and a few multiplies; a cell in its mean colour skips the last two. Culled prepared
frames leave out a chunk outside the artboard by its quad (`cull.rs`). Measured (`cargo test --release -p styk-raster
--test blocks -- timing --nocapture`, a frame of 1,920 by 1,080 pixels all covered, RTX 4070 SUPER through Vulkan for the
card, 2026-11-15, two runs, the machine 13 to 28% busy; on 2026-11-14, 90 to 100% busy, the processor's rows took 92 to 120 ms
whole and 30 to 36 ms on four threads):

| Visible cells (pixels a cell) | Processor, whole frame | Processor, bands on 4 threads | Graphics card |
| --- | ---: | ---: | ---: |
| 1,008 (45) | 55 to 59 ms | 17 to 18 ms | 0.25 to 0.26 ms |
| 20,034 (10) | 83 to 91 ms | 27 ms | 0.27 to 0.28 ms |
| 200,256 (3.2) | 85 to 94 ms | 26 to 28 ms | 0.25 to 0.27 ms |
| nothing (the frame alone) | 2.4 to 3.3 ms | 1.9 to 2.8 ms | 0.27 to 0.46 ms |
| one picture over the frame | 64 to 74 ms | 20 to 24 ms | 0.23 to 0.33 ms |

On the card a frame of blocks costs what the empty frame costs, within the targets the feature was planned with
(negligible, 0.5 and 1 ms). On the processor it costs what any primitive covering the frame costs there (0.8 to 1.5 times one
picture over it: large cells reuse a run's colour over three pixels a texel and cost less than a picture, small ones cost a
cell, palette and texel lookup a pixel; the floor is the pixels and their four samples), above those targets
(about 1 and 5 ms, and at most 25 ms on four workers, at 1,920 by 1,080); the processor stage draws the canvas's device
pixels, about a third of these at 1,160 by 540. In the test profile (`opt-level` 1) the same rows took 160 to 190 ms
whole. What is the blocks' own on top of that floor is a cell, palette and texel lookup a pixel; reusing a run's colour
(above) saves the lookups of most pixels, and measured again in the test profile on the same loaded machine (2026-11-14,
two runs each, other builds running) a frame of blocks stayed within 0.98 to 1.17 times one picture over the frame before
and after it, inside the runs' own spread: the floor is the frame's pixels and their samples, which a picture pays as well.
The targets are restated in [BLOCKS.md](../BLOCKS.md#measured-against) as that ratio.

`tests/blocks.rs` (styk-render: a chunk uploaded once, only by frames that draw it, rows not cells for an animated block,
room made from the least recently drawn, released with another document or on request), `tests/shading.rs` (chunks in
their own run, byte for byte the general shader's), `tests/sprite_pages.rs` (the mean colour until a picture is in), and
in styk-raster `tests/gpu_parity.rs` (a world of four chunks with solid, patterned, translucent, animated and tinted
blocks and empty cells, upright and in a turned and squeezed movieclip, in 216 views from 1.4 to 48 pixels a cell,
turned, mirrored, at fractional offsets, smooth and crisp, on the CPU and every adapter: every pixel inside a cell is the
texel under its centre or its mean, empty cells are empty, the solid cross along the seams has no gap and no line of
another colour, CPU and GPU by D13; the mean colours below two pixels a cell and texels above; an onion skin, a
translucent group and a raster layer; and painter order: two block layers with a figure between them and one above, a box
of faces under the upper layer, a block whose transparent texels show the figure behind it and a group at half opacity
holding a figure under its blocks, checked at points and against the CPU at five views, smooth and crisp, on every
adapter), `tests/blocks.rs` (bands, pictures not held, timing) and `tests/cull.rs`. In the app,
`tests/blocks-stage.browser.mjs` swaps a block layer and a figure layer and back in the real stage, on the graphics
device and on the processor, and reads the pixels.

A chunk's records are ordinary records of the frame pass (one instanced draw, or a run of their own on a software
rasterizer), so they draw where the list puts them: nothing in either renderer moves them. (A fault reported as "blocks
always draw behind figures on a graphics card" was the interface's pose handles, which its overlay draws above the stage
for every figure, whatever covers it: the stage itself drew the block layer in front.)

## Text

The JavaScript editor's WebGPU renderer (since deleted) never drew text as vectors
below a raster density of 8; the engine draws it the same two ways.

- **Text in an object raster.** Text is one of the things `requiresCompatibilityTexture`
  names: the object holding it (or the movieclip instance, or the connected run) is
  painted by Canvas 2D on a raster of its own (`rasterObject`) on a world-aligned grid
  at `rasterResolution` of the view (a quarter octave at or above the screen's density,
  at least 0.5), then drawn as a texture, sampled bilinearly. The engine gives such an
  entry a `LayerKind::Raster` group on the editor's `objectBounds` (`styk_eval::drawlist`,
  `raster`), drawn on the editor's grid for the view (`effects::plan`, as for 3D
  artwork) and composited bilinearly.
- **A lone glyph from a glyph mask.** An object that is one text segment with one
  visible character, solid, without effects, figure outline or movieclip
  (`glyphTextureDescriptor`; Pivot imports have many, one character per figure) is
  drawn from a mask of the glyph alone: its path filled in glyph space on a grid of
  power-of-two sides, at least 1.25 times the view's raster density, with two texels of
  padding, then drawn as a quad, tinted and faded. `GlyphMask::layout` (styk-draw) is
  that arithmetic, in the editor's order; the test
  `glyph_masks_are_laid_out_as_the_editor_lays_them_out` holds numbers the editor's own
  function printed. The object's opacity goes into the record's colour, as the editor's
  shader applies it, so a lone glyph needs no isolation layer. Above density 8, or for a
  mask above 4,096 texels, the editor rasterizes the object instead; the engine then
  draws the glyph's triangles.

**Masks** (`glyphs.rs`): one mask per glyph tessellation and mask size, shared by every
instance, filled with four samples a texel and resolved, in square one-channel pages of
1,024 texels a side, grown to the frame's largest mask (up to 4,096; growing drops the
masks, which are filled again as they are drawn), at most 64 MiB of pages. They are kept
across frames; when a mask does not fit, the least recently used page that no record of
the frame samples is emptied; a record whose mask cannot be placed is drawn from its
triangles for that frame. The masks
are filled on the GPU in the frame's own command buffer: nothing is rasterized on the
interface thread and nothing is waited for (D7). Entries hold their triangles, so a key
(the triangles' allocation) is never reused while kept; a new document's glyphs age the
old ones out.

**Curves.** Glyph triangles flatten curves within 0.02 glyph units, and finer by halves
for text drawn large (`styk_eval::assets::glyph_level`), so that they stay within 0.1
world units of the outline the editor fills; Pivot text is often drawn 50 to 60 times its
glyph size, where 0.02 glyph units put curves a pixel off at the fitted view. Finer
tessellations are made when first drawn (on the thread drawing, also the interface thread
for edit frames) and kept per document up to 64 MiB, behind a spinning lock held only for
a lookup or an insertion.

**What differs.** Inside a raster, the editor's Canvas 2D in Chromium is GPU-accelerated
at those densities: its text coverage takes nine levels (eighths), and the engine's four
samples five. Measured on two captions of `Impact-FX-Fight.styk` filled by the editor's
own scratch canvas in Electron (accelerated, as `rasterObject` uses it) against the same
glyphs filled by other rules: the edge pixels differ by 22.9 and 26.1 levels on average
from four standard samples; 13.0 and 19.4 from eight standard samples (65 % and 45 % of
edge pixels equal); 16.5 and 17.7 from tiny-skia, a CPU rasterizer; and the editor's own
software canvas (which `rasterObject` uses when zoomed in) differs from the accelerated
one by 13.6 and 17.5. No rule reproduces the accelerated canvas, which depends on the
browser and the GPU, and WebGPU offers one or four samples, not eight; the engine keeps
four samples and the GPU, with no CPU raster or worker job.
Devices without WebGPU: the editor's Canvas 2D fallback draws text as vector paths at the
screen's density, the engine as the WebGPU renderer does, as for polygon seams and
generated effects.

**Measured** (2026-10-03, RTX 4070 SUPER, machine shared with other work at a load
average of 5 to 40). App parity (the app-parity script, since deleted; D13 limits unchanged,
onion skins on, 1,440×900 window, Electron under Xvfb with the Linux Vulkan switches),
the engine on WebGPU against the editor's WebGPU renderer, before (engine-rust at
`904cad9e`) and after:

| Document (steps) | Before: passing, mean beyond 2, solid pixels | After |
| --- | --- | --- |
| 15-Guns-Pivot-3D.styk (5 ticks) | 0/5, 0.387–0.747, 9 | 4/5, 0.185–0.294, 0 |
| Hand-and-Face-Pivot-3D.styk (5 ticks) | 2/5, 0.166–0.431, 4 | 5/5, 0.070–0.174, 0 |
| Vehicles-Pivot-3D.styk (5 ticks at fit, 0.3× and 3×, after playback) | 7/16, 0.039–0.566, 9 | 16/16, 0.017–0.211, 0 |
| Impact-FX-Fight.styk (ticks 30, 108, 157, 185, 192, 205) | 0/6, 0.321–0.382, 0 | 6/6, 0.168–0.217, 0 |
| Impact-FX-Fight.styk (ticks 30, 185 at 0.3× and 3×, after playback) | 2/5, 0.047–0.380, 4 | 5/5, 0.047–0.217, 0 |
| Uriel 19-2-2026.piv (private corpus, lone glyphs; ticks 20, 210, 280, 370) | 2/4, 0.071–0.670, 0 | 4/4, 0.049–0.232, 0 |
| Karate-Fighter-Movement.styk, Katana-Turntable.styk (no text; 16 and 5 steps) | 21/21, ≤ 0.005 | 21/21, unchanged |

Before, the text objects' rectangles held 69–100 % of each step's sum at the fitted view
(Impact: 5–6 % of the stage held 69–79 %, and the stage without them stays at
0.073–0.116, so figure edges are no failing cause of their own); a text pixel differed by
3.2–5.3 levels on average (8.9–10.6 at 0.3×), after by 1.4–2.3. The step still failing,
15 Guns tick 0 (mean 0.294), is the cover page, 13.9 % of it text, which holds 99 % of the
sum: the coverage rule inside the rasters above. Measured while building it, Uriel tick 210
needed the finer curves (0.358 with masks alone, 0.101 with them) and tick 370 the opacity
in the glyph's colour (0.304 with an isolation layer per translucent glyph: 325 groups and
a downscaled round; 0.232 without).

Web target (headless Chromium, the engine on WebGL2 against the editor's Canvas 2D
fallback), before and after: Impact (ticks 30, 108, 185) 0/3 at 0.348–0.434 and 0/3 at
0.414–0.506; Hand & Face (0, 252, 504) 2/3 and 1/3; 15 Guns (0, 3) 0/2 at 0.510–0.845 and
0/2 at 0.610–1.089; Uriel (210, 370) 0/2 at 0.491–0.787 and 0/2 at 0.269–0.780; Katana 2/2
and 2/2. The editor's own two renderers differ more than either from the engine: its
WebGPU pictures against its Canvas 2D pictures 0.491, 0.668, 1.165 and 0.876 (Impact 30,
Hand & Face 0, 15 Guns 0, Uriel 370), the engine on WebGL2 against them 0.414, 0.582,
1.089 and 0.780, and against the WebGPU pictures 0.298, 0.311, 0.475 and 0.348.

Cost. GPU frame (`styk gpubench`, 1,440×900 over 200 zoom levels, p50 of three
interleaved rounds, before → after): Uriel tick 370 1.87 → 0.65 ms and tick 210 1.76 →
1.11 ms (lone glyphs need no layer); 15 Guns 0.25 → 0.24, Impact 0.13 → 0.13, Vehicles
0.28 → 0.27, Karate 0.24 → 0.25, Jay 0.25 → 0.24 ms. Draw-list encoding over every tick
(`styk bench`, three interleaved rounds): Uriel 2.07–2.17 → 2.13–2.71 ms a frame (31,808
→ 34,926 records, the finer curves), 15 Guns 1.50–2.40 → 1.09–1.65, Impact 0.22–0.27 →
0.27–0.30, Jay unchanged (0.37–0.40). Masks: filling those of a new density takes 0.2 to
1.9 ms of a frame (4 to 8 masks, Uriel at 2.2 times the fitted view); in the app the atlas
held 9 masks in 2 MiB at Uriel tick 370's fitted view, at most 64 MiB. Edit frames in the
app (the stage's timing of `render_edit`, Uriel ticks 360 to 380 with onion skins, three
interleaved rounds at loads of 12 to 41): medians 86–412 ms before and 104–408 ms after;
the quietest round 86–96 against 104–108 ms (the draw list holds 26 % more records:
330,238 → 417,744 with the onion skins). Not measured: other GPUs, browsers' frame times.

## CPU (`styk-raster`)

The GPU renderer's pipeline carried out on the CPU, rule for rule, so a frame drawn here is
the frame the stage draws: for devices with neither WebGPU nor WebGL2 and for tools
(`styk raster`, `styk export --cpu`). It replaced a tiny-skia rasterizer that covered edges
as Skia does (a few partial-coverage levels at thumbnail sizes), drew no filter effects,
drew raster entries at the output's density and resolved each depth run to its nearest
faces before compositing it.

| Module | Holds |
| --- | --- |
| `frame.rs` | one frame: each group placed by styk-render's plan, drawn into a target of its own, filtered, composited; every primitive kind |
| `target.rs` | a target with the GPU's samples: four RGBA8 samples a pixel (one for crisp edges), blended one by one, averaged when resolved |
| `coverage.rs` | the GPU's rasterization rules: vertices snapped to 1/256 pixel, the standard four sample positions, the top-left rule |
| `shade.rs` | `prim.wgsl`'s fragment arithmetic: coverage by distance, the strokes' distance functions, texture sampling |
| `effects.rs` | effect recipes run pass by pass with the arithmetic of the effect shaders (`styk-render/src/effects/shaders/`) |
| `glyphs.rs` | masks of lone glyphs, kept across frames |
| `blocks.rs` | chunks of block layers, cell by cell and texel by texel ([Blocks](#blocks)) |
| `generators.rs` | generated effects: the GPU's quads, its fragment arithmetic |

**One plan for both renderers.** What does not need a GPU lives in styk-render without its
`gpu` feature, which styk-raster depends on: `ViewParams`, `Edges`, where each group is
drawn for a view (`effects::plan`: a translucent figure on its parent's grid, a raster entry
or filtered artwork on the editor's raster grid at its density, the camera image through the
scene camera) and its group record (`effects::record`, here with every layer at the origin
of a target of its own), and effect recipes (`effects::recipe`: the passes of each effect,
with their parameters). The GPU's atlas, rounds and pooled slots are resource
management and have no CPU counterpart: a layer is drawn at full resolution into a target of
its size.

**Rules followed.**

- Samples: a target keeps one colour per pixel until a write covers only some of its
  samples, then four; a write that leaves them equal folds them back. Blending is the
  pipeline's (`One, OneMinusSrcAlpha`, generated effects too), each result rounded to 8
  bits as an `Rgba8Unorm` target stores it; resolving averages the samples.
- Strokes, arcs, polylines, discs and rings are covered by distance at each pixel's centre
  (`clamp(0.5 − d / aa, 0, 1)`, hairlines faded to a one-pixel footprint; crisp: in or out),
  over the pixels of the quad the vertex shader draws. A polyline takes each pixel's nearest
  segment.
- Triangles, image and glyph quads, composites, particles and the artboard fill are covered
  by the samples, so adjacent triangles share their edges' samples: no seams between faces,
  glyph triangles or polygons of different colours, and none between a cel's tiles.
- Paints are `sample_paint` at the pixel's centre; sprites bilinear (`F_SMOOTH`) or nearest
  within their gutter; picture faces (`F_FACE`) nearest within their rectangle, as on the GPU (`face_rect`, the
  clamp in WGSL's order so a face narrower than a texel cannot panic); cel tiles premultiplied texel by texel, then sampled across their
  borders by the layer's drawing rule above, at the level its density shows; composites bilinear, clamped to the child
  (nearest with crisp edges); backgrounds nearest.
- Depth runs: the reset's quad sets the far depth, then each face is drawn over what is
  there, sample by sample, where its depth (the vertex shader's window depth, interpolated
  at the sample, stored at 24 bits) is not greater than what the run drew there: translucent
  faces blend in drawing order, an equal depth passes.
- Lone glyphs: masks laid out by `GlyphMask::layout` for the view's raster density, filled at
  four samples a texel and kept across frames by glyph and size (at most 64 MiB, the least
  recently used first out); an instance without a mask draws its triangles.
- Filter effects: after a filtered layer is drawn and resolved, its recipe runs on its
  pixels, each pass written to an RGBA8 slot of its size and sampled bilinearly with edges
  clamped, as on the GPU. Box passes and alpha dilations of a source as large as their
  target take whole texels, so they run with prefix sums and a monotonic queue (equal to
  shading each pixel within a level, `windows_equal_the_shader`).

**What still differs.** Near-coplanar 3D faces: two faces nearly in one plane (a seat on a
tank, a decal on a receiver; measured 7 and 16 steps of the 24-bit buffer apart) resolve by
the last bits of each GPU's vertex arithmetic (where its layer sits in the atlas, fused
multiply-adds, its depth interpolation), which differ between GPUs too; the CPU interpolates
exactly from the snapped vertices. The GPU draws layers too large for its atlas pages at a
lower scale in a lone round (`plan_rounds`); the CPU never does. Texture filtering and
resolves round in the last level.

**Memory.** A frame holds the view-sized target, then one target per isolation group on the
path being drawn (a layer's size: its rectangle on its grid), each four bytes a pixel plus
sixteen per pixel whose samples differ; a filtered layer adds the working images of its
effects that are alive at once (`Run::peak_pixels`). Glyph masks stay within 64 MiB. Images are the decoded images the
engine holds, not copied (`Images::add_shared`). Nothing is pooled between frames; exports
bound a frame by drawing it in tiles.

### Measured

`styk raster-parity` draws the same draw lists and views with both renderers (frames as the
app's thumbnails and exports take them from `ExportFrames`; library files as the asset library
opens them) and compares them by D13, limits unchanged, alpha counted. 2026-10-04, RTX 4070
SUPER (Vulkan) for the GPU, the machine shared with other work (load averages 6–21). Before:
the tiny-skia rasterizer (`86124552`); after: this one. Repository corpus: the 388 tracked
`.styk`, `.stkz` and `.stykmov` files and 47 editor-built fixtures (effects, generated
effects, 3D, drawings, text; 2 have no keyframe), thumbnails at up to five frame starts,
exports at three; library previews of the 193 `.stkz` and `.stykmov` files (poster and three
hover frames). Passing steps, both rules (no solid pixel / mean):

| Steps | Before | After |
| --- | --- | --- |
| Thumbnail 320×192 (899) | 435 (857 / 438) | 899 (899 / 899) |
| Thumbnail 512×288 (899) | 607 (857 / 614) | 899 (899 / 899) |
| Thumbnail 96×54 (899) | 144 (790 / 144) | 899 (899 / 899) |
| Export, canvas size, Smooth edges (677) | 645 (645 / 665) | 677 (677 / 677) |
| Export, No smoothing (677) | 629 (645 / 649) | 677 (677 / 677) |
| Library poster (193) | 36 (179 / 36) | 193 (193 / 193) |
| Library hover frame (579) | 52 (520 / 52) | 579 (579 / 579) |
| Private corpus (8 files: URIEL 3 with its blur, glow, bloom and tint, Jay, Pistol-3D, four Pivot imports): thumbnails at three sizes (93) | 49 | 93 |
| Private corpus: exports, both samplings (38) | 33 | 38 |

Twelve frame starts of each of the 180 3D documents (scenes, turntables, demos, packs and
spatial fixtures): 1,244 of 1,244 thumbnails at 320×192 pass, 1,242 at 512×288 and 1,231
exports, every failure by solid pixels where two near-coplanar faces meet (above); no mean
fails. Which effects the documents use (`--census`, every tick): the repository's documents
and asset packs draw no filter effect (9 hold generated effects); the effect fixtures draw all
17 kinds; the private corpus draws blur (99 frames of URIEL 3), glow (54), bloom (47), tint
(36), RGB split (2) and outline (1).

**Time per frame** (native, one thread; `styk raster-parity --repeat 5`, one CPU renderer per
document kept across its frames; three rounds alternating the two builds, the median over three
frame starts per round, the range over rounds; 2026-10-04 07:44–07:47, load averages 9–12 on 12
threads; the tiny-skia rasterizer drew no filter effect, so the effects fixture and URIEL 3 are not
the same work):

| Document | Thumbnail 320×192, tiny-skia → now | Export at the canvas size, tiny-skia → now |
| --- | --- | --- |
| 15-Guns-Pivot-3D.styk (3D, text; 1,920×1,080) | 14.1–25.8 → 9.5–9.8 ms | 386–578 → 95–101 ms |
| Vehicles-Pivot-3D.styk (3D, text; 1,920×1,080) | 12.8–21.4 → 10.2–17.7 ms | 369–544 → 98–157 ms |
| Impact-FX-Fight.styk (captions; 1,920×1,080) | 7.3–9.1 → 3.5–6.0 ms | 219–235 → 79–126 ms |
| Bamboo-Training-Grounds-Demo.styk (800×600) | 16.5–26.8 → 14.9–26.6 ms | 109–179 → 55–101 ms |
| hitoshi vs suzu tomiee ssj.piv (private; 760×420) | 11.2–21.5 → 7.5–13.3 ms | 33–61 → 32–58 ms |
| Karate-Fighter-Movement.styk (3D rig; 800×900) | 2.3–3.5 → 4.4–9.3 ms | 20–34 → 15–32 ms |
| drawing-cel fixture (960×540) | 1.2–1.4 → 2.5–3.9 ms | 2.0–4.2 → 14.1–24.9 ms |
| explosions fixture (generated effects; 960×540) | 0.3–0.7 → 0.6–1.2 ms | 2.2–6.5 → 5.4–9.9 ms |
| TDD2 URIEL NEMESIS 3.styk (private; now with its effects; 800×400) | 6.0–12.6 → 8.0–13.2 ms | 23–44 → 55–88 ms |
| effects fixture (fourteen effects on one figure; 960×540) | 2.3–4.3 → 90–152 ms | 20–29 → 531–858 ms |

Text and 3D scenes draw faster (tiny-skia filled each glyph and face path at the output's density);
drawing cels and plain figures slower (each pixel of a cel's quads is sampled bilinearly, where
tiny-skia's pattern fill is vectorised); filter effects cost what their passes cost, a few to tens
of milliseconds a pass at export sizes. In the app's export, frames are drawn in tiles of at most
1,024 pixels (`styk export --cpu`, 1,920×1,080, median of 5 frames, load 9–12: Impact 83 ms,
15 Guns 97 ms, URIEL 3 145 ms; hitoshi 336 ms before the stroke interiors were filled without the
square root, then 417–422 ms against 553–568 ms without it, interleaved at load 15–17). The
WebAssembly engine module grew by 109 KiB (7,980,628 → 8,092,410 bytes without wasm-opt, the
build before this work against this one).

## Prepared frames leave out what the artboard clips

A frame prepared for the screen (playback, previews, the camera monitor: `frames::produce` with `cull`) is always drawn clipped to the artboard,
through the scene camera or without it. A dense frame can hold hundreds of thousands of primitives wholly outside it (the outline triangles
of a glyph far larger than the canvas; tick 207 of one benchmark document is 374,699 primitives, 24 MB, 90% outside), whose upload took
14 to 18 ms of the interface thread. `drawlist::cull_outside` drops, on the worker that prepares the frame, the primitives of the kinds
whose reach is known (strokes, arcs, discs, triangles, images) that lie outside both views of the artboard by more than a margin
(64 canvas units or a tenth of the canvas). A list with effects, generated effects or depth-tested faces keeps what it has; fills, composites,
glyph masks and polylines are never dropped; groups, paints and points are untouched and the passes follow the primitives that stay. Exports keep
the whole list (their bytes do not change). `styk-raster/tests/cull.rs` states that the culled list draws the pictures of the whole one
(figures shifted wholly and partly outside, with and without a camera, at several zooms and pans); the margin makes that exact for any view
that leaves the artboard more than a few pixels wide. A frame names only the pictures it draws, so a drawing cel larger than the artboard is
waited for tile by tile only as far as it reaches. `styk prims <file> [tick…]` lists what a frame is made of and what the cull leaves out.

## Encoding over the last frame

Native frame workers use `styk_engine::frame_builder::FrameBuilder`, the same
evaluate/build/encode pipeline used by the engine cache's fresh path. Within a
worker burst it reuses plain geometry and encoded object runs; it retires that
reuse state before sleeping. Camera, effects, hidden identities, per-onion scope,
background and figure translations are explicit inputs. See the
[native scheduling contract](../native/frames.md) for cache admission and lifetime.

A gesture changes a few objects of a frame of hundreds. The edit frame is the session's `ShownScene`
([evaluation.md](evaluation.md#the-interfaces-frame)), built over the one before it, and its scene says which build made each
object's geometry (`Scene::built_in`, numbered across every memory). `EditScene` keeps what the last frame was encoded as
(`drawlist::EncodeMemory`), and `encode_composed_remembering` encodes only the objects whose build is not the one it kept; the list
is the list encoded whole (`styk-eval/tests/build_memory.rs`). A frame drawn again with nothing it is encoded from changed (a pan, a zoom, a redraw for the overlay) is the list
drawn last (`EditScene` keeps it with what it was encoded from: the document, its pictures and how many drawing cels a decode has
resolved the bounds of, the frame and scene, the hidden slots, drags, background, effects, camera and onion skins; live drawing cels are
always encoded), so nothing is encoded or uploaded again (`Renderer::set_list` keeps a list it holds; what the renderer works out of a
list, each group's primitives and where its composites are, is worked out when the list is set). On 2,000 figures of 100 segments a
pan frame fell from about 20 ms to under 1 ms of the interface thread, a zoom step from about 76 ms to about 5 ms
(`styk-engine/tests/edit_session_frames.rs`). Only a plain frame is kept: nothing in it draws effects, 3D faces or
text, no drawing cel is live, and an object being dragged is encoded afresh (its translation is applied after encoding).
What the encoder keeps is judged by numbers, never by addresses: the assets by `Assets::id` (an `Assets::extended` that adds a picture, cel or glyph is numbered anew; one that adds nothing keeps the number, so a pose commit does not forget what was encoded) and a
scene by its `Scene::stamp` (each build is numbered, and a built scene is never changed). The onion skins are kept the same way: a ghost
is encoded once and drawn again while it is the same scene (stamp) under the same hidden slots, tint, effects setting and assets, so a
gesture does not encode them at every step, nor when the document is published anew by a commit or an undo and none of the ghost's objects changed (the stage keeps the ghost's scene, so the stamp is the same); none is kept while a drawing cel is live. `styk-eval/tests/build_memory_stale.rs` compares
every such list with the list encoded whole. A pose kept for an onion skin is also brought to each new document before it is drawn: its styled
objects are resolved again against a figure that was redefined (`Loader::restyle_frame`; `styk-engine/tests/ghost_scenarios.rs` draws every
step of the recorded editing scenarios with a kept stage and a fresh one and compares them).

A list is put together from pieces (`Builder` keeps, per group, the parts of the encoded objects it places, `Arc<ObjectOut>` with the
bases of their tables, and the primitives made for the list: backgrounds, composites, generated effects), and its primitives are written
once, when it is put together, not copied into groups and again into the list. The edit frame's lists are shared
(`encode_composed_shared`): the memory keeps the list it returned and the one before it, and the next list is written over the one before
it in place when nothing else holds that one any more (the renderer and the stage hold the newer) and it is laid out as the new one (the
same pieces of the same lengths in the same groups): only the pieces that are not the same parts of the same encoded objects are written.
The list also says how it differs from the list before it (`ListChanges`: ranges of primitives), and the stage tells the renderer
(`Renderer::note_changes`): a renderer that holds that list writes only those ranges of its primitive buffer, and keeps what it worked out of
the list's primitives unless a changed one composites, draws faces or adds light (`styk-render` `lifetime_tests`, drawn against the list set
whole). An encoder that finds an object's items reads where they lie (`Scene::spans`) rather than every item of the frame. The list before
the last is let go of once the frame stays on show (`Stage::rest`, with the session's `rest` when the stage prepares a pick), so a frame at
rest holds one list. `styk-eval/tests/build_memory.rs` compares every list, written over or not, with and without onion skins, with the list
encoded whole, and the ranges it reports applied to the list before it with the list.

Measured on 2,000 figures of 100 segments in the desktop app (2026-11-11, medians of three runs, same sitting): a joint drag frame fell from
about 41 ms to about 6 ms of the interface thread (the stage's part from about 33 ms to about 3.4 ms), a figure move frame from about 18 ms to
about 4 ms; natively (`styk-engine/tests/dense_bench.rs`) the drag step's session frame fell from 21 ms to under 1 ms, its geometry read from
6 ms to under 0.1 ms and its list from 19 ms to under 1 ms.

## A frame drawn in a part of the one before it

A stroke changes the frame where its tiles are: the cel's slots the frame samples, and the cel's quads when it gains tiles (a live cel's
quads are written in a block with room for more, so the list keeps its layout: [drawing.md](drawing.md#live-cels)). Without a graphics
card every pixel of the frame was shaded again for each of them, and in software compositing the browser reads the stage's picture back
on the interface thread, so that time was the frame's: a cel painted over the canvas cost about 58 ms a stroke frame.

On a software rasterizer the stage's renderer keeps each frame (`Renderer::set_keep_frames`: the frame pass stores its multisampled picture
instead of discarding it after the resolve; `keeps_frames` in `styk-wasm/src/stage.rs`). A graphics card draws every frame whole and keeps
none: 1.3.0 kept them there too, so every redraw of an unchanged frame (a hover, a selection) loaded the samples a frame before had stored and
resolved them again. No earlier editor carried samples from one frame to the next, and it is the suspect for the coloured edge pixels and
noise users reported on Windows with 1.3.0 (not reproduced on the NVIDIA card it was tested on); it also stored four samples a pixel each
frame, memory bandwidth an integrated GPU pays for. The stage says where the next edit frame differs from the frame on show (`Renderer::redraw_within`): around the drawing tiles whose
slot or parent's slot was written since the frame on show and the primitives the list differs in, before and after (`styk_engine::LiveWrites`,
filled by `Stage::flush_live`; `None`, the whole frame, when a changed primitive is anything but a drawing tile of the root; a chunk of
blocks counts as changed when the chunk or palette rows behind it did, though its record's bytes did not: [blocks.md](blocks.md#drawn)). The renderer
draws that part alone where it can: over a frame it kept, of the same view, size, sample count, orientation, painter, shading and background,
with no picture uploaded or table replaced since (each of those forgets the kept frame), for a list with no isolation groups, effects, faces,
added light or glyphs, cleared to transparency. Then the frame pass loads the kept samples, draws a triangle over the target that writes
transparency under the part's scissor, and draws the background and every primitive under the same scissor, in their order. Each pixel of the
part takes all its samples as the whole frame gives them, and every pixel outside keeps the ones it had, which the whole frame would give it
too; the resolve covers the whole target. Anything else draws the whole frame, as before; prepared frames always do. A tile of a level
the view does not show draws nothing and adds nothing to the part (a moved floating selection's upper levels are many times its size). On a
software rasterizer, which sets up every triangle it is given wherever the scissor lets it draw, the part is drawn from the primitives that can
reach it alone, in their order: those whose rectangle (`drawlist::prim_bounds`, the culling's own) grown by the antialiasing fringe meets
it, and every one whose reach is not known; a graphics card is given them all, since a pass over a dense frame's primitives on the
interface thread would cost more than the GPU saves.
`styk-raster/tests/drawing_sampling.rs` draws frames in a part and whole and compares them byte for byte (four samples and one, three views, the simpler shaders on and off, segments across the part, at its edge and far from it,
moved and removed tiles; on Vulkan, Direct3D 12 and GL), and that another view, a picture uploaded since and a renderer that keeps no frame
draw it whole; `styk-engine`'s `images::tests` hold the part to the quads written and changed. The stage counts the frames drawn in a part
(`partFrames` in `Stage::stats`). Where a list's drawing tiles lie is kept while the lists drawn keep their layout (`styk_engine::DrawingRuns`:
for a list encoded over the one they were found in, while its changes lie in them), so the part and the levels a frame shows
(`styk_eval::live::shown_levels_in`) read the cel's block, not the 200,000 segments of a dense frame.

## In the app

`src/engine/engine-stage.mjs` draws the page's scene canvas (`#scene`) with the
engine: the edit frame (the one the open document's session shows, `Stage::edit_session`: nothing crosses from
the interface), onion skins (the poses the session plans, `Stage::set_onions`: [evaluation.md](evaluation.md#the-interfaces-views)) and prepared playback frames of every document
([D4](decisions/0004-strangler-gate.md), [Every document](#every-document)); no other
renderer draws a frame. A draw from the session needs neither the frame as poses nor the geometry: `request.frame` is read only by a draw that
does not take the frame from the session, the figures not drawn and the ones dragged are named by slot from `Stage::edit_uids`, and the geometry
(a read of the session) is read by the overlay. The WebGPU surface is configured with
premultiplied alpha so the page shows through the pasteboard. Through the scene
camera (prepared playback frames, and edit frames in the camera preview) the scene is
seen through the shot (follow clips, camera-motion impulses) and parallax layers
move: the frame's per-object offsets ([evaluation.md](evaluation.md#the-scene-camera))
join the drag translations of the draw list. Filter effects are
drawn by the engine; the effects preview switch reaches it through
`Stage::set_effects` and `EngineHandle::set_effects`. Generated effects are drawn
by the engine (an edit frame whose trails are still being sampled asks the app for
another frame, `Stage::refining`); so are 3D meshes, surfaces, poses and drawings a
spatial bone turns.

### Native stage host

The native interface draws through `styk_core::stage::Painter` on iced's device
and queue ([contract](../native/stage.md)). Its worker owns the existing renderer,
prepares complete scheduler frames and detaches the output with `take_frame`.
`RenderedFrame::present` uses the same blit in the host pass; `recycle_frame`
returns ownership on the worker after the preceding presentation was submitted.
The displayed texture is never mutated by pending work. `working_set_bound`
admits scratch resources before rendering, and `prepare_sprites_export_bounded`
admits the picture table before capacity growth; refusal leaves installed atlas
contents intact. These APIs share the existing render/placement/upload paths.

### Picking artwork

A click on artwork (`pick` in `src/app.mjs`) asks the stage which figure the frame it drew last paints at the point
(`Stage::pick_artwork`, `styk_export::pick`): the figures are taken from the top of the draw order down, those hidden or
locked left out, and each whose measured bounds reach the point (a movieclip's contents always) is drawn alone, without the
background or effects, into a three-pixel surface centred on the point at the view's scale by the CPU rasterizer. The first
whose centre pixel has any coverage is the answer, `{slot, uid}`, with `part` for a box figure: the part whose faces are under
the point (`picking::box_part_at`, docs/engine/boxes.md), so a click on a head selects the head, and `parts` where several
overlap, nearest first (`picking::box_parts_at`). A click hits what is painted:
fills, curves, pictures, meshes, movieclip contents and transparency. The pictures it samples stay decoded between clicks within the rasterizer's budget.

The stage asks on every pointer move over the stage, so what a pick works out of the frame is kept while the frame is on show
(`styk_export::pick::shown`): the scene is the session's scene of the frame (`EditScene::shapes`, the kind `build_shapes` builds, not
built again), and the figures' measured bounds and where each figure's items lie in the scene are worked out at the first pick of a
frame. Each candidate is then encoded from its own items alone (`drawlist::encode_composed_span`: the items outside the span all belong
to hidden figures, so the list is the one the whole scene's encoding gives but for their empty runs), so a pick costs the figures under
the point, not the frame. `pick::artwork` works everything out on each call and is what `shown` answers (`styk-export/tests/pick_shown.rs`
compares the two on ordinary documents and on a dense frame of overlapping figures). What a pick works out of a frame is worked out
on an idle engine worker once the frame has stayed on show for 60 ms (`Stage::prepare_pick`, `pick::prepare`; never while frames follow
each other, as in a drag or a scrub), and the first pick of the frame takes it; a pick that comes sooner works it out itself. What picks
kept of a frame (its scene is a dense frame's worth of memory) is let go of, on a worker, as soon as another frame is drawn. Measured on
2,000 figures of 100 segments: a pick fell from about 370 ms to about 35 ms when it works the frame out, and to 4 to 10 ms (the
rasterization of the figures under the point) when the frame was prepared.

### Every document

The engine draws every document the editor holds: no document keeps the JavaScript
renderer (the renderer and the eligibility gate are gone). What the stage does with a frame it
cannot draw is a condition of the frame, never another renderer:

- **Not ready yet.** The document is committing (`engine_busy`: drawn again at the engine's next
  progress), a followed camera pose awaits its worker (`Stage::camera_pending`: the frames sync, then
  a redraw) or the surface is being resized (`Stage::surface_pending`: the next animation frame).
  `render` returns false and the previous picture stays.
- **A drawing in progress** is not a condition: strokes not yet published, fills, floating selections
  and the first stroke on a blank exposure (the new cel being previewed) are drawn from the tiles the
  interface holds for them ([Live cels](drawing.md#live-cels)).
- **Refused.** An error from the store, a sync or the draw is reported once (`onError`), the previous
  picture stays and the document's next revision is tried again (`engine-failure.mjs`: a refusal
  belongs to one revision of one document, no longer to the page).
- **A lost device.** Polled every second and on every frame (`Stage::device_lost`, and
  `take_device_errors` for errors nothing captured, which would otherwise panic and stop the engine
  module); the stage reports it (`onStatus`) and draws nothing more. The app replaces the canvas and
  creates a stage on a new device: the engine keeps the document and decodes the pictures again
  (`Engine::redecode_images`). `Stage::lose_device` destroys the device for the tests of that path.
  It tries again five times over about a minute (`GPU_RECOVERY_DELAYS` in `app.mjs`), then leaves a
  button to reconnect by hand. After two crashes of its GPU process Chromium refuses WebGPU and WebGL to
  a page for the rest of the run, so no new stage could start: the desktop app turns that off
  (`app.disableDomainBlockingFor3DAPIs` in `desktop/main.cjs`), and from the third crash, when
  Chromium draws on the processor, the stage comes back on WebGL2 and the processor stage. A browser
  keeps its own rule: there a reload brings the stage back. `scripts/smoke-gpu-crash.mjs` crashes the
  desktop app's GPU process four times and requires an edited frame on show after each. The problem the
  statistics receive carries the browser's reason for the loss (`docs/STATISTICS.md`).
- **A turned or mirrored Draw view.** `Stage::set_view_orientation` (rotation in radians about the
  artboard's centre, then a horizontal mirror, as `cameraMatrix` in `renderer-geometry.mjs` places
  it): `styk_eval::view::orientation` composes after the scene camera, and the artboard, its
  background, the camera image of scene effects and the artboard clip follow the turned quad
  (`orient_*` in the view uniform of `prim.wgsl`; `orientation` tests in styk-render).
- **The quality ladder.** The surface scale through `resize` and the edge sampling through
  `Stage::set_multisampled` (four samples or one).
- **A surface larger than the device's textures** is clamped (`Stage::max_texture`).
- **An engine that cannot start** (no shared memory, no graphics device) is a localized error
  (`errors.engineStage.theDrawingEngineCouldNotStart`) in the renderer panel.

Checked in Electron on WebGPU (2026-10-24): the start document, the `auras` generator fixture and a large
private Pivot file (735 ticks): still, scrub, play, the Draw view turned 30° and mirrored, onion skins and the camera
preview, every frame drawn by the engine (`engineStats.refusal` null); `Stage::lose_device` was reported at the next
poll and the app was drawing again on a new stage within 1.5 s, with the picture restored.

Two conditions of a document the gate used to count:

- **Movieclips nested deeper than 16 levels.** Nothing in the engine limits the depth but the
  store's: it reads 512 levels of JSON, a clip taking five of them, so 100 clips open and 102 are
  refused (the stage then keeps its previous picture and reports the refusal, as for any document the engine refuses). A file
  opens eight levels (`validateMovieclipGraph`), so only nested editing in a session builds
  deeper documents: `deep-seventeen` and `deep-twenty-four`
  (recorded fixtures, frozen: each clip made, placed and entered in turn, the figure
  at the bottom animated through every level, loaded without the file
  check) match the editor primitive by primitive at five ticks, and changing the pose at the
  bottom of the chain breaks the comparison (`styk-eval/tests/document.rs`). The gate counted
  from zero, so 17 levels passed it and 18 did not.
- **Frame drafts.** `_styk.simpleFrameDraft` (the Simple timeline's working frame,
  [SIMPLE-FRAME-DRAFTS.md](../SIMPLE-FRAME-DRAFTS.md)) keeps the stored pose and animation beside
  the working ones. The stage draws the frame the session shows, and its onion skins (the stored
  pose among them) from the poses the session plans for them, so a draft reaches the engine only as
  metadata nothing it evaluates reads; its playback, thumbnails and exports hold the document as
  the editor does. The app gives every document a layer sheet, which deletes the draft of a native
  one (a draft a file brings with its sheet stays in the document, unused until drafts are
  enabled); `frame-draft-add` and `frame-draft-update` are native projects saved with a draft,
  `frame-draft-sheet` a sheet document carrying one, each compared with the editor by
  `styk-eval/tests/document.rs`. The stored-frame view of the JavaScript playback
  (`storedFrames`: the Simple timeline of a document *without* a layer sheet, derived by
  `storedFrameReport`: no Add pose, the stored animation, no keys for an empty draft) is not
  applied by the engine's playback adapter; the app never asks for it (`syncPlayback` asks only
  where there is no sheet).
- **An animation with no keys**, as Pivot permits one (`empty-animation`). The editor holds it as
  one empty working pose (and a draft marking it, which the sheet deletes), so the engine receives
  one key. A document holding no keys has no playable ticks (`Generation::playable_ticks`) and no
  artwork.

App parity (D13 limits unchanged) on these documents with onion skins and after playback, in a
1,440×900 window, 2026-10-24: the web build (headless Chromium) and Electron on WebGPU, each
`deep-seventeen`, `deep-twenty-four`, `frame-draft-add`, `frame-draft-update`,
`frame-draft-sheet` (also with the draft enabled in the app, `--frame-draft`) and
`empty-animation`: 14 runs and 120 steps, every one drawn by the engine, no solid pixel, mean
difference at most 0.049 levels (web) and 0.036 (Electron). The engine's thumbnail and export document sync
(`engineDocument`) accepted `deep-twenty-four` and `frame-draft-sheet` in the web build, and
the thumbnail drawn was the engine's.

**Pictures that arrive after the frame.** Pictures and drawing cels decode on the engine's
workers after a document opens, and the stage uploads them a slice at a time (8 MiB a
frame) when it draws. A still frame drawn before its pictures arrived used to stay without
them until something else drew (URIEL 3 opened at tick 44: its drawing cel missing, 23,783
solid pixels in app parity). The stage now notes the atlas places it has uploaded
(`styk_engine::Uploaded`) and, after each frame, whether that frame samples a place not
filled yet while pictures are still on their way (`Stage::pictures_pending`: looked up only
then); the interface draws again on the next frame when the missing pictures are decoded and
wait for upload, or once the engine's progress counter advances when they are still decoding
(`waitForPictures` in `engine-stage.mjs`: one `Atomics.waitAsync` at a time, dropped when
another frame is drawn, a timeout without progress waiting again without drawing, at most a
minute). A picture that cannot be decoded ends the waiting once nothing else is pending.
The document's other pictures are taken in while the stage is idle (`Stage::upload_pictures`,
`uploadRemainingPictures`), and workers decode them only while the ones waiting are under a budget
([memory.md](memory.md)).
Measured opening URIEL 3 at tick 44 in Electron: 9 and 13 extra frames in two runs, all within
the first 1.3 s, none afterwards; the cel is there.

## Thumbnails, library previews and the camera monitor

The other places the editor draws pictures use the same GPU renderer as the stage, so they show what the
stage shows. Where no GPU path serves them (a stage on WebGL2 for thumbnails, a worker without a GPU
device or whose canvas gives no pixels for library previews and exports), the CPU rasterizer draws the
same pixels in a worker ([CPU](#cpu-styk-raster), [The CPU paths](#the-cpu-paths)). No picture outside the
stage is drawn by JavaScript renderer code: where the engine cannot draw one (a failed engine, a page
without the engine's worker threads, a stage that gets no GPU device at all), the picture is not drawn.

**Frame thumbnails** (the timeline's filmstrip cards at 320×192, the export dialog's stage and
strip at up to 512×288 and 96×60): `src/engine/engine-thumbnails.mjs` is the object the filmstrip and the export dialog
draw with (`renderThumbnail` resolves `false` for a thumbnail the engine did
not draw, and the filmstrip asks again later). For a thumbnail it brings the engine to the
editor's revision (`src/engine/engine-document.mjs`, the synchronisation exports use), then asks
the stage (`renderThumbnail` in `engine-stage.mjs`, `Stage::prepare_thumbnail` and
`render_thumbnail` in `styk-wasm/src/views.rs`): the tick's frame is prepared on the engine's
workers by an `ExportFrames` pinned to the revision (the interface thread only checks
`ExportFrames::ready`, never evaluates, D7), every picture of the document is uploaded first,
then a renderer of the thumbnails' own, sampling the stage's sprite atlas
(`Renderer::share_sprites`), draws it on the stage's device into an `OffscreenCanvas`, framed as
the filmstrip frames it (`styk_engine::thumbnails::card`: the canvas fitted and centred on a
`#f5f5f5` card, through the scene camera, effects drawn, the document's hidden layers hidden),
and the interface copies that canvas onto the card in the same task. Where the stage cannot draw
thumbnails (a WebGL2 stage cannot present one device to a second canvas; a WebGPU canvas failing the
magenta probe), the preview worker below draws them on the CPU (`Previews::thumbnail`): it holds an
engine handle (an address made when the request is sent, consumed in the worker), pins the revision
with an `ExportFrames`, waits on the engine's progress counter for the frame (prepared on the engine's
workers) and every picture (decoded there once per document lineage: a later revision decodes only
the images and drawing cels the earlier one lacked, `ExportFrames::decode_images_since`), rasterizes
the card with styk-raster and hands it over as an `ImageBitmap`, which the interface draws onto the
card. No copy of the document goes to a thumbnail worker. Thumbnails show parallax layers moved by the camera, as playback does.

**Library previews** (`src/library-files.mjs`, `src/library-hover-preview.mjs`): one preview
worker per page (`src/engine/engine-previews.mjs`, `engine-preview-worker.mjs`) joins the
engine's shared memory and gets a GPU device of its own (WebGPU in the worker, else WebGL2 on its
`OffscreenCanvas`). It opens a library file apart from the open document
(`styk_engine::thumbnails::library`, `styk_wasm::preview::Previews`) and draws it with the stage's
renderer: a saved asset's poster from its saved bytes (tick 0, or the first of fifteen evenly
spaced ticks with artwork, fitted to its bounds with a tenth of margin, on transparency), and the
hover animation (fitted to the union of sixteen sampled frames, grown by every frame drawn). Bounds
are the editor's: `objectBounds` with each item's effect padding
(`styk_eval::drawlist::artwork_bounds`) joined with the generated effects' reach
(`Batch::bounds`, `generatorBatchBounds`). Each picture leaves the canvas as an `ImageBitmap`
(`transferToImageBitmap`); nothing is read back. The card's backdrop is chosen in the worker from
sixteen 40-pixel samples by `libraryPreviewMatte` (`src/library-matte.mjs`). Requests run one at a time; one cancelled before it starts is never sent. The
worker stays between hovers and is released after five idle minutes (its device destroyed, its
memory and thread stack freed, then it ends; terminated if it does not answer within 5 s and is outside the engine, [threading](threading.md#ending-a-worker)). A worker
that gets no GPU device, or whose canvas fails the probe, draws the same pictures with the CPU
rasterizer (`Previews::create_cpu`) and puts them on a 2D `OffscreenCanvas` to hand them over the
same way; a file the engine cannot read shows no preview. The worker's
first answer says which (`EnginePreviewWorker.stats.backend`, `cpu`, `gpuRefusal`).

**Other pictures** (`src/engine/engine-pictures.mjs`): the preview worker also draws what the interface needs
beyond the stage. `sketch` (`Previews::sketch`) opens a small document the interface built, as a library
file is opened (`json` is the editor's own document form), draws its frame at a tick placed as a
`Placement` says (the canvas fitted on a card, the canvas through its scene camera at a zoom and pan, the
artwork fitted with a margin, or a given matrix) on transparency, a colour or the document's own
backgrounds, and says whether the frame has artwork. It draws the effects catalogue's stills
(`src/vfx-preset-preview.mjs`: a figure on a dark stage at a characteristic tick), the asset library's
figure thumbnails, the background dialog's preview and the rig test's pictures (the test editor's pose
framed by the dialog's view, and the examples gallery). `pose` (`Previews::pose`) draws a pose of the open
document, like an edit frame of the stage but through the camera it carries, with the document at the
editor's revision: the parallax monitor (`src/camera-motion-ui.mjs`), which shows how a camera position
moves the layers. Both run in the worker, on its device or the CPU, one request at a time, and hand the
picture over as an `ImageBitmap`; a request cancelled before it starts is never sent. A `sketch` asked with `pixels`
is read back in the worker and handed over as its RGBA pixels, of which the page makes the bitmap: a bitmap of the
worker's GPU canvas costs the page's frames about 25 ms to bring in (measured in the desktop app on 2026-11-15:
twenty new bitmaps painted into canvases cost one frame of 470 to 580 ms), which the Library's cards, many small
pictures at once, cannot pay ([BLOCKS.md](../BLOCKS.md#in-the-library)).

**The camera monitor** (`src/camera-monitor.mjs`, in the Camera inspector): where the engine drew
the stage's frame, `drawCameraMonitor` on the stage (`Stage::render_monitor`) draws that frame
again through the scene camera, on the stage's device with a renderer of the monitor's own: a
prepared playback frame from the cache, or the edit frame encoded again with the camera's parallax
and without onion skins (kept while the frame does not change). The auxiliary worker
draws WebGL2 monitor requests through the engine's CPU path. A picture that arrives from the worker asks the app
for the monitor alone to be painted again (`onMonitorPicture`), never for another scene render.

Prepared playback packets bind generation, cache epoch and exact finite sample. The
native drawing boundary refuses stale or malformed tickets and preserves the scalar
actual shown identity, surface and renderer ownership. A monitor captures that actual
shown ticket and checks its epoch before and after worker preparation; it cannot repair
an old ticket using newer hidden/effect/resource settings. Same-epoch cache eviction
can still be repaired on the worker. Bitmap acceptance checks the native monitor version
again. While cold, the existing accepted bitmap is painted again at the same view,
because the camera inspector clears its canvas before calling the adapter; resized or
moved views never stretch the previous bitmap. There is still one pending request and
one accepted bitmap, and late replacements close without advancing either shown head.

The final prepared-ticket build is 9,817,728 bytes (9,588 KiB, SHA `d155ab99b159`).
Focused native checks pass 140 engine tests and 35 playback/stage/preview JavaScript
tests. Four actual source mutations expose missing ticket/epoch or wait-result guards
and restore byte-exact. The real app checks generation, hidden/effect epochs, malformed
keys, native-boundary refusals and retained worker-monitor pixels while preserving
document/history/selection. Auxiliary cel pixel parity remains separately open; this
identity correction does not change its clipping or sampling policy.

The direct Canvas monitor now has an explicit portable paint context. An actual-Shown
Edit ticket selects `PaintContext::CanvasDirect`; prepared playback and ordinary GPU,
export and library paths keep the Native default. `styk_eval::view::background_bounds`
matches the existing camera-aware background owner without preparing another frame.
GPU and CPU apply the Canvas artboard mask at each root paint/composite, preserving
isolated-child opacity and painter order. Solid rectangle coverage uses the original
matrix classification, including tiny nonzero skew, and transformed backgrounds keep
all four paint corners. General rotated analytic coverage remains separate work.
No primitive kind, draw-list format, stored field or parity threshold changes.

Portable mobile pin additions are `BackgroundBounds`, `background_bounds`,
`styk_render::paint::{PaintContext, CanvasClip, PaintQuad, mask_premultiplied,
background_image_bounds, rect_pixel_area}` and the explicit Renderer/Raster
paint-context setters. The shared private GPU view uniform and shader carry this
context together; clients must rebuild both. The browser-private
`MonitorRequest::direct_canvas` stays in styk-wasm. Current generation/cache epoch/weak frame identity and monitor ticket owners
remain unchanged. Active scene-effects camera-image composition, the full drawing-cel
monitor residual, auxiliary onion, crisp export and complete D7 remain open.

The composed shipping build is 10,124,565 bytes (9,887 KiB, SHA `b155e35fe6a6`).
Shared-type checks pass 743 native tests, 45 focused JavaScript tests and check;
all 3,618 fixture JSON stay byte-stable. The actual adapter passes six direct monitor
cases each on web, default Electron and forced CPU web, plus both tiny-angle cases
on web at DPR 1. Maximum means are .057554, .072203, .057554 and .025180 respectively,
with zero solid pixels and unchanged D13. Four original default Electron cel stage
views remain byte-identical to the preserved prior captures. A separate full cel
monitor diagnostic still fails on web at mean .362844 and Electron at .710108;
these diagnostics are not included in the 24 passing comparisons. The Electron
corner-overlap result varies within D13 from isolated source evidence; its cause
is not established, so no deterministic pixel or performance improvement is claimed.
Logs and source/artifact receipts: `tmp/root-verification-temp/renderer-publication-*`.

The recorded ordinary solid-background camera-monitor correction now splits the
existing root paint from its foreground. `CanvasForeground` omits only the single
resolved solid root fill; the same ready frame and draw list still produce the
foreground on the preview worker. Its 19-scalar descriptor carries the exact solid
rectangle, colour, camera matrix, clip and DPR with that bitmap. SceneFX, non-solid
backgrounds and generated/glyph/depth sources retain their existing routes.

The renderer records a GPU source only after its effect execution succeeds and the
owning composite actually consumes it, including transformed show bounds, clip,
opacity and nested consumption. Hidden, unplaced or clipped sources cannot set the
receipt. A direct source uses the recorded `ImageData` bitmap adaptation; a completed
GPU source keeps its existing GPU bitmap. CPU preparation reuses the pixels already
drawn. GPU direct-source adaptation still draws on both GPU and CPU in the worker;
this is bounded existing work, not a claimed speed improvement.

The monitor records an actual successful paint on its DOM canvas. Only a GPU source
that is this canvas's first successful paint schedules the existing invalidation
once. Document/stage switches and backing-size changes preserve that history, so
empty-to-undo and DPR restore follow the editor's destination. The old nonthreaded
route records success only after `drawImage` completes. Context recovery controls
use synthetic DOM events; they do not certify physical device loss.

Additional mobile pin notes: `PaintContext::CanvasForeground` changes exhaustive enum
matches; `Renderer::root_gpu_source`, `drawlist::plain_solid_background` and the
EditScene/MonitorFrame predicates are portable additions. The public paint helpers
include `PaintQuad::rectangle`, `pixel_area` and `canvas_alpha(matrix, pixel)`.
The DPR monitor argument, `monitor_background`, `monitor_pixels` and completion
callback belong to styk-wasm/browser adapters. Primitive records remain 64 bytes.
Final composed source/artifact and app receipts are recorded with the renderer
milestone in the plan; earlier failing captures above remain historical evidence.

**Home and project pictures** are read from the stage's canvas (`stagePicture` in `src/app.mjs`):
the engine's canvas where the engine draws the scene. They need no path of their own.

**The GPU first, then the CPU.** A thumbnail on the stage's device takes about a millisecond and
samples the stage's own atlas; the CPU takes 3–40 ms in the worker (below) and needs the pictures
decoded for it. So the GPU draws wherever it can, and the CPU where no GPU path exists. The CPU
rasterizer of the time (tiny-skia, since replaced by the GPU's pipeline on the CPU,
[CPU](#cpu-styk-raster)) was tried first for thumbnails and library previews (no device, no shared
atlas, works without a GPU) and dropped, measured in the app: its
edges take three partial-coverage levels where the editor's Canvas 2D takes about 220 and the GPU
about 250 (a library poster: mean difference 0.52 from Canvas 2D on a plain figure, edges only); it
draws no filter effects (such frames had to fall back); and near-coplanar 3D faces resolve
differently from the GPU (15 Guns tick 5 at 512×288: 21 solid pixels against the GPU's picture,
where a receiver face showed through a stock). Drawing on the GPU gives the stage's pixels: an engine
thumbnail equals the engine's export frame of that tick at the canvas's size (`--export-check`
below: 89 of 121 identical, the rest within 2 levels but one pixel at 24, mean ≤ 0.008), and export
frames equal the stage's.

**Testing**: `cargo test -p styk-engine --test thumbnails` (thumbnail frames prepared on workers and
never evaluated by asking, the library fit and wrap-around, a file's own pictures),
`cargo test -p styk-engine --lib` (the card's framing), `cargo test -p styk-eval --test suite -- vfx_layers::`
(`artwork_bounds` with effect padding) and `--test generators` (`Batch::bounds` holds every live
particle), `node --test tests/engine-previews.test.mjs` (which renderer draws a thumbnail, the
preview worker's CPU thumbnails from the engine's document, the thumbnails not drawn, the preview
worker's queue, messages made when sent, cancellation, failure and release, the camera monitor's
one pending request), `tests/camera-monitor-visibility.test.mjs`, `tests/asset-library.browser.mjs`
in the app. Measured when the pictures moved to the
engine (Electron, an RTX 4070 SUPER): a 320×192 thumbnail of an open document took 1.7–7 ms on the stage's
device (the first 1.8–8.8 ms, no worker to start), a library poster 11–34 ms and a hover frame
0.5–2 ms once the preview worker ran, the camera monitor 0.5–0.7 ms of the interface thread. Not
measured: other GPUs, Windows, macOS, a real display, the web build in browsers with WebGPU, packaged
builds.

### The CPU paths

Where no GPU path serves them, thumbnails, library previews and exports are drawn by styk-raster
in their workers, never on the interface thread (D7), with nothing to wait for but the engine's
workers: thumbnails and library previews in the preview worker (`Previews::thumbnail`,
`Previews::create_cpu`), exports in the export worker (`ExportRenderer::create_cpu`,
`styk_export::CpuExport`: tiles of at most 1,024 pixels a side, each drawn when asked for, at most
four waiting, so nothing is drawn ahead). Pictures are the decoded images the engine's workers give
them, shared rather than copied; the preview worker keeps those of the open document's lineage
between thumbnails and lets them go with its idle release (five minutes) or a new document; an
export's go with its worker. A stage that gets no GPU device at all holds no document in the engine: thumbnails and exports
are then not drawn (library previews still use the CPU there).

**Measured** (a parity script since removed with the JavaScript paths it compared against, `--cpu-check`, Electron under Xvfb with
`--use-angle=vulkan`, 2026-10-04, load averages 8–18): each engine thumbnail drawn by the stage's
GPU and again by the preview worker's CPU, each library poster and hover frame by a GPU preview
worker and a CPU one, and an export frame of each tick at the canvas size by a GPU export worker and
a CPU one, compared by D13. Seven repository documents (15 Guns, Vehicles, Impact, Karate, the
effects, explosions and drawing-cel fixtures) and URIEL 3 (private corpus), five frame starts each,
three library files: 140 steps, 139 pass; the one failure is 15 Guns tick 1's export (9 solid
pixels where near-coplanar faces meet, as natively). Times as the interface sees them (the request
until the picture is on the card), medians over the ticks, GPU / CPU: thumbnails at 320×192
2.3–3.8 / 8.9–27.7 ms for the scenes (15 Guns 27.7, URIEL 3 22.8, Vehicles 15.5, Karate 10.2,
Impact 8.9), 1.4–1.9 / 3.5–7.9 ms for the explosions and drawing-cel fixtures, and 1.4 / 153.7 ms
for the effects fixture (fourteen effects on one figure); at 512×288 0.7–4.5 / 6.3–38.1 ms
(effects fixture 272.2 ms); at 96×54 0.7–6.1 / 1.0–20.7 ms (effects fixture 115.7 ms). An export's
first frame, the worker's start included: GPU 420–1,086 ms (its device), CPU 244–768 ms (effects
fixture 1,035 ms).

## Exports

For a document the engine draws, export frames (PNG, PNG and JPEG sequences, GIF, APNG and
video frames) come from the engine: the frame the stage would show at that tick, through the
scene camera, at the export's size and sampling, without onion skins. The encoders (the PNG,
GIF, APNG and ZIP writers, WebCodecs, FFmpeg, the audio mix) receive canvases and PNG frames,
and the GIF writers the frame's RGBA pixels, read from the worker's canvas and transferred
(`renderPixelsTick`: the values a canvas consumer reads back, [GIF export](../gif-export.md)). SVG is the engine's too (below): the frame's draw list written as
vector artwork. A page without the engine's worker threads cannot export.

Composited No smoothing frames preserve the editor's existing `exportSVG` fallback
policy. Active effect scopes (including its broad owner scan), a truthy generator
batch even with zero emitted particles, or visible mesh/depth artwork select smooth
whole-frame output. Nested scene/container effects propagate through the same typed
VFX/geometry owners. Ordinary frames retain crisp edges. The decision is host metadata
on the live draw list, not a serialized primitive-format change.

Mobile pin changes: public `Frame.export_vfx: Vec<bool>`, `geometry::Item.export_vfx:
bool` and `DrawList.composited_export: bool` affect exhaustive struct literals. Frame
and DrawList callers may use Default; Item callers must supply its new field.
`Smoothing::edges_for`, `Raster::set_edges` and `Renderer::set_edges` are additive.
GPU mode changes reset sample-dependent base/additive/depth pipelines and targets
while retaining the list, pictures, glyphs, atlas and effects. Actual retained
Smooth→Crisp→Smooth tests include image, depth and additive primitives.

The 25 Editor/browser policy records preserve the original 22 inputs byte for byte.
Composited synthetic None output is byte-identical to the original smooth output;
CPU/GPU differ by D13 mean 0.0004, maximum 3, zero solids. The plain drawing No smoothing
sampling gap is separate: CPU versus JavaScript mean 0.5124, zero solids, with the
original and corrected CLI output byte-identical. No policy or threshold was expanded
to conceal that existing gap.

**SVG** (`styk_export::svg`, `ExportRenderer::svg`). An SVG export is editable vectors, written from the
frame's draw list: strokes (round caps, `square` for square lines, arcs as SVG arcs, polylines with round
joins), circles and rings, polygons and the triangles of text merged into one path a run, so no
seam shows, linear and radial gradients as SVG gradients, translucent groups as groups with an
opacity, sprites embedded once (a PNG, JPEG or GIF as it is stored, other formats and colour-keyed
sprites as PNG) and used where they appear, a background picture with its edge pixels stretched over
the rest of the view, and one group carrying the scene camera. Frames that have no vector form
become one embedded picture of the frame, drawn by the CPU rasterizer at the output's size: filter
and generated effects, 3D faces, drawing cels, picture faces (`F_FACE`), conic and diamond gradients, and the frames the
document's effects policy composites (`DrawList::composited_export`). The markup differs from
the JavaScript exporter's that this replaced (no `data-object-id` groups, text as triangles rather
than glyph outlines, one element a circle, no edge-extension seams); the picture is the stage's.
An SVG export starts the export worker with `vector` set: it takes no GPU device and no tiles, and
hands over the file as a `Blob`.

**Where it runs.** `src/engine/engine-export.mjs` gives the export a renderer: `EngineExportFrames`,
whose worker is `src/engine/engine-export-worker.mjs`. The worker joins the engine's shared memory like a
preparation worker but keeps its event loop, holds a GPU device of its own (WebGPU in the
worker, else WebGL2 on an `OffscreenCanvas`) and runs `ExportRenderer` (`styk-wasm`): nothing
of an export is evaluated, drawn or read back on the interface thread (D7). `EngineExportFrames` owns what
an export needs around it: one request at a time with a timeout each, progress, revision checks (an edit during
the export cancels it), the retry ladder and the output canvas, so the export dialog and the encoders see
one object. Before the worker starts, the export waits for the engine to hold the export's revision
(`engineDocument` in `engine-document.mjs`: the editor's session publishes every change at its
revision, so this answers at once unless an edit is still on its way) and then asks what only the stage
knows (drawings just published: `prepareExport`).
Starting the worker (its modules, joining the engine, the GPU device and the renderer's
pipelines) took 400–500 ms in Electron, so the export dialog starts one when it opens
(`prewarmExportRenderer`, `ExportDevice`); the export takes it, and a worker no export takes
within a minute is released. A worker that cannot get a GPU device draws the export with the CPU
rasterizer instead ([The CPU paths](#the-cpu-paths)). A document the engine does not draw, a page
without worker threads (not cross-origin isolated) or an engine worker that cannot start the export
fails the export with the reason, decided before the first frame.

**Frames.** `styk_engine::export::ExportFrames` pins the generation of the export's revision
and evaluates ticks as playback does: effects drawn (exports ignore the editor's effects
preview), the session's hidden figures shown, the document's hidden layers hidden, generated
effects with every earlier anchor evaluated. Up to eight following ticks are prepared on the
engine's workers. The pose the editor shows (a PNG of the current frame) crosses as document
chunks and is drawn by an `EditScene` without onion skins. A document whose layout has four
pages or fewer has every picture decoded for the export's device before the first frame; a
larger one keeps only the pages its frames draw from ([Pictures of a long document](#pictures-of-a-long-document)).
Either way an export draws a frame only when every picture it shows is sharp: never a soft copy.

**Settings** (`styk-export`):

| Export setting | Engine |
| --- | --- |
| Size | The canvas scaled to the output: `scale(output / canvas)` then the scene camera (`view::tile_view`); an output of another shape stretches (`ViewParams::stretch`), as `drawExportScene` does. |
| Smooth edges | `Edges::Smooth`: four samples a pixel, analytic shapes covered by distance; sprites to the nearest texel. |
| No smoothing | `Edges::Crisp`: one sample a pixel at its centre, every shape fully in or out (hairlines one solid pixel), lone glyphs from their outlines, layers and drawing cels to the nearest texel; opacity kept. Crisp edges apply to every frame, including those with effects, generated effects or 3D; filtered pixels stay filtered. |
| Smooth sprites | Drawn at twice the width and height, each 2×2 block averaged in premultiplied colour (`pixels::resolve`). |
| Background | The scene's, from the draw list; transparent where the scene has none. |
| Video without alpha | Composited over black by the engine before any rounding (`matte`). |
| Scene effects | The camera image follows the output's density (`ViewParams::camera_limit` unbounded) within the effect surface (3,968 pixels); the stage caps it at 2,048. |

**Memory** (D11). A frame is drawn in equal tiles of at most 2,048 rendered pixels a side
(`tiles::TILE_SIDE`), each the same view shifted by whole pixels: the renderer's targets (frame,
samples, isolation atlas pages, depth) stay those of one tile whatever the output, about the
stage's own. Tiles are read back into at most eight slots of 64 MiB together; the worker keeps
one tile's pixels and the output canvas. The export's device holds its own sprite atlas: the
layout's whole size for a document of four pages or fewer, else a few layers of it. Frames prepared ahead are at most eight draw lists. A GPU out-of-memory
error or a lost device retries the frame with half the tile side, then once with a new worker
and device (the export renderer's ladder), then fails; nothing is written.

Native tools allocate readbacks for at most the tiles in one frame,
and use a two-page soft sprite working set for larger layouts. The visible set may
grow above it; no needed page is evicted. See [native export ownership](memory.md#native-export-ownership)
for decoded copies, exact scratch lifetimes and allocator diagnostics.

**Read-back.** A browser hands a mapped buffer over only when its GPU process gets to it. In
Electron under Xvfb that took 3–5 ms a frame while the page was still and 60–320 ms while the
page repainted (the export dialog's progress repaints every frame), against well under a
millisecond of drawing. So the worker draws the export's next frames ahead into free read-back
slots (at most six frames) while earlier ones are mapped, and puts a frame on its canvas only
when the encoder asks for it; frames drawn ahead for another order (a second GIF pass, the
current pose) are given back unread. WebGL2 (a worker without WebGPU, as headless Chromium here)
completes a read-back only when its device is polled: the worker polls between turns of its event
loop until it does.

**Cancellation and failure.** Cancelling, closing the dialog or a revision change rejects the
pending request at once; the worker is asked to `release`: it destroys the
device, lets the read-backs that rejects settle, frees the renderer and gives back its thread's
stack, then closes ([threading.md](threading.md)). A worker that does
not answer within 5 s is terminated unless it is inside the engine ([threading](threading.md#ending-a-worker)). The save layer is unchanged: a cancelled or failed export
leaves an existing file untouched.

**Why the GPU, measured** (`styk export`, native, RTX 4070 SUPER, 1,920×1,080, Smooth edges, the
median of 10 frames each, the same draw lists, the GPU time including the read-back of the
frame; 2026-10-03, load average 6–7; the CPU column is the tiny-skia rasterizer of the time):

| Document | GPU | CPU (`styk-raster`, tiny-skia) |
| --- | ---: | ---: |
| The start document | 12.6 ms | 14.3 ms |
| Impact-FX-Fight.styk (effects, generated effects, captions) | 13.1 ms | 186.9 ms, without its effects |
| Vehicles-Pivot-3D.styk (3D, text) | 13.6 ms | 409.0 ms |
| 15-Guns-Pivot-3D.styk (3D, text) | 13.7 ms | 444.8 ms |
| generators/explosions.json (generated effects) | 13.3 ms | 258.8 ms |
| hitoshi vs suzu tomiee ssj.piv (private corpus, a Pivot import) | 12.3 ms | 179.8 ms |
| TDD2 URIEL NEMESIS 3.styk (private corpus; effects, drawing cels) | 12.2 ms | 97.6 ms, without its effects |

The CPU rasterizer also draws no filter effects and no camera image, and runs without SIMD in
WebAssembly; WebGPU in a worker draws everything the stage draws with the stage's own renderer. A
native renderer in Electron's main process would have added a second build per platform and an
IPC copy of every frame for what WebGPU in a worker already gives.

### Measured

Recorded 2026-10-03 in Electron under Xvfb (`--use-angle=vulkan`, so WebGPU is the NVIDIA adapter), on a
machine shared with other work, with a parity script since removed with the JavaScript exporter it compared
against.

**Pixels.** Engine export frames against the engine's stage drawing the same tick through the
camera at the same size: **identical, every pixel**, at Smooth edges on all seven documents (21
frames; 1,280×720 for the 16:9 documents and the 960×540 ones, 1,280×640 for URIEL 3, 1,140×630
for hitoshi, each the canvas's own shape).

**Speed** (PNG frames at about 1,920×1,080, the time includes starting the renderer and the first
frame): 20–25 ms a frame for the start document, Impact, Vehicles, 15 Guns and the drawing documents,
41 ms for the explosions fixture, 22–32 ms for URIEL 3. The first frame waits for every picture (URIEL 3:
0.8–0.9 s for its drawing cels). The export's own GPU device costs 52–361 MiB of GPU memory: the
read-back slots (up to 64 MiB), the frame's samples and layer pages, and a second copy of the document's
sprite atlas, the stage keeping its own. Exports through the app (the export dialog opens 1.5 s before each
export): Impact-FX-Fight.styk, 240 frames at 1,920×1,080, PNG sequence 16–19 s, APNG 22–25 s, GIF 53–65 s,
MP4 14–19 s, WebM 15–20 s; the start document's 10 frames at 960×540 took 0.7–1.3 s a format.

**At 4K, Max quality** (measured in the Electron app, 2026-11-01, release engine, RTX 4070 SUPER, Ryzen 5 5500, on a machine other jobs were
using, so the times are directional). The size is the short side 2160 (4320×2160 for the user file and tdd2, 3780×2160 for svr_uriel, 3812×2160 for testingupload), drawn as 6 or 4 tiles of at most 1,906×1,080.
No file timed out. A PNG of one frame took 0.5–2.2 s, nearly all of it the first frame waiting for the document's pictures (tdd2 and the user file 1.3–1.6 s). A whole-file H.264 MP4 took
105–140 ms a frame in the app (259 frames in 27–35 s, 589 in 81–123 s, 1,872 in 256–288 s): the encoder alone, with the app's arguments (`-threads 2`), took 98 ms a frame on real 4K
frames of tdd2 (0.23 processor-seconds a frame), 65 ms with 4 threads and 56 ms with 8, and the output of those differs in bytes, so the thread count was left alone. Before the next native
frame was asked for ahead, the interface waited 84–93 ms a frame for the worker (resolving the tiles 30–45 ms, the PNG 44–59 ms) and then for the pipe; after it, 0.3 ms for tdd2 and svr_uriel
(105 ms a frame for the user file, whose PNGs take the worker 84 ms under load). Resolving a tile that is not over black (PNG, APNG, PNG sequence) took 90–140 ms a frame and now 45–60: opaque pixels
skip the division by their alpha (same bytes, `styk-export` test over every value). The memory of the app and its encoder rose by 1.2–2.8 GiB for the export and stayed flat while a
video of 589 or 1,872 frames went on (the traces are in the result files): the GPU process holds most of it (+1.2–2.5 GiB: the export device's copy of the document's pictures, which a video needs
whole because any frame may use any of them), the encoder 0.7–0.8 GiB, the renderer ±0.2 GiB. Exports of ticks 120–199 of tdd2, 80 frames at 4320×2160, drawn four times (twice with and twice without asking
ahead), came out byte-identical in the last run; an earlier run on the same build had 3 of the 80 frames differ between runs, with or without asking ahead (the nondeterminism the export defect names).

### Pictures of a long document

A document whose layout has more than `styk_engine::ATLAS_PAGES` (four) pages of 4,096² texels (64 MiB each) is not held whole by its
export (`styk_export::resident`, `ExportFrames::decode_cels`, `request_pictures` and `request_cels`). Every page, a drawing cel's too, is given one of at most eight layers (`KEPT_LAYERS`; the texture starts with two and doubles up to that, and grows past
it only for a frame that draws from more pages) when a picture or a cel on it is needed (a cel is loaded whole, every display level of it: the shader blends in the level above): the engine decodes the pictures and cels of the frame about to be drawn
and, ahead of them, of the next six, and the page shown longest ago leaves when another is wanted (`styk_engine::Residency`).
**A frame is drawn only when every picture and every cel it shows is in the texture (and a picture in the picture table)** (`ExportRenderer::pictures_ready`, which the
worker waits on before it draws a frame, one drawn ahead included): there is no soft atlas, a frame whose pictures are not in waits, and one
drawn short of a picture is impossible. A picture the engine cannot decode is not waited for, and a drawing cel it refuses to decode (the memory cannot hold its work) is not shown: its tiles are written over with transparency, because the layer its page took holds another page's pixels (`Resident::upload`, `clear_cel`). Each ask for a cel carries a number, and the engine hands a cel back with the images of the attempt that decoded it (`LandedCel`); an attempt that is not the one awaited (the cel's pages left their layers and it was asked for again before the first ended) is let go whole, so a late refusal or a late set of tiles never touches the newer attempt's places. The frames are the whole layout's to the byte
(the hashes of 40 frames of tdd2 and 41 of the user file at 4320×2160, the whole layout against the resident one, are equal; the Rust
test draws three fixtures both ways). Measured 2026-11-02, release engine, on a machine other jobs were using (directional): a PNG of
one frame of tdd2 at 4K took 0.6–1.0 s in two runs (a third took 14.7 s, which nothing measured explains) instead of 2.0–2.4, and added 0.3 GiB instead of 1.7 (the frame draws from no picture: its first
frame no longer waits for the 20 pages); a whole-file MP4 of tdd2 (589 frames, eight layers, 46 page loads, 38 evictions) ran at 122–134 ms a
frame, as before, with the GPU process +1.3 GiB instead of +1.5 and the whole tree +2.3 GiB instead of +2.5 (ffmpeg is 0.85 of it). Cels paged the same way (2026-11-02, same machine, release): the user file has no pictures but sixteen pages of drawing cels; its frames
use four at a time, so an export keeps four layers instead of eighteen, and the frames are the same to the byte (40 frames of tdd2 and 41 of the user file at 4320×2160,
hashes equal to the build that pinned the sixteen pages; determinism smoke on the user file: 15 ticks, 4 runs, no difference). Added by a 4K PNG of the user file: 0.36 GiB (was 1.9);
by its whole-file video: 2.1 GiB (was 2.7), the encoder 0.55 of it; tdd2 unchanged (image +0.37, video +1.8 with the encoder at 0.83). The 1.5 GiB video target is not met: what remains is
the effect slots and layer pages at 4K, the read-back slots and the encoder. Not done: the page budget is a
constant (eight) rather than from the document's table of what each tick draws (`Residency::set_next_use`).

**A frame that depends on what was drawn before** (found and closed for what the fixtures and the user file show). The verifier saw tick 5
of a document differ from a clean run by one level in a few hundred pixels. The draw lists were equal (hashed), so it was drawing: the effect
slots (`Executor::prepare`) were kept at the largest size any earlier frame had needed and the effect passes address a slot by texel (1 / its
size), the layer pages (`Renderer.page`) likewise grew with the largest layer, and the trilinear particle material atlas (`ensure_materials`)
held only the rows a list had named, so a texel at a row's edge read a neighbour that was there only after some lists. An export now sizes its
slots and pages by each frame alone and loads every material row (`Renderer::set_exact_sizes`, set by `GpuExport`); the textures it replaces
are destroyed, not dropped (a browser frees a dropped texture only when it collects it: with pages sized per frame and dropped, a 4K video of the
user file held 28 GiB). On the user file at 3840×2160 ticks 4, 5, 6 and 8 differed alone and after the frames before them (563 pixels, one level)
and no longer do; `a_frame_is_the_same_alone_and_after_the_frames_before_it` (styk-export) draws the same draw lists alone, after the largest frame and after every frame
before them, on four fixtures with effects and generated effects, and fails without the change.

**Lone glyphs** were the rest of it (frames of two long documents with text differed by order, by one to five levels in a few dozen pixels at the
edges of their glyphs; the draw lists were equal and dropping the glyph records removed every difference). A glyph's mask is kept in an
atlas and sampled at `(place + position in the mask) / atlas side` (prim.wgsl, `K_GLYPH`): the sum rounds with the size of the place, the
place depends on which masks were placed before it, and the bilinear weights of an edge pixel move by a level. An export places each
frame's masks afresh and sizes the atlas pages by that frame's largest mask (`GlyphMasks::prepare`, `exact`), so a mask costs a fill
each frame it is drawn (the stage keeps its masks). The atlas texture takes its layers over from the one before only when the side of its pages is the same: pages of 1,024 texels grown to dozens must not become dozens of pages of 4,096 (`GlyphMasks::grow`; 80 MiB against the 64 MiB budget). `a_frame_of_glyphs_is_the_same_alone_and_after_other_frames` (styk-export) draws
three frames of generated glyphs in four orders against each frame drawn alone and fails without the change (19 pixels, up to five levels).

**Cancellation and failure** (`--cancel`, `--integrity`): on Impact-FX-Fight.styk and TDD2 URIEL
NEMESIS 3.styk, ten exports aborted after their first frame left no export worker, every worker
said it had released its memory and device, and the engine's memory stayed where it was (87 and
364 MiB); the app's PNG-sequence export over an existing file, cancelled from the progress dialog
after two frames and failed in the engine's worker (a frame outside the animation), left the file
byte for byte as it was and no export worker. The GPU memory `nvidia-smi` attributes to the app
went back down on URIEL 3 (393 → 384 → 383 MiB); on Impact, in a later run, the first cancelled
export left it 42 MiB higher (249 → 291 MiB) and the failed one after it did not raise it (291 →
290 MiB). The engine's memory grew with the first export of a session (Impact 79 → 87 and 83 → 90
MiB, the allocator's high-water mark) and not afterwards. Before the
release order was fixed ([threading.md](threading.md)), cancelling URIEL 3's export crashed the
page, twice in two runs; it did not in the two runs since.

## Testing

`node scripts/smoke-export-determinism.mjs` (the desktop app on a real GPU: the same export twice gives the same bytes), `node scripts/probe-webgpu-shared-writes.mjs` (the browser's `writeTexture` with no engine: [Uploads](#uploads));
`cargo test -p styk-export` (settings and their limits, tiles covering every pixel once, the
output view, the 2×2 average against the JavaScript rule, and on a GPU: tiles against the whole
frame by D13 with no seam along tile edges, crisp edges without partly covered pixels, Smooth
sprites as the average of a frame drawn twice as large, the black matte);
`cargo test -p styk-engine --test export`; `cargo test -p styk-render --test glyphs` (crisp
edges fill no glyph mask); `cargo test -p styk-export --test svg` (plain artwork as vectors, what has no
vector form as one picture); `node --test tests/engine-export.test.mjs` (the worker's protocol, the
retry ladder, cancellation, warming, vector exports); `tests/svg-export.browser.mjs` (the SVG decoded in
the browser against the engine's own pixels); `styk export <file>
<ticks> <out> [--size WxH] [--smoothing edges|none|sprites] [--tile N] [--cpu] [--verify N]`
(`--verify N` draws the range N times in a row and fails when a frame differs from the first pass: native wgpu gave
the same bytes in 3,200 renders of tdd2 ticks 183-186 where the browser's WebGPU differs in about 1 in 25).
For the repeatability gate, set `WGPU_BACKEND=vulkan`. DX12 has the independently reproduced
[MSAA driver floor](../native/frame-parity.md#dx12-msaa-repeatability-driver-floor); `--verify` on DX12 remains an exact
diagnostic that may fail, not a guarantee that this backend repeats every frame.

`cargo test -p styk-raster` (the target's samples, the rasterization rules, effect windows
against per-pixel shading; strokes covered by distance, no seams between adjacent triangles,
translucent faces blending in drawing order, filtered layers; each fails on the tiny-skia
rasterizer; on a GPU, six repository documents by D13 against styk-render, the generator
fixture, a box of picture faces in 60 views on every adapter, with their seams, as an onion skin, in a
translucent group and on a raster layer of its own: [GPU](#gpu-styk-render), and a world of chunks of blocks: [Blocks](#blocks)), `styk raster-parity [--export] [--crisp] [--library] [--census] [--ticks N]
[--out dir] --list …` (the CPU against the GPU over a corpus, above);
`cargo test -p styk-render -p styk-raster`; text: `cargo test -p styk-eval --test suite -- text::`
(raster entries, glyph records and their mask layouts against numbers the editor printed,
finer curves for large text; each fails without its rule), `-p styk-render --test glyphs`
(masks draw the glyphs, are kept across frames, give way to triangles past density 8) and
the `styk-draw` unit test of `GlyphMask::layout`; `styk render` prints the rounds, layer
memory and glyph masks of a frame; `styk render` / `styk raster` /
`styk diff` for native comparisons ([D13](decisions/0013-app-parity-rule.md)).

### Native host presentation

A detached `RenderedFrame` composites premultiplied RGBA over its host's pass.
`Renderer::present` still copies the browser surface. Native preparation keys are
world-space inputs; navigation changes only the painter key and drawing view, so
`set_list` receives the same Arc and retains geometry uploads. The native worker
records one `FramePlan`, admits its concrete working-set bound, keeps it while
picture services finish, then consumes it in `render_planned`. The browser/export
`render` entry builds and consumes the same plan internally. See
[native stage](../native/stage.md) for byte and lifetime ownership.
