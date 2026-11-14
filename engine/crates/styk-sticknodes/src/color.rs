//! Colours as the files store them (four bytes, alpha first: A, B, G, R) and as the decoder reports them.

use styk_doc::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    /// The colour at the start of `bytes`: `colorAt` of `binary.mjs`.
    pub(crate) fn abgr(bytes: &[u8]) -> Color {
        Color { a: bytes[0], b: bytes[1], g: bytes[2], r: bytes[3] }
    }

    /// `{r, g, b, a, hex}`, as the decoder's records hold it.
    pub(crate) fn value(&self) -> Value {
        let hex = format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a);
        crate::out::obj(&[
            ("r", Value::Num(self.r as f64)),
            ("g", Value::Num(self.g as f64)),
            ("b", Value::Num(self.b as f64)),
            ("a", Value::Num(self.a as f64)),
            ("hex", Value::str(&hex)),
        ])
    }
}

/// `rgb(c)` of the adapter: `[r, g, b]`, black when there is no colour.
pub(crate) fn rgb(color: Option<Color>) -> [u8; 3] {
    color.map_or([0, 0, 0], |c| [c.r, c.g, c.b])
}

/// `alpha(c)`: opacity from 0 to 1, opaque when there is no colour.
pub(crate) fn alpha(color: Option<Color>) -> f64 {
    color.map_or(255.0, |c| c.a as f64) / 255.0
}

/// `rgbNumber(c)`: `0xRRGGBB`.
pub(crate) fn rgb_number(color: Option<Color>) -> f64 {
    let [r, g, b] = rgb(color);
    (((r as u32) << 16) | ((g as u32) << 8) | b as u32) as f64
}

pub(crate) fn rgb_value(rgb: [u8; 3]) -> Value {
    Value::nums(&[rgb[0] as f64, rgb[1] as f64, rgb[2] as f64])
}
