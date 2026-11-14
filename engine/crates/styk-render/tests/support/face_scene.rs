//! A box of three faces cut from one picture (styk-draw `F_FACE`), and what a renderer must show of it. Drawn by
//! styk-render's tests (shading runs) and styk-raster's (against the GPU, `gpu_parity.rs`).
//!
//! The picture is made here: every texel outside a face is [`POISON`], so a face that samples beyond its rectangle
//! shows it, and every texel of a face says where it is ([`texel`]). The box's faces are a front, a side mirrored left
//! to right and squeezed, and a top turned upside down and skewed, meeting along three edges whose corners each record
//! writes from its neighbour's, as styk-draw asks of faces that meet.

use styk_draw::*;
use styk_eval::assets::{Assets, AtlasEntry, DecodedImage};

/// The picture's size in texels; it lies at (1, 1) of page 0, after its gutter.
pub const W: u32 = 24;
pub const H: u32 = 16;
/// What lies around and between the faces in the picture.
pub const POISON: [u8; 4] = [0, 255, 0, 255];
/// The faces' rectangles in the picture's texels, as their rows: the front, the side (mirrored: reversed columns) and
/// the top (upside down: reversed rows).
pub const FRONT: [f32; 4] = [2.0, 6.0, 8.0, 14.0];
pub const SIDE: [f32; 4] = [14.0, 6.0, 10.0, 14.0];
pub const TOP: [f32; 4] = [2.0, 5.0, 8.0, 1.0];

/// The picture's texel (x, y) inside a face: its red says its column, its blue its row; no green.
pub fn texel(x: u32, y: u32) -> [u8; 4] {
    [40 + 8 * x as u8, 0, 30 + 12 * y as u8, 255]
}

fn in_face(x: u32, y: u32) -> bool {
    [FRONT, SIDE, TOP].iter().any(|r| {
        let (x0, x1, y0, y1) = (r[0].min(r[2]), r[0].max(r[2]), r[1].min(r[3]), r[1].max(r[3]));
        (x0..x1).contains(&(x as f32)) && (y0..y1).contains(&(y as f32))
    })
}

/// The layout: the picture alone, on page 0.
pub fn assets() -> Assets {
    let mut assets = Assets::default();
    assets.pages = 1;
    assets.atlas.push(AtlasEntry { layer: 0, x: 1, y: 1, w: W, h: H, source_w: W, source_h: H, valid: true });
    assets
}

/// The picture as the atlas stores it: premultiplied (every texel is opaque), with a one-texel gutter repeating its
/// edges.
pub fn picture() -> DecodedImage {
    let (w, h) = (W + 2, H + 2);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for gy in 0..h {
        for gx in 0..w {
            let (x, y) = (gx.saturating_sub(1).min(W - 1), gy.saturating_sub(1).min(H - 1));
            rgba.extend(if in_face(x, y) { texel(x, y) } else { POISON });
        }
    }
    DecodedImage { index: 0, drawing: false, soft: false, width: w, height: h, rgba, placement: 0 }
}

/// A box seen turned and tilted, in world units: `o` is the front's top-left corner, `u` its top edge, `v` the upright
/// edge every face shares the direction of, `d` the depth edge going back (the side's top edge and the top's).
#[derive(Clone, Copy, Debug)]
pub struct Box3 {
    pub o: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
    pub d: [f32; 2],
}

/// The box the tests draw: the front skewed (its upright edge leans), the side squeezed to under three units a texel
/// (the front has about five), every corner at a fractional position.
pub const BOX: Box3 = Box3 { o: [12.37, 21.61], u: [29.7, 2.35], v: [0.6, 41.3], d: [9.45, -6.8] };

/// One face: its record's origin and edges, and its rectangle.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub o: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
    pub rect: [f32; 4],
}

impl Box3 {
    /// The front's top-right corner as the renderers sum it (`o + u` in `f32`): the side starts there.
    pub fn corner(&self) -> [f32; 2] {
        [self.o[0] + self.u[0], self.o[1] + self.u[1]]
    }

    /// The three faces in drawing order. Each corner two faces share is the same `f32` point in both records: the
    /// side's origin is the front's `o + u`, the top shares the front's origin and top edge and the side's top edge.
    pub fn faces(&self) -> [Face; 3] {
        [
            Face { o: self.o, u: self.u, v: self.v, rect: FRONT },
            Face { o: self.corner(), u: self.d, v: self.v, rect: SIDE },
            Face { o: self.o, u: self.u, v: self.d, rect: TOP },
        ]
    }

    /// The box's outline (a convex hexagon), in order.
    pub fn outline(&self) -> [[f64; 2]; 6] {
        let p = |a: [f32; 2]| [a[0] as f64, a[1] as f64];
        let add = |a: [f64; 2], b: [f32; 2]| [a[0] + b[0] as f64, a[1] + b[1] as f64];
        let (o, c) = (p(self.o), p(self.corner()));
        [o, add(o, self.d), add(c, self.d), add(add(c, self.d), self.v), add(c, self.v), add(o, self.v)]
    }
}

/// The records of `faces` in group `group` with `kind`'s flags (`F_TINT` for an onion skin) and `color` (its alpha the
/// opacity), naming rows `rows`, `rows + 1` and `rows + 2` of the list's paints (the faces' [`rows`]).
pub fn records(faces: &[Face; 3], group: u32, kind: u32, color: u32, rows: u32) -> Vec<Prim> {
    let picture = assets().atlas[0].uv();
    faces
        .iter()
        .enumerate()
        .map(|(i, f)| Prim { kind: K_IMAGE | F_FACE | kind, group, color, paint: rows + i as u32, a: [f.o[0], f.o[1], f.u[0], f.u[1]], b: [f.v[0], f.v[1], 0.0, 0.0], c: picture })
        .collect()
}

/// The faces' rows, in the order [`records`] names them.
pub fn rows(faces: &[Face; 3]) -> Vec<[f32; 4]> {
    faces.iter().map(|f| f.rect).collect()
}

/// The box alone in the frame, opaque, over nothing.
pub fn scene(faces: &[Face; 3]) -> DrawList {
    let prims = records(faces, 0, 0, 0xffff_ffff, 0);
    let end = prims.len() as u32;
    DrawList {
        prims,
        paints: rows(faces),
        groups: vec![Group { parent: 0, depth: 0, opacity: 1.0, bounds: [-1e4, -1e4, 1e4, 1e4], layer: NO_LAYER }],
        passes: vec![Pass { depth: 0, start: 0, end }],
        ..Default::default()
    }
}

/// Where a face's samples are: the GPU's four standard positions and the centre, where a pixel is shaded.
const POINTS: [[f64; 2]; 5] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875], [0.5, 0.5]];

fn apply(m: &[f64; 6], p: [f64; 2]) -> [f64; 2] {
    [m[0] * p[0] + m[2] * p[1] + m[4], m[1] * p[0] + m[3] * p[1] + m[5]]
}

/// Whether `p` lies inside the convex polygon `poly` (in either winding) by at least `margin`.
fn inside(poly: &[[f64; 2]], p: [f64; 2], margin: f64) -> bool {
    let n = poly.len();
    let area: f64 = (0..n).map(|i| poly[i][0] * poly[(i + 1) % n][1] - poly[(i + 1) % n][0] * poly[i][1]).sum();
    (0..n).all(|i| {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let cross = (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        cross * area.signum() / len >= margin
    })
}

/// What a frame of the faces was checked for, and what broke the rules.
#[derive(Debug, Default)]
pub struct Checked {
    /// Pixels whose samples all lie inside the box.
    pub inside: usize,
    /// Of those, pixels whose samples all lie inside one face and whose texel was compared.
    pub texels: usize,
    pub failures: Vec<String>,
}

/// What breaks the rules in a frame of `faces` drawn over nothing with `matrix` (world to pixels), straight or
/// premultiplied RGBA of `width` pixels a row:
/// - a pixel whose samples all lie inside the box (beyond `margin` pixels of its outline) that is not opaque: a gap
///   between faces, or that has green in it: a texel from outside a face (a line of the wrong colour);
/// - a pixel whose samples all lie inside one face that is not the texel its centre lands on (skipped within a fiftieth
///   of a texel of a texel's edge, where single and double precision may pick either).
pub fn violations(pixels: &[u8], width: usize, matrix: [f64; 6], b: &Box3, faces: &[Face; 3], margin: f64) -> Checked {
    let height = pixels.len() / 4 / width;
    let inv = invert(&matrix);
    let outline = b.outline().map(|p| apply(&matrix, p));
    let quads: Vec<[[f64; 2]; 4]> = faces
        .iter()
        .map(|f| {
            let p = |s: f64, t: f64| [f.o[0] as f64 + s * f.u[0] as f64 + t * f.v[0] as f64, f.o[1] as f64 + s * f.u[1] as f64 + t * f.v[1] as f64];
            [p(0.0, 0.0), p(1.0, 0.0), p(1.0, 1.0), p(0.0, 1.0)].map(|q| apply(&matrix, q))
        })
        .collect();
    let mut out = Checked::default();
    for y in 0..height {
        for x in 0..width {
            let at = (y * width + x) * 4;
            let px = &pixels[at..at + 4];
            let points = POINTS.map(|[sx, sy]| [x as f64 + sx, y as f64 + sy]);
            if !points.iter().all(|&p| inside(&outline, p, margin)) {
                continue;
            }
            out.inside += 1;
            if px[3] != 255 || px[1] != 0 {
                out.failures.push(format!("({x}, {y}) inside the box is {px:?}"));
                continue;
            }
            let Some(k) = (0..3).find(|&k| points.iter().all(|&p| inside(&quads[k], p, margin))) else { continue };
            // The texel under the pixel's centre: the face's (s, t) there, then its rectangle.
            let f = &faces[k];
            let (o, u, v) = ([f.o[0] as f64, f.o[1] as f64], [f.u[0] as f64, f.u[1] as f64], [f.v[0] as f64, f.v[1] as f64]);
            let w = apply(&inv, [x as f64 + 0.5, y as f64 + 0.5]);
            let det = u[0] * v[1] - u[1] * v[0];
            let (dx, dy) = (w[0] - o[0], w[1] - o[1]);
            let (s, t) = ((dx * v[1] - dy * v[0]) / det, (u[0] * dy - u[1] * dx) / det);
            let r = f.rect.map(|c| c as f64);
            let (tx, ty) = (r[0] + (r[2] - r[0]) * s, r[1] + (r[3] - r[1]) * t);
            if (tx - tx.round()).abs() < 0.02 || (ty - ty.round()).abs() < 0.02 {
                continue;
            }
            let (cx, cy) = (tx.floor().clamp(r[0].min(r[2]), r[0].max(r[2]) - 1.0) as u32, ty.floor().clamp(r[1].min(r[3]), r[1].max(r[3]) - 1.0) as u32);
            let want = texel(cx, cy);
            out.texels += 1;
            if px != want {
                out.failures.push(format!("({x}, {y}) in face {k} is {px:?}, not texel ({cx}, {cy}) {want:?}"));
            }
        }
    }
    out
}

/// The inverse of an affine map.
pub fn invert(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
}

/// The views the faces are seen in: zoomed out and in, at fractional pixel offsets, upright, turned and mirrored, each
/// centred on the corner the three faces share. Each is a world-to-pixel matrix for a frame of `size`.
pub fn views(b: &Box3, size: [u32; 2]) -> Vec<(String, [f64; 6])> {
    let c = b.corner();
    let mut out = Vec::new();
    for zoom in [0.6, 1.0, 1.7, 4.3, 11.0] {
        for (turn, mirror) in [(0.0f64, false), (0.3, false), (-1.1, true)] {
            for offset in [[0.0, 0.0], [0.37, 0.61], [0.5, 0.5], [0.91, 0.13]] {
                let (sin, cos) = turn.sin_cos();
                let flip = if mirror { -1.0 } else { 1.0 };
                let (m0, m1, m2, m3) = (zoom * cos * flip, zoom * sin * flip, -zoom * sin, zoom * cos);
                let centre = [size[0] as f64 / 2.0 + offset[0], size[1] as f64 / 2.0 + offset[1]];
                let (cx, cy) = (c[0] as f64, c[1] as f64);
                let m = [m0, m1, m2, m3, centre[0] - (m0 * cx + m2 * cy), centre[1] - (m1 * cx + m3 * cy)];
                out.push((format!("zoom {zoom}, turn {turn}, mirror {mirror}, offset {offset:?}"), m));
            }
        }
    }
    out
}
