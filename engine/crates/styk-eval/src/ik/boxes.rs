//! Box parts in a solve (docs/engine/boxes.md, Evaluation: "Where a part starts", "A swing", "The joint"; docs/engine/rigs-ik.md).
//!
//! A part of a box figure does not start at its parent's end, and its segment's stored length is not drawn: it starts where its
//! pivot falls under the part it hangs from (moved by its offset), and its joint is its handle, `Rest::handle` from its start along
//! its stored angle, a length that depends on the view. [`Boxes`] holds what a pose fixes of each part of a skeleton for a solve
//! (its orientation, rest direction and offset: none of them changes with an angle), so that the solver places a part with
//! [`crate::boxes::place`], exactly as the geometry draws it, and solves a chain along the links its parts really have
//! ([`Boxes::links`]). A skeleton without box figures has none and is solved exactly as before.

use std::sync::Arc;

use crate::boxes::{self, Orientation, Part, Picture, Placed, Rest};
use crate::doc::{Figure, Object};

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

    /// Where part `i` is drawn at `angle`: from the picture of the part it hangs from (`placed`, by skeleton index), or from its
    /// figure's root drawn at `joint` (where the joint it hangs from is). `None` for an index that is not a part.
    pub(crate) fn place(&self, i: usize, angle: f64, placed: &[Placed], joint: [f64; 2]) -> Option<Placed> {
        let bone = self.bone(i)?;
        let root = Picture { start: joint, ..self.roots[bone.root].picture };
        let above = match bone.above {
            Some(above) => placed.get(above).map_or(root, |p| p.picture),
            None => root,
        };
        Some(boxes::place(&above, &root, bone.part, &bone.orientation, &bone.rest, bone.offset, angle, bone.k, bone.mirror))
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
