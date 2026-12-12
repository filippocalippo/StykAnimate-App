//! Box figures read into typed views (docs/engine/boxes.md): the figure's `_styk.box`, each segment's `_stykBox` and each
//! pose's `_stykBox`, the box model a reader of game art hands over, what is worked out once per definition (face pictures,
//! corners, the order of the parts, ink), records that do not make sense left out with a note, and a pose's box held
//! between keys in both tweens. The document is made by the test (`support/boxes.rs`): nothing of any game.

use std::sync::Arc;

use styk_doc::Value;
use styk_eval::boxes::{self, Face, FaceRect, Uv};
use styk_eval::doc::{Document, Figure};
use styk_eval::load::Loader;
use styk_eval::records::Records;

#[path = "support/boxes.rs"]
mod support;
use support::*;

// ------------------------------------------------------------------ helpers

fn load(tree: &Value) -> Document {
    styk_eval::from_value(tree, "boxes").expect("the document converts")
}

fn figure(doc: &Document, id: u32) -> &Arc<Figure> {
    doc.figure(id).expect("the figure")
}

fn segment<'a>(figure: &'a Figure, id: u32) -> &'a styk_eval::doc::Segment {
    figure.segments.iter().find(|s| s.id == id).expect("the segment")
}

fn part(figure: &Figure, id: u32) -> &Arc<boxes::Part> {
    segment(figure, id).box_part.as_ref().expect("a box part")
}

/// The value at `path` (keys and array indexes joined by `/`) of `tree`, to change; a missing key is added as `null`.
fn at<'a>(tree: &'a mut Value, path: &str) -> &'a mut Value {
    let mut node = tree;
    for step in path.split('/') {
        node = match step.parse::<usize>() {
            Ok(index) => node.make_arr().expect("an array").get_mut(index).expect("an element"),
            Err(_) => {
                let object = node.make_obj().unwrap_or_else(|| panic!("{step} of {path} is not in an object"));
                if !object.contains(step) {
                    object.set(step, Value::Null);
                }
                object.get_mut(step).expect("just set")
            }
        };
    }
    node
}

fn json(text: &str) -> Value {
    styk_doc::json::parse(text.as_bytes()).expect("JSON")
}

fn rect(u: f64, v: f64, w: f64, h: f64) -> Option<FaceRect> {
    Some(FaceRect { u, v, w, h })
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12)
}

// ------------------------------------------------------------------ reading

#[test]
fn a_box_figure_reads_into_typed_views() {
    let doc = load(&tree(BLANK_PNG));
    assert!(doc.notes.is_empty(), "{:?}", doc.notes);
    let figure = figure(&doc, FIGURE);
    let boxed = figure.box_figure.as_ref().expect("a box figure");
    assert!(!figure.is_direct_drawable(), "the plain fast path would replace box faces with segments");
    assert_eq!((boxed.version, boxed.unit, boxed.steps, boxed.texture, boxed.asset), (1, 4.0, 8, [64, 64], Some(0)));
    // Parent before child: the body, its four children in record order, then the hand below the right arm.
    let ids: Vec<u32> = boxed.order.iter().map(|&i| figure.segments[i as usize].id).collect();
    assert_eq!(ids, [BODY, HEAD, RIGHT_ARM, LEFT_ARM, TAIL, RIGHT_HAND]);
    assert_eq!(boxed.parent, [u32::MAX, 0, 0, 0, 0, 2]);
    assert_eq!(boxed.cube_start, [0, 1, 3, 4, 5, 6, 6]);
    assert!(boxed.ink().is_none(), "ink needs the decoded texture");
    assert!(figure.segments.iter().all(|s| s.box_part.is_some()));
    let plain = doc.figure(PLAIN_FIGURE).unwrap();
    assert!(plain.box_figure.is_none() && plain.segments.iter().all(|s| s.box_part.is_none()));

    let body = part(figure, BODY);
    assert_eq!((body.pivot, body.end, body.rest, body.node), ([0.0, 12.0, 0.0], [0.0, 24.0, 0.0], [0.0; 3], false));
    assert_eq!(body.rest_matrix, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    let hand = part(figure, RIGHT_HAND);
    assert!(hand.node && hand.cubes.is_empty() && hand.end == hand.pivot);

    // The box layout of the head, by face: front, back, right, left, top, bottom.
    let head = part(figure, HEAD);
    assert_eq!(head.cubes[0].uv, Uv::Layout([0.0, 0.0]));
    assert_eq!(head.cubes[0].faces, [rect(8., 8., 8., 8.), rect(24., 8., 8., 8.), rect(0., 8., 8., 8.), rect(16., 8., 8., 8.), rect(8., 0., 8., 8.), rect(16., 0., 8., 8.)]);
    // The second layer lies on the head, at its place and size, with pictures of its own.
    let hat = &head.cubes[1];
    assert_eq!((hat.layer, hat.under), (1, Some(0)));
    assert_eq!(hat.corners, head.cubes[0].corners);
    assert_eq!(hat.faces[Face::Front as usize], rect(40., 8., 8., 8.));

    // Mirrored: the right and left pictures change places and every picture is flipped left to right.
    let right = &part(figure, RIGHT_ARM).cubes[0];
    assert_eq!(right.faces, [rect(44., 20., 4., 12.), rect(52., 20., 4., 12.), rect(40., 20., 4., 12.), rect(48., 20., 4., 12.), rect(44., 16., 4., 4.), rect(48., 16., 4., 4.)]);
    let left = &part(figure, LEFT_ARM).cubes[0];
    assert!(left.mirror);
    assert_eq!(left.faces, [rect(48., 20., -4., 12.), rect(56., 20., -4., 12.), rect(52., 20., -4., 12.), rect(44., 20., -4., 12.), rect(48., 16., -4., 4.), rect(52., 16., -4., 4.)]);

    // A picture per face: an absent face is not drawn, a negative size flips.
    let tail = part(figure, TAIL);
    let cube = &tail.cubes[0];
    assert!(matches!(cube.uv, Uv::Faces(_)));
    assert_eq!(cube.faces, [None, rect(0., 32., 2., 2.), None, rect(4., 32., 4., 2.), rect(2., 36., 2., -4.), None]);
    // The cube's own rotation, 45° about Z through its pivot, turns its corners; corner 0 is the minimum corner.
    let half = std::f64::consts::SQRT_2;
    assert!(close(cube.corners[0], [0.0, 11.0 - half, -6.0]), "{:?}", cube.corners[0]);
    assert!(close(cube.corners[3], [0.0, 11.0 + half, -6.0]), "{:?}", cube.corners[3]);
    // The rest orientation: −30° about X.
    let (c, s) = (3f64.sqrt() / 2.0, 0.5);
    let m = tail.rest_matrix;
    assert!(close(m[0], [1.0, 0.0, 0.0]) && close(m[1], [0.0, c, s]) && close(m[2], [0.0, -s, c]), "{m:?}");
}

#[test]
fn face_corners_place_each_picture_as_the_layout_says() {
    // A unit cube: corner `i` has 1 on each axis whose bit is set.
    let corner = |i: u8| [(i & 1) as f64, (i >> 1 & 1) as f64, (i >> 2 & 1) as f64];
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let outward = [[0., 0., 1.], [0., 0., -1.], [-1., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., -1., 0.]];
    for face in Face::ALL {
        let [ul, ur, _, ll] = face.corners().map(corner);
        // Down the picture × across it points out of a face seen upright from outside.
        let normal = cross(sub(ll, ul), sub(ur, ul));
        let expected = outward[face as usize];
        if face == Face::Bottom {
            // Placed as the top is: seen from below, mirrored.
            assert_eq!(normal, expected.map(|n: f64| -n), "{face:?}");
        } else {
            assert_eq!(normal, expected, "{face:?}");
        }
    }
    // The strip right, front, left, back reads left to right around the character: each picture's right edge is the next one's left edge.
    let edge = |face: Face, right: bool| {
        let c = face.corners();
        if right { [c[1], c[2]] } else { [c[0], c[3]] }
    };
    for (a, b) in [(Face::Right, Face::Front), (Face::Front, Face::Left), (Face::Left, Face::Back), (Face::Back, Face::Right)] {
        assert_eq!(edge(a, true), edge(b, false), "{a:?} → {b:?}");
    }
    // The top's lower edge is the front's upper edge; the bottom's lower edge is the front's lower edge, left to right as the top.
    let top = Face::Top.corners();
    let front = Face::Front.corners();
    let bottom = Face::Bottom.corners();
    assert_eq!([top[3], top[2]], [front[0], front[1]]);
    assert_eq!([bottom[3], bottom[2]], [front[3], front[2]]);
    assert_eq!(Face::from_name("left"), Some(Face::Left));
    assert_eq!(Face::ALL.map(Face::bit).iter().fold(0, |a, b| a | b), boxes::ALL_FACES);
}

#[test]
fn the_box_model_reads_into_the_parts_a_figure_stores() {
    let model = boxes::parse_model(&json(MODEL)).expect("the model reads");
    assert_eq!((model.version, model.name.as_str(), model.texture, model.steps), (1, "Test character", [64, 64], 8));
    let ids: Vec<&str> = model.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["body", "head", "rightArm", "leftArm", "rightHand", "tail"]);
    assert_eq!(model.parts.iter().map(|p| p.parent).collect::<Vec<_>>(), [None, Some(0), Some(0), Some(0), Some(2), Some(0)]);
    assert_eq!(model.parts[4].name, "Right hand");
    // Everything a part holds is what its segment stores.
    let doc = load(&tree(BLANK_PNG));
    let figure = figure(&doc, FIGURE);
    for (model_part, id) in model.parts.iter().zip([BODY, HEAD, RIGHT_ARM, LEFT_ARM, RIGHT_HAND, TAIL]) {
        assert_eq!(*model_part.part, **part(figure, id), "{}", model_part.id);
    }
}

#[test]
fn a_box_model_that_does_not_make_sense_is_refused_with_the_reason() {
    let base = json(MODEL);
    let change = |path: &str, value: &str| {
        let mut model = base.clone();
        *at(&mut model, path) = json(value);
        model
    };
    let many_parts = {
        let mut model = base.clone();
        let parts = at(&mut model, "parts").make_arr().unwrap();
        let body = parts[0].clone();
        parts.clear();
        for at in 0..=boxes::MAX_PARTS {
            let mut part = body.as_obj().unwrap().clone();
            part.set("id", Value::str(&format!("p{at}")));
            parts.push(Value::object(part));
        }
        model
    };
    let many_cubes = {
        let mut model = base.clone();
        let cube = at(&mut model, "parts/0/cubes/0").clone();
        *at(&mut model, "parts/0/cubes") = Value::array(vec![cube; boxes::MAX_CUBES_PER_PART + 1]);
        model
    };
    let swapped = {
        let mut model = base.clone();
        at(&mut model, "parts").make_arr().unwrap().swap(0, 1);
        model
    };
    let cases: Vec<(Value, &str)> = vec![
        (change("version", "2"), "version 2"),
        (change("steps", "12"), "not 8 or 16"),
        (change("texture", r#"{"w":32,"h":32}"#), "outside the 32×32 texture"),
        (change("texture", r#"{"w":2048,"h":64}"#), "from 1 to 1024"),
        (change("parts/1/parent", r#""nobody""#), "which is not a part before it"),
        (swapped, "which is not a part before it"),
        (change("parts/2/id", r#""body""#), "two parts are called"),
        (change("parts/0/cubes/0/size", "[8,-1,4]"), "negative size"),
        (change("parts/0/cubes/0/origin", "[1e300,0,0]"), "not within"),
        (change("parts/0/cubes/0/uv", r#""up""#), "neither [u, v] nor"),
        (change("parts/4/cubes", r#"[{"origin":[0,0,0],"size":[1,1,1],"uv":[0,0]}]"#), "a node has cubes"),
        (change("parts/1/cubes/0/layer", "1"), "second layer over no cube"),
        (change("parts/1/cubes/1/layer", "2"), "layer is not 0 or 1"),
        (change("parts/3/cubes/0/mirror", r#""yes""#), "not true or false"),
        (change("parts/5/cubes/0/uv/top/size", "[2,40]"), "outside"),
        (many_parts, "more than 256 parts"),
        (many_cubes, "more than 64 cubes"),
    ];
    for (model, reason) in cases {
        let error = boxes::parse_model(&model).expect_err(reason);
        assert!(error.contains(reason), "{error:?} should say {reason:?}");
    }
}

// ------------------------------------------------------------------ what does not make sense is left out

#[test]
fn a_box_figure_that_does_not_make_sense_is_left_out_and_noted() {
    let base = tree(BLANK_PNG);
    let cases: Vec<(&str, Box<dyn Fn(&mut Value)>)> = vec![
        ("hangs from segment 99", Box::new(|t| *at(t, "figure_types/0/segments/1/parent_id") = Value::Num(99.0))),
        ("ring of segments", Box::new(|t| *at(t, "figure_types/0/segments/0/parent_id") = Value::Num(TAIL as f64))),
        ("not within", Box::new(|t| *at(t, "figure_types/0/segments/1/_stykBox/cubes/0/size/0") = Value::Num(f64::INFINITY))),
        ("not within", Box::new(|t| *at(t, "figure_types/0/segments/1/_stykBox/pivot/2") = Value::Num(f64::NAN))),
        ("outside the 64×64 texture", Box::new(|t| *at(t, "figure_types/0/segments/1/_stykBox/cubes/0/uv") = json("[60,60]"))),
        ("more than 64 cubes", Box::new(|t| {
            let cube = at(t, "figure_types/0/segments/0/_stykBox/cubes/0").clone();
            *at(t, "figure_types/0/segments/0/_stykBox/cubes") = Value::array(vec![cube; 65]);
        })),
        ("from 1 to 1024", Box::new(|t| *at(t, "figure_types/0/_styk/box/texture/w") = Value::Num(2048.0))),
        ("not 8 or 16", Box::new(|t| *at(t, "figure_types/0/_styk/box/steps") = Value::Num(12.0))),
        ("version 2", Box::new(|t| *at(t, "figure_types/0/_styk/box/version") = Value::Num(2.0))),
        ("not a positive number", Box::new(|t| *at(t, "figure_types/0/_styk/box/unit") = Value::Num(0.0))),
        ("not an image segment", Box::new(|t| *at(t, "figure_types/0/segments/2/primitive_code") = Value::Num(0.0))),
        ("another picture", Box::new(|t| *at(t, "figure_types/0/segments/3/extra_u16") = Value::Num(1.0))),
        ("its figure is not a box figure", Box::new(|t| { at(t, "figure_types/0/_styk").make_obj().unwrap().remove("box"); })),
        ("not a record", Box::new(|t| *at(t, "figure_types/0/segments/5/_stykBox") = Value::Num(3.0))),
        ("more than 256 parts", Box::new(|t| {
            let first = at(t, "figure_types/0/segments/0").clone();
            let segments = at(t, "figure_types/0/segments").make_arr().unwrap();
            segments.truncate(1);
            for id in 2..=(boxes::MAX_PARTS as u32 + 1) {
                let mut segment = first.as_obj().unwrap().clone();
                segment.set("segment_id", Value::Num(id as f64));
                segment.set("parent_id", Value::Num(1.0));
                segments.push(Value::object(segment));
            }
        })),
    ];
    for (reason, change) in cases {
        let mut tree = base.clone();
        change(&mut tree);
        let doc = load(&tree);
        let figure = figure(&doc, FIGURE);
        assert!(figure.box_figure.is_none() && figure.segments.iter().all(|s| s.box_part.is_none()), "{reason}: still a box figure");
        assert!(doc.notes.iter().any(|note| note.starts_with("figure 7: its boxes are left out") && note.contains(reason)), "{reason}: {:?}", doc.notes);
        // Nothing else is touched: the figure is still there, as are the poses and the plain figure.
        assert_eq!((doc.keyframes.len(), doc.figures.len()), (2, 2), "{reason}");
        assert_eq!(doc.keyframes[0].objects.len(), 2, "{reason}");
        let _ = styk_eval::prepare(doc).evaluate(5.0);
    }
}

#[test]
fn a_box_pose_reads_and_one_that_does_not_make_sense_is_left_out() {
    let doc = load(&tree(BLANK_PNG));
    let pose = |key: usize| doc.keyframes[key].objects[0].box_pose.clone().expect("a box pose");
    let a = pose(0);
    assert_eq!((a.facing, a.steps), (0.0, None));
    assert_eq!(a.part(HEAD), boxes::PartPose { turn: 45.0, tilt: 0.0, offset: [1.5, -2.0] });
    assert_eq!(a.part(TAIL), boxes::PartPose { turn: 0.0, tilt: -22.5, ..Default::default() });
    assert_eq!(a.part(BODY), boxes::PartPose::default());
    let b = pose(1);
    assert_eq!((b.facing, b.steps, b.parts.keys().copied().collect::<Vec<_>>()), (90.0, Some(16), vec![HEAD, RIGHT_ARM]));
    let boxed = figure(&doc, FIGURE).box_figure.as_ref().unwrap();
    assert_eq!((a.steps_in(boxed), b.steps_in(boxed)), (8, 16));
    assert!(doc.keyframes[0].objects[1].box_pose.is_none());

    for (pose, reason) in [
        (r#"{"facing":"x"}"#, "facing is not a finite number"),
        (r#"{"steps":12}"#, "not 8 or 16"),
        (r#"{"parts":{"abc":{}}}"#, "not a segment id"),
        (r#"{"parts":{"02":{}}}"#, "not a segment id"),
        (r#"{"parts":{"2":{"turn":"x"}}}"#, "turn is not a finite number"),
        (r#"{"parts":{"2":{"offset":[1]}}}"#, "offset of part 2 is not two numbers"),
        (r#"{"parts":{"2":{"offset":"x"}}}"#, "offset of part 2 is not two numbers"),
        (r#"{"parts":{"2":{"offset":[0,1e9]}}}"#, "offset of part 2 is not within 10000 texels"),
        (r#"{"parts":{"2":{"offset":[1,"x"]}}}"#, "offset of part 2 is not two numbers"),
        (r#"{"parts":{"2":5}}"#, "is not a record"),
        (r#"{"parts":[]}"#, "parts are not a record"),
        (r#"5"#, "not a record"),
    ] {
        let mut tree = tree(BLANK_PNG);
        *at(&mut tree, "keyframes/0/objects/0/_stykBox") = json(pose);
        let doc = load(&tree);
        let object = &doc.keyframes[0].objects[0];
        assert!(object.box_pose.is_none(), "{pose}");
        assert!(doc.notes.iter().any(|n| n.starts_with("object 1: its box pose is left out") && n.contains(reason)), "{pose}: {:?}", doc.notes);
        assert_eq!(object.root, [100.0, 200.0], "{pose}: the rest of the pose is read");
    }
    let limit = {
        let parts: Vec<String> = (1..=boxes::MAX_PARTS as u32 + 1).map(|id| format!(r#""{id}":{{}}"#)).collect();
        format!(r#"{{"parts":{{{}}}}}"#, parts.join(","))
    };
    assert!(boxes::parse_pose(&json(&limit)).unwrap_err().contains("more than 256"));
    // `null` is no box pose, and nothing to note.
    let mut tree = tree(BLANK_PNG);
    *at(&mut tree, "keyframes/0/objects/0/_stykBox") = Value::Null;
    let doc = load(&tree);
    assert!(doc.keyframes[0].objects[0].box_pose.is_none() && doc.notes.is_empty());
}

#[test]
fn a_view_is_the_nearest_step_of_the_stored_angle() {
    assert_eq!([0.0, 22.4, 22.5, 45.0, 90.0, 180.0, 359.0, 360.0, -45.0, -22.5, 720.0 + 45.0].map(|a| boxes::step_index(a, 8)), [0, 0, 1, 1, 2, 4, 0, 0, 7, 7, 1]);
    assert_eq!([11.25, 22.5, -11.25, 337.5].map(|a| boxes::step_index(a, 16)), [1, 1, 15, 15]);
    assert_eq!([f64::NAN, f64::INFINITY, 1e300].map(|a| boxes::step_index(a, 8)), [0, 0, boxes::step_index(1e300, 8)]);
    assert!(boxes::step_index(-1e300, 16) < 16);
}

// ------------------------------------------------------------------ held between keys

#[test]
fn a_pose_box_is_held_between_keys_in_the_typed_tween() {
    let tree = tree(BLANK_PNG);
    let prepared = styk_eval::prepare(load(&tree));
    let a = prepared.doc.keyframes[0].objects[0].box_pose.clone().unwrap();
    let b = prepared.doc.keyframes[1].objects[0].box_pose.clone().unwrap();
    for tick in [1.0, 5.0, 9.0, 9.75] {
        let frame = prepared.evaluate(tick);
        let object = &frame.objects[0];
        // The root tweens, the box pose does not.
        assert!(object.root[0] > 100.0 && object.root[0] < 300.0, "tick {tick}: root {:?}", object.root);
        assert_eq!(object.box_pose.as_deref(), Some(&*a), "tick {tick}");
    }
    assert_eq!(prepared.evaluate(0.0).objects[0].box_pose.as_deref(), Some(&*a));
    assert_eq!(prepared.evaluate(DURATION as f64).objects[0].box_pose.as_deref(), Some(&*b));
}

#[test]
fn a_pose_box_is_held_between_keys_in_the_record_tween() {
    let tree = tree(BLANK_PNG);
    let prepared = styk_eval::prepare(load(&tree));
    let records = Records::new(&tree, &prepared).unwrap();
    let stored = |frame: &Value| styk_doc::json::to_string(frame.path(&["objects"]).and_then(|o| o.item(0)).unwrap().get("_stykBox").unwrap());
    let (a, b) = (styk_doc::json::to_string(&json(POSE_A)), styk_doc::json::to_string(&json(POSE_B)));
    for tick in [1.0, 5.0, 9.0, 9.75] {
        let frame = records.evaluated(tick).unwrap();
        let root = frame.path(&["objects"]).and_then(|o| o.item(0)).and_then(|o| o.get("root_x").and_then(Value::as_f64)).unwrap();
        assert!(root > 100.0 && root < 300.0, "tick {tick}: root {root}");
        assert_eq!(stored(&frame), a, "tick {tick}");
    }
    assert_eq!(stored(&records.evaluated(0.0).unwrap()), a);
    assert_eq!(stored(&records.evaluated(DURATION as f64).unwrap()), b);
}

// ------------------------------------------------------------------ read once

#[test]
fn an_unchanged_box_record_is_not_read_again() {
    let tree = tree(BLANK_PNG);
    let mut loader = Loader::new();
    let first = loader.document(&tree, "boxes").unwrap();
    // A figure renamed is a new figure record around the same part records: its parts are the ones read before.
    let mut renamed = tree.clone();
    *at(&mut renamed, "figure_types/0/name") = Value::str("Renamed");
    let second = loader.document(&renamed, "boxes").unwrap();
    assert_eq!(loader.converted.figures, 1);
    let (before, after) = (figure(&first, FIGURE), figure(&second, FIGURE));
    assert!(!Arc::ptr_eq(before, after));
    for (old, new) in before.segments.iter().zip(&after.segments) {
        assert!(Arc::ptr_eq(old.box_part.as_ref().unwrap(), new.box_part.as_ref().unwrap()), "segment {}", old.id);
    }
    // A part changed is read again, the others are kept.
    let mut changed = renamed.clone();
    *at(&mut changed, "figure_types/0/segments/1/_stykBox/end/1") = Value::Num(33.0);
    let third = loader.document(&changed, "boxes").unwrap();
    let parts = |doc: &Document| figure(doc, FIGURE).segments.iter().map(|s| s.box_part.clone().unwrap()).collect::<Vec<_>>();
    let (kept, read) = (parts(&second), parts(&third));
    assert_eq!(read[1].end, [0.0, 33.0, 0.0]);
    assert!((0..6).all(|i| Arc::ptr_eq(&kept[i], &read[i]) == (i != 1)));

    // While a pose is dragged, an object whose box record is unchanged keeps the pose read from it.
    let record = tree.path(&["keyframes"]).and_then(|k| k.item(0)).unwrap();
    let previous = loader.edit_frame(&record, None, &first).unwrap();
    let mut moved = record.clone();
    *at(&mut moved, "objects/0/angles") = Value::nums(&[-1.5, -1.5, 1.4, 1.6, 1.5, 2.0]);
    let frame = loader.edit_frame_reusing_ik(&moved, &record, &previous, &first).unwrap();
    assert!(Arc::ptr_eq(previous.objects[0].box_pose.as_ref().unwrap(), frame.objects[0].box_pose.as_ref().unwrap()));
    assert_eq!(frame.objects[0].angles[2], 1.4);
    let mut turned = moved.clone();
    *at(&mut turned, "objects/0/_stykBox/facing") = Value::Num(45.0);
    let frame = loader.edit_frame_reusing_ik(&turned, &moved, &frame, &first).unwrap();
    assert_eq!(frame.objects[0].box_pose.as_ref().unwrap().facing, 45.0);
}

// ------------------------------------------------------------------ ink

/// The test texture at `scale` pixels a texel: every picture of the body, head and arms painted; of the head's second layer
/// only the front and the top; of the tail the back and the top, its left side left transparent.
fn texture(scale: u32) -> image::RgbaImage {
    let mut picture = image::RgbaImage::new(64 * scale, 64 * scale);
    let mut paint = |[u0, v0, u1, v1]: [u32; 4], colour: [u8; 4]| {
        for y in v0 * scale..v1 * scale {
            for x in u0 * scale..u1 * scale {
                picture.put_pixel(x, y, image::Rgba(colour));
            }
        }
    };
    paint([0, 0, 32, 16], [200, 150, 100, 255]); // head
    paint([40, 8, 48, 16], [20, 20, 20, 255]); // hat front
    paint([40, 0, 48, 8], [20, 20, 20, 128]); // hat top
    paint([16, 16, 40, 32], [0, 120, 200, 255]); // body
    paint([40, 16, 56, 32], [200, 150, 100, 255]); // arms
    paint([0, 32, 2, 34], [90, 60, 30, 255]); // tail back
    paint([2, 32, 4, 36], [90, 60, 30, 1]); // tail top: barely there is still ink
    picture
}

fn data_url(picture: &image::RgbaImage) -> String {
    use base64::Engine;
    let mut bytes = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[test]
fn which_faces_have_ink_is_found_once_from_the_decoded_texture() {
    for scale in [1, 2] {
        let picture = texture(scale);
        let doc = load(&tree(&data_url(&picture)));
        let figure = figure(&doc, FIGURE);
        let boxed = figure.box_figure.as_ref().unwrap();
        // The texture is the document's picture the parts name.
        let index = figure.image(boxed.asset.unwrap()).and_then(|asset| asset.image).unwrap();
        let decoded = image::load_from_memory(&doc.images[index as usize].bytes).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (64 * scale, 64 * scale));
        let ink = boxed.resolve_ink(&figure.segments, [decoded.width(), decoded.height()], |x, y| decoded.get_pixel(x, y)[3]).clone();
        let all = boxes::ALL_FACES;
        // Body; head and its second layer; right arm; left arm; tail (the hand has no cube).
        let (front, top, back) = (Face::Front.bit(), Face::Top.bit(), Face::Back.bit());
        assert_eq!(ink.masks, [all, all, front | top, all, all, back | top], "scale {scale}");
        assert_eq!(ink.faces(boxed, 1, 1), front | top);
        assert_eq!(ink.faces(boxed, 4, 0), back | top);
        // Found once for every view of the definition.
        assert!(Arc::ptr_eq(boxed.ink().unwrap(), &ink));
        let again = boxed.resolve_ink(&figure.segments, [1, 1], |_, _| 0);
        assert!(Arc::ptr_eq(again, &ink));
    }
}

// ------------------------------------------------------------------ the store keeps it all

#[test]
fn what_the_engine_does_not_read_is_kept_and_written_back() {
    let text = document(BLANK_PNG);
    let tree = json(&text);
    let doc = load(&tree);
    assert!(figure(&doc, FIGURE).box_figure.is_some());
    // `source`, `futureField` and the unread fields of every record stay in the store, which writes the bytes it read.
    assert_eq!(tree.path(&["figure_types"]).and_then(|f| f.item(0)).unwrap().path(&["_styk", "box", "futureField"]).map(styk_doc::json::to_string).as_deref(), Some("[1,2]"));
    assert_eq!(styk_doc::json::to_string(&tree), text);
}
