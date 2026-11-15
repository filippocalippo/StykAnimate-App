// StykAnimate primitive shader. One instanced draw per pass covers every
// primitive kind (a software rasterizer draws runs of the simpler kinds with
// `fs_flat` and `fs_vector`, below): the vertex stage expands a record into a quad (or triangle),
// the fragment stage shades it analytically in world units. Nothing here
// depends on the zoom level except the anti-aliasing width, so panning and
// zooming only change the `View` uniform.

struct View {
    m: vec4<f32>,        // world -> screen: x' = m.x*x + m.z*y + t.x
    t: vec4<f32>,        //                  y' = m.y*x + m.w*y + t.y ; t.z = screen px per world unit; t.w = 1 for crisp edges
    inv: vec4<f32>,      // screen -> world (same layout)
    inv_t: vec4<f32>,
    dest: vec4<f32>,     // target width, height, page index, depth
    artboard: vec4<f32>, // screen-space artboard rect (x0, y0, x1, y1)
    canvas_clip: vec4<f32>, // explicit root Canvas clip, already converted by its owner
    background_bounds: vec4<f32>, // world x, y, width, height
    paint_quad0: vec4<f32>, // transformed fill rectangle corners 0, 1
    paint_quad1: vec4<f32>, // transformed fill rectangle corners 2, 3
    orient_quad0: vec4<f32>, // the artboard's corners on a rotated or mirrored view: (0,0), (1,0)
    orient_quad1: vec4<f32>, // then (1,1), (0,1)
    orient_flags: vec4<f32>, // x: the artboard is that quad; y: the frame pass clips to it
};

struct Prim {
    kind: u32,
    group: u32,
    color: u32,
    paint: u32,
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
};

// Per-render placement of an isolation group (effects::record): six texels.
// A group is drawn in a space of its own (the screen's, an effect layer's grid,
// the camera image's) at a place in the atlas, then composited into its parent.
struct Group {
    m: vec4<f32>,       // world -> this group's atlas pixels, linear part (a, b, c, d)
    t: vec2<f32>,       // and its translation
    page: f32,          // atlas layer, or -1 when the group is not drawn
    aa: f32,            // world units per atlas pixel
    clip: vec4<f32>,    // the group's atlas rectangle (x0, y0, x1, y1)
    p: vec4<f32>,       // this group's atlas pixels -> its parent's target, linear part
    pt: vec2<f32>,      // and its translation
    canvas: f32,        // 1 where the editor paints the layer with Canvas 2D (effects::plan)
    show: vec4<f32>,    // the part of the atlas rectangle its composite shows
};

@group(0) @binding(0) var<uniform> view: View;
// Tables read with textureLoad, so the same shader runs where storage buffers do
// not exist (WebGL2): gradient records, isolation group placements, polyline vertices.
@group(0) @binding(1) var paint_table: texture_2d<f32>;
@group(0) @binding(2) var group_table: texture_2d<f32>;
@group(0) @binding(3) var point_table: texture_2d<f32>;
@group(1) @binding(0) var sprites: texture_2d_array<f32>;
@group(1) @binding(1) var linear_sampler: sampler;
@group(2) @binding(0) var layers: texture_2d_array<f32>;
// The particle material atlas (styk-draw MATERIAL_*): coverage and shading, trilinear.
@group(1) @binding(2) var materials: texture_2d<f32>;
@group(1) @binding(3) var material_sampler: sampler;
// Lone glyphs (styk-draw K_GLYPH, glyphs.rs): where each instance is drawn from this frame
// (three texels each), and the atlas of their coverage masks, sampled bilinearly.
@group(0) @binding(4) var glyph_table: texture_2d<f32>;
@group(1) @binding(4) var glyph_masks: texture_2d_array<f32>;
// Where each page of the document's sprite layout lives in the sprite texture (images.rs), for drawing cels' tiles: a
// layer of `sprites`, -1 for a page that is not resident.
@group(1) @binding(5) var page_table: texture_2d<f32>;
// The soft copies of the document's pictures (pictures.rs): one texel to SOFT_SCALE of the atlas page's, four pages to a
// layer in a 2 by 2 square, and which pictures are in `sprites` (a hash table of [corner, page, layer + 1, 0]).
@group(1) @binding(6) var soft_sprites: texture_2d_array<f32>;
@group(1) @binding(7) var picture_table: texture_2d<u32>;
// The cells of the chunks of block layers (styk-draw K_BLOCKS, blocks.rs): a slot of 64 by 64 texels a chunk, BLOCK_SLOTS
// by BLOCK_SLOTS slots a layer (blocks.rs LAYER); slot 0 is this frame's table, the slot of each chunk of the list by its
// index (0: none).
@group(1) @binding(8) var block_cells: texture_2d_array<u32>;

const TABLE_WIDTH: u32 = 1024u;
// Pages of the sprite layout a table has a row for (MAX_PAGES in images.rs).
const MAX_PAGES: u32 = 1024u;
const ATLAS_PAGE: f32 = 4096.0;
const SOFT_PAGE: f32 = 512.0;
// Entries of the picture table read at most to find a picture (PROBES in pictures.rs).
const PICTURE_PROBES: u32 = 16u;
// Cells along a side of a chunk of blocks (styk-draw BLOCK_CHUNK), slots along a side of a layer of `block_cells`
// (blocks.rs LAYER / 64), and rows of the palette per block (BLOCK_ROWS).
const BLOCK_CHUNK: u32 = 64u;
const BLOCK_SLOTS: u32 = 8u;
const BLOCK_ROWS: u32 = 3u;
// How far a pixel centre's place in a chunk is moved, in target pixels, before its cell and texel are taken (styk-draw
// BLOCK_TIE).
const BLOCK_TIE: f32 = 0.00390625;

fn sprite_layer(page: f32) -> i32 {
    let at = u32(max(page, 0.0));
    if (at >= MAX_PAGES) { return -1; }
    return i32(textureLoad(page_table, table_at(at), 0).r);
}

// The layer of `sprites` that holds the picture whose rectangle starts at `corner` (a uv) of `page`, or -1 when only its
// soft copy is in: the same hash and probes as pictures.rs.
fn picture_layer(page: f32, corner: vec2<f32>) -> i32 {
    let pg = u32(max(page, 0.0));
    let xy = (u32(round(corner.y * ATLAS_PAGE)) << 12u) | u32(round(corner.x * ATLAS_PAGE));
    var h = (pg * 0x9E3779B1u) ^ (xy * 0x85EBCA6Bu);
    h = h ^ (h >> 15u);
    let size = textureDimensions(picture_table);
    let mask = size.x * size.y - 1u;
    for (var i = 0u; i < PICTURE_PROBES; i = i + 1u) {
        let slot = (h + i) & mask;
        let e = textureLoad(picture_table, vec2<i32>(i32(slot % TABLE_WIDTH), i32(slot / TABLE_WIDTH)), 0);
        if (e.x == xy && e.y == pg) { return i32(e.z) - 1; }
        if (e.x == 0u) { return -1; }
    }
    return -1;
}

// The soft copy of a picture at `uv` of its page (inset by half a soft texel from its rectangle `rect`, so a
// neighbour's texels are not read).
fn soft_sample(page: f32, rect: vec4<f32>, raw: vec2<f32>) -> vec4<f32> {
    let centre = (rect.xy + rect.zw) * 0.5;
    let reach = max((rect.zw - rect.xy) * 0.5 - vec2<f32>(0.5 / SOFT_PAGE), vec2<f32>(0.0));
    let uv = clamp(raw, centre - reach, centre + reach);
    let pg = u32(max(page, 0.0));
    // A page the soft atlas has no room for draws nothing.
    if (pg >= MAX_PAGES) { return vec4<f32>(0.0); }
    let layer = min(i32(pg >> 2u), i32(textureNumLayers(soft_sprites)) - 1);
    let cell = vec2<f32>(f32(pg & 1u), f32((pg >> 1u) & 1u));
    return textureSampleLevel(soft_sprites, linear_sampler, (cell + uv) * 0.5, layer, 0.0);
}

fn table_at(i: u32) -> vec2<i32> {
    return vec2<i32>(i32(i % TABLE_WIDTH), i32(i / TABLE_WIDTH));
}

fn paint_row(i: u32) -> vec4<f32> {
    return textureLoad(paint_table, table_at(i), 0);
}

fn polyline_point(i: u32) -> vec2<f32> {
    return textureLoad(point_table, table_at(i), 0).xy;
}

// Row `k` of lone glyph `i`: texel axes to the world, then the origin and mask size, then
// the mask's place in the atlas (x, y, page) and 1 where it is drawn from its mask.
fn glyph_row(i: u32, k: u32) -> vec4<f32> {
    return textureLoad(glyph_table, table_at(i * 3u + k), 0);
}

fn group_at(g: u32) -> Group {
    let r0 = textureLoad(group_table, table_at(g * 6u), 0);
    let r1 = textureLoad(group_table, table_at(g * 6u + 1u), 0);
    let r2 = textureLoad(group_table, table_at(g * 6u + 2u), 0);
    let r3 = textureLoad(group_table, table_at(g * 6u + 3u), 0);
    let r4 = textureLoad(group_table, table_at(g * 6u + 4u), 0);
    let r5 = textureLoad(group_table, table_at(g * 6u + 5u), 0);
    return Group(r0, r1.xy, r1.z, r1.w, r2, r3, r4.xy, r4.z, r5);
}

fn affine(m: vec4<f32>, t: vec2<f32>, q: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(m.x * q.x + m.z * q.y + t.x, m.y * q.x + m.w * q.y + t.y);
}

fn affine_inverse(m: vec4<f32>, t: vec2<f32>, q: vec2<f32>) -> vec2<f32> {
    let d = q - t;
    return vec2<f32>(m.w * d.x - m.z * d.y, -m.y * d.x + m.x * d.y) / (m.x * m.w - m.y * m.z);
}

const K_CAPSULE: u32 = 1u;
const K_ARC: u32 = 2u;
const K_DISC: u32 = 3u;
const K_RING: u32 = 4u;
const K_TRI: u32 = 5u;
const K_IMAGE: u32 = 6u;
const K_COMPOSITE: u32 = 7u;
const K_FILL_VIEW: u32 = 8u;
const K_BG_IMAGE: u32 = 9u;
const K_BOX: u32 = 10u;
const K_POLYLINE: u32 = 11u;
const K_DEPTH_RESET: u32 = 12u;
const K_PARTICLE: u32 = 13u;
const K_BEAM: u32 = 14u;
const K_GLYPH: u32 = 15u;
const K_BLOCKS: u32 = 16u;
const F_GLYPH_VECTOR: u32 = 32768u;
const MATERIAL_CELL: f32 = 128.0;
const MATERIAL_COLUMNS: f32 = 8.0;
const MATERIAL_ROWS: f32 = 17.0;
const MATERIAL_MAX_LOD: f32 = 3.0;
const TAU: f32 = 6.28318530718;
const F_CLOSED: u32 = 1024u;
const F_DEPTH: u32 = 8192u;
const DEPTH_FAR: f32 = 0.9999;
const F_SMOOTH: u32 = 256u;
const F_RING_FILL: u32 = 512u;
const F_TINT: u32 = 2048u;
const F_DRAWING: u32 = 4096u;
const F_FACE: u32 = 524288u;
const NO_PAINT: u32 = 0xffffffffu;
const PI: f32 = 3.14159265358979;

struct VsIn {
    @builtin(vertex_index) vertex: u32,
    // One record per instance: (kind, group, colour, paint), then three vec4 of parameters.
    @location(0) head: vec4<u32>,
    @location(1) a: vec4<f32>,
    @location(2) b: vec4<f32>,
    @location(3) c: vec4<f32>,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) aa: f32,
    @location(3) @interpolate(flat) clip: vec4<f32>,
    @location(4) @interpolate(flat) head: vec4<u32>,
    @location(5) @interpolate(flat) a: vec4<f32>,
    @location(6) @interpolate(flat) b: vec4<f32>,
    @location(7) @interpolate(flat) c: vec4<f32>,
    // Canvas 2D drawing sampling: positive blends its parent, negative enlarges with Mitchell.
    @location(8) @interpolate(flat) sampling: f32,
};

fn to_screen(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(view.m.x * p.x + view.m.z * p.y + view.t.x, view.m.y * p.x + view.m.w * p.y + view.t.y);
}

fn to_world(s: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(view.inv.x * s.x + view.inv.z * s.y + view.inv_t.x, view.inv.y * s.x + view.inv.w * s.y + view.inv_t.y);
}

// World -> this pass's target: the screen for the frame, the group's atlas space otherwise.
fn to_target(world: vec2<f32>, g: u32, gr: Group) -> vec2<f32> {
    if (g == 0u) { return to_screen(world); }
    return affine(gr.m, gr.t, world);
}

// Screen pixels to clip space. WGSL lets a compiler reassociate this, and the rasteriser snaps the result to 1/256 pixel before
// it decides which samples a triangle covers, so a different rounding moves the edges of thin triangles by a sample: DX12's
// compiler (FXC) folded `t / size * 2 - 1` into `t * (2 / size) - 1`. The division is a statement of its own here, which keeps
// Direct3D 12 and Vulkan equal on this machine. Nothing in the language guarantees it: tests/clip_position.rs holds both
// backends to the same coverage.
fn clip_pos(t: vec2<f32>) -> vec4<f32> {
    let q = t / view.dest.xy;
    return vec4<f32>(fma(q.x, 2.0, -1.0), fma(q.y, -2.0, 1.0), 0.0, 1.0);
}

fn corner(v: u32) -> vec2<f32> {
    // Two triangles: (0,0) (1,0) (0,1) / (0,1) (1,0) (1,1)
    var c = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    return c[v];
}

fn in_sweep(angle: f32, start: f32, sweep: f32) -> bool {
    var d = angle - start;
    if (sweep >= 0.0) {
        d = d - floor(d / (2.0 * PI)) * 2.0 * PI;
        return d <= sweep;
    }
    d = start - angle;
    d = d - floor(d / (2.0 * PI)) * 2.0 * PI;
    return d <= -sweep;
}

// Hashing and value noise of generated effects, bit-compatible with the editor's.
fn pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn hash2(x: i32, y: i32) -> f32 {
    return f32(pcg((bitcast<u32>(x) * 73856093u) ^ (bitcast<u32>(y) * 19349663u))) * (1.0 / 4294967296.0);
}

fn vnoise(v: vec2<f32>) -> f32 {
    let i = floor(v);
    let f = v - i;
    let u = f * f * (3.0 - 2.0 * f);
    let ix = i32(i.x);
    let iy = i32(i.y);
    return mix(mix(hash2(ix, iy), hash2(ix + 1, iy), u.x), mix(hash2(ix, iy + 1), hash2(ix + 1, iy + 1), u.x), u.y);
}

fn smooth01(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

struct Shaped {
    local: vec2<f32>,
    uv: vec2<f32>,
    prm: vec4<f32>,
};

// One corner `q` (-1..1) of a generated-effect record, in its draw's local units; `px` is the
// target's pixel in those units, `r2` the draw's constants (softness, stretch, aspect, row).
fn particle_corner(p: Prim, kind: u32, q: vec2<f32>, px: f32, r2: vec4<f32>) -> Shaped {
    var o: Shaped;
    if (kind == K_BEAM) {
        let a = p.a.xy;
        let d = p.a.zw - a;
        let len = max(length(d), 1.0);
        let dn = d / len;
        let nn = vec2<f32>(-dn.y, dn.x);
        let w = p.b.x;
        let halo = w * 3.5 + 8.0;
        let lx = mix(-halo, len + halo, q.x * 0.5 + 0.5);
        let ly = q.y * halo;
        o.local = a + dn * lx + nn * ly;
        o.uv = vec2<f32>(lx, ly);
        o.prm = vec4<f32>(len, w, p.b.y, p.b.z);
        return o;
    }
    let shape = (p.kind >> 16u) & 7u;
    let softness = r2.x;
    if (shape == 5u) {
        // A lightning arc segment: a capsule with a glow margin.
        let p0 = p.a.xy;
        let p1 = p.a.zw;
        let r = p.b.x;
        let d = p1 - p0;
        let l = length(d);
        var dn = vec2<f32>(1.0, 0.0);
        if (l > 1e-4) { dn = d / l; }
        let hl = 0.5 * l;
        let e = r + r * 4.0;
        let local = vec2<f32>(q.x * (hl + e), q.y * e);
        o.local = (p0 + p1) * 0.5 + dn * local.x + vec2<f32>(-dn.y, dn.x) * local.y;
        o.uv = local;
        o.prm = vec4<f32>(hl, r, px, 0.0);
        return o;
    }
    let centre = p.a.xy;
    let sz = p.a.z;
    let rot = p.a.w;
    let vel = p.b.xy;
    let cr = vec2<f32>(cos(rot), sin(rot));
    if (shape == 1u) {
        let sp = length(vel);
        var d = vec2<f32>(1.0, 0.0);
        if (sp > 1e-4) { d = vel / sp; }
        let hl = 0.5 * sp * r2.y;
        let rr = max(sz, px * 0.5);
        let local = vec2<f32>(q.x * (hl + rr + px), q.y * (rr + px));
        o.local = centre - d * hl + d * local.x + vec2<f32>(-d.y, d.x) * local.y;
        o.uv = local;
        o.prm = vec4<f32>(hl, rr, softness, px);
        return o;
    }
    if (shape == 3u) {
        let e = q * (sz * 1.3 + px);
        o.local = centre + vec2<f32>(e.x * cr.x - e.y * cr.y, e.x * cr.y + e.y * cr.x);
        o.uv = q * (1.3 + px / max(sz, 1e-3));
        o.prm = vec4<f32>(p.b.z, px / max(sz, 1e-3), 0.0, 0.0);
        return o;
    }
    if (shape == 6u) {
        // A textured sprite: one atlas cell, scaled along its up axis by aspect and speed.
        let hx = max(sz, px * 0.5);
        let hy = hx * r2.z + 0.5 * length(vel) * r2.y;
        let e = vec2<f32>(q.x * hx, q.y * hy);
        o.local = centre + vec2<f32>(e.x * cr.x - e.y * cr.y, e.x * cr.y + e.y * cr.x);
        let cell = vec2<f32>(f32(p.color & 255u), f32(p.color >> 8u));
        o.uv = vec2<f32>((cell.x + q.x * 0.5 + 0.5) / MATERIAL_COLUMNS, (cell.y + q.y * 0.5 + 0.5) / MATERIAL_ROWS);
        let shade = paint_row(p.paint + 1u).w;
        // Level of detail from the cell's size on screen.
        o.prm = vec4<f32>(shade, clamp(log2(MATERIAL_CELL * px / (2.0 * max(hx, hy))), 0.0, MATERIAL_MAX_LOD), 0.0, 0.0);
        return o;
    }
    if (shape == 7u) {
        let rr = max(sz, px * 0.5);
        let e = q * (rr + px);
        o.local = centre + vec2<f32>(e.x * cr.x - e.y * cr.y, e.x * cr.y + e.y * cr.x);
        o.uv = q * (1.0 + px / rr);
        o.prm = vec4<f32>(px / rr, 0.0, 0.0, 0.0);
        return o;
    }
    // Discs and rings; soft discs may be flattened into ellipses, such as glows on the ground.
    var grow = 1.0;
    if (shape == 2u) { grow = 1.0 + softness * 2.0; }
    let rr = max(sz, px * 0.5);
    var squash = 1.0;
    if (shape == 0u) { squash = r2.z; }
    o.local = centre + q * (rr * grow + px) * vec2<f32>(1.0, squash);
    o.uv = q * (grow + px / rr);
    o.prm = vec4<f32>(softness, px / rr, 0.0, 0.0);
    return o;
}

// What every vertex entry point starts with: the record's attributes for the fragment stage and the placement of its
// group (`gr`, zero for the root). False where the group is not drawn on this page: `out` is then off screen.
fn vertex_start(in: VsIn, out: ptr<function, VsOut>, gr: ptr<function, Group>) -> bool {
    (*out).head = in.head;
    (*out).a = in.a;
    (*out).b = in.b;
    (*out).c = in.c;
    (*out).uv = vec2<f32>(0.0, 0.0);
    (*out).sampling = 0.0;
    let g = in.head.y;
    (*out).clip = vec4<f32>(-1e9, -1e9, 1e9, 1e9);
    // World units per target pixel.
    var aa = 1.0 / max(view.t.z, 1e-12);
    if (g != 0u) {
        *gr = group_at(g);
        if ((*gr).page != view.dest.z) {
            (*out).pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return false;
        }
        aa = (*gr).aa;
        (*out).clip = (*gr).clip;
    }
    (*out).aa = aa;
    return true;
}

fn vertex_prim(in: VsIn) -> Prim {
    return Prim(in.head.x, in.head.y, in.head.z, in.head.w, in.a, in.b, in.c);
}

// A vertex at `world`, carried into this pass's target.
fn placed(out: ptr<function, VsOut>, world: vec2<f32>, g: u32, gr: Group) {
    (*out).world = world;
    (*out).pos = clip_pos(to_target(world, g, gr));
}

// The corner `c` of a segment's or a box's quad, along it and across it with the anti-aliasing margin.
fn segment_corner(p: Prim, aa: f32, margin: f32, c: vec2<f32>) -> vec2<f32> {
    let p0 = p.a.xy;
    let p1 = p.a.zw;
    let hw = max(p.b.x, aa * 0.5);
    var d = p1 - p0;
    let len = length(d);
    if (len > 1e-12) { d = d / len; } else { d = vec2<f32>(1.0, 0.0); }
    let n = vec2<f32>(-d.y, d.x);
    let e = hw + margin;
    let along = mix(-e, len + e, c.x);
    let across = mix(-e, e, c.y);
    return p0 + d * along + n * across;
}

// The corner `c` of the box around an arc's swept part.
fn arc_corner(p: Prim, aa: f32, margin: f32, c: vec2<f32>) -> vec2<f32> {
    let center = p.a.xy;
    let r = p.a.z;
    let hw = max(p.a.w, aa * 0.5);
    let start = p.b.x;
    let sweep = p.b.y;
    var lo = center + r * vec2<f32>(cos(start), sin(start));
    var hi = lo;
    let e2 = center + r * vec2<f32>(cos(start + sweep), sin(start + sweep));
    lo = min(lo, e2);
    hi = max(hi, e2);
    for (var k = 0; k < 4; k = k + 1) {
        let a = f32(k) * PI * 0.5;
        if (in_sweep(a, start, sweep)) {
            let q = center + r * vec2<f32>(cos(a), sin(a));
            lo = min(lo, q);
            hi = max(hi, q);
        }
    }
    let e = hw + margin;
    return mix(lo - vec2<f32>(e), hi + vec2<f32>(e), c);
}

fn polyline_corner(p: Prim, aa: f32, margin: f32, c: vec2<f32>) -> vec2<f32> {
    let e = max(p.b.x, aa * 0.5) + margin;
    return mix(p.a.xy - vec2<f32>(e), p.a.zw + vec2<f32>(e), c);
}

fn disc_corner(p: Prim, margin: f32, c: vec2<f32>) -> vec2<f32> {
    let e = p.a.z + margin;
    return p.a.xy + mix(vec2<f32>(-e), vec2<f32>(e), c);
}

fn ring_corner(p: Prim, aa: f32, margin: f32, c: vec2<f32>) -> vec2<f32> {
    let e = p.a.z + max(p.a.w, aa * 0.5) + margin;
    return p.a.xy + mix(vec2<f32>(-e), vec2<f32>(e), c);
}

// A lone glyph's own triangles draw only where the view gives it no mask.
fn triangle_hidden(p: Prim) -> bool {
    return (p.kind & F_GLYPH_VECTOR) != 0u && glyph_row(bitcast<u32>(p.b.z), 2u).w > 0.5;
}

fn triangle_corner(p: Prim, vi: u32) -> vec2<f32> {
    if (vi == 0u) { return p.a.xy; } else if (vi == 1u) { return p.a.zw; }
    return p.b.xy;
}

// The artboard on screen; a group's whole layer (the camera image's background): K_FILL_VIEW, K_BG_IMAGE.
fn view_fill(out: ptr<function, VsOut>, kind: u32, g: u32, gr: Group, c: vec2<f32>) {
    if (g == 0u) {
        var s = mix(view.artboard.xy, view.artboard.zw, c);
        if (view.orient_flags.x > 0.5) {
            s = mix(mix(view.orient_quad0.xy, view.orient_quad0.zw, c.x), mix(view.orient_quad1.zw, view.orient_quad1.xy, c.x), c.y);
        }
        if (view.inv_t.z > 0.5) {
            if (kind == K_BG_IMAGE || view.inv_t.w > 0.5) {
                // One full-sample paint with independent coverage and clip
                // masks; native artboard MSAA must not clip it a second time.
                s = c * view.dest.xy;
            } else {
                // Keep the complete rotated paint quad and its ordinary
                // native coverage; no geometric-area approximation.
                s = mix(mix(view.paint_quad0.xy, view.paint_quad0.zw, c.x), mix(view.paint_quad1.zw, view.paint_quad1.xy, c.x), c.y);
            }
        }
        (*out).world = to_world(s);
        (*out).pos = clip_pos(s);
    } else {
        let s = mix(gr.clip.xy, gr.clip.zw, c);
        (*out).world = affine_inverse(gr.m, gr.t, s);
        (*out).pos = clip_pos(s);
    }
}

// A picture or a drawing tile (K_IMAGE).
fn image_vertex(out: ptr<function, VsOut>, p: Prim, g: u32, gr: Group, c: vec2<f32>) {
    let aa = (*out).aa;
    if ((p.kind & F_DRAWING) != 0u) {
        // A drawing tile of display level b.w: the view shows one level per cel,
        // floor(-log2(target pixels per cel pixel)) clamped to 0..8 (docs/engine/drawing.md).
        let level = p.b.w;
        let tile_pixels = length(p.a.zw) / (64.0 * aa);
        // The equivalent interval test preserves exact power-of-two boundaries:
        // GPU log2(0.5) can round below 1 and show the preceding level.
        let shown = (level == 0.0 || tile_pixels <= 1.0) && (level == 8.0 || tile_pixels > 0.5);
        if (!shown) {
            (*out).pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return;
        }
        // In a layer the editor paints with Canvas 2D, it draws this level scaled by what
        // remains (between 1 and 1/2) with 'high' smoothing, which Chromium samples from the
        // level's own reductions, trilinearly, at a level of detail of log2(1 / scale) - 1/2
        // (measured): past 2^-1/2, up to half of the next level is blended in.
        if ((g == 0u && view.inv_t.z > 0.5) || (g != 0u && gr.canvas > 0.5)) {
            // Exactly 1× remains bilinear, including fractional translations; any
            // enlargement uses Mitchell (the editor's imageSmoothingQuality 'high').
            if (tile_pixels > 1.0) {
                (*out).sampling = -1.0;
            } else if (p.paint != NO_PAINT) {
                (*out).sampling = clamp(-log2(max(tile_pixels, 1e-30)) - 0.5, 0.0, 0.5);
            }
        }
    }
    (*out).uv = c;
    placed(out, p.a.xy + p.a.zw * c.x + p.b.xy * c.y, g, gr);
}

// A chunk of blocks (K_BLOCKS): its corner, (o + (cx + s)·u) + (cy + t)·v, the same arithmetic on the same numbers in
// every chunk that shares it (styk-draw `Blocks::corner`); whether its cells draw their blocks' mean colours: smaller than
// the record's cutoff along the shorter edge (`Blocks::in_mean`), passed on in `sampling` (1: the mean); and what a pixel
// centre's place is moved by (`Blocks::tie`), passed on where the record carries its place (`c.yz`).
fn blocks_vertex(out: ptr<function, VsOut>, p: Prim, g: u32, gr: Group, c: vec2<f32>) {
    let cell = sqrt(min(dot(p.a.zw, p.a.zw), dot(p.b.xy, p.b.xy))) / (f32(BLOCK_CHUNK) * (*out).aa);
    (*out).sampling = select(0.0, 1.0, cell < p.c.x);
    let k = f32(BLOCK_CHUNK) * BLOCK_TIE * (*out).aa;
    (*out).c = vec4<f32>(p.c.x, k / length(p.a.zw), k / length(p.b.xy), 0.0);
    (*out).uv = c;
    placed(out, p.a.xy + (p.c.y + c.x) * p.a.zw + (p.c.z + c.y) * p.b.xy, g, gr);
}

// An isolated group's composite: the child's shown rectangle, carried into this target by the child's own map.
fn composite_vertex(out: ptr<function, VsOut>, p: Prim, c: vec2<f32>) {
    let child = group_at(bitcast<u32>(p.b.x));
    if (child.page < 0.0) {
        (*out).pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return;
    }
    let a = mix(child.show.xy, child.show.zw, c);
    (*out).uv = a;
    (*out).pos = clip_pos(affine(child.p, child.pt, a));
}

// Every kind. The simpler vertex entry points below hold the kinds of their fragment entry points (`shading.rs`): a
// software rasterizer runs every branch of this one for each vertex, which was a third of a frame of 3,200 segments.
@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let vi = in.vertex;
    let p = vertex_prim(in);
    let kind = p.kind & 255u;
    let g = p.group;
    let aa = out.aa;
    let margin = aa * 1.5;
    let c = corner(vi);
    var world = vec2<f32>(0.0, 0.0);
    if (kind == K_CAPSULE || kind == K_BOX) {
        world = segment_corner(p, aa, margin, c);
    } else if (kind == K_ARC) {
        world = arc_corner(p, aa, margin, c);
    } else if (kind == K_POLYLINE) {
        world = polyline_corner(p, aa, margin, c);
    } else if (kind == K_DISC) {
        world = disc_corner(p, margin, c);
    } else if (kind == K_RING) {
        world = ring_corner(p, aa, margin, c);
    } else if (kind == K_TRI) {
        if (triangle_hidden(p)) {
            out.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return out;
        }
        world = triangle_corner(p, vi);
        if ((p.kind & F_DEPTH) != 0u) {
            // A face of a depth run: its corner's window depth, mapped over the run's depth
            // range in this shader as the editor's mesh raster maps it (styk-draw `F_DEPTH`).
            var d = p.c.x;
            if (vi == 0u) { d = p.b.z; } else if (vi == 1u) { d = p.b.w; }
            out.world = world;
            out.pos = clip_pos(to_target(world, g, gr));
            out.pos.z = 0.9995 - 0.999 * (d - p.c.y) / p.c.z;
            return out;
        }
    } else if (kind == K_DEPTH_RESET) {
        // The run's rectangle at the far depth, before its faces are drawn.
        world = mix(p.a.xy - vec2<f32>(margin), p.a.zw + vec2<f32>(margin), c);
        out.world = world;
        out.pos = clip_pos(to_target(world, g, gr));
        out.pos.z = DEPTH_FAR;
        return out;
    } else if (kind == K_IMAGE) {
        image_vertex(&out, p, g, gr, c);
        return out;
    } else if (kind == K_BLOCKS) {
        blocks_vertex(&out, p, g, gr, c);
        return out;
    } else if (kind == K_GLYPH) {
        // A lone glyph's mask: its texels placed in the world by this frame's table, as the
        // editor's glyph quad places its texture (`glyphTextureShape`).
        let i = bitcast<u32>(p.b.x);
        let r0 = glyph_row(i, 0u);
        let r1 = glyph_row(i, 1u);
        let r2 = glyph_row(i, 2u);
        if (r2.w < 0.5) {
            out.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
            return out;
        }
        let texel = c * r1.zw;
        world = vec2<f32>(r0.x * texel.x + r0.z * texel.y + r1.x, r0.y * texel.x + r0.w * texel.y + r1.y);
        out.uv = texel;
        // The fragment stage reads the mask's place where other kinds carry `a` and `b`.
        out.a = r2;
        out.b = vec4<f32>(r1.zw, 0.0, 0.0);
    } else if (kind == K_PARTICLE || kind == K_BEAM) {
        // Generated effects: expanded in their draw's local units exactly as the editor's
        // vertex shader does (`vs` in vfx-generator-gpu.mjs), then placed by the draw's transform.
        let r0 = paint_row(p.paint);
        let r1 = paint_row(p.paint + 1u);
        let r2 = paint_row(p.paint + 2u);
        let px = aa / max(r1.z, 1e-12);
        let q = c * 2.0 - vec2<f32>(1.0);
        let shaped = particle_corner(p, kind, q, px, r2);
        out.uv = shaped.uv;
        // The fragment stage reads the record's per-instance values (`prm` in
        // vfx-generator-gpu.mjs) where other kinds carry their `a` field.
        out.a = shaped.prm;
        world = affine(r0, r1.xy, shaped.local);
        out.world = world;
        out.pos = clip_pos(to_target(world, g, gr));
        return out;
    } else if (kind == K_COMPOSITE) {
        composite_vertex(&out, p, c);
        return out;
    } else if (kind == K_FILL_VIEW || kind == K_BG_IMAGE) {
        view_fill(&out, kind, g, gr, c);
        return out;
    }
    placed(&out, world, g, gr);
    return out;
}

// Triangles (not of a depth run) and the view's fill.
@vertex
fn vs_flat(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let p = vertex_prim(in);
    if ((p.kind & 255u) == K_FILL_VIEW) {
        view_fill(&out, K_FILL_VIEW, p.group, gr, corner(in.vertex));
        return out;
    }
    if (triangle_hidden(p)) {
        out.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    placed(&out, triangle_corner(p, in.vertex), p.group, gr);
    return out;
}

// Segments, discs, rings and triangles not hidden (`triangle_hidden`): the kinds of `fs_stroke` but the view's fill.
fn stroke_corner(p: Prim, kind: u32, aa: f32, margin: f32, c: vec2<f32>, vi: u32) -> vec2<f32> {
    if (kind == K_CAPSULE) { return segment_corner(p, aa, margin, c); }
    if (kind == K_DISC) { return disc_corner(p, margin, c); }
    if (kind == K_RING) { return ring_corner(p, aa, margin, c); }
    return triangle_corner(p, vi);
}

// Those, boxes, arcs and polylines: the kinds of `fs_vector` but the view's fill.
fn vector_corner(p: Prim, kind: u32, aa: f32, margin: f32, c: vec2<f32>, vi: u32) -> vec2<f32> {
    if (kind == K_BOX) { return segment_corner(p, aa, margin, c); }
    if (kind == K_ARC) { return arc_corner(p, aa, margin, c); }
    if (kind == K_POLYLINE) { return polyline_corner(p, aa, margin, c); }
    return stroke_corner(p, kind, aa, margin, c, vi);
}

@vertex
fn vs_stroke(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let p = vertex_prim(in);
    let kind = p.kind & 255u;
    let c = corner(in.vertex);
    if (kind == K_FILL_VIEW) {
        view_fill(&out, K_FILL_VIEW, p.group, gr, c);
        return out;
    }
    if (kind == K_TRI && triangle_hidden(p)) {
        out.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    placed(&out, stroke_corner(p, kind, out.aa, out.aa * 1.5, c, in.vertex), p.group, gr);
    return out;
}

@vertex
fn vs_vector(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let p = vertex_prim(in);
    let kind = p.kind & 255u;
    let c = corner(in.vertex);
    if (kind == K_FILL_VIEW) {
        view_fill(&out, K_FILL_VIEW, p.group, gr, c);
        return out;
    }
    if (kind == K_TRI && triangle_hidden(p)) {
        out.pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    placed(&out, vector_corner(p, kind, out.aa, out.aa * 1.5, c, in.vertex), p.group, gr);
    return out;
}

@vertex
fn vs_image(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let p = vertex_prim(in);
    image_vertex(&out, p, p.group, gr, corner(in.vertex));
    return out;
}

@vertex
fn vs_blocks(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    let p = vertex_prim(in);
    blocks_vertex(&out, p, p.group, gr, corner(in.vertex));
    return out;
}

@vertex
fn vs_composite(in: VsIn) -> VsOut {
    var out: VsOut;
    var gr: Group;
    if (!vertex_start(in, &out, &gr)) { return out; }
    composite_vertex(&out, vertex_prim(in), corner(in.vertex));
    return out;
}

// Crisp edges (Edges::Crisp, exports without smoothing): a pixel is in or out at its centre.
fn crisp() -> bool {
    return view.t.w > 0.5;
}

fn coverage(d: f32, aa: f32) -> f32 {
    if (crisp()) { return select(0.0, 1.0, d <= 0.0); }
    return clamp(0.5 - d / aa, 0.0, 1.0);
}

fn unpack(c: u32) -> vec4<f32> {
    return unpack4x8unorm(c);
}

// Straight-alpha colour of a paint record at a world position.
fn paint_at(offset: u32, w: vec2<f32>) -> vec4<f32> {
    let head = paint_row(offset);
    let g = paint_row(offset + 1u);
    let kind = u32(head.x);
    let count = u32(head.y);
    var t = 0.0;
    if (kind == 0u) {
        let d = g.zw - g.xy;
        t = dot(w - g.xy, d) / max(dot(d, d), 1e-12);
    } else if (kind == 1u) {
        t = length(w - g.xy) / max(g.z, 1e-12);
    } else if (kind == 2u) {
        let v = w - g.xy;
        let a = atan2(v.y, v.x) - g.z;
        t = fract(a / (2.0 * PI));
    } else if (kind == 3u) {
        let uv = (w - g.xy) / max(g.w, 1e-12);
        let cs = cos(g.z);
        let sn = sin(g.z);
        t = abs(uv.x * cs + uv.y * sn) + abs(-uv.x * sn + uv.y * cs);
    } else {
        t = (length(w - g.xy) - g.z) / max(g.w - g.z, 1e-12);
    }
    t = clamp(t, 0.0, 1.0);
    let base = offset + 3u;
    var prev_offset = paint_row(base).x;
    var prev = paint_row(base + 1u);
    if (t <= prev_offset) { return prev; }
    for (var i = 1u; i < count; i = i + 1u) {
        let o = paint_row(base + i * 2u).x;
        let col = paint_row(base + i * 2u + 1u);
        if (t < o) {
            let f = (t - prev_offset) / max(o - prev_offset, 1e-12);
            return mix(prev, col, f);
        }
        prev_offset = o;
        prev = col;
    }
    return prev;
}

// Bilinear filtering of a drawing tile's straight-alpha texels, premultiplied first:
// `origin` is the top-left texel of the 2×2 footprint, `f` the position within it.
fn tile_bilinear(origin: vec2<i32>, layer: i32, f: vec2<f32>) -> vec4<f32> {
    let t00 = premul(textureLoad(sprites, origin, layer, 0));
    let t10 = premul(textureLoad(sprites, origin + vec2<i32>(1, 0), layer, 0));
    let t01 = premul(textureLoad(sprites, origin + vec2<i32>(0, 1), layer, 0));
    let t11 = premul(textureLoad(sprites, origin + vec2<i32>(1, 1), layer, 0));
    return mix(mix(t00, t10, f.x), mix(t01, t11, f.x), f.y);
}

// Mitchell-Netravali B=C=1/3, evaluated in the same order as styk-raster::shade.
fn mitchell_weight(t: f32) -> f32 {
    let x = abs(t);
    if (x < 1.0) { return ((7.0 / 6.0 * x - 2.0) * x) * x + 8.0 / 9.0; }
    if (x < 2.0) { return ((-7.0 / 18.0 * x + 2.0) * x - 10.0 / 3.0) * x + 16.0 / 9.0; }
    return 0.0;
}

fn tile_mitchell(start: vec2<i32>, layer: i32, t: vec2<f32>) -> vec4<f32> {
    let cell = floor(t);
    let f = t - cell;
    let wx = vec4<f32>(mitchell_weight(f.x + 1.0), mitchell_weight(f.x), mitchell_weight(1.0 - f.x), mitchell_weight(2.0 - f.x));
    let wy = vec4<f32>(mitchell_weight(f.y + 1.0), mitchell_weight(f.y), mitchell_weight(1.0 - f.y), mitchell_weight(2.0 - f.y));
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < 4; j = j + 1) {
        var row = vec4<f32>(0.0);
        for (var i = 0; i < 4; i = i + 1) {
            // Two real neighbour texels on each side, never a neighboring atlas slot.
            let q = clamp(start + vec2<i32>(cell) + vec2<i32>(i - 1, j - 1), start - vec2<i32>(2), start + vec2<i32>(65));
            row = row + premul(textureLoad(sprites, q, layer, 0)) * wx[i];
        }
        sum = sum + row * wy[j];
    }
    // Cubic weights have negative lobes: Canvas clamps the filtered premultiplied colour
    // before opacity/blending, so neither negative coverage nor RGB above alpha survives.
    let alpha = clamp(sum.a, 0.0, 1.0);
    return vec4<f32>(clamp(sum.rgb, vec3<f32>(0.0), vec3<f32>(alpha)), alpha);
}

// Nearest-neighbour sampling through the linear sampler: at a texel's centre the
// filter returns that texel alone. WebGL2 binds one sampler per texture, so the
// sprite atlas cannot have a second, nearest one.
fn texel_centre(uv: vec2<f32>, size: vec2<f32>) -> vec2<f32> {
    return (floor(uv * size) + vec2<f32>(0.5)) / size;
}

fn premul(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb * c.a, c.a);
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-20), 0.0, 1.0);
    return length(pa - ba * h);
}

fn sd_box(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>, hw: f32) -> f32 {
    var d = b - a;
    let len = length(d);
    if (len > 1e-12) { d = d / len; } else { d = vec2<f32>(1.0, 0.0); }
    let n = vec2<f32>(-d.y, d.x);
    let q = p - (a + b) * 0.5;
    let local = abs(vec2<f32>(dot(q, d), dot(q, n))) - vec2<f32>(len * 0.5 + hw, hw);
    return length(max(local, vec2<f32>(0.0))) + min(max(local.x, local.y), 0.0);
}

fn sd_arc(p: vec2<f32>, center: vec2<f32>, r: f32, start: f32, sweep: f32) -> f32 {
    let v = p - center;
    let a = atan2(v.y, v.x);
    if (in_sweep(a, start, sweep) || abs(sweep) >= 2.0 * PI - 1e-6) {
        return abs(length(v) - r);
    }
    let e0 = center + r * vec2<f32>(cos(start), sin(start));
    let e1 = center + r * vec2<f32>(cos(start + sweep), sin(start + sweep));
    return min(length(p - e0), length(p - e1));
}

fn soft(d: f32, s: f32, aa: f32) -> f32 {
    let edge = 1.0 - smooth01(1.0 - aa, 1.0, d);
    return pow(max(1.0 - d, 1e-5), s) * edge;
}

// Material shading: 0.5 keeps the colour, lower darkens, higher lightens.
fn shade_rgb(c: vec3<f32>, s: f32) -> vec3<f32> {
    if (s < 0.5) { return c * (0.25 + 1.5 * s); }
    return mix(c, vec3<f32>(1.0), (s - 0.5) * 1.4);
}

// A generated-effect particle's premultiplied colour (`fs` in vfx-generator-gpu.mjs).
fn particle_color(p: Prim, uv: vec2<f32>, prm: vec4<f32>) -> vec4<f32> {
    let shape = (p.kind >> 16u) & 7u;
    var cov = 0.0;
    if (shape == 0u) {
        cov = soft(length(uv), prm.x, min(prm.y * 1.5, 1.0));
    } else if (shape == 1u) {
        // A tapered streak: full width and brightness at the head, thinning and fading toward the tail.
        let hl = prm.x;
        let t = clamp(uv.x / max(hl, 1e-3) * 0.5 + 0.5, 0.0, 1.0);
        let w = select(1.0, mix(0.3, 1.0, t), hl > 0.5);
        let d = length(vec2<f32>(max(abs(uv.x) - hl, 0.0), uv.y / w)) / prm.y;
        let tail = select(1.0, t * t * (3.0 - 2.0 * t) * 0.9 + 0.1, hl > 0.5);
        cov = soft(d, prm.z, min(prm.w / prm.y * 1.5, 1.0)) * tail;
    } else if (shape == 2u) {
        let d = length(uv);
        let rd = abs(d - 1.0) / max(prm.x, 0.01);
        cov = pow(max(1.0 - rd, 0.0), 1.6) + 0.18 * (1.0 - smooth01(0.0, 1.0, d)) * step(d, 1.0);
    } else if (shape == 3u) {
        let q = abs(uv);
        let d = max(q.x, q.y * (0.55 + 0.6 * prm.x) + q.x * 0.25);
        cov = 1.0 - smooth01(1.0 - min(prm.y * 1.5, 1.0), 1.0, d);
    } else if (shape == 5u) {
        let d = length(vec2<f32>(max(abs(uv.x) - prm.x, 0.0), uv.y));
        let r = prm.y;
        cov = min(clamp(1.0 - (d - r) / prm.z, 0.0, 1.0) + exp(-d / (r * 2.5)) * 0.55, 1.0);
    } else if (shape == 6u) {
        let tex = textureSampleLevel(materials, material_sampler, uv, prm.y);
        if (tex.g <= 0.002) { discard; }
        let rgb = shade_rgb(p.c.rgb, mix(0.5, clamp(tex.r / tex.g, 0.0, 1.0), prm.x));
        let k = tex.g * p.c.a;
        return vec4<f32>(rgb * k, k);
    } else if (shape == 7u) {
        let q = max(abs(uv.x), abs(uv.y));
        let aa = min(prm.x * 1.5, 1.0);
        cov = 1.0 - smooth01(1.0 - aa, 1.0, q);
    }
    let k = cov * p.c.a;
    if (k <= 0.0) { discard; }
    return vec4<f32>(p.c.rgb * k, k);
}

// A beam's premultiplied colour (`beamColor` in vfx-generator-gpu.mjs); `aa` is the pixel in local units.
fn beam_color(p: Prim, uv: vec2<f32>, prm: vec4<f32>, aa: f32) -> vec4<f32> {
    let len = prm.x;
    let w = prm.y;
    if (w <= 0.05) { discard; }
    let t = p.b.w;
    let x = uv.x;
    let style = u32(p.c.y);
    let opacity = p.c.x;
    let c0 = paint_row(p.paint + 3u);
    let c1 = paint_row(p.paint + 4u);
    let wob = (vnoise(vec2<f32>(x * 0.018 - t * 0.55, prm.w)) - 0.5) * 2.0 * prm.z * w * smooth01(0.0, 80.0, x);
    let y = uv.y - wob;
    let ww = w * mix(0.55, 1.0, smooth01(0.0, 70.0, x));
    let d = length(vec2<f32>(max(max(-x, x - len), 0.0), abs(y)));
    if (style == 2u) {
        // Cartoon: a flat body with a lighter core band and crisp edges.
        let body = 1.0 - smooth01(ww - aa, ww + aa, d);
        let core = 1.0 - smooth01(ww * 0.45 - aa, ww * 0.45 + aa, d);
        let a = body * opacity;
        return vec4<f32>(mix(c1.rgb, c0.rgb, core) * a, a);
    }
    var core: f32;
    var body: f32;
    var glow: f32;
    let pulse = 0.8 + 0.4 * vnoise(vec2<f32>(x * 0.035 - t * 1.7, 3.0 + prm.w));
    if (style == 1u) {
        // Laser: a hard, steady core with a tight glow.
        core = 1.0 - smooth01(ww * 0.2 - aa, ww * 0.2 + aa, d);
        body = 1.0 - smooth01(ww * 0.5 - aa, ww * 0.5 + aa, d);
        glow = exp(-d / (ww * 1.1 + 1.0)) * 0.5;
    } else {
        core = 1.0 - smooth01(ww * 0.26, ww * 0.42, d);
        body = 1.0 - smooth01(ww * 0.45, ww, d);
        glow = exp(-d / (ww * 0.9 + 1.0)) * 0.45;
    }
    var rgb = c0.rgb * core + c1.rgb * (body * 0.8 + glow) * select(pulse, 1.0, style == 1u);
    var a = core + body * 0.7 + glow * 0.5;
    if (style == 3u) {
        // Spiral: two strands winding around the beam.
        let period = max(24.0, w * 3.2);
        let inside = step(0.0, x) * step(x, len);
        for (var s = 0u; s < 2u; s = s + 1u) {
            let phase = x / period * TAU - t * 0.35 + f32(s) * 3.14159265;
            let sy = sin(phase) * ww * 0.95;
            let depth = 0.55 + 0.45 * cos(phase);
            let strand = exp(-abs(y - sy) / (ww * 0.1 + 0.6)) * depth * inside;
            rgb = rgb + c0.rgb * strand;
            a = a + strand * 0.8;
        }
    }
    let alpha = clamp(a, 0.0, 1.0) * opacity;
    if (alpha <= 0.0) { discard; }
    return vec4<f32>(min(vec3<f32>(1.0), rgb) * alpha, alpha);
}

// A fragment outside the clip of the group it is drawn in is not drawn.
fn discard_outside_clip(in: VsOut) {
    let pos = in.pos.xy;
    if (pos.x < in.clip.x || pos.y < in.clip.y || pos.x > in.clip.z || pos.y > in.clip.w) {
        discard;
    }
}

// Whether the record is filled with the paint record its `paint` names (styk-draw `Prim::paint_record`): a drawing tile's
// names its parent, a face's its rectangle, a chunk of blocks' its palette and a generated effect's its draw's rows.
fn names_paint(p: Prim) -> bool {
    let kind = p.kind & 255u;
    let rows = (kind == K_IMAGE && (p.kind & (F_DRAWING | F_FACE)) != 0u) || kind == K_PARTICLE || kind == K_BEAM || kind == K_BLOCKS;
    return p.paint != NO_PAINT && !rows;
}

fn is_vector(kind: u32) -> bool {
    return kind == K_CAPSULE || kind == K_BOX || kind == K_ARC || kind == K_POLYLINE || kind == K_DISC || kind == K_RING || kind == K_TRI || kind == K_FILL_VIEW;
}

fn shade_primitive(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = Prim(in.head.x, in.head.y, in.head.z, in.head.w, in.a, in.b, in.c);
    let kind = p.kind & 255u;
    if (kind == K_PARTICLE) {
        return particle_color(p, in.uv, in.a);
    }
    if (kind == K_BEAM) {
        return beam_color(p, in.uv, in.a, in.aa / max(paint_row(p.paint + 1u).z, 1e-12));
    }
    let w = in.world;
    let aa = in.aa;
    var base = unpack(p.color);
    if (names_paint(p)) {
        base = paint_at(p.paint, w);
    }
    if (is_vector(kind)) {
        return shade_vector(p, kind, w, aa, base);
    }
    return shade_sampled(in, p, kind, base);
}

// Hairlines keep a one-pixel footprint and fade with their width (crisp: solid): the half width drawn, and the fade.
fn hairline(width: f32, aa: f32) -> vec2<f32> {
    var hw = width;
    var fade = 1.0;
    if (hw < aa * 0.5) {
        fade = select(max(hw, 0.0) * 2.0 / aa, select(0.0, 1.0, hw > 0.0), crisp());
        hw = aa * 0.5;
    }
    return vec2<f32>(hw, fade);
}

// A stroke at signed distance `d` from its edge, in `base` (straight alpha), premultiplied.
fn stroked(base: vec4<f32>, d: f32, aa: f32, fade: f32) -> vec4<f32> {
    let cov = coverage(d, aa) * fade;
    if (cov <= 0.0) { discard; }
    return premul(base) * cov;
}

// The shapes covered by their distance (segments, boxes, arcs, polylines, discs, rings) and the
// flat ones (triangles, the view's fill), in `base` (straight alpha), premultiplied.
fn shade_vector(p: Prim, kind: u32, w: vec2<f32>, aa: f32, base: vec4<f32>) -> vec4<f32> {
    if (kind == K_BOX) {
        let h = hairline(p.b.x, aa);
        return stroked(base, sd_box(w, p.a.xy, p.a.zw, h.x), aa, h.y);
    }
    if (kind == K_POLYLINE) {
        let h = hairline(p.b.x, aa);
        let start = bitcast<u32>(p.b.y);
        let count = bitcast<u32>(p.b.z);
        var best = 1e30;
        for (var k = 0u; k + 1u < count; k = k + 1u) {
            best = min(best, sd_segment(w, polyline_point(start + k), polyline_point(start + k + 1u)));
        }
        if ((p.kind & F_CLOSED) != 0u && count > 2u) {
            best = min(best, sd_segment(w, polyline_point(start + count - 1u), polyline_point(start)));
        }
        return stroked(base, best - h.x, aa, h.y);
    }
    if (kind == K_ARC) {
        let h = hairline(p.a.w, aa);
        return stroked(base, sd_arc(w, p.a.xy, p.a.z, p.b.x, p.b.y) - h.x, aa, h.y);
    }
    return shade_stroke(p, kind, w, aa, base);
}

// What stick figures are drawn with: segments, discs and rings, and the flat kinds (triangles, the view's fill).
fn shade_stroke(p: Prim, kind: u32, w: vec2<f32>, aa: f32, base: vec4<f32>) -> vec4<f32> {
    if (kind == K_CAPSULE) {
        let h = hairline(p.b.x, aa);
        return stroked(base, sd_segment(w, p.a.xy, p.a.zw) - h.x, aa, h.y);
    }
    if (kind == K_DISC) {
        let cov = coverage(length(w - p.a.xy) - p.a.z, aa);
        if (cov <= 0.0) { discard; }
        return premul(base) * cov;
    }
    if (kind == K_RING) {
        let dist = length(w - p.a.xy);
        let h = hairline(p.a.w, aa);
        let ring = coverage(abs(dist - p.a.z) - h.x, aa) * h.y;
        var out = premul(base) * ring;
        if ((p.kind & F_RING_FILL) != 0u) {
            let fill = premul(unpack(bitcast<u32>(p.b.x))) * coverage(dist - p.a.z, aa);
            out = out + fill * (1.0 - out.a);
        }
        if (out.a <= 0.0) { discard; }
        return out;
    }
    // K_TRI and K_FILL_VIEW.
    return premul(base);
}

// What samples a texture: lone glyphs, pictures and drawing tiles, the background picture, composites.
fn shade_sampled(in: VsOut, p: Prim, kind: u32, base: vec4<f32>) -> vec4<f32> {
    let w = in.world;
    if (kind == K_GLYPH) {
        // The mask sampled bilinearly, clamped to its own texels as an exact texture's edge
        // would be, in the text's colour and opacity (the editor's glyph shader).
        let size = vec2<f32>(textureDimensions(glyph_masks).xy);
        let t = clamp(in.uv, vec2<f32>(0.5), in.b.xy - vec2<f32>(0.5)) + in.a.xy;
        let alpha = textureSampleLevel(glyph_masks, linear_sampler, t / size, i32(in.a.z), 0.0).r * base.a;
        if (alpha <= 0.0) { discard; }
        return vec4<f32>(base.rgb * alpha, alpha);
    }
    if (kind == K_IMAGE) {
        return shade_image(in, p, base);
    }
    if (kind == K_BLOCKS) {
        return shade_blocks(in, p, base);
    }
    if (kind == K_BG_IMAGE) {
        let rect = p.c;
        let size = vec2<f32>(textureDimensions(sprites).xy);
        let texel = 1.0 / size;
        let uv = clamp(w / p.a.xy, vec2<f32>(0.0), vec2<f32>(1.0));
        let layer = picture_layer(p.a.z, rect.xy);
        if (layer < 0) {
            return soft_sample(p.a.z, rect, mix(rect.xy, rect.zw, uv)) * base.a;
        }
        let q = clamp(mix(rect.xy, rect.zw, uv), rect.xy + texel * 0.5, rect.zw - texel * 0.5);
        return textureSampleLevel(sprites, linear_sampler, texel_centre(q, size), layer, 0.0) * base.a;
    }
    if (kind == K_COMPOSITE) {
        return shade_composite(in, p, base);
    }
    return vec4<f32>(0.0);
}

// A picture of the document, a face of one (F_FACE) or a drawing tile (K_IMAGE), in `base`'s opacity (an onion skin's
// sprite: its tint).
fn shade_image(in: VsOut, p: Prim, base: vec4<f32>) -> vec4<f32> {
    let rect = p.c;
    let size = vec2<f32>(textureDimensions(sprites).xy);
    let texel = 1.0 / size;
    var tex: vec4<f32>;
    if ((p.kind & F_DRAWING) != 0u) {
        // A tile on a page the sprite texture has no layer for draws nothing, as styk-raster draws nothing for a tile it does not
        // hold. `textureLoad` with layer -1 is out of bounds, which WGSL leaves to the implementation: one that clamps the index
        // (Chromium on Direct3D 12) would draw the texels of layer 0, another page's tiles and pictures, in the tile's place.
        let layer = sprite_layer(p.b.z);
        if (layer < 0) {
            return vec4<f32>(0.0);
        }
        if (crisp()) {
            // Crisp edges: the nearest texel of the tile, unfiltered.
            let nearest = vec2<i32>(round(rect.xy * size)) + vec2<i32>(clamp(floor(in.uv * 64.0), vec2<f32>(0.0), vec2<f32>(63.0)));
            tex = premul(textureLoad(sprites, nearest, layer, 0));
        } else {
            // Premultiply each straight-alpha texel before filtering. Canvas enlargement
            // uses Mitchell; other sampling is bilinear, optionally blended with a parent.
            let t = in.uv * 64.0 - vec2<f32>(0.5);
            let cell = floor(t);
            let f = t - cell;
            let start = vec2<i32>(round(rect.xy * size));
            let origin = start + vec2<i32>(cell);
            if (in.sampling < 0.0) {
                tex = tile_mitchell(start, layer, t);
            } else {
                tex = tile_bilinear(origin, layer, f);
            }
            if (in.sampling > 0.0) {
                // The parent tile: this tile is the quarter `q` of it, at half its texel density. A parent on a page with no layer
                // is not blended in, as styk-raster blends in no parent it does not hold.
                let parent = paint_row(p.paint);
                let parent_layer = sprite_layer(parent.x);
                if (parent_layer >= 0) {
                    let q = u32(parent.w);
                    let tp = in.uv * 32.0 + vec2<f32>(f32(q & 1u), f32(q >> 1u)) * 32.0 - vec2<f32>(0.5);
                    let cp = floor(tp);
                    let up = tile_bilinear(vec2<i32>(parent.yz) + vec2<i32>(cp), parent_layer, tp - cp);
                    tex = mix(tex, up, in.sampling);
                }
            }
        }
    } else {
        // A picture of the document: from the sprite texture, or its soft copy while that is not in. A face samples the
        // rectangle its paint row names (styk-draw `F_FACE`: texels of the picture from its corner, a reversed pair
        // mirrored), nearest, clamped inside it as a whole picture is inside its own; the picture is still found by `c`.
        var sampled = rect;
        if ((p.kind & F_FACE) != 0u) {
            sampled = rect.xyxy + paint_row(p.paint) * texel.xyxy;
        }
        let raw = mix(sampled.xy, sampled.zw, in.uv);
        let low = min(sampled.xy, sampled.zw);
        let high = max(sampled.xy, sampled.zw);
        let layer = picture_layer(p.b.z, rect.xy);
        if (layer < 0) {
            tex = soft_sample(p.b.z, vec4<f32>(low, high), raw);
        } else if ((p.kind & (F_SMOOTH | F_FACE)) == F_SMOOTH && !crisp()) {
            tex = textureSampleLevel(sprites, linear_sampler, raw, layer, 0.0);
        } else {
            let q = clamp(raw, low + texel * 0.5, high - texel * 0.5);
            tex = textureSampleLevel(sprites, linear_sampler, texel_centre(q, size), layer, 0.0);
        }
    }
    if ((p.kind & F_TINT) != 0u) {
        // An onion skin's sprite: its coverage in the tint colour.
        return vec4<f32>(base.rgb * tex.a, tex.a) * base.a;
    }
    return tex * base.a;
}

// Texel (x, y) of slot `slot` of the cells of block layers.
fn block_texel(slot: u32, x: u32, y: u32) -> u32 {
    let within = slot % (BLOCK_SLOTS * BLOCK_SLOTS);
    let at = vec2<u32>((within % BLOCK_SLOTS) * BLOCK_CHUNK + x, (within / BLOCK_SLOTS) * BLOCK_CHUNK + y);
    return textureLoad(block_cells, vec2<i32>(at), i32(slot / (BLOCK_SLOTS * BLOCK_SLOTS)), 0).r;
}

// A chunk of a block layer (K_BLOCKS), in `base` (its multiply and opacity; an onion skin's tint): the cell under the
// pixel's centre, then its block's palette rows, then the texel of the block's picture under the centre, read exactly
// (no filter), clamped inside the chunk, the cell and the picture's frame. An empty cell, a value past the palette and a
// chunk without a slot this frame draw nothing; a block whose picture is not in the sprite texture draws its mean colour.
fn shade_blocks(in: VsOut, p: Prim, base: vec4<f32>) -> vec4<f32> {
    let chunk = bitcast<u32>(p.b.z);
    if (chunk >= BLOCK_CHUNK * BLOCK_CHUNK) { discard; }
    let slot = block_texel(0u, chunk % BLOCK_CHUNK, chunk / BLOCK_CHUNK);
    if (slot == 0u) { discard; }
    let at = in.uv * f32(BLOCK_CHUNK) + in.c.yz;
    let cell = clamp(floor(at), vec2<f32>(0.0), vec2<f32>(f32(BLOCK_CHUNK - 1u)));
    let value = block_texel(slot, u32(cell.x), u32(cell.y));
    if (value == 0u || value > bitcast<u32>(p.b.w)) { discard; }
    let row = p.paint + (value - 1u) * BLOCK_ROWS;
    // [page, x, y, side], [mean, premultiplied], [tint, frame row] (styk-draw `BlockRow`).
    let place = paint_row(row);
    let shade = paint_row(row + 2u);
    var tex = paint_row(row + 1u);
    if (in.sampling < 0.5) {
        let layer = picture_layer(place.x, place.yz / ATLAS_PAGE);
        if (layer >= 0) {
            let t = clamp(floor((at - cell) * place.w), vec2<f32>(0.0), vec2<f32>(place.w - 1.0));
            tex = textureLoad(sprites, vec2<i32>(place.yz + vec2<f32>(t.x, shade.w + t.y)), layer, 0);
        }
    }
    tex = vec4<f32>(tex.rgb * shade.rgb, tex.a);
    if ((p.kind & F_TINT) != 0u) {
        // An onion skin: the cell's coverage in the tint colour.
        return vec4<f32>(base.rgb * tex.a, tex.a) * base.a;
    }
    return vec4<f32>(tex.rgb * base.rgb, tex.a) * base.a;
}

// An isolated group's layer composited into its parent (K_COMPOSITE), in `base`'s opacity.
fn shade_composite(in: VsOut, p: Prim, base: vec4<f32>) -> vec4<f32> {
    // Bilinear, clamped to the child's own rectangle as an exact texture's edge would be
    // (crisp edges: the nearest texel; a layer on the screen's grid is copied either way).
    let child = group_at(bitcast<u32>(p.b.x));
    let size = vec2<f32>(textureDimensions(layers).xy);
    var uv = clamp(in.uv, child.clip.xy + vec2<f32>(0.5), child.clip.zw - vec2<f32>(0.5));
    if (crisp()) { uv = floor(uv) + vec2<f32>(0.5); }
    let tex = textureSampleLevel(layers, linear_sampler, uv / size, i32(child.page), 0.0);
    return tex * base.a;
}

// The explicit Canvas policy is applied only at the root owning paint or
// completed isolated composite. Child pass uniforms leave this policy off.
fn canvas_clip_alpha(pos: vec2<f32>) -> f32 {
    let p = floor(pos);
    let size = clamp(min(view.canvas_clip.zw, p + vec2<f32>(1.0)) - max(view.canvas_clip.xy, p), vec2<f32>(0.0), vec2<f32>(1.0));
    return floor(size.x * size.y * 255.0 + 0.5);
}

fn canvas_fill_alpha(pos: vec2<f32>) -> f32 {
    let low = floor(min(view.paint_quad0.xy, view.paint_quad1.xy) * 256.0 + vec2<f32>(0.5));
    let high = floor(max(view.paint_quad0.xy, view.paint_quad1.xy) * 256.0 + vec2<f32>(0.5));
    let p = floor(pos) * 256.0;
    let size = clamp(min(high, p + vec2<f32>(256.0)) - max(low, p), vec2<f32>(0.0), vec2<f32>(256.0));
    if (size.x == 0.0 || size.y == 0.0) { return 0.0; }
    let thin = floor(low / 256.0) == floor((high - vec2<f32>(1.0)) / 256.0);
    if (thin.y) { return floor((size.y - 1.0) * size.x / 256.0); }
    if (size.x == 256.0) { return select(size.y - select(0.0, 1.0, thin.y), 255.0, size.y == 256.0); }
    if (size.y == 256.0) { return size.x - select(0.0, 1.0, thin.x); }
    return floor((size.y - select(0.0, 1.0, thin.y)) * size.x / 256.0);
}

fn canvas_image_bounds(p: Prim) -> vec4<f32> {
    let b = view.background_bounds;
    if (all(b.xy >= vec2<f32>(0.0)) && all(b.xy + b.zw <= p.a.xy)) { return vec4<f32>(0.0, 0.0, p.a.xy); }
    let source = (p.c.zw - p.c.xy) * vec2<f32>(textureDimensions(sprites).xy);
    let density = min(min(source.x / p.a.x, source.y / p.a.y), min(min(16382.0 / b.z, 16382.0 / b.w), sqrt(31.0 * 1024.0 * 1024.0 / (b.z * b.w))));
    let low = floor(b.xy * density);
    return vec4<f32>(low / density, max(vec2<f32>(1.0), ceil((b.xy + b.zw) * density) - low) / density);
}

// Whether a screen position is inside the artboard of a rotated or mirrored view.
fn inside_orient_artboard(p: vec2<f32>) -> bool {
    let a = view.orient_quad0.xy;
    let b = view.orient_quad0.zw;
    let c = view.orient_quad1.xy;
    let d = view.orient_quad1.zw;
    let e0 = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let e1 = (c.x - b.x) * (p.y - b.y) - (c.y - b.y) * (p.x - b.x);
    let e2 = (d.x - c.x) * (p.y - c.y) - (d.y - c.y) * (p.x - c.x);
    let e3 = (a.x - d.x) * (p.y - d.y) - (a.y - d.y) * (p.x - d.x);
    return (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0 && e3 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0 && e3 <= 0.0);
}

// The scene of a rotated view stays on the artboard (backgrounds are the artboard's quad already).
fn discard_outside_orient_artboard(in: VsOut) {
    if (view.orient_flags.y > 0.5 && in.head.y == 0u) {
        let drawn = in.head.x & 255u;
        if (drawn != K_FILL_VIEW && drawn != K_BG_IMAGE && !inside_orient_artboard(in.pos.xy)) { discard; }
    }
}

// The Canvas byte mask of a root paint other than the background picture: the clip's coverage, and the view fill's own.
fn canvas_alpha(pos: vec2<f32>, kind: u32) -> f32 {
    var alpha = canvas_clip_alpha(pos);
    if (kind == K_FILL_VIEW && view.inv_t.w > 0.5) {
        alpha = floor((alpha * canvas_fill_alpha(pos) + 127.0) / 255.0);
    }
    return alpha;
}

// The pinned Canvas byte-mask blitter uses alpha+1 with a right shift.
fn canvas_masked(src: vec4<f32>, alpha: f32) -> vec4<f32> {
    let paint = floor(clamp(src, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0 + vec4<f32>(0.5));
    return floor(paint * (alpha + 1.0) / 256.0) / 255.0;
}

// Entry points over the same functions. A fragment runs the code of every kind its shader holds where a software
// rasterizer (SwiftShader, without a graphics card) executes both sides of a branch, so a run of records that are all of
// the simpler kinds draws with a shader holding only theirs (`shading.rs`): `fs_flat` for flat colour (triangles, the view's
// fill), `fs_stroke` for those and segments, discs and rings, `fs_vector` for those and the other shapes covered by distance,
// `fs_image` for pictures and drawing tiles, `fs_composite` for isolated groups' layers, `fs_blocks` for chunks of block
// layers, `fs_main` for everything. Each
// simpler one has a `_plain` form for an upright view with the native painter (the stage's), which leaves out the turned
// artboard's clip and the Canvas painter's masks: both are off there, but a software rasterizer would run their code too.
// Their pixels are the same (tests/shading.rs).

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    discard_outside_orient_artboard(in);
    let src = shade_primitive(in);
    if (view.inv_t.z < 0.5 || in.head.y != 0u) { return src; }
    let kind = in.head.x & 255u;
    if (kind == K_BG_IMAGE) {
        let p = Prim(in.head.x, in.head.y, in.head.z, in.head.w, in.a, in.b, in.c);
        let bounds = canvas_image_bounds(p);
        let w = to_world(in.pos.xy);
        if (any(w < bounds.xy) || any(w >= bounds.xy + bounds.zw)) { return vec4<f32>(0.0); }
    }
    return canvas_masked(src, canvas_alpha(in.pos.xy, kind));
}

// A root paint of the Canvas painter (the camera monitor's) is masked by its clip; everything else is as shaded.
fn painted(in: VsOut, src: vec4<f32>) -> vec4<f32> {
    if (view.inv_t.z < 0.5 || in.head.y != 0u) { return src; }
    return canvas_masked(src, canvas_alpha(in.pos.xy, in.head.x & 255u));
}

fn prim_of(in: VsOut) -> Prim {
    return Prim(in.head.x, in.head.y, in.head.z, in.head.w, in.a, in.b, in.c);
}

// Triangles and the view's fill in their own colour (no paint record).
fn flat_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    return premul(unpack(in.head.z));
}

// Segments, discs, rings and the flat kinds, in their own colour.
fn stroke_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = prim_of(in);
    return shade_stroke(p, p.kind & 255u, in.world, in.aa, unpack(p.color));
}

// Segments, boxes, arcs, polylines, discs, rings, triangles and the view's fill, in their own colour.
fn vector_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = prim_of(in);
    return shade_vector(p, p.kind & 255u, in.world, in.aa, unpack(p.color));
}

// Pictures and drawing tiles (K_IMAGE without a paint record: a drawing tile's `paint` names its parent tile).
fn image_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = prim_of(in);
    return shade_image(in, p, unpack(p.color));
}

// Isolated groups' layers composited into their parents (K_COMPOSITE without a paint record).
fn composite_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = prim_of(in);
    return shade_composite(in, p, unpack(p.color));
}

// Chunks of block layers (K_BLOCKS: `paint` names the palette).
fn blocks_color(in: VsOut) -> vec4<f32> {
    discard_outside_clip(in);
    let p = prim_of(in);
    return shade_blocks(in, p, unpack(p.color));
}

@fragment
fn fs_flat(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, flat_color(in)); }
@fragment
fn fs_stroke(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, stroke_color(in)); }
@fragment
fn fs_vector(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, vector_color(in)); }
@fragment
fn fs_image(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, image_color(in)); }
@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, composite_color(in)); }
@fragment
fn fs_blocks(in: VsOut) -> @location(0) vec4<f32> { discard_outside_orient_artboard(in); return painted(in, blocks_color(in)); }

@fragment
fn fs_flat_plain(in: VsOut) -> @location(0) vec4<f32> { return flat_color(in); }
@fragment
fn fs_stroke_plain(in: VsOut) -> @location(0) vec4<f32> { return stroke_color(in); }
@fragment
fn fs_vector_plain(in: VsOut) -> @location(0) vec4<f32> { return vector_color(in); }
@fragment
fn fs_image_plain(in: VsOut) -> @location(0) vec4<f32> { return image_color(in); }
@fragment
fn fs_composite_plain(in: VsOut) -> @location(0) vec4<f32> { return composite_color(in); }
@fragment
fn fs_blocks_plain(in: VsOut) -> @location(0) vec4<f32> { return blocks_color(in); }
