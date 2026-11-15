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

use styk_doc::{Obj, Value};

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
/// The farthest a pose moves a part from where it hangs, along either axis of the picture, in texels ([`PartPose::offset`]): three
/// hundred times a player's height, far past any stage, and never so far that a damaged file throws a part out of reach.
pub const MAX_OFFSET: f64 = 10_000.0;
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
    /// The order of its faces in each orientation it was seen in, once worked out ([`face_order`]).
    pub orders: KeptOrders,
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
    /// Joined to a part of a box figure, the figure takes that part's orientation before its own facing (an item in a hand turns
    /// with the hand): `inherit` in `_styk.box`, absent false.
    pub inherit: bool,
    /// The segments (indexes into `Figure::segments`) that are parts, every parent before its children.
    pub order: Vec<u32>,
    /// For each part in [`BoxFigure::order`], the position in it of its parent part (the closest ancestor segment that is a
    /// part), or `u32::MAX` for a part that hangs from the figure's root.
    pub parent: Vec<u32>,
    /// Where the cubes of the part at each position of [`BoxFigure::order`] start in [`Ink`]; one more entry than parts.
    pub cube_start: Vec<u32>,
    /// The image asset (`Segment::asset`) every part with cubes draws: the figure's texture. `None` when no part has cubes.
    pub asset: Option<u32>,
    /// By segment index: the segment's position in [`BoxFigure::order`], or `u32::MAX` for a segment that is not a part.
    pub position: Vec<u32>,
    /// The faces with ink, once a decode of the texture has told ([`BoxFigure::resolve_ink`]).
    ink: OnceLock<Arc<Ink>>,
}

/// Which faces of each cube have ink: one mask of [`Face::bit`]s per cube, the cubes of the parts in [`BoxFigure::order`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ink {
    pub masks: Vec<u8>,
}

/// A pose's `_stykBox`. Angles are degrees, as stored: facing, turns and tilts are rounded to a step when evaluated ([`step_index`])
/// and held between keys; the roll is not rounded, and tweens, as the parts' offsets do.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// The whole figure's turn about the upright axis: at 0 its front faces the viewer, positive turns it to the viewer's right.
    pub facing: f64,
    /// The whole figure's turn in the picture plane about its origin, made after every other: positive turns it clockwise as the
    /// viewer sees it (the way a figure's stored angles turn), before the pose's mirror, as the facing is ([`roll_trig`]).
    pub roll: f64,
    /// The pose's own view count, in place of the figure's.
    pub steps: Option<u32>,
    /// Turn, tilt and offset by segment id, in ascending order of id.
    pub parts: BTreeMap<u32, PartPose>,
}

/// One part's entry in a pose; an absent value is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartPose {
    /// Adds to the turn of everything above the part.
    pub turn: f64,
    /// The part's own: positive raises its front.
    pub tilt: f64,
    /// How far the part is moved from where its pivot falls, `[x, y]` in texels of the model in the picture as the figure is drawn
    /// upright and unmirrored (x to the viewer's right, y up), within [`MAX_OFFSET`]: drawn `k` scene units a texel, mirrored and
    /// rolled with the figure ([`Picture::shift`]), carrying everything that hangs from the part. A move in the picture, not in
    /// depth: which faces show, their order and every depth are the part's unmoved ones. Tweened between keys, as a position is.
    pub offset: [f64; 2],
}

impl Pose {
    /// The part's turn, tilt and offset; zero for a part the pose does not name.
    pub fn part(&self, segment_id: u32) -> PartPose {
        self.parts.get(&segment_id).copied().unwrap_or_default()
    }

    /// The views of a full turn in this pose: its own count, else the figure's.
    pub fn steps_in(&self, figure: &BoxFigure) -> u32 {
        self.steps.unwrap_or(figure.steps)
    }

    /// Whether `other` shows every part in the same views as this pose: the same facing, roll and view count, and each part the same
    /// turn and tilt (an absent entry is 0). A part's offset moves it without changing where it is seen from, so its rest direction,
    /// and every swing, are the same either way.
    pub fn same_views(&self, other: &Pose) -> bool {
        let ids = self.parts.keys().chain(other.parts.keys());
        self.facing == other.facing
            && self.roll == other.roll
            && self.steps == other.steps
            && ids.into_iter().all(|&id| {
                let (a, b) = (self.part(id), other.part(id));
                a.turn == b.turn && a.tilt == b.tilt
            })
    }

    /// Whether this pose differs from `held` in what tweens between keys: the roll, or a part's offset.
    pub fn tweens_from(&self, held: &Pose) -> bool {
        self.roll != held.roll || self.parts.keys().chain(held.parts.keys()).any(|&id| self.part(id).offset != held.part(id).offset)
    }
}

/// Writes into `record`, a held key's stored `_stykBox` (every other field kept, read or not), what of `shown` tweens and differs from
/// `held`, the pose that record holds: the roll, and each part's offset. What the record tween and the tween gesture write.
pub fn write_tweened(record: &mut Obj, shown: &Pose, held: &Pose) {
    if shown.roll != held.roll {
        if shown.roll == 0.0 {
            record.remove("roll");
        } else {
            record.set("roll", Value::Num(shown.roll));
        }
    }
    let moved: Vec<(u32, [f64; 2])> = shown.parts.keys().chain(held.parts.keys()).filter(|&&id| shown.part(id).offset != held.part(id).offset).map(|&id| (id, shown.part(id).offset)).collect();
    if moved.is_empty() {
        return;
    }
    let mut parts = record.get("parts").and_then(Value::as_obj).cloned().unwrap_or_default();
    for (id, offset) in moved {
        let key = id.to_string();
        let mut entry = parts.get(&key).and_then(Value::as_obj).cloned().unwrap_or_default();
        store_offset(&mut entry, offset);
        if entry.is_empty() {
            parts.remove(&key);
        } else {
            parts.set(&key, Value::object(entry));
        }
    }
    record.set("parts", Value::object(sorted_parts(parts)));
}

/// A part's offset in its pose entry as stored: `offset: [x, y]`, removed when there is none.
pub fn store_offset(entry: &mut Obj, offset: [f64; 2]) {
    if offset == [0.0, 0.0] {
        entry.remove("offset");
    } else {
        entry.set("offset", Value::nums(&offset));
    }
}

/// A pose's part entries in ascending order of segment id, as JavaScript orders such keys (an entry added to a stored record goes
/// in its place).
fn sorted_parts(parts: Obj) -> Obj {
    let mut entries: Vec<(u32, String, Value)> = parts.iter().map(|(key, value)| (key.parse::<u32>().unwrap_or(u32::MAX), key.to_string(), value.clone())).collect();
    entries.sort_by_key(|entry| entry.0);
    let mut sorted = Obj::new();
    for (_, key, value) in entries {
        sorted.set(&key, value);
    }
    sorted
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

// ------------------------------------------------------------------ evaluation

/// How far from its start a part's handle is at least, as a share of its bone's full length: a bone seen end-on (pointing at
/// the viewer) is drawn short or not at all, and its handle must stay where a person can grab it ([`Rest::handle`]).
pub const LEVER: f64 = 0.4;

/// A turn and a tilt in whole steps of `steps` views a full turn: a part's own, made in its parent's frame over its rest
/// ([`View::of`]), or a figure's facing ([`View::facing`]). Where a part is seen from is the [`Orientation`] its own view and every
/// view above it make together. The default (no steps) is no view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub turn: u32,
    pub tilt: u32,
    pub steps: u32,
}

impl View {
    /// A part's own view: its turn and tilt in `pose`, rounded to `steps` views a turn ([`step_index`]).
    pub fn of(pose: PartPose, steps: u32) -> View {
        View { turn: step_index(pose.turn, steps), tilt: step_index(pose.tilt, steps), steps }
    }

    /// The whole figure's view: its facing, untilted (what its root is turned by).
    pub fn facing(pose: Option<&Pose>, steps: u32) -> View {
        View { turn: step_index(pose.map_or(0.0, |pose| pose.facing), steps), tilt: 0, steps }
    }

    /// The turn in sixteenths of a full turn (every view count divides 16).
    fn turn16(self) -> u32 {
        sixteenths(self.turn, self.steps)
    }

    /// The tilt in sixteenths of a full turn.
    fn tilt16(self) -> u32 {
        sixteenths(self.tilt, self.steps)
    }

    /// The turn in degrees, from 0 up to a full turn.
    pub fn turn_degrees(self) -> f64 {
        if self.steps == 0 { 0.0 } else { self.turn as f64 * 360.0 / self.steps as f64 }
    }

    /// The tilt in degrees, from 0 up to a full turn.
    pub fn tilt_degrees(self) -> f64 {
        if self.steps == 0 { 0.0 } else { self.tilt as f64 * 360.0 / self.steps as f64 }
    }
}

/// The sine and cosine of `index` steps of `steps` views a turn. A quarter turn and its multiples are exact (a face seen edge-on
/// has no area, a bone pointing at the viewer has no length); the others are `styk-math`'s, so every platform has the same bits.
pub fn step_trig(index: u32, steps: u32) -> (f64, f64) {
    static SIXTEENTHS: OnceLock<[(f64, f64); 16]> = OnceLock::new();
    if steps == 0 {
        return (0.0, 1.0);
    }
    if 16 % steps != 0 {
        let angle = (index % steps) as f64 * 2.0 * std::f64::consts::PI / steps as f64;
        return (styk_math::sin(angle), styk_math::cos(angle));
    }
    let table = SIXTEENTHS.get_or_init(|| {
        std::array::from_fn(|at| match at {
            0 => (0.0, 1.0),
            4 => (1.0, 0.0),
            8 => (0.0, -1.0),
            12 => (-1.0, 0.0),
            _ => {
                let angle = at as f64 * std::f64::consts::PI / 8.0;
                (styk_math::sin(angle), styk_math::cos(angle))
            }
        })
    });
    table[((index % steps) * (16 / steps)) as usize]
}

/// `index` steps of `steps` views a turn in sixteenths of a turn (8 and 16, the view counts there are, both divide 16).
fn sixteenths(index: u32, steps: u32) -> u32 {
    if steps == 0 || 16 % steps != 0 { 0 } else { index % steps * (16 / steps) }
}

/// A rotation, as rows.
pub type Matrix = [[f64; 3]; 3];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c]))
}

fn apply(m: &Matrix, v: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The rotation that changes nothing.
pub const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A part's orientation in its parent's frame (rows), `view` being its own turn and tilt: its rest orientation `rest`, tilted,
/// then turned about the parent's upright axis, `Ry(turn) · Rx(−tilt) · rest` (a positive tilt raises the part's front). For a
/// part that hangs from nothing turned it is its orientation in the view: X to the viewer's right, Y up, Z toward the viewer.
/// What a part is seen in is its parent's orientation times this ([`Orientation::carry`]).
pub fn orientation(rest: &Matrix, view: View) -> Matrix {
    let (st, ct) = step_trig(view.turn, view.steps);
    let (sa, ca) = step_trig(view.tilt, view.steps);
    // Ry(turn) · Rx(−tilt), multiplied out.
    let turned = [[ct, -st * sa, st * ca], [0.0, ca, sa], [-st, -ct * sa, ct * ca]];
    if *rest == IDENTITY { turned } else { product(&turned, rest) }
}

/// Where a part of a box figure is seen from: its orientation in the view, the product of its parent's orientation and its own
/// (`Ry(turn) · Rx(−tilt) · rest`, [`orientation`]) down from the root, which is the figure turned by its facing (after the
/// orientation of the part it is held by, for a figure that inherits one). A part carries what hangs from it: a body's rest, turn
/// and tilt turn and tilt its head and arms with it.
///
/// It is kept as a turn about the upright axis made after everything but the roll: while no part above has a rest or a tilt, turns
/// alone add up as whole steps, so a part is seen in exactly the view a table of sines gives (a quarter turn exact, a face seen
/// edge-on without area), whatever the number of parts that turned it. The figure's roll ([`Pose::roll`]) is made last of all, a
/// turn about the view's own axis (`Rz`), and kept apart from the matrix: it changes where a part's points are drawn (its
/// [`Picture`] places them rolled) and the direction its bone is drawn in ([`Orientation::seen`]), and nothing else, so which faces
/// point at the viewer, their order and every depth are worked out from the unrolled view, the upright figure's bit for bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orientation {
    /// The turn about the upright axis made after everything but the roll, in sixteenths of a full turn.
    pub turn: u32,
    /// What is made before that turn (rests and tilts, and the turns made after a rest or a tilt); `None` for nothing.
    pub before: Option<Matrix>,
    /// The roll made last, `[sin, cos]` of its angle about the view's axis, counter-clockwise as the viewer sees it unmirrored
    /// ([`roll_trig`]); [`NO_ROLL`] for none. A figure held by a part inherits it with the part's orientation.
    pub roll: [f64; 2],
    /// The orientation before the roll, `Ry(turn) · before` (rows): a point of the model about the part's pivot to the view, its
    /// depth and which of its faces point at the viewer.
    pub matrix: Matrix,
}

/// An [`Orientation`]'s roll when there is none.
pub const NO_ROLL: [f64; 2] = [0.0, 1.0];

impl Default for Orientation {
    fn default() -> Orientation {
        Orientation { turn: 0, before: None, roll: NO_ROLL, matrix: IDENTITY }
    }
}

/// The sine and cosine of a roll of `degrees` ([`Pose::roll`]) as a turn about the view's axis, counter-clockwise as the viewer
/// sees it: a roll turns the figure clockwise, so this is the angle `−degrees`. A quarter turn and its multiples are exact (a figure
/// lying down is its upright picture turned, point for point); the others are `styk-math`'s.
pub fn roll_trig(degrees: f64) -> [f64; 2] {
    if !degrees.is_finite() || degrees == 0.0 {
        return NO_ROLL;
    }
    let quarters = degrees / 90.0;
    if quarters.fract() == 0.0 {
        return match quarters.rem_euclid(4.0) as u32 {
            0 => NO_ROLL,
            1 => [-1.0, 0.0],
            2 => [0.0, -1.0],
            _ => [1.0, 0.0],
        };
    }
    let radians = degrees * std::f64::consts::PI / 180.0;
    [-styk_math::sin(radians), styk_math::cos(radians)]
}

/// `Rz(roll) · m`: `m` turned about the view's axis, its depth row untouched.
fn rolled(roll: [f64; 2], m: &Matrix) -> Matrix {
    if roll == NO_ROLL {
        return *m;
    }
    let [s, c] = roll;
    [std::array::from_fn(|col| c * m[0][col] - s * m[1][col]), std::array::from_fn(|col| s * m[0][col] + c * m[1][col]), m[2]]
}

impl Orientation {
    /// A figure's root turned by its facing `view` (untilted).
    pub fn facing(view: View) -> Orientation {
        Orientation::default().carry(&IDENTITY, View { tilt: 0, ..view })
    }

    /// The orientation of a part whose rest is `rest` and own view `view`, hanging from what is oriented `self`: `self ·
    /// Ry(turn) · Rx(−tilt) · rest`, the roll still made last.
    pub fn carry(&self, rest: &Matrix, view: View) -> Orientation {
        let local = View { turn: view.turn16(), tilt: view.tilt16(), steps: 16 };
        let (turn, before, matrix) = match &self.before {
            None => {
                // Turns add up: `Ry(a) · Ry(b) · Rx(−tilt) · rest` is `Ry(a + b) · Rx(−tilt) · rest`, from the table.
                let turn = (self.turn + local.turn) % 16;
                let matrix = orientation(rest, View { turn, ..local });
                let before = (local.tilt != 0 || *rest != IDENTITY).then(|| orientation(rest, View { turn: 0, ..local }));
                (turn, before, matrix)
            }
            Some(above) => {
                let before = product(above, &orientation(rest, local));
                (self.turn, Some(before), product(&orientation(&IDENTITY, View { turn: self.turn, tilt: 0, steps: 16 }), &before))
            }
        };
        Orientation { turn, before, roll: self.roll, matrix }
    }

    /// This orientation rolled `roll` more ([`roll_trig`]): the roll is made last, after the one it has.
    pub fn rolled_by(&self, roll: [f64; 2]) -> Orientation {
        if roll == NO_ROLL {
            return *self;
        }
        let [s, c] = self.roll;
        Orientation { roll: [s * roll[1] + c * roll[0], c * roll[1] - s * roll[0]], ..*self }
    }

    /// The orientation with its roll, `Rz(roll) · matrix`: where the part's bone is drawn, so what its rest direction is measured
    /// in ([`rest`]).
    pub fn seen(&self) -> Matrix {
        rolled(self.roll, &self.matrix)
    }
}

/// A part's rest direction as a view shows it ([`rest`]): the direction its bone is drawn in with no swing, so that its swing is
/// its stored angle minus [`Rest::angle`], and how far its handle is from its start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rest {
    /// The rest direction in the scene (Y down), not of unit length: the bone as drawn with no swing, or for a bone that has no
    /// direction there the axis across it.
    pub direction: [f64; 2],
    /// How long the bone is drawn in the scene (0 for a bone that points at the viewer, or a node).
    pub length: f64,
    /// Where the handle is from the start: [`Rest::length`], but at least [`LEVER`] of the bone's full length in the scene.
    pub handle: f64,
}

impl Rest {
    /// The angle of the rest direction (radians, Y down, as every stored angle), by `styk-math`: what a pose's angle is at rest,
    /// and what a command that changes a view keeps a swing from. Drawing does not need it ([`Rest::unit`]).
    pub fn angle(&self) -> f64 {
        styk_math::atan2(self.direction[1], self.direction[0])
    }

    /// The rest direction as a unit vector (the cosine and sine of [`Rest::angle`]).
    pub fn unit(&self) -> [f64; 2] {
        let [x, y] = self.direction;
        let norm = (x * x + y * y).sqrt();
        if norm > 0.0 { [x / norm, y / norm] } else { [1.0, 0.0] }
    }
}

/// The rest direction of `part` seen with orientation `orient` ([`orientation`]), drawn `k` scene units a texel (the figure's unit
/// times the pose's scale) and mirrored when `mirror`. A bone whose picture has no direction (it points at the viewer, or it has
/// no length) takes the direction of the axis of the model most across it (up first, then the character's left, then its front),
/// so its swing is defined and its handle, a lever of [`LEVER`] its length, can still be dragged round. Lengths are square roots
/// of sums of squares, the same bits on every platform; the angle is `styk-math`'s ([`Rest::angle`]).
pub fn rest(part: &Part, orient: &[[f64; 3]; 3], k: f64, mirror: bool) -> Rest {
    let flip = if mirror { -k } else { k };
    let project = |v: [f64; 3]| [flip * v[0], -k * v[1]];
    let bone = minus(part.end, part.pivot);
    let full = (bone[0] * bone[0] + bone[1] * bone[1] + bone[2] * bone[2]).sqrt() * k.abs();
    let drawn = project(apply(orient, bone));
    let length = (drawn[0] * drawn[0] + drawn[1] * drawn[1]).sqrt();
    let direction = if length > 0.0 && length > full * 1e-9 {
        drawn
    } else {
        let across = [bone[1].abs(), bone[0].abs(), bone[2].abs()];
        let axis = if across[0] <= across[1] && across[0] <= across[2] { [0.0, 1.0, 0.0] } else if across[1] <= across[2] { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
        project(apply(orient, axis))
    };
    Rest { direction, length, handle: length.max(LEVER * full) }
}

/// Where a part's points are drawn: a point `p` of the model lands at `start + linear · (orient · (p − pivot)).xy` in the scene
/// ([`Picture::point`]), its depth is `(orient · (p − pivot)).z` (larger is nearer the viewer, in texels).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Picture {
    pub orient: [[f64; 3]; 3],
    pub pivot: [f64; 3],
    /// Where the pivot is drawn.
    pub start: [f64; 2],
    /// The view's X and Y to the scene: scaled, mirrored, turned down (the scene's Y grows downward) and swung.
    pub linear: [[f64; 2]; 2],
}

impl Picture {
    /// The picture of a part whose orientation is `orient`, its pivot drawn at `start`, its stored angle's cosine and sine
    /// `direction` (`styk-math`'s; the swing is the stored angle less `rest.angle()`), `k` scene units a texel, mirrored when `mirror`.
    pub fn new(part: &Part, orient: [[f64; 3]; 3], rest: &Rest, start: [f64; 2], direction: [f64; 2], k: f64, mirror: bool) -> Picture {
        let [cos, sin] = direction;
        // The swing turns the rest direction onto the stored angle's.
        let unit = rest.unit();
        let (c, s) = (unit[0] * cos + unit[1] * sin, unit[0] * sin - unit[1] * cos);
        let flip = if mirror { -k } else { k };
        Picture { orient, pivot: part.pivot, start, linear: [[c * flip, s * k], [s * flip, -c * k]] }
    }

    /// A point of the model, about the part's pivot, in the view.
    pub fn view(&self, p: [f64; 3]) -> [f64; 3] {
        apply(&self.orient, minus(p, self.pivot))
    }

    /// Where a point of the view (about the pivot) is drawn.
    pub fn place(&self, v: [f64; 3]) -> [f64; 2] {
        [self.start[0] + self.linear[0][0] * v[0] + self.linear[0][1] * v[1], self.start[1] + self.linear[1][0] * v[0] + self.linear[1][1] * v[1]]
    }

    /// Where a point of the model is drawn.
    pub fn point(&self, p: [f64; 3]) -> [f64; 2] {
        self.place(self.view(p))
    }

    /// How far a move of `by` in the view's X and Y (texels) is drawn in the scene: `linear · by`. Of a figure's root picture
    /// ([`Picture::root`]) it is a part's offset ([`PartPose::offset`]) as the scene draws it, scaled, mirrored and rolled with the
    /// figure.
    pub fn shift(&self, by: [f64; 2]) -> [f64; 2] {
        let [[a, b], [d, e]] = self.linear;
        [a * by[0] + b * by[1], d * by[0] + e * by[1]]
    }

    /// The move in the view's X and Y that [`Picture::shift`] draws as `scene` (scene units): what a pointer's move is as a part's
    /// offset. `None` for a picture drawn at no size.
    pub fn unshift(&self, scene: [f64; 2]) -> Option<[f64; 2]> {
        let [[a, b], [d, e]] = self.linear;
        let det = a * e - b * d;
        (det != 0.0 && det.is_finite()).then(|| [(e * scene[0] - b * scene[1]) / det, (a * scene[1] - d * scene[0]) / det])
    }

    /// What the parts that hang from a figure's root are placed from: the model's origin (between the feet, on the ground) drawn
    /// at the root `start`, oriented `root` (the figure's facing, after what it inherits: [`Orientation`]), unswung and rolled.
    pub fn root(root: &Orientation, start: [f64; 2], k: f64, mirror: bool) -> Picture {
        let flip = if mirror { -k } else { k };
        Picture { orient: root.matrix, pivot: [0.0; 3], start, linear: [[flip, 0.0], [0.0, -k]] }.rolled(root.roll)
    }

    /// This picture with its points rolled `roll` ([`Orientation::roll`]) in the view before they are placed: `linear · Rz(roll)`.
    /// What a part sees ([`Picture::orient`]) stays unrolled, so its faces and depths do; a part's own picture ([`Picture::new`]) is
    /// rolled by its orientation's roll, its rest direction measured rolled ([`Orientation::seen`]).
    pub fn rolled(self, roll: [f64; 2]) -> Picture {
        if roll == NO_ROLL {
            return self;
        }
        let ([s, c], [[a, b], [d, e]]) = (roll, self.linear);
        Picture { linear: [[a * c + b * s, b * c - a * s], [d * c + e * s, e * c - d * s]], ..self }
    }
}

/// Where a part is drawn at one stored angle ([`place`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    /// Where its pivot is drawn, offset included, rounded to `f32` as joints are.
    pub start: [f64; 2],
    /// Its joint: its handle, [`Rest::handle`] from its start along the stored angle, rounded to `f32`.
    pub end: [f64; 2],
    /// Its picture, swung to the stored angle and rolled with its orientation.
    pub picture: Picture,
    /// Its pivot as the picture it hangs from sees it (about that part's pivot): its depth below that part is the `z`.
    pub pivot: [f64; 3],
}

/// Where a part seen in `orientation`, at rest along `rest`, is drawn with the stored angle `angle`: it starts where its pivot
/// falls under `above` (the picture of the part it hangs from, or the figure's root picture), moved by its `offset` (texels, as a
/// pose stores it) through the figure's root picture `root` ([`Picture::shift`]); its picture is swung onto the angle; its joint
/// is its handle. `k` scene units a texel, mirrored when `mirror`. The geometry draws a part from it and inverse kinematics places
/// a part by it, so both agree to the bit. A part that is not moved is placed with nothing added to it, not even a zero.
#[allow(clippy::too_many_arguments)]
pub fn place(above: &Picture, root: &Picture, part: &Part, orientation: &Orientation, rest: &Rest, offset: [f64; 2], angle: f64, k: f64, mirror: bool) -> Placed {
    let fround = crate::geometry::fround;
    let pivot = above.view(part.pivot);
    let mut placed = above.place(pivot);
    if offset != [0.0, 0.0] {
        let [dx, dy] = root.shift(offset);
        placed = [placed[0] + dx, placed[1] + dy];
    }
    let start = [fround(placed[0]), fround(placed[1])];
    let direction = [styk_math::cos(angle), styk_math::sin(angle)];
    let picture = Picture::new(part, orientation.matrix, rest, start, direction, k, mirror).rolled(orientation.roll);
    let end = [fround(start[0] + rest.handle * direction[0]), fround(start[1] + rest.handle * direction[1])];
    Placed { start, end, picture, pivot }
}

/// A part of a box figure as a pose shows it, by position in [`BoxFigure::order`] (`ObjectGeometry::boxes`): what its children,
/// its faces and a figure joined to it are placed from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PartGeometry {
    /// The part's own turn and tilt, in its parent's frame.
    pub view: View,
    /// Where it is seen from: its own view carried by every part above it ([`Orientation`]); `picture.orient` is its matrix.
    pub orientation: Orientation,
    pub rest: Rest,
    pub picture: Picture,
    /// The depth of its pivot from the figure's root (the model's origin), in texels, larger nearer the viewer.
    pub depth: f64,
    /// The depth of the far end of its bone (where a figure joined to a node of it hangs).
    pub end_depth: f64,
    /// The depth its faces are ordered among the other parts' by: the centre of its cubes (its pivot without any).
    pub centre_depth: f64,
    /// A limb a pinned limb slid up into what it hangs from (`crate::ik::boxes::slides_in`): drawn behind that part, their order set
    /// rather than judged ([`order_parts_setting`], `crate::ik::boxes::slid_into`).
    pub slid_in: bool,
}

/// The angle each segment of a box figure has at rest in `pose` (its swing is its stored angle minus it), by segment index into
/// `out` (as long as the figure's segments): a segment that is not a part has 0, so its stored angle is its swing. `scale` and
/// `mirror` are the pose's. What a command that changes a view keeps a pose's swings with, and what a tween interpolates swings
/// relative to.
pub fn rest_angles(figure: &crate::doc::Figure, pose: Option<&Pose>, scale: f64, mirror: bool, out: &mut [f64]) {
    rest_angles_held(figure, pose, None, scale, mirror, out);
}

/// [`rest_angles`] of a figure whose root inherits the orientation `held` of the part it is held by ([`root_of`]): an item in a
/// hand.
pub fn rest_angles_held(figure: &crate::doc::Figure, pose: Option<&Pose>, held: Option<&Orientation>, scale: f64, mirror: bool, out: &mut [f64]) {
    out.fill(0.0);
    let Some(boxes) = &figure.box_figure else { return };
    walk(boxes, &figure.segments, pose, held, |position, part, _, orientation| {
        let index = boxes.order[position] as usize;
        if let Some(slot) = out.get_mut(index) {
            *slot = rest(part, &orientation.seen(), boxes.unit * scale, mirror).angle();
        }
    });
}

/// The rest direction and drawn length of the part that is segment `index` of a box figure in `pose` ([`rest`]); `None` for a
/// segment that is not a part.
pub fn rest_of(figure: &crate::doc::Figure, pose: Option<&Pose>, scale: f64, mirror: bool, index: usize) -> Option<Rest> {
    let boxes = figure.box_figure.as_ref()?;
    let located = locate(figure, pose, None, index)?;
    let part = figure.segments.get(index)?.box_part.as_deref()?;
    Some(rest(part, &located.orientation.seen(), boxes.unit * scale, mirror))
}

/// The orientation a figure's root has in `pose` ([`View::facing`]), after the orientation `held` of the part it is held by when
/// it inherits one, then rolled by the pose's roll: what its parts are carried from.
pub fn root_of(boxes: &BoxFigure, pose: Option<&Pose>, held: Option<&Orientation>) -> Orientation {
    root_orientation(boxes.inherit, pose.map_or(boxes.steps, |pose| pose.steps_in(boxes)), pose, held)
}

/// [`root_of`] for a figure that inherits the orientation it is held by when `inherit`, its pose having `steps` views a turn. A
/// held figure's roll is made after its holder's, which its inherited orientation carries.
fn root_orientation(inherit: bool, steps: u32, pose: Option<&Pose>, held: Option<&Orientation>) -> Orientation {
    let facing = View::facing(pose, steps);
    let turned = match held.filter(|_| inherit) {
        Some(held) => held.carry(&IDENTITY, facing),
        None => Orientation::facing(facing),
    };
    turned.rolled_by(roll_trig(pose.map_or(0.0, |pose| pose.roll)))
}

/// Where a part is seen from and how deep it lies ([`locate`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Located {
    pub orientation: Orientation,
    /// The depth of its pivot from the figure's root, in texels, larger nearer the viewer.
    pub depth: f64,
    /// The depth of the far end of its bone, where its handle is and a figure joined to it hangs.
    pub end_depth: f64,
}

/// Where the part that is segment `index` of a box figure is seen from in `pose`, its root inheriting `held` ([`root_of`]), and
/// the depths of its pivot and of its bone's end from the root: what the geometry finds for it ([`PartGeometry`]), worked out
/// along its chain alone, without placing anything. `None` for a segment that is not a part.
pub fn locate(figure: &crate::doc::Figure, pose: Option<&Pose>, held: Option<&Orientation>, index: usize) -> Option<Located> {
    locate_from(figure, pose, &root_of(figure.box_figure.as_ref()?, pose, held), index)
}

/// [`locate`] with the figure's root oriented `root` ([`root_of`]).
pub fn locate_from(figure: &crate::doc::Figure, pose: Option<&Pose>, root: &Orientation, index: usize) -> Option<Located> {
    let boxes = figure.box_figure.as_ref()?;
    let target = *boxes.position.get(index).filter(|&&p| p != u32::MAX)? as usize;
    let steps = pose.map_or(boxes.steps, |pose| pose.steps_in(boxes));
    // The chain from the part up to the root, then down it.
    let mut chain = [0u16; MAX_PARTS];
    let (mut length, mut at) = (0, target as u32);
    while at != u32::MAX && length < MAX_PARTS {
        chain[length] = at as u16;
        length += 1;
        at = *boxes.parent.get(at as usize)?;
    }
    let (mut orientation, mut pivot, mut depth) = (*root, [0.0; 3], 0.0);
    let mut part = None;
    for &position in chain[..length].iter().rev() {
        let segment = figure.segments.get(*boxes.order.get(position as usize)? as usize)?;
        let here = segment.box_part.as_deref()?;
        depth += apply(&orientation.matrix, minus(here.pivot, pivot))[2];
        orientation = orientation.carry(&here.rest_matrix, View::of(pose.map_or_else(PartPose::default, |pose| pose.part(segment.id)), steps));
        pivot = here.pivot;
        part = Some(here);
    }
    let end_depth = depth + apply(&orientation.matrix, minus(part?.end, pivot))[2];
    Some(Located { orientation, depth, end_depth })
}

/// Calls `visit` for each part of a figure in order with its position, its part, its own view and its orientation in `pose`, the
/// root inheriting `held` ([`root_of`]).
pub(crate) fn walk(boxes: &BoxFigure, segments: &[Segment], pose: Option<&Pose>, held: Option<&Orientation>, visit: impl FnMut(usize, &Part, View, &Orientation)) {
    let steps = pose.map_or(boxes.steps, |pose| pose.steps_in(boxes));
    let parts = boxes.order.iter().zip(&boxes.parent).map(|(&index, &parent)| segments.get(index as usize).and_then(|segment| Some((&**segment.box_part.as_ref()?, parent, segment.id))));
    walk_parts(parts, steps, pose, &root_of(boxes, pose, held), visit);
}

/// [`walk`] over parts given in order, each with the position of its parent part (`u32::MAX` at the root) and its segment's id
/// (`None` for a place that is not a part), the root oriented `root`. The orientations are kept in the thread's own list between
/// walks: a steady frame allocates nothing here.
fn walk_parts<'p>(parts: impl Iterator<Item = Option<(&'p Part, u32, u32)>>, steps: u32, pose: Option<&Pose>, root: &Orientation, mut visit: impl FnMut(usize, &Part, View, &Orientation)) {
    thread_local! {
        static ORIENTATIONS: std::cell::RefCell<Vec<Orientation>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    // Taken out for the walk, so that a visit that walks again has a list of its own.
    let mut seen = ORIENTATIONS.with_borrow_mut(std::mem::take);
    seen.clear();
    for (position, entry) in parts.enumerate().take(MAX_PARTS) {
        let Some((part, parent, id)) = entry else {
            seen.push(*root);
            continue;
        };
        let above = if parent != u32::MAX { seen.get(parent as usize).unwrap_or(root) } else { root };
        let view = View::of(pose.map_or_else(PartPose::default, |pose| pose.part(id)), steps);
        let orientation = above.carry(&part.rest_matrix, view);
        seen.push(orientation);
        visit(position, part, view, &orientation);
    }
    ORIENTATIONS.with_borrow_mut(|list| *list = seen);
}

/// A cube's eight corners as `picture` sees them ([`Picture::view`]: about the part's pivot, in the view), indexed as
/// [`FACE_CORNERS`] says: what its faces' visibility ([`facing_in`]), its depth and its records ([`face_quads`]) are worked out
/// from, each corner turned once.
pub fn view_corners(picture: &Picture, cube: &Cube) -> [[f64; 3]; 8] {
    cube.corners.map(|corner| picture.view(corner))
}

/// The faces of `cube` that point at the viewer seen with orientation `orient`, as a mask of [`Face::bit`]s ([`facing_in`]).
pub fn facing_faces(cube: &Cube, orient: &[[f64; 3]; 3]) -> u8 {
    facing_in(&cube.corners.map(|corner| apply(orient, corner)))
}

/// The faces of a cube whose corners in the view are `corners` ([`view_corners`]) that point at the viewer, as a mask of
/// [`Face::bit`]s: the faces whose outward normal has a depth above 0 (a face seen edge-on has no area and is left out).
pub fn facing_in(corners: &[[f64; 3]; 8]) -> u8 {
    let mut mask = 0;
    for face in Face::ALL {
        let [ul, ur, _, ll] = face.corners().map(|c| corners[c as usize]);
        let (down, across) = (minus(ll, ul), minus(ur, ul));
        // The outward normal is down × across, the other way round for the bottom, whose picture lies on it mirrored (placed as
        // the top's is: [`Face::corners`]); only its depth is needed.
        let depth = down[0] * across[1] - down[1] * across[0];
        if if face == Face::Bottom { depth < 0.0 } else { depth > 0.0 } {
            mask |= face.bit();
        }
    }
    mask
}

/// One face of a cube as it is drawn ([`face_quads`]): the corner `o` and the edges `u` and `v` of its parallelogram in `f32`, as a
/// renderer places corner `(s, t)` at `(o + s·u) + t·v`, and its picture's rectangle `[u0, v0, u1, v1]` in texels: `(u0, v0)` lands
/// on `o`, `u1` at the end of `u`, `v1` at the end of `v` (a reversed pair mirrors the picture).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceQuad {
    pub face: Face,
    pub o: [f32; 2],
    pub u: [f32; 2],
    pub v: [f32; 2],
    pub rect: [f64; 4],
}

/// The faces of `cube` in `mask` drawn with `picture`, those that point at the viewer (`facing`, [`facing_in`]) among them;
/// `corners` are the cube's corners in the view ([`view_corners`]).
/// Faces that meet share their corners exactly (styk-draw `F_FACE`): every face is written from the one corner they all have, the
/// cube's corner nearest the viewer, with the cube's three edges from it as `f32` vectors, so a corner two faces share is the same
/// sum in both. A second layer has the corners of the cube under it and the same faces pointing at the viewer, so it is written
/// from the same corner and covers exactly what that cube covers.
pub fn face_quads(picture: &Picture, cube: &Cube, corners: &[[f64; 3]; 8], facing: u8, mask: u8, mut visit: impl FnMut(FaceQuad)) {
    let drawn = facing & mask;
    if drawn == 0 {
        return;
    }
    // The corner every face pointing at the viewer has: on each axis, the side whose face points at the viewer.
    let near = (facing & Face::Left.bit() != 0) as usize | ((facing & Face::Top.bit() != 0) as usize) << 1 | ((facing & Face::Front.bit() != 0) as usize) << 2;
    let world = |corner: usize| picture.place(corners[corner]);
    let o64 = world(near);
    let o = [o64[0] as f32, o64[1] as f32];
    let edges: [[f32; 2]; 3] = std::array::from_fn(|axis| {
        let p = world(near ^ 1 << axis);
        [(p[0] - o64[0]) as f32, (p[1] - o64[1]) as f32]
    });
    for face in Face::ALL {
        let Some(rect) = cube.faces[face as usize].filter(|_| drawn & face.bit() != 0) else { continue };
        let [ul, ur, lr, ll] = face.corners().map(usize::from);
        // The picture's corner at each corner of the face.
        let texel = |corner: usize| -> [f64; 2] {
            let across = corner == ur || corner == lr;
            let down = corner == ll || corner == lr;
            [rect.u + if across { rect.w } else { 0.0 }, rect.v + if down { rect.h } else { 0.0 }]
        };
        // The face's picture runs across along the axis from its upper-left to its upper-right corner, down along the other.
        let (across, down) = ((ul ^ ur).trailing_zeros() as usize, (ul ^ ll).trailing_zeros() as usize);
        let (start, end_u, end_v) = (texel(near), texel(near ^ 1 << across), texel(near ^ 1 << down));
        visit(FaceQuad { face, o, u: edges[across], v: edges[down], rect: [start[0], start[1], end_u[0], end_v[1]] });
    }
}

/// The faces of `part` drawn with `picture` that point at the viewer and have ink (`mask(cube)`: that cube's mask of
/// [`Face::bit`]s), with the cube each belongs to, back to front: face by face in the order a depth test shows them
/// ([`face_order`]), each followed by the same face of every second layer over its cube, in the order of the cubes (each lies
/// exactly on the face under it). A part with one cube of layer 0 is in its own order as it stands (the faces of one box that point
/// at the viewer never overlap), each second layer after it. Every face is written from its cube's corners ([`face_quads`]), so
/// faces that meet share their corners whatever order they are drawn in.
pub fn part_faces(picture: &Picture, part: &Part, mask: impl Fn(usize) -> u8, mut visit: impl FnMut(usize, FaceQuad)) {
    if part.cubes.iter().filter(|cube| cube.layer == 0).count() <= 1 {
        for (at, cube) in part.cubes.iter().enumerate() {
            let corners = view_corners(picture, cube);
            face_quads(picture, cube, &corners, facing_in(&corners), mask(at), |quad| visit(at, quad));
        }
        return;
    }
    let order = face_order(part, &picture.orient);
    // Each cube's corners in the view and its faces pointing at the viewer, once (a second layer has the corners of the cube under it).
    thread_local! {
        static CORNERS: std::cell::RefCell<Vec<([[f64; 3]; 8], u8)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut seen = CORNERS.with_borrow_mut(std::mem::take);
    seen.clear();
    seen.extend(part.cubes.iter().map(|cube| {
        let corners = view_corners(picture, cube);
        (corners, facing_in(&corners))
    }));
    for &entry in order.iter() {
        let (base, face) = ((entry >> 3) as usize, Face::ALL[(entry & 7) as usize]);
        for (at, cube) in part.cubes.iter().enumerate().skip(base).filter(|&(at, cube)| at == base || cube.under == Some(base as u16)) {
            let (corners, facing) = &seen[at];
            face_quads(picture, cube, corners, *facing, mask(at) & face.bit(), |quad| visit(at, quad));
        }
    }
    CORNERS.with_borrow_mut(|kept| *kept = seen);
}

// ------------------------------------------------------------------ the order of boxes

/// The most pairs of boxes whose order is worked out for one figure's parts in a frame, or for one part's boxes in a view
/// ([`in_front`], only pairs whose pictures' bounds overlap count): the rest are left to the guess. The game's largest shapes test a
/// few hundred; a flat item's 64 slabs about two hundred.
pub const MAX_ORDER_TESTS: usize = 4096;

/// A box as a picture shows it: its centre and its three half-edges, `x` and `y` in the picture (the scene's units, or the view's
/// texels), `z` its depth (texels, larger nearer the viewer), and the bounds of its picture. What the order of boxes is worked out
/// from ([`in_front`]). Any box of the stored form is one, a cube's own rotation and a part's orientation included: an affine image
/// of a cube.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Solid {
    pub centre: [f64; 3],
    pub half: [[f64; 3]; 3],
    /// `[x0, y0, x1, y1]`.
    pub bounds: [f64; 4],
    /// The outline of its picture ([`Solid::outline`]), how many corners it has and twice its area: worked out once, every pair it is
    /// judged in reads them.
    outline: [[f64; 2]; 6],
    corners: u8,
    area: f64,
}

impl Solid {
    /// `cube` of a part drawn with `picture` (in the scene), its pivot `depth` from the figure's root.
    pub fn of(picture: &Picture, depth: f64, cube: &Cube) -> Solid {
        Solid::new(cube, &picture.orient, picture.pivot, |v| {
            let [x, y] = picture.shift([v[0], v[1]]);
            [x, y, v[2]]
        })
        .moved(picture.start, depth)
    }

    /// A flat solid: a parallelogram (a face) about `centre` with half-edges `a` and `b`.
    pub fn flat(centre: [f64; 3], a: [f64; 3], b: [f64; 3]) -> Solid {
        Solid::about(centre, [a, b, [0.0; 3]])
    }

    /// The solid about `centre` with half-edges `half`, its bounds and outline worked out.
    fn about(centre: [f64; 3], half: [[f64; 3]; 3]) -> Solid {
        let reach = |k: usize| half.iter().map(|h: &[f64; 3]| h[k].abs()).sum::<f64>();
        let (rx, ry) = (reach(0), reach(1));
        let mut solid = Solid { centre, half, bounds: [centre[0] - rx, centre[1] - ry, centre[0] + rx, centre[1] + ry], ..Default::default() };
        let (outline, corners) = solid.outline();
        (solid.outline, solid.corners, solid.area) = (outline, corners as u8, twice_area(&outline[..corners]));
        solid
    }

    /// The box about `pivot`, each vector of the view (`orient` applied) taken through `picture`.
    fn new(cube: &Cube, orient: &Matrix, pivot: [f64; 3], picture: impl Fn([f64; 3]) -> [f64; 3]) -> Solid {
        let [low, high] = [cube.corners[0], cube.corners[7]];
        let centre = picture(apply(orient, std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0 - pivot[axis])));
        let half = std::array::from_fn(|axis| picture(apply(orient, std::array::from_fn(|k| (cube.corners[1 << axis][k] - low[k]) / 2.0))));
        Solid::about(centre, half)
    }

    /// The box with its centre drawn `by` further (its pivot's place) and `depth` nearer.
    fn moved(self, by: [f64; 2], depth: f64) -> Solid {
        let [x, y, z] = self.centre;
        let b = self.bounds;
        let outline = self.outline.map(|[cx, cy]| [cx + by[0], cy + by[1]]);
        Solid { centre: [x + by[0], y + by[1], z + depth], bounds: [b[0] + by[0], b[1] + by[1], b[2] + by[0], b[3] + by[1]], outline, ..self }
    }

    /// The outline of its picture, a convex polygon (counter-clockwise with x right and y up), and how many corners it has: the
    /// picture of a box is its centre and the sum of its three half-edges either way, so its edges are the half-edges twice over,
    /// each taken pointing up, in the order they turn, walked forward and then back. Six corners, four for a box seen along an edge
    /// or one without depth, fewer for one with no area.
    fn outline(&self) -> ([[f64; 2]; 6], usize) {
        let mut edges = [[0.0; 2]; 3];
        let mut count = 0;
        for h in &self.half {
            if h[0] == 0.0 && h[1] == 0.0 {
                continue;
            }
            edges[count] = if h[1] < 0.0 || (h[1] == 0.0 && h[0] < 0.0) { [-h[0], -h[1]] } else { [h[0], h[1]] };
            count += 1;
        }
        // Pointing up, they turn from right to left: one comes before another when the other is counter-clockwise from it.
        edges[..count].sort_by(|a, b| 0f64.total_cmp(&(a[0] * b[1] - a[1] * b[0])));
        let mut corner = [self.centre[0] - edges.iter().map(|e| e[0]).sum::<f64>(), self.centre[1] - edges.iter().map(|e| e[1]).sum::<f64>()];
        let mut corners = [[0.0; 2]; 6];
        for (at, slot) in corners.iter_mut().enumerate().take(2 * count) {
            *slot = corner;
            let (edge, sign) = (edges[at % count], if at < count { 2.0 } else { -2.0 });
            corner = [corner[0] + sign * edge[0], corner[1] + sign * edge[1]];
        }
        (corners, 2 * count)
    }

    /// The depth of its surface nearest the viewer at `point` of its picture: the largest depth of the faces pointing at the viewer
    /// whose pictures hold the point (of each pair of opposite faces, the one whose half-edge across it points at the viewer, as
    /// [`Solid::front_faces`] says). `None` outside its picture.
    fn front(&self, point: [f64; 2]) -> Option<f64> {
        let d = [point[0] - self.centre[0], point[1] - self.centre[1]];
        let mut front: Option<f64> = None;
        for k in 0..3 {
            let (hi, hj, hk) = (self.half[(k + 1) % 3], self.half[(k + 2) % 3], self.half[k]);
            let det = hi[0] * hj[1] - hi[1] * hj[0];
            if det == 0.0 {
                continue;
            }
            // The face where the box's coordinate along `hk` is `side`: the point is `centre + side·hk + u·hi + v·hj` there.
            let side = if hk[2] < 0.0 { -1.0 } else { 1.0 };
            let r = [d[0] - side * hk[0], d[1] - side * hk[1]];
            let (u, v) = ((r[0] * hj[1] - r[1] * hj[0]) / det, (hi[0] * r[1] - hi[1] * r[0]) / det);
            if u.abs() <= 1.0 + 1e-9 && v.abs() <= 1.0 + 1e-9 {
                let z = self.centre[2] + side * hk[2] + u * hi[2] + v * hj[2];
                front = Some(front.map_or(z, |nearest| nearest.max(z)));
            }
        }
        front
    }
}

impl Solid {
    /// Whether its picture and `other`'s overlap with some area, not only touching: no edge of either outline separates them (two
    /// convex pictures that do not overlap are separated along a side of one), each overlapping along every side by more than a
    /// billionth of their reach there.
    fn overlaps(&self, other: &Solid) -> bool {
        if self.corners < 4 || other.corners < 4 {
            return false;
        }
        let reach = |solid: &Solid, n: [f64; 2]| solid.half.iter().map(|h| (h[0] * n[0] + h[1] * n[1]).abs()).sum::<f64>();
        self.half.iter().chain(other.half.iter()).all(|h| {
            let n = [-h[1], h[0]];
            if n == [0.0, 0.0] {
                return true;
            }
            let (ra, rb) = (reach(self, n), reach(other, n));
            let apart = ((other.centre[0] - self.centre[0]) * n[0] + (other.centre[1] - self.centre[1]) * n[1]).abs();
            ra + rb - apart > (ra + rb) * 1e-9
        })
    }

    /// Whether `point` lies inside its picture, more than a billionth of its size from its outline: a point on an edge (a centre on
    /// the side of a box it touches) is on it however the picture is turned and rounded.
    fn holds(&self, point: [f64; 2]) -> bool {
        let count = self.corners as usize;
        let margin = 1e-9 * (self.bounds[2] - self.bounds[0] + self.bounds[3] - self.bounds[1]);
        count >= 4
            && (0..count).all(|at| {
                let (p, q) = (self.outline[at], self.outline[(at + 1) % count]);
                let edge = [q[0] - p[0], q[1] - p[1]];
                edge[0] * (point[1] - p[1]) - edge[1] * (point[0] - p[0]) > margin * (edge[0].abs() + edge[1].abs())
            })
    }
}

/// Twice the signed area of a polygon (positive counter-clockwise with x right and y up).
fn twice_area(corners: &[[f64; 2]]) -> f64 {
    (0..corners.len())
        .map(|at| {
            let (a, b) = (corners[at], corners[(at + 1) % corners.len()]);
            a[0] * b[1] - a[1] * b[0]
        })
        .sum()
}

/// A convex polygon being clipped: up to sixteen corners (a convex polygon of six sides clipped by one of six has at most twelve),
/// clipped from one of its two lists into the other and back, nothing copied.
#[derive(Clone, Copy)]
struct Polygon {
    lists: [[[f64; 2]; 16]; 2],
    /// The list that holds it, and how many corners.
    list: usize,
    count: usize,
}

impl Polygon {
    fn of(corners: &[[f64; 2]]) -> Polygon {
        let mut polygon = Polygon { lists: [[[0.0; 2]; 16]; 2], list: 0, count: corners.len().min(16) };
        polygon.lists[0][..polygon.count].copy_from_slice(&corners[..polygon.count]);
        polygon
    }

    fn corners(&self) -> &[[f64; 2]] {
        &self.lists[self.list][..self.count]
    }

    /// The part where `side` is not negative (`side` linear); `false` when less than a triangle is left.
    fn clip(&mut self, side: impl Fn([f64; 2]) -> f64) -> bool {
        let [first, second] = &mut self.lists;
        let (from, to) = if self.list == 0 { (&*first, second) } else { (&*second, first) };
        let mut kept = 0;
        let mut last = from[self.count - 1];
        let mut last_side = side(last);
        for &corner in &from[..self.count] {
            let here = side(corner);
            if (last_side >= 0.0) != (here >= 0.0) && kept < 16 {
                let f = last_side / (last_side - here);
                to[kept] = [last[0] + f * (corner[0] - last[0]), last[1] + f * (corner[1] - last[1])];
                kept += 1;
            }
            if here >= 0.0 && kept < 16 {
                to[kept] = corner;
                kept += 1;
            }
            (last, last_side) = (corner, here);
        }
        (self.list, self.count) = (1 - self.list, kept);
        kept >= 3
    }

    /// The part inside the convex polygon `corners` (counter-clockwise).
    fn clip_by(&mut self, corners: &[[f64; 2]]) -> bool {
        (0..corners.len()).all(|at| {
            let (p, q) = (corners[at], corners[(at + 1) % corners.len()]);
            self.clip(|x| (q[0] - p[0]) * (x[1] - p[1]) - (q[1] - p[1]) * (x[0] - p[0]))
        })
    }
}

/// A face of a box that points at the viewer: its picture (counter-clockwise) and its depth as a function of a point of it,
/// `depth + slope · (point − at)`.
struct FrontFace {
    corners: [[f64; 2]; 4],
    at: [f64; 2],
    depth: f64,
    slope: [f64; 2],
}

impl FrontFace {
    fn depth(&self, p: [f64; 2]) -> f64 {
        self.depth + self.slope[0] * (p[0] - self.at[0]) + self.slope[1] * (p[1] - self.at[1])
    }
}

impl Solid {
    /// The depths it spans, farthest and nearest.
    fn depths(&self) -> [f64; 2] {
        let reach = self.half.iter().map(|h| h[2].abs()).sum::<f64>();
        [self.centre[2] - reach, self.centre[2] + reach]
    }

    /// Its faces that point at the viewer (up to three, the faces of its picture): of each pair of opposite faces the one whose
    /// half-edge across it points at the viewer (a box's edges meet square, so that half-edge is the face's outward normal); a face
    /// seen edge-on has no picture and is left out.
    fn front_faces(&self, mut visit: impl FnMut(FrontFace)) {
        for k in 0..3 {
            let (hi, hj, hk) = (self.half[(k + 1) % 3], self.half[(k + 2) % 3], self.half[k]);
            let det = hi[0] * hj[1] - hi[1] * hj[0];
            if det == 0.0 {
                continue;
            }
            let side = if hk[2] < 0.0 { -1.0 } else { 1.0 };
            let at = [self.centre[0] + side * hk[0], self.centre[1] + side * hk[1]];
            let mut corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[u, v]| [at[0] + u * hi[0] + v * hj[0], at[1] + u * hi[1] + v * hj[1]]);
            if det < 0.0 {
                corners.reverse();
            }
            // The depth is `centre + side·hk + u·hi + v·hj` where the point is: its slope is the inverse of [hi hj] applied to the depths.
            let slope = [(hj[1] * hi[2] - hi[1] * hj[2]) / det, (hi[0] * hj[2] - hj[0] * hi[2]) / det];
            visit(FrontFace { corners, at, depth: self.centre[2] + side * hk[2], slope });
        }
    }

    /// Whether it and `other` do not pass through each other (they may touch): a plane separates them. Two boxes that do not meet
    /// are separated by a plane along two of their edges (a face of one, or an edge of each), which this tries; an affine picture of
    /// them keeps that, so the scene's units serve.
    fn apart(&self, other: &Solid) -> bool {
        let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let between = [other.centre[0] - self.centre[0], other.centre[1] - self.centre[1], other.centre[2] - self.centre[2]];
        let separates = |axis: [f64; 3]| {
            let reach = |solid: &Solid| solid.half.iter().map(|&h| dot(h, axis).abs()).sum::<f64>();
            let (sum, distance) = (reach(self) + reach(other), dot(between, axis).abs());
            sum > 0.0 && distance >= sum * (1.0 - 1e-9)
        };
        let faces = |solid: &Solid| [0, 1, 2].map(|k| cross(solid.half[(k + 1) % 3], solid.half[(k + 2) % 3]));
        faces(self).into_iter().chain(faces(other)).any(separates)
            || (0..9).any(|at| separates(cross(self.half[at / 3], other.half[at % 3])))
    }

    /// Over how much of the overlap of the two pictures (twice the area) each of the two is nearer the viewer: their faces pointing
    /// at the viewer tile their pictures, and over the overlap of a face of each the difference of their depths is linear, so the
    /// overlap is split exactly where it changes sign.
    fn fronts(&self, other: &Solid) -> [f64; 2] {
        let mut split = [0.0; 2];
        self.front_faces(|mine| {
            other.front_faces(|theirs| {
                let mut both = Polygon::of(&mine.corners);
                if !both.clip_by(&theirs.corners) {
                    return;
                }
                let whole = twice_area(both.corners());
                let nearer = |p: [f64; 2]| mine.depth(p) - theirs.depth(p);
                let mut ahead = both;
                let front = if ahead.clip(nearer) { twice_area(ahead.corners()) } else { 0.0 };
                split[0] += front;
                split[1] += (whole - front).max(0.0);
            });
        });
        split
    }
}

/// Where the pictures of `a` and `b` overlap: a point inside the overlap (its centroid) and twice its area. `None` where
/// they do not overlap, or only touch: an overlap of no more than a millionth of the smaller picture.
fn overlap(a: &Solid, b: &Solid) -> Option<([f64; 2], f64)> {
    let (na, nb) = (a.corners as usize, b.corners as usize);
    if na < 4 || nb < 4 {
        return None;
    }
    let smaller = a.area.min(b.area);
    if !(smaller > 0.0) {
        return None;
    }
    let mut both = Polygon::of(&a.outline[..na]);
    if !both.clip_by(&b.outline[..nb]) {
        return None;
    }
    let area = twice_area(both.corners());
    if !(area > smaller * 1e-6) {
        return None;
    }
    // Its centroid, the middle of its area: a corner listed twice, as clipping at a corner may list it, adds nothing.
    let corners = both.corners();
    let mut sum = [0.0; 2];
    for at in 0..corners.len() {
        let (p, q) = (corners[at], corners[(at + 1) % corners.len()]);
        let cross = p[0] * q[1] - p[1] * q[0];
        sum = [sum[0] + (p[0] + q[0]) * cross, sum[1] + (p[1] + q[1]) * cross];
    }
    Some(([sum[0] / (3.0 * area), sum[1] / (3.0 * area)], area))
}

/// Which of two boxes is in front where their pictures overlap: over how much of the overlap (twice its area) `a` is nearer the
/// viewer, and over how much `b` is. `None` where the pictures do not overlap (or only touch: two boxes side by side, a head on a
/// body) or neither is nearer anywhere.
///
/// Two convex solids that do not pass through each other are exact this way round: along every line of sight through the overlap
/// one lies wholly in front of the other, and the same one along every line, or the solids would meet between two such lines. So
/// one of the two numbers is the whole overlap and the other 0, found at one point of it (or from their depths alone, when one lies
/// wholly in front of the other). A box inside another (a coat around a body) is behind it everywhere. Where two boxes truly pass
/// through each other (arms crossed through a robe), no order of the two is right everywhere: the overlap is split exactly where
/// each is nearer, and the order right over more of it is the one taken. Every number here is a sum, product or quotient, so every
/// platform decides alike.
pub fn in_front(a: &Solid, b: &Solid) -> Option<[f64; 2]> {
    judge(a, b, true).map(|(split, _)| split)
}

/// [`in_front`], and the point of the overlap it was judged at. Not `exact`, two boxes whose depths overlap are judged at that one
/// point whether or not they pass through each other: exact for two that do not, and for two that do, the whole overlap goes to the
/// one nearer there, without the split (what a figure's parts are ordered by in every frame, where limbs swung across a body in
/// the picture pass through it all the time: the split is worked out only where the boxes of two parts disagree).
fn judge(a: &Solid, b: &Solid, exact: bool) -> Option<([f64; 2], [f64; 2])> {
    if !bounds_meet(a.bounds, b.bounds) {
        return None;
    }
    if !exact {
        return judge_at_a_point(a, b);
    }
    let (point, area) = overlap(a, b)?;
    let (da, db) = (a.depths(), b.depths());
    if da[0] >= db[1] {
        return Some(([area, 0.0], point));
    }
    if db[0] >= da[1] {
        return Some(([0.0, area], point));
    }
    if exact && !a.apart(b) {
        let split = a.fronts(b);
        return (split[0] > area * 1e-6 || split[1] > area * 1e-6).then_some((split, point));
    }
    let (za, zb) = (a.front(point)?, b.front(point)?);
    let level = 1e-9 * (1.0 + za.abs().max(zb.abs()));
    if za > zb + level {
        Some(([area, 0.0], point))
    } else if zb > za + level {
        Some(([0.0, area], point))
    } else {
        None
    }
}

/// [`judge`] not exact, cheaply: whether the pictures overlap by their sides alone, then their depths, then the two surfaces nearest
/// the viewer at one point of both pictures (one box's centre inside the other's picture, else the middle of the overlap). Each
/// side's number is 1 for the one in front: only its sign is read, unless the boxes of two parts disagree, where every pair is
/// judged again exactly.
fn judge_at_a_point(a: &Solid, b: &Solid) -> Option<([f64; 2], [f64; 2])> {
    if !a.overlaps(b) {
        return None;
    }
    let point = if a.holds([b.centre[0], b.centre[1]]) {
        [b.centre[0], b.centre[1]]
    } else if b.holds([a.centre[0], a.centre[1]]) {
        [a.centre[0], a.centre[1]]
    } else {
        overlap(a, b)?.0
    };
    let (da, db) = (a.depths(), b.depths());
    let (za, zb) = if da[0] >= db[1] || db[0] >= da[1] { (da[1], db[1]) } else { (a.front(point)?, b.front(point)?) };
    let level = 1e-9 * (1.0 + za.abs().max(zb.abs()));
    if za > zb + level {
        Some(([1.0, 0.0], point))
    } else if zb > za + level {
        Some(([0.0, 1.0], point))
    } else {
        None
    }
}

/// Whether `solid` is the one of `group` nearest the viewer at `point`: none of the others' surfaces is nearer there.
fn frontmost(solid: &Solid, group: &[Solid], point: [f64; 2]) -> bool {
    let Some(own) = solid.front(point) else { return false };
    group.iter().all(|other| other == solid || other.front(point).is_none_or(|depth| depth <= own + 1e-9 * (1.0 + own.abs())))
}

/// How an order of boxes was found ([`order_parts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ordered {
    /// Pairs whose pictures overlap that the order of their boxes put one behind the other.
    pub ordered: u32,
    /// Pairs of parts whose boxes disagree (a box of each in front of a box of the other: a hand in a sleeve). A part is one item,
    /// so it cannot be drawn between another's boxes: the one in front over the larger overlap is drawn in front.
    pub interleaved: u32,
    /// Pairs of boxes that pass through each other, each nearer the viewer over some of their overlap: no order of the two is right
    /// everywhere ([`in_front`]). Counted where the split is worked out: between parts, only where their boxes disagree.
    pub crossing: u32,
    /// Boxes in a circle (each in front of the next, the last in front of the first): no order is right; the guess broke it.
    pub circles: u32,
    /// Pairs left to the guess past [`MAX_ORDER_TESTS`].
    pub untested: u32,
}

/// The lists an order is worked out in, the thread's own and kept between orders: a steady frame allocates nothing here.
#[derive(Default)]
struct OrderLists {
    solids: Vec<Solid>,
    /// By group: its solids in `solids`, and the bounds of all of them.
    groups: Vec<(u32, u32, [f64; 4])>,
    /// By group, a row of bits: group `j` is drawn after group `i` when bit `j` of row `i` is set.
    after: Vec<u64>,
    degree: Vec<u32>,
    done: Vec<bool>,
    guess: Vec<(f64, u16)>,
    faces: Vec<Solid>,
    /// The pairs of boxes of two groups judged (by their places in `solids`), with where.
    judged: Vec<([f64; 2], [f64; 2], u32, u32)>,
    order: Vec<u16>,
}

thread_local! {
    static ORDER_LISTS: std::cell::RefCell<OrderLists> = std::cell::RefCell::new(OrderLists::default());
}

/// Runs `f` with the thread's order lists, taken out while it runs so that an order worked out inside it has lists of its own.
fn with_order_lists<R>(f: impl FnOnce(&mut OrderLists) -> R) -> R {
    let mut lists = ORDER_LISTS.with_borrow_mut(std::mem::take);
    let result = f(&mut lists);
    ORDER_LISTS.with_borrow_mut(|kept| *kept = lists);
    result
}

/// Whether two bounds `[x0, y0, x1, y1]` overlap with some area.
fn bounds_meet(p: [f64; 4], q: [f64; 4]) -> bool {
    p[2] > q[0] && q[2] > p[0] && p[3] > q[1] && q[3] > p[1]
}

impl OrderLists {
    /// The groups of solids given (`groups`, in the order of the guess: the farther first) drawn back to front, into `order` as
    /// positions in that list: each group after every group whose boxes are behind its own where their pictures overlap (summed over
    /// its boxes, the larger overlap winning where they disagree), and otherwise in the guess's order, which also breaks a circle.
    fn solve(&mut self, exact: bool, set: &[(u16, u16)]) -> Ordered {
        let count = self.groups.len();
        let words = count.div_ceil(64);
        self.after.clear();
        self.after.resize(count * words, 0);
        let mut found = Ordered::default();
        let mut tests = 0;
        for i in 0..count {
            for j in i + 1..count {
                // A pair whose order is set is not judged.
                if let Some(&(behind, front)) = set.iter().find(|&&(a, b)| (a as usize, b as usize) == (i, j) || (a as usize, b as usize) == (j, i)) {
                    let (behind, front) = (behind as usize, front as usize);
                    self.after[behind * words + front / 64] |= 1 << (front % 64);
                    found.ordered += 1;
                    continue;
                }
                let ((a0, a1, ab), (b0, b1, bb)) = (self.groups[i], self.groups[j]);
                if !bounds_meet(ab, bb) {
                    continue;
                }
                // How much of the overlap of their pictures each is in front over.
                let (mut front_i, mut front_j) = (0.0, 0.0);
                let (mut votes_i, mut votes_j) = (false, false);
                let (group_i, group_j) = (&self.solids[a0 as usize..a1 as usize], &self.solids[b0 as usize..b1 as usize]);
                self.judged.clear();
                for (at_a, a) in (a0..).zip(group_i) {
                    for (at_b, b) in (b0..).zip(group_j) {
                        if !bounds_meet(a.bounds, b.bounds) {
                            continue;
                        }
                        if tests == MAX_ORDER_TESTS {
                            found.untested += 1;
                            continue;
                        }
                        tests += 1;
                        if let Some(([a_front, b_front], point)) = judge(a, b, exact) {
                            front_i += a_front;
                            front_j += b_front;
                            found.crossing += u32::from(a_front > 0.0 && b_front > 0.0);
                            votes_i |= a_front > b_front;
                            votes_j |= b_front > a_front;
                            self.judged.push(([a_front, b_front], point, at_a, at_b));
                        }
                    }
                }
                // Boxes of each in front of boxes of the other: the order right over more of what shows of the two (a part's own
                // boxes hide each other: of three crossed arms seen from the side, the near one hides the others), counting only the
                // pairs whose two boxes are each the front one of its group where they were judged.
                if votes_i && votes_j {
                    found.interleaved += 1;
                    let (mut shown_i, mut shown_j) = (0.0, 0.0);
                    for &(judged, point, a, b) in &self.judged {
                        let (a, b) = (&self.solids[a as usize], &self.solids[b as usize]);
                        // Where two boxes pass through each other, the overlap split exactly where each is nearer.
                        let split = if exact { Some(judged) } else { judge(a, b, true).map(|(split, _)| split) };
                        let Some(split) = split else { continue };
                        found.crossing += u32::from(!exact && split[0] > 0.0 && split[1] > 0.0);
                        if frontmost(a, group_i, point) && frontmost(b, group_j, point) {
                            shown_i += split[0];
                            shown_j += split[1];
                        }
                    }
                    if shown_i != shown_j {
                        (front_i, front_j) = (shown_i, shown_j);
                    }
                }
                if front_i > front_j {
                    self.after[j * words + i / 64] |= 1 << (i % 64);
                    found.ordered += 1;
                } else if front_j > front_i {
                    self.after[i * words + j / 64] |= 1 << (j % 64);
                    found.ordered += 1;
                }
            }
        }
        // Each in turn the first in the guess's order with nothing left to draw behind it; in a circle, the first left.
        self.degree.clear();
        self.degree.resize(count, 0);
        for row in self.after.chunks(words.max(1)).take(count) {
            for (word, &bits) in row.iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    self.degree[word * 64 + bits.trailing_zeros() as usize] += 1;
                    bits &= bits - 1;
                }
            }
        }
        self.done.clear();
        self.done.resize(count, false);
        self.order.clear();
        let mut first = 0;
        for _ in 0..count {
            while self.done[first] {
                first += 1;
            }
            let next = match (first..count).find(|&at| !self.done[at] && self.degree[at] == 0) {
                Some(at) => at,
                None => {
                    found.circles += 1;
                    first
                }
            };
            self.done[next] = true;
            self.order.push(next as u16);
            for (word, &bits) in self.after[next * words..(next + 1) * words].iter().enumerate() {
                let mut bits = bits;
                while bits != 0 {
                    let at = word * 64 + bits.trailing_zeros() as usize;
                    self.degree[at] = self.degree[at].saturating_sub(1);
                    bits &= bits - 1;
                }
            }
        }
        found
    }

    /// Adds a group of the solids `solids`.
    fn group(&mut self, solids: impl Iterator<Item = Solid>) {
        let start = self.solids.len() as u32;
        let mut bounds = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for solid in solids {
            let b = solid.bounds;
            bounds = [bounds[0].min(b[0]), bounds[1].min(b[1]), bounds[2].max(b[2]), bounds[3].max(b[3])];
            self.solids.push(solid);
        }
        self.groups.push((start, self.solids.len() as u32, bounds));
    }

    fn clear(&mut self) {
        self.solids.clear();
        self.groups.clear();
    }
}

/// The order a figure's parts are drawn in, back to front: `parts` are given in the order of the guess (the depth of their centres,
/// farther first, then the figure's stacking), each a part and where it is placed; `out` gets their positions in that list in the
/// order they are drawn. A part is drawn after every part whose boxes are behind its own where their pictures overlap (in the scene:
/// each part's swing, offset and roll place it), and parts whose pictures do not overlap keep the guess's order.
pub fn order_parts<'p>(parts: impl Iterator<Item = (&'p Part, &'p PartGeometry)>, out: &mut Vec<u16>) -> Ordered {
    order_parts_setting(parts, &[], out)
}

/// [`order_parts`] with the order of some pairs set rather than judged: `set` holds pairs of positions in `parts`, the one drawn
/// behind first (a limb that inverse kinematics slid up into the part it hangs from is drawn behind that part: [`crate::ik::boxes`]).
pub fn order_parts_setting<'p>(parts: impl Iterator<Item = (&'p Part, &'p PartGeometry)>, set: &[(u16, u16)], out: &mut Vec<u16>) -> Ordered {
    with_order_lists(|lists| {
        lists.clear();
        for (part, placed) in parts {
            lists.group(part.cubes.iter().filter(|cube| cube.layer == 0).map(|cube| Solid::of(&placed.picture, placed.depth, cube)));
        }
        let found = lists.solve(false, set);
        out.clear();
        out.extend_from_slice(&lists.order);
        found
    })
}

/// The pairs whose order is set among `count` parts given in a list (`position(at)`: the position in the figure's order of the
/// part at `at` of the list): each limb slid up into what it hangs from (`PartGeometry::slid_in`) behind that part, both in the
/// list, as places in it (behind first). Empty, and nothing allocated, when no part slid in.
pub fn slid_pairs(figure: &BoxFigure, placed: &[PartGeometry], count: usize, position: impl Fn(usize) -> Option<usize>) -> Vec<(u16, u16)> {
    if !placed.iter().any(|part| part.slid_in) {
        return Vec::new();
    }
    let place = |wanted: usize| (0..count).find(|&at| position(at) == Some(wanted)).map(|at| at as u16);
    (0..count)
        .filter_map(|at| {
            let part = position(at)?;
            let into = crate::ik::boxes::slid_into(figure, part).filter(|_| placed.get(part).is_some_and(|p| p.slid_in))?;
            Some((at as u16, place(into)?))
        })
        .collect()
}

/// `solids` (in the order of the guess, farther first) in the order they are drawn, back to front, each on its own: `out` gets their
/// positions in that list. What [`order_parts`] does with one box a part; a tool that judges the order (`styk boxsheet
/// --depth-check`) orders every face of a figure this way, to see what drawing parts in pieces would give.
pub fn order_solids(solids: &[Solid], out: &mut Vec<u16>) -> Ordered {
    with_order_lists(|lists| {
        lists.clear();
        for &solid in solids {
            lists.group(std::iter::once(solid));
        }
        let found = lists.solve(true, &[]);
        out.clear();
        out.extend_from_slice(&lists.order);
        found
    })
}

/// The order the faces of the boxes of layer 0 of `part` seen with orientation `orient` are drawn in, back to front: each face that
/// points at the viewer as `cube << 3 | face` (its index in [`Face::ALL`]). Each face is a flat solid ([`in_front`]: a face behind
/// another where their pictures overlap is drawn first, and where two faces pass through each other, the one nearer over more of the
/// overlap is drawn last); the guess, which keeps the order of faces whose pictures do not overlap and breaks a circle, is the depth
/// of each face's centre, farther first, then the order of the cubes and of the faces. Faces rather than whole boxes, because the
/// boxes of a part often pass through each other (a muzzle into a head, a horn through a skull), where a face of each can still be
/// ordered. Worked out in the view's own texels, so it is the same whatever swings, moves, rolls, scales or mirrors the part: its
/// boxes move together in the picture plane, which changes no depth and no overlap between them. Kept with the part for each
/// orientation it is seen in, up to [`KEPT_ORDERS`] of them.
pub fn face_order(part: &Part, orient: &Matrix) -> Arc<[u16]> {
    if let Some(order) = part.orders.find(orient) {
        return order;
    }
    let order: Arc<[u16]> = with_order_lists(|lists| {
        lists.clear();
        lists.guess.clear();
        lists.faces.clear();
        for (at, cube) in part.cubes.iter().enumerate().filter(|(_, cube)| cube.layer == 0) {
            let corners = cube.corners.map(|corner| apply(orient, corner));
            let facing = facing_in(&corners);
            for (index, face) in Face::ALL.into_iter().enumerate().filter(|&(_, face)| facing & face.bit() != 0) {
                let [ul, ur, lr, ll] = face.corners().map(|c| corners[c as usize]);
                let centre = std::array::from_fn(|k| (ul[k] + lr[k]) / 2.0);
                lists.guess.push((centre[2], (at << 3 | index) as u16));
                lists.faces.push(Solid::flat(centre, std::array::from_fn(|k| (ur[k] - ul[k]) / 2.0), std::array::from_fn(|k| (ll[k] - ul[k]) / 2.0)));
            }
        }
        let mut guess: Vec<usize> = (0..lists.guess.len()).collect();
        guess.sort_by(|&a, &b| lists.guess[a].0.total_cmp(&lists.guess[b].0).then(lists.guess[a].1.cmp(&lists.guess[b].1)));
        for &at in &guess {
            let face = lists.faces[at];
            lists.group(std::iter::once(face));
        }
        lists.solve(true, &[]);
        lists.order.iter().map(|&at| lists.guess[guess[at as usize]].1).collect()
    });
    part.orders.keep(orient, &order);
    order
}

/// How many orientations a part keeps the order of its faces for ([`face_order`]): a figure turned through every view of 16 with a
/// few parts turned or tilted. Past it an order is worked out each time.
pub const KEPT_ORDERS: usize = 64;

/// The order of a part's faces in each orientation it was seen in ([`face_order`]): kept with the part, released with it. Not part
/// of what the part is (two parts are equal whatever orders they keep, and a copy keeps none).
#[derive(Default)]
pub struct KeptOrders(std::sync::RwLock<Vec<(Matrix, Arc<[u16]>)>>);

impl KeptOrders {
    /// How many orientations it keeps an order for (at most [`KEPT_ORDERS`]).
    pub fn len(&self) -> usize {
        self.0.read().map_or(0, |kept| kept.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn find(&self, orient: &Matrix) -> Option<Arc<[u16]>> {
        let kept = self.0.read().ok()?;
        kept.iter().find(|(seen, _)| seen == orient).map(|(_, order)| order.clone())
    }

    fn keep(&self, orient: &Matrix, order: &Arc<[u16]>) {
        if let Ok(mut kept) = self.0.write()
            && kept.len() < KEPT_ORDERS
            && !kept.iter().any(|(seen, _)| seen == orient)
        {
            kept.push((*orient, order.clone()));
        }
    }
}

impl Clone for KeptOrders {
    fn clone(&self) -> KeptOrders {
        KeptOrders::default()
    }
}

impl PartialEq for KeptOrders {
    fn eq(&self, _: &KeptOrders) -> bool {
        true
    }
}

impl std::fmt::Debug for KeptOrders {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeptOrders")
    }
}

/// Whether `point` (scene units) lies on a face of `part` drawn with `picture`, or within `pad` of one: a face that points at
/// the viewer and has ink (`ink`: the figure's, when known, and the part's position in [`BoxFigure::order`]).
pub fn part_contains(part: &Part, picture: &Picture, ink: Option<(&Ink, &BoxFigure, usize)>, point: [f64; 2], pad: f64) -> bool {
    let mut hit = false;
    for (at, cube) in part.cubes.iter().enumerate() {
        let mask = ink.map_or(ALL_FACES, |(ink, figure, position)| ink.faces(figure, position, at));
        let corners = view_corners(picture, cube);
        face_quads(picture, cube, &corners, facing_in(&corners), mask, |quad| {
            let f = |v: [f32; 2]| [v[0] as f64, v[1] as f64];
            let (o, u, v) = (f(quad.o), f(quad.u), f(quad.v));
            hit |= parallelogram_reaches(o, u, v, point, pad);
        });
        if hit {
            return true;
        }
    }
    false
}

/// Whether `p` lies in the parallelogram `o + s·u + t·v` (s, t in 0..1), or within `pad` of its edges.
fn parallelogram_reaches(o: [f64; 2], u: [f64; 2], v: [f64; 2], p: [f64; 2], pad: f64) -> bool {
    let d = [p[0] - o[0], p[1] - o[1]];
    let det = u[0] * v[1] - u[1] * v[0];
    if det != 0.0 {
        let s = (d[0] * v[1] - d[1] * v[0]) / det;
        let t = (u[0] * d[1] - u[1] * d[0]) / det;
        if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
            return true;
        }
    }
    let corners = [o, [o[0] + u[0], o[1] + u[1]], [o[0] + u[0] + v[0], o[1] + u[1] + v[1]], [o[0] + v[0], o[1] + v[1]]];
    (0..4).any(|k| {
        let (a, b) = (corners[k], corners[(k + 1) % 4]);
        let e = [b[0] - a[0], b[1] - a[1]];
        let length = e[0] * e[0] + e[1] * e[1];
        let along = if length > 0.0 { (((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1]) / length).clamp(0.0, 1.0) } else { 0.0 };
        let (x, y) = (p[0] - a[0] - along * e[0], p[1] - a[1] - along * e[1]);
        x * x + y * y <= pad * pad
    })
}

/// The ink hook's call where image `image` of `doc` is decoded (`crate::assets`): every box figure of the document whose texture
/// it is learns which of its faces have ink ([`BoxFigure::resolve_ink`]), once. `pixels` are the decoded picture as the atlas
/// stores it: `size` pixels with a gutter of one pixel around them, four bytes a pixel, alpha last.
pub fn resolve_ink_of(doc: &crate::doc::Document, image: usize, size: [u32; 2], pixels: &[u8]) {
    let stride = size[0] as usize + 2;
    for figure in &doc.figures {
        let Some(boxes) = figure.box_figure.as_ref().filter(|boxes| boxes.ink().is_none()) else { continue };
        let Some(asset) = boxes.asset.and_then(|asset| figure.image(asset)) else { continue };
        if asset.image != Some(image as u32) || asset.tiles.is_some() {
            continue;
        }
        boxes.resolve_ink(&figure.segments, size, |x, y| pixels.get(((y as usize + 1) * stride + x as usize + 1) * 4 + 3).copied().unwrap_or(255));
    }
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
    Ok(Part { pivot, end, rest, node, cubes, rest_matrix: rotation_matrix(rest), orders: KeptOrders::default() })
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
    let inherit = flag(optional(header, "inherit"), "the box figure's inherit")?;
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
    let mut at = vec![u32::MAX; segments.len()];
    for (position, &index) in order.iter().enumerate() {
        at[index as usize] = position as u32;
    }
    Ok(Some(BoxFigure { version: VERSION, unit, steps, texture, inherit, order, parent, cube_start, asset, position: at, ink: OnceLock::new() }))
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

/// Reads a pose's `_stykBox`. An absent facing, roll, part list, turn, tilt or offset is 0.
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
    let roll = finite(optional(v, "roll"), "roll")?;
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
            let offset = match optional(entry, "offset") {
                None => [0.0; 2],
                Some(value) => {
                    let numbers = value.numbers().filter(|n| n.len() == 2).ok_or_else(|| format!("the offset of part {id} is not two numbers"))?;
                    if numbers.iter().any(|n| !n.is_finite() || n.abs() > MAX_OFFSET) {
                        return Err(format!("the offset of part {id} is not within {MAX_OFFSET} texels"));
                    }
                    [numbers[0], numbers[1]]
                }
            };
            parts.insert(id, PartPose { turn: finite(optional(entry, "turn"), "turn")?, tilt: finite(optional(entry, "tilt"), "tilt")?, offset });
        }
    }
    Ok(Pose { facing, roll, steps, parts })
}

// ------------------------------------------------------------------ the box model

/// A box model: the shape of a character before it is a figure, as a reader of game art describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub version: u32,
    pub name: String,
    pub texture: [u32; 2],
    pub steps: u32,
    /// The figure made of it takes the orientation of the part it is joined to ([`BoxFigure::inherit`]): an item.
    pub inherit: bool,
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
    let inherit = flag(optional(v, "inherit"), "the box model's inherit")?;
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
    Ok(Model { version: VERSION, name, texture, steps, inherit, parts })
}

// ------------------------------------------------------------------ a figure from a box model

impl Model {
    /// The angle each part has at rest in `pose` (by part: the segment index of [`figure_from_model`]'s figure), drawn `k` scene
    /// units a texel and mirrored when `mirror`: a pose whose stored angles are these shows every part unswung.
    pub fn rest_angles(&self, pose: Option<&Pose>, k: f64, mirror: bool) -> Vec<f64> {
        self.rest_angles_held(pose, None, k, mirror)
    }

    /// [`Model::rest_angles`] of a figure made of this model whose root inherits the orientation `held` of the part it is held by
    /// ([`root_of`]; only a model that inherits does): an item in a hand.
    pub fn rest_angles_held(&self, pose: Option<&Pose>, held: Option<&Orientation>, k: f64, mirror: bool) -> Vec<f64> {
        self.rests(pose, held, k, mirror).iter().map(Rest::angle).collect()
    }

    /// Each part's rest direction in `pose` ([`rest`]), by part, as [`Model::rest_angles_held`] says.
    fn rests(&self, pose: Option<&Pose>, held: Option<&Orientation>, k: f64, mirror: bool) -> Vec<Rest> {
        let mut rests = vec![Rest::default(); self.parts.len()];
        let steps = pose.and_then(|pose| pose.steps).unwrap_or(self.steps);
        let parts = self.parts.iter().enumerate().map(|(at, part)| Some((&*part.part, part.parent.map_or(u32::MAX, |p| p as u32), at as u32 + 1)));
        let root = root_orientation(self.inherit, steps, pose, held);
        walk_parts(parts, steps, pose, &root, |position, part, _, orientation| rests[position] = rest(part, &orientation.seen(), k, mirror));
        rests
    }
}

/// A figure's definition made from a box model: `record` is the model's JSON, which [`parse_model`] read into `model`. Part `i` is
/// segment `i + 1`, hanging from its parent's segment (or the root) and stacked in the model's order; a part with cubes is an image
/// segment drawing the texture `data_url` (the figure's one picture), a node an invisible line. Each segment's stored angle and
/// length are its rest direction and handle seen from the front, `unit` scene units a texel. A segment's `_stykBox` is its part's
/// record without `id`, `name` and `parent`, every other field kept, read or not. The figure is `figure_type_id` `id`, named as
/// the model.
pub fn figure_from_model(record: &Value, model: &Model, id: u32, data_url: &str, unit: f64) -> Value {
    let records = record.get("parts").and_then(Value::as_arr).unwrap_or(&[]);
    let rests = model.rests(None, None, unit, false);
    let mut segments = Vec::with_capacity(model.parts.len());
    for (at, part) in model.parts.iter().enumerate() {
        let image = !part.part.cubes.is_empty();
        let mut stored = records.get(at).and_then(Value::as_obj).cloned().unwrap_or_default();
        for key in ["id", "name", "parent"] {
            stored.remove(key);
        }
        let handle = rests[at].handle;
        let mut segment = Obj::new();
        let number = |n: f64| Value::Num(n);
        segment.set("segment_id", number(at as f64 + 1.0));
        segment.set("parent_id", number(part.parent.map_or(0.0, |p| p as f64 + 1.0)));
        segment.set("length", number(handle));
        segment.set("angle_rad", number(rests[at].angle()));
        segment.set("thickness", number(0.0));
        segment.set("bend_rad", number(0.0));
        segment.set("primitive_code", number(if image { 2.0 } else { 0.0 }));
        segment.set("segment_type", Value::str(if image { "image" } else { "line" }));
        segment.set("segment_kind", Value::str(if image { "image" } else { "line" }));
        if image {
            for key in ["extra_u16", "extra_u8_a", "extra_u8_b"] {
                segment.set(key, number(0.0));
            }
        }
        segment.set("aux_code", number(0.0));
        segment.set("flags", number(if image { 2.0 } else { 0.0 }));
        segment.set("color_rgb", Value::nums(&[0.0, 0.0, 0.0]));
        segment.set("transparency", number(0.0));
        segment.set("visible", Value::Bool(image));
        segment.set("z_order", number(at as f64 + 1.0));
        segment.set("name", Value::str(&part.name));
        segment.set("_stykBox", Value::object(stored));
        segments.push(Value::object(segment));
    }
    let mut asset = Obj::new();
    asset.set("kind", Value::str("image"));
    asset.set("asset_index", Value::Num(0.0));
    asset.set("table_index", Value::Num(0.0));
    asset.set("data_url", Value::str(data_url));
    asset.set("width", Value::Num(model.texture[0] as f64));
    asset.set("height", Value::Num(model.texture[1] as f64));
    let mut texture = Obj::new();
    texture.set("w", Value::Num(model.texture[0] as f64));
    texture.set("h", Value::Num(model.texture[1] as f64));
    let mut header = Obj::new();
    header.set("version", Value::Num(VERSION as f64));
    header.set("unit", Value::Num(unit));
    header.set("steps", Value::Num(model.steps as f64));
    header.set("texture", Value::object(texture));
    if model.inherit {
        header.set("inherit", Value::Bool(true));
    }
    // An item's mark, which the engine does not read: the figure list tells items apart by it.
    if record.get("item") == Some(&Value::Bool(true)) {
        header.set("item", Value::Bool(true));
    }
    let mut styk = Obj::new();
    styk.set("box", Value::object(header));
    let mut figure = Obj::new();
    figure.set("figure_type_id", Value::Num(id as f64));
    figure.set("name", Value::str(&model.name));
    figure.set("segment_count", Value::Num(segments.len() as f64));
    figure.set("segments", Value::array(segments));
    figure.set("image_assets", Value::array(vec![Value::object(asset)]));
    figure.set("_styk", Value::object(styk));
    Value::object(figure)
}
