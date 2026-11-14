//! Box figures: characters whose parts are boxes with pictures on their faces (`docs/engine/boxes.md`, and the feature's
//! contract `docs/BLOCKS.md`).
//!
//! What a document stores of them, read into typed views: the figure's `_styk.box` ([`BoxFigure`]), a segment's
//! `_stykBox` ([`Part`]) and a pose's `_stykBox` ([`Pose`]); and the **box model**, the JSON a reader of game art hands
//! to the engine when a character is made ([`Model`]). The meaning of every field is the one `docs/engine/boxes.md`
//! states. A record that does not make sense is left out with the reason (the loader notes it); nothing is mended,
//! and the store keeps every field, understood or not.
//!
//! What a definition needs every frame is worked out once, when it is read: each cube's face rectangles in texels
//! (from either kind of `uv`, mirror applied), its corners where it is drawn, each part's rest orientation, and the
//! parts in parent-before-child order. Which faces have any ink needs the decoded texture, which the loader never
//! holds: [`BoxFigure::resolve_ink`] is the hook a decode fills, once per definition.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, OnceLock};

use styk_doc::Value;

use crate::doc::{FigurePlan, Prim, Segment};

/// The version of the stored form and of the box model this engine reads.
pub const VERSION: u32 = 1;
/// The most parts a box figure (or a box model) may have.
pub const MAX_PARTS: usize = 256;
/// The most cubes one part may have.
pub const MAX_CUBES_PER_PART: usize = 64;
/// The most cubes a box figure may have in all its parts.
pub const MAX_CUBES: usize = 1024;
/// The largest texture side, in texels (the space `uv` is measured in).
pub const MAX_TEXTURE: u32 = 1024;
/// The largest distance from 0 of a coordinate or a size, in texels.
pub const MAX_COORDINATE: f64 = 100_000.0;
/// The view counts a full turn may have.
pub const STEPS: [u32; 2] = [8, 16];

/// A face of a cube, named from the character: `Front` is +Z, `Back` −Z, `Right` −X (the character's right), `Left` +X,
/// `Top` +Y, `Bottom` −Y.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Face {
    Front = 0,
    Back = 1,
    Right = 2,
    Left = 3,
    Top = 4,
    Bottom = 5,
}

impl Face {
    pub const ALL: [Face; 6] = [Face::Front, Face::Back, Face::Right, Face::Left, Face::Top, Face::Bottom];

    pub fn name(self) -> &'static str {
        match self {
            Face::Front => "front",
            Face::Back => "back",
            Face::Right => "right",
            Face::Left => "left",
            Face::Top => "top",
            Face::Bottom => "bottom",
        }
    }

    pub fn from_name(name: &str) -> Option<Face> {
        Face::ALL.into_iter().find(|face| face.name() == name)
    }

    /// The face's bit in an ink mask ([`Ink`]).
    pub fn bit(self) -> u8 {
        1 << self as u8
    }

    /// The cube corners ([`Cube::corners`]) the face's picture is placed on: where its upper-left, upper-right,
    /// lower-right and lower-left corners go. The four sides and the top are their pictures seen upright from outside
    /// (the strip right, front, left, back reads left to right around the character; the top's lower edge meets the
    /// front's upper edge). The bottom is placed as the top is, left to right along +X with its lower edge at the front,
    /// so seen from below it is the top's picture mirrored: the game's own layout.
    pub fn corners(self) -> [u8; 4] {
        FACE_CORNERS[self as usize]
    }
}

/// [`Face::corners`] by face. A corner's index has a bit per axis: 1 for the largest X, 2 for the largest Y, 4 for the largest Z.
pub const FACE_CORNERS: [[u8; 4]; 6] = [
    [6, 7, 5, 4], // front: z max, x min → max, y max → min
    [3, 2, 0, 1], // back: z min, x max → min
    [2, 6, 4, 0], // right: x min, z min → max
    [7, 3, 1, 5], // left: x max, z max → min
    [2, 3, 7, 6], // top: y max, x min → max, z min → max
    [0, 1, 5, 4], // bottom: y min, x min → max, z min → max
];

/// The picture of one face: the texel corner `(u, v)` that lands on the face's upper-left corner ([`Face::corners`]),
/// and the picture's width and height from there. A negative width or height flips the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceRect {
    pub u: f64,
    pub v: f64,
    pub w: f64,
    pub h: f64,
}

impl FaceRect {
    /// The same picture flipped left to right.
    pub fn flipped(self) -> FaceRect {
        FaceRect { u: self.u + self.w, v: self.v, w: -self.w, h: self.h }
    }

    /// Whether the picture covers no texel area (nothing to draw).
    pub fn is_empty(&self) -> bool {
        self.w == 0.0 || self.h == 0.0
    }

    /// `[u0, v0, u1, v1]`, the smallest corner first.
    pub fn bounds(&self) -> [f64; 4] {
        [self.u.min(self.u + self.w), self.v.min(self.v + self.h), self.u.max(self.u + self.w), self.v.max(self.v + self.h)]
    }
}

/// A cube's `uv` as stored.
#[derive(Clone, Debug, PartialEq)]
pub enum Uv {
    /// `[u, v]`: the box layout.
    Layout([f64; 2]),
    /// One rectangle per face, as stored (`{"uv": [u, v], "size": [w, h]}`); an absent face is not drawn.
    Faces([Option<FaceRect>; 6]),
}

/// One cube of a part, in texels of the model's space (+Y up, +Z the character's front, +X its left).
#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// The minimum corner.
    pub origin: [f64; 3],
    /// `[w, h, d]` along X, Y and Z.
    pub size: [f64; 3],
    pub uv: Uv,
    pub mirror: bool,
    /// Degrees, `Rz · Ry · Rx` about [`Cube::pivot`], applied before the part's own orientation.
    pub rotation: [f64; 3],
    /// What the rotation turns about: the stored `pivot`, or the cube's centre without one.
    pub pivot: [f64; 3],
    /// 0, or 1 for a skin's second layer over [`Cube::under`].
    pub layer: u8,
    /// Derived: each face's picture, mirror applied, by [`Face`]; `None` for a face that is absent or covers nothing.
    pub faces: [Option<FaceRect>; 6],
    /// Derived, for a cube of layer 1: the cube it lies on, the closest cube of layer 0 before it in the part.
    pub under: Option<u16>,
    /// Derived: the eight corners where the cube is drawn (indexed as [`FACE_CORNERS`] says), its rotation applied. A
    /// cube of layer 1 is drawn at the place and size of the cube under it, so these are that cube's corners.
    pub corners: [[f64; 3]; 8],
}

/// A segment's `_stykBox`: one part of a box figure.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Where the part turns, tilts and swings, and hangs from its parent.
    pub pivot: [f64; 3],
    /// The far end of its bone, where its handle is. A node's is its pivot.
    pub end: [f64; 3],
    /// Degrees: the part's orientation before any pose, `Rz · Ry · Rx` about its pivot.
    pub rest: [f64; 3],
    /// A place to join to, without cubes.
    pub node: bool,
    pub cubes: Vec<Cube>,
    /// Derived: [`Part::rest`] as a rotation matrix (rows), from `styk-math`'s sine and cosine.
    pub rest_matrix: [[f64; 3]; 3],
}

/// A figure's `_styk.box`, with what the figure's parts need worked out once.
#[derive(Clone, Debug)]
pub struct BoxFigure {
    pub version: u32,
    /// Scene units per texel.
    pub unit: f64,
    /// 8 or 16: the views of a full turn, the default of the figure's poses.
    pub steps: u32,
    /// Width and height of the texture, in texels.
    pub texture: [u32; 2],
    /// The segments (indexes into `Figure::segments`) that are parts, every parent before its children.
    pub order: Vec<u32>,
    /// For each part in [`BoxFigure::order`], the position in it of its parent part (the closest ancestor segment that is a
    /// part), or `u32::MAX` for a part that hangs from the figure's root.
    pub parent: Vec<u32>,
    /// Where the cubes of the part at each position of [`BoxFigure::order`] start in [`Ink`]; one more entry than parts.
    pub cube_start: Vec<u32>,
    /// The image asset (`Segment::asset`) every part with cubes draws: the figure's texture. `None` when no part has cubes.
    pub asset: Option<u32>,
    /// The faces with ink, once a decode of the texture has told ([`BoxFigure::resolve_ink`]).
    ink: OnceLock<Arc<Ink>>,
}

/// Which faces of each cube have ink: one mask of [`Face::bit`]s per cube, the cubes of the parts in [`BoxFigure::order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ink {
    pub masks: Vec<u8>,
}

/// A pose's `_stykBox`. Angles are degrees, as stored: they are rounded to a step when evaluated ([`step_index`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// The whole figure's turn about the upright axis: at 0 its front faces the viewer, positive turns it to the viewer's right.
    pub facing: f64,
    /// The pose's own view count, in place of the figure's.
    pub steps: Option<u32>,
    /// Turn and tilt by segment id, in ascending order of id.
    pub parts: BTreeMap<u32, PartPose>,
}

/// One part's entry in a pose; an absent value is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartPose {
    /// Adds to the turn of everything above the part.
    pub turn: f64,
    /// The part's own: positive raises its front.
    pub tilt: f64,
}

impl Pose {
    /// The part's turn and tilt; zero for a part the pose does not name.
    pub fn part(&self, segment_id: u32) -> PartPose {
        self.parts.get(&segment_id).copied().unwrap_or_default()
    }

    /// The views of a full turn in this pose: its own count, else the figure's.
    pub fn steps_in(&self, figure: &BoxFigure) -> u32 {
        self.steps.unwrap_or(figure.steps)
    }
}

/// The view an angle of `degrees` shows with `steps` views a turn: the nearest step (a half rounds away from zero), counted
/// from 0 at the front and wrapped into `0..steps`. A stored angle is kept as given; this is where it becomes a view.
pub fn step_index(degrees: f64, steps: u32) -> u32 {
    if !degrees.is_finite() || steps == 0 {
        return 0;
    }
    let step = (degrees * steps as f64 / 360.0).round();
    // The remainder of a whole number of steps is exact in f64 for any finite angle.
    let wrapped = step.rem_euclid(steps as f64);
    wrapped as u32 % steps
}

// ------------------------------------------------------------------ reading

/// The value of an optional field: absent and `null` are both none.
fn optional<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key).filter(|value| !value.is_null())
}

fn vec3(v: Option<&Value>, what: &str) -> Result<[f64; 3], String> {
    let numbers = v.and_then(Value::numbers).filter(|n| n.len() == 3).ok_or_else(|| format!("{what} is not three numbers"))?;
    if numbers.iter().any(|n| !n.is_finite() || n.abs() > MAX_COORDINATE) {
        return Err(format!("{what} is not within {MAX_COORDINATE} texels"));
    }
    Ok([numbers[0], numbers[1], numbers[2]])
}

fn vec2(v: Option<&Value>, what: &str) -> Result<[f64; 2], String> {
    let numbers = v.and_then(Value::numbers).filter(|n| n.len() == 2).ok_or_else(|| format!("{what} is not two numbers"))?;
    if numbers.iter().any(|n| !n.is_finite() || n.abs() > MAX_COORDINATE) {
        return Err(format!("{what} is not within {MAX_COORDINATE} texels"));
    }
    Ok([numbers[0], numbers[1]])
}

fn angles(v: Option<&Value>, what: &str) -> Result<[f64; 3], String> {
    match v {
        None => Ok([0.0; 3]),
        Some(v) => {
            let numbers = v.numbers().filter(|n| n.len() == 3 && n.iter().all(|a| a.is_finite())).ok_or_else(|| format!("{what} is not three finite angles"))?;
            Ok([numbers[0], numbers[1], numbers[2]])
        }
    }
}

fn flag(v: Option<&Value>, what: &str) -> Result<bool, String> {
    match v {
        None => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{what} is not true or false")),
    }
}

fn steps(v: Option<&Value>, what: &str) -> Result<u32, String> {
    match v.and_then(Value::as_f64) {
        Some(n) if STEPS.iter().any(|&s| s as f64 == n) => Ok(n as u32),
        _ => Err(format!("{what} is not 8 or 16")),
    }
}

/// `{w, h}`: whole texels from 1 to [`MAX_TEXTURE`].
fn texture(v: Option<&Value>) -> Result<[u32; 2], String> {
    let side = |key: &str| v.and_then(|t| t.get(key)).and_then(Value::as_f64).filter(|n| n.fract() == 0.0 && (1.0..=MAX_TEXTURE as f64).contains(n)).map(|n| n as u32);
    match (side("w"), side("h")) {
        (Some(w), Some(h)) => Ok([w, h]),
        _ => Err(format!("the texture size is not two whole numbers of texels from 1 to {MAX_TEXTURE}")),
    }
}

/// The rotation matrix (rows) `Rz(z) · Ry(y) · Rx(x)` of angles in degrees, each counter-clockwise seen from the positive
/// end of its axis.
pub fn rotation_matrix(degrees: [f64; 3]) -> [[f64; 3]; 3] {
    let radians = degrees.map(|d| d * std::f64::consts::PI / 180.0);
    let (sx, cx) = (styk_math::sin(radians[0]), styk_math::cos(radians[0]));
    let (sy, cy) = (styk_math::sin(radians[1]), styk_math::cos(radians[1]));
    let (sz, cz) = (styk_math::sin(radians[2]), styk_math::cos(radians[2]));
    // Rz · Ry · Rx, multiplied out.
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

fn rotate(matrix: &[[f64; 3]; 3], about: [f64; 3], p: [f64; 3]) -> [f64; 3] {
    let d = [p[0] - about[0], p[1] - about[1], p[2] - about[2]];
    let row = |r: &[f64; 3]| r[0] * d[0] + r[1] * d[1] + r[2] * d[2];
    [about[0] + row(&matrix[0]), about[1] + row(&matrix[1]), about[2] + row(&matrix[2])]
}

/// The eight corners of a box (indexed as [`FACE_CORNERS`] says), turned by `rotation` degrees about `pivot`.
fn corners_of(origin: [f64; 3], size: [f64; 3], rotation: [f64; 3], pivot: [f64; 3]) -> [[f64; 3]; 8] {
    let matrix = (rotation != [0.0; 3]).then(|| rotation_matrix(rotation));
    std::array::from_fn(|corner| {
        let p = std::array::from_fn(|axis| if corner >> axis & 1 == 1 { origin[axis] + size[axis] } else { origin[axis] });
        match &matrix {
            Some(matrix) => rotate(matrix, pivot, p),
            None => p,
        }
    })
}

/// The box layout's pictures of a cube at `[u, v]` of `size`, mirror applied.
pub fn layout_faces(uv: [f64; 2], size: [f64; 3], mirror: bool) -> [FaceRect; 6] {
    let [u, v] = uv;
    let (w, h, d) = (size[0].floor(), size[1].floor(), size[2].floor());
    let rect = |u, v, w, h| FaceRect { u, v, w, h };
    let (mut right, mut left) = (rect(u, v + d, d, h), rect(u + d + w, v + d, d, h));
    let mut faces = [rect(u + d, v + d, w, h), rect(u + 2.0 * d + w, v + d, w, h), right, left, rect(u + d, v, w, d), rect(u + d + w, v, w, d)];
    if mirror {
        std::mem::swap(&mut right, &mut left);
        faces[Face::Right as usize] = right;
        faces[Face::Left as usize] = left;
        faces = faces.map(FaceRect::flipped);
    }
    faces
}

fn cube(v: &Value, at: usize) -> Result<Cube, String> {
    if !v.is_object() {
        return Err(format!("cube {at} is not a record"));
    }
    let origin = vec3(v.get("origin"), &format!("cube {at}'s origin"))?;
    let size = vec3(v.get("size"), &format!("cube {at}'s size"))?;
    if size.iter().any(|s| *s < 0.0) {
        return Err(format!("cube {at} has a negative size"));
    }
    let mirror = flag(optional(v, "mirror"), &format!("cube {at}'s mirror"))?;
    let rotation = angles(optional(v, "rotation"), &format!("cube {at}'s rotation"))?;
    let centre = std::array::from_fn(|axis| origin[axis] + size[axis] / 2.0);
    let pivot = match optional(v, "pivot") {
        Some(p) => vec3(Some(p), &format!("cube {at}'s pivot"))?,
        None => centre,
    };
    let layer = match optional(v, "layer").map(|l| l.as_f64()) {
        None => 0,
        Some(Some(n)) if n == 0.0 || n == 1.0 => n as u8,
        Some(_) => return Err(format!("cube {at}'s layer is not 0 or 1")),
    };
    let (uv, rects) = match v.get("uv") {
        Some(value) if value.is_array() => {
            let at_uv = vec2(Some(value), &format!("cube {at}'s uv"))?;
            (Uv::Layout(at_uv), layout_faces(at_uv, size, mirror).map(Some))
        }
        Some(Value::Obj(map)) => {
            let mut stored = [None; 6];
            for (name, face) in map.iter() {
                // A name that is not a face is not drawn, and kept in the store.
                let Some(which) = Face::from_name(name) else { continue };
                if face.is_null() {
                    continue;
                }
                let corner = vec2(face.get("uv"), &format!("cube {at}'s {name} uv"))?;
                let extent = vec2(face.get("size"), &format!("cube {at}'s {name} size"))?;
                stored[which as usize] = Some(FaceRect { u: corner[0], v: corner[1], w: extent[0], h: extent[1] });
            }
            let drawn = stored.map(|face| face.map(|face| if mirror { face.flipped() } else { face }));
            (Uv::Faces(stored), drawn)
        }
        _ => return Err(format!("cube {at}'s uv is neither [u, v] nor a picture per face")),
    };
    let faces = rects.map(|face| face.filter(|face| !face.is_empty()));
    Ok(Cube { origin, size, uv, mirror, rotation, pivot, layer, faces, under: None, corners: corners_of(origin, size, rotation, pivot) })
}

/// Reads a segment's `_stykBox`. The texture it is drawn from is the figure's, so whether its pictures lie within the
/// texture is checked with the figure ([`compile`]).
pub fn parse_part(v: &Value) -> Result<Part, String> {
    if !v.is_object() {
        return Err("a box part is not a record".into());
    }
    let pivot = vec3(v.get("pivot"), "the pivot")?;
    let end = vec3(v.get("end"), "the end")?;
    let rest = angles(optional(v, "rest"), "the rest orientation")?;
    let node = flag(optional(v, "node"), "node")?;
    let list = match optional(v, "cubes") {
        None => Vec::new(),
        Some(cubes) => cubes.as_arr().ok_or("the cubes are not a list")?.to_vec(),
    };
    if list.len() > MAX_CUBES_PER_PART {
        return Err(format!("a part has more than {MAX_CUBES_PER_PART} cubes"));
    }
    if node && (!list.is_empty() || end != pivot) {
        return Err("a node has cubes, or an end that is not its pivot".into());
    }
    let mut cubes = list.iter().enumerate().map(|(at, c)| cube(c, at)).collect::<Result<Vec<_>, _>>()?;
    let mut base: Option<usize> = None;
    for at in 0..cubes.len() {
        if cubes[at].layer == 0 {
            base = Some(at);
            continue;
        }
        let under = base.ok_or_else(|| format!("cube {at} is a second layer over no cube"))?;
        cubes[at].under = Some(under as u16);
        cubes[at].corners = cubes[under].corners;
    }
    Ok(Part { pivot, end, rest, node, cubes, rest_matrix: rotation_matrix(rest) })
}

/// The pictures of `parts` (each with what to call it in a reason) lie within a texture of `texture` texels, and the parts
/// and their cubes are within the limits.
fn check_parts<'a>(texture: [u32; 2], parts: impl Iterator<Item = (String, &'a Part)>) -> Result<(), String> {
    let (mut count, mut cubes) = (0usize, 0usize);
    for (label, part) in parts {
        count += 1;
        cubes += part.cubes.len();
        for (at, cube) in part.cubes.iter().enumerate() {
            for face in Face::ALL {
                let Some(rect) = cube.faces[face as usize] else { continue };
                let [u0, v0, u1, v1] = rect.bounds();
                if u0 < 0.0 || v0 < 0.0 || u1 > texture[0] as f64 || v1 > texture[1] as f64 {
                    return Err(format!("{label}: cube {at}'s {} picture is outside the {}×{} texture", face.name(), texture[0], texture[1]));
                }
            }
        }
    }
    if count == 0 {
        return Err("a box figure has no parts".into());
    }
    if count > MAX_PARTS {
        return Err(format!("a box figure has more than {MAX_PARTS} parts"));
    }
    if cubes > MAX_CUBES {
        return Err(format!("a box figure has more than {MAX_CUBES} cubes"));
    }
    Ok(())
}

/// Reads a figure's `_styk.box` against its segments: `header` is the record, `parts` each segment's `_stykBox` as read
/// ([`parse_part`]; `None` without one). `Ok(None)` for a figure that is not a box figure. An error is the reason the
/// figure's boxes are left out: the figure is then drawn from its segments alone.
pub fn compile(header: Option<&Value>, parts: &[Option<Result<Arc<Part>, String>>], segments: &[Segment], plan: &FigurePlan) -> Result<Option<BoxFigure>, String> {
    let any_part = parts.iter().any(Option::is_some);
    let Some(header) = header.filter(|h| !h.is_null()) else {
        return if any_part { Err("a segment has a box, and its figure is not a box figure".into()) } else { Ok(None) };
    };
    if !header.is_object() {
        return Err("the box figure record is not a record".into());
    }
    let version = header.get("version").and_then(Value::as_f64);
    if version != Some(VERSION as f64) {
        return Err(format!("a box figure of version {} (this build reads version {VERSION})", version.map_or("none".into(), |v| v.to_string())));
    }
    let unit = header.get("unit").and_then(Value::as_f64).filter(|u| u.is_finite() && *u > 0.0 && *u <= MAX_COORDINATE).ok_or("the box unit is not a positive number")?;
    let steps = steps(header.get("steps"), "the box figure's steps")?;
    let texture = texture(header.get("texture"))?;
    for (at, part) in parts.iter().enumerate() {
        if let Some(Err(reason)) = part {
            return Err(format!("segment {}: {reason}", segments[at].id));
        }
    }
    let part = |index: usize| parts.get(index).and_then(|p| p.as_ref()).and_then(|p| p.as_ref().ok());
    check_parts(texture, (0..segments.len()).filter_map(|index| Some((format!("part {}", segments[index].id), &**part(index)?))))?;
    for (index, segment) in segments.iter().enumerate() {
        if part(index).is_some() && segment.parent != 0 && !plan.index_of.contains_key(&segment.parent) {
            return Err(format!("part {} hangs from segment {}, which is not there", segment.id, segment.parent));
        }
    }
    // The figure's plan is breadth first from the root, so every segment comes after the segments above it. A segment in a
    // ring is in no plan.
    let order: Vec<u32> = plan.order.iter().copied().filter(|&i| part(i as usize).is_some()).collect();
    let total = (0..segments.len()).filter(|&i| part(i).is_some()).count();
    if order.len() != total {
        return Err("a part hangs from a ring of segments".into());
    }
    let position: HashMap<u32, u32> = order.iter().enumerate().map(|(at, &index)| (index, at as u32)).collect();
    let parent = order
        .iter()
        .map(|&index| {
            let mut above = plan.parent[index as usize];
            while above != u32::MAX {
                if let Some(&at) = position.get(&above) {
                    return at;
                }
                above = plan.parent[above as usize];
            }
            u32::MAX
        })
        .collect();
    let mut cube_start = Vec::with_capacity(order.len() + 1);
    let mut cubes = 0u32;
    let mut asset = None;
    for &index in &order {
        cube_start.push(cubes);
        let found = part(index as usize).expect("a part in order");
        cubes += found.cubes.len() as u32;
        if found.cubes.is_empty() {
            continue;
        }
        let segment = &segments[index as usize];
        if segment.prim != Prim::Image {
            return Err(format!("part {} has cubes and is not an image segment", segment.id));
        }
        match asset {
            None => asset = Some(segment.asset),
            Some(first) if first != segment.asset => return Err(format!("part {} draws another picture than the figure's texture", segment.id)),
            Some(_) => {}
        }
    }
    cube_start.push(cubes);
    Ok(Some(BoxFigure { version: VERSION, unit, steps, texture, order, parent, cube_start, asset, ink: OnceLock::new() }))
}

impl BoxFigure {
    /// The faces with ink, when a decode of the texture has told ([`BoxFigure::resolve_ink`]). Until then every face is drawn:
    /// a face without ink draws nothing either way, so ink only saves records.
    pub fn ink(&self) -> Option<&Arc<Ink>> {
        self.ink.get()
    }

    /// Works out which faces have ink from the decoded texture and keeps it for every view of this definition (a style
    /// overlay of the figure shares it). `size` is the decoded picture's size in pixels, which may be a multiple of the
    /// texture's texels (a picture drawn finer); `alpha(x, y)` is the alpha of a pixel. A face has ink when a pixel whose
    /// centre lies in its picture is not transparent. Reads every pixel of the faces once: call it where the picture is
    /// decoded, off the interface thread. `segments` are the figure's.
    pub fn resolve_ink(&self, segments: &[Segment], size: [u32; 2], alpha: impl Fn(u32, u32) -> u8) -> &Arc<Ink> {
        self.ink.get_or_init(|| {
            let scale = [size[0] as f64 / self.texture[0] as f64, size[1] as f64 / self.texture[1] as f64];
            // A cube nothing is known of (segments that are not this figure's) keeps every face.
            let mut masks = vec![ALL_FACES; *self.cube_start.last().unwrap_or(&0) as usize];
            for (position, &index) in self.order.iter().enumerate() {
                let Some(part) = segments.get(index as usize).and_then(|s| s.box_part.as_ref()) else { continue };
                let start = self.cube_start[position] as usize;
                for (at, cube) in part.cubes.iter().enumerate() {
                    let Some(slot) = masks.get_mut(start + at).filter(|_| start + at < self.cube_start[position + 1] as usize) else { break };
                    *slot = Face::ALL.into_iter().filter(|face| cube.faces[*face as usize].is_some_and(|rect| inked(rect, scale, size, &alpha))).fold(0, |mask, face| mask | face.bit());
                }
            }
            Arc::new(Ink { masks })
        })
    }
}

impl Ink {
    /// The faces with ink of cube `cube` of the part at `position` of [`BoxFigure::order`].
    pub fn faces(&self, figure: &BoxFigure, position: usize, cube: usize) -> u8 {
        figure.cube_start.get(position).and_then(|start| self.masks.get(*start as usize + cube)).copied().unwrap_or(ALL_FACES)
    }
}

/// An ink mask with every face.
pub const ALL_FACES: u8 = 0x3f;

/// Whether a pixel whose centre lies in `rect` (texels, scaled by `scale` to pixels) is not transparent.
fn inked(rect: FaceRect, scale: [f64; 2], size: [u32; 2], alpha: &impl Fn(u32, u32) -> u8) -> bool {
    let [u0, v0, u1, v1] = rect.bounds();
    // Pixel x is in when u0 <= (x + 0.5) / scale < u1.
    let span = |low: f64, high: f64, scale: f64, side: u32| {
        let first = (low * scale - 0.5).ceil().max(0.0);
        let end = (high * scale - 0.5).ceil().min(side as f64);
        (first as u32, end.max(first) as u32)
    };
    let (x0, x1) = span(u0, u1, scale[0], size[0]);
    let (y0, y1) = span(v0, v1, scale[1], size[1]);
    (y0..y1).any(|y| (x0..x1).any(|x| alpha(x, y) != 0))
}

/// Reads a pose's `_stykBox`. An absent facing, part list, turn or tilt is 0.
pub fn parse_pose(v: &Value) -> Result<Pose, String> {
    if !v.is_object() {
        return Err("a box pose is not a record".into());
    }
    let finite = |value: Option<&Value>, what: &str| -> Result<f64, String> {
        match value {
            None => Ok(0.0),
            Some(value) => value.as_f64().filter(|n| n.is_finite()).ok_or_else(|| format!("the {what} is not a finite number")),
        }
    };
    let facing = finite(optional(v, "facing"), "facing")?;
    let steps = match optional(v, "steps") {
        None => None,
        Some(value) => Some(steps(Some(value), "the pose's steps")?),
    };
    let mut parts = BTreeMap::new();
    if let Some(table) = optional(v, "parts") {
        let table = table.as_obj().ok_or("the box pose's parts are not a record")?;
        if table.len() > MAX_PARTS {
            return Err(format!("a box pose names more than {MAX_PARTS} parts"));
        }
        for (key, entry) in table.iter() {
            let id = key.parse::<u32>().ok().filter(|id| (1..=65535).contains(id) && id.to_string() == **key).ok_or_else(|| format!("the box pose names part {key:?}, which is not a segment id"))?;
            if !entry.is_object() {
                return Err(format!("the box pose of part {id} is not a record"));
            }
            parts.insert(id, PartPose { turn: finite(optional(entry, "turn"), "turn")?, tilt: finite(optional(entry, "tilt"), "tilt")? });
        }
    }
    Ok(Pose { facing, steps, parts })
}

// ------------------------------------------------------------------ the box model

/// A box model: the shape of a character before it is a figure, as a reader of game art describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub version: u32,
    pub name: String,
    pub texture: [u32; 2],
    pub steps: u32,
    /// Parent before child.
    pub parts: Vec<ModelPart>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelPart {
    /// Unique in the model.
    pub id: String,
    pub name: String,
    /// The position in [`Model::parts`] of its parent, always an earlier one; `None` for a part that hangs from the root.
    pub parent: Option<usize>,
    /// What its segment stores in `_stykBox`.
    pub part: Arc<Part>,
}

/// Reads a box model. Everything a part holds is read as a segment's `_stykBox` is ([`parse_part`]); a part names its
/// parent by id, and the parent comes before it.
pub fn parse_model(v: &Value) -> Result<Model, String> {
    if !v.is_object() {
        return Err("a box model is not a record".into());
    }
    let version = v.get("version").and_then(Value::as_f64);
    if version != Some(VERSION as f64) {
        return Err(format!("a box model of version {} (this build reads version {VERSION})", version.map_or("none".into(), |v| v.to_string())));
    }
    let name = v.get("name").and_then(Value::as_str).ok_or("the box model has no name")?.to_string();
    let texture = texture(v.get("texture"))?;
    let steps = steps(v.get("steps"), "the box model's steps")?;
    let list = v.get("parts").and_then(Value::as_arr).ok_or("the box model's parts are not a list")?;
    if list.len() > MAX_PARTS {
        return Err(format!("a box model has more than {MAX_PARTS} parts"));
    }
    let mut parts: Vec<ModelPart> = Vec::with_capacity(list.len());
    let mut position: HashMap<&str, usize> = HashMap::new();
    for (at, record) in list.iter().enumerate() {
        let id = record.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).ok_or_else(|| format!("part {at} has no id"))?;
        if position.contains_key(id) {
            return Err(format!("two parts are called {id:?}"));
        }
        let name = match optional(record, "name") {
            None => id.to_string(),
            Some(name) => name.as_str().ok_or_else(|| format!("part {id:?}'s name is not text"))?.to_string(),
        };
        let parent = match optional(record, "parent") {
            None => None,
            Some(parent) => {
                let named = parent.as_str().ok_or_else(|| format!("part {id:?}'s parent is not an id"))?;
                Some(*position.get(named).ok_or_else(|| format!("part {id:?} hangs from {named:?}, which is not a part before it"))?)
            }
        };
        let part = parse_part(record).map_err(|reason| format!("part {id:?}: {reason}"))?;
        position.insert(id, at);
        parts.push(ModelPart { id: id.to_string(), name, parent, part: Arc::new(part) });
    }
    check_parts(texture, parts.iter().map(|p| (format!("part {:?}", p.id), &*p.part)))?;
    Ok(Model { version: VERSION, name, texture, steps, parts })
}
