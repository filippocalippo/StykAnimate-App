//! A world of four chunks of blocks (styk-draw `K_BLOCKS`) with a palette of pictures made here, and what a renderer must
//! show of it. Drawn by styk-render's tests (the GPU's store of chunks, shading runs, pictures not in) and styk-raster's
//! (against the GPU, `gpu_parity.rs`; bands; timing).
//!
//! The palette: a solid block, a patterned one whose every texel says where it is, one with transparent and translucent
//! texels, an animated one of two frames stacked, and a grey one the palette tints. Every picture lies in the atlas in a
//! gutter of [`POISON`], so a texel read outside a picture (or past a frame) shows it. The world is 2 by 2 chunks of cells
//! of [`CELL`] units around the world's origin, where the four chunks meet: a cross of the solid block four cells wide runs
//! along both seams, so a gap or a line of another colour where chunks meet shows; elsewhere every block and empty cells.

#![allow(dead_code)]

use std::sync::Arc;

use styk_draw::*;
use styk_eval::assets::{Assets, AtlasEntry, DecodedImage};

/// Texels along a side of a block's picture (and of one frame of the animated one).
pub const SIDE: u32 = 16;
/// Scene units along a side of a cell, and of a chunk.
pub const CELL: f32 = 4.0;
pub const CHUNK: f32 = CELL * 64.0;
/// The world's corner: chunk (0, 0) is up and left of the origin, chunk (1, 1) down and right.
pub const ORIGIN: [f32; 2] = [-CHUNK, -CHUNK];
/// What lies around every picture in the atlas.
pub const POISON: [u8; 4] = [0, 255, 0, 255];

/// The blocks of the palette, in its order (a cell holds the block plus one).
pub const SOLID: usize = 0;
pub const PATTERN: usize = 1;
pub const HOLES: usize = 2;
pub const ANIMATED: usize = 3;
pub const TINTED: usize = 4;
pub const BLOCKS: usize = 5;
/// The tint of [`TINTED`] (the others are white): products of its texels stay whole levels.
pub const TINT: [f32; 3] = [1.0, 0.5, 0.25];
/// The row of the list's paints the palette starts at (a row of something else first).
pub const PALETTE: u32 = 1;

/// Texel (x, y) of `block`'s picture, frame `frame` for the animated one: premultiplied, as the atlas holds it.
pub fn texel(block: usize, frame: u32, x: u32, y: u32) -> [u8; 4] {
    let (x8, y8) = (x as u8, y as u8);
    match block {
        SOLID => [120, 124, 128, 255],
        PATTERN => [8 + 16 * x8, 40, 8 + 16 * y8, 255],
        HOLES if (4..12).contains(&x) && (4..12).contains(&y) => [0; 4],
        HOLES if y == 0 => [100, 20, 20, 128],
        HOLES => [200, 60, 60, 255],
        ANIMATED if frame == 0 => [16, 200, 8 + 16 * x8, 255],
        ANIMATED => [200, 16, 8 + 16 * y8, 255],
        _ => {
            let v = 64 + 8 * ((x8 + y8) % 16);
            [v, v, v, 255]
        }
    }
}

/// The tint of `block`.
pub fn tint(block: usize) -> [f32; 3] {
    if block == TINTED { TINT } else { [1.0; 3] }
}

/// What a pixel that takes texel (x, y) of `block` shows, drawn opaque and white over nothing.
pub fn shown(block: usize, frame: u32, x: u32, y: u32) -> [u8; 4] {
    let t = texel(block, frame, x, y);
    let k = tint(block);
    [(t[0] as f32 * k[0]) as u8, (t[1] as f32 * k[1]) as u8, (t[2] as f32 * k[2]) as u8, t[3]]
}

/// `block`'s mean colour at `frame`, premultiplied, 0 to 1 (untinted, as a palette holds it).
pub fn mean(block: usize, frame: u32) -> [f32; 4] {
    let mut sum = [0u32; 4];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let t = texel(block, frame, x, y);
            for k in 0..4 {
                sum[k] += t[k] as u32;
            }
        }
    }
    sum.map(|s| s as f32 / (SIDE * SIDE) as f32 / 255.0)
}

/// What a cell of `block` in its mean colour shows, drawn opaque and white over nothing (to a level: a mean is no whole level).
pub fn shown_mean(block: usize, frame: u32) -> [f32; 4] {
    let (m, k) = (mean(block, frame), tint(block));
    [m[0] * k[0] * 255.0, m[1] * k[1] * 255.0, m[2] * k[2] * 255.0, m[3] * 255.0]
}

fn frames(block: usize) -> u32 {
    if block == ANIMATED { 2 } else { 1 }
}

/// The layout: every picture on page 0, side by side with their gutters.
pub fn assets() -> Assets {
    let mut assets = Assets::default();
    assets.pages = 1;
    for block in 0..BLOCKS {
        let h = SIDE * frames(block);
        assets.atlas.push(AtlasEntry { layer: 0, x: 1 + block as u32 * (SIDE + 4), y: 1, w: SIDE, h, source_w: SIDE, source_h: h, valid: true });
    }
    assets
}

/// The pictures as the atlas stores them, each in a gutter of [`POISON`].
pub fn pictures() -> Vec<DecodedImage> {
    (0..BLOCKS)
        .map(|block| {
            let (w, h) = (SIDE + 2, SIDE * frames(block) + 2);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for gy in 0..h {
                for gx in 0..w {
                    let inside = gx >= 1 && gy >= 1 && gx <= SIDE && gy <= h - 2;
                    rgba.extend(if inside { texel(block, (gy - 1) / SIDE, gx - 1, (gy - 1) % SIDE) } else { POISON });
                }
            }
            DecodedImage { index: block as u32, drawing: false, soft: false, width: w, height: h, rgba, placement: 0 }
        })
        .collect()
}

/// The palette's rows with the animated block at `frame`.
pub fn palette(frame: u32) -> Vec<[f32; 4]> {
    let assets = assets();
    (0..BLOCKS)
        .flat_map(|block| {
            let e = &assets.atlas[block];
            let frame = if block == ANIMATED { frame } else { 0 };
            BlockRow { page: e.layer, x: e.x, y: e.y, side: SIDE, mean: mean(block, frame), tint: tint(block), frame: frame * SIDE }.rows()
        })
        .collect()
}

/// The value of the world's cell `(gx, gy)` (cells counted from the origin, the seams between gx -1 and 0 and between gy -1
/// and 0): the solid cross along both seams, then every block and empty cells in diagonal bands of three.
pub fn value(gx: i32, gy: i32) -> u16 {
    if (-2..2).contains(&gx) || (-2..2).contains(&gy) {
        return SOLID as u16 + 1;
    }
    (gx.div_euclid(3) + 2 * gy.div_euclid(3)).rem_euclid(BLOCKS as i32 + 1) as u16
}

/// The four chunks' cells, chunk (cx, cy) for cx, cy in 0..2 at index `cy * 2 + cx`.
pub fn chunks() -> Vec<Arc<[u16; BLOCK_CELLS]>> {
    (0..4)
        .map(|i| {
            let (cx, cy) = (i % 2, i / 2);
            let mut cells = [0u16; BLOCK_CELLS];
            for y in 0..64 {
                for x in 0..64 {
                    cells[y * 64 + x] = value((cx * 64 + x as i32) - 64, (cy * 64 + y as i32) - 64);
                }
            }
            Arc::new(cells)
        })
        .collect()
}

/// Where the world lies: its corner and its edges of one chunk (a block layer in a turned and squeezed movieclip is
/// another placement than the upright one).
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub o: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
}

pub const UPRIGHT: Placement = Placement { o: ORIGIN, u: [CHUNK, 0.0], v: [0.0, CHUNK] };

impl Placement {
    /// The world placed by the affine map `m` (`x' = m0·x + m2·y + m4`, `y' = m1·x + m3·y + m5`).
    pub fn mapped(m: [f64; 6]) -> Placement {
        let p = |x: f64, y: f64| [(m[0] * x + m[2] * y + m[4]) as f32, (m[1] * x + m[3] * y + m[5]) as f32];
        let l = |x: f64, y: f64| [(m[0] * x + m[2] * y) as f32, (m[1] * x + m[3] * y) as f32];
        Placement { o: p(ORIGIN[0] as f64, ORIGIN[1] as f64), u: l(CHUNK as f64, 0.0), v: l(0.0, CHUNK as f64) }
    }

    /// A world point's place in cells from the origin (the inverse of the placement), in double precision.
    pub fn cell_of(&self, w: [f64; 2]) -> [f64; 2] {
        let (o, u, v) = (self.o.map(f64::from), self.u.map(f64::from), self.v.map(f64::from));
        let det = u[0] * v[1] - u[1] * v[0];
        let (dx, dy) = (w[0] - o[0], w[1] - o[1]);
        let (k, l) = ((dx * v[1] - dy * v[0]) / det, (u[0] * dy - u[1] * dx) / det);
        [k * 64.0 - 64.0, l * 64.0 - 64.0]
    }

    /// The records of the four chunks, in `group`, with `color` and `flags`, naming the list's chunks in the order
    /// [`scene`] gives them.
    pub fn records(&self, group: u32, color: u32, flags: u32, mean_below: f32) -> Vec<Prim> {
        (0..4u32)
            .map(|i| {
                let (cx, cy) = (i % 2, i / 2);
                Blocks { o: self.o, u: self.u, v: self.v, at: [cx as f32, cy as f32], chunk: ORDER[i as usize], palette: PALETTE, count: BLOCKS as u32, mean_below }.record(group, color, flags)
            })
            .collect()
    }
}

/// Where chunk `cy * 2 + cx` is in the list's `blocks` (not in the world's order, so a record's index is followed).
pub const ORDER: [u32; 4] = [2, 0, 3, 1];

/// The list's `blocks`: the chunks in [`ORDER`].
pub fn blocks(chunks: &[Arc<[u16; BLOCK_CELLS]>]) -> Vec<BlockCells> {
    let mut out: Vec<Option<BlockCells>> = vec![None; 4];
    for (i, &at) in ORDER.iter().enumerate() {
        out[at as usize] = Some(chunks[i].clone().into());
    }
    out.into_iter().map(Option::unwrap).collect()
}

/// The paints: a row of something else, then the palette at `frame`.
pub fn paints(frame: u32) -> Vec<[f32; 4]> {
    let mut paints = vec![[7.0, 7.0, 7.0, 7.0]];
    paints.extend(palette(frame));
    paints
}

/// The world alone in the frame, opaque and white, over nothing, the animated block at `frame`; its cells drawn in their
/// blocks' mean colours below `mean_below` pixels a cell.
pub fn scene(chunks: &[Arc<[u16; BLOCK_CELLS]>], placement: &Placement, frame: u32, mean_below: f32) -> DrawList {
    let prims = placement.records(0, 0xffff_ffff, 0, mean_below);
    let end = prims.len() as u32;
    DrawList {
        prims,
        paints: paints(frame),
        blocks: blocks(chunks),
        groups: vec![Group { parent: 0, depth: 0, opacity: 1.0, bounds: [-1e4, -1e4, 1e4, 1e4], layer: NO_LAYER }],
        passes: vec![Pass { depth: 0, start: 0, end }],
        ..Default::default()
    }
}

/// Where a pixel's samples are: the GPU's four standard positions, and the centre, where a pixel is shaded.
const POINTS: [[f64; 2]; 5] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875], [0.5, 0.5]];

pub fn apply(m: &[f64; 6], p: [f64; 2]) -> [f64; 2] {
    [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]
}

/// The inverse of an affine map.
pub fn invert(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
}

/// What a frame of the world was checked for, and what broke the rules.
#[derive(Debug, Default)]
pub struct Checked {
    /// Pixels whose samples all lie in one cell, and of those the empty ones.
    pub cells: usize,
    pub empty: usize,
    /// Pixels whose samples all lie in solid cells (of any chunk: across the seams).
    pub solid: usize,
    pub failures: Vec<String>,
}

/// What breaks the rules in a frame of the world placed by `placement`, drawn over nothing through `view` (world to
/// pixels), premultiplied RGBA of `width` pixels a row, the animated block at `frame`; `in_mean` when its cells are
/// smaller than the cutoff:
/// - a pixel whose samples all lie in one cell (by `margin` pixels inside the world) that is not the texel of the block
///   under its centre moved by the tie-break (styk-draw `Blocks::tie`; skipped within a fiftieth of a texel of a texel's
///   edge), in its mean colour (to a level) when `in_mean`, or not empty when the cell there is;
/// - a pixel whose samples all lie in solid cells (the cross along the seams) that is not the solid block: a gap where
///   chunks meet, or a line of another colour.
pub fn violations(pixels: &[u8], width: usize, view: [f64; 6], placement: &Placement, frame: u32, in_mean: bool, margin: f64) -> Checked {
    let height = pixels.len() / 4 / width;
    let inv = invert(&view);
    // A pixel's size in cells, to keep its samples `margin` pixels inside the world.
    let corner = placement.cell_of(apply(&inv, [0.0, 0.0]));
    let step = [placement.cell_of(apply(&inv, [1.0, 0.0])), placement.cell_of(apply(&inv, [0.0, 1.0]))];
    let reach = margin * (step[0][0] - corner[0]).hypot(step[0][1] - corner[1]).max((step[1][0] - corner[0]).hypot(step[1][1] - corner[1]));
    // The tie-break both renderers move a centre by, in cells (styk-draw `Blocks::tie`).
    let aa = 1.0 / ((view[0] * view[3] - view[1] * view[2]).abs().sqrt() as f32);
    let tie = Blocks { o: placement.o, u: placement.u, v: placement.v, at: [0.0; 2], chunk: 0, palette: 0, count: 0, mean_below: 0.0 }.tie(aa).map(f64::from);
    let mut out = Checked::default();
    for y in 0..height {
        for x in 0..width {
            let at = (y * width + x) * 4;
            let px: [u8; 4] = pixels[at..at + 4].try_into().unwrap();
            let cells = POINTS.map(|[sx, sy]| placement.cell_of(apply(&inv, [x as f64 + sx, y as f64 + sy])));
            if !cells.iter().all(|c| c.iter().all(|&v| v >= -64.0 + reach && v <= 64.0 - reach)) {
                continue;
            }
            let at_cell = |c: &[f64; 2]| [c[0].floor() as i32, c[1].floor() as i32];
            if cells.iter().all(|c| value(at_cell(c)[0], at_cell(c)[1]) == SOLID as u16 + 1) {
                out.solid += 1;
                if px != texel(SOLID, 0, 0, 0) {
                    out.failures.push(format!("({x}, {y}) in the solid cross is {px:?}"));
                }
            }
            if !cells.iter().all(|c| at_cell(c) == at_cell(&cells[4])) {
                continue;
            }
            let centre = [cells[4][0] + tie[0], cells[4][1] + tie[1]];
            let [gx, gy] = at_cell(&centre);
            let v = value(gx, gy);
            out.cells += 1;
            if v == 0 {
                out.empty += 1;
                if px != [0; 4] {
                    out.failures.push(format!("({x}, {y}) in empty cell ({gx}, {gy}) is {px:?}"));
                }
                continue;
            }
            let block = v as usize - 1;
            if in_mean {
                let want = shown_mean(block, frame);
                if px.iter().zip(want).any(|(&p, w)| (p as f32 - w).abs() > 1.0) {
                    out.failures.push(format!("({x}, {y}) in cell ({gx}, {gy}) of block {block} is {px:?}, not its mean {want:?}"));
                }
                continue;
            }
            let t = [(centre[0] - gx as f64) * SIDE as f64, (centre[1] - gy as f64) * SIDE as f64];
            if t.iter().any(|&t| (t - t.round()).abs() < 0.02) {
                continue;
            }
            let want = shown(block, frame, t[0] as u32, t[1] as u32);
            if px != want {
                out.failures.push(format!("({x}, {y}) in cell ({gx}, {gy}) of block {block} is {px:?}, not texel ({}, {}) {want:?}", t[0] as u32, t[1] as u32));
            }
        }
    }
    out
}

/// The views the world is seen in: `zooms` (pixels a scene unit), upright, turned and mirrored, at fractional pixel offsets,
/// each centred on the corner the four chunks share (where the seams cross) or on patterned cells away from it. Each is a
/// world-to-pixel matrix for a frame of `size`.
pub fn views(placement: &Placement, size: [u32; 2], zooms: &[f64]) -> Vec<(String, [f64; 6])> {
    let mut out = Vec::new();
    let world = |c: [f64; 2]| {
        let (o, u, v) = (placement.o.map(f64::from), placement.u.map(f64::from), placement.v.map(f64::from));
        let (k, l) = (c[0] / 64.0 + 1.0, c[1] / 64.0 + 1.0);
        [o[0] + k * u[0] + l * v[0], o[1] + k * u[1] + l * v[1]]
    };
    for &zoom in zooms {
        for (turn, mirror) in [(0.0f64, false), (0.3, false), (-1.1, true)] {
            for offset in [[0.0, 0.0], [0.37, 0.61], [0.91, 0.13]] {
                for (name, centre) in [("the seams", [0.0, 0.0]), ("patterned cells", [-9.37, 6.71])] {
                    let (sin, cos) = turn.sin_cos();
                    let flip = if mirror { -1.0 } else { 1.0 };
                    let (m0, m1, m2, m3) = (zoom * cos * flip, zoom * sin * flip, -zoom * sin, zoom * cos);
                    let at = [size[0] as f64 / 2.0 + offset[0], size[1] as f64 / 2.0 + offset[1]];
                    let c = world(centre);
                    let m = [m0, m1, m2, m3, at[0] - (m0 * c[0] + m2 * c[1]), at[1] - (m1 * c[0] + m3 * c[1])];
                    out.push((format!("zoom {zoom}, turn {turn}, mirror {mirror}, offset {offset:?}, on {name}"), m));
                }
            }
        }
    }
    out
}
