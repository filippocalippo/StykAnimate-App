//! A brush tip as today's Draw workspace keeps it (`src/drawing-brush.mjs` `BRUSH_DEFAULTS`, `src/drawing-view.mjs`
//! `BRUSH_PRESETS`), the settings the drawing worker's brush reads, and the pressure curve.
//!
//! The dab pipeline (spacing, tapers, jitter, textures, blends) is `styk-drawing`'s: this only names the values, clamps
//! them as `normalizeBrush` does and writes them as the JSON object `BrushStroke` takes.

use styk_doc::{Obj, Value, json};

/// The identity pressure curve (`LINEAR_PRESSURE`), the Soft and the Firm presets of the curve editor.
pub const LINEAR_CURVE: [f64; 4] = [0.25, 0.25, 0.75, 0.75];
pub const SOFT_CURVE: [f64; 4] = [0.1, 0.5, 0.4, 0.95];
pub const FIRM_CURVE: [f64; 4] = [0.6, 0.05, 0.9, 0.5];

/// Every setting a tip defines (`BRUSH_DEFAULTS`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tip {
    pub size: f64,
    pub opacity: f64,
    pub flow: f64,
    pub hardness: f64,
    pub pressure_size: bool,
    pub pressure_opacity: bool,
    pub pressure_flow: bool,
    pub size_curve: f64,
    pub opacity_curve: f64,
    pub stabilization: f64,
    pub stabilizer_mode: &'static str,
    pub spacing_ratio: f64,
    pub tip: &'static str,
    pub roundness: f64,
    pub angle: f64,
    pub angle_mode: &'static str,
    pub scatter: f64,
    pub size_jitter: f64,
    pub opacity_jitter: f64,
    pub angle_jitter: f64,
    pub taper_in: f64,
    pub taper_out: f64,
    pub texture: f64,
    pub grain: &'static str,
    pub grain_scale: f64,
    pub blend: &'static str,
    pub alpha_lock: bool,
    pub smudge_length: f64,
    pub color_rate: f64,
}

impl Default for Tip {
    fn default() -> Tip {
        Tip {
            size: 8.0,
            opacity: 1.0,
            flow: 1.0,
            hardness: 1.0,
            pressure_size: true,
            pressure_opacity: false,
            pressure_flow: false,
            size_curve: 1.0,
            opacity_curve: 1.0,
            stabilization: 0.0,
            stabilizer_mode: "average",
            spacing_ratio: 0.12,
            tip: "round",
            roundness: 1.0,
            angle: 0.0,
            angle_mode: "fixed",
            scatter: 0.0,
            size_jitter: 0.0,
            opacity_jitter: 0.0,
            angle_jitter: 0.0,
            taper_in: 0.0,
            taper_out: 0.0,
            texture: 0.0,
            grain: "noise",
            grain_scale: 1.0,
            blend: "normal",
            alpha_lock: false,
            smudge_length: 0.8,
            color_rate: 0.0,
        }
    }
}

/// A built-in preset: its identity, its name and description in the catalogue, and its tip.
pub struct Preset {
    pub id: &'static str,
    /// `drawingView.<key>` names are today's English; the native catalogue keys are `drawing.preset.<id>`.
    pub name: &'static str,
    pub description: &'static str,
    pub tip: fn() -> Tip,
}

/// The 14 presets of today's app, in its order.
pub const PRESETS: [Preset; 14] = [
    Preset { id: "ink", name: "Ink", description: "Crisp, pressure-sensitive lines", tip: || Tip { size: 8.0, spacing_ratio: 0.08, ..Tip::default() } },
    Preset { id: "brushpen", name: "Brush pen", description: "Tapered ink strokes, even with a mouse", tip: || Tip { size: 12.0, spacing_ratio: 0.05, taper_in: 24.0, taper_out: 48.0, ..Tip::default() } },
    Preset { id: "pencil", name: "Pencil", description: "Fine grainy lines for rough animation", tip: || Tip { size: 2.0, hardness: 0.85, flow: 0.7, pressure_opacity: true, spacing_ratio: 0.05, texture: 0.5, grain: "paper", size_jitter: 0.1, ..Tip::default() } },
    Preset { id: "liner", name: "Liner", description: "Smooth, stabilized clean-up lines", tip: || Tip { size: 5.0, spacing_ratio: 0.05, stabilization: 0.45, taper_out: 12.0, ..Tip::default() } },
    Preset { id: "calligraphy", name: "Nib", description: "Flat calligraphy nib: thick and thin by stroke direction", tip: || Tip { size: 16.0, spacing_ratio: 0.03, roundness: 0.2, angle: 40.0, ..Tip::default() } },
    Preset { id: "marker", name: "Marker", description: "Even translucent strokes", tip: || Tip { size: 24.0, hardness: 0.95, opacity: 0.35, pressure_size: false, spacing_ratio: 0.12, ..Tip::default() } },
    Preset { id: "soft", name: "Soft", description: "Soft edges for shading", tip: || Tip { size: 32.0, hardness: 0.0, flow: 0.25, spacing_ratio: 0.1, ..Tip::default() } },
    Preset { id: "airbrush", name: "Airbrush", description: "Builds up soft paint with pen pressure", tip: || Tip { size: 72.0, hardness: 0.0, flow: 0.06, pressure_size: false, pressure_flow: true, spacing_ratio: 0.05, ..Tip::default() } },
    Preset { id: "charcoal", name: "Charcoal", description: "Rough chalky tip that catches the paper grain", tip: || Tip { size: 20.0, hardness: 0.8, flow: 0.6, opacity: 0.9, pressure_opacity: true, spacing_ratio: 0.06, tip: "chalk", roundness: 0.75, angle_mode: "direction", texture: 0.6, grain: "paper", scatter: 0.05, size_jitter: 0.15, ..Tip::default() } },
    Preset { id: "chalk", name: "Chalk", description: "Broad pastel strokes with a broken edge", tip: || Tip { size: 30.0, hardness: 0.8, flow: 0.8, pressure_opacity: true, spacing_ratio: 0.08, tip: "chalk", angle_jitter: 1.0, size_jitter: 0.2, texture: 0.5, grain: "paper", ..Tip::default() } },
    Preset { id: "drybrush", name: "Dry brush", description: "Bristle streaks that follow the stroke on canvas grain", tip: || Tip { size: 36.0, flow: 0.9, spacing_ratio: 0.03, tip: "bristle", angle_mode: "direction", texture: 0.3, grain: "canvas", taper_out: 30.0, ..Tip::default() } },
    Preset { id: "sponge", name: "Sponge", description: "Porous, broken texture for foliage and clouds", tip: || Tip { size: 44.0, hardness: 0.6, flow: 0.5, pressure_size: false, spacing_ratio: 0.25, tip: "sponge", opacity_jitter: 0.5, angle_jitter: 1.0, scatter: 0.25, ..Tip::default() } },
    Preset { id: "blender", name: "Blender", description: "Smudges and blends existing paint", tip: || Tip { blend: "smudge", size: 36.0, hardness: 0.4, opacity: 0.8, pressure_opacity: true, spacing_ratio: 0.06, smudge_length: 0.85, ..Tip::default() } },
    Preset { id: "oil", name: "Oil", description: "Mixes the brush colour into wet paint", tip: || Tip { blend: "smudge", size: 28.0, hardness: 0.75, spacing_ratio: 0.05, smudge_length: 0.6, color_rate: 0.35, ..Tip::default() } },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.id == id)
}

/// A value a slider or a choice of the Draw workspace sets on a tip (`SLIDERS` of `src/drawing-sliders.mjs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Size,
    Opacity,
    Flow,
    Hardness,
    Stabilization,
    Spacing,
    Roundness,
    Angle,
    Scatter,
    Texture,
    GrainScale,
    TaperIn,
    TaperOut,
    SizeJitter,
    OpacityJitter,
    AngleJitter,
    SmudgeLength,
    ColorRate,
    SizeCurve,
    OpacityCurve,
}

/// A slider's range and display (`SLIDERS`): the stored value is `shown / scale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    pub scale: f64,
    pub unit: &'static str,
    pub log: bool,
    pub decimals: u32,
    /// The catalogue key of the label.
    pub label: &'static str,
}

impl Key {
    pub fn range(self) -> Range {
        let r = |min, max, scale, unit, log, label| Range { min, max, scale, unit, log, decimals: 0, label };
        match self {
            Key::Size => r(0.5, 2048.0, 1.0, "px", true, "drawingSliders.size"),
            Key::Opacity => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.opacity"),
            Key::Flow => r(1.0, 100.0, 100.0, "%", false, "drawingSliders.flow"),
            Key::Hardness => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.hardness"),
            Key::Stabilization => r(0.0, 95.0, 100.0, "%", false, "drawingSliders.smooth"),
            Key::Spacing => r(1.0, 100.0, 100.0, "%", false, "drawingSliders.spacing"),
            Key::Roundness => r(5.0, 100.0, 100.0, "%", false, "drawingSliders.roundness"),
            Key::Angle => r(0.0, 360.0, 1.0, "°", false, "drawingSliders.angle"),
            Key::Scatter => r(0.0, 400.0, 100.0, "%", false, "drawingSliders.scatter"),
            Key::Texture => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.strength"),
            Key::GrainScale => r(0.25, 8.0, 1.0, "×", true, "drawingSliders.grainScale"),
            Key::TaperIn => r(0.0, 400.0, 1.0, "px", false, "drawingSliders.taperStart"),
            Key::TaperOut => r(0.0, 400.0, 1.0, "px", false, "drawingSliders.taperEnd"),
            Key::SizeJitter => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.sizeJitter"),
            Key::OpacityJitter => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.opacityJitter"),
            Key::AngleJitter => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.angleJitter"),
            Key::SmudgeLength => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.smudgeLength"),
            Key::ColorRate => r(0.0, 100.0, 100.0, "%", false, "drawingSliders.colorMix"),
            Key::SizeCurve => Range { decimals: 2, ..r(0.1, 4.0, 1.0, "", false, "drawingSliders.sizeCurve") },
            Key::OpacityCurve => Range { decimals: 2, ..r(0.1, 4.0, 1.0, "", false, "drawingSliders.opacityCurve") },
        }
    }
}

impl Range {
    /// Where `value` (stored) sits along the slider, 0 to 1 (sizes on a log scale).
    pub fn fraction(&self, value: f64) -> f64 {
        let shown = (value * self.scale).clamp(self.min, self.max);
        if self.log {
            (shown.ln() - self.min.ln()) / (self.max.ln() - self.min.ln())
        } else {
            (shown - self.min) / (self.max - self.min)
        }
    }

    /// The stored value at `fraction` along the slider, rounded as today's slider rounds it.
    pub fn at(&self, fraction: f64) -> f64 {
        let f = fraction.clamp(0.0, 1.0);
        let shown = if self.log { (self.min.ln() + f * (self.max.ln() - self.min.ln())).exp() } else { self.min + f * (self.max - self.min) };
        self.round(shown) / self.scale
    }

    /// A shown value rounded to the slider's step: a size to 0.1 below 10 and to 1 above, others to their decimals.
    pub fn round(&self, shown: f64) -> f64 {
        let shown = shown.clamp(self.min, self.max);
        if self.log && shown < 10.0 {
            (shown * 10.0).round() / 10.0
        } else {
            let p = 10f64.powi(self.decimals as i32);
            (shown * p).round() / p
        }
    }

    /// The value as the slider prints it (`24 px`, `50%`).
    pub fn text(&self, value: f64) -> String {
        let shown = value * self.scale;
        let number = if self.log && shown < 10.0 { format!("{:.1}", (shown * 10.0).round() / 10.0) } else { format!("{:.*}", self.decimals as usize, shown) };
        match self.unit {
            "" => number,
            "%" | "°" | "×" => format!("{number}{}", self.unit),
            unit => format!("{number} {unit}"),
        }
    }
}

impl Tip {
    pub fn get(&self, key: Key) -> f64 {
        match key {
            Key::Size => self.size,
            Key::Opacity => self.opacity,
            Key::Flow => self.flow,
            Key::Hardness => self.hardness,
            Key::Stabilization => self.stabilization,
            Key::Spacing => self.spacing_ratio,
            Key::Roundness => self.roundness,
            Key::Angle => self.angle,
            Key::Scatter => self.scatter,
            Key::Texture => self.texture,
            Key::GrainScale => self.grain_scale,
            Key::TaperIn => self.taper_in,
            Key::TaperOut => self.taper_out,
            Key::SizeJitter => self.size_jitter,
            Key::OpacityJitter => self.opacity_jitter,
            Key::AngleJitter => self.angle_jitter,
            Key::SmudgeLength => self.smudge_length,
            Key::ColorRate => self.color_rate,
            Key::SizeCurve => self.size_curve,
            Key::OpacityCurve => self.opacity_curve,
        }
    }

    /// Sets a value, clamped to the slider's range; true when it changed.
    pub fn set(&mut self, key: Key, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let range = key.range();
        let value = (value * range.scale).clamp(range.min, range.max) / range.scale;
        let slot = match key {
            Key::Size => &mut self.size,
            Key::Opacity => &mut self.opacity,
            Key::Flow => &mut self.flow,
            Key::Hardness => &mut self.hardness,
            Key::Stabilization => &mut self.stabilization,
            Key::Spacing => &mut self.spacing_ratio,
            Key::Roundness => &mut self.roundness,
            Key::Angle => &mut self.angle,
            Key::Scatter => &mut self.scatter,
            Key::Texture => &mut self.texture,
            Key::GrainScale => &mut self.grain_scale,
            Key::TaperIn => &mut self.taper_in,
            Key::TaperOut => &mut self.taper_out,
            Key::SizeJitter => &mut self.size_jitter,
            Key::OpacityJitter => &mut self.opacity_jitter,
            Key::AngleJitter => &mut self.angle_jitter,
            Key::SmudgeLength => &mut self.smudge_length,
            Key::ColorRate => &mut self.color_rate,
            Key::SizeCurve => &mut self.size_curve,
            Key::OpacityCurve => &mut self.opacity_curve,
        };
        if *slot == value {
            return false;
        }
        *slot = value;
        true
    }

    /// The JSON object `BrushStroke` reads (`brushSettings(scale)` of the controller): lengths in cel pixels (`scale`
    /// is the cel's pixels per document unit), the colour, the pressure curve and the eraser.
    pub fn settings(&self, scale: f64, color: [u8; 3], curve: [f64; 4], erase: bool) -> String {
        let mut o = Obj::new();
        let n = |v: f64| Value::Num(v);
        o.set("size", n(self.size * scale));
        o.set("opacity", n(self.opacity));
        o.set("flow", n(self.flow));
        o.set("hardness", n(self.hardness));
        o.set("pressureSize", Value::Bool(self.pressure_size));
        o.set("pressureOpacity", Value::Bool(self.pressure_opacity));
        o.set("pressureFlow", Value::Bool(self.pressure_flow));
        o.set("sizeCurve", n(self.size_curve));
        o.set("opacityCurve", n(self.opacity_curve));
        o.set("stabilization", n(self.stabilization));
        o.set("stabilizerMode", Value::str(self.stabilizer_mode));
        o.set("spacingRatio", n(self.spacing_ratio));
        o.set("tip", Value::str(self.tip));
        o.set("roundness", n(self.roundness));
        o.set("angle", n(self.angle));
        o.set("angleMode", Value::str(self.angle_mode));
        o.set("scatter", n(self.scatter));
        o.set("sizeJitter", n(self.size_jitter));
        o.set("opacityJitter", n(self.opacity_jitter));
        o.set("angleJitter", n(self.angle_jitter));
        o.set("taperIn", n(self.taper_in * scale));
        o.set("taperOut", n(self.taper_out * scale));
        o.set("texture", n(self.texture));
        o.set("grain", Value::str(self.grain));
        o.set("grainScale", n(self.grain_scale * scale));
        o.set("blend", Value::str(if erase { "normal" } else { self.blend }));
        o.set("alphaLock", Value::Bool(self.alpha_lock));
        o.set("smudgeLength", n(self.smudge_length));
        o.set("colorRate", n(self.color_rate));
        o.set("color", Value::array(color.iter().map(|c| n(f64::from(*c))).collect()));
        o.set("pressureCurve", Value::array(curve.iter().map(|c| n(*c)).collect()));
        o.set("erase", Value::Bool(erase));
        json::to_string(&Value::object(o))
    }

    /// Whether the in-progress stroke may be shown as wet ink (`BrushConfig::wet_eligible` of today's rules, with
    /// translucent strokes allowed: the stage's ink pass draws a stroke's coverage once, never per dab).
    pub fn wet(&self, erase: bool) -> bool {
        (erase || self.blend == "normal") && self.tip == "round" && !self.alpha_lock && self.flow >= 0.5 && self.hardness >= 0.5 && self.roundness >= 0.9 && self.scatter <= 0.2
    }

    /// The tip's preset, if every value is that preset's.
    pub fn matches(&self, preset: &Preset) -> bool {
        let mut tip = (preset.tip)();
        tip.alpha_lock = self.alpha_lock;
        &tip == self
    }
}

/// `pressureMap(curve)`: pen pressure through the cubic Bézier `(0,0)–(x1,y1)–(x2,y2)–(1,1)`, as a 257-entry table.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    table: Option<Vec<f64>>,
}

impl Curve {
    pub fn new(curve: [f64; 4]) -> Curve {
        let [x1, y1, x2, y2] = curve;
        if (x1 - y1).abs() < 1e-6 && (x2 - y2).abs() < 1e-6 {
            return Curve { table: None };
        }
        let bez = |t: f64, a: f64, b: f64| 3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t;
        let table = (0..=256)
            .map(|i| {
                let x = f64::from(i) / 256.0;
                let (mut lo, mut hi) = (0.0, 1.0);
                for _ in 0..32 {
                    let mid = (lo + hi) / 2.0;
                    if bez(mid, x1, x2) < x { lo = mid } else { hi = mid }
                }
                bez((lo + hi) / 2.0, y1, y2).clamp(0.0, 1.0)
            })
            .collect();
        Curve { table: Some(table) }
    }

    pub fn map(&self, pressure: f64) -> f64 {
        let p = pressure.clamp(0.0, 1.0);
        let Some(table) = &self.table else { return p };
        let f = p * 256.0;
        let i = (f.floor() as usize).min(255);
        table[i] + (table[i + 1] - table[i]) * (f - i as f64)
    }
}

/// `dabRadius(brush, pressure)`: a dab's radius at this (curve-mapped) pressure, before jitter and taper, in the tip's units.
pub fn dab_radius(tip: &Tip, pressure: f64) -> f64 {
    let scale = if tip.pressure_size { pressure.clamp(0.0, 1.0).powf(tip.size_curve).max(0.05) } else { 1.0 };
    tip.size * scale / 2.0
}

/// A dab's opacity at this pressure, for the wet ink (opacity times flow where the pressure drives them).
pub fn dab_alpha(tip: &Tip, pressure: f64) -> f64 {
    let p = pressure.clamp(0.0, 1.0);
    let opacity = if tip.pressure_opacity { tip.opacity * p.powf(tip.opacity_curve) } else { tip.opacity };
    opacity.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_todays_and_start_from_the_defaults() {
        assert_eq!(PRESETS.len(), 14);
        let ink = (preset("ink").unwrap().tip)();
        assert_eq!((ink.size, ink.spacing_ratio, ink.hardness), (8.0, 0.08, 1.0));
        let marker = (preset("marker").unwrap().tip)();
        assert!(!marker.pressure_size && marker.opacity == 0.35);
        assert!(ink.matches(preset("ink").unwrap()) && !ink.matches(preset("marker").unwrap()));
    }

    #[test]
    fn settings_scale_lengths_to_cel_pixels_and_carry_the_colour_and_curve() {
        let tip = Tip { size: 8.0, taper_in: 4.0, ..Tip::default() };
        let text = tip.settings(2.0, [10, 20, 30], SOFT_CURVE, false);
        let value = json::parse(text.as_bytes()).unwrap();
        assert_eq!(value.get("size").and_then(Value::as_f64), Some(16.0));
        assert_eq!(value.get("taperIn").and_then(Value::as_f64), Some(8.0));
        assert_eq!(value.get("color").and_then(|c| c.item(2)).and_then(|c| c.as_f64()), Some(30.0));
        assert_eq!(value.get("pressureCurve").and_then(|c| c.item(1)).and_then(|c| c.as_f64()), Some(0.5));
        // The brush engine takes it.
        assert!(styk_drawing::brush::Brush::normalize(&value).is_ok());
    }

    #[test]
    fn a_slider_clamps_rounds_and_prints_as_todays() {
        let mut tip = Tip::default();
        assert!(tip.set(Key::Opacity, 0.5));
        assert!(!tip.set(Key::Opacity, 0.5));
        assert_eq!(Key::Opacity.range().text(tip.opacity), "50%");
        assert!(tip.set(Key::Size, 99999.0));
        assert_eq!(tip.size, 2048.0);
        assert_eq!(Key::Size.range().text(2.345), "2.3 px");
        let size = Key::Size.range();
        assert!((size.at(size.fraction(24.0)) - 24.0).abs() < 1e-9);
        assert_eq!(size.at(0.0), 0.5);
    }

    #[test]
    fn the_pressure_curve_is_the_identity_when_linear_and_bends_otherwise() {
        assert_eq!(Curve::new(LINEAR_CURVE).map(0.3), 0.3);
        let soft = Curve::new(SOFT_CURVE);
        assert!(soft.map(0.3) > 0.3 && soft.map(1.0) > 0.99 && soft.map(0.0) < 0.01);
        assert!(Curve::new(FIRM_CURVE).map(0.3) < 0.3);
    }

    #[test]
    fn the_dab_radius_follows_pressure_only_when_the_tip_asks() {
        let tip = Tip { size: 10.0, ..Tip::default() };
        assert_eq!(dab_radius(&tip, 1.0), 5.0);
        assert_eq!(dab_radius(&tip, 0.5), 2.5);
        assert_eq!(dab_radius(&tip, 0.0), 0.25);
        assert_eq!(dab_radius(&Tip { pressure_size: false, ..tip }, 0.1), 5.0);
    }
}
