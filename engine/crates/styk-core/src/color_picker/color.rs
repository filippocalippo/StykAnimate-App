//! The picker's own colour arithmetic (`src/color-picker.mjs` `hsv`/`rgb` and its fields' reads), operation for
//! operation. The paint itself (`normalizePaint`, `samplePaint`, `parseColor`, `hexColor`, the gradient draft) is
//! [`crate::inspector::paint`]'s; nothing here repeats it.
//!
//! `Math.round` is [`round`] (the paint model's `js_round`), `Math.min(1, Math.max(0, v))` is [`clamp`] (NaN stays
//! NaN), `%` is the floating remainder both languages share.

use crate::inspector::paint;

/// A colour's three channels, 0 to 255, not yet rounded (a draft's stop).
pub type Channels = [f64; 3];

/// `Math.round` (the paint model's).
pub use crate::inspector::paint::js_round as round;

/// `clamp(v, 0, 1)` of `paint.mjs`: `Math.min(1, Math.max(0, v))`, NaN kept.
pub fn clamp(value: f64) -> f64 {
    if value.is_nan() { value } else { value.clamp(0.0, 1.0) }
}

/// `hsv(rgb)`: hue in degrees (0 to 360, exclusive), saturation and value 0 to 1.
pub fn hsv(color: Channels) -> (f64, f64, f64) {
    let [r, g, b] = color.map(|channel| channel / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let hue = if d != 0.0 {
        (if max == r {
            (g - b) / d + if g < b { 6.0 } else { 0.0 }
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        }) * 60.0
    } else {
        0.0
    };
    (hue, if max != 0.0 { d / max } else { 0.0 }, max)
}

/// `rgb(h, s, v)`: integer channels.
pub fn rgb(hue: f64, saturation: f64, value: f64) -> Channels {
    let f = |n: f64| {
        let k = (n + hue / 60.0) % 6.0;
        round(255.0 * value * (1.0 - saturation * 0f64.max(k.min(4.0 - k).min(1.0))))
    };
    [f(5.0), f(3.0), f(1.0)]
}

/// The colour the saturation-brightness square is painted with: `hsl(hue 100% 50%)`, which is `rgb(hue, 1, 1)`.
pub fn hue_color(hue: f64) -> [u8; 3] {
    bytes(rgb(hue, 1.0, 1.0))
}

/// Rounded channels as bytes (a swatch, the slider's colour).
pub fn bytes(color: Channels) -> [u8; 3] {
    color.map(|channel| round(channel).clamp(0.0, 255.0) as u8)
}

/// What the hex field shows: today's `hexColor(...).slice(1).toUpperCase()`.
pub fn hex_field(color: Channels) -> String {
    paint::hex(color)[1..].to_ascii_uppercase()
}

/// The hex field's alpha rule: four or eight characters typed (one `#` removed, as `replace('#','')`) set the
/// opacity too, when the picker allows alpha.
pub fn typed_alpha(text: &str) -> bool {
    matches!(text.replacen('#', "", 1).chars().count(), 4 | 8)
}

/// A number field's value as `Number(input.value)` reads it: Chromium's number input holds either a valid number or
/// the empty string, and `Number("")` is 0, so anything that is not a number reads 0.
pub fn field_number(text: &str) -> f64 {
    let valid = !text.is_empty()
        && !text.starts_with('+')
        && text.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'));
    if !valid {
        return 0.0;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite()).unwrap_or(0.0)
}
