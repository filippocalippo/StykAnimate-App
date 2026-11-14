//! Editable orthographic constructions. Every visible edge is a connector: a zero-position connector carries the turn to
//! its children, Smart Stretch compresses their depth, and vertical offsets stay world-aligned. No mesh or baked pose.

use std::f64::consts::{PI, SQRT_2};

use super::kit::{obj, world, Add, Edge, Kit, Rgb, TAU};
use super::{n, nums, Built};

const INK: Rgb = [40.0, 66.0, 85.0];
const BLUE: Rgb = [30.0, 143.0, 202.0];
const CYAN: Rgb = [55.0, 185.0, 205.0];
const ORANGE: Rgb = [235.0, 143.0, 55.0];
const VIOLET: Rgb = [138.0, 107.0, 202.0];
const PALE: Rgb = [153.0, 181.0, 194.0];

fn line(color: Rgb, width: f64) -> Edge {
    Edge {
        color,
        width,
        ..Edge::default()
    }
}

fn faded(color: Rgb, width: f64, opacity: f64) -> Edge {
    Edge {
        color,
        width,
        opacity,
        ..Edge::default()
    }
}

pub(super) fn glass_cube() -> Built {
    let mut q = Kit::default();
    let b = q.basis_with(0.25, 0.42);
    let top = q.ring(&b, 115.0, -80.0, 4, PI / 4.0);
    let bottom = q.ring(&b, 115.0, 80.0, 4, PI / 4.0);
    q.close(&top, &line(BLUE, 3.0));
    q.close(&bottom, &line(INK, 2.0));
    for (i, v) in top.iter().enumerate() {
        q.edge(
            *v,
            bottom[i],
            line(if i % 2 == 1 { CYAN } else { INK }, 2.5),
        );
        q.face(
            &[*v, top[(i + 1) % 4], bottom[(i + 1) % 4], bottom[i]],
            if i % 2 == 1 { CYAN } else { BLUE },
            0.065,
        );
    }
    q.face(&top, BLUE, 0.13);
    q.face(&bottom, INK, 0.035);
    let slide = q.edge(
        top[0],
        bottom[2],
        Edge {
            color: ORANGE,
            width: 1.5,
            position: 0.38,
            control: true,
            name: "Diagonal bead · slide".into(),
            ..Edge::default()
        },
    );
    let bead = q.add(
        slide,
        6.0,
        -PI / 2.0,
        "Bead",
        Add {
            width: 12.0,
            color: ORANGE,
            rig: Some(world()),
            ..Add::default()
        },
    );
    let segment = q.seg(bead);
    segment.primitive = 1.0;
    segment.kind = "circle";
    let projection = obj(&[
        ("turn", n(b.turn)),
        ("depth", n(b.depth)),
        ("frame", n(b.frame)),
        ("radius", n(115.0)),
        ("height", n(-80.0)),
        ("phase", n(PI / 4.0)),
        ("vertices", nums(&top)),
    ]);
    Built {
        kit: q,
        projection: Some(projection),
        sliders: Some(vec![slide]),
    }
}

pub(super) fn wire_globe() -> Built {
    let mut q = Kit::default();
    let b = q.basis_with(0.2, 0.42);
    let radius: f64 = 135.0;
    let levels = [-120.0, -90.0, -45.0, 0.0, 45.0, 90.0, 120.0];
    let rings: Vec<Vec<f64>> = levels
        .iter()
        .map(|h: &f64| {
            q.ring(
                &b,
                (styk_math::pow(radius, 2.0) - styk_math::pow(*h, 2.0)).sqrt(),
                *h,
                16,
                0.0,
            )
        })
        .collect();
    for (i, r) in rings.iter().enumerate() {
        let style = if i == 3 {
            faded(ORANGE, 3.0, 1.0)
        } else {
            faded(BLUE, 1.25, 0.72)
        };
        q.close(r, &style);
    }
    for i in 0..16 {
        for j in 1..rings.len() {
            let style = if i % 4 == 0 {
                faded(INK, 2.0, 0.78)
            } else {
                faded(CYAN, 1.15, 0.78)
            };
            q.edge(rings[j - 1][i], rings[j][i], style);
        }
    }
    let north = q.add(0.0, 135.0, -PI / 2.0, "North pole", Add::default());
    let south = q.add(0.0, 135.0, PI / 2.0, "South pole", Add::default());
    for v in &rings[0] {
        q.edge(north, *v, faded(BLUE, 1.1, 0.6));
    }
    for v in rings.last().unwrap() {
        q.edge(*v, south, faded(BLUE, 1.1, 0.6));
    }
    let projection = obj(&[
        ("turn", n(b.turn)),
        ("depth", n(b.depth)),
        ("frame", n(b.frame)),
        ("radius", n(135.0)),
        ("height", n(0.0)),
        ("phase", n(0.0)),
        ("vertices", nums(&rings[3])),
    ]);
    Built {
        kit: q,
        projection: Some(projection),
        sliders: None,
    }
}

pub(super) fn double_helix() -> Built {
    let mut q = Kit::default();
    let b = q.basis_with(-0.45, 0.48);
    let (mut a, mut c, count) = (Vec::new(), Vec::new(), 23usize);
    for i in 0..count {
        let h = -145.0 + i as f64 * 290.0 / (count - 1) as f64;
        let angle = i as f64 * TAU / 13.0;
        a.push(q.vertex(&b, 76.0, angle, h));
        c.push(q.vertex(&b, 76.0, angle + PI, h));
    }
    for i in 0..count {
        q.edge(
            a[i],
            c[i],
            faded(if i % 2 == 1 { PALE } else { INK }, 3.0, 0.72),
        );
        if i > 0 {
            q.edge(a[i - 1], a[i], line(BLUE, 5.0));
            q.edge(c[i - 1], c[i], line(ORANGE, 5.0));
        }
    }
    let slide = q.edge(
        a[11],
        c[11],
        Edge {
            width: 0.0,
            control: true,
            position: 0.35,
            name: "Rung marker · slide".into(),
            ..Edge::default()
        },
    );
    q.add(
        slide,
        1.0,
        0.0,
        "Marker",
        Add {
            width: 12.0,
            color: VIOLET,
            rig: Some(world()),
            ..Add::default()
        },
    );
    Built {
        kit: q,
        projection: None,
        sliders: Some(vec![slide]),
    }
}

pub(super) fn perspective_tunnel() -> Built {
    let mut q = Kit::default();
    let depth = q.add(
        0.0,
        175.0,
        -0.35,
        "Vanishing point · drag / Ctrl-stretch",
        Add {
            control: true,
            ..Add::default()
        },
    );
    let (mut rings, mut slides): (Vec<Vec<f64>>, Vec<f64>) = (Vec::new(), Vec::new());
    for j in 0..6 {
        let t = j as f64 / 5.0;
        let size = 122.0 * (1.0 - t) + 29.0 * t;
        let slide = q.edge(
            0.0,
            depth,
            Edge {
                position: t,
                width: 0.0,
                control: j > 0 && j < 5,
                name: format!("Section {} · slide", j + 1),
                ..Edge::default()
            },
        );
        slides.push(slide);
        let corners: Vec<f64> = (0..4)
            .map(|i| {
                q.add(
                    slide,
                    size * SQRT_2,
                    PI / 4.0 + i as f64 * PI / 2.0,
                    "Cross-section corner",
                    Add {
                        rig: Some(world()),
                        ..Add::default()
                    },
                )
            })
            .collect();
        rings.push(corners);
    }
    for j in 0..rings.len() {
        let r = rings[j].clone();
        q.close(
            &r,
            &line(
                if j == 0 {
                    INK
                } else if j == 5 {
                    ORANGE
                } else {
                    BLUE
                },
                if j == 0 { 3.0 } else { 1.7 },
            ),
        );
        if j > 0 {
            for i in 0..4 {
                q.edge(
                    rings[j - 1][i],
                    r[i],
                    line(if i % 2 == 1 { CYAN } else { INK }, 2.0),
                );
            }
        }
    }
    for j in 1..rings.len() {
        q.face(
            &[rings[j - 1][0], rings[j - 1][1], rings[j][1], rings[j][0]],
            BLUE,
            0.15,
        );
        q.face(
            &[rings[j - 1][1], rings[j - 1][2], rings[j][2], rings[j][1]],
            CYAN,
            0.055,
        );
    }
    let mid = q.edge(
        slides[1],
        slides[4],
        Edge {
            width: 0.0,
            position: 0.5,
            control: true,
            name: "Nested dolly · slide".into(),
            ..Edge::default()
        },
    );
    q.add(
        mid,
        1.0,
        0.0,
        "Dolly light",
        Add {
            color: ORANGE,
            width: 10.0,
            rig: Some(world()),
            ..Add::default()
        },
    );
    let mut sliders = slides[1..slides.len() - 1].to_vec();
    sliders.push(mid);
    Built {
        kit: q,
        projection: None,
        sliders: Some(sliders),
    }
}

pub(super) fn orbital_gyroscope() -> Built {
    let mut q = Kit::default();
    for (i, color) in [BLUE, ORANGE, VIOLET].into_iter().enumerate() {
        let k = i as f64;
        let b = q.basis(
            0.4 + k * 1.4,
            [0.38, 0.5, 0.4][i],
            PI / 2.0 + k * PI / 3.0,
            &format!("Ring {} · ", i + 1),
        );
        let r = q.ring(&b, 142.0 - k * 20.0, 0.0, 32, 0.0);
        q.close(&r, &line(color, 3.5));
        q.edge(0.0, r[0], line(color, 3.0));
        q.edge(r[0], r[16], faded(color, 1.0, 0.28));
        q.face(&[0.0, r[0], r[1], r[2], r[3], r[4]], color, 0.16);
        q.add(
            r[0],
            1.0,
            0.0,
            "Orbit marker",
            Add {
                color,
                width: 11.0,
                rig: Some(world()),
                ..Add::default()
            },
        );
    }
    q.add(
        0.0,
        1.0,
        0.0,
        "Central hub",
        Add {
            width: 16.0,
            color: INK,
            ..Add::default()
        },
    );
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

pub(super) fn turbine() -> Built {
    let mut q = Kit::default();
    let b = q.basis_with(0.18, 0.55);
    let fixed = super::kit::Basis { frame: 0.0, ..b };
    let upper = q.ring(&fixed, 137.0, -33.0, 32, 0.0);
    let lower = q.ring(&fixed, 137.0, 33.0, 32, 0.0);
    q.close(&upper, &line(INK, 3.0));
    q.close(&lower, &line(INK, 2.0));
    for i in (0..32).step_by(4) {
        q.edge(upper[i], lower[i], line(PALE, 2.0));
        let j = (i + 4) % 32;
        q.face(&[upper[i], upper[j], lower[j], lower[i]], BLUE, 0.05);
    }
    for i in 0..8 {
        let a = i as f64 * TAU / 8.0;
        let ids = [
            q.vertex(&b, 30.0, a, 0.0),
            q.vertex(&b, 117.0, a + 0.12, 0.0),
            q.vertex(&b, 109.0, a + 0.55, 0.0),
            q.vertex(&b, 32.0, a + 0.39, 0.0),
        ];
        let color = if i % 2 == 1 { CYAN } else { BLUE };
        q.face(&ids, color, 0.65);
        q.close(&ids, &line(color, 2.2));
    }
    let hub = q.ring(&fixed, 29.0, 0.0, 24, 0.0);
    q.close(&hub, &line(INK, 2.5));
    q.face(&hub, INK, 0.92);
    let mark = q.vertex(&b, 20.0, 0.0, 0.0);
    q.edge(0.0, mark, line(ORANGE, 3.0));
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}
