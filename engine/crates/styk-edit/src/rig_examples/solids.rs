//! Convex editable solids, projected entirely by native connector and stretch constraints. Each face is a fill shaded
//! by its normal; surface visibility is the only extra rendering property.

use std::collections::HashSet;
use std::f64::consts::PI;

use styk_doc::paint::js_round;
use styk_doc::Value;

use super::kit::{follow, nums, obj, s, Add, Edge, Kit, Rgb, Rig, TAU};
use super::{n, Built};

#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Body,
    Accent,
}

struct Face {
    vertices: Vec<usize>,
    paint: Paint,
}

fn face(vertices: &[usize], paint: Paint) -> Face {
    Face {
        vertices: vertices.to_vec(),
        paint,
    }
}

/// `color.map(v => Math.round(v * shade))`.
fn shade_color(color: Rgb, shade: f64) -> Rgb {
    color.map(|v| js_round(v * shade))
}

fn solid(points: &[[f64; 3]], faces: &[Face], body: Rgb, accent: Rgb) -> Built {
    let mut q = Kit::default();
    let b = q.basis_with(0.55, 0.4);
    q.seg(b.turn).name = "Turn".into();
    q.seg(b.depth).name = "Depth".into();
    let stretch = obj(&[
        ("restLength", n(100.0)),
        ("min", n(0.2)),
        ("max", n(3.0)),
        ("width", s("keep")),
    ]);
    let height = q.add(
        0.0,
        100.0,
        -PI / 2.0,
        "Height",
        Add {
            control: true,
            rig: Some(Rig::of(&[("stretch", stretch)])),
            ..Add::default()
        },
    );
    let basis = [
        0.0,
        q.add(0.0, 40.0, 0.0, "Facing X", Add::default()),
        q.add(0.0, 40.0, PI / 2.0, "Facing Y", Add::default()),
    ];
    let ids: Vec<f64> = points
        .iter()
        .map(|&[x, y, z]| {
            let id = q.vertex(&b, styk_math::hypot(x, z), styk_math::atan2(z, x), y);
            if y != 0.0 && !y.is_nan() {
                q.seg(id)
                    .rig()
                    .set("follow", follow(height, "stretch", 1.0));
            }
            id
        })
        .collect();
    let count = points.len() as f64;
    let mut center = [0.0; 3];
    for p in points {
        for i in 0..3 {
            center[i] += p[i] / count;
        }
    }
    for (i, face) in faces.iter().enumerate() {
        let mut cycle = face.vertices.clone();
        let (a, c, d) = (points[cycle[0]], points[cycle[1]], points[cycle[2]]);
        let u = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let v = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
        let mut normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let outward = 0.0
            + normal[0] * (a[0] - center[0])
            + normal[1] * (a[1] - center[1])
            + normal[2] * (a[2] - center[2]);
        if outward < 0.0 {
            cycle.reverse();
            normal = normal.map(|v| -v);
        }
        let length = styk_math::norm(&normal);
        let shade = 0.76 + 0.18 * (-normal[1] / length) + 0.06 * (normal[0] / length);
        let surface = obj(&[
            ("basis", nums(&basis)),
            ("side", s("front")),
            ("flipped", Value::Bool(false)),
        ]);
        let segment_ids: Vec<f64> = cycle.iter().map(|j| ids[*j]).collect();
        let color = shade_color(
            if face.paint == Paint::Accent {
                accent
            } else {
                body
            },
            shade,
        );
        q.polyfills.push(obj(&[
            ("polyfill_id", n((i + 1) as f64)),
            ("segment_ids", nums(&segment_ids)),
            ("color_rgb", nums(&color)),
            ("color_alpha", n(1.0)),
            ("z_order", n(0.0)),
            ("_stykSurface", surface),
        ]));
    }
    // Hidden connectors close every physical edge; they stay available for attaching new parts at any slide position.
    let mut edges = HashSet::new();
    for face in faces {
        let vertices = &face.vertices;
        for (i, &a) in vertices.iter().enumerate() {
            let c = vertices[(i + 1) % vertices.len()];
            if edges.insert((a.min(c), a.max(c))) {
                q.edge(
                    ids[a],
                    ids[c],
                    Edge {
                        width: 0.0,
                        name: "Surface edge".into(),
                        ..Edge::default()
                    },
                );
            }
        }
    }
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

/// A prism over `ring` (points `[x, z]`), `half_height` above and below: two accent caps, then the sides.
fn prism(ring: &[[f64; 2]], half_height: f64) -> (Vec<[f64; 3]>, Vec<Face>) {
    let count = ring.len();
    let points = [-half_height, half_height]
        .iter()
        .flat_map(|&y| ring.iter().map(move |&[x, z]| [x, y, z]))
        .collect();
    let mut faces = vec![
        face(&(0..count).collect::<Vec<_>>(), Paint::Accent),
        face(&(count..2 * count).collect::<Vec<_>>(), Paint::Accent),
    ];
    for i in 0..count {
        faces.push(face(
            &[i, (i + 1) % count, (i + 1) % count + count, i + count],
            Paint::Body,
        ));
    }
    (points, faces)
}

pub(super) fn box_solid() -> Built {
    let (points, faces) = prism(
        &[[-85.0, -65.0], [85.0, -65.0], [85.0, 65.0], [-85.0, 65.0]],
        90.0,
    );
    solid(&points, &faces, [75.0, 153.0, 204.0], [173.0, 211.0, 230.0])
}

pub(super) fn cylinder() -> Built {
    let ring: Vec<[f64; 2]> = (0..16)
        .map(|i| {
            [
                82.0 * styk_math::cos(i as f64 * TAU / 16.0),
                82.0 * styk_math::sin(i as f64 * TAU / 16.0),
            ]
        })
        .collect();
    let (points, mut faces) = prism(&ring, 108.0);
    faces[4].paint = Paint::Accent;
    faces[5].paint = Paint::Accent;
    solid(&points, &faces, [221.0, 122.0, 71.0], [250.0, 211.0, 149.0])
}

pub(super) fn wedge() -> Built {
    let points = [
        [-105.0, 70.0, -65.0],
        [105.0, 70.0, -65.0],
        [105.0, -85.0, -65.0],
        [-105.0, 70.0, 65.0],
        [105.0, 70.0, 65.0],
        [105.0, -85.0, 65.0],
    ];
    let faces = [
        face(&[0, 1, 2], Paint::Body),
        face(&[3, 4, 5], Paint::Body),
        face(&[0, 1, 4, 3], Paint::Body),
        face(&[1, 2, 5, 4], Paint::Body),
        face(&[2, 0, 3, 5], Paint::Accent),
    ];
    solid(&points, &faces, [75.0, 164.0, 135.0], [172.0, 221.0, 179.0])
}

pub(super) fn pyramid() -> Built {
    let points = [
        [-110.0, 85.0, -90.0],
        [110.0, 85.0, -90.0],
        [110.0, 85.0, 90.0],
        [-110.0, 85.0, 90.0],
        [0.0, -145.0, 0.0],
    ];
    let faces = [
        face(&[0, 1, 2, 3], Paint::Body),
        face(&[0, 1, 4], Paint::Body),
        face(&[1, 2, 4], Paint::Accent),
        face(&[2, 3, 4], Paint::Body),
        face(&[3, 0, 4], Paint::Accent),
    ];
    solid(&points, &faces, [211.0, 161.0, 72.0], [246.0, 210.0, 139.0])
}

pub(super) fn gem() -> Built {
    let mut points: Vec<[f64; 3]> = (0..8)
        .map(|i| {
            [
                107.0 * styk_math::cos(i as f64 * TAU / 8.0),
                0.0,
                107.0 * styk_math::sin(i as f64 * TAU / 8.0),
            ]
        })
        .collect();
    points.push([0.0, -135.0, 0.0]);
    points.push([0.0, 135.0, 0.0]);
    let faces: Vec<Face> = (0..8)
        .flat_map(|i| {
            [
                face(
                    &[i, (i + 1) % 8, 8],
                    if i % 2 == 1 {
                        Paint::Accent
                    } else {
                        Paint::Body
                    },
                ),
                face(&[i, (i + 1) % 8, 9], Paint::Body),
            ]
        })
        .collect();
    solid(
        &points,
        &faces,
        [153.0, 119.0, 203.0],
        [211.0, 179.0, 240.0],
    )
}
