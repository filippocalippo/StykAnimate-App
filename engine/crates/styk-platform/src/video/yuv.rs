//! RGBA frames into the 4:2:0 layouts a hardware video encoder takes: NV12 (a luma plane, then one plane of
//! interleaved Cb and Cr) and I420 (luma, then Cb, then Cr), with the encoder's row stride and plane height.
//!
//! **Range.** The frames are full-range RGB (0 to 255); the YUV is limited range (luma 16 to 235, chroma 16 to 240), the
//! range every encoder and player assumes for video, and the Android service writes `KEY_COLOR_RANGE` limited into the
//! stream's colour description.
//!
//! **Matrix.** BT.601 for standard-definition sizes and BT.709 for everything larger, by the rule Android's codecs use
//! for a stream that does not say ([`Matrix::for_size`], the platform's `ColorUtils` defaults); the service writes the
//! one it used into the stream (`KEY_COLOR_STANDARD`), so a player that reads the description and one that guesses by
//! size see the same colours.
//!
//! **Sizes.** Where the encoded size is larger than the frame, the added pixels are black on the right and at the
//! bottom: the rule of today's FFmpeg path (`pad=W:H:0:0:color=black`, one pixel for an odd width or height), extended
//! to an encoder that takes sizes in larger steps ([`styk_services::video::aligned_dimensions`]). A chroma block that
//! straddles that edge averages the frame's pixels with the black. Chroma is the mean of each 2 by 2 block.
//!
//! The frames arrive composited over black (no encoder here keeps alpha), so alpha is not read. Fixed point with a 16-bit
//! fraction, rounding to nearest: the same bytes on every machine, no floating point in the loop.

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

/// The colour matrix from RGB to YUV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    /// ITU-R BT.601 (standard definition).
    Bt601,
    /// ITU-R BT.709 (high definition).
    Bt709,
}

impl Matrix {
    /// The matrix a stream of `width` by `height` is read with when it does not say: BT.601 up to 720 by 576 (either
    /// way round), BT.709 above (Android's `ColorUtils::setDefaultCodecColorAspectsIfNeeded`, and what browsers assume).
    pub fn for_size(width: u32, height: u32) -> Matrix {
        let sd = |long: u32, short: u32| long <= 720 && short <= 576;
        if sd(width, height) || sd(height, width) { Matrix::Bt601 } else { Matrix::Bt709 }
    }

    /// 219/255 of the luma weights and 224/255 of the colour differences, times 2^16; each chroma row sums to zero.
    fn coefficients(self) -> [[i32; 3]; 3] {
        match self {
            Matrix::Bt601 => [[16829, 33039, 6416], [-9713, -19071, 28784], [28784, -24103, -4681]],
            Matrix::Bt709 => [[11966, 40254, 4064], [-6595, -22189, 28784], [28784, -26145, -2639]],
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

#[inline(always)]
fn clamp(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// Converts `rgba` (`width` by `height`, rows packed) into `out` laid out as `planes`, with `matrix`. Pixels of the
/// encoded size beyond the frame are black. `out` must hold [`Planes::bytes`]; bytes between a row's end and its stride
/// are left alone.
pub fn convert(rgba: &[u8], width: u32, height: u32, matrix: Matrix, planes: &Planes, out: &mut [u8]) {
    let (w, h) = (width as usize, height as usize);
    let (ew, eh) = (planes.width as usize, planes.height as usize);
    assert!(ew >= w && eh >= h && planes.stride >= ew && planes.slice_height >= eh, "the encoder's planes are smaller than the frame");
    assert!(rgba.len() >= w * h * 4, "the frame holds fewer bytes than its size");
    assert!(out.len() >= planes.bytes(), "the encoder's buffer is smaller than its planes");
    let [y_weights, cb_weights, cr_weights] = matrix.coefficients();
    let luma_bytes = planes.stride * planes.slice_height;
    let (y_plane, chroma) = out.split_at_mut(luma_bytes);
    // Luma: whole rows of the frame, then black to the encoded width, then black rows.
    for y in 0..eh {
        let row = &mut y_plane[y * planes.stride..y * planes.stride + ew];
        if y < h {
            let source = &rgba[y * w * 4..(y + 1) * w * 4];
            for (target, px) in row[..w].iter_mut().zip(source.chunks_exact(4)) {
                let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
                *target = clamp((y_weights[0] * r + y_weights[1] * g + y_weights[2] * b + 16 * ONE + HALF) >> 16);
            }
            row[w..].fill(16);
        } else {
            row.fill(16);
        }
    }
    // Chroma: the mean of each 2 by 2 block (the frame's pixels and the black around it), rounded once.
    let pixel = |x: usize, y: usize| -> (i32, i32, i32) {
        if x < w && y < h {
            let at = (y * w + x) * 4;
            (rgba[at] as i32, rgba[at + 1] as i32, rgba[at + 2] as i32)
        } else {
            (0, 0, 0)
        }
    };
    let (cr_offset, chroma_stride, step) = match planes.layout {
        Layout::Nv12 => (1usize, planes.stride, 2usize),
        Layout::I420 => ((planes.stride / 2) * (planes.slice_height / 2), planes.stride / 2, 1),
    };
    for cy in 0..eh.div_ceil(2) {
        let (y0, y1) = (cy * 2, (cy * 2 + 1).min(eh - 1));
        for cx in 0..ew.div_ceil(2) {
            let (x0, x1) = (cx * 2, (cx * 2 + 1).min(ew - 1));
            let mut sum = (0, 0, 0);
            for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                let (r, g, b) = pixel(x, y);
                sum = (sum.0 + r, sum.1 + g, sum.2 + b);
            }
            // The sum of four pixels: a quarter of the weight, two more bits of fraction.
            let chroma_of = |k: [i32; 3]| clamp((k[0] * sum.0 + k[1] * sum.1 + k[2] * sum.2 + 4 * (128 * ONE + HALF)) >> 18);
            let at = cy * chroma_stride + cx * step;
            chroma[at] = chroma_of(cb_weights);
            chroma[cr_offset + at] = chroma_of(cr_weights);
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
    fn solid(matrix: Matrix, rgb: [u8; 3]) -> (u8, u8, u8) {
        let planes = Planes::packed(Layout::I420, 2, 2);
        let mut out = vec![0; planes.bytes()];
        convert(&frame(2, 2, |_, _| rgb), 2, 2, matrix, &planes, &mut out);
        assert!(out[..4].iter().all(|&y| y == out[0]));
        (out[0], out[4], out[5])
    }

    #[test]
    fn known_colours_become_bt709_in_limited_range() {
        // ITU-R BT.709 in 8-bit limited range (luma 16..235, chroma 16..240): its colour bars' reference values.
        let m = Matrix::Bt709;
        assert_eq!(solid(m, [255, 255, 255]), (235, 128, 128));
        assert_eq!(solid(m, [0, 0, 0]), (16, 128, 128));
        assert_eq!(solid(m, [255, 0, 0]), (63, 102, 240));
        assert_eq!(solid(m, [0, 255, 0]), (173, 42, 26));
        assert_eq!(solid(m, [0, 0, 255]), (32, 240, 118));
        assert_eq!(solid(m, [255, 255, 0]), (219, 16, 138));
        assert_eq!(solid(m, [128, 128, 128]), (126, 128, 128));
    }

    #[test]
    fn known_colours_become_bt601_in_limited_range() {
        let m = Matrix::Bt601;
        assert_eq!(solid(m, [255, 255, 255]), (235, 128, 128));
        assert_eq!(solid(m, [0, 0, 0]), (16, 128, 128));
        assert_eq!(solid(m, [255, 0, 0]), (81, 90, 240));
        assert_eq!(solid(m, [0, 255, 0]), (145, 54, 34));
        assert_eq!(solid(m, [0, 0, 255]), (41, 240, 110));
        assert_eq!(solid(m, [255, 255, 0]), (210, 16, 146));
        assert_eq!(solid(m, [128, 128, 128]), (126, 128, 128));
    }

    #[test]
    fn the_matrix_follows_the_size_as_androids_codecs_default_it() {
        for (w, h) in [(640, 480), (720, 480), (720, 576), (576, 720), (64, 36), (1, 1)] {
            assert_eq!(Matrix::for_size(w, h), Matrix::Bt601, "{w}x{h}");
        }
        for (w, h) in [(1280, 720), (720, 720), (721, 576), (854, 480), (1920, 1080), (1080, 1920), (3840, 2160)] {
            assert_eq!(Matrix::for_size(w, h), Matrix::Bt709, "{w}x{h}");
        }
    }

    #[test]
    fn alpha_is_not_read() {
        let planes = Planes::packed(Layout::Nv12, 2, 2);
        let mut opaque = vec![0; planes.bytes()];
        let mut clear = vec![0; planes.bytes()];
        let rgba = frame(2, 2, |x, y| [(x * 90) as u8, (y * 90) as u8, 40]);
        let mut translucent = rgba.clone();
        translucent.iter_mut().skip(3).step_by(4).for_each(|a| *a = 7);
        convert(&rgba, 2, 2, Matrix::Bt709, &planes, &mut opaque);
        convert(&translucent, 2, 2, Matrix::Bt709, &planes, &mut clear);
        assert_eq!(opaque, clear);
    }

    #[test]
    fn nv12_and_i420_place_the_same_samples_by_their_strides() {
        let (width, height) = (6u32, 4u32);
        let rgba = frame(width, height, |x, y| [(x * 40) as u8, (y * 60) as u8, ((x + y) * 20) as u8]);
        let nv12 = Planes { layout: Layout::Nv12, width, height, stride: 8, slice_height: 6 };
        let i420 = Planes { layout: Layout::I420, width, height, stride: 8, slice_height: 6 };
        let (mut a, mut b) = (vec![0xEE; nv12.bytes()], vec![0xEE; i420.bytes()]);
        convert(&rgba, width, height, Matrix::Bt601, &nv12, &mut a);
        convert(&rgba, width, height, Matrix::Bt601, &i420, &mut b);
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
    fn an_odd_size_gets_a_black_edge_on_the_right_and_bottom_as_ffmpeg_pads_it() {
        // A white 3 by 3 frame encoded at 4 by 4 (aligned_dimensions with the even sizes 4:2:0 needs): the fourth column
        // and row are black, as `pad=4:4:0:0:color=black` makes them.
        let planes = Planes::packed(Layout::I420, 4, 4);
        let mut out = vec![0; planes.bytes()];
        convert(&frame(3, 3, |_, _| [255, 255, 255]), 3, 3, Matrix::Bt709, &planes, &mut out);
        assert_eq!(&out[0..4], &[235, 235, 235, 16]);
        assert_eq!(&out[8..12], &[235, 235, 235, 16]);
        assert_eq!(&out[12..16], &[16, 16, 16, 16]);
        assert_eq!((&out[16..20], &out[20..24]), (&[128u8; 4][..], &[128u8; 4][..]), "white and black are both grey");
        let mut red = vec![0; planes.bytes()];
        convert(&frame(3, 3, |_, _| [255, 0, 0]), 3, 3, Matrix::Bt709, &planes, &mut red);
        assert_eq!((red[16], red[20]), (102, 240), "a whole red block");
        assert_eq!((red[19], red[23]), (122, 156), "a block with one red pixel and three black: a quarter of the way");
    }

    #[test]
    fn a_one_pixel_frame_and_an_odd_encoded_size_fit_their_buffers() {
        for (w, h, ew, eh) in [(1, 1, 1, 1), (1, 1, 2, 2), (5, 3, 5, 3), (5, 3, 6, 4)] {
            for layout in [Layout::Nv12, Layout::I420] {
                let planes = Planes::packed(layout, ew, eh);
                let mut out = vec![0; planes.bytes()];
                convert(&frame(w, h, |_, _| [10, 200, 30]), w, h, Matrix::Bt601, &planes, &mut out);
            }
        }
    }
}
