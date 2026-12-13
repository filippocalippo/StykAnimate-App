//! A promoted tile is an ordinary, independently timed sprite figure. Its pose is keyed;
//! neither its appearance nor its drop depends on visiting the preceding frame.
use styk_doc::{Obj, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub progress: f64,
    pub drop: bool,
    pub hover: f64,
    pub size: f64,
    pub bob: bool,
}

impl Default for Pose {
    fn default() -> Self {
        Self { progress: 0.0, drop: true, hover: 0.1, size: 0.4, bob: true }
    }
}

impl Pose {
    pub fn read(v: &Value) -> Option<Self> {
        if v.get("version")?.as_f64()? != 1.0 {
            return None;
        }
        let number = |name, lo, hi| v.get(name)?.as_f64().filter(|n| (lo..=hi).contains(n));
        let flag = |name| match v.get(name)? {
            Value::Bool(b) => Some(*b),
            _ => None,
        };
        Some(Self { progress: number("progress", 0.0, 100.0)?, drop: flag("drop")?, hover: number("hover", 0.0, 2.0)?, size: number("size", 0.1, 1.0)?, bob: flag("bob")? })
    }

    pub fn write(&self, dest: &mut Obj) {
        dest.set("version", Value::Num(1.0));
        dest.set("progress", Value::Num(self.progress));
        dest.set("drop", Value::Bool(self.drop));
        dest.set("hover", Value::Num(self.hover));
        dest.set("size", Value::Num(self.size));
        dest.set("bob", Value::Bool(self.bob));
    }

    pub fn floating(&self) -> bool {
        self.progress >= 100.0 && self.drop && self.bob
    }

    /// The lower edge of a drop rests at the original cell's lower edge minus the chosen clearance.
    pub fn drop_y(&self, seconds: f64) -> f64 {
        let bob = if self.bob { 0.045 * (1.0 - styk_math::cos(seconds * std::f64::consts::TAU * 0.85)) } else { 0.0 };
        (1.0 - self.size) * 0.5 - self.hover - bob
    }

    pub fn crack(&self) -> u32 {
        if self.progress <= 0.0 || self.progress >= 100.0 { 0 } else { (self.progress * 0.1).ceil() as u32 }
    }
}
