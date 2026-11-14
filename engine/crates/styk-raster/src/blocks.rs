//! Chunks of block layers (styk-draw `K_BLOCKS`), drawn as `prim.wgsl`'s `shade_blocks` draws them: for each pixel the
//! chunk's quad covers, the cell under its centre, then the block's palette rows, then the texel of the block's picture
//! under the centre, read exactly and clamped inside the chunk, the cell and the picture's frame; the mean colour where
//! the cells are smaller than the record's cutoff or the picture is not held. The arithmetic is the shader's, in `f32`.

use std::cell::RefCell;

use styk_draw::{BlockRow, Prim, BLOCK_CELLS, BLOCK_CHUNK, BLOCK_LIST_CHUNKS, F_TINT};

use crate::coverage::{positions, Triangle};
use crate::frame::{Frame, Layer};
use crate::shade::{apply32, scale, unpack, Texture};
use crate::target::Target;
use crate::Images;

/// A block of a palette as a frame draws it.
#[derive(Clone, Copy)]
struct Block<'a> {
    /// Its picture with the one-texel gutter the CPU holds it with, if it is held.
    picture: Option<Texture<'a>>,
    /// Where the current frame starts in `picture`: past the gutter, `frame` rows down.
    origin: [i64; 2],
    side: f32,
    mean: [f32; 4],
    tint: [f32; 3],
}

/// The blocks of one palette, resolved as cells name them (a picture is looked up once a palette, not once a pixel).
struct Palette<'a> {
    palette: u32,
    count: u32,
    /// By cell value: 0 not looked up yet, `u32::MAX` rows that are not there, otherwise an index into `blocks` plus one.
    index: Vec<u32>,
    blocks: Vec<Block<'a>>,
}

impl<'a> Palette<'a> {
    fn block(&mut self, value: u16, paints: &[[f32; 4]], images: &'a Images) -> Option<Block<'a>> {
        let at = usize::from(value);
        if value == 0 || u32::from(value) > self.count {
            return None;
        }
        if self.index[at] == 0 {
            self.index[at] = match BlockRow::read(paints, self.palette + (u32::from(value) - 1) * styk_draw::BLOCK_ROWS) {
                Some(row) => {
                    self.blocks.push(Block {
                        picture: images.sprite((row.page, row.x, row.y)),
                        origin: [1, 1 + i64::from(row.frame)],
                        side: row.side as f32,
                        mean: row.mean,
                        tint: row.tint,
                    });
                    self.blocks.len() as u32
                }
                None => u32::MAX,
            };
        }
        self.blocks.get(self.index[at].wrapping_sub(1) as usize).copied()
    }
}

/// The palettes a frame has resolved, by their first row and size.
#[derive(Default)]
pub(crate) struct Palettes<'a>(RefCell<Vec<Palette<'a>>>);

/// The map from target pixels to a triangle's (s, t) that the GPU interpolates with: from its vertices snapped to the
/// rasterizer's 1/256 of a pixel (where the fragment's place comes from), not the vertices as placed. At a world on whole
/// units seen at a whole zoom, pixel centres fall on texel edges, and a place a 512th of a pixel off picks the texel beside.
fn snapped_map(v: [[f32; 2]; 3], st: [[f64; 2]; 3]) -> Option<[f64; 6]> {
    let snap = |p: [f32; 2]| p.map(|c| (c * 256.0).round() as f64 / 256.0);
    let (p0, p1, p2) = (snap(v[0]), snap(v[1]), snap(v[2]));
    let (e1, e2) = ([p1[0] - p0[0], p1[1] - p0[1]], [p2[0] - p0[0], p2[1] - p0[1]]);
    let det = e1[0] * e2[1] - e1[1] * e2[0];
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    // Pixels to the triangle's barycentric (b1, b2), then to (s, t): st0 + b1·(st1 − st0) + b2·(st2 − st0).
    let (i0, i1, i2, i3) = (e2[1] / det, -e1[1] / det, -e2[0] / det, e1[0] / det);
    let (d1, d2) = ([st[1][0] - st[0][0], st[1][1] - st[0][1]], [st[2][0] - st[0][0], st[2][1] - st[0][1]]);
    let (a, b, c, d) = (d1[0] * i0 + d2[0] * i1, d1[1] * i0 + d2[1] * i1, d1[0] * i2 + d2[0] * i3, d1[1] * i2 + d2[1] * i3);
    Some([a, b, c, d, st[0][0] - a * p0[0] - c * p0[1], st[0][1] - b * p0[0] - d * p0[1]])
}

impl<'a> Frame<'a> {
    /// A chunk of blocks over its world quad (styk-draw `K_BLOCKS`): its two triangles as the GPU draws them, each shading
    /// the pixels it covers at their centres with the place it interpolates there.
    pub(crate) fn blocks(&self, target: &mut Target, layer: &Layer, clip: [i64; 4], p: &Prim) {
        let Some(b) = p.blocks() else { return };
        let chunk = Some(b.chunk as usize).filter(|&c| c < BLOCK_LIST_CHUNKS);
        let Some(cells) = chunk.and_then(|c| self.list.blocks.get(c)).map(|c| c.cells()).filter(|c| c.len() == BLOCK_CELLS) else { return };
        // The corners as the vertex stage places them (styk-draw `Blocks::corner`), in the order (0, 0), (1, 0), (0, 1), (1, 1).
        let c = b.corners().map(|c| apply32(&layer.m32, c));
        let (mean, tie) = (b.in_mean(layer.aa), b.tie(layer.aa));
        let base = unpack(p.color);
        let tint = p.kind & F_TINT != 0;
        let mut palettes = self.palettes.0.borrow_mut();
        let at = match palettes.iter().position(|q| q.palette == b.palette && q.count == b.count) {
            Some(at) => at,
            None => {
                let count = b.count.min(u32::from(u16::MAX));
                palettes.push(Palette { palette: b.palette, count, index: vec![0; count as usize + 1], blocks: Vec::new() });
                palettes.len() - 1
            }
        };
        let palette = &mut palettes[at];
        let (paints, images, width, side) = (&self.list.paints, self.images, target.width, BLOCK_CHUNK as f32);
        // The colour a pixel takes is a function of its cell's value and, when the cells show pictures, of the texel it falls on:
        // a run of pixels on one texel (about three a texel at 45 pixels a cell) or, in mean colours, on one block takes the colour
        // worked out for the pixel before it, the same numbers, without looking the block and its texel up again.
        let mut last: Option<(u16, f32, [i64; 2], [f32; 4])> = None;
        // The quad's two triangles as `coverage::quad` splits it, which cover each sample once.
        for (v, st) in [([c[0], c[1], c[2]], [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]), ([c[2], c[1], c[3]], [[0.0, 1.0], [1.0, 0.0], [1.0, 1.0]])] {
            let (Some(triangle), Some(to_uv)) = (Triangle::new(v), snapped_map(v, st)) else { continue };
            triangle.each(clip, positions(self.samples), |x, y, mask| {
                let (cx, cy) = (x as f64 + 0.5, y as f64 + 0.5);
                let uv = [(to_uv[0] * cx + to_uv[2] * cy + to_uv[4]) as f32, (to_uv[1] * cx + to_uv[3] * cy + to_uv[5]) as f32];
                let at = [uv[0] * side + tie[0], uv[1] * side + tie[1]];
                // WGSL's clamp (the upper bound wins), which never panics.
                let cell = [at[0].floor().max(0.0).min(side - 1.0), at[1].floor().max(0.0).min(side - 1.0)];
                let value = cells[cell[1] as usize * BLOCK_CHUNK as usize + cell[0] as usize];
                // Where in the block's picture the pixel falls: a texel of its frame, or nowhere in mean colours. Its picture's place
                // is the block's (the frame and the side), so with the value it names the texel.
                let texel = |side: f32| [((at[0] - cell[0]) * side).floor().max(0.0).min(side - 1.0) as i64, ((at[1] - cell[1]) * side).floor().max(0.0).min(side - 1.0) as i64];
                if let Some((held, held_side, place, src)) = last
                    && held == value
                    && (place[0] < 0 || texel(held_side) == place)
                {
                    target.blend(y as usize * width + x as usize, mask, src, false);
                    return;
                }
                let Some(block) = palette.block(value, paints, images) else { return };
                let (tex, place) = match block.picture.filter(|_| !mean) {
                    Some(picture) => {
                        let t = texel(block.side);
                        (picture.texel(block.origin[0] + t[0], block.origin[1] + t[1]), t)
                    }
                    None => (block.mean, [-1, -1]),
                };
                let tex = [tex[0] * block.tint[0], tex[1] * block.tint[1], tex[2] * block.tint[2], tex[3]];
                let src = if tint { scale([base[0] * tex[3], base[1] * tex[3], base[2] * tex[3], tex[3]], base[3]) } else { scale([tex[0] * base[0], tex[1] * base[1], tex[2] * base[2], tex[3]], base[3]) };
                last = Some((value, block.side, place, src));
                target.blend(y as usize * width + x as usize, mask, src, false);
            });
        }
    }
}
