//! The picture on an Android surface against the CPU rasterizer's picture of the same draw list, by the app's pixel-parity
//! rule (D13, `docs/engine/decisions/0013-app-parity-rule.md`) exactly as `styk raster-parity` applies it to the GPU renderer
//! against `styk-raster` (`engine/crates/styk-cli/src/raster_parity.rs`, `compare`): a picture fails when a pixel differs by
//! more than 32 levels together with all eight of its neighbours (a *solid* pixel), or when the mean difference, not counting
//! differences of two levels or less, exceeds 0.25. A pixel's difference is the largest of its four channels; alpha counts.
//! The limits are fixed and are never changed to make a comparison pass.
//!
//! The same comparison is written out in `raster_parity.rs` and in three tests of `styk-raster` and `styk-export`: no library
//! crate holds it for all of them to share yet (docs/ANDROID.md, "What is left").

/// A difference above this, with all eight neighbours above it too, is a solid pixel.
pub const THRESHOLD: u8 = 32;
/// The largest mean difference beyond [`QUANTUM`] a picture may have.
pub const MEAN: f64 = 0.25;
/// Differences of this many levels or fewer do not count towards the mean.
pub const QUANTUM: u8 = 2;

/// One comparison: solid pixels, the mean difference beyond the quantum, the raw mean and the largest difference.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Difference {
    pub solid: usize,
    pub mean: f64,
    pub raw: f64,
    pub max: u8,
}

impl Difference {
    pub fn passes(&self) -> bool {
        self.solid == 0 && self.mean <= MEAN
    }
}

/// Compares two RGBA pictures of `width × height` pixels, four bytes a pixel, rows packed.
pub fn compare(a: &[u8], b: &[u8], width: usize, height: usize) -> Result<Difference, String> {
    let n = width * height;
    if a.len() != n * 4 || b.len() != n * 4 {
        return Err(format!("the pictures are not {width} × {height}: {} and {} bytes", a.len(), b.len()));
    }
    let d: Vec<u8> = (0..n).map(|i| (0..4).map(|k| a[i * 4 + k].abs_diff(b[i * 4 + k])).max().unwrap_or(0)).collect();
    let solid = (1..height.saturating_sub(1))
        .flat_map(|y| (1..width.saturating_sub(1)).map(move |x| (x, y)))
        .filter(|&(x, y)| (0..9).all(|k| d[(y + k / 3 - 1) * width + x + k % 3 - 1] > THRESHOLD))
        .count();
    let beyond: f64 = d.iter().filter(|&&v| v > QUANTUM).map(|&v| v as f64).sum();
    let raw: f64 = d.iter().map(|&v| v as f64).sum();
    let max = d.iter().copied().max().unwrap_or(0);
    // (An empty sum of floats is -0: adding 0 prints it as 0.)
    Ok(Difference { solid, mean: beyond / n.max(1) as f64 + 0.0, raw: raw / n.max(1) as f64 + 0.0, max })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: usize, height: usize, value: u8) -> Vec<u8> {
        vec![value; width * height * 4]
    }

    #[test]
    fn the_same_picture_passes_and_a_size_mismatch_is_refused() {
        let a = picture(8, 6, 200);
        assert_eq!(compare(&a, &a, 8, 6).unwrap(), Difference::default());
        assert!(compare(&a, &a[..a.len() - 4], 8, 6).is_err());
    }

    #[test]
    fn a_solid_block_of_three_by_three_fails_and_scattered_pixels_do_not_count_as_solid() {
        let (w, h) = (10, 10);
        let a = picture(w, h, 100);
        let mut block = a.clone();
        for y in 3..6 {
            for x in 3..6 {
                block[(y * w + x) * 4] = 133;
            }
        }
        let d = compare(&a, &block, w, h).unwrap();
        assert_eq!(d.solid, 1, "only the centre of the block has all eight neighbours beyond 32");
        assert!(!d.passes());
        // 33 levels at every other pixel: never a solid pixel; the mean beyond the quantum decides.
        let mut scattered = a.clone();
        for i in (0..w * h).step_by(2) {
            scattered[i * 4 + 3] = 67;
        }
        let d = compare(&a, &scattered, w, h).unwrap();
        assert_eq!(d.solid, 0);
        assert_eq!(d.max, 33);
        assert!((d.mean - 16.5).abs() < 1e-9 && !d.passes());
    }

    #[test]
    fn differences_of_two_levels_do_not_count_and_the_mean_limit_is_inclusive() {
        let (w, h) = (20, 10);
        let a = picture(w, h, 50);
        let b = picture(w, h, 52);
        let d = compare(&a, &b, w, h).unwrap();
        assert_eq!((d.solid, d.mean, d.max), (0, 0.0, 2));
        assert!((d.raw - 2.0).abs() < 1e-9 && d.passes());
        // One pixel of 200 that is 50 levels off is a mean of exactly 0.25.
        let mut c = a.clone();
        c[0] = 100;
        let d = compare(&a, &c, w, h).unwrap();
        assert_eq!(d.mean, 0.25);
        assert!(d.passes(), "0.25 is within the limit");
        c[4] = 51;
        assert!(compare(&a, &c, w, h).unwrap().passes(), "a one-level pixel adds nothing");
        c[4] = 53;
        assert!(!compare(&a, &c, w, h).unwrap().passes(), "a three-level pixel tips it over");
    }
}
