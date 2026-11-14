//! Build's fill: the closed shapes a figure's strokes enclose, the one under a point (the bucket), and the fill already
//! drawn under a point (picking). It reads the evaluated outline only; it changes nothing and keeps no raster.
//!
//! The answers are the ones `src/builder-fill.mjs` gave on `main`, number for number (the fixtures under
//! `tests/fixtures/fill/` were recorded from it once): strokes' ends within 0.001 of each other are one joint, strokes
//! that bound nothing are pruned, the outline is walked face by face with the strokes round each joint in angle order,
//! and a face is a shape when it is counter-clockwise (area over 0.001), passes no joint twice and has three joints or
//! more. Coordinates are expected to be finite; with a NaN or an infinity the answer is defined but may differ from what
//! the JavaScript gave at a joint with 64 strokes or more.

use std::collections::{HashMap, HashSet};

use styk_doc::paint::js_round;

/// Ends closer than this are one joint, and a shape must enclose more than this (twice its area).
const EPSILON: f64 = 0.001;

/// A point in the figure's world coordinates (those of the evaluated frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// One segment of the figure as the evaluated frame draws it.
#[derive(Clone, Copy, Debug)]
pub struct Stroke<'a> {
    /// The segment's `parent_id`: the joint it starts at.
    pub start_id: f64,
    /// The segment's `segment_id`: the joint it ends at.
    pub end_id: f64,
    pub start: Point,
    pub end: Point,
    /// The points it is drawn through, from `start` to `end` (a bent segment's curve). `None`: its two ends. An empty
    /// list is taken as its two ends too.
    pub points: Option<&'a [Point]>,
    /// False only when the segment's definition says `visible: false`.
    pub visible: bool,
    /// The definition's `primitive_code` (0 when it has none). Only lines (0) and curves (6) bound a shape.
    pub primitive_code: f64,
}

/// A closed shape the strokes enclose.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// The joints round it, in walking order, each once: what a fill made from it lists as its `segment_ids`.
    pub ids: Vec<f64>,
    /// Its outline: the strokes' points round it, each stroke's last point left to the next stroke.
    pub points: Vec<Point>,
    /// Its area, over zero.
    pub area: f64,
}

/// A fill as the evaluated frame draws it.
#[derive(Clone, Copy, Debug)]
pub struct FillPolygon<'a> {
    /// Its outline.
    pub points: &'a [Point],
    /// Its drawing order: a higher one is on top, and of two equal ones the later.
    pub z: f64,
    /// Its opacity; one at 0 (or NaN, for none) cannot be picked.
    pub alpha: f64,
    /// Whether it faces away (a 3D surface seen from behind): it cannot be picked.
    pub culled: bool,
}

/// Whether `point` is inside the outline `points` by the even-odd rule. A point exactly on an edge may be in or out,
/// the way the ray cast falls.
pub fn point_in_fill(points: &[Point], point: Point) -> bool {
    let mut inside = false;
    let count = points.len();
    for i in 0..count {
        let (a, b) = (points[i], points[(i + count - 1) % count]);
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
    }
    inside
}

/// The fill a click at `point` picks: the top one (highest `z`, the later of equals) that contains it and is neither
/// culled nor transparent. Its index in `polygons`, or `None`.
pub fn fill_at(polygons: &[FillPolygon], point: Point) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, polygon) in polygons.iter().enumerate() {
        if !polygon.culled
            && polygon.alpha > 0.0
            && point_in_fill(polygon.points, point)
            && best.is_none_or(|best| polygon.z >= polygons[best].z)
        {
            best = Some(i);
        }
    }
    best
}

/// The shape the bucket fills at `point`: the smallest of `regions` (as [`enclosed_regions`] orders them) that
/// contains it. Its index, or `None` when the point is in no closed shape.
pub fn region_at(regions: &[Region], point: Point) -> Option<usize> {
    regions
        .iter()
        .position(|region| point_in_fill(&region.points, point))
}

struct Vertex {
    point: Point,
    out: Vec<usize>,
}

struct HalfEdge {
    to: usize,
    start_id: f64,
    end_id: f64,
    points: Vec<Point>,
    twin: usize,
    removed: bool,
    order: usize,
    next: usize,
}

/// A grid cell's key: equal numbers (with -0 as 0, and every NaN alike) give equal keys, as the cell's text did.
fn cell(x: f64, y: f64) -> (u64, u64) {
    let bits = |v: f64| {
        if v == 0.0 {
            0
        } else if v.is_nan() {
            f64::NAN.to_bits()
        } else {
            v.to_bits()
        }
    };
    (bits(x), bits(y))
}

/// Every closed shape `strokes` enclose, smallest first (of equal areas, the one found first).
pub fn enclosed_regions(strokes: &[Stroke]) -> Vec<Region> {
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut cells: HashMap<(u64, u64), usize> = HashMap::new();
    let mut vertex = |vertices: &mut Vec<Vertex>, point: Point| -> usize {
        let (x, y) = (js_round(point.x / EPSILON), js_round(point.y / EPSILON));
        for dy in [-1.0, 0.0, 1.0] {
            for dx in [-1.0, 0.0, 1.0] {
                if let Some(&v) = cells.get(&cell(x + dx, y + dy)) {
                    let near = vertices[v].point;
                    if styk_math::hypot(near.x - point.x, near.y - point.y) <= EPSILON {
                        return v;
                    }
                }
            }
        }
        vertices.push(Vertex {
            point,
            out: Vec::new(),
        });
        cells.insert(cell(x, y), vertices.len() - 1);
        vertices.len() - 1
    };
    let mut edges: Vec<HalfEdge> = Vec::new();
    for stroke in strokes {
        if !stroke.visible || !(stroke.primitive_code == 0.0 || stroke.primitive_code == 6.0) {
            continue;
        }
        let from = vertex(&mut vertices, stroke.start);
        let to = vertex(&mut vertices, stroke.end);
        if from == to {
            continue;
        }
        let points = match stroke.points {
            Some(points) if !points.is_empty() => points.to_vec(),
            _ => vec![stroke.start, stroke.end],
        };
        let reversed: Vec<Point> = points.iter().rev().copied().collect();
        let (a, b) = (edges.len(), edges.len() + 1);
        edges.push(HalfEdge {
            to,
            start_id: stroke.start_id,
            end_id: stroke.end_id,
            points,
            twin: b,
            removed: false,
            order: 0,
            next: 0,
        });
        edges.push(HalfEdge {
            to: from,
            start_id: stroke.end_id,
            end_id: stroke.start_id,
            points: reversed,
            twin: a,
            removed: false,
            order: 0,
            next: 0,
        });
        vertices[from].out.push(a);
        vertices[to].out.push(b);
    }
    // Strokes that end in the open bound nothing: prune them, and the strokes they leave dangling, in turn.
    let mut leaves: Vec<usize> = (0..vertices.len())
        .filter(|&v| vertices[v].out.len() < 2)
        .collect();
    let mut i = 0;
    while i < leaves.len() {
        for edge in vertices[leaves[i]].out.clone() {
            if edges[edge].removed {
                continue;
            }
            edges[edge].removed = true;
            let twin = edges[edge].twin;
            edges[twin].removed = true;
            let v = edges[edge].to;
            vertices[v].out.retain(|&e| !edges[e].removed);
            if vertices[v].out.len() == 1 {
                leaves.push(v);
            }
        }
        i += 1;
    }
    // Round each joint in angle order; a face continues from a stroke into the one before its twin.
    for v in &mut vertices {
        v.out.retain(|&e| !edges[e].removed);
        let angle = |e: usize| {
            let edge = &edges[e];
            let p = edge.points[0];
            let q = edge.points.get(1).copied().unwrap_or(v.point);
            styk_math::atan2(q.y - p.y, q.x - p.x)
        };
        let mut sorted: Vec<(usize, f64)> = v.out.iter().map(|&e| (e, angle(e))).collect();
        js_sort(&mut sorted, |&(_, angle)| angle);
        v.out = sorted.into_iter().map(|(e, _)| e).collect();
        for (order, &e) in v.out.iter().enumerate() {
            edges[e].order = order;
        }
    }
    for e in 0..edges.len() {
        if edges[e].removed {
            continue;
        }
        let out = &vertices[edges[e].to].out;
        let next = out[(edges[edges[e].twin].order + out.len() - 1) % out.len()];
        edges[e].next = next;
    }
    let mut visited = vec![false; edges.len()];
    let mut regions = Vec::new();
    for start in 0..edges.len() {
        if edges[start].removed || visited[start] {
            continue;
        }
        let (mut ids, mut points): (Vec<f64>, Vec<Point>) = (Vec::new(), Vec::new());
        let mut edge = start;
        while !visited[edge] {
            visited[edge] = true;
            for id in [edges[edge].start_id, edges[edge].end_id] {
                if ids.last() != Some(&id) {
                    ids.push(id);
                }
            }
            let own = &edges[edge].points;
            points.extend_from_slice(&own[..own.len() - 1]);
            edge = edges[edge].next;
        }
        if edge != start {
            continue;
        }
        if ids.first() == ids.last() {
            ids.pop();
        }
        // Each joint once, as a `Set` counts them (-0 and 0 alike, NaN equal to NaN).
        let distinct: HashSet<(u64, u64)> = ids.iter().map(|&id| cell(id, 0.0)).collect();
        if ids.len() < 3 || distinct.len() != ids.len() {
            continue;
        }
        let mut area = 0.0;
        for i in 0..points.len() {
            let (a, b) = (points[i], points[(i + 1) % points.len()]);
            area += a.x * b.y - b.x * a.y;
        }
        if area <= EPSILON {
            continue;
        }
        regions.push(Region {
            ids,
            points,
            area: area / 2.0,
        });
    }
    js_sort(&mut regions, |region| region.area);
    regions
}

/// Sorts as V8's `Array.prototype.sort((a, b) => key(a) - key(b))` does: stable, a NaN difference counting as equal
/// (the specification's comparator), and under 64 items exactly its algorithm (the leading run, then binary
/// insertion), so even an inconsistent order (NaN keys) comes out the same. From 64 items on V8 merges runs, which a
/// stable merge sort matches whenever the order is consistent.
fn js_sort<T>(items: &mut Vec<T>, key: impl Fn(&T) -> f64) {
    let order = |a: &T, b: &T| {
        let difference = key(a) - key(b);
        if difference.is_nan() {
            0.0
        } else {
            difference
        }
    };
    let count = items.len();
    if count < 2 {
        return;
    }
    if count >= 64 {
        merge_sort(items, &order);
        return;
    }
    // CountAndMakeRun: the leading strictly descending run (reversed) or non-descending run.
    let mut run = 2;
    let descending = order(&items[1], &items[0]) < 0.0;
    while run < count {
        let o = order(&items[run], &items[run - 1]);
        if if descending { o >= 0.0 } else { o < 0.0 } {
            break;
        }
        run += 1;
    }
    if descending {
        items[..run].reverse();
    }
    // BinaryInsertionSort of the rest.
    for start in run..count {
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + ((right - left) >> 1);
            if order(&items[start], &items[mid]) < 0.0 {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        items[left..=start].rotate_right(1);
    }
}

/// A stable merge sort: of two items, the right one goes first only when it orders strictly before.
fn merge_sort<T>(items: &mut Vec<T>, order: &impl Fn(&T, &T) -> f64) {
    if items.len() < 2 {
        return;
    }
    let mut right = items.split_off(items.len() / 2);
    merge_sort(items, order);
    merge_sort(&mut right, order);
    let left = std::mem::take(items);
    let (mut left, mut right) = (left.into_iter().peekable(), right.into_iter().peekable());
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        let next = if order(b, a) < 0.0 {
            right.next()
        } else {
            left.next()
        };
        items.extend(next);
    }
    items.extend(left);
    items.extend(right);
}
