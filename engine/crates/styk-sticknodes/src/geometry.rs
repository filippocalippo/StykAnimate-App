//! Parent-first forward kinematics of a figure (`layoutFigure` of the former JavaScript `decoder/renderer.mjs`), in SVG
//! coordinates (Y down) from the file's degrees with Y up. Every operation is the JavaScript's, in its order, with
//! `styk-math` for `Math.cos`, `sin`, `atan2` and `hypot`, so the stored geometry is the JavaScript's bit for bit.
//! What only the SVG preview drew (the curve's sample points) is not computed.

use std::collections::{HashMap, HashSet};

use styk_math::{atan2, cos, hypot, sin};

use crate::nodes::{Figure, Node};

const PI: f64 = std::f64::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// Where one node is drawn (`poses.get(id)`).
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub start: Point,
    pub end: Point,
    pub angle: f64,
    pub length: f64,
    pub thickness: f64,
    pub scale: f64,
}

/// `Math.max(a, Math.min(b, x))`.
pub(crate) fn clamp(x: f64, a: f64, b: f64) -> f64 {
    js_max(a, js_min(b, x))
}

pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a > b || (a == b && a.is_sign_positive()) { a } else { b }
}

pub(crate) fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a < b || (a == b && a.is_sign_negative()) { a } else { b }
}

/// `signedDegrees(x)`.
fn signed_degrees(x: f64) -> f64 {
    ((x + 540.0) % 360.0) - 180.0
}

/// `finite(v, d)`: the value when it is a finite number, the default otherwise.
fn finite(v: Option<f64>, d: f64) -> f64 {
    v.filter(|v| v.is_finite()).unwrap_or(d)
}

/// The order nodes are placed in: each after its parent and its connector's target (the JavaScript's depth-first walk).
fn order<'a>(figure: &'a Figure, by_id: &HashMap<i32, &'a Node>, targets: &HashMap<i32, i32>) -> Vec<&'a Node> {
    let mut order = Vec::with_capacity(figure.nodes.len());
    let mut done = HashSet::new();
    let mut pending = HashSet::new();
    for first in &figure.nodes {
        let mut stack = vec![(first, false)];
        while let Some((node, leave)) = stack.pop() {
            if leave {
                pending.remove(&node.id);
                done.insert(node.id);
                order.push(node);
                continue;
            }
            if done.contains(&node.id) {
                continue;
            }
            // A cycle or a missing joint is refused when the figure is read; nothing here can meet one.
            if !pending.insert(node.id) {
                continue;
            }
            stack.push((node, true));
            let target = if node.connector.is_some() { targets.get(&node.id).copied() } else { None };
            for id in [node.parent, target].into_iter().flatten() {
                if let Some(&dependency) = by_id.get(&id)
                    && !done.contains(&id)
                {
                    stack.push((dependency, false));
                }
            }
        }
    }
    order
}

/// `layoutFigure(figure)` with `figure.posed` and `figure.build` as given.
pub fn layout(figure: &Figure, posed: bool) -> HashMap<i32, Pose> {
    let global_scale = finite(Some(figure.scale), 1.0);
    let root = &figure.nodes[0];
    let by_id: HashMap<i32, &Node> = figure.nodes.iter().map(|n| (n.id, n)).collect();
    let targets: HashMap<i32, i32> = figure.connections.iter().copied().collect();
    let mut poses: HashMap<i32, Pose> = HashMap::with_capacity(figure.nodes.len());
    for node in order(figure, &by_id, &targets) {
        let parent = node.parent.and_then(|id| poses.get(&id)).copied();
        let start = parent.map_or(Point::default(), |p| p.end);
        let mut local = finite(Some(node.local_angle), 0.0);
        if node.is_root() && !posed && figure.build < 36 {
            local = 0.0;
        }
        let mut angle = parent.map_or(0.0, |p| p.angle) + local;
        if node.is_angle_locked == Some(true) && parent.is_some() {
            let root_angle = poses.get(&root.id).map_or(0.0, |p| p.angle);
            let offset = finite(node.angle_lock_offset, finite(node.angle_lock_offset_minuend, 0.0) - finite(node.angle_lock_offset_subtrahend, 0.0));
            if node.angle_lock_is_main_node == Some(true) {
                angle = root_angle + offset;
            } else {
                let mut anchor = node.parent.and_then(|id| by_id.get(&id).copied());
                while let Some(a) = anchor.filter(|a| a.is_static && a.parent.is_some()) {
                    anchor = a.parent.and_then(|id| by_id.get(&id).copied());
                }
                let anchor_angle = anchor.and_then(|a| poses.get(&a.id)).map_or(0.0, |p| p.angle);
                let relative = finite(node.angle_lock_relative_start, anchor_angle);
                let root_start = finite(node.angle_lock_stickfigure_start, root_angle);
                let multiplier = finite(node.angle_lock_relative_multiplier, 1.0);
                angle = relative + signed_degrees(root_start - root_angle) * (multiplier - 1.0) - signed_degrees(relative - anchor_angle) * multiplier + offset;
            }
        }
        let ns = if node.use_segment_scale { finite(Some(node.scale), 1.0) } else { 1.0 };
        let l = finite(Some(node.length), 0.0) * ns * global_scale;
        let rad = angle * PI / 180.0;
        let mut delta = Point { x: cos(rad) * l, y: -(sin(rad) * l) };
        let mut fraction = 1.0;
        if let Some(c) = &node.connector {
            let target = targets.get(&node.id).and_then(|id| poses.get(id));
            if let Some(target) = target {
                delta = Point { x: target.end.x - start.x, y: target.end.y - start.y };
                let distance = hypot(delta.x, delta.y);
                let wanted = if c.method == 1 {
                    finite(Some(c.percent), 0.5)
                } else if distance != 0.0 {
                    finite(Some(c.value), 0.0) * global_scale.abs() / distance
                } else {
                    0.0
                };
                fraction = clamp(wanted, 0.0, 1.0);
                if c.reversed {
                    fraction = 1.0 - fraction;
                }
            } else if c.local_x.is_finite() && c.local_y.is_finite() {
                // Historical records without a connection table retain their saved offset from the full endpoint.
                let length = hypot(delta.x, delta.y);
                fraction = if length != 0.0 { clamp(1.0 - hypot(c.local_x, c.local_y) * global_scale.abs() / length, 0.0, 1.0) } else { 0.0 };
            }
        }
        let draw_end = if node.is_root() { Point::default() } else { Point { x: start.x + delta.x, y: start.y + delta.y } };
        let end = if node.connector.is_some() { Point { x: start.x + delta.x * fraction, y: start.y + delta.y * fraction } } else { draw_end };
        if node.connector.is_some() && hypot(delta.x, delta.y) > 1e-9 {
            angle = -atan2(delta.y, delta.x) * 180.0 / PI;
        }
        if l < 0.0 && node.connector.is_none() {
            angle += 180.0;
        }
        let scale = (ns * global_scale).abs();
        let pose = Pose {
            start,
            end,
            angle,
            length: hypot(draw_end.x - start.x, draw_end.y - start.y),
            thickness: finite(Some(node.thickness), 0.0).abs() * scale,
            scale,
        };
        poses.insert(node.id, pose);
    }
    poses
}
