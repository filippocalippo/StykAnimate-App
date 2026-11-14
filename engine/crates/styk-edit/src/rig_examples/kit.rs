//! The construction kit the examples are written with: segments added one after another (ids from 1), connector edges,
//! fills, a rotation basis and vertices placed on it. Every object comes out with its keys in the order the JavaScript
//! builders wrote them, and every number is computed in the order they computed it, so documents match byte for byte.

use std::f64::consts::PI;

use styk_doc::paint::js_round;
use styk_doc::{Obj, Value};

pub(super) type Rgb = [f64; 3];

/// `Math.PI * 2`.
pub(super) const TAU: f64 = PI * 2.0;

/// The kit's own default colour (the 3D examples' ink): segments and edges that name no colour take it.
pub(super) const KIT_INK: Rgb = [40.0, 66.0, 85.0];

/// An object with these keys, in this order. No key may look like an array index.
pub(super) fn obj(entries: &[(&str, Value)]) -> Value {
    let mut object = Obj::new();
    for (key, value) in entries {
        object.set(key, value.clone());
    }
    Value::object(object)
}

pub(super) fn n(value: f64) -> Value {
    Value::Num(value)
}

pub(super) fn s(text: &str) -> Value {
    Value::str(text)
}

pub(super) fn nums(values: &[f64]) -> Value {
    Value::nums(values)
}

/// A segment's `_stykRig`: its entries in the order they were set; setting an existing key keeps its place.
#[derive(Clone, Debug, Default)]
pub(super) struct Rig(Vec<(&'static str, Value)>);

impl Rig {
    pub(super) fn of(entries: &[(&'static str, Value)]) -> Rig {
        let mut rig = Rig::default();
        for (key, value) in entries {
            rig.set(key, value.clone());
        }
        rig
    }

    pub(super) fn set(&mut self, key: &'static str, value: Value) {
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key, value)),
        }
    }

    fn value(&self) -> Value {
        obj(&self
            .0
            .iter()
            .map(|(k, v)| (*k, v.clone()))
            .collect::<Vec<_>>())
    }
}

/// `{orientation: 'world'}`.
pub(super) fn world() -> Rig {
    Rig::of(&[("orientation", s("world"))])
}

/// `{follow: {driver, mode, influence}}`'s inner object.
pub(super) fn follow(driver: f64, mode: &str, influence: f64) -> Value {
    obj(&[
        ("driver", n(driver)),
        ("mode", s(mode)),
        ("influence", n(influence)),
    ])
}

/// One segment of a figure definition, as the builders author it.
#[derive(Clone, Debug)]
pub(super) struct Seg {
    pub(super) id: f64,
    pub(super) parent: f64,
    pub(super) length: f64,
    pub(super) angle: f64,
    pub(super) thickness: f64,
    pub(super) primitive: f64,
    pub(super) aux: f64,
    pub(super) flags: f64,
    /// `segment_type` and `segment_kind`, which the builders always set alike.
    pub(super) kind: &'static str,
    pub(super) color: Rgb,
    pub(super) transparency: f64,
    pub(super) visible: bool,
    pub(super) z: f64,
    pub(super) name: String,
    pub(super) rig: Option<Rig>,
}

impl Seg {
    pub(super) fn value(&self) -> Value {
        let mut entries = vec![
            ("segment_id", n(self.id)),
            ("parent_id", n(self.parent)),
            ("length", n(self.length)),
            ("angle_rad", n(self.angle)),
            ("thickness", n(self.thickness)),
            ("bend_rad", n(0.0)),
            ("primitive_code", n(self.primitive)),
            ("aux_code", n(self.aux)),
            ("flags", n(self.flags)),
            ("segment_type", s(self.kind)),
            ("segment_kind", s(self.kind)),
            ("color_rgb", nums(&self.color)),
            ("transparency", n(self.transparency)),
            ("visible", Value::Bool(self.visible)),
            ("z_order", n(self.z)),
            ("name", s(&self.name)),
        ];
        if let Some(rig) = &self.rig {
            entries.push(("_stykRig", rig.value()));
        }
        obj(&entries)
    }

    /// The rig, made when the segment has none yet.
    pub(super) fn rig(&mut self) -> &mut Rig {
        self.rig.get_or_insert_with(Rig::default)
    }
}

/// How `add` draws a segment: `{width = 0, color = ink, rig, control = false, opacity = 1}`.
#[derive(Clone, Debug)]
pub(super) struct Add {
    pub(super) width: f64,
    pub(super) color: Rgb,
    pub(super) rig: Option<Rig>,
    pub(super) control: bool,
    pub(super) opacity: f64,
}

impl Default for Add {
    fn default() -> Add {
        Add {
            width: 0.0,
            color: KIT_INK,
            rig: None,
            control: false,
            opacity: 1.0,
        }
    }
}

/// How `edge` draws a connector: `{color = ink, width = 2, name = 'Edge', position = .5, control = false, opacity = 1}`.
#[derive(Clone, Debug)]
pub(super) struct Edge {
    pub(super) color: Rgb,
    pub(super) width: f64,
    pub(super) name: String,
    pub(super) position: f64,
    pub(super) control: bool,
    pub(super) opacity: f64,
}

impl Default for Edge {
    fn default() -> Edge {
        Edge {
            color: KIT_INK,
            width: 2.0,
            name: "Edge".into(),
            position: 0.5,
            control: false,
            opacity: 1.0,
        }
    }
}

/// The controls `basis` adds: a turn handle, a depth handle and the zero-position connector that carries the turn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Basis {
    pub(super) turn: f64,
    pub(super) depth: f64,
    pub(super) frame: f64,
}

/// A figure under construction: its segments (segment `id` is at `id - 1`) and fills.
#[derive(Debug, Default)]
pub(super) struct Kit {
    pub(super) segments: Vec<Seg>,
    pub(super) polyfills: Vec<Value>,
}

impl Kit {
    pub(super) fn seg(&mut self, id: f64) -> &mut Seg {
        &mut self.segments[id as usize - 1]
    }

    /// A segment from `parent`, with the next id.
    pub(super) fn add(
        &mut self,
        parent: f64,
        length: f64,
        angle: f64,
        name: impl Into<String>,
        style: Add,
    ) -> f64 {
        let id = (self.segments.len() + 1) as f64;
        self.segments.push(Seg {
            id,
            parent,
            length,
            angle,
            thickness: style.width,
            primitive: 0.0,
            aux: if style.control { 0.0 } else { 1.0 },
            flags: if style.control { 0.0 } else { 256.0 },
            kind: "line",
            color: style.color,
            transparency: js_round((1.0 - style.opacity) * 255.0),
            visible: style.width > 0.0,
            z: id,
            name: name.into(),
            rig: style.rig,
        });
        id
    }

    /// A connector from joint `a` to joint `b`, attached at `position` along it.
    pub(super) fn edge(&mut self, a: f64, b: f64, style: Edge) -> f64 {
        let rig = Rig::of(&[(
            "connector",
            obj(&[("start", n(a)), ("end", n(b)), ("restLength", n(100.0))]),
        )]);
        self.add(
            a,
            style.position,
            0.0,
            style.name,
            Add {
                width: style.width,
                color: style.color,
                rig: Some(rig),
                control: style.control,
                opacity: style.opacity,
            },
        )
    }

    /// A fill over `ids`, under the strokes (`z_order` -1).
    pub(super) fn face(&mut self, ids: &[f64], color: Rgb, opacity: f64) {
        self.polyfills.push(obj(&[
            ("segment_ids", nums(ids)),
            ("color_rgb", nums(&color)),
            ("color_alpha", n(opacity)),
            ("z_order", n(-1.0)),
        ]));
    }

    /// The turn and depth controls and the rotation frame (`basis({yaw, tilt, axis, prefix})`).
    pub(super) fn basis(&mut self, yaw: f64, tilt: f64, axis: f64, prefix: &str) -> Basis {
        let turn = self.add(
            0.0,
            165.0,
            yaw,
            format!("{prefix}Turn · drag to rotate"),
            Add {
                control: true,
                ..Add::default()
            },
        );
        let stretch = obj(&[
            ("restLength", n(100.0)),
            ("min", n(0.0)),
            ("max", n(1.0)),
            ("width", s("keep")),
        ]);
        let depth = self.add(
            0.0,
            tilt * 100.0,
            axis,
            format!("{prefix}Depth · Ctrl-drag"),
            Add {
                control: true,
                rig: Some(Rig::of(&[("stretch", stretch)])),
                ..Add::default()
            },
        );
        let frame = self.edge(
            0.0,
            turn,
            Edge {
                width: 0.0,
                position: 0.0,
                name: format!("{prefix}Rotation frame"),
                ..Edge::default()
            },
        );
        Basis { turn, depth, frame }
    }

    /// `basis()` with its defaults: yaw -.35, tilt .42, axis π/2, no prefix.
    pub(super) fn basis_with(&mut self, yaw: f64, tilt: f64) -> Basis {
        self.basis(yaw, tilt, PI / 2.0, "")
    }

    /// A point at radius `r` and `angle` on the basis, `height` above or below it (world-aligned).
    pub(super) fn vertex(&mut self, b: &Basis, r: f64, angle: f64, height: f64) -> f64 {
        let radial = self.add(
            b.frame,
            r,
            angle,
            "Vertex · projected radius",
            Add {
                rig: Some(Rig::of(&[("follow", follow(b.depth, "stretch", 1.0))])),
                ..Add::default()
            },
        );
        // `height ? … : radial`: zero (and NaN) keep the radial point.
        if height != 0.0 && !height.is_nan() {
            self.add(
                radial,
                height.abs(),
                if height < 0.0 { -PI / 2.0 } else { PI / 2.0 },
                "Vertex",
                Add {
                    rig: Some(world()),
                    ..Add::default()
                },
            )
        } else {
            radial
        }
    }

    /// `n` vertices evenly round the basis from `phase`.
    pub(super) fn ring(
        &mut self,
        b: &Basis,
        r: f64,
        height: f64,
        count: usize,
        phase: f64,
    ) -> Vec<f64> {
        let mut ids = Vec::with_capacity(count);
        for i in 0..count {
            ids.push(self.vertex(b, r, phase + i as f64 * TAU / count as f64, height));
        }
        ids
    }

    /// An edge from each of `ids` to the next, the last back to the first.
    pub(super) fn close(&mut self, ids: &[f64], style: &Edge) {
        for (i, id) in ids.iter().enumerate() {
            self.edge(*id, ids[(i + 1) % ids.len()], style.clone());
        }
    }

    /// The first segment named `name`.
    pub(super) fn find(&self, name: &str) -> Option<&Seg> {
        self.segments.iter().find(|segment| segment.name == name)
    }
}
