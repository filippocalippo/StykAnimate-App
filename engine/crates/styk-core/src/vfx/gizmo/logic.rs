//! The arithmetic of `vfx-gizmos.mjs`, including its declaration and operand order.
use super::{Handle, Kind, Point};
use crate::{
    i18n::Msg,
    vfx::model::{RowId, Target},
};
use std::f64::consts::PI;
use styk_doc::{Obj, Value};
use styk_eval::vfx::Kind as EffectKind;
use styk_math::{atan2, cos, hypot, sin};

#[derive(Clone, Debug)]
pub(crate) struct Control {
    pub row: RowId,
    pub target: Target,
    pub effect: Value,
    /// Local x, y, width, height, measured without effect padding.
    pub bounds: [f64; 4],
    pub unit: f64,
    pub canvas: [u32; 2],
    pub camera: [f64; 6],
    pub local_camera: Option<[f64; 6]>,
}
fn n(p: &Value, key: &str, fallback: f64) -> f64 {
    p.get(key).and_then(Value::as_f64).unwrap_or(fallback)
}
fn apply(m: [f64; 6], p: Point) -> Point {
    let [a, b, c, d, e, f] = m;
    Point {
        x: a * p.x + c * p.y + e,
        y: b * p.x + d * p.y + f,
    }
}
fn inverse(m: [f64; 6], p: Point) -> Point {
    let [a, b, c, d, e, f] = m;
    let det = a * d - b * c;
    Point {
        x: (d * (p.x - e) - c * (p.y - f)) / det,
        y: (-b * (p.x - e) + a * (p.y - f)) / det,
    }
}

/// Kept in the VFX owner because these coordinates are saved by a parameter edit. Renderer matrices
/// may use platform trig; authored arithmetic uses the V8-exact functions and original operation order.
pub(crate) fn matrix(
    canvas: [u32; 2],
    camera: Option<&styk_eval::doc::Camera>,
    view: crate::stage::View,
) -> [f64; 6] {
    let [x, y] = view.pan;
    let zoom = view.zoom;
    let [width, height] = canvas.map(f64::from);
    let mut m =
        if let Some(camera) = camera.filter(|_| !styk_eval::view::camera_is_identity(camera)) {
            let scale = (1.0f32 / camera.scale as f32) as f64 * zoom;
            let angle = -camera.angle;
            let a = cos(angle) * scale;
            let b = sin(angle) * scale;
            let cx = width / 2.;
            let cy = height / 2.;
            let px = cx + camera.x;
            let py = cy + camera.y;
            [
                a,
                b,
                -b,
                a,
                x + cx * zoom - a * px + b * py,
                y + cy * zoom - b * px - a * py,
            ]
        } else {
            [zoom, 0., 0., zoom, x, y]
        };
    if view.rotation != 0. {
        let [a, b, c, d, e, f] = m;
        let r = cos(view.rotation);
        let s = sin(view.rotation);
        let cx = x + width * zoom / 2.;
        let cy = y + height * zoom / 2.;
        m = [
            r * a - s * b,
            s * a + r * b,
            r * c - s * d,
            s * c + r * d,
            cx + r * (e - cx) - s * (f - cy),
            cy + s * (e - cx) + r * (f - cy),
        ];
    }
    if view.flip {
        m = [
            -m[0],
            m[1],
            -m[2],
            m[3],
            2. * (x + width * zoom / 2.) - m[4],
            m[5],
        ];
    }
    m
}

impl Control {
    pub fn project(&self, p: Point) -> Point {
        apply(self.camera, self.local_camera.map_or(p, |m| inverse(m, p)))
    }
    pub fn unproject(&self, p: Point) -> Point {
        let p = inverse(self.camera, p);
        self.local_camera.map_or(p, |m| apply(m, p))
    }
    pub fn aim(&self, p: Point) -> Value {
        let p = inverse(self.camera, p);
        let mut out = Obj::new();
        out.set("aimUid", Value::Num(0.));
        out.set("aimHandle", Value::Num(0.));
        out.set(
            "aimX",
            Value::Num((p.x / f64::from(self.canvas[0])).clamp(-1., 2.)),
        );
        out.set(
            "aimY",
            Value::Num((p.y / f64::from(self.canvas[1])).clamp(-1., 2.)),
        );
        Value::object(out)
    }
    fn handles(&self) -> Vec<(Kind, Point, &'static str)> {
        let Some(kind) = self
            .effect
            .get("type")
            .and_then(Value::as_str)
            .and_then(EffectKind::from_name)
        else {
            return Vec::new();
        };
        let p = self.effect.get("params").unwrap_or(&Value::Null);
        let t = kind.name();
        let [x, y, w, h] = self.bounds;
        let unit = self.unit;
        let stage = kind.is_generator() && self.target == Target::Scene;
        let center = Point {
            x: x + w * n(p, "centerX", if stage { n(p, "x", 0.5) } else { 0.5 }),
            y: y + h * n(p, "centerY", if stage { n(p, "y", 0.5) } else { 0.5 }),
        };
        let angle = n(p, "angle", 0.) * PI / 180.;
        let direction = |distance: f64, a: f64| Point {
            x: center.x + cos(a) * distance,
            y: center.y + sin(a) * distance,
        };
        let mut out = Vec::new();
        let mut add = |kind, point, label| out.push((kind, point, label));
        if matches!(t, "vignette" | "shockwave") || t == "blur" && n(p, "mode", 0.) >= 2. {
            add(Kind::Center, center, "native.vfx.center");
        }
        if matches!(t, "glow" | "bloom") || t == "blur" && n(p, "mode", 0.) == 0. {
            add(
                Kind::Radius,
                direction(n(p, "radius", 0.) * unit, 0.),
                "native.vfx.radius",
            );
        }
        match t {
            "outline" => add(
                Kind::Width,
                Point {
                    x: x + w + n(p, "width", 0.) * unit,
                    y: center.y,
                },
                "native.vfx.width",
            ),
            "shadow" => add(
                Kind::Offset,
                Point {
                    x: center.x + n(p, "offsetX", 0.) * unit,
                    y: center.y + n(p, "offsetY", 0.) * unit,
                },
                "native.vfx.offset",
            ),
            "blur" if n(p, "mode", 0.) > 0. => add(
                Kind::Blur,
                direction(n(p, "radius", 0.) * unit, angle),
                "native.vfx.blur",
            ),
            "rgbSplit" => add(
                Kind::Direction,
                direction(n(p, "amount", 0.) * unit, angle),
                "native.vfx.direction",
            ),
            "wave" => {
                add(
                    Kind::Wavelength,
                    direction(n(p, "wavelength", 0.) * unit / 2., angle),
                    "native.vfx.wavelength",
                );
                add(
                    Kind::Strength,
                    direction(n(p, "strength", 0.) * unit, angle + PI / 2.),
                    "native.vfx.strength",
                );
            }
            "shockwave" => add(
                Kind::Radius,
                direction(n(p, "radius", 0.) * unit, 0.),
                "native.vfx.radius",
            ),
            "vignette" => add(
                Kind::Radius,
                direction(w * 0.5 * n(p, "radius", 0.) * n(p, "aspect", 1.), 0.),
                "native.vfx.radius",
            ),
            "pixelate" => {
                let origin = Point {
                    x: x + n(p, "offsetX", 0.) * unit,
                    y: y + n(p, "offsetY", 0.) * unit,
                };
                add(Kind::Grid, origin, "native.vfx.grid");
                add(
                    Kind::Cell,
                    Point {
                        x: origin.x + n(p, "size", 0.) * unit,
                        y: origin.y
                            + n(
                                p,
                                if n(p, "linked", 0.) != 0. {
                                    "size"
                                } else {
                                    "sizeY"
                                },
                                0.,
                            ) * unit,
                    },
                    "native.vfx.cell",
                );
            }
            "noise" => add(
                Kind::Grain,
                direction(n(p, "size", 0.) * unit, 0.),
                "native.vfx.grain",
            ),
            "turbulence" => {
                add(
                    Kind::Amount,
                    direction(n(p, "amount", 0.) * unit, 0.),
                    "native.vfx.amount",
                );
                add(
                    Kind::Grain,
                    direction(n(p, "size", 0.) * unit, PI / 2.),
                    "native.vfx.scale",
                );
            }
            "dissolve" => add(
                Kind::Progress,
                Point {
                    x: x + w * n(p, "progress", 0.),
                    y: y + h,
                },
                "native.vfx.progress",
            ),
            "lightSweep" => add(
                Kind::Sweep,
                Point {
                    x: center.x + cos(angle) * (n(p, "position", 0.) - 0.5) * w,
                    y: center.y + sin(angle) * (n(p, "position", 0.) - 0.5) * h,
                },
                "native.vfx.position",
            ),
            "crt" => add(
                Kind::Curvature,
                Point {
                    x: x + w * (1. - n(p, "curvature", 0.)),
                    y: center.y,
                },
                "native.vfx.curvature",
            ),
            _ => {}
        }
        if stage && t != "aura" {
            add(Kind::Center, center, "native.vfx.position");
        }
        match t {
            "particles" => {
                add(
                    Kind::Spray,
                    direction(
                        (n(p, "speed", 0.) * 6.).max(18.),
                        n(p, "direction", 0.) * PI / 180.,
                    ),
                    "native.vfx.spray",
                );
                if matches!(n(p, "shape", 0.), 1. | 3.) {
                    add(
                        Kind::Emitter,
                        direction(
                            n(p, "radius", 0.),
                            if n(p, "shape", 0.) == 3. {
                                n(p, "direction", 0.) * PI / 180. + PI / 2.
                            } else {
                                0.
                            },
                        ),
                        "native.vfx.emitter",
                    );
                }
            }
            "explosion" => add(
                Kind::Blast,
                direction(120. * n(p, "size", 0.), -PI / 4.),
                "native.vfx.size",
            ),
            "beam" if n(p, "aimUid", 0.) == 0. => add(
                Kind::Aim,
                Point {
                    x: n(p, "aimX", 0.) * f64::from(self.canvas[0]),
                    y: n(p, "aimY", 0.) * f64::from(self.canvas[1]),
                },
                "native.vfx.aim",
            ),
            _ => {}
        }
        out
    }
    pub fn model(&self) -> Vec<Handle> {
        let p = self.effect.get("params").unwrap_or(&Value::Null);
        let [x, y, w, h] = self.bounds;
        let generator = self
            .effect
            .get("type")
            .and_then(Value::as_str)
            .and_then(EffectKind::from_name)
            .is_some_and(EffectKind::is_generator)
            && self.target == Target::Scene;
        let origin = self.project(Point {
            x: x + w * n(p, "centerX", if generator { n(p, "x", 0.5) } else { 0.5 }),
            y: y + h * n(p, "centerY", if generator { n(p, "y", 0.5) } else { 0.5 }),
        });
        self.handles()
            .into_iter()
            .map(|(kind, point, label)| Handle {
                row: self.row.clone(),
                kind,
                point: self.project(point),
                origin,
                label: Msg::new(label),
                active: false,
            })
            .collect()
    }
    pub fn begin(&self, kind: Kind, point: Point) -> Option<Drag> {
        let handle = self.handles().into_iter().find(|h| h.0 == kind)?.1;
        Some(Drag {
            control: self.clone(),
            kind,
            handle,
            start: self.unproject(point),
        })
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Drag {
    pub control: Control,
    pub kind: Kind,
    handle: Point,
    start: Point,
}
impl Drag {
    pub fn patch(&self, point: Point) -> Value {
        let c = &self.control;
        let p = c.effect.get("params").unwrap_or(&Value::Null);
        let Some(t) = c
            .effect
            .get("type")
            .and_then(Value::as_str)
            .and_then(EffectKind::from_name)
        else {
            return Value::object(Obj::new());
        };
        let now = c.unproject(point);
        let at = Point {
            x: self.handle.x + now.x - self.start.x,
            y: self.handle.y + now.y - self.start.y,
        };
        let [x, y, w, h] = c.bounds;
        let center = Point {
            x: x + w * n(p, "centerX", 0.5),
            y: y + h * n(p, "centerY", 0.5),
        };
        let dx = at.x - center.x;
        let dy = at.y - center.y;
        let distance = hypot(dx, dy) / c.unit;
        let mut changed = Obj::new();
        let mut set = |key: &str, value: f64| {
            if let Some(index) = t.param(key) {
                let spec = t.specs()[index];
                let value = if spec.kind.discrete() {
                    (value + 0.5).floor()
                } else {
                    value
                };
                changed.set(key, Value::Num(value.clamp(spec.min, spec.max)));
            }
        };
        use Kind::*;
        match self.kind {
            Center if !t.is_generator() => {
                set("centerX", (at.x - x) / w);
                set("centerY", (at.y - y) / h);
            }
            Radius => set(
                "radius",
                if t.name() == "vignette" {
                    dx.abs() / (w * 0.5 * n(p, "aspect", 1.))
                } else {
                    distance
                },
            ),
            Width => set("width", (at.x - x - w) / c.unit),
            Offset => {
                set("offsetX", dx / c.unit);
                set("offsetY", dy / c.unit);
            }
            Blur => {
                set("radius", distance);
                if n(p, "mode", 0.) == 1. {
                    set("angle", atan2(dy, dx) * 180. / PI);
                }
            }
            Direction => {
                set("amount", distance);
                set("angle", atan2(dy, dx) * 180. / PI);
            }
            Wavelength => {
                set("wavelength", distance * 2.);
                set("angle", atan2(dy, dx) * 180. / PI);
            }
            Strength => set("strength", distance),
            Grid => {
                set("offsetX", (at.x - x) / c.unit);
                set("offsetY", (at.y - y) / c.unit);
            }
            Cell => {
                set("size", (at.x - x) / c.unit - n(p, "offsetX", 0.));
                if n(p, "linked", 0.) == 0. {
                    set("sizeY", (at.y - y) / c.unit - n(p, "offsetY", 0.));
                }
            }
            Grain => set("size", distance),
            Amount => set("amount", distance),
            Progress => set("progress", (at.x - x) / w),
            Sweep => {
                let angle = n(p, "angle", 0.) * PI / 180.;
                set("position", 0.5 + dx / w * cos(angle) + dy / h * sin(angle));
            }
            Curvature => set("curvature", 1. - (at.x - x) / w),
            _ => {}
        }
        if t.is_generator() {
            let reach = hypot(dx, dy);
            match self.kind {
                Center => {
                    set("x", (at.x - x) / w);
                    set("y", (at.y - y) / h);
                }
                Spray => {
                    set("direction", atan2(dy, dx) * 180. / PI);
                    set("speed", reach / 6.);
                }
                Emitter => set("radius", reach),
                Blast => set("size", reach / 120.),
                Aim => {
                    set("aimX", at.x / f64::from(c.canvas[0]));
                    set("aimY", at.y / f64::from(c.canvas[1]));
                }
                _ => {}
            }
        }
        Value::object(changed)
    }
}
