//! Box parts in a solve (docs/engine/boxes.md, Evaluation: "Where a part starts", "A swing", "The joint"; docs/engine/rigs-ik.md).
//!
//! A part of a box figure does not start at its parent's end, and its segment's stored length is not drawn: it starts where its
//! pivot falls under the part it hangs from (moved by its offset), and its joint is its handle, `Rest::handle` from its start along
//! its stored angle, a length that depends on the view. [`Boxes`] holds what a pose fixes of each part of a skeleton for a solve
//! (its orientation, rest direction and offset: none of them changes with an angle), so that the solver places a part with
//! [`crate::boxes::place`], exactly as the geometry draws it, and solves a chain along the links its parts really have
//! ([`Boxes::links`]). A skeleton without box figures has none and is solved exactly as before.
//!
//! A part is rigid, so a pinned chain of parts reaches its pin by moving as a whole as well as by turning: what the chain's angles
//! cannot reach is taken by a **slide** of its first part along the line from where it hangs toward the pin (docs/engine/boxes.md,
//! "Inverse kinematics"), up into what it hangs from as far as it must, out of it no further than its controller's Reach
//! ([`Controller::reach`](super::Controller::reach), a share of the part's length). The solve works a slide out on every frame, as it
//! works out an angle, and adds it to the part's offset ([`super::Solution::slides`]); a pose stores none until a pin is released.

use std::sync::Arc;

use crate::boxes::{self, BoxFigure, Orientation, Part, Picture, Placed, Rest};
use crate::doc::{Figure, Object};

/// The Reach of a controller that stores none (`_stykIK[handle].reach`): how far the first part of a chain of box parts may slide
/// out of what it hangs from to reach its pin, as a share of that part's length (its link in the solve). A quarter keeps a walk's
/// and a jump's feet planted without the legs visibly leaving the body.
pub const DEFAULT_REACH: f64 = 0.25;
/// The largest Reach a controller holds: a part pulled out by its whole length. A stored value outside 0 to this reads as the
/// default; `setNodeIK` refuses one.
pub const MAX_REACH: f64 = 1.0;

/// The Reach a controller's stored `reach` gives ([`DEFAULT_REACH`] for none, or for anything but a number from 0 to
/// [`MAX_REACH`]): what the solve uses and the inspector shows.
pub fn reach(stored: Option<f64>) -> f64 {
    stored.filter(|reach| (0.0..=MAX_REACH).contains(reach)).unwrap_or(DEFAULT_REACH)
}

/// What a solve reads of one part.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bone<'a> {
    pub part: &'a Part,
    /// Its figure's root ([`Boxes::roots`]).
    pub root: usize,
    /// The skeleton index of the part it hangs from; `None` for one that hangs from its figure's root.
    pub above: Option<usize>,
    pub orientation: Orientation,
    pub rest: Rest,
    pub offset: [f64; 2],
    /// Scene units a texel (the figure's unit times the pose's scale).
    pub k: f64,
    pub mirror: bool,
}

/// A box figure's root in a skeleton: its root picture (drawn at the joint it hangs from) and that joint's id (0: the root of the
/// skeleton).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Root {
    pub picture: Picture,
    pub joint: u32,
}

/// The box parts of a skeleton as one pose shows them, by skeleton index.
#[derive(Clone, Debug, Default)]
pub struct Boxes<'a> {
    parts: Vec<Option<Bone<'a>>>,
    roots: Vec<Root>,
}

/// How a chain with box parts moves in a solve ([`Boxes::links`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Links {
    /// Where the chain starts: its first element's start as drawn.
    pub base: [f64; 2],
    /// Per element, the link that turns with its angle about its start: to where the next element hangs from it, or for the last
    /// to its joint.
    pub links: Vec<[f64; 2]>,
    /// What no angle of the chain turns, added up: each later element's offset, or where a figure held at an element's joint
    /// starts from that joint. The solver takes it off the target.
    pub shift: [f64; 2],
}

impl<'a> Boxes<'a> {
    /// The parts of one figure in its own skeleton (segment `i` is skeleton index `i`) as `object` poses them, its root inheriting
    /// `held` when it inherits one ([`crate::boxes::root_of`]). `None` for a figure that is not a box figure.
    pub fn of(figure: &'a Figure, object: &Object, held: Option<&Orientation>) -> Option<Boxes<'a>> {
        figure.box_figure.as_ref()?;
        let mut boxes = Boxes { parts: vec![None; figure.segments.len()], roots: Vec::new() };
        boxes.add(figure, object, held, 0, 0);
        Some(boxes)
    }

    /// Adds the parts of `figure` whose segment `i` is skeleton index `first + i`, its root hanging from skeleton joint `joint`.
    /// A figure that is not a box figure adds nothing.
    pub(crate) fn add(&mut self, figure: &'a Figure, object: &Object, held: Option<&Orientation>, first: usize, joint: u32) {
        let Some(figure_boxes) = figure.box_figure.as_deref() else { return };
        if self.parts.len() < first + figure.segments.len() {
            self.parts.resize(first + figure.segments.len(), None);
        }
        let pose = object.box_pose.as_deref();
        let (k, mirror) = (figure_boxes.unit * object.scale, object.image_text_flags);
        let root = self.roots.len();
        self.roots.push(Root { picture: Picture::root(&boxes::root_of(figure_boxes, pose, held), [0.0; 2], k, mirror), joint });
        let parts = &mut self.parts;
        boxes::walk(figure_boxes, &figure.segments, pose, held, |position, _, _, orientation| {
            let index = figure_boxes.order[position] as usize;
            let segment = &figure.segments[index];
            let Some(part) = segment.box_part.as_deref() else { return };
            let above = figure_boxes.parent.get(position).filter(|&&parent| parent != u32::MAX).map(|&parent| first + figure_boxes.order[parent as usize] as usize);
            let rest = boxes::rest(part, &orientation.seen(), k, mirror);
            let offset = pose.map_or([0.0; 2], |pose| pose.part(segment.id).offset);
            parts[first + index] = Some(Bone { part, root, above, orientation: *orientation, rest, offset, k, mirror });
        });
    }

    /// Whether skeleton index `i` is a part.
    pub fn is_part(&self, i: usize) -> bool {
        self.parts.get(i).is_some_and(Option::is_some)
    }

    pub(crate) fn bone(&self, i: usize) -> Option<&Bone<'a>> {
        self.parts.get(i)?.as_ref()
    }

    /// The skeleton joint the root of part `i`'s figure hangs from.
    pub(crate) fn root_joint(&self, i: usize) -> Option<u32> {
        Some(self.roots[self.bone(i)?.root].joint)
    }

    /// Where part `i` is drawn at `angle`, slid by `slide` (texels, added to its offset: [`slid`]): from the picture of the part it
    /// hangs from (`placed`, by skeleton index), or from its figure's root drawn at `joint` (where the joint it hangs from is). `None`
    /// for an index that is not a part.
    pub(crate) fn place(&self, i: usize, angle: f64, slide: [f64; 2], placed: &[Placed], joint: [f64; 2]) -> Option<Placed> {
        let bone = self.bone(i)?;
        let root = Picture { start: joint, ..self.roots[bone.root].picture };
        let above = match bone.above {
            Some(above) => placed.get(above).map_or(root, |p| p.picture),
            None => root,
        };
        Some(boxes::place(&above, &root, bone.part, &bone.orientation, &bone.rest, slid(bone.offset, slide), angle, bone.k, bone.mirror))
    }

    /// A move of part `i` in the scene (`by`, scene units) as texels of its figure's own frame, the units of its offset: what a slide
    /// the solver works out in the scene adds to the offset ([`Picture::unshift`] of its figure's root picture). `None` for an index
    /// that is not a part, or a figure drawn at no size.
    pub(crate) fn texels(&self, i: usize, by: [f64; 2]) -> Option<[f64; 2]> {
        self.roots[self.bone(i)?.root].picture.unshift(by)
    }

    /// How the chain `chain` (skeleton indices, base first) moves, from where its elements are drawn now: `placed` by skeleton index
    /// for the parts, `start` and `end` of every element (a segment that is not a part starts where its parent ends). A part's link
    /// to a part hanging from it is the pivot of that part as its picture places it: a rigid arm of the part, which turns with its
    /// angle and keeps its length; a part's link to anything else, and the last part's, is its handle along its angle (`angles`, by
    /// skeleton index). A segment that is not a part links its start to its end, as a stick figure's does.
    pub fn links(&self, chain: &[usize], angles: &[f64], placed: &[Placed], start: &dyn Fn(usize) -> [f64; 2], end: &dyn Fn(usize) -> [f64; 2]) -> Links {
        let mut links = Vec::with_capacity(chain.len());
        let mut shift = [0.0; 2];
        for (j, &i) in chain.iter().enumerate() {
            let next = chain.get(j + 1).copied();
            let from = start(i);
            let link = match (self.bone(i), next.and_then(|n| self.bone(n))) {
                (Some(_), Some(bone)) if bone.above == Some(i) => {
                    let picture = &placed[i].picture;
                    let pivot = picture.view(bone.part.pivot);
                    picture.shift([pivot[0], pivot[1]])
                }
                (Some(bone), _) => [bone.rest.handle * styk_math::cos(angles[i]), bone.rest.handle * styk_math::sin(angles[i])],
                (None, _) => {
                    let to = end(i);
                    [to[0] - from[0], to[1] - from[1]]
                }
            };
            if let Some(n) = next {
                // What the link does not reach of where the next element starts: its offset, or where it starts from a joint.
                let (reached, next) = ([from[0] + link[0], from[1] + link[1]], start(n));
                shift = [shift[0] + next[0] - reached[0], shift[1] + next[1] - reached[1]];
            }
            links.push(link);
        }
        Links { base: chain.first().map_or([0.0; 2], |&i| start(i)), links, shift }
    }
}

/// A part's offset with a solve's slide added ([`super::Solution::slides`]): the offset itself, untouched, without one (a part that
/// is not moved is placed with nothing added to it), else their sum. The geometry and the solver place a part with it alike, so a
/// pinned end is drawn exactly where the solver put it.
pub fn slid(offset: [f64; 2], slide: [f64; 2]) -> [f64; 2] {
    if slide == [0.0; 2] { offset } else { [offset[0] + slide[0], offset[1] + slide[1]] }
}

/// A gap smaller than this (scene units) between a solved end and its pin is the solver's rounding, not a slide.
const NO_SLIDE: f64 = 1e-9;

/// The slide (scene units) that takes a pinned chain of box parts the rest of the way to its pin: from `end`, where its solved
/// angles put its end, to `target`. Toward `base` (where the chain hangs) it has no limit, a limb pushed up into what it hangs from;
/// away from it, out of what it hangs from, it is at most `limit` long, the end then stopping short on the same line. `None` when
/// the end is on the target, or the gap is outward and nothing may come out.
pub(crate) fn slide(base: [f64; 2], end: [f64; 2], target: [f64; 2], limit: f64) -> Option<[f64; 2]> {
    let gap = [target[0] - end[0], target[1] - end[1]];
    let length = super::hypot(gap[0], gap[1]);
    if !(length > NO_SLIDE) {
        return None;
    }
    let outward = gap[0] * (target[0] - base[0]) + gap[1] * (target[1] - base[1]) > 0.0;
    if outward && length > limit {
        let share = limit / length;
        return (share > 0.0).then_some([gap[0] * share, gap[1] * share]);
    }
    Some(gap)
}

/// Whether a part drawn from `start` to `end` was slid in by `by` (its slide as the scene draws it): toward where it hangs, against
/// the way its bone points.
pub(crate) fn slides_in(by: [f64; 2], start: [f64; 2], end: [f64; 2]) -> bool {
    by[0] * (end[0] - start[0]) + by[1] * (end[1] - start[1]) < 0.0
}

/// What the part at `position` of a box figure's order slides up into: the part it hangs from, or for a part that hangs from the
/// figure's root, the first part hanging from the root that carries others (the trunk: the body a leg of an upright figure goes up
/// into, whether the figure stands at its hips or between its feet). `None` when there is none.
pub(crate) fn slid_into(figure: &BoxFigure, position: usize) -> Option<usize> {
    match figure.parent.get(position) {
        Some(&parent) if parent != u32::MAX => Some(parent as usize),
        _ => (0..figure.order.len()).find(|&trunk| trunk != position && figure.parent[trunk] == u32::MAX && figure.parent.contains(&(trunk as u32))),
    }
}

/// How far behind the part it slid into a slid-in part is ordered (texels of depth): enough to sort behind it, too little to pass
/// any other part.
const BEHIND: f64 = 1e-6;

/// Parts a pinned limb slid up into what they hang from (`slid_in`, positions in the figure's order) disappear into it, as a leg
/// goes up into the body in a crouch: each is ordered just behind that part when it was nearer (its centre depth, which orders the
/// parts and picking reads, docs/engine/boxes.md "The order of the parts"), so a limb nearer the viewer than the body is not drawn
/// over it, and stays in front of a limb farther than it. A part slid out, or not slid, keeps its order.
pub(crate) fn behind_what_they_slid_into(figure: &BoxFigure, boxes: &mut [boxes::PartGeometry], slid_in: &[usize]) {
    for &position in slid_in {
        let Some(behind) = slid_into(figure, position).and_then(|into| boxes.get(into)).map(|into| into.centre_depth - BEHIND) else { continue };
        if let Some(part) = boxes.get_mut(position).filter(|part| part.centre_depth > behind) {
            part.centre_depth = behind;
        }
    }
}

/// The orientation the figure in `slot` inherits from the part of a box figure it is joined to (docs/engine/boxes.md, Joins:
/// "Inherited orientation"), with what that figure inherits in turn, as the geometry gives it (`boxes::locate`, which the geometry's
/// own orientations are held equal to). `None` for a figure that does not inherit or is not held by a part.
pub fn held<'a>(objects: &[Arc<Object>], slot: usize, figure_of: &dyn Fn(usize) -> Option<&'a Arc<Figure>>) -> Option<Orientation> {
    held_at(objects, slot, figure_of, 0)
}

/// How long a chain of figures holding one another is followed (as the evaluation's tween follows it).
const MAX_HOLD_DEPTH: usize = 64;

fn held_at<'a>(objects: &[Arc<Object>], slot: usize, figure_of: &dyn Fn(usize) -> Option<&'a Arc<Figure>>, depth: usize) -> Option<Orientation> {
    let object = objects.get(slot)?;
    if depth > MAX_HOLD_DEPTH || !figure_of(slot)?.box_figure.as_deref()?.inherit {
        return None;
    }
    let join = object.join?;
    let holder_slot = join.slot as usize;
    let holder = objects.get(holder_slot).filter(|holder| holder.uid != object.uid)?;
    let figure = figure_of(holder_slot)?;
    let index = *figure.plan.index_of.get(&join.handle)? as usize;
    let above = held_at(objects, holder_slot, figure_of, depth + 1);
    Some(boxes::locate(figure, holder.box_pose.as_deref(), above.as_ref(), index)?.orientation)
}

/// How many parts a controller ending at `handle` of a box figure drives when nobody chose: the part, and each part above it
/// while the part above has no other part hanging from it, so a leg or an arm is solved on its own and never swings the body it
/// hangs from (a thigh and a shin, or a tail of several parts, are solved together). `None` for a figure that is not a box figure
/// or a handle that is not a part.
pub fn limb(figure: &Figure, handle: u32) -> Option<u32> {
    figure.box_figure.as_ref()?;
    let index_of = |id: u32| figure.plan.index_of.get(&id).map(|&i| i as usize);
    let mut at = index_of(handle).filter(|&i| figure.segments[i].box_part.is_some())?;
    let mut length = 1;
    while let Some(parent) = index_of(figure.segments[at].parent) {
        let children = figure.plan.child_start[parent + 1] - figure.plan.child_start[parent];
        if children != 1 || figure.segments[parent].box_part.is_none() || length as usize >= figure.segments.len() {
            break;
        }
        length += 1;
        at = parent;
    }
    Some(length)
}

/// Whether a chain (segment indices of `figure`) holds a part of a box figure: a rigid part cannot stretch.
pub fn has_part(figure: &Figure, chain: &[usize]) -> bool {
    figure.box_figure.is_some() && chain.iter().any(|&i| figure.segments.get(i).is_some_and(|s| s.box_part.is_some()))
}
