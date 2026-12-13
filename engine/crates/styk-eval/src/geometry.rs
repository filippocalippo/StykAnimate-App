//! World-space geometry of an evaluated frame (`buildGeometrySteps`): joints, segment primitives and polygons in the
//! exact painter order the JavaScript editor uses.
//!
//! Objects are resolved level by level along their joins; every level builds in
//! parallel. Points live in one shared buffer per scene, so a frame with 100k
//! primitives performs a handful of allocations, not 100k.

use std::sync::Arc;

mod cache;
pub mod interface;
pub use interface::{pack_groups, pack_groups_with, pack_joints, packed_joints_size, packed_size, packed_size_with};
pub(crate) use cache::{Resolved, arc_allocation};
pub use cache::{ClipSceneCache, RetainedScene, SceneBudget};

use crate::doc::*;
use crate::eval::Frame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Line,
    SquareLine,
    Circle,
    CircleFill,
    CircleClear,
    Image,
    Text,
    Poly,
    /// Depth-tested faces of an evaluated mesh ([`Item::mesh`], [`Item::faces`]).
    Mesh,
}

impl ItemKind {
    pub fn name(self) -> &'static str {
        match self {
            ItemKind::Line | ItemKind::SquareLine => "line",
            ItemKind::Circle | ItemKind::CircleFill | ItemKind::CircleClear => "circle",
            ItemKind::Image => "image",
            ItemKind::Text => "text",
            ItemKind::Poly => "poly",
            ItemKind::Mesh => "mesh",
        }
    }
}

/// One drawable primitive.
#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub slot: u32,
    pub kind: ItemKind,
    /// Segment index, or polygon index for `Poly`.
    pub index: u32,
    /// Index into [`Scene::figures`].
    pub figure: u32,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub angle: f64,
    pub bend: f64,
    pub length: f64,
    pub thickness: f64,
    pub rgb: [u8; 3],
    pub alpha: f64,
    pub opacity: f64,
    /// Export's `hasDrawableVfx` source decision, including unused active scopes
    /// and the active figure/Scene effects of every outer movieclip owner.
    pub export_vfx: bool,
    pub z: f64,
    /// Range in [`Scene::points`] (bent lines and polygons).
    pub points: (u32, u32),
    /// The object's colour override (for gradient end colours).
    pub color: u32,
    /// The object's colour transition (index into [`Scene::transitions`], or
    /// `NO_TRANSITION`), which replaces `color` when mixing colours.
    pub transition: u32,
    pub scale: f64,
    pub image_text_flags: bool,
    /// Movieclip nesting: index into [`Scene::chains`], or `NO_CHAIN`.
    pub chain: u32,
    /// `ITEM_*` drawing flags.
    pub flags: u8,
    /// For `Mesh`: index into [`Scene::meshes`]; `NO_MESH` otherwise.
    pub mesh: u32,
    /// For `Mesh`: the faces of the mesh this drawable holds (a painter-order bucket).
    pub faces: (u32, u32),
    /// For a polygon that is a depth-tested surface: range in [`Scene::depths`],
    /// one depth per point (`depthValues`). Empty otherwise.
    pub depth: (u32, u32),
}

pub const NO_CHAIN: u32 = u32::MAX;
pub const NO_MESH: u32 = u32::MAX;
pub const NO_TRANSITION: u32 = u32::MAX;

impl Item {
    /// `depthSurface(item)`: the item is drawn depth tested against the depth
    /// surfaces next to it in its object's painter order. Meshes always are;
    /// a polygon is when it is an opaque triangle or clipped quad with one
    /// depth per point.
    pub fn depth_surface(&self) -> bool {
        match self.kind {
            ItemKind::Mesh => self.faces.1 > self.faces.0,
            ItemKind::Poly => {
                let points = self.points.1 - self.points.0;
                self.depth.1 > self.depth.0 && self.depth.1 - self.depth.0 == points && (3..=4).contains(&points) && self.alpha == 1.0
            }
            _ => false,
        }
    }
}
/// A polygon expanded from a shaped segment: paint it with the segment's brush.
pub const ITEM_SEG_BRUSH: u8 = 1;
/// A fixed colour: ignore the segment's paint and gradient.
pub const ITEM_SOLID: u8 = 2;
/// Stroke `points` as an open polyline (curved Stick Nodes segments).
pub const ITEM_POLYLINE: u8 = 4;
/// A polygon turned away from the view: only [`build_shapes`] keeps it (in [`Scene::measured`]).
pub const ITEM_CULLED: u8 = 8;
/// An image item that is a part of a box figure: it draws its cubes' faces ([`box_picture`]), not the picture along its segment.
/// `faces.0` says where its orientation is: [`OWN_GEOMETRY`], its object's geometry (`ObjectGeometry::boxes`), or for movieclip
/// content, which the clip placed, an index into [`Scene::box_orients`].
pub const ITEM_BOX: u8 = 16;
/// A promoted sprite's image frame and crack stage are carried in faces, also through nested clips.
pub const ITEM_BLOCK_ENTITY: u8 = 32;
/// [`ITEM_BOX`]'s `faces.0`: the part's orientation is in its object's geometry.
pub const OWN_GEOMETRY: u32 = u32::MAX;

/// Query metadata of a segment before visible drawable/Stick Nodes expansion.
/// Curves remain in [`Scene::points`]; a straight segment's empty range reads
/// its existing start and this raw drawing end. No second geometry is built.
#[derive(Clone, Copy, Debug, Default)]
pub struct RawSegment {
    pub drawing_end: [f64; 2],
    pub points: (u32, u32),
    /// The existing rig/scale-adjusted stroke width.
    pub thickness: f64,
}

#[derive(Clone, Debug, Default)]
pub struct ObjectGeometry {
    pub slot: u32,
    pub uid: u32,
    pub figure: u32,
    pub root: [f64; 2],
    /// The pose's scale.
    pub scale: f64,
    /// Handle position per segment index (NaN when unresolved).
    pub ends: Vec<[f64; 2]>,
    pub starts: Vec<[f64; 2]>,
    /// Per segment: the scaled length resolved in the existing geometry loop,
    /// including IK/rig derivation and invisible control segments.
    pub lengths: Vec<f64>,
    pub raw_segments: Vec<RawSegment>,
    pub opacity: f64,
    pub resolved: bool,
    /// What a spatial rig's joints carry besides their positions; `None` for
    /// a figure without one.
    pub spatial: Option<Arc<ObjectSpatial>>,
    /// Per segment of a figure with rig relationships, what editing reads from its
    /// evaluation (`rigSpace`, `connector`); `None` for a figure without any.
    pub rig: Option<Arc<[RigJoint]>>,
    /// What a follow camera frames of the object (`figureBounds`): `[x0, y0, x1, y1]` over
    /// its visible segments' endpoints, curves and circles with half their stroke, and
    /// every polygon's points (culled surfaces too); a movieclip's handle. `None` when
    /// nothing is finite, and for a figure built without [`build_measured`].
    pub extent: Option<[f64; 4]>,
    /// Per segment: the angle it was built at, after inverse kinematics and the rig. Recorded by
    /// [`build_shapes`] (a movieclip instance always has its own).
    pub angles: Vec<f64>,
    /// What inverse kinematics solved for the object, recorded by [`build_shapes`].
    pub solution: Option<Arc<crate::ik::Solution>>,
    /// A box figure's parts as the pose shows them, by position in `BoxFigure::order` (`crate::boxes::PartGeometry`: each part's
    /// view, depths and where its points are drawn); empty for any other figure.
    pub boxes: Vec<crate::boxes::PartGeometry>,
}

/// What a build collects besides the scene that is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measure {
    Off,
    /// Each figure's [`ObjectGeometry::extent`], for a follow camera.
    Follow,
    /// The primitives the app's `boundsOf` measures ([`Scene::measured`]).
    Bounds,
    /// What the interface reads of every segment and polygon, drawn or not: [`Scene::measured`],
    /// [`ObjectGeometry::angles`] and [`ObjectGeometry::solution`].
    Shapes,
}

/// `figureBounds`, accumulated point by point.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    rect: [f64; 4],
    found: bool,
}

impl Bounds {
    fn new() -> Bounds {
        Bounds { rect: [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], found: false }
    }

    fn add(&mut self, p: [f64; 2], pad: f64) {
        if !p[0].is_finite() || !p[1].is_finite() {
            return;
        }
        self.found = true;
        let r = &mut self.rect;
        if p[0] - pad < r[0] {
            r[0] = p[0] - pad;
        }
        if p[1] - pad < r[1] {
            r[1] = p[1] - pad;
        }
        if p[0] + pad > r[2] {
            r[2] = p[0] + pad;
        }
        if p[1] + pad > r[3] {
            r[3] = p[1] + pad;
        }
    }

    /// A segment as drawn before Stick Nodes shapes expand it: a circle by its centre and
    /// radius, a curve by its points, a line by its ends; half its stroke around each.
    fn segment(&mut self, it: &Item, prim: Prim, points: &[[f64; 2]]) {
        let pad = if it.thickness.is_nan() { f64::NAN } else { it.thickness.max(0.0) / 2.0 };
        if prim.is_circle() {
            self.add([(it.start[0] + it.end[0]) / 2.0, (it.start[1] + it.end[1]) / 2.0], it.length.abs() / 2.0 + pad);
        } else if !points.is_empty() {
            for &p in points {
                self.add(p, pad);
            }
        } else {
            self.add(it.start, pad);
            self.add(it.end, pad);
        }
    }

    fn extent(&self) -> Option<[f64; 4]> {
        self.found.then_some(self.rect)
    }
}

/// A rigged joint as geometry evaluated it, for editing: the space its authored
/// angle is in (`rigSpace`, which `authoredRigTarget` inverts) and whether it is a
/// connector sliding between two joints.
#[derive(Clone, Copy, Debug, Default)]
pub struct RigJoint {
    pub space: Option<crate::rig::Space>,
    pub connector: bool,
    /// The joint as the rig evaluated it, drawn or not: angle, bend and scaled length.
    pub angle: f64,
    pub bend: f64,
    pub length: f64,
    /// The angle the pose authored for it before the rig's own turns (`authoredAngle`).
    pub authored: f64,
    /// The rotation it inherits (`rigRotation`), and the space the joints below it are authored in
    /// (`rigChildSpace`) when it passes one on.
    pub rotation: f64,
    pub child_space: Option<crate::rig::Space>,
}

/// The 3D side of an evaluated figure: what surfaces, meshes and attached
/// movieclip meshes read from its bones ([`crate::spatial`]).
#[derive(Clone, Debug, Default)]
pub struct ObjectSpatial {
    /// Spatial frame per segment index (bones only).
    pub frames: Vec<Option<crate::rig::SpatialFrame>>,
    /// Depth guide and unprojected position per segment index.
    pub depths: Vec<crate::spatial::JointDepth>,
    /// `animationRotation(figure, object)`.
    pub figure_angle: f64,
    pub mirror: bool,
    /// The pose's perspective.
    pub camera: Option<crate::spatial::Camera>,
    /// Per segment index: the angle the pose authored for it (`authoredAngle`).
    pub authored: Vec<f64>,
    /// Per segment index: a spatial bone's start before perspective (`start.rawPoint`).
    pub start_raws: Vec<Option<[f64; 3]>>,
}

impl ObjectGeometry {
    /// Makes this `source` as a scene places it, its raw segments' points moved by `base` (where the object's points start in the scene),
    /// in the buffers this one holds: a scene written over in place ([`build_remembering_shared`]) allocates nothing for an object whose
    /// parts are as long as they were.
    fn assign_from(&mut self, source: &ObjectGeometry, base: u32) {
        let ObjectGeometry { slot, uid, figure, root, scale, ends, starts, lengths, raw_segments, opacity, resolved, spatial, rig, extent, angles, solution, boxes } = source;
        (self.slot, self.uid, self.figure, self.root, self.scale, self.opacity, self.resolved, self.extent) = (*slot, *uid, *figure, *root, *scale, *opacity, *resolved, *extent);
        self.boxes.clone_from(boxes);
        self.ends.clone_from(ends);
        self.starts.clone_from(starts);
        self.lengths.clone_from(lengths);
        self.angles.clone_from(angles);
        self.raw_segments.clone_from(raw_segments);
        for raw in &mut self.raw_segments {
            raw.points = (raw.points.0 + base, raw.points.1 + base);
        }
        self.spatial.clone_from(spatial);
        self.rig.clone_from(rig);
        self.solution.clone_from(solution);
    }

    pub fn joint(&self, fig: &Figure, handle: u32) -> Option<[f64; 2]> {
        if handle == 0 {
            return Some(self.root);
        }
        let i = *fig.plan.index_of.get(&handle)? as usize;
        let p = self.ends[i];
        (!p[0].is_nan()).then_some(p)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// Retained derived-buffer charge computed once by the builder. Reading it
    /// is O(1). Shared document/figure payloads and allocator overhead are
    /// outside this charge; resolved effects/paints are conservatively charged.
    /// A caller changing public buffers must rebuild
    /// this value with [`Scene::account_buffers`] before using it as a charge.
    pub retained_bytes: usize,
    pub objects: Vec<ObjectGeometry>,
    pub items: Vec<Item>,
    pub points: Vec<[f64; 2]>,
    pub figures: Vec<Arc<Figure>>,
    /// Per object slot: its resolved instance in [`Scene::figures`]. Kept from
    /// the builder's existing figure table; `u32::MAX` means absent.
    pub figure_of: Vec<u32>,
    pub camera: Option<Camera>,
    pub background: (u32, u32, f64),
    pub warnings: Vec<String>,
    /// Scene colour key (ARGB) replacing the native background, if any.
    pub background_color: Option<u32>,
    /// Movieclip owner opacities.
    pub owners: Vec<f64>,
    /// By owner: the instance's absolute scale, times the scales of the
    /// instances it is nested in (the scale its container effects apply at).
    pub owner_scales: Vec<f64>,
    /// Owner chains, outermost first: (owner, child slot inside that clip).
    pub chains: Vec<Vec<(u32, u32)>>,
    /// The effects of the frame this scene was built from ([`Frame::vfx`]).
    pub vfx: Option<Arc<crate::vfx::FrameVfx>>,
    /// By owner (as [`Scene::owners`]): the effects of the clip's own frame,
    /// which its child slots in [`Scene::chains`] index.
    pub clip_vfx: Vec<Option<Arc<crate::vfx::FrameVfx>>>,
    /// Evaluated meshes ([`Item::mesh`]).
    pub meshes: Vec<crate::spatial::SharedMesh>,
    /// Depths of depth-tested surfaces ([`Item::depth`]).
    pub depths: Vec<f64>,
    /// The orientations of the parts of box figures that are movieclip content ([`ITEM_BOX`]): the clip placed their items, whose
    /// objects' geometry the scene does not hold. Empty without such content.
    pub box_orients: Vec<crate::boxes::Matrix>,
    /// Colour transitions of the objects that have one ([`Item::transition`]).
    pub transitions: Vec<ColorTransition>,
    /// Built by [`build_only_measured`]: what the app's `boundsOf` measures of each object,
    /// whether it is drawn or not ([`crate::drawlist::app_bounds`]): every segment as it stands
    /// before a Stick Nodes shape expands it, every polygon (culled ones too) and the figure's
    /// mesh. Empty from every other build. An object whose measured primitives are its items, in their order (segments alone, all
    /// of them drawn, in the order of the figure's), keeps none here: its span says so ([`SPAN_MEASURED_ITEMS`]), and
    /// [`Scene::measured_of`] and [`Scene::measured_items`] read its items in their place. Read it through those.
    pub measured: Vec<Item>,
    /// By object slot, the build ([`BuildMemory::built_in`]) that made its geometry, for a scene built with a memory (empty for any other):
    /// a number is never another build's in any memory, so an object with the same number has the same items.
    pub built_in: Vec<u64>,
    /// By object slot, where its items, measured primitives and points lie in [`Scene::items`], [`Scene::measured`] and
    /// [`Scene::points`] (an object's are contiguous in a built scene): what reads one figure's parts without a pass over the frame's.
    /// Empty for a scene the builder did not make.
    pub spans: Vec<SlotSpan>,
    /// How many items and measured primitives [`Scene::spans`] were made for: a scene whose buffers were changed since (a test that
    /// adds an item) is read item by item.
    pub spanned_lengths: (usize, usize),
    /// Which scene this is: every build is numbered, and a scene is never changed once built, so what was made of a stamp is what
    /// the scene still gives. Unlike an address, a stamp is never another scene's.
    pub stamp: Stamp,
}

/// Where one object's parts lie in a built scene's buffers, each `start..end` ([`Scene::spans`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotSpan {
    pub items: (u32, u32),
    pub measured: (u32, u32),
    pub points: (u32, u32),
    /// `SPAN_*`: what the object's items hold that an encoder asks of the whole frame.
    pub flags: u8,
}

/// [`SlotSpan::flags`]: an item an export draws with effects ([`Item::export_vfx`]).
pub const SPAN_EXPORT_VFX: u8 = 1;
/// A mesh.
pub const SPAN_MESH: u8 = 2;
/// A polygon that is a depth-tested surface.
pub const SPAN_DEPTH_SURFACE: u8 = 4;
/// Text.
pub const SPAN_TEXT: u8 = 8;
/// The object's measured primitives ([`Scene::measured`]) are its items: they are not copied there (its range in it is empty).
pub const SPAN_MEASURED_ITEMS: u8 = 16;

impl SlotSpan {
    fn len(range: (u32, u32)) -> usize {
        (range.1 - range.0) as usize
    }

    /// The flags of an object whose items in the scene are `items`.
    fn flags_of(figures: &[Arc<Figure>], items: &[Item]) -> u8 {
        let mut flags = 0;
        for it in items {
            if it.export_vfx {
                flags |= SPAN_EXPORT_VFX;
            }
            match it.kind {
                ItemKind::Mesh => flags |= SPAN_MESH,
                ItemKind::Text => flags |= SPAN_TEXT,
                ItemKind::Poly if figures.get(it.figure as usize).and_then(|figure| figure.polyfills.get(it.index as usize)).and_then(|poly| poly.surface.as_ref()).is_some_and(|surface| surface.depth_test) => flags |= SPAN_DEPTH_SURFACE,
                _ => {}
            }
        }
        flags
    }
}

/// The number a build gives its scene (0: a scene that was not built, which nothing is remembered of).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Stamp(u64);

impl Stamp {
    /// The number, 0 if the scene was not built.
    pub fn get(self) -> u64 {
        self.0
    }
}

// What a scene is stamped with is not part of what it holds: scenes built twice print alike.
impl std::fmt::Debug for Stamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Stamp")
    }
}

static STAMPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Scene {
    /// The actual styled/pose-choice figure of this object's geometry.
    pub fn figure_for(&self, slot: usize) -> Option<&Figure> {
        self.figures.get(*self.figure_of.get(slot)? as usize).map(|f| &**f)
    }

    /// The items of the object at `slot`, when the scene says where they lie ([`Scene::spans`]); `None` for a scene that does not.
    pub fn items_of(&self, slot: usize) -> Option<&[Item]> {
        let span = self.spans.get(slot).filter(|_| self.spanned())?;
        self.items.get(span.items.0 as usize..span.items.1 as usize)
    }

    /// Whether the scene says where each object's parts lie ([`Scene::spans`]).
    pub fn spanned(&self) -> bool {
        self.spans.len() == self.objects.len() && self.spanned_lengths == (self.items.len(), self.measured.len())
    }

    /// [`Scene::items_of`] for [`Scene::measured`]: an object's measured primitives. One that shares them with its items
    /// ([`SPAN_MEASURED_ITEMS`]) gives its items, in the figure's order of segments: [`Scene::measured_in_order`] gives them in the order
    /// they were made, as [`Scene::measured`] would hold them.
    pub fn measured_of(&self, slot: usize) -> Option<&[Item]> {
        let span = self.spans.get(slot).filter(|_| self.spanned())?;
        if span.flags & SPAN_MEASURED_ITEMS != 0 {
            return self.items.get(span.items.0 as usize..span.items.1 as usize);
        }
        self.measured.get(span.measured.0 as usize..span.measured.1 as usize)
    }

    /// The measured primitives of the object at `slot` in the order they were made (the order of the figure's plan: its roots, then the
    /// segments of each in turn), for a reader that takes them in order.
    pub fn measured_in_order(&self, slot: usize) -> Box<dyn Iterator<Item = &Item> + '_> {
        // A scene that does not say where its objects lie is read item by item.
        if !self.spanned() {
            return Box::new(self.measured.iter().filter(move |item| item.slot as usize == slot));
        }
        let shared = self.spans.get(slot).filter(|span| self.spanned() && span.flags & SPAN_MEASURED_ITEMS != 0);
        let (items, order): (&[Item], &[u32]) = match shared {
            Some(span) => {
                let items = &self.items[span.items.0 as usize..span.items.1 as usize];
                let order = self.figure_for(slot).map_or(&[][..], |figure| &figure.plan.order[..]);
                // A shared object's items are its segments, one each in the figure's order.
                debug_assert_eq!(order.len(), items.len());
                (items, if order.len() == items.len() { order } else { &[] })
            }
            None => (&[][..], &[][..]),
        };
        let plain = match shared {
            Some(_) if order.is_empty() => items,
            Some(_) => &[][..],
            None => self.measured_of(slot).unwrap_or(&[]),
        };
        Box::new(plain.iter().chain(order.iter().map(move |&at| &items[at as usize])))
    }

    /// Every measured primitive of the scene, by object in draw order, each object's in the order they were made: [`Scene::measured`]
    /// with the objects that share theirs with their items, for what reads all of them.
    pub fn measured_items(&self) -> impl Iterator<Item = &Item> + '_ {
        let shared = self.spanned() && self.spans.iter().any(|span| span.flags & SPAN_MEASURED_ITEMS != 0);
        let mut slots: Vec<usize> = Vec::new();
        if shared {
            // Both buffers hold the objects in draw order: each object's part, ordered by where it starts in them.
            slots = (0..self.spans.len()).collect();
            slots.sort_by_key(|&slot| (self.spans[slot].measured.0, self.spans[slot].items.0));
        }
        let whole = if shared { &[][..] } else { &self.measured[..] };
        whole.iter().chain(slots.into_iter().flat_map(move |slot| self.measured_in_order(slot)))
    }

    pub fn points_of(&self, item: &Item) -> &[[f64; 2]] {
        &self.points[item.points.0 as usize..item.points.1 as usize]
    }

    /// `depthValues` of a depth-tested surface.
    pub fn depths_of(&self, item: &Item) -> &[f64] {
        &self.depths[item.depth.0 as usize..item.depth.1 as usize]
    }

    /// The mesh a `Mesh` item draws faces of.
    pub fn mesh_of(&self, item: &Item) -> Option<&crate::spatial::MeshGeometry> {
        self.meshes.get(item.mesh as usize).map(|mesh| &**mesh)
    }
}

/// `arc()` in geometry.mjs: a bent segment sampled as a circular arc.
pub fn arc_points(start: [f64; 2], angle: f64, length: f64, bend: f64, out: &mut Vec<[f64; 2]>) {
    if !start[0].is_finite() || !start[1].is_finite() || !angle.is_finite() || !length.is_finite() || !bend.is_finite() {
        return;
    }
    if bend.abs() < 1e-7 {
        out.push(start);
        out.push([start[0] + length * styk_math::cos(angle), start[1] + length * styk_math::sin(angle)]);
        return;
    }
    let steps = 8f64.max(160f64.min((bend.abs() * 16.0).ceil()).min((length.abs() / 4.0).ceil())) as usize;
    let r = length / bend;
    let (s0, c0) = (styk_math::sin(angle), styk_math::cos(angle));
    for i in 0..=steps {
        let a = angle + (bend * i as f64) / steps as f64;
        out.push([start[0] + r * (styk_math::sin(a) - s0), start[1] + r * (c0 - styk_math::cos(a))]);
    }
}

pub fn fround(v: f64) -> f64 {
    v as f32 as f64
}

/// `objectColor`: a colour of a figure as the object draws it, mixed with its override, or
/// with both overrides of its colour transition and taken `t` of the way between them.
pub fn object_rgb(base: [u8; 3], color: u32, transition: Option<&ColorTransition>) -> [u8; 3] {
    let Some(c) = transition else { return mix_color(base, color) };
    let (a, b) = (mix_color(base, c.from), mix_color(base, c.to));
    // `Math.round(lerp(a, b, t))`; a NaN channel is drawn as 0, as the GPU renderer clamps it.
    std::array::from_fn(|i| (a[i] as f64 + (b[i] as f64 - a[i] as f64) * c.t + 0.5).floor() as u8)
}

pub fn mix_color(base: [u8; 3], raw: u32) -> [u8; 3] {
    let k = raw >> 24;
    if k == 0 {
        return base;
    }
    let c = [(raw & 255) as u8, (raw >> 8 & 255) as u8, (raw >> 16 & 255) as u8];
    if k == 255 {
        return c;
    }
    let mut out = [0u8; 3];
    for i in 0..3 {
        let v = base[i] as i64;
        out[i] = ((v * 256 + k as i64 * (c[i] as i64 - v)) as f64 / 256.0).floor() as u8;
    }
    out
}

/// Per-object build output before it is spliced into the scene buffers.
#[derive(Clone)]
struct Built {
    geometry: ObjectGeometry,
    items: Vec<Item>,
    points: Vec<[f64; 2]>,
    /// Movieclip content: its own figure table, owners and chains (local ids).
    figures: Vec<Arc<Figure>>,
    owners: Vec<f64>,
    owner_scales: Vec<f64>,
    chains: Vec<Vec<(u32, u32)>>,
    clip_vfx: Vec<Option<Arc<crate::vfx::FrameVfx>>>,
    /// Evaluated meshes and surface depths (local indices).
    meshes: Vec<crate::spatial::SharedMesh>,
    depths: Vec<f64>,
    /// Movieclip content: the orientations of its box parts ([`Scene::box_orients`], local indices).
    box_orients: Vec<crate::boxes::Matrix>,
    /// Colour transitions (local indices).
    transitions: Vec<ColorTransition>,
    /// [`Scene::measured`] of this object.
    measured: Vec<Item>,
    /// The object's measured primitives are its items, in their order: `measured` is empty and the splice reads `items` for both.
    measured_is_items: bool,
}

/// What a build keeps of one object for the next build over the same document.
#[derive(Clone)]
struct Kept {
    // Identity only: a sleeping reuse owner must not pin sampled pose graphs.
    // Weak keeps the allocation identity stable even after its payload is gone.
    object: std::sync::Weak<Object>,
    figure: std::sync::Weak<Figure>,
    /// Where the figure stood in the scene's table (the items name it).
    table: u32,
    root: [u64; 2],
    ik: Option<crate::ik::Solution>,
    /// The orientation a box figure inherited from the part it is held by.
    held: Option<crate::boxes::Orientation>,
    built: Arc<Built>,
    /// The build that made it ([`BuildMemory::serial`]).
    serial: u64,
}

impl Kept {
    #[allow(clippy::too_many_arguments)]
    fn new(object: &Arc<Object>, figure: &Arc<Figure>, table: u32, root: [f64; 2], ik: Option<crate::ik::Solution>, held: Option<crate::boxes::Orientation>, built: Arc<Built>) -> Kept {
        Kept { object: Arc::downgrade(object), figure: Arc::downgrade(figure), table, root: root.map(f64::to_bits), ik, held, built, serial: 0 }
    }
}

/// The build of an object the last build kept, when everything the build reads of it is what it read then: the object
/// (the same node of the typed frame), its figure, the root it hangs from, the pose inverse kinematics gave it and the
/// orientation it inherits from the box part it is held by (which turns with its holder's view while the joint stays put).
#[allow(clippy::too_many_arguments)]
fn reuse(previous: Option<&[Option<Kept>]>, slot: usize, object: &Arc<Object>, figure: &Arc<Figure>, table: u32, root: [f64; 2], ik: Option<&crate::ik::Solution>, held: Option<&crate::boxes::Orientation>) -> Option<Arc<Built>> {
    let kept = previous?.get(slot)?.as_ref()?;
    // Only animated textures and floating drops change between held frames.
    if figure.block_entity.as_ref().is_some_and(|block| block.frames > 1 || object.block_pose.as_ref().is_some_and(|p| p.floating())) {
        return None;
    }
    (kept.object.as_ptr() == Arc::as_ptr(object) && kept.figure.as_ptr() == Arc::as_ptr(figure) && kept.table == table && kept.root == root.map(f64::to_bits) && kept.ik.as_ref() == ik && kept.held.as_ref() == held).then(|| kept.built.clone())
}

/// Numbers the builds of every memory: an object's build is never taken for another memory's.
static BUILDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What successive builds of one document's frame share: an object whose inputs are the ones its last build had is not built
/// again, so a gesture that moves one figure builds that figure and the figures that hang from what moved, not the frame.
/// The scene is the same whether objects were built or kept. One memory serves one kind of build (`measure`) of one
/// document: the owner drops it with the document.
#[derive(Default, Clone)]
pub struct BuildMemory {
    slots: Vec<Option<Kept>>,
    measure: Option<(Measure, u32)>,
    serial: u64,
    /// What the scene the last build returned was spliced of besides its objects, for [`build_remembering_plain_over`].
    spliced: Option<Spliced>,
    /// The scenes [`build_remembering_shared`] returned last, oldest first, with what each was spliced of.
    shared: Vec<(Arc<Scene>, Spliced)>,
    /// The scene the build in progress may be written over ([`build_remembering_shared`]).
    over: Option<(Scene, Spliced)>,
    /// How many builds were written over an earlier scene.
    written_over: u64,
    /// How many objects were built again in the buffers of their last build.
    recycled: u64,
}

/// The inputs of the splice other than the objects' builds, and the stamp of the scene they gave.
#[derive(Clone)]
struct Spliced {
    stamp: u64,
    draw_order: Vec<u32>,
    export_vfx: Vec<bool>,
}

impl BuildMemory {
    /// Starts a build of `count` objects of kind `measure` of a document of `version`: another kind, count or version
    /// forgets what was kept.
    fn begin(&mut self, count: usize, measure: Measure, version: u32) {
        if self.slots.len() != count || self.measure != Some((measure, version)) {
            self.slots.clear();
            self.slots.resize_with(count, || None);
            self.spliced = None;
            self.shared.clear();
            self.over = None;
            self.measure = Some((measure, version));
        }
    }

    /// Ends the build: the objects built anew are kept (numbered by this build), the others stay as they were, and an
    /// object the build did not make is forgotten.
    fn finish(&mut self, built: &[Option<Arc<Built>>], anew: Vec<(usize, Kept)>) {
        self.serial = BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        for (slot, mut kept) in anew {
            kept.serial = self.serial;
            self.slots[slot] = Some(kept);
        }
        for (slot, built) in built.iter().enumerate() {
            if built.is_none() {
                self.slots[slot] = None;
            }
        }
    }

    /// Whether `previous` is the scene the last build returned and a build of `frame` now (`scene`, before its splice, with its objects
    /// numbered) would splice the same: the same builds in the same order, over the same figures and the same scene-level inputs.
    fn spliced_as(&self, previous: &Scene, scene: &Scene, fig_of: &[u32], frame: &Frame) -> bool {
        let Some(spliced) = self.spliced.as_ref().filter(|spliced| spliced.stamp != 0 && spliced.stamp == previous.stamp.get()) else { return false };
        spliced.draw_order == frame.draw_order
            && spliced.export_vfx == frame.export_vfx
            && previous.built_in == scene.built_in
            && previous.figure_of == fig_of
            && previous.figures.len() == scene.figures.len()
            && previous.figures.iter().zip(&scene.figures).all(|(a, b)| Arc::ptr_eq(a, b))
            && previous.camera == scene.camera
            && previous.background == scene.background
            && previous.background_color == scene.background_color
            && match (&previous.vfx, &scene.vfx) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }

    /// Lets go of the scenes kept to build over ([`build_remembering_shared`]) but the last one returned: the frame stays on show, and the
    /// scene before it is a frame's worth of memory that no build needs until the next gesture or seek.
    pub fn rest(&mut self) {
        let keep = self.shared.len().saturating_sub(1);
        self.shared.drain(..keep);
    }

    /// How many of this memory's builds were written over an earlier scene in place ([`build_remembering_shared`]).
    pub fn written_over(&self) -> u64 {
        self.written_over
    }

    /// How many objects this memory's builds made again in the buffers of the build of them it kept (a seek builds every figure again).
    pub fn recycled(&self) -> u64 {
        self.recycled
    }

    /// The number of the last build (builds are numbered in the order they end, across every memory).
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// The build that last made the object at `slot` (0 for none): an object whose number is above that of an earlier build
    /// is not what that build had.
    pub fn built_in(&self, slot: usize) -> u64 {
        self.slots.get(slot).and_then(Option::as_ref).map_or(0, |kept| kept.serial)
    }
}

impl Built {
    fn new(geometry: ObjectGeometry) -> Built {
        Built { geometry, items: Vec::new(), points: Vec::new(), figures: Vec::new(), owners: Vec::new(), owner_scales: Vec::new(), chains: Vec::new(), clip_vfx: Vec::new(), meshes: Vec::new(), depths: Vec::new(), box_orients: Vec::new(), transitions: Vec::new(), measured: Vec::new(), measured_is_items: false }
    }

    /// The object's measured primitives, as [`Scene::measured`] holds them.
    fn measured(&self) -> &[Item] {
        if self.measured_is_items { &self.items } else { &self.measured }
    }

    /// Whether a scene keeps no measured primitives of this object but reads its items for them ([`SPAN_MEASURED_ITEMS`]): its items
    /// are its measured primitives and the splice changes nothing in them that it does not change in those (no effects to export
    /// marked on the items, no colour transition moved, no movieclip content).
    fn shares_measured(&self, export_vfx: bool) -> bool {
        self.measured_is_items && !export_vfx && self.transitions.is_empty() && self.figures.is_empty() && self.meshes.is_empty() && self.depths.is_empty() && self.box_orients.is_empty()
    }
}

/// `v` holding `n` copies of `value`, in the room it has.
fn refill<T: Clone>(mut v: Vec<T>, n: usize, value: T) -> Vec<T> {
    v.clear();
    v.resize(n, value);
    v
}

/// `v` emptied, with room for `n`.
fn refill_with_room<T>(mut v: Vec<T>, n: usize) -> Vec<T> {
    v.clear();
    v.reserve(n);
    v
}

/// `v`, without the room of a buffer that holds nothing: what a build keeps holds no memory it does not use.
fn kept<T>(v: Vec<T>) -> Vec<T> {
    if v.is_empty() { Vec::new() } else { v }
}

/// `ik` is the object's derived pose when a pinned IK controller reaches it:
/// its angles (and stretched lengths) replace the authored channels.
#[allow(clippy::too_many_arguments)]
/// A segment's pose as the object stores it, before inverse kinematics, rigs and
/// scale: angle, bend and length, with the editor's fallbacks (`segmentAt`).
pub fn segment_pose(obj: &Object, seg: &crate::doc::Segment, i: usize) -> (f64, f64, f64) {
    let angle = obj.angles.get(i).copied().unwrap_or(seg.angle);
    let bend = match &obj.bends {
        Some(b) => b.get(i).copied().unwrap_or(0.0),
        None => seg.bend,
    };
    let length = match &obj.lengths {
        Some(l) => l.get(i).copied().unwrap_or(seg.length),
        None => seg.length,
    };
    (angle, bend, length)
}

/// The part a box item ([`ITEM_BOX`]) of `scene` draws and where its points land: what the encoder, the bounds and picking draw its
/// faces with. The part's orientation is its object's geometry's, or for movieclip content the one the clip kept
/// ([`Scene::box_orients`]); where the item lies (its start, stored angle, scale and mirror) is the item's own, which a movieclip
/// has placed. An item where its object's geometry placed it is drawn with that geometry's picture. `None` for any other item.
pub fn box_picture<'f>(scene: &Scene, fig: &'f Figure, it: &Item) -> Option<(&'f crate::boxes::Part, crate::boxes::Picture)> {
    if it.flags & ITEM_BOX == 0 {
        return None;
    }
    let boxes = fig.box_figure.as_deref()?;
    let part = fig.segments.get(it.index as usize)?.box_part.as_deref()?;
    let orient = match it.faces.0 {
        OWN_GEOMETRY => {
            let object = scene.objects.get(it.slot as usize).filter(|object| object.figure == fig.id)?;
            let placed = object.boxes.get(*boxes.position.get(it.index as usize)? as usize)?;
            if placed.picture.start == it.start && object.scale == it.scale {
                return Some((part, placed.picture));
            }
            placed.orientation.matrix
        }
        at => *scene.box_orients.get(at as usize)?,
    };
    Some((part, item_picture(boxes, part, orient, it)))
}

/// The picture of a box item ([`ITEM_BOX`]) of a part oriented `orient`, where the item lies. A figure's roll needs nothing here:
/// the item's stored angle carries it, and its swing measured from the unrolled rest direction is its swing from the rolled one with
/// the roll added, which the picture places the same.
fn item_picture(boxes: &crate::boxes::BoxFigure, part: &crate::boxes::Part, orient: crate::boxes::Matrix, it: &Item) -> crate::boxes::Picture {
    let k = boxes.unit * it.scale;
    let rest = crate::boxes::rest(part, &orient, k, it.image_text_flags);
    crate::boxes::Picture::new(part, orient, &rest, it.start, [styk_math::cos(it.angle), styk_math::sin(it.angle)], k, it.image_text_flags)
}

/// The orientation of the part a box item ([`ITEM_BOX`]) of `scene` draws ([`box_picture`]); `None` for any other item.
fn box_orientation(scene: &Scene, it: &Item) -> Option<crate::boxes::Matrix> {
    let fig = scene.figures.get(it.figure as usize)?;
    box_picture(scene, fig, it).map(|(_, picture)| picture.orient)
}

/// Orders the parts of a box figure (its items among `items`, the figure's segments' items) back to front as a depth test shows them
/// (`boxes::order_parts`: each part after the parts whose boxes are behind its own where their pictures overlap), the guess (the
/// depth of their centres, farther first, then the figure's own order) keeping the order of parts whose pictures do not overlap and
/// breaking a circle: the parts take the stacking values the figure gives them, sorted, the front part the highest, so a part stacks
/// with the figure's other segments as it did. A part whose stacking the pose sets (`SegmentStyle::z`) keeps it. A limb a pinned limb
/// slid up into what it hangs from (`PartGeometry::slid_in`) is drawn behind that part, their order set rather than judged
/// (`crate::boxes::slid_pairs`). The lists are the thread's own, kept between builds: a steady frame allocates nothing here.
fn order_box_parts(fig: &Figure, obj: &Object, boxes: &[crate::boxes::PartGeometry], items: &mut [Item]) {
    thread_local! {
        static ORDER: std::cell::RefCell<(Vec<(f64, f64, u32)>, Vec<f64>, Vec<u16>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new(), Vec::new())) };
    }
    let Some(figure) = fig.box_figure.as_deref() else { return };
    ORDER.with_borrow_mut(|(parts, stacking, order)| {
        parts.clear();
        stacking.clear();
        for (at, it) in items.iter().enumerate() {
            let Some(&position) = figure.position.get(it.index as usize).filter(|&&p| p != u32::MAX) else { continue };
            let set = obj.style.as_ref().and_then(|style| style.segments.get(&fig.segments[it.index as usize].id)).is_some_and(|style| style.z.is_some());
            if !set {
                parts.push((boxes[position as usize].centre_depth, it.z, at as u32));
                stacking.push(it.z);
            }
        }
        parts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        stacking.sort_unstable_by(f64::total_cmp);
        let placed = |&(_, _, at): &(f64, f64, u32)| {
            let index = items[at as usize].index as usize;
            fig.segments[index].box_part.as_deref().map(|part| (part, &boxes[figure.position[index] as usize]))
        };
        let set = crate::boxes::slid_pairs(figure, boxes, parts.len(), |at| figure.position.get(items[parts[at].2 as usize].index as usize).map(|&p| p as usize));
        crate::boxes::order_parts_setting(parts.iter().filter_map(placed), &set, order);
        // A part without a shape (none here: every position is a part) would leave the list shorter; the guess stands then.
        if order.len() != parts.len() {
            order.clear();
            order.extend(0..parts.len() as u16);
        }
        for (&at, &z) in order.iter().zip(stacking.iter()) {
            items[parts[at as usize].2 as usize].z = z;
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn build_object(doc: &Document, version: u32, frame: &Frame, slot: usize, figure_slot: u32, fig: &Figure, root: [f64; 2], ik: Option<&crate::ik::Solution>, held: Option<&crate::boxes::Orientation>, measure: Measure, render_output: bool, cancelled: &(dyn Fn() -> bool + Sync), spare: Option<Built>) -> Built {
    let obj = &frame.objects[slot];
    let n = fig.segments.len();
    let scale = obj.scale;
    let opacity = 1.0 - obj.transparency / 255.0;
    let nan = [f64::NAN, f64::NAN];
    // What an earlier build of the object was made in, when it is built again (`BuildMemory`) or one build follows another on the same
    // thread (`build_streamed`): its buffers hold this build, so a frame built again allocates nothing for an object of the same size.
    let mut spare = spare.unwrap_or_else(|| Built::new(ObjectGeometry::default()));
    let mut ends = refill(std::mem::take(&mut spare.geometry.ends), n, nan);
    let mut starts = refill(std::mem::take(&mut spare.geometry.starts), n, nan);
    let mut lengths = refill(std::mem::take(&mut spare.geometry.lengths), n, f64::NAN);
    let mut angles: Vec<f64> = if measure == Measure::Shapes { refill(std::mem::take(&mut spare.geometry.angles), n, f64::NAN) } else { Vec::new() };
    let mut raw_segments = refill(std::mem::take(&mut spare.geometry.raw_segments), n, RawSegment::default());
    // The drawables: the segments' items once they are known to be all of them, else made room for below.
    let mut items: Vec<Item> = Vec::new();
    let mut points: Vec<[f64; 2]> = refill(std::mem::take(&mut spare.points), 0, [0.0; 2]);
    // Segment item index per segment (for polygon edges and out-of-order plans).
    let plan = &fig.plan;
    let need_seg_item = render_output && (!fig.polyfills.is_empty() || !plan.order_is_identity);
    let mut seg_item = if need_seg_item { vec![u32::MAX; n] } else { Vec::new() };
    let black_override = version < 5 && !fig.segment_colors;
    let mut segment_items: Vec<Item> = if render_output { refill_with_room(std::mem::take(&mut spare.items), n) } else { Vec::new() };
    let (transition, transitions) = match (&obj.color_transition, render_output) {
        (Some(c), true) => (0, vec![**c]),
        _ => (NO_TRANSITION, Vec::new()),
    };
    let abs_scale = scale.abs();
    let has_sn = plan.has_sticknodes || obj.sticknodes_shapes.is_some();
    let has_color_override = obj.color >> 24 != 0 || obj.color_transition.is_some();
    // Rigged figures evaluate in dependency order with their rig context.
    let rig_plan = plan.rig.clone();
    let mut rig_states: Vec<Option<crate::rig::State>> = if rig_plan.is_some() { vec![None; n] } else { Vec::new() };
    let figure_angle = crate::origin::rotation(fig, obj);
    let order: &[u32] = match &rig_plan {
        Some(r) => &r.order,
        None => &plan.order,
    };
    // 3D: the pose's perspective, and per joint what surfaces and meshes read.
    let has_spatial = rig_plan.is_some() && plan.spatial;
    let camera = if has_spatial { crate::spatial::Camera::of(obj, root) } else { None };
    let shape = obj.spatial.as_ref().and_then(|s| s.shape.as_ref());
    let mut frames: Vec<Option<crate::rig::SpatialFrame>> = if has_spatial { vec![None; n] } else { Vec::new() };
    let mut depths: Vec<crate::spatial::JointDepth> = if has_spatial { vec![Default::default(); n] } else { Vec::new() };
    let mut authored: Vec<f64> = if has_spatial { vec![f64::NAN; n] } else { Vec::new() };
    let mut start_raws: Vec<Option<[f64; 3]>> = if has_spatial { vec![None; n] } else { Vec::new() };
    // A box figure: each part carried by its parent and drawn in its own orientation (`crate::boxes`, docs/engine/boxes.md). Its root
    // is turned by its facing, after the orientation of the part it is held by when it inherits one (`held`).
    let box_figure = fig.box_figure.as_deref();
    let box_pose = obj.box_pose.as_deref();
    let box_steps = box_figure.map_or(0, |boxes| box_pose.map_or(boxes.steps, |pose| pose.steps_in(boxes)));
    let box_k = box_figure.map_or(0.0, |boxes| boxes.unit * scale);
    let box_orientation = box_figure.map_or_else(Default::default, |boxes| crate::boxes::root_of(boxes, box_pose, held));
    let box_root = crate::boxes::Picture::root(&box_orientation, root, box_k, obj.image_text_flags);
    let mut boxes = match box_figure {
        Some(figure) => refill(std::mem::take(&mut spare.geometry.boxes), figure.order.len(), Default::default()),
        None => Vec::new(),
    };
    // Parts a pinned limb slid up into what they hang from (positions in the figure's order): drawn behind it below.
    let mut slid_in: Vec<usize> = Vec::new();
    for (step, &i) in order.iter().enumerate() {
        if (step & 1023) == 1023 && cancelled() { return Built::new(ObjectGeometry::default()); }
        let i = i as usize;
        let seg = &fig.segments[i];
        let parent = plan.parent[i];
        let start = if parent == u32::MAX { root } else { ends[parent as usize] };
        let mut start = if start[0].is_nan() { root } else { start };
        let (posed_angle, mut bend, posed_length) = segment_pose(obj, seg, i);
        let mut angle = ik.map(|s| s.angles[i]).unwrap_or(posed_angle);
        let mut length = ik.and_then(|s| s.lengths.as_ref()).map(|l| l[i]).unwrap_or(posed_length) * scale;
        let mut width = 1.0;
        let mut rig_handle: Option<([f64; 2], bool)> = None;
        if let Some(rp) = &rig_plan {
            let ctx = crate::rig::Context {
                segments: &fig.segments,
                index_of: &plan.index_of,
                plan: rp,
                root,
                scale,
                figure_angle,
                mirror: obj.image_text_flags,
                len_flag: obj.lengths.is_some(),
                lengths: obj.lengths.as_deref(),
                camera,
                shape,
            };
            let joint = |id: u32| -> Option<[f64; 2]> {
                if id == 0 {
                    return Some(root);
                }
                let k = *plan.index_of.get(&id)? as usize;
                (!ends[k][0].is_nan()).then_some(ends[k])
            };
            let st = crate::rig::evaluate(&ctx, &mut rig_states, i, crate::rig::Input { start, angle, length, bend }, &joint);
            if has_spatial {
                frames[i] = st.spatial;
                depths[i] = crate::spatial::JointDepth { offset: st.depth_offset, raw: st.raw_point };
                authored[i] = st.authored_angle;
                start_raws[i] = st.start_raw;
            }
            start = st.start;
            angle = st.angle;
            length = st.length;
            bend = st.bend;
            width = st.width;
            let derived = seg.rig.as_ref().is_some_and(|r| r.spatial.is_some() || r.weighted.is_some());
            rig_handle = st.handle.map(|h| (h, derived));
        }
        let p0 = points.len() as u32;
        let end;
        let box_part = box_figure.zip(seg.box_part.as_deref());
        let entity = if i == 0 && seg.prim == Prim::Image { fig.block_entity.as_deref().zip(obj.block_pose.as_deref()) } else { None };
        if let Some((_, pose)) = entity && pose.progress >= 100.0 && pose.drop {
            // Shrink around the centre anchor. The same geometry drives drawing, picking, bounds and exports.
            start[1] += 2.0 * length.abs() * pose.drop_y(frame.tick / doc.fps.max(1.0));
            length *= pose.size;
        }
        if let Some((figure, part)) = box_part {
            // Where the part starts is where its pivot falls under its parent's orientation, moved by its offset in the figure's own
            // frame (the root picture: scaled, mirrored and rolled with the figure); it is seen in its parent's orientation carrying
            // its own; its joint is its handle, along its stored angle (`crate::boxes::Rest`). A part is straight: its bend and stored
            // length are not drawn.
            let position = figure.position[i] as usize;
            let (above, above_depth, above_orientation) = match figure.parent.get(position) {
                Some(&parent) if parent != u32::MAX => {
                    let parent = &boxes[parent as usize];
                    (parent.picture, parent.depth, parent.orientation)
                }
                _ => (box_root, 0.0, box_orientation),
            };
            let own = box_pose.map_or_else(Default::default, |pose| pose.part(seg.id));
            let view = crate::boxes::View::of(own, box_steps);
            let orientation = above_orientation.carry(&part.rest_matrix, view);
            // Rolled, the part's rest direction turns with the figure and its points are placed turned; what it sees stays unrolled.
            let rest = crate::boxes::rest(part, &orientation.seen(), box_k, obj.image_text_flags);
            // Inverse kinematics places a part by the same function (`crate::ik::boxes`), and a pinned limb's part slid along itself on
            // top of its offset (`crate::ik::Solution::slides`).
            let slide = ik.and_then(|s| s.slides.as_ref()).and_then(|slides| slides.get(i)).copied().unwrap_or_default();
            let placed = crate::boxes::place(&above, &box_root, part, &orientation, &rest, crate::ik::boxes::slid(own.offset, slide), angle, box_k, obj.image_text_flags);
            let picture = placed.picture;
            start = placed.start;
            let depth = above_depth + placed.pivot[2];
            let centres = part.cubes.iter().filter(|cube| cube.layer == 0);
            let count = centres.clone().count();
            let centre_depth = depth + if count == 0 { 0.0 } else { centres.map(|cube| picture.view(std::array::from_fn(|axis| (cube.corners[0][axis] + cube.corners[7][axis]) / 2.0))[2]).sum::<f64>() / count as f64 };
            let slid = slide != [0.0; 2] && crate::ik::boxes::slides_in(box_root.shift(slide), placed.start, placed.end);
            boxes[position] = crate::boxes::PartGeometry { view, orientation, rest, picture, depth, end_depth: depth + picture.view(part.end)[2], centre_depth, slid_in: slid };
            if slid {
                slid_in.push(position);
            }
            bend = 0.0;
            length = rest.handle;
            end = placed.end;
        } else if let Some((h, true)) = rig_handle {
            end = [fround(h[0]), fround(h[1])];
        } else if bend.abs() < 1e-7 && start[0].is_finite() && start[1].is_finite() && angle.is_finite() && length.is_finite() {
            let (sin, cos) = angle.sin_cos();
            end = [fround(start[0] + length * cos), fround(start[1] + length * sin)];
        } else {
            arc_points(start, angle, length, bend, &mut points);
            let last = points.last().copied().unwrap_or(start);
            end = [fround(last[0]), fround(last[1])];
            if let Some(l) = points.last_mut() {
                *l = end;
            }
        }
        let p1 = points.len() as u32;
        // Children and joins attach at the rig handle (a connector's slider), drawing ends at `end`.
        ends[i] = match rig_handle {
            Some((h, false)) => [fround(h[0]), fround(h[1])],
            _ => end,
        };
        starts[i] = start;
        lengths[i] = length;
        if measure == Measure::Shapes {
            angles[i] = angle;
        }
        let thickness = seg.thickness * abs_scale * width;
        if !render_output {
            raw_segments[i] = RawSegment { drawing_end: end, points: (p0, p1), thickness };
            continue;
        }
        let rgb = if black_override {
            if (obj.color as i32) < 0 { [0, 0, 0] } else { [(obj.color & 255) as u8, (obj.color >> 8 & 255) as u8, (obj.color >> 16 & 255) as u8] }
        } else if has_color_override {
            object_rgb(seg.rgb, obj.color, obj.color_transition.as_deref())
        } else {
            seg.rgb
        };
        let kind = match seg.prim {
            Prim::Line => ItemKind::Line,
            Prim::SquareLine => ItemKind::SquareLine,
            Prim::Circle => ItemKind::Circle,
            Prim::CircleFill => ItemKind::CircleFill,
            Prim::CircleClear => ItemKind::CircleClear,
            Prim::Image => ItemKind::Image,
            Prim::Text => ItemKind::Text,
        };
        if need_seg_item {
            seg_item[i] = segment_items.len() as u32;
        }
        segment_items.push(Item {
            slot: slot as u32,
            kind,
            index: i as u32,
            figure: figure_slot,
            start,
            end,
            angle,
            bend,
            length,
            thickness,
            rgb,
            alpha: seg.alpha,
            opacity,
            z: seg.z,
            points: (p0, p1),
            color: obj.color,
            transition,
            scale,
            image_text_flags: obj.image_text_flags,
            chain: NO_CHAIN,
            flags: 0,
            mesh: NO_MESH,
            faces: (0, 0),
            depth: (0, 0),
            export_vfx: false,
        });
        if let Some((block, pose)) = entity {
            let item = segment_items.last_mut().unwrap();
            item.flags |= ITEM_BLOCK_ENTITY;
            item.faces = (block.frame_at(frame.tick / doc.fps.max(1.0)), pose.crack());
            if pose.progress >= 100.0 && !pose.drop {
                item.alpha = 0.0;
            }
        }
        // A part with cubes draws its faces in the orientation the object's geometry keeps.
        if box_part.is_some_and(|(_, part)| !part.cubes.is_empty() && kind == ItemKind::Image) {
            let item = segment_items.last_mut().unwrap();
            item.flags |= ITEM_BOX;
            item.faces = (OWN_GEOMETRY, 0);
        }
        // A curved Stick Nodes segment draws along its sagitta curve.
        if has_sn
            && let Some(shape) = crate::sticknodes::shape_for(seg, obj)
            && shape.sagitta != 0.0
            && bend.abs() < 1e-7
        {
            let item = segment_items.last_mut().unwrap();
            let q0 = points.len() as u32;
            crate::sticknodes::curve(shape, shape.reversed, item.start, item.angle, item.length, scale, &mut points);
            item.points = (q0, points.len() as u32);
            item.bend = 1e-6;
            item.flags |= ITEM_POLYLINE;
            raw_segments[i] = RawSegment { drawing_end: item.end, points: item.points, thickness: item.thickness };
        } else {
            raw_segments[i] = RawSegment { drawing_end: end, points: (p0, p1), thickness };
        }
    }
    // A limb slid up into the body by inverse kinematics disappears into it (`crate::ik::boxes::behind_what_they_slid_into`).
    if let Some(figure) = box_figure.filter(|_| !slid_in.is_empty()) {
        crate::ik::boxes::behind_what_they_slid_into(figure, &mut boxes, &slid_in);
    }
    // Shape queries keep the same segment arithmetic and curve samples. Polygon
    // points, colors and drawable ordering do not change the joints just built.
    if !render_output {
        let mut built = Built::new(ObjectGeometry { slot: slot as u32, uid: obj.uid, figure: fig.id, root, scale, ends, starts, lengths, raw_segments, opacity, resolved: true, spatial: None, rig: None, extent: None, angles, solution: None, boxes });
        built.points = kept(points);
        return built;
    }
    let joint = |handle: u32| -> Option<[f64; 2]> {
        if handle == 0 {
            return Some(root);
        }
        let i = *plan.index_of.get(&handle)? as usize;
        (!ends[i][0].is_nan()).then_some(ends[i])
    };
    // What a joint is before perspective (`rawPoint`); the root has none.
    let raw_of = |handle: u32| -> Option<[f64; 3]> {
        let i = *plan.index_of.get(&handle)? as usize;
        depths.get(i)?.raw
    };
    let joint_depth = |handle: u32| -> crate::spatial::JointDepth { plan.index_of.get(&handle).and_then(|&i| depths.get(i as usize)).copied().unwrap_or_default() };
    let mut surface_depths: Vec<f64> = refill(std::mem::take(&mut spare.depths), 0, 0.0);
    let mut raws: Vec<Option<[f64; 3]>> = Vec::new();
    // What a follow camera frames (`figureBounds`), only when asked for ([`build_measured`]).
    let mut bounds = Bounds::new();
    let mut measured: Vec<Item> = if matches!(measure, Measure::Shapes | Measure::Bounds) { refill_with_room(std::mem::take(&mut spare.measured), 0) } else { Vec::new() };
    if measure == Measure::Follow {
        for it in &segment_items {
            let seg = &fig.segments[it.index as usize];
            if !seg.visible {
                continue;
            }
            match (it.flags & ITEM_BOX != 0).then(|| seg.box_part.as_deref().zip(box_figure.map(|figure| &boxes[figure.position[it.index as usize] as usize]))).flatten() {
                Some((part, placed)) => part.cubes.iter().flat_map(|cube| cube.corners).for_each(|corner| bounds.add(placed.picture.point(corner), 0.0)),
                None => bounds.segment(it, seg.prim, &points[it.points.0 as usize..it.points.1 as usize]),
            }
        }
    }
    // A box figure's parts are ordered by the depth of their centres, then by the figure's own order: the parts take the figure's
    // own stacking values, nearest part the highest. A part whose stacking the pose sets (its style's `zIndex`) keeps it.
    if box_figure.is_some() {
        order_box_parts(fig, obj, &boxes, &mut segment_items);
    }
    if !fig.polyfills.is_empty() {
        items.reserve(n + fig.polyfills.len());
    }
    for (pi, poly) in fig.polyfills.iter().enumerate() {
        if cancelled() { return Built::new(ObjectGeometry::default()); }
        let pp = &plan.polygons[pi];
        let p0 = points.len() as u32;
        // A depth-tested face of a perspective pose is clipped before projection,
        // which needs every point's depth.
        let projecting = camera.is_some() && poly.surface.as_ref().is_some_and(|s| s.depth_test);
        raws.clear();
        if let Some(first) = pp.first
            && let Some(p) = joint(first)
        {
            points.push(p);
            if projecting {
                raws.push(raw_of(first));
            }
        }
        for edge in &pp.edges {
            let item = if edge.index == u32::MAX { None } else { segment_items.get(seg_item[edge.index as usize] as usize) };
            // A connector's edge follows its curve only where the polygon leaves its start, and ends at its slider.
            let connector = item.and_then(|_| fig.segments[edge.index as usize].rig.as_ref()).and_then(|rig| rig.connector.as_ref());
            match item {
                Some(e) if e.bend.abs() > 1e-7 && connector.is_none_or(|c| fig.segments[edge.index as usize].parent == c.start) => {
                    let slid = connector.and_then(|_| rig_states.get(edge.index as usize).copied().flatten()).and_then(|state| state.position);
                    let (a, b) = (e.points.0 as usize, e.points.1 as usize);
                    if let Some(position) = slid {
                        let mut arc = Vec::new();
                        arc_points(e.start, e.angle, e.length * position, e.bend * position, &mut arc);
                        if edge.reverse {
                            points.extend(arc.iter().rev().skip(1));
                        } else {
                            points.extend(arc.iter().skip(1));
                        }
                        if projecting {
                            raws.resize(points.len() - p0 as usize, None);
                        }
                    } else if b > a {
                        if edge.reverse {
                            for k in (a..b - 1).rev() {
                                points.push(points[k]);
                            }
                        } else {
                            for k in a + 1..b {
                                points.push(points[k]);
                            }
                        }
                        if projecting {
                            raws.resize(points.len() - p0 as usize, None);
                        }
                    }
                }
                _ => {
                    if let Some(p) = joint(edge.end) {
                        points.push(p);
                        if projecting {
                            raws.push(raw_of(edge.end));
                        }
                    }
                }
            }
        }
        let p1 = points.len() as u32;
        let mut range = (p0, p1);
        if p1 - p0 > 1 && points[p0 as usize] == points[p1 as usize - 1] {
            points.pop();
            raws.pop();
            range.1 -= 1;
        }
        // One-sided surfaces: culled when they look away, ordered by their depth
        // guides, and depth tested against their neighbours (`surfaceEvaluation`).
        let mut z = poly.z;
        let mut depth = (0u32, 0u32);
        let mut culled = false;
        if let Some(surface) = &poly.surface {
            let mut projected = None;
            if projecting {
                match crate::spatial::project_face(&points[range.0 as usize..range.1 as usize], &raws, camera.as_ref()) {
                    Some(Ok(depths)) => projected = Some(depths),
                    Some(Err((clipped, depths))) => {
                        points.truncate(p0 as usize);
                        points.extend_from_slice(&clipped);
                        range = (p0, points.len() as u32);
                        projected = Some(depths);
                    }
                    None => {}
                }
            }
            if measure == Measure::Follow {
                for &p in &points[range.0 as usize..range.1 as usize] {
                    bounds.add(p, 0.0);
                }
            }
            let result = crate::spatial::evaluate_surface(surface, poly.z, &points[range.0 as usize..range.1 as usize], projected, root, &joint, &joint_depth);
            if result.culled {
                culled = true;
            } else {
                z = result.z;
                if let Some(values) = result.depth_values {
                    let d0 = surface_depths.len() as u32;
                    surface_depths.extend_from_slice(&values);
                    depth = (d0, surface_depths.len() as u32);
                }
            }
        } else {
            if measure == Measure::Follow {
                for &p in &points[range.0 as usize..range.1 as usize] {
                    bounds.add(p, 0.0);
                }
            }
        }
        let item = Item {
            slot: slot as u32,
            kind: ItemKind::Poly,
            index: pi as u32,
            figure: figure_slot,
            start: root,
            end: root,
            angle: 0.0,
            bend: 0.0,
            length: 0.0,
            thickness: 0.0,
            rgb: object_rgb(poly.rgb, obj.color, obj.color_transition.as_deref()),
            alpha: poly.alpha,
            opacity,
            z,
            points: range,
            color: obj.color,
            transition,
            scale,
            image_text_flags: obj.image_text_flags,
            chain: NO_CHAIN,
            flags: 0,
            mesh: NO_MESH,
            faces: (0, 0),
            depth,
            export_vfx: false,
        };
        if culled {
            // The editor measures a polygon turned away from the view; nothing draws it.
            if measure == Measure::Shapes {
                measured.push(Item { flags: item.flags | ITEM_CULLED, ..item });
            } else if measure == Measure::Bounds {
                measured.push(item);
            } else {
                points.truncate(p0 as usize);
            }
            continue;
        }
        if measure == Measure::Shapes {
            measured.push(item.clone());
        }
        items.push(item);
    }
    // The figure's mesh: evaluated once after its bones, then split where the
    // figure's other visible primitives lie in painter order (`spatialMeshDrawables`).
    let mut meshes: Vec<crate::spatial::SharedMesh> = Vec::new();
    if let Some(mesh_plan) = fig.mesh.as_ref().filter(|_| rig_plan.is_some()) {
        let context = crate::spatial::MeshContext {
            root,
            scale,
            figure_angle,
            mirror: obj.image_text_flags,
            camera,
            joint: &joint,
            colors: fig.mesh_colors.iter().map(|&c| object_rgb(c, obj.color, obj.color_transition.as_deref())).collect(),
        };
        if let Some(mut mesh) = crate::spatial::evaluate_mesh(mesh_plan, &|i| frames.get(i).copied().flatten(), context) {
            let mut levels: Vec<f64> = items.iter().map(|it| it.z).collect();
            // Zero-width lines paint nothing and must not split the depth-tested faces.
            levels.extend(segment_items.iter().filter(|it| fig.segments[it.index as usize].visible && !(matches!(it.kind, ItemKind::Line | ItemKind::SquareLine) && (it.thickness.is_nan() || it.thickness <= 0.0))).map(|it| it.z));
            for drawable in mesh.split(&levels) {
                items.push(Item {
                    slot: slot as u32,
                    kind: ItemKind::Mesh,
                    index: drawable.index,
                    figure: figure_slot,
                    start: root,
                    end: root,
                    angle: 0.0,
                    bend: 0.0,
                    length: 0.0,
                    thickness: 0.0,
                    rgb: [0, 0, 0],
                    alpha: 1.0,
                    opacity,
                    z: drawable.z,
                    points: (0, 0),
                    color: obj.color,
                    transition,
                    scale,
                    image_text_flags: obj.image_text_flags,
                    chain: NO_CHAIN,
                    flags: 0,
                    mesh: 0,
                    faces: drawable.faces,
                    depth: (0, 0),
                    export_vfx: false,
                });
            }
            meshes.push(Arc::new(mesh));
        }
    }
    // Where each segment's item was made: every segment once, in the figure's order, is the common case (a figure without joins out of order).
    let (made, in_order) = if need_seg_item {
        let made = seg_item.iter().filter(|&&at| at != u32::MAX).count();
        let in_order = made == segment_items.len() && seg_item.iter().enumerate().all(|(i, &at)| at == i as u32);
        (made, in_order)
    } else {
        (segment_items.len(), true)
    };
    // An object of segments alone, every one made once and drawn as it was made, built in the order of its plan (not a rig's): its
    // drawables are its segments' items in the figure's order, and its measured primitives the same items in the order they were made
    // (before ordering by depth: they are the drawables, made in another order, while that moves none: `Scene::measured_items`).
    let plain = made == n && segment_items.len() == n && rig_plan.is_none() && items.is_empty() && measured.is_empty()
        && plan.all_visible && !has_sn;
    let by_depth = |a: &Item, b: &Item| a.z.total_cmp(&b.z);
    let mut measured_is_items = false;
    if plain {
        // In the figure's order, moved where they belong in place: every index is there once.
        if !in_order {
            for at in 0..n {
                while segment_items[at].index as usize != at {
                    let to = segment_items[at].index as usize;
                    segment_items.swap(at, to);
                }
            }
        }
        items = segment_items;
        // A box's posed depth, unlike a stick's static segment order, can change with the view.
        let already_sorted = (box_figure.is_none() && plan.z_sorted) || in_painter_order(&items, by_depth);
        match measure {
            Measure::Shapes if already_sorted => measured_is_items = true,
            Measure::Shapes | Measure::Bounds => measured.extend(order.iter().map(|&i| items[i as usize])),
            Measure::Off | Measure::Follow => {}
        }
        if !already_sorted {
            sort_items(&mut items, by_depth);
        }
    } else {
        if measure == Measure::Bounds {
            measured.extend(items.iter().cloned());
            measured.extend(segment_items.iter().cloned());
        } else if measure == Measure::Shapes {
            measured.extend(items.iter().filter(|it| it.kind == ItemKind::Mesh).cloned());
            measured.extend(segment_items.iter().cloned());
        }
        // Drawables: polygons, mesh faces, then visible segments in record order, stably by z. Each segment's item made once is put in
        // record order where `seg_item` says it lies (a stable sort by index, without sorting).
        if !in_order {
            if made == segment_items.len() {
                segment_items = seg_item.iter().filter(|&&at| at != u32::MAX).map(|&at| segment_items[at as usize]).collect();
            } else {
                sort_items(&mut segment_items, |a, b| a.index.cmp(&b.index));
            }
        }
        items.reserve(segment_items.len());
        for it in segment_items {
            let seg = &fig.segments[it.index as usize];
            if !seg.visible {
                continue;
            }
            if has_sn
                && let Some(shape) = crate::sticknodes::shape_for(seg, obj)
            {
                let own: Vec<[f64; 2]> = points[it.points.0 as usize..it.points.1 as usize].to_vec();
                crate::sticknodes::expand(&it, shape, &own, &mut points, &mut items);
            } else {
                items.push(it);
            }
        }
        sort_items(&mut items, by_depth);
    }
    let _ = doc;
    let spatial = has_spatial.then(|| Arc::new(ObjectSpatial { frames, depths, figure_angle, mirror: obj.image_text_flags, camera, authored, start_raws }));
    let rig = rig_plan.is_some().then(|| {
        rig_states
            .iter()
            .zip(&fig.segments)
            .map(|(state, seg)| RigJoint {
                space: state.and_then(|s| s.space),
                connector: seg.rig.as_ref().is_some_and(|r| r.connector.is_some()),
                angle: state.map_or(f64::NAN, |s| s.angle),
                bend: state.map_or(f64::NAN, |s| s.bend),
                length: state.map_or(f64::NAN, |s| s.length),
                authored: state.map_or(f64::NAN, |s| s.authored_angle),
                rotation: state.map_or(f64::NAN, |s| s.rotation),
                child_space: state.and_then(|s| s.child_space),
            })
            .collect()
    });
    let extent = bounds.extent();
    let mut built = Built::new(ObjectGeometry { slot: slot as u32, uid: obj.uid, figure: fig.id, root, scale, ends, starts, lengths, raw_segments, opacity, resolved: true, spatial, rig, extent, angles, solution: ik.filter(|_| measure == Measure::Shapes).map(|solution| Arc::new(solution.clone())), boxes });
    built.items = kept(items);
    built.points = kept(points);
    built.meshes = meshes;
    built.depths = kept(surface_depths);
    built.transitions = transitions;
    built.measured = kept(measured);
    built.measured_is_items = measured_is_items;
    built
}

/// A movieclip instance's extent for a follow camera: its handle, from the root 40 units along its angle.
fn handle_extent(root: [f64; 2], end: [f64; 2]) -> Option<[f64; 4]> {
    let mut bounds = Bounds::new();
    bounds.add(root, 0.0);
    bounds.add(end, 0.0);
    bounds.extent()
}

/// The object a movieclip instance is joined to, for an attached mesh: its
/// pose, figure and geometry.
struct JoinedParent<'a> {
    object: &'a Object,
    figure: &'a Figure,
    geometry: &'a ObjectGeometry,
}

/// `buildMovieclipMeshSteps`: an attached mesh. Joined to a spatial bone, the
/// bone alone owns its orientation and the instance's root is the bone's start. The app's `boundsOf` measures the mesh's faces
/// ([`Scene::measured`]); the handle paints nothing.
#[allow(clippy::too_many_arguments)]
fn build_clip_mesh(frame: &Frame, slot: usize, figure_slot: u32, fig: &Figure, clip: &Movieclip, meshes: &[Arc<crate::spatial::ClipMesh>], mut root: [f64; 2], parent: Option<JoinedParent<'_>>, measure: Measure, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Built> {
    if cancelled() { return None; }
    let obj = &frame.objects[slot];
    let local_angle = obj.angles.first().copied().unwrap_or(0.0);
    let scale = obj.scale;
    let opacity = 1.0 - obj.transparency / 255.0;
    // The bone the instance hangs from, if its join target is one.
    let bone = parent.as_ref().and_then(|p| {
        let handle = obj.join?.handle;
        let index = *p.figure.plan.index_of.get(&handle)? as usize;
        let spatial = p.geometry.spatial.as_ref()?;
        Some((spatial, spatial.frames.get(index)?.as_ref()?, p.geometry.starts[index]))
    });
    let attachment = match (&parent, &bone) {
        (Some(p), Some((spatial, bone_frame, start))) => {
            root = *start;
            Some(crate::spatial::Attachment { frame: bone_frame, figure_angle: spatial.figure_angle, root: p.geometry.root, scale: p.object.scale, mirror: p.object.image_text_flags, camera: crate::spatial::Camera::of(p.object, p.geometry.root) })
        }
        _ => None,
    };
    let angle = attachment.as_ref().map_or(local_angle, |a| a.figure_angle);
    let end = [root[0] + 40.0 * scale * styk_math::cos(angle), root[1] + 40.0 * scale * styk_math::sin(angle)];
    let mut built = Built::new(ObjectGeometry { slot: slot as u32, uid: obj.uid, figure: fig.id, root, scale, ends: vec![end], starts: vec![root], lengths: vec![40.0 * scale], raw_segments: vec![RawSegment { drawing_end: end, ..Default::default() }], opacity, resolved: true, spatial: None, rig: None, extent: handle_extent(root, end), angles: vec![angle], solution: None, boxes: Vec::new() });
    let Some(local) = obj.clip_time else { return Some(built) };
    let transition = match &obj.color_transition {
        Some(c) => {
            built.transitions.push(**c);
            0
        }
        None => NO_TRANSITION,
    };
    // `Math.floor(local)` clamped to the forms the clip has.
    if meshes.is_empty() {
        return Some(built);
    }
    let form = (local.floor().max(0.0) as usize).min(meshes.len() - 1);
    let mesh = &meshes[form];
    let pose = crate::spatial::ClipPose {
        root,
        angle: local_angle,
        scale,
        mirror: obj.image_text_flags,
        pivot: clip.pivot,
        attachment,
        colors: mesh.colors.iter().map(|&c| object_rgb(c, obj.color, obj.color_transition.as_deref())).collect(),
    };
    let mut geometry = crate::spatial::evaluate_clip_mesh_cancellable(mesh, pose, cancelled)?;
    for drawable in geometry.split(&[]) {
        built.items.push(Item {
            slot: slot as u32,
            kind: ItemKind::Mesh,
            index: drawable.index,
            figure: figure_slot,
            start: root,
            end: root,
            angle: 0.0,
            bend: 0.0,
            length: 0.0,
            thickness: 0.0,
            rgb: [0, 0, 0],
            alpha: 1.0,
            opacity,
            z: drawable.z,
            points: (0, 0),
            color: obj.color,
            transition,
            scale,
            image_text_flags: obj.image_text_flags,
            chain: NO_CHAIN,
            flags: 0,
            mesh: 0,
            faces: drawable.faces,
            depth: (0, 0),
            export_vfx: false,
        });
    }
    built.meshes.push(Arc::new(geometry));
    if matches!(measure, Measure::Bounds | Measure::Shapes) {
        built.measured = built.items.clone();
    }
    if cancelled() { None } else { Some(built) }
}

/// The clip's own scene at a local time, shared by every instance.
pub fn clip_scene(clip: &Movieclip, local: f64) -> Arc<Scene> {
    clip_scene_checked(clip, local, &|| false).expect("uncancelled clip scene")
}

fn clip_scene_checked(clip: &Movieclip, local: f64, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Arc<Scene>> {
    if cancelled() { return None; }
    let key = local.to_bits();
    // The interface thread builds frames too, beside the workers that prepare them, and may not wait: the cache is tried once and a scene is
    // made again where it is held (`styk_doc::lock::once`; a blocking lock throws on a browser's page thread and leaves the stage and the
    // sessions marked as borrowed for good).
    if let Some(cache) = styk_doc::lock::once(&clip.cache) {
        if let Some(s) = cache.get(&key) {
            return Some(s.clone());
        }
    }
    let frame = clip.prepared.evaluate_clip_cancellable(clip.source_start + local, cancelled)?;
    let scene = Arc::new(build_cancellable(&clip.document, &frame, cancelled)?);
    if cancelled() { return None; }
    Some(match styk_doc::lock::once(&clip.cache) {
        Some(mut cache) => cache.publish(key, scene, &clip.document.scene_budget),
        None => scene,
    })
}

/// The drawing a spatial bone turns a movieclip to (`rotatedDrawing`): the view its turn and
/// tilt select in the instance's form, the roll it adds, and how it places the instance.
struct RotatedDrawing {
    frame: f64,
    root: [f64; 2],
    angle: f64,
    scale: f64,
    flip: f64,
}

/// `drawingSelection(asset, object).group`: the form whose views hold the instance's frame.
fn drawing_group(clip: &Movieclip, obj: &Object) -> usize {
    let frame = obj.movieclip.as_ref().map_or(0.0, |p| p.offset);
    clip.drawing_sets.iter().position(|views| views.contains(&frame)).unwrap_or(0)
}

/// `rotatedDrawing` with `drawingRotationReference`, and the placement
/// `buildMovieclipGeometrySteps` gives it: at the bone's start, turned by its roll and the
/// figure's rotation, scaled by its stretch and its depth under perspective.
fn rotated_drawing(clip: &Movieclip, obj: &Object, parent: &JoinedParent<'_>) -> Option<RotatedDrawing> {
    let rotation = clip.drawing_rotation?;
    let index = *parent.figure.plan.index_of.get(&obj.join?.handle)? as usize;
    let spatial = parent.geometry.spatial.as_ref()?;
    let bone = spatial.frames.get(index)?.as_ref()?;
    let figure_angle = crate::origin::rotation(parent.figure, parent.object);
    // The native angles of the turn and tilt controls up the bone chain disambiguate the
    // equivalent Euler branches of side and back views.
    let sign = if parent.object.image_text_flags { -1.0 } else { 1.0 };
    let (mut turn, mut pitch) = (0.0, 0.0);
    let mut current = Some(index);
    let mut steps = 0usize;
    let max_steps = parent.figure.segments.len();
    while let Some(k) = current {
        if steps >= max_steps {
            break;
        }
        steps += 1;
        let Some(crate::rig::Spatial::Bone { parent: up, turn: turn_id, pitch: pitch_id, .. }) = parent.figure.segments.get(k).and_then(|s| s.rig.as_ref()).and_then(|r| r.spatial.as_ref()) else { break };
        if spatial.frames.get(k).copied().flatten().is_none() {
            break;
        }
        for (id, sum) in [(*turn_id, &mut turn), (*pitch_id, &mut pitch)] {
            let control = *parent.figure.plan.index_of.get(&id)? as usize;
            *sum += (spatial.authored[control] - figure_angle) * sign - parent.figure.segments[control].angle;
        }
        current = if *up != 0 { parent.figure.plan.index_of.get(up).map(|&i| i as usize) } else { None };
    }
    let [bend, turn, pitch] = crate::rig::quaternion_pose(bone.q, [bone.native_bend, turn, pitch]);
    let steps = rotation.steps as f64;
    let direction = (((yaw_step(turn, steps)) % steps) + steps) % steps;
    let tilt = if pitch < -rotation.tilt_threshold { 1.0 } else if pitch > rotation.tilt_threshold { 2.0 } else { 0.0 };
    let view = (tilt * steps + direction) as usize;
    let frame = *clip.drawing_sets.get(drawing_group(clip, obj))?.get(view)?;
    let camera = crate::spatial::Camera::of(parent.object, parent.geometry.root);
    let depth_scale = match (camera, spatial.start_raws.get(index).copied().flatten()) {
        (Some(camera), Some(raw)) => 1.0 / (1.0 - camera.k * raw[2]).max(0.05),
        _ => 1.0,
    };
    let inherited = if parent.object.image_text_flags { -1.0 } else { 1.0 };
    Some(RotatedDrawing {
        frame,
        root: parent.geometry.starts[index],
        angle: obj.angles.first().copied().unwrap_or(0.0) + bend * inherited + figure_angle,
        scale: obj.scale * bone.stretch * depth_scale,
        flip: (if obj.image_text_flags { -1.0 } else { 1.0 }) * inherited,
    })
}

/// Whether [`sort_items`] by `order` leaves `items` as they are.
fn in_painter_order(items: &[Item], order: impl Fn(&Item, &Item) -> std::cmp::Ordering) -> bool {
    items.windows(2).all(|pair| order(&pair[0], &pair[1]) != std::cmp::Ordering::Greater)
}

/// Sorts `items` stably by `order`, as `sort_by` does: an object's items are put in order by sorting their positions (four bytes each)
/// and copying each item once, not by moving the items about (a dense frame sorts hundreds of thousands of them on every build).
fn sort_items(items: &mut [Item], order: impl Fn(&Item, &Item) -> std::cmp::Ordering) {
    if in_painter_order(items, &order) {
        return;
    }
    let mut positions: Vec<u32> = (0..items.len() as u32).collect();
    positions.sort_by(|&a, &b| order(&items[a as usize], &items[b as usize]));
    let sorted: Vec<Item> = positions.iter().map(|&at| items[at as usize]).collect();
    items.copy_from_slice(&sorted);
}

/// `Math.floor(yaw / (2π) * steps + .5)`: the nearest of `steps` directions.
fn yaw_step(yaw: f64, steps: f64) -> f64 {
    (yaw / (std::f64::consts::PI * 2.0) * steps + 0.5).floor()
}

/// `buildMovieclipGeometrySteps`: the clip's scene placed at its pivot.
#[allow(clippy::too_many_arguments)]
fn build_clip(frame: &Frame, slot: usize, fig: &Figure, clip: &Movieclip, root: [f64; 2], parent: Option<JoinedParent<'_>>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Built> {
    if cancelled() { return None; }
    let obj = &frame.objects[slot];
    let drawing = parent.as_ref().and_then(|parent| rotated_drawing(clip, obj, parent));
    let root = drawing.as_ref().map_or(root, |d| d.root);
    let angle = drawing.as_ref().map_or_else(|| obj.angles.first().copied().unwrap_or(0.0), |d| d.angle);
    let scale = drawing.as_ref().map_or(obj.scale, |d| d.scale);
    let flip = drawing.as_ref().map_or(if obj.image_text_flags { -1.0 } else { 1.0 }, |d| d.flip);
    let (a, b) = (angle.cos() * scale, angle.sin() * scale);
    let end = [root[0] + 40.0 * angle.cos() * scale, root[1] + 40.0 * angle.sin() * scale];
    let opacity = 1.0 - obj.transparency / 255.0;
    let mut built = Built::new(ObjectGeometry { slot: slot as u32, uid: obj.uid, figure: fig.id, root, scale, ends: vec![end], starts: vec![root], lengths: vec![40.0 * scale], raw_segments: vec![RawSegment { drawing_end: end, ..Default::default() }], opacity, resolved: true, spatial: None, rig: None, extent: handle_extent(root, end), angles: vec![angle], solution: None, boxes: Vec::new() });
    let Some(local) = obj.clip_time else { return Some(built) };
    // A rotated drawing shows the frame its bone selects, whatever the clip's own time.
    let local = drawing.as_ref().map_or(local, |d| d.frame);
    let source = clip_scene_checked(clip, local, cancelled)?;
    // Meshes inside the clip keep their evaluated positions: the editor places a
    // clip's points, starts and ends, and a mesh drawable has none of them.
    built.meshes = source.meshes.clone();
    let pivot = clip.pivot;
    let point = |p: [f64; 2]| {
        let (dx, dy) = (p[0] - pivot[0], (p[1] - pivot[1]) * flip);
        [root[0] + a * dx - b * dy, root[1] + b * dx + a * dy]
    };
    built.figures = source.figures.clone();
    built.owners.push(opacity);
    built.owners.extend_from_slice(&source.owners);
    built.owner_scales.push(scale.abs());
    built.owner_scales.extend(source.owner_scales.iter().map(|s| s * scale.abs()));
    built.clip_vfx.push(source.vfx.clone());
    built.clip_vfx.extend_from_slice(&source.clip_vfx);
    // The clip's items keep their indices into its own transitions.
    built.transitions = source.transitions.clone();
    // Chain 0..n of the source shift by one owner and gain this clip as outermost.
    let hidden_slots: Option<Vec<bool>> = clip.document.layers.as_ref().filter(|l| !l.hidden.is_empty()).map(|layers| {
        source.objects.iter().map(|child| {
            let layer = layers.layer_of(child.uid);
            layers.hidden.iter().any(|h| h == layer)
        }).collect()
    });
    built.items.reserve(source.items.len());
    built.points.reserve(source.points.len());
    built.depths.reserve(source.depths.len());
    let mut chain_ids: std::collections::HashMap<(u32, u32), u32> = std::collections::HashMap::new();
    for it in &source.items {
        if cancelled() { return None; }
        if hidden_slots.as_ref().is_some_and(|h| h.get(it.slot as usize).copied().unwrap_or(false)) {
            continue;
        }
        let chain = *chain_ids.entry((it.slot, it.chain)).or_insert_with(|| {
            let mut c = vec![(0u32, it.slot)];
            if it.chain != NO_CHAIN {
                c.extend(source.chains[it.chain as usize].iter().map(|&(o, p)| (o + 1, p)));
            }
            built.chains.push(c);
            built.chains.len() as u32 - 1
        });
        let p0 = built.points.len() as u32;
        for p in source.points_of(it) {
            if cancelled() { return None; }
            built.points.push(point(*p));
        }
        let p1 = built.points.len() as u32;
        let d0 = built.depths.len() as u32;
        built.depths.extend_from_slice(source.depths_of(it));
        // A box part keeps its orientation, which no placement in the picture plane changes; the clip moves its item.
        let faces = match box_orientation(&source, it) {
            Some(orient) => {
                built.box_orients.push(orient);
                (built.box_orients.len() as u32 - 1, 0)
            }
            None => it.faces,
        };
        built.items.push(Item {
            faces,
            slot: slot as u32,
            points: (p0, p1),
            depth: (d0, built.depths.len() as u32),
            start: point(it.start),
            end: point(it.end),
            angle: it.angle * flip + angle,
            bend: it.bend * flip,
            length: it.length * scale,
            thickness: it.thickness * scale.abs(),
            scale: it.scale * scale,
            image_text_flags: it.image_text_flags != obj.image_text_flags,
            chain,
            ..it.clone()
        });
    }
    if cancelled() { None } else { Some(built) }
}

/// How a movieclip joined to a spatial bone is placed when its drawings turn with the bone (`g.drawingView` and
/// `g.drawingTransform`): the frame of the view the bone selects, and the angle, scale and flip the clip is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawingView {
    pub frame: f64,
    pub angle: f64,
    pub scale: f64,
    pub flip: f64,
}

/// The view the movieclip at `slot` shows, from a scene built for `frame`; `None` for any object that is not a clip
/// whose drawings rotate with the bone it is joined to.
pub fn drawing_view(frame: &Frame, scene: &Scene, slot: usize) -> Option<DrawingView> {
    let obj = frame.objects.get(slot)?;
    let clip = scene.figure_for(slot)?.movieclip.as_ref()?;
    let parent_slot = obj.join?.slot as usize;
    let parent = JoinedParent { object: frame.objects.get(parent_slot)?, figure: scene.figure_for(parent_slot)?, geometry: scene.objects.get(parent_slot)? };
    let drawing = rotated_drawing(clip, obj, &parent)?;
    Some(DrawingView { frame: drawing.frame, angle: drawing.angle, scale: drawing.scale, flip: drawing.flip })
}

/// [`build`] keeping what it builds in `memory` and taking from it what a previous build of this frame's objects built the same way
/// (an onion skin's scene, built again when the document it is drawn against was published anew).
pub fn build_remembering_plain(doc: &Document, frame: &Frame, memory: &mut BuildMemory) -> Scene {
    build_filtered(doc, frame, None, Measure::Off, true, Some(memory))
}

/// [`build_remembering_plain`] of the frame `previous` was built of, for a document published anew: `None` when every object is the
/// build the memory kept, and the figures, the draw order and what the splice reads of the frame are the ones `previous` was made of,
/// so that the scene a build would give is `previous` itself (its stamp, and what was made of it, stay).
pub fn build_remembering_plain_over(doc: &Document, frame: &Frame, memory: &mut BuildMemory, previous: &Scene) -> Option<Scene> {
    build_core(doc, frame, None, Measure::Off, true, Some(memory), Some(previous))
}

/// [`build_remembering`], shared: the memory keeps the scene it returns and the one before it, and builds the next over the older one in place
/// when nothing else holds it any more and its objects lie where this build's do (a gesture that changes a few figures of a dense frame writes
/// those, not the frame). The scene is the scene built whole. The older scene is kept only between builds that follow each other: let it go
/// with [`BuildMemory::rest`] once the frame stays on show.
pub fn build_remembering_shared(doc: &Document, frame: &Frame, memory: &mut BuildMemory) -> Arc<Scene> {
    memory.over = if memory.shared.len() >= 2 {
        let (scene, spliced) = memory.shared.remove(0);
        Arc::try_unwrap(scene).ok().map(|scene| (scene, spliced))
    } else {
        None
    };
    let scene = Arc::new(build_filtered(doc, frame, None, Measure::Shapes, true, Some(memory)));
    memory.over = None;
    if let Some(spliced) = memory.spliced.clone() {
        memory.shared.push((scene.clone(), spliced));
    }
    scene
}

/// Whether the object at `slot` has effects for an export to draw (`hasDrawableVfx`): what each of its items is marked with.
fn object_export_vfx(frame: &Frame, figures: &[Arc<Figure>], fig_of: &[u32], slot: usize) -> bool {
    frame.export_vfx.get(slot).copied().unwrap_or_else(|| {
        // Editor-composed frames already carry sampled clips in their typed
        // pose scopes; no timeline sampling is needed here.
        let object = &frame.objects[slot];
        let container = fig_of.get(slot).and_then(|&fi| figures.get(fi as usize)).is_some_and(|f| f.movieclip.is_some());
        object.vfx.as_ref().is_some_and(|pose| {
            if container { crate::vfx::active(pose.figure()).next().is_some() }
            else { pose.entries.iter().any(|(_, stack)| crate::vfx::active(stack).next().is_some()) }
        }) || frame.vfx.as_ref().and_then(|vfx| vfx.object(slot as u32)).is_some_and(|vfx| !vfx.figure.is_empty() || vfx.attached.is_some() || !vfx.segments.is_empty())
    })
}

/// Makes `over`, a scene an earlier build of this memory spliced (`spliced`), the scene of this build (`scene`, not spliced yet, its objects
/// `built`), writing in place the objects whose build is not the one `over` holds: `false`, with `over` unchanged, unless it can. It can when the
/// frame is spliced as `over` was (the draw order, the figures, the scene-level inputs), no object brings movieclip content, meshes, faces or
/// colour transitions, and every object built since holds as many items, measured primitives and points as the one it replaces: then every
/// other object's parts lie where they lay, and are what a splice would write there.
fn patch(over: &mut Scene, spliced: &Spliced, scene: &mut Scene, built: &[Option<Arc<Built>>], fig_of: &[u32], frame: &Frame) -> bool {
    let count = built.len();
    let plain_scene = over.owners.is_empty() && over.owner_scales.is_empty() && over.chains.is_empty() && over.clip_vfx.is_empty() && over.meshes.is_empty() && over.depths.is_empty() && over.box_orients.is_empty() && over.transitions.is_empty();
    let same_vfx = match (&over.vfx, &scene.vfx) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    };
    if !plain_scene || !same_vfx || spliced.draw_order != frame.draw_order || spliced.export_vfx != frame.export_vfx
        || over.objects.len() != count || over.spans.len() != count || over.built_in.len() != count || scene.built_in.len() != count
        || over.figure_of != fig_of || over.figures.len() != scene.figures.len() || !over.figures.iter().zip(&scene.figures).all(|(a, b)| Arc::ptr_eq(a, b))
    {
        return false;
    }
    let mut placed = vec![false; count];
    for &slot in &frame.draw_order {
        if let Some(flag) = placed.get_mut(slot as usize) {
            *flag = true;
        }
    }
    let changed: Vec<usize> = (0..count).filter(|&slot| over.built_in[slot] != scene.built_in[slot]).collect();
    let fits = changed.iter().all(|&slot| {
        let span = over.spans[slot];
        match built[slot].as_deref().filter(|_| placed[slot]) {
            None => SlotSpan { flags: 0, ..span } == SlotSpan::default(),
            Some(b) => b.figures.is_empty() && b.owners.is_empty() && b.owner_scales.is_empty() && b.chains.is_empty() && b.clip_vfx.is_empty() && b.meshes.is_empty() && b.depths.is_empty() && b.box_orients.is_empty() && b.transitions.is_empty()
                && b.items.len() == SlotSpan::len(span.items) && b.points.len() == SlotSpan::len(span.points)
                && match b.shares_measured(object_export_vfx(frame, &scene.figures, fig_of, slot)) {
                    true => span.flags & SPAN_MEASURED_ITEMS != 0,
                    false => span.flags & SPAN_MEASURED_ITEMS == 0 && b.measured().len() == SlotSpan::len(span.measured),
                },
        }
    });
    if !fits {
        return false;
    }
    for &slot in &changed {
        let span = over.spans[slot];
        let Some(b) = built[slot].as_deref().filter(|_| placed[slot]) else {
            over.objects[slot] = ObjectGeometry::default();
            continue;
        };
        // As the splice places them, over buffers that hold no movieclip content, meshes, faces or transitions: only points move.
        let base = span.points.0;
        over.points[span.points.0 as usize..span.points.1 as usize].copy_from_slice(&b.points);
        over.objects[slot].assign_from(&b.geometry, base);
        let export_vfx = object_export_vfx(frame, &scene.figures, fig_of, slot);
        let shared = b.shares_measured(export_vfx);
        if !shared {
            for (place, it) in over.measured[span.measured.0 as usize..span.measured.1 as usize].iter_mut().zip(b.measured()) {
                *place = *it;
                place.points = (it.points.0 + base, it.points.1 + base);
            }
        }
        for (place, it) in over.items[span.items.0 as usize..span.items.1 as usize].iter_mut().zip(&b.items) {
            *place = *it;
            place.export_vfx |= export_vfx;
            place.points = (it.points.0 + base, it.points.1 + base);
        }
        over.spans[slot].flags = SlotSpan::flags_of(&over.figures, &over.items[span.items.0 as usize..span.items.1 as usize]) | if shared { SPAN_MEASURED_ITEMS } else { 0 };
    }
    over.built_in = std::mem::take(&mut scene.built_in);
    over.warnings = std::mem::take(&mut scene.warnings);
    over.camera = scene.camera;
    over.background = scene.background;
    over.background_color = scene.background_color;
    true
}

/// Whether a build for no memory of a frame without joins is made one object at a time in draw order, in buffers it reuses (`build_core_checked`):
/// where objects are not built in parallel, as in the WebAssembly build, whose parallelism is whole frames on workers.
const STREAM: bool = cfg!(target_arch = "wasm32");

/// [`build`] (with `shapes`, [`build_shapes`] of every object) one object at a time in draw order, as the WebAssembly build makes it
/// ([`STREAM`]): for the tests that hold it to the build made in parallel.
#[doc(hidden)]
pub fn build_streamed(doc: &Document, frame: &Frame, shapes: bool) -> Scene {
    build_core_checked(doc, frame, None, if shapes { Measure::Shapes } else { Measure::Off }, true, None, None, &|| false, true).expect("an uncancelled build gives a scene")
}

/// Worker build carrying cancellation into nested clips.
pub fn build_cancellable(doc: &Document, frame: &Frame, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
    build_core_checked(doc, frame, None, Measure::Off, true, None, None, cancelled, STREAM)
}

/// What a scene a thread is done with leaves for the next one it builds ([`build_reusing`]): the buffers of its objects' joints,
/// lengths and segments and of its items, points and spans, emptied. A worker that builds frame after frame of a dense scene so
/// allocates nothing for them (a figure of a hundred segments needs four buffers of a kilobyte or more each, which the allocator
/// serves under the lock every thread shares). It holds no part of a document (no figure, effect, mesh or solution: those go with
/// the scene), only the room one scene's numbers took ([`SceneSpares::bytes`]); whoever keeps it bounds it and lets it go.
#[derive(Default)]
pub struct SceneSpares {
    objects: Vec<ObjectGeometry>,
    items: Vec<Item>,
    points: Vec<[f64; 2]>,
    spans: Vec<SlotSpan>,
}

impl SceneSpares {
    /// Takes the buffers of `scene`, which nothing reads any more; the rest of it is let go of.
    pub fn recycle(&mut self, scene: Scene) {
        let Scene { mut objects, mut items, mut points, mut spans, .. } = scene;
        for object in &mut objects {
            let ObjectGeometry { ends, starts, lengths, raw_segments, angles, boxes, .. } = std::mem::take(object);
            *object = ObjectGeometry { ends, starts, lengths, raw_segments, angles, boxes, ..Default::default() };
        }
        items.clear();
        points.clear();
        spans.clear();
        *self = SceneSpares { objects, items, points, spans };
    }

    /// The memory the spares hold: what the buffers have room for.
    pub fn bytes(&self) -> usize {
        fn room<T>(v: &Vec<T>) -> usize { v.capacity().saturating_mul(size_of::<T>()) }
        self.objects.iter().fold(room(&self.objects) + room(&self.items) + room(&self.points) + room(&self.spans), |bytes, o| {
            bytes.saturating_add(room(&o.ends)).saturating_add(room(&o.starts)).saturating_add(room(&o.lengths)).saturating_add(room(&o.raw_segments)).saturating_add(room(&o.angles))
        })
    }

    /// Whether there is nothing held.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.items.capacity() == 0 && self.points.capacity() == 0 && self.spans.capacity() == 0
    }
}

/// [`build`], in the buffers `spares` holds from a scene built before (on the same thread): the same scene, bit for bit, whatever the
/// spares held (`tests/build_throughput.rs`). Where a frame is built one object at a time ([`STREAM`]: the WebAssembly build, whose
/// workers build whole frames) each object is built in the buffers of the object of its slot in that scene; elsewhere the spares are
/// not read. Give the scene back with [`SceneSpares::recycle`] once it is drawn.
pub fn build_reusing(doc: &Document, frame: &Frame, spares: &mut SceneSpares) -> Scene {
    build_spared(doc, frame, spares, STREAM)
}

/// [`build_reusing`] one object at a time wherever it runs (`stream`), as the WebAssembly build makes it: for the tests that hold it to
/// the plain build.
#[doc(hidden)]
pub fn build_spared(doc: &Document, frame: &Frame, spares: &mut SceneSpares, stream: bool) -> Scene {
    build_core_spared(doc, frame, None, Measure::Off, true, None, None, &|| false, stream, Some(spares)).expect("an uncancelled build gives a scene")
}

/// Builds the scene for an evaluated frame.
pub fn build(doc: &Document, frame: &Frame) -> Scene {
    build_filtered(doc, frame, None, Measure::Off, true, None)
}

/// [`build`] with every figure's [`ObjectGeometry::extent`]: what a follow camera samples.
pub fn build_measured(doc: &Document, frame: &Frame) -> Scene {
    build_filtered(doc, frame, None, Measure::Follow, true, None)
}

/// [`build_only`] with [`Scene::measured`]: what the app's `boundsOf` reads of the objects in
/// `slots`, for [`crate::drawlist::app_bounds`].
pub fn build_only_measured(doc: &Document, frame: &Frame, slots: &[usize]) -> Scene {
    build_only_with(doc, frame, slots, true, Measure::Bounds)
}

/// [`build_only`] with what the interface reads of each object (`Scene::measured` holds every segment
/// and polygon, drawn or not; `ObjectGeometry::angles` and `ObjectGeometry::solution`), for the objects in
/// `slots` (and the ones they are joined to), or all of them.
pub fn build_shapes(doc: &Document, frame: &Frame, slots: Option<&[usize]>) -> Scene {
    match slots {
        Some(slots) => build_only_with(doc, frame, slots, true, Measure::Shapes),
        None => build_filtered(doc, frame, None, Measure::Shapes, true, None),
    }
}

/// [`build_shapes` of every object](build_shapes), keeping what it builds in `memory` and taking from it what a previous
/// build of this document's frame built the same way.
pub fn build_remembering(doc: &Document, frame: &Frame, memory: &mut BuildMemory) -> Scene {
    build_filtered(doc, frame, None, Measure::Shapes, true, Some(memory))
}

/// [`build`] for the objects in `slots` and the objects they are joined to, the others
/// left unresolved: what an editing call reads of one figure's geometry, without the
/// whole frame's.
pub fn build_only(doc: &Document, frame: &Frame, slots: &[usize]) -> Scene {
    build_only_with(doc, frame, slots, true, Measure::Off)
}

/// [`build_only`] for a shape query: ordinary 2D objects retain their joints,
/// scaled lengths and raw segment curves, but omit colors and render primitives.
/// Polygon constraints still participate in the unchanged IK solvers. Any needed
/// rig, spatial pose, movieclip, mesh, surface or Stick Nodes shape uses the full builder.
/// The returned scene is query geometry; callers must not render it.
pub fn build_only_for_shape(doc: &Document, frame: &Frame, slots: &[usize]) -> Scene {
    build_only_with(doc, frame, slots, false, Measure::Off)
}

fn build_only_with(doc: &Document, frame: &Frame, slots: &[usize], render_output: bool, measure: Measure) -> Scene {
    let count = frame.objects.len();
    let mut needed = vec![false; count];
    for &slot in slots {
        let mut at = Some(slot);
        while let Some(i) = at.filter(|&i| i < count && !needed[i]) {
            needed[i] = true;
            at = frame.objects[i].join.map(|j| j.slot as usize);
        }
    }
    build_filtered(doc, frame, Some(&needed), measure, render_output, None)
}

fn build_filtered(doc: &Document, frame: &Frame, needed: Option<&[bool]>, measure: Measure, render_output: bool, memory: Option<&mut BuildMemory>) -> Scene {
    build_core(doc, frame, needed, measure, render_output, memory, None).expect("a build without a previous scene gives a scene")
}

fn build_core(doc: &Document, frame: &Frame, needed: Option<&[bool]>, measure: Measure, render_output: bool, memory: Option<&mut BuildMemory>, same_as: Option<&Scene>) -> Option<Scene> {
    build_core_checked(doc, frame, needed, measure, render_output, memory, same_as, &|| false, STREAM)
}

/// Query geometry with checkpoints in every parallel object and join level.
pub fn build_shapes_cancellable(doc: &Document, frame: &Frame, slots: Option<&[usize]>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
    let needed = slots.map(|slots| {
        let mut needed = vec![false; frame.objects.len()];
        for &slot in slots {
            let mut at = Some(slot);
            while let Some(i) = at.filter(|&i| i < needed.len() && !needed[i]) { needed[i] = true; at = frame.objects[i].join.map(|j| j.slot as usize); }
        }
        needed
    });
    build_core_checked(doc, frame, needed.as_deref(), Measure::Shapes, true, None, None, cancelled, STREAM)
}

/// Query geometry with checkpoints in every parallel object and join level.
pub fn build_only_measured_cancellable(doc: &Document, frame: &Frame, slots: &[usize], cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Scene> {
    if cancelled() { return None; }
    let mut needed = vec![false; frame.objects.len()];
    for &slot in slots {
        let mut at = Some(slot);
        while let Some(i) = at.filter(|&i| i < needed.len() && !needed[i]) {
            if cancelled() { return None; }
            needed[i] = true;
            at = frame.objects[i].join.map(|j| j.slot as usize);
        }
    }
    build_core_checked(doc, frame, Some(&needed), Measure::Bounds, true, None, None, cancelled, STREAM)
}

fn build_core_checked(doc: &Document, frame: &Frame, needed: Option<&[bool]>, measure: Measure, render_output: bool, memory: Option<&mut BuildMemory>, same_as: Option<&Scene>, cancelled: &(dyn Fn() -> bool + Sync), stream: bool) -> Option<Scene> {
    build_core_spared(doc, frame, needed, measure, render_output, memory, same_as, cancelled, stream, None)
}

#[allow(clippy::too_many_arguments)]
fn build_core_spared(doc: &Document, frame: &Frame, needed: Option<&[bool]>, measure: Measure, render_output: bool, mut memory: Option<&mut BuildMemory>, same_as: Option<&Scene>, cancelled: &(dyn Fn() -> bool + Sync), stream: bool, lend: Option<&mut SceneSpares>) -> Option<Scene> {
    let count = frame.objects.len();
    if let Some(memory) = memory.as_deref_mut() {
        memory.begin(count, measure, doc.version);
    }
    let mut scene = Scene {
        objects: vec![ObjectGeometry::default(); count],
        camera: frame.camera,
        background: (frame.background, frame.background_b, frame.background_mix),
        background_color: frame.background_color,
        vfx: frame.vfx.clone(),
        ..Default::default()
    };
    // Figure table for items (styled instances resolve to their own figure).
    let mut figure_slot = std::collections::HashMap::new();
    let mut fig_of = vec![u32::MAX; count];
    for (i, o) in frame.objects.iter().enumerate() {
        if cancelled() { return None; }
        let fig = match &o.figure_override {
            Some(f) => Some(f),
            None => doc.figure(o.figure),
        };
        if let Some(fig) = fig {
            let len = scene.figures.len() as u32;
            let s = *figure_slot.entry(Arc::as_ptr(fig) as usize).or_insert_with(|| {
                scene.figures.push(fig.clone());
                len
            });
            fig_of[i] = s;
        }
    }
    // The full path keeps all output needed by complex shape callers and their
    // ancestors. Inspect the already-resolved figure/pose, including style and
    // Stick Nodes overrides; never infer eligibility from the stored definition.
    let render_output = render_output || frame.objects.iter().enumerate().any(|(i, object)| {
        if needed.is_some_and(|needed| !needed[i]) {
            return false;
        }
        let Some(figure) = scene.figures.get(fig_of[i] as usize) else {
            // Preserve the full builder's existing missing-figure behavior.
            return true;
        };
        figure.plan.rig.is_some() || figure.plan.spatial || object.spatial.is_some()
            || figure.movieclip.is_some() || figure.mesh.is_some()
            || figure.polyfills.iter().any(|polygon| polygon.surface.is_some())
            || figure.segments.iter().any(|segment| crate::sticknodes::shape_for(segment, object).is_some())
    });
    let (level, order) = if frame.objects.iter().any(|o| o.join.is_some()) {
        let mut level = vec![u32::MAX; count];
        let mut order: Vec<Vec<usize>> = Vec::new();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
        let mut current: Vec<usize> = Vec::new();
        for (i, o) in frame.objects.iter().enumerate() {
            if cancelled() { return None; }
            match o.join {
                Some(j) if (j.slot as usize) < count => children[j.slot as usize].push(i),
                _ => current.push(i),
            }
        }
        let mut depth = 0;
        while !current.is_empty() {
            let mut next = Vec::new();
            for &i in &current {
                level[i] = depth;
                next.extend(children[i].iter().copied());
            }
            order.push(std::mem::take(&mut current));
            current = next;
            depth += 1;
            if depth as usize > count {
                break;
            }
        }
        (level, order)
    } else {
        (vec![0u32; count], if count == 0 { Vec::new() } else { vec![(0..count).collect()] })
    };
    // IK across joined figures solves once per assembly, before its objects build (`solveJoinedIK`).
    let joined_ik = crate::ik::joined::solve(frame, &|slot| fig_of.get(slot).filter(|&&s| s != u32::MAX).map(|&s| &scene.figures[s as usize]));
    let mut built: Vec<Option<Arc<Built>>> = (0..count).map(|_| None).collect();
    // An object whose node of the typed frame is not the one the build the memory kept was made from is built again: the buffers of
    // that build, which nothing else holds, hold the new one (a seek builds every figure again without allocating for any).
    let spares: Vec<std::sync::Mutex<Option<Built>>> = match memory.as_deref_mut() {
        Some(memory) => (0..count).map(|slot| {
            let stale = memory.slots[slot].as_ref().is_some_and(|kept| kept.object.as_ptr() != Arc::as_ptr(&frame.objects[slot]));
            std::sync::Mutex::new(stale.then(|| memory.slots[slot].take()).flatten().and_then(|kept| Arc::try_unwrap(kept.built).ok()))
        }).collect(),
        None => Vec::new(),
    };
    if let Some(memory) = memory.as_deref_mut() {
        memory.recycled += spares.iter().filter(|spare| spare.try_lock().is_ok_and(|spare| spare.is_some())).count() as u64;
    }
    // What the last build of this document kept of each object, and what this one builds anew.
    let previous = memory.as_deref().map(|memory| &memory.slots[..]);
    let mut anew: Vec<(usize, Kept)> = Vec::new();
    let resolve_root = |i: usize, built: &[Option<Arc<Built>>]| -> Option<[f64; 2]> {
        let o = &frame.objects[i];
        let mut root = [o.root[0], o.root[1]];
        if let Some(j) = o.join {
            let parent = built.get(j.slot as usize)?.as_ref()?;
            let pfig = doc.figure(frame.objects[j.slot as usize].figure)?;
            if let Some(p) = parent.geometry.joint(pfig, j.handle) {
                root = p;
            }
        }
        Some(root)
    };
    // Builds object `i` over the objects of the levels before its own (`built`), in the buffers of `spare` where it has one.
    let make_with = |i: usize, built: &[Option<Arc<Built>>], figures: &[Arc<Figure>], spare: Option<Built>| -> Option<(usize, Arc<Built>, Option<Kept>)> {
        if cancelled() { return None; }
        let fig = figures.get(*fig_of.get(i)? as usize)?;
        let root = resolve_root(i, built).unwrap_or(frame.objects[i].root);
        if let Some(clip) = &fig.movieclip {
            // An attached mesh, or drawings a bone turns, read the bone the instance is
            // joined to from its parent's geometry.
            let parent = frame.objects[i].join.filter(|_| clip.meshes.is_some() || clip.drawing_rotation.is_some()).and_then(|j| {
                let geometry = &built.get(j.slot as usize)?.as_ref()?.geometry;
                let figure = figures.get(*fig_of.get(j.slot as usize)? as usize)?;
                Some(JoinedParent { object: &frame.objects[j.slot as usize], figure, geometry })
            });
            // What an instance reads of its parent's geometry is not part of what a kept build is checked against.
            let remembered = previous.filter(|_| parent.is_none());
            if let Some(kept) = reuse(remembered, i, &frame.objects[i], fig, fig_of[i], root, None, None) {
                return Some((i, kept, None));
            }
            let built = if let Some(meshes) = &clip.meshes {
                build_clip_mesh(frame, i, fig_of[i], fig, clip, meshes, root, parent, measure, cancelled)?
            } else {
                build_clip(frame, i, fig, clip, root, parent, cancelled)?
            };
            let built = Arc::new(built);
            // Kept whether or not it can be reused, so that the build is numbered: what reads the scene learns the instance changed.
            return Some((i, built.clone(), previous.map(|_| Kept::new(&frame.objects[i], fig, fig_of[i], root, None, None, built))));
        }
        // A box figure that inherits takes the orientation of the box part it is joined to, as its holder's build placed it.
        let held = fig.box_figure.as_deref().filter(|boxes| boxes.inherit).and(frame.objects[i].join).and_then(|j| {
            let geometry = &built.get(j.slot as usize)?.as_ref()?.geometry;
            let holder = figures.get(*fig_of.get(j.slot as usize)? as usize)?;
            let index = *holder.plan.index_of.get(&j.handle)? as usize;
            Some(geometry.boxes.get(*holder.box_figure.as_deref()?.position.get(index)? as usize)?.orientation)
        });
        // IK: a pinned object draws its derived pose, from its assembly or solved on its own (`evaluateIKPose`), a box figure's parts
        // placed as they are drawn here.
        let local;
        let ik = match joined_ik.get(&i) {
            Some(solution) => Some(solution),
            None => {
                local = crate::ik::solve_local(fig, &frame.objects[i], root, held.as_ref());
                local.as_ref()
            }
        };
        if let Some(kept) = reuse(previous, i, &frame.objects[i], fig, fig_of[i], root, ik, held.as_ref()) {
            return Some((i, kept, None));
        }
        let built = Arc::new(build_object(doc, doc.version, frame, i, fig_of[i], fig, root, ik, held.as_ref(), measure, render_output, cancelled, spare));
        Some((i, built.clone(), previous.map(|_| Kept::new(&frame.objects[i], fig, fig_of[i], root, ik.cloned(), held, built))))
    };
    // A frame without joins built for no memory and not in parallel is built and spliced one object at a time, in draw order: each object
    // is built in the buffers the one before it was built in, once its parts are in the scene.
    let streamed = stream && memory.is_none() && needed.is_none() && order.len() <= 1;
    if !streamed {
        // Publication still follows draw order.
        for slots in order.iter().map(Vec::as_slice) {
            if cancelled() { return None; }
            let filtered: Vec<usize>;
            let slots = match needed {
                Some(needed) => {
                    filtered = slots.iter().copied().filter(|&i| needed[i]).collect();
                    &filtered
                }
                _ => slots,
            };
            let make = |&i: &usize| make_with(i, &built, &scene.figures, spares.get(i).and_then(|spare| spare.try_lock().ok().and_then(|mut spare| spare.take())));
            let results: Vec<(usize, Arc<Built>, Option<Kept>)> = crate::par::map(slots, 32, make).into_iter().flatten().collect();
            if cancelled() { return None; }
            for (i, b, fresh) in results {
                built[i] = Some(b);
                if let Some(fresh) = fresh {
                    anew.push((i, fresh));
                }
            }
        }
    }
    drop(spares);
    for (i, l) in level.iter().enumerate() {
        if *l == u32::MAX {
            scene.warnings.push(format!("Cyclic join or unresolved target at object {i}"));
        }
    }
    if streamed {
        // A scene built before on this thread lends its buffers (`build_reusing`): the scene's own, and to each object those of the object
        // of its slot there. A buffer is refilled before it is read, so what it held changes nothing.
        let SceneSpares { objects: mut lent, items, points, mut spans } = lend.map(std::mem::take).unwrap_or_default();
        spans.clear();
        spans.resize(count, SlotSpan::default());
        scene.spans = spans;
        scene.items = items;
        scene.points = points;
        // Room for what the figures drawn usually make: a segment or a polygon an item (Stick Nodes shapes and movieclips make more).
        let estimate: usize = frame.draw_order.iter().filter_map(|&slot| scene.figures.get(*fig_of.get(slot as usize)? as usize)).map(|fig| fig.segments.len() + fig.polyfills.len()).sum();
        scene.items.reserve(estimate);
        let mut placed = vec![false; count];
        let mut scratch: Option<Built> = None;
        for &slot in &frame.draw_order {
            if cancelled() { return None; }
            let slot = slot as usize;
            // As the levels would: an object is built once, if a level holds it (not one in a cycle of joins).
            if level.get(slot).copied() != Some(0) || std::mem::replace(&mut placed[slot], true) {
                continue;
            }
            let mut spare = scratch.take();
            if let Some(geometry) = lent.get_mut(slot).map(std::mem::take) {
                spare.get_or_insert_with(|| Built::new(ObjectGeometry::default())).geometry = geometry;
            }
            let Some((_, b, _)) = make_with(slot, &built, &scene.figures, spare) else { continue };
            if cancelled() { return None; }
            let export_vfx = object_export_vfx(frame, &scene.figures, &fig_of, slot);
            let mut b = Arc::try_unwrap(b).ok().expect("a build for no memory is held by nothing else");
            let geometry = std::mem::take(&mut b.geometry);
            splice_object(&mut scene, &mut figure_slot, slot, &b, geometry, export_vfx);
            scratch = Some(b);
        }
    } else {
        if let Some(memory) = memory.as_deref_mut() {
            let nothing_new = anew.is_empty();
            memory.finish(&built, anew);
            scene.built_in = (0..count).map(|slot| memory.built_in(slot)).collect();
            if nothing_new && same_as.is_some_and(|previous| memory.spliced_as(previous, &scene, &fig_of, frame)) {
                return None;
            }
            // A scene of an earlier build that nothing else holds any more is this one where its objects lie as this build's do: the objects built
            // since it are written in their places, and the rest of it is not copied.
            if let Some((mut over, spliced)) = memory.over.take()
                && patch(&mut over, &spliced, &mut scene, &built, &fig_of, frame)
            {
                over.stamp = Stamp(STAMPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
                over.account_buffers();
                memory.spliced = Some(Spliced { stamp: over.stamp.get(), draw_order: frame.draw_order.clone(), export_vfx: frame.export_vfx.clone() });
                memory.written_over += 1;
                return Some(over);
            }
        }
        // Splice in draw order.
        scene.spans = vec![SlotSpan::default(); count];
        let total_items: usize = built.iter().flatten().map(|b| b.items.len()).sum();
        let total_points: usize = built.iter().flatten().map(|b| b.points.len()).sum();
        let total_measured: usize = built.iter().flatten().filter(|b| !b.shares_measured(false)).map(|b| b.measured().len()).sum();
        scene.items.reserve(total_items);
        scene.measured.reserve(total_measured);
        scene.points.reserve(total_points);
        for &slot in &frame.draw_order {
            if cancelled() { return None; }
            let Some(b) = built.get_mut(slot as usize).and_then(Option::take) else { continue };
            let export_vfx = object_export_vfx(frame, &scene.figures, &fig_of, slot as usize);
            // A build the memory also holds is read in place, and only the parts the scene owns are copied; one that nothing else holds gives
            // the scene its geometry.
            let mut b = Arc::try_unwrap(b);
            let geometry = match &mut b {
                Ok(b) => std::mem::take(&mut b.geometry),
                Err(b) => b.geometry.clone(),
            };
            let b: &Built = match &b {
                Ok(b) => b,
                Err(b) => b,
            };
            splice_object(&mut scene, &mut figure_slot, slot as usize, b, geometry, export_vfx);
        }
    }
    scene.figure_of = fig_of;
    scene.spanned_lengths = (scene.items.len(), scene.measured.len());
    scene.stamp = Stamp(STAMPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1);
    scene.account_buffers();
    if let Some(memory) = memory {
        memory.spliced = Some(Spliced { stamp: scene.stamp.get(), draw_order: frame.draw_order.clone(), export_vfx: frame.export_vfx.clone() });
    }
    Some(scene)
}

/// Appends the build `b` of the object at `slot` to `scene`, after the objects before it in draw order: its parts copied whole, then the
/// numbers in them that are offsets into the scene's buffers moved, with `geometry` (the build's, its raw segments' points moved here) as the
/// object's. `figure_slot` is the scene's figure table by figure; `export_vfx`, whether the object has effects for an export to draw.
fn splice_object(scene: &mut Scene, figure_slot: &mut std::collections::HashMap<usize, u32>, slot: usize, b: &Built, mut geometry: ObjectGeometry, export_vfx: bool) {
    let starts = (scene.items.len() as u32, scene.measured.len() as u32, scene.points.len() as u32);
    let base = scene.points.len() as u32;
    scene.points.extend_from_slice(&b.points);
    if base != 0 {
        for raw in &mut geometry.raw_segments {
            raw.points = (raw.points.0 + base, raw.points.1 + base);
        }
    }
    // Movieclip content brings its own figures, owners and chains.
    let figure_map: Vec<u32> = if b.figures.is_empty() {
        Vec::new()
    } else {
        b.figures
            .iter()
            .map(|f| {
                let key = Arc::as_ptr(f) as usize;
                let len = scene.figures.len() as u32;
                *figure_slot.entry(key).or_insert_with(|| {
                    scene.figures.push(f.clone());
                    len
                })
            })
            .collect()
    };
    let owner_base = scene.owners.len() as u32;
    scene.owners.extend_from_slice(&b.owners);
    scene.owner_scales.extend_from_slice(&b.owner_scales);
    scene.clip_vfx.extend_from_slice(&b.clip_vfx);
    let chain_base = scene.chains.len() as u32;
    for c in &b.chains {
        scene.chains.push(c.iter().map(|&(o, p)| (o + owner_base, p)).collect());
    }
    let mesh_base = scene.meshes.len() as u32;
    scene.meshes.extend_from_slice(&b.meshes);
    let depth_base = scene.depths.len() as u32;
    scene.depths.extend_from_slice(&b.depths);
    let orient_base = scene.box_orients.len() as u32;
    scene.box_orients.extend_from_slice(&b.box_orients);
    let transition_base = scene.transitions.len() as u32;
    scene.transitions.extend_from_slice(&b.transitions);
    // Copied whole, then the numbers that are offsets into the scene's buffers are moved.
    // An object whose items are its measured primitives keeps none of them in `measured` (`SPAN_MEASURED_ITEMS`).
    let shared = b.shares_measured(export_vfx);
    let first = scene.measured.len();
    if !shared {
        scene.measured.extend_from_slice(b.measured());
        if base != 0 || depth_base != 0 || mesh_base != 0 || orient_base != 0 {
            for it in &mut scene.measured[first..] {
                it.points = (it.points.0 + base, it.points.1 + base);
                it.depth = (it.depth.0 + depth_base, it.depth.1 + depth_base);
                if it.mesh != NO_MESH {
                    it.mesh += mesh_base;
                }
                if it.flags & ITEM_BOX != 0 && it.faces.0 != OWN_GEOMETRY {
                    it.faces.0 += orient_base;
                }
            }
        }
    }
    let first = scene.items.len();
    scene.items.extend_from_slice(&b.items);
    if export_vfx || base != 0 || depth_base != 0 || orient_base != 0 || mesh_base != 0 || !figure_map.is_empty() || chain_base != 0 || transition_base != 0 {
        for it in &mut scene.items[first..] {
            it.export_vfx |= export_vfx;
            it.points = (it.points.0 + base, it.points.1 + base);
            it.depth = (it.depth.0 + depth_base, it.depth.1 + depth_base);
            if it.mesh != NO_MESH {
                it.mesh += mesh_base;
            }
            if it.flags & ITEM_BOX != 0 && it.faces.0 != OWN_GEOMETRY {
                it.faces.0 += orient_base;
            }
            if !figure_map.is_empty() {
                it.figure = figure_map[it.figure as usize];
            }
            if it.chain != NO_CHAIN {
                it.chain += chain_base;
            }
            if it.transition != NO_TRANSITION {
                it.transition += transition_base;
            }
        }
    }
    scene.objects[slot] = geometry;
    let fast_plain_flags = b.figures.is_empty() && b.meshes.is_empty() && b.depths.is_empty()
        && scene.items.get(starts.0 as usize).and_then(|it| scene.figures.get(it.figure as usize)).is_some_and(|fig| fig.plan.direct_segments && fig.polyfills.is_empty() && fig.mesh.is_none());
    let base_flags = if fast_plain_flags {
        if export_vfx && !b.items.is_empty() { SPAN_EXPORT_VFX } else { 0 }
    } else {
        SlotSpan::flags_of(&scene.figures, &scene.items[starts.0 as usize..])
    };
    let flags = base_flags | if shared { SPAN_MEASURED_ITEMS } else { 0 };
    if let Some(span) = scene.spans.get_mut(slot) {
        *span = SlotSpan { items: (starts.0, scene.items.len() as u32), measured: (starts.1, scene.measured.len() as u32), points: (starts.2, scene.points.len() as u32), flags };
    }
}
