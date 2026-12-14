//! Queries borrow already-prepared engine geometry; they never build on hover.
//! Tool policy and editing stay with the later Animate/Draw workspace chunks.
use crate::engine::{eval::Frame, geometry::Scene, picking as engine};

/// Core-only query seam. A view never carries a Scene or imports this module.
pub struct Prepared<'a> {
    pub scene: &'a Scene,
    pub frame: &'a Frame,
    pub handles: &'a [engine::Handle],
}
impl Prepared<'_> {
    /// Same reverse order, preferred-figure handling and strict boundaries as
    /// the browser's numeric query binding. The point is in document coordinates;
    /// the optional projection maps both it and the handles into stage coordinates.
    pub fn handle(&self, point: [f64; 2], options: &engine::PickOptions) -> Option<engine::Hit> {
        engine::pick_handle(self.handles, point, options)
    }
    /// The handle a press at `point` takes: the nearest within `reach` stage pixels (the pointer's,
    /// [`crate::stage::input::PointerKind::reach`]) or within its own drawn radius when that is larger.
    pub fn hover(
        &self,
        point: [f64; 2],
        matrix: [f64; 6],
        preferred_uid: Option<u32>,
        reach: f64,
    ) -> Option<engine::Hit> {
        self.handle(
            point,
            &engine::PickOptions {
                nearest: true,
                preferred_uid,
                min_radius: reach,
                projection: Some(engine::Projection(matrix)),
                ..Default::default()
            },
        )
    }
    pub fn segment(
        &self,
        point: [f64; 2],
        options: &engine::SegmentPickOptions,
    ) -> Result<Option<engine::Hit>, engine::QueryError> {
        engine::pick_segment(self.scene, self.frame, self.handles, point, options)
    }
}

/// On another tap in the same place, retain the active joint for a drag and offer the handle just behind it
/// for a tap. Walk the existing painter order, wrapping once. Never cycle to a distinct nearby control merely
/// because both 24-pixel finger targets contain the tap. Hidden and locked objects were filtered upstream.
pub(crate) fn overlapping(
    handles: &[engine::Handle], active: (u32, i32), nearest: usize, point: [f64; 2], matrix: [f64; 6],
) -> Option<(usize, usize)> {
    use super::input::PointerKind;
    let current = handles.iter().position(|h| (h.uid, h.joint) == active)?;
    let projection = engine::Projection(matrix);
    let options = engine::PickOptions {
        nearest: true, min_radius: PointerKind::Finger.reach(), projection: Some(projection), ..Default::default()
    };
    let here = &handles[current];
    engine::pick_handle(std::slice::from_ref(here), point, &options)?;
    let [x, y] = projection.point(here.point);
    let overlaps = |other: &engine::Handle| {
        let [a, b] = projection.point(other.point);
        let reach = (here.screen_radius + other.screen_radius).max(PointerKind::Finger.slop());
        (x - a).abs() <= reach && (y - b).abs() <= reach && (x - a).hypot(y - b) <= reach
    };
    if !overlaps(handles.get(nearest)?) { return None; }
    (0..current).rev().chain((current + 1..handles.len()).rev())
        .find(|&index| {
            let other = &handles[index];
            overlaps(other) && (other.uid, other.joint) != active
                && engine::pick_handle(std::slice::from_ref(other), point, &options).is_some()
        }).map(|next| (current, next))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joint(uid: u32, joint: i32, x: f64) -> engine::Handle {
        engine::Handle {
            slot: uid, uid, joint, id: (joint + 1) as u32, kind: engine::Kind::Segment, point: [x, 0.],
            selected: false, joined: false, is_static: false, ik: false, connector: false, action: engine::Action::Pose,
            color: [0; 3], radius: 3., screen_radius: 3.,
        }
    }

    #[test]
    fn tap_cycle_walks_overlaps_across_figures_in_painter_order() {
        let handles = [joint(1, 0, 0.), joint(1, 1, 0.), joint(2, 0, 1.), joint(3, 0, 16.)];
        let pick = |who| overlapping(&handles, who, 1, [0., 0.], engine::Projection::IDENTITY.0);
        assert_eq!(pick((1, 1)), Some((1, 0)));
        assert_eq!(pick((1, 0)), Some((0, 2)));
        assert_eq!(pick((2, 0)), Some((2, 1)));
        assert_eq!(pick((3, 0)), None);
        assert_eq!(pick((4, 0)), None);
    }

    #[test]
    fn tap_cycle_respects_zoom_and_current_fingertip() {
        let handles = [joint(1, 0, 0.), joint(2, 0, 6.)];
        let pick = |x, scale| overlapping(&handles, (1, 0), 0, [x, 0.], [scale, 0., 0., scale, 10., 50.]);
        assert_eq!(pick(0., 1.), Some((0, 1)));
        assert_eq!(pick(0., 2.), None); // distinct once zoomed in
        assert_eq!(pick(-21., 1.), None); // previous in range, next out
        assert_eq!(pick(25., 1.), None); // previous out, next in
    }
}
