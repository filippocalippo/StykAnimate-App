//! Small constraint rigs the regression suite and the benchmarks open: a slider, a piston, telescoping panels, a muscle,
//! a mouth and nested connectors. Their segments are listed outright; the document colours them from a palette.

use std::f64::consts::PI;

use super::kit::{follow, obj, s, Rig, Seg};
use super::n;

/// `line(id, parent, length, angle = 0, width = 6, name = '', rig)`.
fn line(
    id: f64,
    parent: f64,
    length: f64,
    angle: f64,
    width: f64,
    name: &str,
    rig: Option<Rig>,
) -> Seg {
    Seg {
        id,
        parent,
        length,
        angle,
        thickness: width,
        primitive: 0.0,
        aux: 0.0,
        flags: 0.0,
        kind: "line",
        color: [13.0, 153.0, 255.0],
        transparency: 0.0,
        visible: width > 0.0,
        z: id,
        name: name.into(),
        rig,
    }
}

/// `connector(id, a, b, span, angle = 0, width = 5, name = 'Connector', position = .5)`.
fn connector(id: f64, a: f64, b: f64, span: f64, angle: f64, width: f64, name: &str) -> Seg {
    let rig = Rig::of(&[(
        "connector",
        obj(&[("start", n(a)), ("end", n(b)), ("restLength", n(span))]),
    )]);
    line(id, a, 0.5, angle, width, name, Some(rig))
}

/// `stretch(restLength, width = 'keep')`.
fn stretch(rest_length: f64, width: &str) -> styk_doc::Value {
    obj(&[
        ("restLength", n(rest_length)),
        ("min", n(0.0)),
        ("max", n(8.0)),
        ("width", s(width)),
    ])
}

/// `follower(driver, mode = 'stretch', influence = 1)`.
fn follower(driver: f64, mode: &str) -> Option<Rig> {
    Some(Rig::of(&[("follow", follow(driver, mode, 1.0))]))
}

fn stretching(rest_length: f64) -> Option<Rig> {
    Some(Rig::of(&[("stretch", stretch(rest_length, "keep"))]))
}

pub(super) fn sliding_carriage() -> Vec<Seg> {
    vec![
        line(1.0, 0.0, 120.0, PI, 0.0, "Rail start", None),
        line(2.0, 0.0, 120.0, 0.0, 0.0, "Rail end", None),
        connector(3.0, 1.0, 2.0, 240.0, 0.0, 4.0, "Rail · slide me"),
        line(4.0, 3.0, 30.0, -PI / 2.0, 16.0, "Carriage stem", None),
        line(5.0, 4.0, 35.0, 0.0, 22.0, "Carriage body", None),
        line(6.0, 4.0, 35.0, PI, 22.0, "Carriage body", None),
    ]
}

pub(super) fn articulated_piston() -> Vec<Seg> {
    vec![
        line(1.0, 0.0, 100.0, PI, 0.0, "Fixed mount", None),
        line(2.0, 0.0, 100.0, -0.7, 8.0, "Crank", None),
        connector(3.0, 1.0, 2.0, 187.87, -0.35, 8.0, "Piston rod"),
        line(4.0, 3.0, 48.0, -0.35, 22.0, "Sleeve", None),
        line(5.0, 3.0, 8.0, -0.35 + PI / 2.0, 30.0, "Seal", None),
    ]
}

pub(super) fn telescoping_panels() -> Vec<Seg> {
    vec![
        line(
            1.0,
            0.0,
            180.0,
            0.0,
            0.0,
            "Extension · stretch me",
            stretching(180.0),
        ),
        line(
            2.0,
            1.0,
            60.0,
            PI,
            0.0,
            "Spacing A",
            follower(1.0, "stretch"),
        ),
        line(3.0, 2.0, 45.0, 0.0, 30.0, "Panel A", follower(1.0, "rigid")),
        line(
            4.0,
            2.0,
            60.0,
            PI,
            0.0,
            "Spacing B",
            follower(1.0, "stretch"),
        ),
        line(5.0, 4.0, 45.0, 0.0, 30.0, "Panel B", follower(1.0, "rigid")),
        line(
            6.0,
            4.0,
            60.0,
            PI,
            0.0,
            "Spacing C",
            follower(1.0, "stretch"),
        ),
        line(7.0, 6.0, 45.0, 0.0, 30.0, "Panel C", follower(1.0, "rigid")),
    ]
}

pub(super) fn flexing_muscle() -> Vec<Seg> {
    let mut c = connector(3.0, 0.0, 2.0, 160.0, 0.0, 0.0, "Muscle driver");
    c.rig().set("stretch", stretch(160.0, "inverse"));
    vec![
        line(1.0, 0.0, 80.0, 0.0, 6.0, "Upper arm", None),
        line(2.0, 1.0, 80.0, 0.0, 6.0, "Forearm · bend me", None),
        c,
        line(4.0, 3.0, 55.0, PI, 22.0, "Muscle", follower(3.0, "stretch")),
        line(
            5.0,
            3.0,
            55.0,
            0.0,
            22.0,
            "Muscle",
            follower(3.0, "stretch"),
        ),
    ]
}

pub(super) fn stretchy_mouth() -> Vec<Seg> {
    let mut c = connector(3.0, 1.0, 2.0, 160.0, 0.0, 5.0, "Mouth span");
    c.rig().set("stretch", stretch(160.0, "keep"));
    vec![
        line(1.0, 0.0, 80.0, PI, 0.0, "Left corner", None),
        line(
            2.0,
            0.0,
            80.0,
            0.0,
            0.0,
            "Right corner · stretch me",
            stretching(80.0),
        ),
        c,
        line(
            4.0,
            3.0,
            65.0,
            PI + 0.18,
            7.0,
            "Upper lip left",
            follower(3.0, "stretch"),
        ),
        line(
            5.0,
            3.0,
            65.0,
            -0.18,
            7.0,
            "Upper lip right",
            follower(3.0, "stretch"),
        ),
        line(
            6.0,
            3.0,
            28.0,
            PI,
            0.0,
            "Tooth offset",
            follower(3.0, "stretch"),
        ),
        line(
            7.0,
            6.0,
            15.0,
            PI / 2.0,
            12.0,
            "Rigid tooth",
            follower(3.0, "rigid"),
        ),
    ]
}

pub(super) fn nested_curve_controls() -> Vec<Seg> {
    vec![
        line(1.0, 0.0, 120.0, PI, 0.0, "Point A", None),
        line(2.0, 0.0, 125.0, -PI / 2.0, 0.0, "Point B", None),
        line(3.0, 0.0, 120.0, 0.0, 0.0, "Point C", None),
        connector(4.0, 1.0, 2.0, 173.277, -0.805, 3.0, "A–B interpolation"),
        connector(5.0, 2.0, 3.0, 173.277, 0.805, 3.0, "B–C interpolation"),
        connector(6.0, 4.0, 5.0, 120.0, 0.0, 5.0, "Nested connector"),
        line(7.0, 6.0, 12.0, -PI / 2.0, 18.0, "Attached marker", None),
    ]
}
