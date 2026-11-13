//! The backdrop behind a preview's transparent artwork (`src/library-matte.mjs`, ported line by line) and the
//! picture arithmetic the lanes need. Presentation only: saved PNGs and artwork are never changed.

use super::model::Matte;

/// `LIBRARY_MATTES`, in the reference's candidate order.
const CANDIDATES: [Matte; 3] = [Matte::Light, Matte::Neutral, Matte::Dark];
/// The side of the sample a matte is chosen from (`SAMPLE`).
pub const SAMPLE: u32 = 40;

fn linear(n: f64) -> f64 {
    let n = n / 255.0;
    if n <= 0.04045 { n / 12.92 } else { ((n + 0.055) / 1.055).powf(2.4) }
}
fn luminance(r: f64, g: f64, b: f64) -> f64 { 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b) }

/// `libraryPreviewMatte(pixels)`: the matte that contrasts most with the artwork's colours (log contrast capped at 7,
/// pixels under 8 % alpha ignored); empty artwork is neutral. `pixels` is straight-alpha RGBA.
pub fn choose(pixels: &[u8]) -> Matte {
    let lights = CANDIDATES.map(|matte| { let [r, g, b] = matte.rgb(); luminance(f64::from(r), f64::from(g), f64::from(b)) });
    let mut scores = [0.0f64; 3];
    let mut weight = 0.0;
    for pixel in pixels.as_chunks::<4>().0 {
        let alpha = f64::from(pixel[3]) / 255.0;
        if alpha < 0.08 { continue; }
        let light = luminance(f64::from(pixel[0]), f64::from(pixel[1]), f64::from(pixel[2]));
        weight += alpha;
        for (index, candidate) in lights.iter().enumerate() {
            let composite = light * alpha + candidate * (1.0 - alpha);
            let contrast = (composite.max(*candidate) + 0.05) / (composite.min(*candidate) + 0.05);
            scores[index] += alpha * contrast.min(7.0).ln();
        }
    }
    if weight == 0.0 { return Matte::Neutral; }
    // `scores.indexOf(Math.max(...scores))`: the first of the best.
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    CANDIDATES[scores.iter().position(|score| *score == best).unwrap_or(1)]
}

/// `drawImage(image, 0, 0, side, side)` on a canvas of `side × side`: bilinear sampling at pixel centres (the
/// browser's default smoothing), straight alpha, for the matte's 40 × 40 sample.
pub fn sample(width: u32, height: u32, rgba: &[u8], side: u32) -> Vec<u8> {
    let mut out = vec![0u8; (side * side * 4) as usize];
    if width == 0 || height == 0 || rgba.len() < (width as usize * height as usize * 4) { return out; }
    let at = |x: u32, y: u32, c: usize| f64::from(rgba[(y as usize * width as usize + x as usize) * 4 + c]);
    for oy in 0..side {
        for ox in 0..side {
            let sx = ((f64::from(ox) + 0.5) * f64::from(width) / f64::from(side) - 0.5).clamp(0.0, f64::from(width - 1));
            let sy = ((f64::from(oy) + 0.5) * f64::from(height) / f64::from(side) - 0.5).clamp(0.0, f64::from(height - 1));
            let (x0, y0) = (sx.floor() as u32, sy.floor() as u32);
            let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
            let (fx, fy) = (sx - f64::from(x0), sy - f64::from(y0));
            // Premultiplied while filtering, as a canvas does, then back to straight alpha.
            let weights = [((x0, y0), (1.0 - fx) * (1.0 - fy)), ((x1, y0), fx * (1.0 - fy)), ((x0, y1), (1.0 - fx) * fy), ((x1, y1), fx * fy)];
            let alpha: f64 = weights.iter().map(|((x, y), w)| at(*x, *y, 3) * w).sum();
            let index = ((oy * side + ox) * 4) as usize;
            for c in 0..3 {
                let value: f64 = weights.iter().map(|((x, y), w)| at(*x, *y, c) * at(*x, *y, 3) * w).sum();
                out[index + c] = if alpha > 0.0 { (value / alpha).round().clamp(0.0, 255.0) as u8 } else { 0 };
            }
            out[index + 3] = alpha.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// A picture no larger than `side` on its longer side (box-averaged, straight alpha weighted by coverage); a smaller
/// one is kept as it is. Bounds what the thumbnail cache holds per entry.
pub fn fit(width: u32, height: u32, rgba: Vec<u8>, side: u32) -> (u32, u32, Vec<u8>) {
    if width <= side && height <= side { return (width, height, rgba); }
    let scale = f64::from(side) / f64::from(width.max(height));
    let (w, h) = (((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1));
    let mut out = vec![0u8; (w * h * 4) as usize];
    for oy in 0..h {
        let (y0, y1) = ((oy * height / h), (((oy + 1) * height).div_ceil(h)).min(height));
        for ox in 0..w {
            let (x0, x1) = ((ox * width / w), (((ox + 1) * width).div_ceil(w)).min(width));
            let (mut sum, mut alpha, mut count) = ([0.0f64; 3], 0.0f64, 0.0f64);
            for y in y0..y1.max(y0 + 1) {
                for x in x0..x1.max(x0 + 1) {
                    let i = (y as usize * width as usize + x as usize) * 4;
                    let a = f64::from(rgba[i + 3]);
                    for c in 0..3 { sum[c] += f64::from(rgba[i + c]) * a; }
                    alpha += a;
                    count += 1.0;
                }
            }
            let index = ((oy * w + ox) * 4) as usize;
            for c in 0..3 { out[index + c] = if alpha > 0.0 { (sum[c] / alpha).round() as u8 } else { 0 }; }
            out[index + 3] = (alpha / count).round() as u8;
        }
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(rgb: [u8; 3], alpha: u8) -> Vec<u8> { (0..16).flat_map(|_| [rgb[0], rgb[1], rgb[2], alpha]).collect() }

    #[test]
    fn white_artwork_gets_the_dark_matte_and_black_the_light_one() {
        assert_eq!(choose(&solid([255, 255, 255], 255)), Matte::Dark);
        assert_eq!(choose(&solid([0, 0, 0], 255)), Matte::Light);
        assert_eq!(choose(&solid([255, 255, 255], 10)), Matte::Neutral, "under 8 % alpha is ignored: empty artwork");
        assert_eq!(choose(&[]), Matte::Neutral);
    }

    #[test]
    fn a_large_picture_is_fitted_and_sampled() {
        let (w, h, pixels) = fit(640, 320, vec![200; 640 * 320 * 4], 320);
        assert_eq!((w, h, pixels.len()), (320, 160, 320 * 160 * 4));
        assert_eq!(sample(320, 160, &pixels, SAMPLE).len(), (SAMPLE * SAMPLE * 4) as usize);
        assert_eq!(fit(10, 10, vec![1; 400], 320).0, 10);
    }
}
