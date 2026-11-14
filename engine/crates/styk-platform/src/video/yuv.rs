//! RGBA frames into the 4:2:0 layouts a hardware video encoder takes: NV12 (a luma plane, then one plane of
//! interleaved Cb and Cr) and I420 (luma, then Cb, then Cr), with the encoder's row stride and plane height.
//!
//! The colours are BT.709 in limited range (luma 16 to 235, chroma 16 to 240), the matrix a player assumes for HD video
//! and the one the Android service signals in the stream (`KEY_COLOR_STANDARD`, `KEY_COLOR_RANGE`). Chroma is the mean
//! of each 2 by 2 block. The frames arrive composited over black (no encoder here keeps alpha), so alpha is not read.
//! Where the encoded size is larger than the frame (an odd size, an encoder's alignment), the added pixels are black,
//! as the desktop pads; a chroma block that straddles the edge averages the frame's pixels with that black.
//!
//! Fixed point with a 16-bit fraction, rounding to nearest: the same bytes on every machine, no floating point in the
//! loop.

/// Which 4:2:0 layout, by Android's `MediaCodecInfo.CodecCapabilities` colour-format numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// `COLOR_FormatYUV420SemiPlanar` (21): Y, then Cb Cr interleaved.
    Nv12,
    /// `COLOR_FormatYUV420Planar` (19): Y, then Cb, then Cr.
    I420,
}

impl Layout {
    pub const SEMI_PLANAR: i32 = 21;
    pub const PLANAR: i32 = 19;

    /// The layout of an Android colour format, when it is one this module writes.
    pub fn of(color_format: i32) -> Option<Layout> {
        match color_format {
            Layout::SEMI_PLANAR => Some(Layout::Nv12),
            Layout::PLANAR => Some(Layout::I420),
            _ => None,
        }
    }
}

/// Where the planes of one encoder input buffer are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planes {
    pub layout: Layout,
    /// The size the encoder encodes (at least the frame's).
    pub width: u32,
    pub height: u32,
    /// Bytes from one luma row to the next (at least `width`); chroma rows are half of it in I420 and the same in NV12.
    pub stride: usize,
    /// Rows of the luma plane before the chroma starts (at least `height`).
    pub slice_height: usize,
}

impl Planes {
    /// Planes packed as tightly as the encoder's size allows.
    pub fn packed(layout: Layout, width: u32, height: u32) -> Planes {
        Planes { layout, width, height, stride: width as usize, slice_height: height as usize }
    }

    /// The bytes a buffer must hold.
    pub fn bytes(&self) -> usize {
        let luma = self.stride * self.slice_height;
        let chroma_rows = self.height.div_ceil(2) as usize;
        match self.layout {
            Layout::Nv12 => luma + self.stride * (chroma_rows.max(1) - 1) + self.width.div_ceil(2) as usize * 2,
            Layout::I420 => luma + (self.stride / 2) * (self.slice_height / 2) + (self.stride / 2) * (chroma_rows.max(1) - 1) + self.width.div_ceil(2) as usize,
        }
    }
}

const ONE: i32 = 1 << 16;
const HALF: i32 = 1 << 15;
// 219/255 of BT.709's luma weights, and 224/255 of its colour differences, times 2^16 (each row of chroma sums to zero).
const Y: [i32; 3] = [11966, 40254, 4064];
const CB: [i32; 3] = [-6595, -22189, 28784];
const CR: [i32; 3] = [28784, -26145, -2639];

#[inline(always)]
fn clamp(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

#[inline(always)]
fn luma(r: i32, g: i32, b: i32) -> u8 {
    clamp((Y[0] * r + Y[1] * g + Y[2] * b + 16 * ONE + HALF) >> 16)
}

/// Converts `rgba` (`width` by `height`, rows packed) into `out` laid out as `planes`. Pixels of the encoded size beyond
/// the frame are black. `out` must hold [`Planes::bytes`]; bytes between a row's end and its stride are left alone.
pub fn convert(rgba: &[u8], width: u32, height: u32, planes: &Planes, out: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let (ew, eh) = (planes.width as usize, planes.height as usize);
    assert!(ew >= w && eh >= h && planes.stride >= ew && planes.slice_height >= eh, "the encoder's planes are smaller than the frame");
    assert!(rgba.len() >= w * h * 4, "the frame holds fewer bytes than its size");
    assert!(out.len() >= planes.bytes(), "the encoder's buffer is smaller than its planes");
    let luma_bytes = planes.stride * planes.slice_height;
    let (y_plane, chroma) = out.split_at_mut(luma_bytes);
    let pixel = |x: usize, y: usize| -> (i32, i32, i32) {
        if x < w && y < h {
            let at = (y * w + x) * 4;
            (rgba[at] as i32, rgba[at + 1] as i32, rgba[at + 2] as i32)
        } else {
            (0, 0, 0)
        }
    };
    // Luma: whole rows of the frame, then black to the encoded width, then black rows.
    for y in 0..eh {
        let row = &mut y_plane[y * planes.stride..y * planes.stride + ew];
        if y < h {
            let source = &rgba[y * w * 4..(y + 1) * w * 4];
            for (target, px) in row[..w].iter_mut().zip(source.chunks_exact(4)) {
                *target = luma(px[0] as i32, px[1] as i32, px[2] as i32);
            }
            row[w..].fill(16);
        } else {
            row.fill(16);
        }
    }
    // Chroma: the mean of each 2 by 2 block (the frame's pixels and the black around it), rounded once.
    let chroma_width = ew.div_ceil(2);
    let chroma_height = eh.div_ceil(2);
    let (cb_plane, cr_plane, chroma_stride, step) = match planes.layout {
        Layout::Nv12 => (0usize, 1usize, planes.stride, 2usize),
        Layout::I420 => (0, (planes.stride / 2) * (planes.slice_height / 2), planes.stride / 2, 1),
    };
    for cy in 0..chroma_height {
        let (y0, y1) = (cy * 2, (cy * 2 + 1).min(eh - 1));
        for cx in 0..chroma_width {
            let (x0, x1) = (cx * 2, (cx * 2 + 1).min(ew - 1));
            let mut sum = (0, 0, 0);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                let (r, g, b) = pixel(x, y);
                sum = (sum.0 + r, sum.1 + g, sum.2 + b);
            }
            // The sum of four pixels: a quarter of the weight, two more bits of fraction.
            let cb = clamp((CB[0] * sum.0 + CB[1] * sum.1 + CB[2] * sum.2 + 128 * ONE * 4 + HALF * 4) >> 18);
            let cr = clamp((CR[0] * sum.0 + CR[1] * sum.1 + CR[2] * sum.2 + 128 * ONE * 4 + HALF * 4) >> 18);
            let at = cy * chroma_stride + cx * step;
            chroma[cb_plane + at] = cb;
            chroma[cr_plane + at] = cr;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, colour: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = colour(x, y);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        rgba
    }

    /// The Y, Cb and Cr of a frame of one colour.
    fn solid(rgb: [u8; 3]) -> (u8, u8, u8) {
        let planes = Planes::packed(Layout::I420, 2, 2);
        let mut out = vec![0; planes.bytes()];
        convert(&frame(2, 2, |_, _| rgb), 2, 2, &planes, &mut out);
        assert!(out[..4].iter().all(|&y| y == out[0]));
        (out[0], out[4], out[5])
    }

    #[test]
    fn known_colours_become_bt709_limited_range() {
        // ITU-R BT.709 in 8-bit limited range: the reference values of its colour bars.
        assert_eq!(solid([255, 255, 255]), (235, 128, 128));
        assert_eq!(solid([0, 0, 0]), (16, 128, 128));
        assert_eq!(solid([255, 0, 0]), (63, 102, 240));
        assert_eq!(solid([0, 255, 0]), (173, 42, 26));
        assert_eq!(solid([0, 0, 255]), (32, 240, 118));
        assert_eq!(solid([128, 128, 128]), (126, 128, 128));
        assert_eq!(solid([255, 255, 0]), (219, 16, 138));
    }

    #[test]
    fn alpha_is_not_read() {
        let planes = Planes::packed(Layout::Nv12, 2, 2);
        let mut opaque = vec![0; planes.bytes()];
        let mut clear = vec![0; planes.bytes()];
        let rgba = frame(2, 2, |x, y| [(x * 90) as u8, (y * 90) as u8, 40]);
        let mut translucent = rgba.clone();
        translucent.iter_mut().skip(3).step_by(4).for_each(|a| *a = 7);
        convert(&rgba, 2, 2, &planes, &mut opaque);
        convert(&translucent, 2, 2, &planes, &mut clear);
        assert_eq!(opaque, clear);
    }

    #[test]
    fn nv12_and_i420_place_the_same_samples_by_their_strides() {
        let (width, height) = (6u32, 4u32);
        let rgba = frame(width, height, |x, y| [(x * 40) as u8, (y * 60) as u8, ((x + y) * 20) as u8]);
        let nv12 = Planes { layout: Layout::Nv12, width, height, stride: 8, slice_height: 6 };
        let i420 = Planes { layout: Layout::I420, width, height, stride: 8, slice_height: 6 };
        let (mut a, mut b) = (vec![0xEE; nv12.bytes()], vec![0xEE; i420.bytes()]);
        convert(&rgba, width, height, &nv12, &mut a);
        convert(&rgba, width, height, &i420, &mut b);
        for y in 0..height as usize {
            assert_eq!(a[y * 8..y * 8 + 6], b[y * 8..y * 8 + 6], "luma row {y}");
            assert_eq!(a[y * 8 + 6..y * 8 + 8], [0xEE, 0xEE], "the stride's tail is left alone");
        }
        let luma = 8 * 6;
        for cy in 0..2 {
            for cx in 0..3 {
                let (cb, cr) = (a[luma + cy * 8 + cx * 2], a[luma + cy * 8 + cx * 2 + 1]);
                assert_eq!((b[luma + cy * 4 + cx], b[luma + 4 * 3 + cy * 4 + cx]), (cb, cr), "block {cx},{cy}");
            }
        }
        assert_eq!(nv12.bytes(), 8 * 6 + 8 + 6);
        assert_eq!(i420.bytes(), 8 * 6 + 4 * 3 + 4 + 3);
    }

    #[test]
    fn a_padded_edge_is_black_and_its_block_averages_with_black() {
        // A white 3 by 3 frame encoded at 4 by 4: the fourth column and row are black.
        let planes = Planes::packed(Layout::I420, 4, 4);
        let mut out = vec![0; planes.bytes()];
        convert(&frame(3, 3, |_, _| [255, 255, 255]), 3, 3, &planes, &mut out);
        assert_eq!(&out[0..4], &[235, 235, 235, 16]);
        assert_eq!(&out[12..16], &[16, 16, 16, 16]);
        let (cb, cr) = (&out[16..20], &out[20..24]);
        assert_eq!(cb, &[128, 128, 128, 128], "white and black are both grey");
        assert_eq!(cr, &[128, 128, 128, 128]);
        // A red frame: the corner block is a quarter red.
        let mut red = vec![0; planes.bytes()];
        convert(&frame(3, 3, |_, _| [255, 0, 0]), 3, 3, &planes, &mut red);
        assert_eq!((red[16], red[20]), (102, 240), "a whole red block");
        assert_eq!((red[19], red[23]), (122, 156), "a block with one red pixel and three black: a quarter of the way");
    }

    #[test]
    fn a_one_pixel_frame_and_an_odd_encoded_size_fit_their_buffers() {
        for (w, h, ew, eh) in [(1, 1, 1, 1), (1, 1, 2, 2), (5, 3, 5, 3), (5, 3, 6, 4)] {
            for layout in [Layout::Nv12, Layout::I420] {
                let planes = Planes::packed(layout, ew, eh);
                let mut out = vec![0; planes.bytes()];
                convert(&frame(w, h, |_, _| [10, 200, 30]), w, h, &planes, &mut out);
            }
        }
    }
}
