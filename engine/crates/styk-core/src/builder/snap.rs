//! Smart snapping (`ConstructionIndex` of `src/builder-construction.mjs`): a gesture-local index over the joints and
//! the midpoints of the figure being built, in document units. Order of preference: a joint within the radius, then the
//! point the gesture already latched (1.4 times the radius, so it does not flicker), then the nearest joint or midpoint,
//! then alignment with a point's x or y (or the gesture's origin), then a length equal to an existing part's.
//!
//! The index is built once per gesture from the joints on show; a figure is at most 30 000 parts, so a sorted scan per
//! pointer move stays well under a millisecond.

/// What the point snapped to: the words of the feedback label ("Joint", "Midpoint", "Align", "Length").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Joint,
    Midpoint,
    Align,
    Length,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Kind::Joint => "Joint",
            Kind::Midpoint => "Midpoint",
            Kind::Align => "Align",
            Kind::Length => "Length",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapped {
    pub at: [f64; 2],
    pub kind: Option<Kind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    at: [f64; 2],
    joint: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Index {
    points: Vec<Point>,
    xs: Vec<f64>,
    ys: Vec<f64>,
    lengths: Vec<f64>,
    latched: Option<Point>,
}

impl Index {
    /// `joints`: the joint positions; `segments`: each part's start and end (its midpoint is snapped to, its length
    /// matched). Points excluded by the caller (the dragged branch) are simply not given.
    pub fn new(joints: impl IntoIterator<Item = [f64; 2]>, segments: impl IntoIterator<Item = ([f64; 2], [f64; 2])>) -> Index {
        let mut points: Vec<Point> = joints.into_iter().filter(|p| p.iter().all(|v| v.is_finite())).map(|at| Point { at, joint: true }).collect();
        let mut lengths = Vec::new();
        for (a, b) in segments {
            if !a.iter().chain(b.iter()).all(|v| v.is_finite()) { continue; }
            points.push(Point { at: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], joint: false });
            lengths.push(((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt());
        }
        let mut xs: Vec<f64> = points.iter().map(|p| p.at[0]).collect();
        let mut ys: Vec<f64> = points.iter().map(|p| p.at[1]).collect();
        xs.sort_by(f64::total_cmp);
        ys.sort_by(f64::total_cmp);
        lengths.sort_by(f64::total_cmp);
        Index { points, xs, ys, lengths, latched: None }
    }

    fn nearest(&self, p: [f64; 2], radius: f64, joints_only: bool) -> Option<Point> {
        let mut best = None;
        let mut distance = radius * radius;
        for point in &self.points {
            if joints_only && !point.joint { continue; }
            let d = (p[0] - point.at[0]).powi(2) + (p[1] - point.at[1]).powi(2);
            if d <= distance { best = Some(*point); distance = d; }
        }
        best
    }

    /// The nearest joint within `radius`, if any (a stroke's start).
    pub fn joint(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        self.nearest(p, radius, true).map(|point| point.at)
    }

    /// `snap(p, {radius, origin, disabled})`.
    pub fn snap(&mut self, p: [f64; 2], radius: f64, origin: Option<[f64; 2]>, disabled: bool) -> Snapped {
        if disabled {
            self.latched = None;
            return Snapped { at: p, kind: None };
        }
        let joint = self.nearest(p, radius, true);
        let held = self.latched.filter(|latched| ((p[0] - latched.at[0]).powi(2) + (p[1] - latched.at[1]).powi(2)).sqrt() <= radius * 1.4);
        let point = joint.or(held).or_else(|| self.nearest(p, radius, false));
        self.latched = point;
        if let Some(point) = point {
            return Snapped { at: point.at, kind: Some(if point.joint { Kind::Joint } else { Kind::Midpoint }) };
        }
        let mut result = Snapped { at: p, kind: None };
        for (axis, values) in [(0usize, &self.xs), (1usize, &self.ys)] {
            let i = values.partition_point(|v| *v < p[axis]);
            let mut choices: Vec<f64> = [values.get(i).copied(), i.checked_sub(1).and_then(|j| values.get(j).copied()), origin.map(|o| o[axis])].into_iter().flatten().collect();
            choices.sort_by(|a, b| (a - p[axis]).abs().total_cmp(&(b - p[axis]).abs()));
            if let Some(choice) = choices.first().filter(|choice| (*choice - p[axis]).abs() <= radius) {
                result.at[axis] = *choice;
                result.kind = Some(Kind::Align);
            }
        }
        if result.kind.is_none() && let Some(origin) = origin {
            let length = ((p[0] - origin[0]).powi(2) + (p[1] - origin[1]).powi(2)).sqrt();
            let i = self.lengths.partition_point(|v| *v < length);
            let mut targets: Vec<f64> = [self.lengths.get(i).copied(), i.checked_sub(1).and_then(|j| self.lengths.get(j).copied())].into_iter().flatten().collect();
            targets.sort_by(|a, b| (a - length).abs().total_cmp(&(b - length).abs()));
            if let Some(target) = targets.first().filter(|target| length > radius && (*target - length).abs() <= radius) {
                let ratio = target / length;
                result.at = [origin[0] + (p[0] - origin[0]) * ratio, origin[1] + (p[1] - origin[1]) * ratio];
                result.kind = Some(Kind::Length);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Index {
        Index::new([[0.0, 0.0], [100.0, 0.0], [100.0, 50.0]], [([0.0, 0.0], [100.0, 0.0]), ([100.0, 0.0], [100.0, 50.0])])
    }

    #[test]
    fn a_joint_in_reach_wins_then_a_midpoint() {
        let mut index = index();
        assert_eq!(index.snap([97.0, 3.0], 8.0, None, false), Snapped { at: [100.0, 0.0], kind: Some(Kind::Joint) });
        let mut index = Index::new([[0.0, 0.0], [100.0, 0.0]], [([0.0, 0.0], [100.0, 0.0])]);
        assert_eq!(index.snap([52.0, 4.0], 8.0, None, false), Snapped { at: [50.0, 0.0], kind: Some(Kind::Midpoint) });
    }

    #[test]
    fn the_latched_point_holds_a_little_further_than_the_radius() {
        let mut index = index();
        assert_eq!(index.snap([98.0, 2.0], 8.0, None, false).kind, Some(Kind::Joint));
        // 10 units away: outside the radius, inside 1.4 times it.
        assert_eq!(index.snap([100.0, 10.5], 8.0, None, false).at, [100.0, 0.0]);
        let mut fresh = self::index();
        assert_ne!(fresh.snap([100.0, 10.5], 8.0, None, false).at, [100.0, 0.0]);
    }

    #[test]
    fn far_from_points_it_aligns_then_matches_a_length() {
        let mut index = index();
        let aligned = index.snap([300.0, 52.0], 8.0, None, false);
        assert_eq!((aligned.at, aligned.kind), ([300.0, 50.0], Some(Kind::Align)));
        let mut index = Index::new([[1000.0, 1000.0]], [([1000.0, 1000.0], [1000.0, 1100.0])]);
        // From the origin at (0, 0), a stroke of 97 along x becomes 100 long.
        let matched = index.snap([97.0 * 0.6, 97.0 * 0.8], 8.0, Some([0.0, 0.0]), false);
        assert_eq!(matched.kind, Some(Kind::Length));
        assert!((matched.at[0] - 60.0).abs() < 1e-9 && (matched.at[1] - 80.0).abs() < 1e-9);
    }

    #[test]
    fn alt_bypasses_snapping() {
        let mut index = index();
        assert_eq!(index.snap([99.0, 1.0], 8.0, None, true), Snapped { at: [99.0, 1.0], kind: None });
    }
}
