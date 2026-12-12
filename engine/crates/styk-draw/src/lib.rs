//! The draw-list format: the one representation of a frame that evaluation
//! produces (`styk_eval::drawlist` encodes a scene into it) and every renderer
//! draws (`styk-render` on the GPU, `styk-raster` on the CPU).
//!
//! A [`DrawList`] is view independent: every record is in world units, so
//! panning and zooming change only the renderer's view transform.
//!
//! * [`Prim`]: one fixed-size record (64 bytes, `#[repr(C)]`, the GPU's instance
//!   layout). `kind & 255` is one of the `K_` kinds; the higher bits are `F_`
//!   flags. `color` is RGBA8 with straight alpha; `paint` is the offset of a
//!   paint record in [`DrawList::paints`] or [`NO_PAINT`]. The meaning of `a`,
//!   `b` and `c` per kind is documented on each `K_` constant.
//! * [`Group`]: an isolation layer (a translucent figure, outline or onion skin):
//!   its prims draw into a layer that a [`K_COMPOSITE`] record of the parent
//!   group composites with the group's opacity, at its place in painter order.
//!   Group 0 is the frame. Group ids are given depth first, so a group's
//!   descendants have the ids right after it.
//! * Prims are stored by depth, deepest first ([`Pass`]); within a depth, each
//!   group's prims are one contiguous run, in painter order.
//! * Paint records (`paints`, rows of four `f32`): a head row
//!   `[kind, stop count, 0, 0]`, a geometry row, an extra row, then two rows per
//!   stop: `[offset, 0, 0, 0]` and straight RGBA. [`sample_paint`] is the
//!   reference evaluation every renderer reproduces. The same table holds the
//!   rows of generated-effect draws ([`K_PARTICLE`], [`K_BEAM`]), drawing tiles'
//!   parents ([`F_DRAWING`]), faces' rectangles ([`F_FACE`]) and block palettes
//!   ([`K_BLOCKS`]): [`Prim::paint_record`] says which records name a paint record.

/// A stroked segment with round caps: `a` = (x0, y0, x1, y1), `b.x` = half width.
pub const K_CAPSULE: u32 = 1;
/// A stroked circular arc: `a` = (cx, cy, radius, half width), `b` = (start angle, sweep).
pub const K_ARC: u32 = 2;
/// A filled circle: `a` = (cx, cy, radius).
pub const K_DISC: u32 = 3;
/// A stroked circle: `a` = (cx, cy, radius, half width); with [`F_RING_FILL`], `b.x` holds
/// the bits of an RGBA8 interior drawn under the ring.
pub const K_RING: u32 = 4;
/// A filled triangle: `a` = (x0, y0, x1, y1), `b.xy` = (x2, y2).
pub const K_TRI: u32 = 5;
/// An image over the world quad `o + s·u + t·v`: `a` = (ox, oy, ux, uy), `b` = (vx, vy,
/// atlas layer, drawing level), `c` = atlas uv rectangle (u0, v0, u1, v1). `u` and `v` are
/// free vectors (the quad is any parallelogram); renderers place corner `(s, t)` at
/// `(o + s·u) + t·v` in `f32`, in that order. With [`F_FACE`] it draws one rectangle of the
/// picture.
pub const K_IMAGE: u32 = 6;
/// Composites a child group: `a` = its world bounds, `b.x` = the bits of its id, `color`'s
/// alpha = its opacity.
pub const K_COMPOSITE: u32 = 7;
/// Fills the artboard with `color` or `paint` (a background colour or gradient).
pub const K_FILL_VIEW: u32 = 8;
/// A background picture covering the canvas rectangle [0, a.x] × [0, a.y] (world),
/// edges extended: `a.z` = atlas layer, `c` = atlas uv rectangle.
pub const K_BG_IMAGE: u32 = 9;
/// A stroked segment with square caps (same fields as [`K_CAPSULE`]).
pub const K_BOX: u32 = 10;
/// A whole open or closed polyline, shaded once per pixel (no joint overlap): `b.x` = half
/// width, `b.y`/`b.z` = the bits of its first vertex and vertex count in
/// [`DrawList::points`]; [`F_CLOSED`] closes it.
pub const K_POLYLINE: u32 = 11;
/// A closed [`K_POLYLINE`].
pub const F_CLOSED: u32 = 1 << 10;
/// Starts a depth run (docs/engine/spatial.md): the depth buffer is reset to far over the
/// world rectangle `a` = (x0, y0, x1, y1), which covers every face of the run. Draws no colour.
///
/// A depth run is consecutive depth-tested faces of one figure, as the editor composites
/// them (`paintDepthSurfaces`, `rasterizeMeshGroup`): `K_DEPTH_RESET`, then the run's
/// [`K_TRI`] records with [`F_DEPTH`]. Within the run a face hides what is behind it; the
/// run as a whole sits at its place in painter order, over what was drawn before it.
pub const K_DEPTH_RESET: u32 = 12;
/// A depth-tested [`K_TRI`] of a depth run: `b.zw` and `c.x` hold its corners' depths (larger
/// is nearer), `c.y` and `c.z` the run's smallest depth and depth range; renderers map them to
/// window depths with [`window_depth`] where they rasterize (smaller is nearer; an equal depth
/// keeps the later face). The GPU computes that mapping in its vertex shader, as the editor's
/// mesh raster does, so faces that nearly share a plane resolve as they do in the editor.
pub const F_DEPTH: u32 = 1 << 13;
/// Window depth of the far plane a [`K_DEPTH_RESET`] writes: beyond every face of a run,
/// whose depths lie in [0.0005, 0.9995].
pub const DEPTH_FAR: f32 = 0.9999;

/// Window depth of a face corner at depth `z` (larger is nearer) in a run whose depths
/// span `z_min`..`z_min + range`, as the editor's depth rasters compute it in single
/// precision (`0.9995 - 0.999 * (z - zMin) / range`).
pub fn window_depth(z: f32, z_min: f32, range: f32) -> f32 {
    0.9995 - 0.999 * (z - z_min) / range
}

/// One particle of a generated effect (docs/engine/vfx.md, Generated effects), in its
/// draw's local coordinates. `paint` is the offset of the draw's seven rows in
/// [`DrawList::paints`]: `[m0, m1, m2, m3]` and `[tx, ty, s, shade]`, its transform to the
/// world (`x' = m0·x + m2·y + tx`, `y' = m1·x + m3·y + ty`, a movieclip's placement for
/// effects nested in one, `s` = √|det|) and how much a material's light shades it, then
/// `[softness, stretch, aspect, outline width]` (the width in local units, 0 for none),
/// the outline's straight RGBA, `[erosion edge, rim width, rim amount, white-hot core]`,
/// `[rim colour, shadow depth]` and `[shadow colour, shadow amount]`: a material's rim where it
/// erodes; a white-hot middle that whitens discs and crisp shapes toward their centre (0 none,
/// a spark and a sparkle 0.6 of their own); a crisp shape's cartoon shadow side (where the
/// shape moved `depth` of its size toward the light, up and a little left in the world, does
/// not cover it; an amount of 0 is none). The particle's shape is [`particle_shape`] (`P_*`); `a` = (x, y, size,
/// rotation), `b` = (vx, vy, emission, erosion), `c` = straight RGBA in floats (its colour
/// and opacity), `color` = a material particle's cell (`material << 4 | variant`) or a
/// shape's seed. Emission 0 paints; 1 adds light (the record's premultiplied colour keeps
/// its light and covers `1 − emission` of what is under it): one blend draws both, on any
/// background. Erosion (0–1) is the density a material particle is cut at.
///
/// A trail or arc piece ([`P_SEGMENT`]) has `a` = (x0, y0, x1, y1), `b` = (radius at its
/// start, at its end, emission, opacity at its end), `c.a` = opacity at its start; bit 24
/// of its kind rounds its start, bit 25 its end ([`F_CAP_START`], [`F_CAP_END`]), so a
/// ribbon's pieces meet without overlapping.
///
/// Renderers expand a record into a quad around its shape (its size along the shape's own
/// x, `size · aspect + speed · stretch / 2` along its y, which points along the motion for
/// shapes that follow it) and shade it in the shape's own units: distances for the crisp
/// shapes, a material's density field for the eroding ones.
pub const K_PARTICLE: u32 = 13;
/// A beam of a generated effect, in local coordinates as [`K_PARTICLE`]: `a` = (origin x,
/// origin y, tip x, tip y), `b` = (width, wobble, seed, time), `c` = (opacity, style,
/// strands, ink width); `paint` = the draw's two transform rows, then its core, body and
/// glow colours (straight RGB, how much light each emits), `[head swell, ink RGB]` and the
/// rim colour the body turns to over its outer half (straight RGB, light).
/// Styles: 0 energy, 1 laser, 2 cartoon.
pub const K_BEAM: u32 = 14;
/// A lone solid glyph drawn from its coverage mask ([`GlyphMask`], docs/engine/rendering.md):
/// `b.x` = the bits of its index in [`DrawList::glyphs`], `color` = straight RGBA (the text's
/// colour and opacity). Renderers draw the mask the view calls for
/// ([`GlyphMask::layout`] at the view's raster density) as a quad sampled bilinearly. Where
/// the view allows no mask, they draw the glyph's own triangles instead: the
/// [`F_GLYPH_VECTOR`] [`K_TRI`] records that follow the record.
pub const K_GLYPH: u32 = 15;
/// A [`K_TRI`] of a [`K_GLYPH`] record's glyph, drawn only where the view allows no mask:
/// `b.z` = the bits of the record's index in [`DrawList::glyphs`].
pub const F_GLYPH_VECTOR: u32 = 1 << 15;
/// A chunk of a block layer (docs/BLOCKS.md): [`BLOCK_CHUNK`] by [`BLOCK_CHUNK`] cells, each empty or one block. Every
/// chunk of a world names the world's corner `o` (the top-left corner of chunk (0, 0)) and the world's edges of one
/// chunk, `u` along a row of cells and `v` down a column (any parallelogram: a layer's or a movieclip's transform), and
/// its own place in chunks `(cx, cy)`; its corner `(s, t)` (`s`, `t` in {0, 1}) lies at `(o + (cx + s)·u) + (cy + t)·v`,
/// computed in `f32` in that order by both renderers ([`Blocks::corner`]). `a` = (ox, oy, ux, uy); `b` = (vx, vy, the bits
/// of the chunk's index in [`DrawList::blocks`], the bits of the number of blocks in the palette); `c` = (the size in
/// target pixels of a cell, along the shorter edge, under which a cell is drawn in its block's mean colour rather than
/// sampled ([`BLOCK_MEAN_BELOW`]; 0 never), cx, cy, 0), `cx` and `cy` whole numbers. Cell `(x, y)` covers the chunk's
/// `s` in `[x, x + 1) / 64` and `t` in `[y, y + 1) / 64`; a cell holding 0 is empty, `n` draws block `n − 1` of the
/// palette.
///
/// Why a corner is not written from a neighbour's, as faces are ([`F_FACE`]): in a grid of chunks under a turn, the
/// corner four chunks share would be summed in a different order by each, and `f32` sums of another order differ in the
/// last bit. Here each shared corner is the same arithmetic on the same numbers in every chunk that has it, so chunks meet
/// exactly under any transform: each sample along an edge is covered by exactly one of them (the top-left rule), no gap,
/// no seam and nothing drawn twice.
///
/// `paint` is not a paint record: it is the first of the record's **palette rows** in [`DrawList::paints`],
/// [`BLOCK_ROWS`] a block ([`BlockRow`]): where the block's current frame is in the atlas, its mean colour, its tint. The
/// records of one world share one palette, and an animated block advances by its rows alone, so a list drawn at another
/// tick shares every cell array.
///
/// Each pixel takes the cell under its centre and, in it, the texel of the block's picture under its centre (nearest,
/// never smoothed), clamped inside the chunk, the cell and the frame: cells inside a chunk meet without a gap or a seam at
/// any zoom or turn. A centre exactly on an edge between texels or cells (common at whole zooms of a world on whole units)
/// takes the texel after it: both renderers move the centre's place by [`BLOCK_TIE`] of a target pixel along both edges
/// first ([`Blocks::tie`]), more than graphics cards place it apart by, so they take the same texel. An empty cell draws
/// nothing, and a block whose picture is not in the sprite texture draws its mean
/// colour. `color`'s red, green and blue multiply the blocks (a layer's darken and tint) and its alpha is the opacity;
/// with [`F_TINT`] (an onion skin) a cell's coverage is drawn in that colour.
pub const K_BLOCKS: u32 = 16;
/// Cells along each side of a [`K_BLOCKS`] chunk.
pub const BLOCK_CHUNK: u32 = 64;
/// Cells of a [`K_BLOCKS`] chunk: a [`BlockCells`] array holds this many, row-major.
pub const BLOCK_CELLS: usize = (BLOCK_CHUNK * BLOCK_CHUNK) as usize;
/// Rows of [`DrawList::paints`] per block of a [`K_BLOCKS`] palette ([`BlockRow`]).
pub const BLOCK_ROWS: u32 = 3;
/// Chunks a list names at most ([`DrawList::blocks`]): as many as a document may hold (docs/BLOCKS.md). The renderers
/// draw nothing of a record whose chunk index is past it.
pub const BLOCK_LIST_CHUNKS: usize = 4096;
/// How far, in target pixels, both renderers move a pixel centre's place in a [`K_BLOCKS`] chunk along each edge before
/// they take its cell and texel ([`Blocks::tie`]). A centre exactly on an edge then takes the texel after it everywhere:
/// a graphics card interpolates the place from corners snapped to a 256th of a pixel (up to a 512th apart from where they
/// were placed), a software rasterizer (WARP) from the corners as placed, and the CPU follows the cards, so the three
/// would round a centre on an edge apart. A 256th of a pixel is more than they differ by and too little to see.
pub const BLOCK_TIE: f32 = 1.0 / 256.0;
/// The cell size in target pixels under which the encoder has a [`K_BLOCKS`] record draw its cells in their blocks'
/// mean colours (docs/BLOCKS.md): sixteen texels a cell would alias into noise below it.
pub const BLOCK_MEAN_BELOW: f32 = 2.0;
/// Particle shapes, bits 16–23 of a [`K_PARTICLE`]'s kind. A soft or hard disc (softness:
/// below 0.15 crisp, above it the exponent of its falloff); a streak along the motion; a
/// ring; a rock (a seeded polygon); a trail or arc piece; a material (an eroding noise
/// field of the atlas); then crisp shapes drawn from their distance: square, rhombus (a diamond),
/// star, sparkle (four thin points), spark (a needle), shard, drop, heart, burst, cartoon
/// cloud, snowflake, petal, lightning bolt, cartoon flame, splat, bokeh and cartoon star.
pub const P_DISC: u32 = 0;
pub const P_STREAK: u32 = 1;
pub const P_RING: u32 = 2;
pub const P_ROCK: u32 = 3;
pub const P_SEGMENT: u32 = 4;
pub const P_MATERIAL: u32 = 5;
pub const P_SQUARE: u32 = 6;
pub const P_RHOMBUS: u32 = 7;
pub const P_STAR: u32 = 8;
pub const P_SPARKLE: u32 = 9;
pub const P_SPARK: u32 = 10;
pub const P_SHARD: u32 = 11;
pub const P_DROP: u32 = 12;
pub const P_HEART: u32 = 13;
pub const P_BURST: u32 = 14;
pub const P_CLOUD: u32 = 15;
pub const P_FLAKE: u32 = 16;
pub const P_PETAL: u32 = 17;
pub const P_BOLT: u32 = 18;
pub const P_FLAME: u32 = 19;
pub const P_SPLAT: u32 = 20;
pub const P_BOKEH: u32 = 21;
pub const P_TOON_STAR: u32 = 22;
/// How many particle shapes there are.
pub const P_SHAPES: u32 = 23;
/// A [`P_SEGMENT`] with a round start, a round end.
pub const F_CAP_START: u32 = 1 << 24;
pub const F_CAP_END: u32 = 1 << 25;

/// The shape of a [`K_PARTICLE`] record.
pub const fn particle_shape(kind: u32) -> u32 {
    kind >> 16 & 255
}

/// The kind of a [`K_PARTICLE`] record of `shape`.
pub const fn particle_kind(shape: u32) -> u32 {
    K_PARTICLE | (shape & 255) << 16
}

/// A bit of [`DrawList::materials`] beyond every material: a limit thinned or left out
/// part of the frame's generated effects (docs/engine/vfx.md, "Limits"), which the app can say.
pub const MATERIALS_REDUCED: u32 = 1 << 31;
/// A bit of [`DrawList::materials`]: a material was not generated yet and its particles were
/// drawn as soft discs; the frame should be drawn again once it is.
pub const MATERIALS_PENDING: u32 = 1 << 30;

/// Whether a list's generated effects were reduced by a limit ([`MATERIALS_REDUCED`]).
pub fn effects_reduced(list: &DrawList) -> bool {
    list.materials & MATERIALS_REDUCED != 0
}

/// The noise material atlas the renderers sample for [`P_MATERIAL`] particles
/// (`styk_eval::vfx::generated::atlas`): `MATERIAL_ROWS` materials, each a row of
/// `MATERIAL_COLUMNS` cells of `MATERIAL_CELL` pixels, two channels (density, light),
/// `MATERIAL_LEVELS` box-reduced levels sampled trilinearly, never across a cell's side.
/// 1,024 pixels square: within every device's texture limit.
pub const MATERIAL_CELL: u32 = 256;
pub const MATERIAL_COLUMNS: u32 = 4;
pub const MATERIAL_ROWS: u32 = 4;
pub const MATERIAL_LEVELS: u32 = 4;

/// An image sampled bilinearly (drawings); Pivot sprites sample their nearest texel.
pub const F_SMOOTH: u32 = 1 << 8;
/// A [`K_RING`] with an interior colour.
pub const F_RING_FILL: u32 = 1 << 9;
/// An image drawn in the record's colour through its own coverage (onion tint).
pub const F_TINT: u32 = 1 << 11;
/// A drawing cel tile (`styk_eval::drawing`): straight-alpha texels with a border, filtered
/// by the shader; the record's `b[3]` is its display level. Its `paint` is not a paint
/// record: it is the row of [`DrawList::paints`] naming the tile's **parent**, the tile one
/// level up that covers it (`[atlas layer, x, y, quadrant]`: the parent slot's first texel,
/// past its border, and which quarter of it this tile reduces to, `qx + 2·qy`), or
/// [`NO_PAINT`] when there is none (the last level). Renderers drawing a cel inside a layer
/// the editor paints with Canvas 2D ([`LayerKind`]: entries, nested and raster layers) blend
/// the parent in as Canvas 2D's smoothing samples its reduced levels; elsewhere one level is
/// drawn and the row is unused.
pub const F_DRAWING: u32 = 1 << 12;
/// A [`K_IMAGE`] that draws one rectangle of its picture, a **face** (a side of a box part,
/// docs/BLOCKS.md), over its quad. `c` still names the whole picture's atlas rectangle, so the
/// picture table, residency, the soft copies and the renderers' atlas lookups are the picture's
/// as for any image. Its `paint` is not a paint record: it is the row of [`DrawList::paints`]
/// holding the face's rectangle `[u0, v0, u1, v1]` in texels of the picture as the atlas holds
/// it (the picture's own size unless it was reduced to fit a page, where the encoder scales the
/// rectangle by the same factor), from its top-left corner; [`face_rect`] gives its atlas uv
/// rectangle. A reversed pair (`u0 > u1`, `v0 > v1`) mirrors the face along that axis. Rows are
/// shared within a list, as other rows are.
///
/// A face is sampled at its nearest texel, clamped half a texel inside its rectangle, so faces
/// cut from one picture need no gutter between them; it is never smoothed ([`F_SMOOTH`] is
/// ignored). `color`'s alpha is its opacity and its red, green and blue are unused: a face is
/// flat, no shading or tint of its own ([`F_TINT`] still draws an onion skin's coverage in the
/// tint). A picture that is not in the sprite texture draws the face's part of its soft copy.
///
/// Two faces that meet draw no gap and no seam between them when the corners they share are
/// the same `f32` points in both records, as [`K_IMAGE`] places them (`(o + s·u) + t·v`): the
/// renderers then cover each sample of the shared edge by exactly one of the two (the top-left
/// rule), and each face's samples take its own edge texel. So neighbours are written from one
/// another: the next face's `o` is the previous face's `o + u` summed in `f32`, and a shared
/// edge is the same vector in both (a face anchored at another corner is turned round with a
/// reversed rectangle). Nothing is drawn twice along the edge, so translucent faces and
/// transparent texels show no line either.
///
/// A face's `color` multiplies its picture (premultiplied: each channel by the colour's, then
/// all by its alpha), as a chunk of blocks' colour does: a box part's faces are white, a piece of
/// a broken block (docs/BLOCKS.md "Breaking, placing and drops") takes its layer's shade and its
/// block's tint. With [`F_TINT`] it draws its coverage in the colour, as any picture does.
pub const F_FACE: u32 = 1 << 26;

/// The atlas uv rectangle of a [`F_FACE`] record's face: `row` (its paint row, in texels of the
/// picture) from the corner of `c` (the picture's atlas rectangle), on atlas pages of `page`
/// texels a side. In the order of `row`, so a mirrored face stays reversed. Exact for any face of
/// a picture on a page of a power of two texels.
pub fn face_rect(c: [f32; 4], row: [f32; 4], page: f32) -> [f32; 4] {
    [c[0] + row[0] / page, c[1] + row[1] / page, c[0] + row[2] / page, c[1] + row[3] / page]
}

/// `Prim::paint` of a record drawn in its `color`.
pub const NO_PAINT: u32 = u32::MAX;

/// One GPU primitive (std430, 64 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prim {
    pub kind: u32,
    pub group: u32,
    /// RGBA8, straight alpha.
    pub color: u32,
    /// Offset of a paint record in [`DrawList::paints`] (vec4 units), or `NO_PAINT`.
    pub paint: u32,
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
}

impl Prim {
    /// The paint record ([`sample_paint`]) the record is filled with, or `None` when it is drawn in its `color`. The
    /// `paint` of a drawing tile ([`F_DRAWING`]: its parent), a face ([`F_FACE`]: its rectangle), a generated effect
    /// ([`K_PARTICLE`], [`K_BEAM`]: its draw's rows) and a chunk of blocks ([`K_BLOCKS`]: its palette) names rows of
    /// another meaning.
    pub fn paint_record(&self) -> Option<u32> {
        let kind = self.kind & 255;
        let rows = (kind == K_IMAGE && self.kind & (F_DRAWING | F_FACE) != 0) || kind == K_PARTICLE || kind == K_BEAM || kind == K_BLOCKS;
        (self.paint != NO_PAINT && !rows).then_some(self.paint)
    }

    /// The fields of a [`K_BLOCKS`] record, or `None` for another kind.
    pub fn blocks(&self) -> Option<Blocks> {
        (self.kind & 255 == K_BLOCKS).then(|| Blocks {
            o: [self.a[0], self.a[1]],
            u: [self.a[2], self.a[3]],
            v: [self.b[0], self.b[1]],
            at: [self.c[1], self.c[2]],
            chunk: self.b[2].to_bits(),
            palette: self.paint,
            count: self.b[3].to_bits(),
            mean_below: self.c[0],
        })
    }
}

/// What a [`K_BLOCKS`] record names, field by field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blocks {
    /// The world's corner (the top-left corner of chunk (0, 0)) and its edges of one chunk, along a row of cells (`u`) and
    /// down a column (`v`), in world units: the same in every chunk of a world.
    pub o: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
    /// The chunk's place in the world, in chunks (`cx`, `cy`: whole numbers).
    pub at: [f32; 2],
    /// The chunk's index in [`DrawList::blocks`].
    pub chunk: u32,
    /// The first palette row in [`DrawList::paints`], and the blocks the palette holds.
    pub palette: u32,
    pub count: u32,
    /// Cells smaller than this many target pixels draw their blocks' mean colours ([`BLOCK_MEAN_BELOW`]).
    pub mean_below: f32,
}

impl Blocks {
    /// The record drawing these fields in `group`, `color` (a multiply and the opacity) and `flags` ([`F_TINT`]).
    pub fn record(&self, group: u32, color: u32, flags: u32) -> Prim {
        Prim {
            kind: K_BLOCKS | flags,
            group,
            color,
            paint: self.palette,
            a: [self.o[0], self.o[1], self.u[0], self.u[1]],
            b: [self.v[0], self.v[1], f32::from_bits(self.chunk), f32::from_bits(self.count)],
            c: [self.mean_below, self.at[0], self.at[1], 0.0],
        }
    }

    /// The chunk's corner `(s, t)` (each 0 or 1) in the world: `(o + (cx + s)·u) + (cy + t)·v` in `f32`, in that order, as
    /// both renderers place it. A corner several chunks share is the same arithmetic on the same numbers in each.
    pub fn corner(&self, s: f32, t: f32) -> [f32; 2] {
        let (k, l) = (self.at[0] + s, self.at[1] + t);
        [self.o[0] + k * self.u[0] + l * self.v[0], self.o[1] + k * self.u[1] + l * self.v[1]]
    }

    /// The chunk's four corners in the order a quad is drawn: (0, 0), (1, 0), (0, 1), (1, 1).
    pub fn corners(&self) -> [[f32; 2]; 4] {
        [self.corner(0.0, 0.0), self.corner(1.0, 0.0), self.corner(0.0, 1.0), self.corner(1.0, 1.0)]
    }

    /// Whether the cells draw their blocks' mean colours at `aa` world units a target pixel: a cell, along the chunk's
    /// shorter edge, is smaller than [`Blocks::mean_below`] pixels. Both renderers decide it once a record, in `f32`.
    pub fn in_mean(&self, aa: f32) -> bool {
        let shorter = (self.u[0] * self.u[0] + self.u[1] * self.u[1]).min(self.v[0] * self.v[0] + self.v[1] * self.v[1]).sqrt();
        shorter / (BLOCK_CHUNK as f32 * aa) < self.mean_below
    }

    /// What a pixel centre's place in the chunk is moved by, in cells along `u` and `v`, at `aa` world units a target pixel:
    /// [`BLOCK_TIE`] of a pixel along each edge. `64·aa / (256·|u|)`, `64·aa / (256·|v|)` in `f32`, in that order.
    pub fn tie(&self, aa: f32) -> [f32; 2] {
        let k = BLOCK_CHUNK as f32 * BLOCK_TIE * aa;
        [k / (self.u[0] * self.u[0] + self.u[1] * self.u[1]).sqrt(), k / (self.v[0] * self.v[0] + self.v[1] * self.v[1]).sqrt()]
    }

    /// The palette row of the block a cell holding `value` draws, or `None` for an empty cell or a value past the
    /// palette.
    pub fn row(&self, value: u16) -> Option<u32> {
        (value != 0 && u32::from(value) <= self.count).then(|| self.palette + (u32::from(value) - 1) * BLOCK_ROWS)
    }
}

/// One block of a [`K_BLOCKS`] palette, as its [`BLOCK_ROWS`] rows of [`DrawList::paints`] hold it:
/// `[page, x, y, side]`, `[mean r, g, b, a]`, `[tint r, g, b, frame]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockRow {
    /// The layout page of the block's picture and the texel where the picture starts on it (its atlas entry's place,
    /// past its gutter: where `c` of a [`K_IMAGE`] of it starts), which is how the picture is found in the sprite
    /// texture and in the CPU's pictures; and the side of one frame of it in texels as the atlas holds it. Frames are
    /// square and stacked downwards.
    pub page: u32,
    pub x: u32,
    pub y: u32,
    pub side: u32,
    /// The picture's mean colour, premultiplied, 0 to 1: what a cell draws below [`Blocks::mean_below`] and while the
    /// picture is not in the sprite texture.
    pub mean: [f32; 4],
    /// What the texels' (and the mean's) red, green and blue are multiplied by: a block tinted by a colour map, or
    /// white.
    pub tint: [f32; 3],
    /// The texel row of the picture where the current frame starts (frame × side): an animated block advances here.
    pub frame: u32,
}

impl BlockRow {
    /// The rows, in the order a palette holds them.
    pub fn rows(&self) -> [[f32; 4]; BLOCK_ROWS as usize] {
        [[self.page as f32, self.x as f32, self.y as f32, self.side as f32], self.mean, [self.tint[0], self.tint[1], self.tint[2], self.frame as f32]]
    }

    /// The block whose rows start at `row` of `paints`, if they are there.
    pub fn read(paints: &[[f32; 4]], row: u32) -> Option<BlockRow> {
        let rows = paints.get(row as usize..row as usize + BLOCK_ROWS as usize)?;
        let [place, mean, tint] = [rows[0], rows[1], rows[2]];
        Some(BlockRow { page: place[0] as u32, x: place[1] as u32, y: place[2] as u32, side: place[3] as u32, mean, tint: [tint[0], tint[1], tint[2]], frame: tint[3] as u32 })
    }
}

/// The cells of a [`K_BLOCKS`] chunk ([`BLOCK_CELLS`] values, row-major: cell `(x, y)` is `cells()[y·64 + x]`; 0 for
/// empty, a palette index plus one otherwise), shared with whatever holds them: the document's typed view hands its own
/// chunk to the list, never a copy, so a chunk keeps its identity from list to list and a renderer keeps what it made of
/// it across frames, keyed by the allocation ([`BlockCells::key`]) and holding the handle so that the allocation stays
/// this chunk's. An array of another length draws nothing.
#[derive(Clone)]
pub struct BlockCells(pub std::sync::Arc<dyn AsRef<[u16]> + Send + Sync>);

impl BlockCells {
    /// The cells.
    pub fn cells(&self) -> &[u16] {
        (*self.0).as_ref()
    }

    /// The allocation's identity: equal for two handles of one array, for as long as either is held.
    pub fn key(&self) -> usize {
        std::sync::Arc::as_ptr(&self.0) as *const u8 as usize
    }
}

impl<T: AsRef<[u16]> + Send + Sync + 'static> From<std::sync::Arc<T>> for BlockCells {
    fn from(cells: std::sync::Arc<T>) -> BlockCells {
        BlockCells(cells)
    }
}

impl std::fmt::Debug for BlockCells {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BlockCells({} cells at {:#x})", self.cells().len(), self.key())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub parent: u32,
    pub depth: u32,
    pub opacity: f32,
    /// World-space bounds (x0, y0, x1, y1) of everything drawn in the group.
    pub bounds: [f32; 4],
    /// Index into [`DrawList::layers`] when the group is drawn on a raster of its own
    /// (effects, or artwork holding effects), or [`NO_LAYER`].
    pub layer: u32,
}

/// [`Group::layer`] of a group without a raster of its own.
pub const NO_LAYER: u32 = u32::MAX;

/// The effects a layer runs, as the encoder resolved them (`styk_eval`'s
/// `Vec<Arc<vfx::Effect>>`). The format does not interpret them: a renderer that
/// filters downcasts them, one that does not ignores them.
pub type Effects = std::sync::Arc<dyn std::any::Any + Send + Sync>;

/// A group drawn the way the editor draws artwork with effects: on its own
/// raster, filtered, then composited (docs/engine/vfx.md, Rendering).
#[derive(Clone)]
pub struct EffectLayer {
    /// Filters run in order; `None` for a layer that only holds filtered artwork.
    pub effects: Option<Effects>,
    pub kind: LayerKind,
}

impl std::fmt::Debug for EffectLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EffectLayer").field("filtered", &self.effects.is_some()).field("kind", &self.kind).finish()
    }
}

/// The scene camera as the camera image applies it (`Camera` in styk_eval::doc).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub angle: f64,
    pub is_default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LayerKind {
    /// Top-level artwork (an object, a movieclip instance or a connected run)
    /// rasterized on a world-aligned grid anchored at `bounds`, at the editor's
    /// raster density for the view (`rasterObject`), then resampled.
    Entry {
        /// `objectBounds` with every effect's padding: x, y, width, height (world units).
        bounds: [f64; 4],
        /// The effects' coordinate domain: `objectBounds` without effect padding.
        domain: [f64; 4],
        /// What effect sizes are multiplied by (the owner's absolute scale).
        scale: f64,
        /// The largest effect padding of one item, which caps the raster density.
        padding: f64,
        /// This entry is one current published drawing image, whose direct Canvas
        /// presentation filters on the destination's pixel grid. Onion rasters
        /// retain the ordinary world grid. A renderer's explicit presentation
        /// policy decides whether this eligibility is used.
        single_drawing: bool,
    },
    /// Artwork inside an entry, filtered on the entry's own pixel grid (`withVfx`).
    Nested { bounds: [f64; 4], domain: [f64; 4], scale: f64 },
    /// Top-level artwork without effects that the editor still draws from a raster of
    /// its own (`requiresCompatibilityTexture`, `rasterObject`): an object or movieclip
    /// instance holding depth-tested 3D faces (docs/engine/spatial.md) or text
    /// (docs/engine/rendering.md). Rasterized like an [`LayerKind::Entry`], on a grid
    /// anchored at `bounds` (`objectBounds`, x, y, width, height) at the editor's raster
    /// density for the view, then resampled.
    Raster { bounds: [f64; 4] },
    /// The camera image: everything but onion skins, drawn through the scene's
    /// camera at the camera preview's density, filtered, then projected onto the
    /// camera rectangle (`CameraVfx`). `canvas` is the scene's size.
    Camera { canvas: [u32; 2], camera: Option<CameraPose> },
}

/// A glyph the editor's WebGPU renderer draws from a mask of its own
/// (`glyphTextureDescriptor`): an object holding one text
/// segment with one visible character, solid, without effects, outline or movieclip.
/// The mask is the glyph's path filled on a grid in glyph space whose sides are powers
/// of two, at least 1.25 times the view's raster density plus two texels of padding;
/// it is drawn as a quad, sampled bilinearly, in the text's colour and opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphMask {
    /// The glyph's bounds in glyph space (`glyph.bounds`): left, top, right, bottom.
    pub bounds: [f64; 4],
    /// Glyph space to world: a glyph point `p` lands at
    /// `origin + R(angle)·(scale.x·(p.x + offset.x), scale.y·(p.y + offset.y))`: the
    /// text's start, angle and scales (`scale.x` negative when mirrored) and the
    /// character's offset from the text's lower-left corner.
    pub origin: [f64; 2],
    pub angle: f64,
    pub scale: [f64; 2],
    pub offset: [f64; 2],
}

/// The mask of a [`GlyphMask`] for one raster density: its size in texels, where its
/// texels land (`x' = m0·u + m2·v + m4`, `y' = m1·u + m3·v + m5`, texel units) and how
/// glyph space maps onto it (`u = g0·x + g2`, `v = g1·y + g3`, the editor's
/// `setTransform(scaleX, 0, 0, scaleY, -left·scaleX, -top·scaleY)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphMaskLayout {
    pub width: u32,
    pub height: u32,
    pub to_world: [f64; 6],
    pub from_glyph: [f64; 4],
}

impl GlyphMask {
    /// The largest mask side the editor allows (`glyphTextureDescriptor`'s default).
    pub const MAX_DIMENSION: f64 = 4096.0;
    /// The largest raster density at which the editor uses masks (`rasterResolution(scale) <= 8`).
    pub const MAX_RESOLUTION: f64 = 8.0;

    /// The mask at raster density `resolution` (`rasterResolution` of the view), or `None`
    /// where the editor draws the object's raster instead: a density above
    /// [`GlyphMask::MAX_RESOLUTION`], a mask that would exceed `max_dimension`, or a
    /// degenerate placement. The arithmetic is `glyphTextureDescriptor`'s, in its order.
    pub fn layout(&self, resolution: f64, max_dimension: f64) -> Option<GlyphMaskLayout> {
        let [left, top, right, bottom] = self.bounds;
        let [xs, ys] = self.scale;
        if resolution > Self::MAX_RESOLUTION || !(right > left && bottom > top) || ![left, top, right, bottom].iter().all(|v| v.is_finite()) {
            return None;
        }
        if ![xs, ys, self.angle, resolution, self.offset[0], self.offset[1]].iter().all(|v| v.is_finite()) || xs == 0.0 || ys == 0.0 || resolution <= 0.0 {
            return None;
        }
        let (span_x, span_y) = (right - left, bottom - top);
        let required_x = span_x * xs.abs() * resolution + 4.0;
        let required_y = span_y * ys.abs() * resolution + 4.0;
        if required_x > max_dimension || required_y > max_dimension {
            return None;
        }
        let dimension = |required: f64| max_dimension.min(2f64.powf((8f64.max((required - 4.0) * 1.25 + 4.0)).log2().ceil()));
        let (width, height) = (dimension(required_x), dimension(required_y));
        let (scale_x, scale_y) = ((width - 4.0) / span_x, (height - 4.0) / span_y);
        let (mask_left, mask_top) = (left - 2.0 / scale_x, top - 2.0 / scale_y);
        let (sin, cos) = self.angle.sin_cos();
        let px = (self.offset[0] + mask_left) * xs;
        let py = (self.offset[1] + mask_top) * ys;
        let x = self.origin[0] + px * cos - py * sin;
        let y = self.origin[1] + px * sin + py * cos;
        // `axes` over the whole mask, per texel.
        let axes = [width / scale_x * xs * cos, width / scale_x * xs * sin, -height / scale_y * ys * sin, height / scale_y * ys * cos];
        Some(GlyphMaskLayout {
            width: width as u32,
            height: height as u32,
            to_world: [axes[0] / width, axes[1] / width, axes[2] / height, axes[3] / height, x, y],
            from_glyph: [scale_x, scale_y, -mask_left * scale_x, -mask_top * scale_y],
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pass {
    pub depth: u32,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, Default)]
pub struct DrawList {
    /// ExportSVG's whole-frame Canvas fallback: No smoothing still composites
    /// effects, generated artwork and 3D smoothly. Host metadata, not a prim flag.
    pub composited_export: bool,
    pub prims: Vec<Prim>,
    pub paints: Vec<[f32; 4]>,
    /// Polyline vertices referenced by `K_POLYLINE` records.
    pub points: Vec<[f32; 2]>,
    pub groups: Vec<Group>,
    /// Prim ranges per depth, deepest first; the last pass (depth 0) is the frame.
    pub passes: Vec<Pass>,
    /// Number of leading root prims that are background fills (drawn unclipped by figures).
    pub background_prims: u32,
    /// Raster layers of the groups that have one ([`Group::layer`]).
    pub layers: Vec<EffectLayer>,
    /// The particle material rows [`P_SPRITE`] particles sample, one bit per row.
    pub materials: u32,
    /// The effect clips (the top-level document's, by identity, sorted) whose generated effects a limit thinned or left out
    /// of this frame (docs/engine/vfx.md, "Limits"); [`MATERIALS_REDUCED`] says that any was. The app shows a notice on
    /// each of them for the frame on show.
    pub reduced_effects: Vec<std::sync::Arc<str>>,
    /// The glyphs [`K_GLYPH`] records draw, by index.
    pub glyphs: Vec<GlyphInstance>,
    /// The cells of the chunks [`K_BLOCKS`] records draw, by index: each chunk once, however many records draw it (the
    /// onion skins of keys that share it), so a list names at most as many as a document holds ([`BLOCK_LIST_CHUNKS`]).
    pub blocks: Vec<BlockCells>,
}

/// One [`K_GLYPH`] record's glyph: where its mask is laid out and what fills it.
#[derive(Clone, Debug)]
pub struct GlyphInstance {
    pub mask: GlyphMask,
    /// The glyph's triangles in glyph space (even-odd resolved, no overlaps), shared by
    /// every instance of one glyph drawn at one tessellation level: renderers key the masks
    /// they keep by this allocation.
    pub triangles: std::sync::Arc<[[f32; 2]]>,
}

impl DrawList {
    /// What the list itself holds; the cell arrays of [`DrawList::blocks`] are shared with the document, not counted.
    pub fn bytes(&self) -> usize {
        self.prims.len() * std::mem::size_of::<Prim>()
            + self.paints.len() * 16
            + self.points.len() * 8
            + self.groups.len() * std::mem::size_of::<Group>()
            + self.layers.len() * (std::mem::size_of::<EffectLayer>() + 64)
            + self.glyphs.len() * std::mem::size_of::<GlyphInstance>()
            + self.blocks.len() * std::mem::size_of::<BlockCells>()
    }

    /// The pictures the [`K_BLOCKS`] records draw from: the blocks their chunks' cells hold, as `(page, x, y)` atlas
    /// places ([`BlockRow`]), each once, in no particular order. Each chunk is read once per palette, however many records
    /// draw it. What a renderer must hold (or a residency keep) for the list's blocks to draw sharp.
    pub fn block_pictures(&self) -> Vec<(u32, u32, u32)> {
        let mut read = std::collections::HashSet::new();
        let mut places = std::collections::HashSet::new();
        for blocks in self.prims.iter().filter_map(Prim::blocks) {
            let Some(cells) = self.blocks.get(blocks.chunk as usize).map(BlockCells::cells).filter(|c| c.len() == BLOCK_CELLS) else { continue };
            if !read.insert((blocks.palette, blocks.count, cells.as_ptr() as usize)) {
                continue;
            }
            let mut held = [0u64; 64];
            for &value in cells.iter().filter(|&&v| v < 4096) {
                held[usize::from(value >> 6)] |= 1 << (value & 63);
            }
            for value in (1..4096u16).filter(|&v| held[usize::from(v >> 6)] >> (v & 63) & 1 != 0) {
                if let Some(row) = blocks.row(value).and_then(|row| BlockRow::read(&self.paints, row)) {
                    places.insert((row.page, row.x, row.y));
                }
            }
        }
        places.into_iter().collect()
    }
}

pub fn rgba8(rgb: [u8; 3], alpha: f64) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgb[0] as u32 | (rgb[1] as u32) << 8 | (rgb[2] as u32) << 16 | a << 24
}

/// RGBA8 (straight) from a Pivot ARGB integer.
pub fn argb8(raw: u32) -> u32 {
    let (a, r, g, b) = (raw >> 24, raw >> 16 & 255, raw >> 8 & 255, raw & 255);
    r | g << 8 | b << 16 | a << 24
}

/// Paint record kinds (the first value of a record's head row).
pub const P_LINEAR: f32 = 0.0;
pub const P_RADIAL: f32 = 1.0;
pub const P_ANGULAR: f32 = 2.0;
pub const P_DIAMOND: f32 = 3.0;
pub const P_RADIAL_RING: f32 = 4.0;


/// Shared handle for a draw list produced on a worker thread.
pub type SharedDrawList = std::sync::Arc<DrawList>;

/// The straight RGBA of paint record `offset` at world point `w`: the reference
/// evaluation (`paint_at` in styk-render's prim.wgsl does the same in `f32`).
pub fn sample_paint(paints: &[[f32; 4]], offset: u32, w: [f32; 2]) -> [f32; 4] {
    let row = |i: u32| paints.get(i as usize).copied().unwrap_or([0.0; 4]);
    let head = row(offset);
    let g = row(offset + 1);
    let (kind, count) = (head[0], head[1] as u32);
    let t = if kind == P_LINEAR {
        let d = [g[2] - g[0], g[3] - g[1]];
        ((w[0] - g[0]) * d[0] + (w[1] - g[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)
    } else if kind == P_RADIAL {
        (w[0] - g[0]).hypot(w[1] - g[1]) / g[2].max(1e-12)
    } else if kind == P_ANGULAR {
        let turns = ((w[1] - g[1]).atan2(w[0] - g[0]) - g[2]) / (2.0 * std::f32::consts::PI);
        turns - turns.floor()
    } else if kind == P_DIAMOND {
        let (u, v) = ((w[0] - g[0]) / g[3].max(1e-12), (w[1] - g[1]) / g[3].max(1e-12));
        let (cs, sn) = (g[2].cos(), g[2].sin());
        (u * cs + v * sn).abs() + (-u * sn + v * cs).abs()
    } else {
        ((w[0] - g[0]).hypot(w[1] - g[1]) - g[2]) / (g[3] - g[2]).max(1e-12)
    }
    .clamp(0.0, 1.0);
    let base = offset.saturating_add(3);
    let max_stops = (paints.len().saturating_sub(base as usize) / 2) as u32;
    let count = count.min(max_stops);
    let (mut prev_offset, mut prev) = (row(base)[0], row(base + 1));
    if t <= prev_offset {
        return prev;
    }
    for i in 1..count {
        let (o, col) = (row(base + i * 2)[0], row(base + i * 2 + 1));
        if t < o {
            let f = (t - prev_offset) / (o - prev_offset).max(1e-12);
            return [0, 1, 2, 3].map(|k| prev[k] + (col[k] - prev[k]) * f);
        }
        prev_offset = o;
        prev = col;
    }
    prev
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linear_paint_interpolates_between_its_stops() {
        let paints = vec![[P_LINEAR, 2.0, 0.0, 0.0], [0.0, 0.0, 10.0, 0.0], [0.0; 4], [0.0; 4], [1.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0]];
        assert_eq!(sample_paint(&paints, 0, [-5.0, 0.0]), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(sample_paint(&paints, 0, [5.0, 3.0]), [0.5, 0.0, 0.5, 1.0]);
        assert_eq!(sample_paint(&paints, 0, [20.0, 0.0]), [0.0, 0.0, 1.0, 1.0]);
    }

    /// `glyphTextureDescriptor` on the same three items: plain,
    /// mirrored at a large scale, and reversed and mirrored by the object's flag at a
    /// quarter-octave density. Expected numbers printed by the editor's own function.
    #[test]
    fn glyph_masks_are_laid_out_as_the_editor_lays_them_out() {
        use std::f64::consts::PI;
        let bounds = [0.5859375, 10.68359375, 31.162109375, 26.23046875];
        let (left, bottom, width) = (-3.25, 2.5, 40.75);
        let offset = [1.25 - left, -0.75 - bottom];
        let mask = |start: [f64; 2], end: [f64; 2], angle: f64, ys: f64, reverse: bool, mirror: bool| GlyphMask {
            bounds,
            origin: if reverse { end } else { start },
            angle: angle + if reverse { PI } else { 0.0 } - if mirror { PI } else { 0.0 },
            scale: [(end[0] - start[0]).hypot(end[1] - start[1]) / width * if mirror { -1.0 } else { 1.0 }, ys],
            offset,
        };
        let cases = [
            (mask([100.0, 50.0], [180.0, 70.0], 20f64.atan2(80.0), 1.5, false, false), 0.5, (64, 32, [105.68340140318618, 61.197407935312526], [64.02862985685071, 16.00715746421268, -6.464007506548696, 25.856030026194784])),
            (
                mask([1095.0865478515625, -342.3170166015625], [-1200.0, 300.0], 2.91361312482548, 60.0, false, true),
                0.5,
                (2048, 1024, [907.4258268119008, 157.2079183415732], [-1745.3927877345693, 404.9540393340701, 211.6515252892565, 912.2394392222302]),
            ),
            (
                mask([-20.0, 10.0], [30.0, -40.0], -0.785, -2.0, true, true),
                2.378414230005442,
                (256, 128, [13.900951276616404, -44.221814954907316], [-38.1274515700087, 38.097101741289485, -22.686808232252876, -22.704881542624634]),
            ),
        ];
        for (glyph, resolution, (w, h, at, axes)) in cases {
            let layout = glyph.layout(resolution, GlyphMask::MAX_DIMENSION).expect("a mask");
            assert_eq!((layout.width, layout.height), (w, h));
            let m = layout.to_world;
            let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.abs().max(1.0);
            assert!(close(m[4], at[0]) && close(m[5], at[1]), "{m:?} against {at:?}");
            let whole = [m[0] * w as f64, m[1] * w as f64, m[2] * h as f64, m[3] * h as f64];
            assert!(whole.iter().zip(axes).all(|(&a, b)| close(a, b)), "{whole:?} against {axes:?}");
        }
        // Beyond the editor's density or its largest mask, the object's raster is drawn instead.
        let (glyph, ..) = cases[0];
        assert!(glyph.layout(8.0, GlyphMask::MAX_DIMENSION).is_some());
        assert!(glyph.layout(9.51, GlyphMask::MAX_DIMENSION).is_none());
        assert!(cases[1].0.layout(4.0, GlyphMask::MAX_DIMENSION).is_none(), "a mask wider than 4096 texels");
    }

    #[test]
    fn only_records_filled_with_a_paint_name_a_paint_record() {
        let prim = |kind: u32, paint: u32| Prim { kind, paint, ..Default::default() };
        for kind in [K_TRI, K_CAPSULE, K_FILL_VIEW, K_IMAGE, K_IMAGE | F_SMOOTH | F_TINT] {
            assert_eq!(prim(kind, 7).paint_record(), Some(7), "kind {kind}");
            assert_eq!(prim(kind, NO_PAINT).paint_record(), None, "kind {kind}");
        }
        for kind in [K_IMAGE | F_DRAWING, K_IMAGE | F_FACE, K_IMAGE | F_FACE | F_TINT, K_PARTICLE, particle_kind(P_STAR), K_BEAM, K_BLOCKS, K_BLOCKS | F_TINT] {
            assert_eq!(prim(kind, 7).paint_record(), None, "kind {kind}: its rows are not a paint");
        }
        // The flag is a bit of its own, beside every other flag and the particle shapes.
        let others = F_SMOOTH | F_RING_FILL | F_CLOSED | F_TINT | F_DRAWING | F_DEPTH | F_GLYPH_VECTOR | F_CAP_START | F_CAP_END | 255 << 16 | 255;
        assert_eq!(F_FACE & others, 0);
    }

    #[test]
    fn a_face_rectangle_lies_inside_its_picture_in_its_own_order() {
        let page = 4096.0;
        // A 64 × 64 picture at texel (513, 1) of its page; the face 8 × 8 at (8, 8), then mirrored.
        let c = [513.0 / page, 1.0 / page, 577.0 / page, 65.0 / page];
        assert_eq!(face_rect(c, [8.0, 8.0, 16.0, 16.0], page), [521.0 / page, 9.0 / page, 529.0 / page, 17.0 / page]);
        assert_eq!(face_rect(c, [16.0, 8.0, 8.0, 16.0], page), [529.0 / page, 9.0 / page, 521.0 / page, 17.0 / page]);
        assert_eq!(face_rect(c, [0.0, 0.0, 64.0, 64.0], page), c, "the whole picture is its own rectangle");
    }

    #[test]
    fn a_blocks_record_holds_its_fields_in_64_bytes_and_reads_them_back() {
        assert_eq!(std::mem::size_of::<Prim>(), 64, "records stay 64 bytes");
        assert!(K_BLOCKS > K_GLYPH && K_BLOCKS < 256, "a kind of its own in the kind byte");
        let fields = Blocks { o: [-3072.5, 96.25], u: [3072.0, 0.0], v: [0.0, 3072.0], at: [-3.0, 1023.0], chunk: 37, palette: 12, count: 4095, mean_below: BLOCK_MEAN_BELOW };
        let record = fields.record(3, 0x80c0_a0ff, F_TINT);
        assert_eq!(record.kind, K_BLOCKS | F_TINT);
        assert_eq!((record.group, record.color, record.paint), (3, 0x80c0_a0ff, 12));
        assert_eq!(record.blocks(), Some(fields));
        assert_eq!(Prim { kind: K_IMAGE, ..record }.blocks(), None, "only a blocks record has blocks");
        // A cell holds a palette index plus one: 0 and values past the palette draw nothing.
        assert_eq!(fields.row(0), None);
        assert_eq!(fields.row(1), Some(12));
        assert_eq!(fields.row(4095), Some(12 + 4094 * BLOCK_ROWS));
        assert_eq!(Blocks { count: 2, ..fields }.row(3), None);
    }

    #[test]
    fn chunks_that_share_a_corner_compute_it_alike_under_any_transform() {
        // A world turned and squeezed, far from the origin: the corner four chunks share is the same point in each.
        let (s, c) = 0.37f32.sin_cos();
        let world = Blocks { o: [-81_234.56, 40_321.123], u: [3072.0 * c, 3072.0 * s], v: [-2900.25 * s, 2900.25 * c], at: [0.0; 2], chunk: 0, palette: 0, count: 1, mean_below: 2.0 };
        for (cx, cy) in [(-1024.0, -3.0), (0.0, 0.0), (17.0, -999.0), (1022.0, 1022.0)] {
            let chunk = |dx: f32, dy: f32| Blocks { at: [cx + dx, cy + dy], ..world };
            let shared = chunk(0.0, 0.0).corner(1.0, 1.0);
            assert_eq!(chunk(1.0, 0.0).corner(0.0, 1.0), shared);
            assert_eq!(chunk(0.0, 1.0).corner(1.0, 0.0), shared);
            assert_eq!(chunk(1.0, 1.0).corner(0.0, 0.0), shared);
            assert_eq!(chunk(1.0, 0.0).corner(0.0, 0.0), chunk(0.0, 0.0).corner(1.0, 0.0), "an edge's ends too");
        }
        // Upright and on whole units, a corner is exact.
        let upright = Blocks { o: [-512.0, 96.0], u: [256.0, 0.0], v: [0.0, 256.0], ..world };
        assert_eq!(Blocks { at: [-3.0, 2.0], ..upright }.corners(), [[-1280.0, 608.0], [-1024.0, 608.0], [-1280.0, 864.0], [-1024.0, 864.0]]);
    }

    #[test]
    fn cells_smaller_than_the_cutoff_along_the_shorter_edge_draw_their_mean() {
        // 64 cells of 48 units: 48 pixels a cell at one pixel a unit, 2 pixels at 24 units a pixel.
        let upright = Blocks { o: [0.0; 2], u: [3072.0, 0.0], v: [0.0, 3072.0], at: [0.0; 2], chunk: 0, palette: 0, count: 1, mean_below: 2.0 };
        assert!(!upright.in_mean(1.0));
        assert!(!upright.in_mean(23.9), "2.008 pixels a cell is sampled");
        assert!(!upright.in_mean(24.0), "exactly 2 pixels is sampled");
        assert!(upright.in_mean(24.1), "1.99 pixels a cell is its mean");
        // Squeezed to a quarter down its columns: the shorter edge decides.
        let squeezed = Blocks { v: [0.0, 768.0], ..upright };
        assert!(squeezed.in_mean(6.1) && !squeezed.in_mean(5.9));
        // Turned: the length of the edge, not its width on screen.
        let (s, c) = 0.6f32.sin_cos();
        let turned = Blocks { u: [3072.0 * c, 3072.0 * s], v: [-3072.0 * s, 3072.0 * c], ..upright };
        assert!(!turned.in_mean(23.9) && turned.in_mean(24.1));
        assert!(!Blocks { mean_below: 0.0, ..upright }.in_mean(1e6), "a cutoff of 0 always samples");
    }

    #[test]
    fn a_palette_row_round_trips_and_the_list_names_the_pictures_its_cells_hold() {
        let row = |page: u32, x: u32| BlockRow { page, x, y: 33, side: 16, mean: [0.25, 0.5, 0.125, 0.75], tint: [1.0, 0.5, 0.25], frame: 48 };
        let palette: Vec<BlockRow> = vec![row(0, 1), row(0, 19), row(2, 37), row(1, 55)];
        let mut paints = vec![[9.0; 4]];
        paints.extend(palette.iter().flat_map(BlockRow::rows));
        assert_eq!(BlockRow::read(&paints, 1 + BLOCK_ROWS), Some(palette[1]));
        assert_eq!(BlockRow::read(&paints, paints.len() as u32 - 2), None, "rows past the table");
        // Two chunks, the second drawn by two records (an onion skin of a key that shares it): blocks 1 and 3 in the
        // first, block 4 in the second; block 2 is in the palette and in no cell; a value past the palette names nothing.
        let mut first = [0u16; BLOCK_CELLS];
        first[0] = 1;
        first[4095] = 3;
        first[70] = 9;
        let mut second = [0u16; BLOCK_CELLS];
        second[200] = 4;
        let cells: Vec<BlockCells> = vec![std::sync::Arc::new(first).into(), std::sync::Arc::new(second).into()];
        let fields = |chunk: u32| Blocks { o: [0.0; 2], u: [64.0, 0.0], v: [0.0, 64.0], at: [chunk as f32, 0.0], chunk, palette: 1, count: 4, mean_below: 2.0 };
        let list = DrawList {
            prims: vec![fields(0).record(0, !0, 0), fields(1).record(0, !0, 0), fields(1).record(1, 0x80ff_ffff, F_TINT), fields(7).record(0, !0, 0)],
            paints,
            blocks: cells.clone(),
            ..Default::default()
        };
        let mut pictures = list.block_pictures();
        pictures.sort_unstable();
        assert_eq!(pictures, vec![(0, 1, 33), (1, 55, 33), (2, 37, 33)]);
        // A handle is its allocation: clones share the key, another array of the same cells does not.
        assert_eq!(cells[0].key(), cells[0].clone().key());
        assert_ne!(cells[0].key(), BlockCells::from(std::sync::Arc::new(first)).key());
        assert_eq!(cells[1].cells()[200], 4);
    }

    #[test]
    fn colours_pack_as_straight_rgba8() {
        assert_eq!(rgba8([1, 2, 3], 1.0), 0xff03_0201);
        assert_eq!(argb8(0x80_102030), 0x80_302010);
    }
}
