//! Working mechanisms of the native rig evaluator: gears, a fan, a folding screen, a crate and a conveyor. They only
//! author ordinary segments, fills and constraints; there is no example-only solver.

use std::f64::consts::PI;

use super::kit::{follow, obj, s, world, Add, Edge, Kit, Rgb, Rig, TAU};
use super::{n, Built};

const INK: Rgb = [38.0, 57.0, 75.0];
const BLUE: Rgb = [29.0, 143.0, 204.0];
const CYAN: Rgb = [62.0, 190.0, 191.0];
const ORANGE: Rgb = [236.0, 155.0, 61.0];
const PALE: Rgb = [220.0, 235.0, 240.0];
const PAPER: Rgb = [245.0, 248.0, 250.0];
const WOOD: Rgb = [166.0, 110.0, 62.0];

/// `n * Math.PI / 180`.
fn rad(degrees: f64) -> f64 {
    degrees * PI / 180.0
}

/// `stretch(restLength = 100, source)`: Smart Stretch of a branch, from a slide position when `source` is given.
fn stretch(rest_length: f64, source: Option<&str>) -> styk_doc::Value {
    let mut entries = vec![
        ("restLength", n(rest_length)),
        ("min", n(0.0)),
        ("max", n(4.0)),
        ("width", s("keep")),
        ("branch", styk_doc::Value::Bool(true)),
    ];
    if let Some(source) = source {
        entries.push(("source", s(source)));
        entries.push(("restPosition", n(0.5)));
    }
    obj(&entries)
}

/// `lock(reference, multiplier, angle = 0, restAngle = 0)`: an angle lock to another segment's rotation.
fn lock(reference: f64, multiplier: f64, angle: f64, rest_angle: f64) -> styk_doc::Value {
    obj(&[
        ("mode", s("parent")),
        ("reference", n(reference)),
        ("multiplier", n(multiplier)),
        ("angle", n(angle)),
        ("restAngle", n(rest_angle)),
        ("figureRestAngle", n(0.0)),
    ])
}

/// `{mode: 'figure', angle, restAngle: 0, multiplier: 1}`.
fn figure_lock(angle: f64) -> styk_doc::Value {
    obj(&[
        ("mode", s("figure")),
        ("angle", n(angle)),
        ("restAngle", n(0.0)),
        ("multiplier", n(1.0)),
    ])
}

/// `fixed(angle)`: a segment held at a figure angle that stops instead of responding.
fn fixed(angle: f64) -> Rig {
    Rig::of(&[
        ("angleLock", figure_lock(angle)),
        ("response", obj(&[("mode", s("stop"))])),
    ])
}

fn stop() -> Rig {
    Rig::of(&[("response", obj(&[("mode", s("stop"))]))])
}

/// A zero-position connector from `anchor` toward `driver`, then parented to the driver: the driver's rotation, at the anchor.
fn frame_at(q: &mut Kit, anchor: f64, driver: f64, name: &str) -> f64 {
    let id = q.edge(
        anchor,
        driver,
        Edge {
            width: 0.0,
            position: 0.0,
            name: name.into(),
            ..Edge::default()
        },
    );
    q.seg(id).parent = driver;
    id
}

/// Twenty-four hidden spokes filled solid: a disc.
fn disc(q: &mut Kit, parent: f64, r: f64, color: Rgb) -> Vec<f64> {
    let ids: Vec<f64> = (0..24)
        .map(|i| q.add(parent, r, i as f64 * TAU / 24.0, "Hub", Add::default()))
        .collect();
    q.face(&ids, color, 1.0);
    ids
}

/// A rivet: a dot that stops instead of responding.
fn dot(q: &mut Kit, parent: f64, color: Rgb, size: f64) -> f64 {
    q.add(
        parent,
        0.0,
        0.0,
        "Rivet",
        Add {
            width: size,
            color,
            rig: Some(stop()),
            ..Add::default()
        },
    )
}

/// A fill over `ids` and its outline (`polygon(q, ids, color, {width = 2, opacity = 1, outline = ink})`).
fn polygon(q: &mut Kit, ids: &[f64], color: Rgb, width: f64, opacity: f64, outline: Rgb) {
    q.face(ids, color, opacity);
    q.close(
        ids,
        &Edge {
            color: outline,
            width,
            ..Edge::default()
        },
    );
}

fn stroke(color: Rgb, width: f64) -> Edge {
    Edge {
        color,
        width,
        ..Edge::default()
    }
}

fn hidden(position: f64) -> Edge {
    Edge {
        width: 0.0,
        position,
        ..Edge::default()
    }
}

pub(super) fn counter_rotating_gears() -> Built {
    let mut q = Kit::default();
    let origin = q.add(0.0, 0.0, 0.0, "Mount", Add::default());
    let left = q.add(origin, 80.0, PI, "Left axle", Add::default());
    let right = q.add(origin, 80.0, 0.0, "Right axle", Add::default());
    let drive = q.add(
        left,
        58.0,
        0.0,
        "Drive",
        Add {
            control: true,
            ..Add::default()
        },
    );
    let a = frame_at(&mut q, left, drive, "Drive frame");
    let mount = frame_at(&mut q, right, drive, "Counter-wheel mount");
    let reverse = q.add(
        mount,
        58.0,
        rad(15.0),
        "Counter rotation · -1",
        Add {
            rig: Some(Rig::of(&[("angleLock", lock(drive, -1.0, rad(15.0), 0.0))])),
            ..Add::default()
        },
    );
    let b = frame_at(&mut q, right, reverse, "Counter-wheel frame");
    for (f, color) in [(a, BLUE), (b, ORANGE)] {
        let teeth: Vec<f64> = (0..48)
            .map(|i| {
                q.add(
                    f,
                    [73.0, 86.0, 86.0, 73.0][i % 4],
                    (i as f64 + 0.5) * TAU / 48.0,
                    "Gear tooth",
                    Add::default(),
                )
            })
            .collect();
        polygon(&mut q, &teeth, color, 2.5, 1.0, INK);
        disc(&mut q, f, 58.0, PAPER);
        disc(&mut q, f, 17.0, INK);
        disc(&mut q, f, 7.0, PALE);
        for i in 0..3 {
            let start = q.add(f, 22.0, i as f64 * TAU / 3.0, "Spoke root", Add::default());
            let end = q.add(f, 51.0, i as f64 * TAU / 3.0, "Spoke tip", Add::default());
            q.edge(start, end, stroke(color, 12.0));
        }
        let pin = q.add(f, 44.0, 0.0, "Rotation marker", Add::default());
        dot(&mut q, pin, INK, 12.0);
        dot(&mut q, pin, PAPER, 5.0);
    }
    // A stationary mounting rail tells wheel rotation from figure rotation.
    let rail_a = q.add(origin, 135.0, PI, "Mount left", Add::default());
    let rail_b = q.add(origin, 135.0, 0.0, "Mount right", Add::default());
    q.edge(rail_a, rail_b, stroke(INK, 7.0));
    q.segments.last_mut().unwrap().z = -3.0;
    dot(&mut q, left, INK, 12.0);
    dot(&mut q, right, INK, 12.0);
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

pub(super) fn folding_fan() -> Built {
    let mut q = Kit::default();
    let pivot = q.add(0.0, 95.0, PI / 2.0, "Fan hinge", Add::default());
    let start = rad(-170.0);
    let drive = q.add(
        pivot,
        174.0,
        rad(-42.0),
        "Open",
        Add {
            control: true,
            ..Add::default()
        },
    );
    let frame = frame_at(&mut q, pivot, drive, "Shared hinge");
    let mut tips = Vec::new();
    for i in 0..9 {
        let tip = q.add(
            frame,
            174.0,
            start,
            format!("Rib {} · {}/8 rotation", i + 1, i),
            Add {
                rig: Some(Rig::of(&[(
                    "angleLock",
                    lock(drive, i as f64 / 8.0, start, start),
                )])),
                ..Add::default()
            },
        );
        tips.push(tip);
        if i > 0 {
            polygon(
                &mut q,
                &[pivot, tips[i - 1], tip],
                if i % 2 == 1 { BLUE } else { CYAN },
                1.5,
                1.0,
                [40.0, 109.0, 143.0],
            );
        }
        let inner = q.edge(
            pivot,
            tip,
            Edge {
                width: 0.0,
                position: 0.26,
                name: "Handle end".into(),
                ..Edge::default()
            },
        );
        q.edge(pivot, inner, stroke(WOOD, 5.0));
        let trim = q.edge(
            pivot,
            tip,
            Edge {
                width: 0.0,
                position: 0.9,
                name: "Trim anchor".into(),
                ..Edge::default()
            },
        );
        if i > 0 {
            let previous = q
                .find(&format!("Trim {}", i - 1))
                .expect("the previous rib's trim")
                .id;
            q.edge(previous, trim, stroke(PALE, 2.0));
        }
        q.seg(trim).name = format!("Trim {i}");
    }
    disc(&mut q, pivot, 11.0, WOOD);
    disc(&mut q, pivot, 4.0, PALE);
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

pub(super) fn accordion_screen() -> Built {
    let mut q = Kit::default();
    let base = q.add(0.0, 140.0, PI, "Left foot", Add::default());
    let depth = q.add(
        0.0,
        45.0,
        PI / 2.0,
        "Depth",
        Add {
            control: true,
            rig: Some(Rig::of(&[("stretch", stretch(100.0, None))])),
            ..Add::default()
        },
    );
    let drive = q.add(
        0.0,
        130.0,
        rad(38.0),
        "Fold",
        Add {
            control: true,
            ..Add::default()
        },
    );
    let mut bottoms = vec![base];
    let mut tops = vec![q.add(
        base,
        165.0,
        -PI / 2.0,
        "Top hinge",
        Add {
            rig: Some(fixed(-PI / 2.0)),
            ..Add::default()
        },
    )];
    for i in 0..4 {
        let mount = frame_at(&mut q, bottoms[i], drive, &format!("Panel {} hinge", i + 1));
        let way = if i % 2 == 1 { "reverse" } else { "forward" };
        let axis = q.add(
            mount,
            0.0,
            0.0,
            format!("Panel {} · {way} fold", i + 1),
            Add {
                rig: Some(Rig::of(&[(
                    "angleLock",
                    lock(drive, if i % 2 == 1 { -1.0 } else { 1.0 }, 0.0, 0.0),
                )])),
                ..Add::default()
            },
        );
        let rig = Rig::of(&[
            ("follow", follow(depth, "stretch", 1.0)),
            ("response", obj(&[("multiplier", n(1.0))])),
        ]);
        let next = q.add(
            axis,
            91.0,
            0.0,
            "Projected panel width",
            Add {
                rig: Some(rig),
                ..Add::default()
            },
        );
        bottoms.push(next);
        let top = q.add(
            next,
            165.0,
            -PI / 2.0,
            "Rigid upright",
            Add {
                rig: Some(fixed(-PI / 2.0)),
                ..Add::default()
            },
        );
        tops.push(top);
        polygon(
            &mut q,
            &[bottoms[i], next, top, tops[i]],
            if i % 2 == 1 { PALE } else { CYAN },
            3.0,
            1.0,
            INK,
        );
        let l = q.edge(bottoms[i], tops[i], hidden(0.16));
        let r = q.edge(next, top, hidden(0.16));
        q.edge(l, r, stroke(INK, 2.0));
        let l2 = q.edge(bottoms[i], tops[i], hidden(0.84));
        let r2 = q.edge(next, top, hidden(0.84));
        q.edge(l2, r2, stroke(INK, 2.0));
        dot(&mut q, top, ORANGE, 7.0);
    }
    for point in [bottoms[0], *bottoms.last().unwrap()] {
        let a = q.add(
            point,
            10.0,
            PI,
            "Foot left",
            Add {
                rig: Some(fixed(PI)),
                ..Add::default()
            },
        );
        let b = q.add(
            point,
            10.0,
            0.0,
            "Foot right",
            Add {
                rig: Some(fixed(0.0)),
                ..Add::default()
            },
        );
        q.edge(a, b, stroke(INK, 6.0));
    }
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

pub(super) fn expanding_crate() -> Built {
    let mut q = Kit::default();
    let origin = q.add(0.0, 0.0, 0.0, "Crate origin", Add::default());
    let drive = q.add(
        origin,
        90.0,
        0.0,
        "Expand",
        Add {
            control: true,
            rig: Some(Rig::of(&[
                ("stretch", stretch(100.0, None)),
                ("angleLock", figure_lock(0.0)),
            ])),
            ..Add::default()
        },
    );
    let frame = frame_at(&mut q, origin, drive, "Expansion frame");
    let front: Vec<f64> = [
        [-105.0, -68.0],
        [105.0, -68.0],
        [105.0, 68.0],
        [-105.0, 68.0],
    ]
    .into_iter()
    .map(|[x, y]| {
        q.add(
            frame,
            styk_math::hypot(x, y),
            styk_math::atan2(y, x),
            "Front corner",
            Add {
                rig: Some(Rig::of(&[("response", obj(&[("multiplier", n(1.0))]))])),
                ..Add::default()
            },
        )
    })
    .collect();
    let back: Vec<f64> = front
        .iter()
        .map(|p| {
            q.add(
                *p,
                74.0,
                rad(-38.0),
                "Depth · reset / -1",
                Add {
                    rig: Some(Rig::of(&[(
                        "response",
                        obj(&[
                            ("multiplier", n(-1.0)),
                            ("reset", styk_doc::Value::Bool(true)),
                        ]),
                    )])),
                    ..Add::default()
                },
            )
        })
        .collect();
    polygon(
        &mut q,
        &[front[0], front[1], back[1], back[0]],
        CYAN,
        2.0,
        0.88,
        INK,
    );
    polygon(
        &mut q,
        &[front[1], front[2], back[2], back[1]],
        BLUE,
        2.0,
        0.86,
        INK,
    );
    polygon(&mut q, &front, [220.0, 163.0, 83.0], 3.0, 1.0, INK);
    for t in [0.27, 0.73] {
        let top = q.edge(front[0], front[1], hidden(t));
        let bottom = q.edge(front[3], front[2], hidden(t));
        q.edge(top, bottom, stroke(WOOD, 10.0));
    }
    for p in front.clone() {
        dot(&mut q, p, INK, 11.0);
        dot(&mut q, p, PALE, 4.0);
    }
    let center = q.edge(front[0], front[2], hidden(0.5));
    let plate = q.add(
        center,
        0.0,
        0.0,
        "Rigid latch",
        Add {
            width: 22.0,
            color: INK,
            rig: Some(stop()),
            ..Add::default()
        },
    );
    dot(&mut q, plate, ORANGE, 6.0);
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}

pub(super) fn perspective_conveyor() -> Built {
    let mut q = Kit::default();
    let origin = q.add(0.0, 0.0, 0.0, "Entry", Add::default());
    let vanishing = q.add(
        origin,
        245.0,
        rad(-22.0),
        "Direction",
        Add {
            control: true,
            ..Add::default()
        },
    );
    let travel = q.edge(
        origin,
        vanishing,
        Edge {
            width: 0.0,
            position: 0.42,
            control: true,
            name: "Travel".into(),
            ..Edge::default()
        },
    );
    q.seg(travel)
        .rig()
        .set("stretch", stretch(245.0, Some("slide")));
    let corners = [
        [-90.0, -100.0],
        [90.0, -100.0],
        [90.0, 100.0],
        [-90.0, 100.0],
    ];
    let entrance: Vec<f64> = corners
        .iter()
        .map(|&[x, y]| {
            q.add(
                origin,
                styk_math::hypot(x, y),
                styk_math::atan2(y, x),
                "Entry corner",
                Add::default(),
            )
        })
        .collect();
    q.close(&entrance, &stroke(INK, 3.0));
    for p in &entrance {
        q.edge(
            *p,
            vanishing,
            Edge {
                color: BLUE,
                width: 1.5,
                opacity: 0.48,
                ..Edge::default()
            },
        );
    }
    let make_frame = |q: &mut Kit, slider: f64, color: Rgb, width: f64, fill: bool| -> Vec<f64> {
        let points: Vec<f64> = corners
            .iter()
            .map(|&[x, y]| {
                let angle = styk_math::atan2(y, x);
                let response = obj(&[
                    ("multiplier", n(-1.0)),
                    ("reset", styk_doc::Value::Bool(true)),
                ]);
                let mut rig = world();
                rig.set("response", response);
                rig.set("angleLock", figure_lock(angle));
                q.add(
                    slider,
                    styk_math::hypot(x, y) / 2.0,
                    angle,
                    "Projected cargo corner",
                    Add {
                        rig: Some(rig),
                        ..Add::default()
                    },
                )
            })
            .collect();
        if fill {
            q.face(&points, color, 0.12);
        }
        q.close(&points, &stroke(color, width));
        points
    };
    for position in [0.22, 0.7, 0.86] {
        let station = q.edge(
            origin,
            vanishing,
            Edge {
                width: 0.0,
                position,
                name: "Depth station".into(),
                ..Edge::default()
            },
        );
        q.seg(station)
            .rig()
            .set("stretch", stretch(245.0, Some("slide")));
        make_frame(&mut q, station, BLUE, 1.5, false);
    }
    make_frame(&mut q, travel, ORANGE, 6.0, true);
    dot(&mut q, travel, ORANGE, 10.0);
    let strip_a = q.edge(entrance[3], vanishing, hidden(0.18));
    let strip_b = q.edge(entrance[2], vanishing, hidden(0.18));
    q.face(&[entrance[3], entrance[2], strip_b, strip_a], BLUE, 0.08);
    Built {
        kit: q,
        projection: None,
        sliders: None,
    }
}
