//! A key's easing toward the next key (`keyframe-easing.mjs`): today's six modes, the Bezier's four points, the words
//! for each mode and the curve the easing popover draws.

/// `DEFAULT_BEZIER`.
pub const DEFAULT_BEZIER: [f64; 4] = [0.42, 0., 0.58, 1.];
const EASE_IN: [f64; 4] = [0.42, 0., 1., 1.];
const EASE_OUT: [f64; 4] = [0., 0., 0.58, 1.];

/// `EASING_MODES`, in today's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    Auto,
    Bezier,
    EaseIn,
    EaseOut,
    #[default]
    Linear,
    Constant,
}

impl Mode {
    pub const ALL: [Mode; 6] = [Mode::Auto, Mode::Bezier, Mode::EaseIn, Mode::EaseOut, Mode::Linear, Mode::Constant];
    /// The name the document stores (`interpolation`).
    pub fn id(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::Bezier => "bezier",
            Mode::EaseIn => "ease-in",
            Mode::EaseOut => "ease-out",
            Mode::Linear => "linear",
            Mode::Constant => "constant",
        }
    }
    /// `easingMode`: a legacy Hold reads as Constant, a key without one is Linear.
    pub fn from_id(id: Option<&str>) -> Mode {
        match id {
            Some("auto") => Mode::Auto,
            Some("bezier") => Mode::Bezier,
            Some("ease-in") => Mode::EaseIn,
            Some("ease-out") => Mode::EaseOut,
            Some("constant" | "hold") => Mode::Constant,
            _ => Mode::Linear,
        }
    }
    /// The catalogue's words for the mode.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Auto => "keyframeEasing.auto",
            Mode::Bezier => "keyframeEasing.bezier",
            Mode::EaseIn => "keyframeEasing.easeIn",
            Mode::EaseOut => "keyframeEasing.easeOut",
            Mode::Linear => "keyframeEasing.linear",
            Mode::Constant => "keyframeEasing.constant",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Easing {
    pub mode: Mode,
    /// The Bezier's control points (`x1, y1, x2, y2`, each 0 to 1); kept only for Bezier.
    pub bezier: [f64; 4],
}

impl Default for Easing {
    fn default() -> Self {
        Self { mode: Mode::Linear, bezier: DEFAULT_BEZIER }
    }
}

impl std::hash::Hash for Easing {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.mode.hash(state);
        if self.mode == Mode::Bezier {
            for value in self.bezier {
                value.to_bits().hash(state);
            }
        }
    }
}

impl Easing {
    pub fn mode(mode: Mode) -> Self {
        Self { mode, bezier: DEFAULT_BEZIER }
    }
    /// The easing of a key as the document holds it.
    #[cfg(feature = "engine")]
    pub fn of_key(key: &styk_doc::Value) -> Self {
        let mode = Mode::from_id(key.get("interpolation").and_then(styk_doc::Value::as_str));
        let mut bezier = DEFAULT_BEZIER;
        if mode == Mode::Bezier
            && let Some(points) = key.get("bezier").and_then(styk_doc::Value::elements)
            && points.len() == 4
        {
            for (at, value) in points.iter().enumerate() {
                bezier[at] = value.as_f64().unwrap_or(bezier[at]);
            }
        }
        Self { mode, bezier }
    }
    /// The easing as the session takes it (`keyEasing`): `{interpolation}` and, for Bezier, its four points.
    #[cfg(feature = "engine")]
    pub fn to_value(self) -> styk_doc::Value {
        let mut out = styk_doc::Obj::new();
        out.set("interpolation", styk_doc::Value::str(self.mode.id()));
        if self.mode == Mode::Bezier {
            out.set("bezier", styk_doc::Value::array(self.bezier.iter().map(|v| styk_doc::Value::Num(*v)).collect()));
        }
        styk_doc::Value::object(out)
    }
    /// Four points between 0 and 1 (`validateKeyEasing`).
    pub fn valid(&self) -> bool {
        self.mode != Mode::Bezier || self.bezier.iter().all(|v| v.is_finite() && (0. ..=1.).contains(v))
    }
    /// `easedProgress`: how far the pose has gone at `t` (0 to 1) of the way to the next key.
    pub fn progress(&self, t: f64) -> f64 {
        let t = t.clamp(0., 1.);
        match self.mode {
            Mode::Auto => t * t * (3. - 2. * t),
            Mode::Bezier => bezier(t, self.bezier),
            Mode::EaseIn => bezier(t, EASE_IN),
            Mode::EaseOut => bezier(t, EASE_OUT),
            Mode::Linear => t,
            Mode::Constant => {
                if t < 1. {
                    0.
                } else {
                    1.
                }
            }
        }
    }
    /// The curve the popover draws: `count + 1` points of (time, progress), each 0 to 1.
    pub fn curve(&self, count: usize) -> Vec<[f64; 2]> {
        if self.mode == Mode::Constant {
            return vec![[0., 0.], [1., 0.], [1., 1.]];
        }
        (0..=count.max(1)).map(|i| {
            let t = i as f64 / count.max(1) as f64;
            [t, self.progress(t)]
        }).collect()
    }
}

fn coordinate(t: f64, a: f64, b: f64) -> f64 {
    3. * (1. - t).powi(2) * t * a + 3. * (1. - t) * t * t * b + t.powi(3)
}

/// `cubicBezierProgress`: x(u) is inverted before y(u) is read; elapsed time is not the curve's parameter.
fn bezier(t: f64, [x1, y1, x2, y2]: [f64; 4]) -> f64 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let (mut low, mut high, mut u) = (0., 1., t);
    for _ in 0..40 {
        let x = coordinate(u, x1, x2);
        if (x - t).abs() < 1e-10 {
            break;
        }
        if x < t {
            low = u;
        } else {
            high = u;
        }
        u = (low + high) / 2.;
    }
    coordinate(u, y1, y2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_read_as_today_and_curves_end_where_they_should() {
        assert_eq!(Mode::from_id(Some("hold")), Mode::Constant, "a legacy Hold is Constant");
        assert_eq!(Mode::from_id(None), Mode::Linear);
        for mode in Mode::ALL {
            assert_eq!(Mode::from_id(Some(mode.id())), mode);
            let easing = Easing::mode(mode);
            assert_eq!(easing.progress(0.), 0.);
            assert_eq!(easing.progress(1.), 1.);
        }
        assert!((Easing::mode(Mode::Auto).progress(0.5) - 0.5).abs() < 1e-12);
        assert!(Easing::mode(Mode::EaseIn).progress(0.25) < 0.25, "ease in starts slow");
        assert!(Easing::mode(Mode::EaseOut).progress(0.25) > 0.25, "ease out starts fast");
        assert_eq!(Easing::mode(Mode::Constant).progress(0.99), 0.);
        assert!(!Easing { mode: Mode::Bezier, bezier: [0., 0., 1.5, 1.] }.valid());
        assert_eq!(Easing::mode(Mode::Linear).curve(4).len(), 5);
    }
}
