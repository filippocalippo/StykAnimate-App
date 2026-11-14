//! Box figures evaluated and drawn (docs/engine/boxes.md): where each part starts and the view it is seen in, the swing a tween
//! interpolates, the order of the parts, the face records of the draw list (shared corners, second layers, ink, mirror) and what
//! the interface reads (handles, bounds, picking). Every document is made here or by `support/boxes.rs`: nothing of any game.

use std::collections::HashSet;

use styk_doc::Value;
use styk_eval::boxes::{self, Face, Pose};
use styk_eval::doc::Document;
use styk_eval::drawlist::{self, Prim, F_FACE};
use styk_eval::geometry::{self, Scene, ITEM_BOX};
use styk_eval::picking::{self, HandleOptions, SegmentPickOptions};

#[path = "support/boxes.rs"]
mod support;

// ------------------------------------------------------------------ documents

/// A four-legged model made for the test: a long body, a head whose bone points forward along the body (+Z, so the direction it
/// is drawn in depends on the facing) with a snout in front of it, four legs.
const QUADRUPED: &str = r#"{"version":1,"name":"Quadruped","texture":{"w":64,"h":64},"steps":16,"parts":[
 {"id":"body","parent":null,"pivot":[0,10,-6],"end":[0,10,6],"cubes":[{"origin":[-5,6,-8],"size":[10,8,16],"uv":[0,32]}]},
 {"id":"head","parent":"body","pivot":[0,11,7],"end":[0,11,15],
  "cubes":[{"origin":[-4,7,7],"size":[8,8,7],"uv":[0,0]},{"origin":[-2,8,14],"size":[4,3,1],"uv":[30,0]}]},
 {"id":"frontRightLeg","parent":"body","pivot":[-3,6,5],"end":[-3,0,5],"cubes":[{"origin":[-5,0,3],"size":[4,6,4],"uv":[0,16]}]},
 {"id":"frontLeftLeg","parent":"body","pivot":[3,6,5],"end":[3,0,5],"cubes":[{"origin":[1,0,3],"size":[4,6,4],"uv":[16,16]}]},
 {"id":"backRightLeg","parent":"body","pivot":[-3,6,-5],"end":[-3,0,-5],"cubes":[{"origin":[-5,0,-7],"size":[4,6,4],"uv":[32,16]}]},
 {"id":"backLeftLeg","parent":"body","pivot":[3,6,-5],"end":[3,0,-5],"cubes":[{"origin":[1,0,-7],"size":[4,6,4],"uv":[48,16]}]}]}"#;

const HEAD: usize = 1;
/// Scene units a texel of the documents made from a model.
const UNIT: f64 = 2.0;

/// One key of a document made from a model: how long it lasts, where and how the figure stands, and each part's swing (radians,
/// by part index) on top of its rest direction in the key's own views.
struct Key {
    duration: u32,
    root: [f64; 2],
    scale: f64,
    mirror: bool,
    pose: Pose,
    swings: Vec<(usize, f64)>,
}

impl Key {
    fn new(facing: f64) -> Key {
        Key { duration: 10, root: [200.0, 300.0], scale: 1.0, mirror: false, pose: Pose { facing, ..Default::default() }, swings: Vec::new() }
    }
}

fn json(text: &str) -> Value {
    styk_doc::json::parse(text.as_bytes()).expect("JSON")
}

/// A document of one figure made from `model` (`boxes::figure_from_model`) drawing `texture`, one object at every key.
fn model_document(model: &str, texture: &str, keys: &[Key]) -> Value {
    let record = json(model);
    let parsed = boxes::parse_model(&record).expect("the test model reads");
    let figure = boxes::figure_from_model(&record, &parsed, 1, texture, UNIT);
    let keyframes: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(at, key)| {
            let mut angles = parsed.rest_angles(Some(&key.pose), UNIT * key.scale, key.mirror);
            for &(part, swing) in &key.swings {
                angles[part] += swing;
            }
            let parts: Vec<String> = key.pose.parts.iter().map(|(id, part)| format!(r#""{id}":{{"turn":{},"tilt":{}}}"#, part.turn, part.tilt)).collect();
            let steps = key.pose.steps.map_or(String::new(), |steps| format!(r#","steps":{steps}"#));
            let angles: Vec<String> = angles.iter().map(|a| format!("{a:?}")).collect();
            format!(
                r#"{{"duration_raw":{},"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{{"object_slot":0,"unique_id":1,"figure_type_id":1,"root_x":{},"root_y":{},"scale":{},"color_override_raw":0,"field28":0,"image_text_flags":{},"angles":[{}],"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null,"_stykBox":{{"facing":{}{steps},"parts":{{{}}}}}}}],"object_count":1,"object_draw_order":[0],"object_draw_order_unique_ids":[1],"_styk":{{"frameId":"key-{at}"}}}}"#,
                key.duration,
                key.root[0],
                key.root[1],
                key.scale,
                key.mirror as u8,
                angles.join(","),
                key.pose.facing,
                parts.join(",")
            )
        })
        .collect();
    json(&format!(
        r#"{{"version":5,"canvas_width":640,"canvas_height":480,"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{}],"keyframes":[{}]}}"#,
        styk_doc::json::to_string(&figure),
        keyframes.join(",")
    ))
}

fn load(tree: &Value) -> Document {
    let doc = styk_eval::from_value(tree, "boxes").expect("the document converts");
    assert!(!doc.notes.iter().any(|note| note.contains("box")), "{:?}", doc.notes);
    doc
}

/// A texture of 64 × 64 texels, every texel opaque in its own colour.
fn opaque_texture() -> String {
    let mut picture = image::RgbaImage::new(64, 64);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        *pixel = image::Rgba([x as u8 * 4, y as u8 * 4, 128, 255]);
    }
    data_url(&picture)
}

fn data_url(picture: &image::RgbaImage) -> String {
    use base64::Engine;
    let mut bytes = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// The draw list of `tick` of `prepared`, with every picture decoded first when `decoded` (which tells box figures their ink).
fn draw_list(prepared: &styk_eval::eval::Prepared, tick: f64, decoded: bool) -> (Scene, drawlist::DrawList) {
    let assets = styk_eval::assets::Assets::build(&prepared.doc);
    if decoded {
        for index in 0..prepared.doc.images.len() {
            styk_eval::assets::decode_image(&prepared.doc, &assets, index).expect("the texture decodes");
        }
    }
    let frame = prepared.evaluate(tick);
    let scene = geometry::build(&prepared.doc, &frame);
    let list = drawlist::encode(&prepared.doc, &assets, &scene);
    (scene, list)
}

/// The part that is segment `index` of the document's figure 1, as the object's geometry holds it.
fn placed<'o>(doc: &Document, object: &'o geometry::ObjectGeometry, index: usize) -> &'o boxes::PartGeometry {
    let figure = doc.figure(1).unwrap();
    &object.boxes[figure.box_figure.as_ref().unwrap().position[index] as usize]
}

fn faces(list: &drawlist::DrawList) -> Vec<Prim> {
    list.prims.iter().filter(|p| p.kind & F_FACE != 0).copied().collect()
}

/// A face record's rectangle (its paint row).
fn row(list: &drawlist::DrawList, p: &Prim) -> [f32; 4] {
    list.paints[p.paint as usize]
}

/// A face record's four corners as both renderers place them: corner `(s, t)` at `(o + s·u) + t·v` in `f32`.
fn corners(p: &Prim) -> [[f32; 2]; 4] {
    let (o, u, v) = ([p.a[0], p.a[1]], [p.a[2], p.a[3]], [p.b[0], p.b[1]]);
    let place = |s: f32, t: f32| [(o[0] + s * u[0]) + t * v[0], (o[1] + s * u[1]) + t * v[1]];
    [place(0.0, 0.0), place(1.0, 0.0), place(1.0, 1.0), place(0.0, 1.0)]
}

/// The rectangle of each face of a cube at `uv` of `size` (the box layout), as a face record's row names it: whichever way round.
fn layout_rect(uv: [f64; 2], size: [f64; 3], face: Face) -> [f32; 4] {
    let r = boxes::layout_faces(uv, size, false)[face as usize];
    let [u0, v0, u1, v1] = r.bounds();
    [u0 as f32, v0 as f32, u1 as f32, v1 as f32]
}

fn same_rect(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0].min(a[2]) == b[0] && a[1].min(a[3]) == b[1] && a[0].max(a[2]) == b[2] && a[1].max(a[3]) == b[3]
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

// ------------------------------------------------------------------ evaluation

/// Turn adds down the chain, tilt does not, and every value is rounded to the pose's steps (`support/boxes.rs`, key B: facing
/// 90 in 16 steps, the head turned −45 and tilted 22.5, the right arm tilted 45).
#[test]
fn a_part_is_seen_in_its_view_turn_adding_down_the_chain() {
    let prepared = styk_eval::prepare(load(&support::tree(support::BLANK_PNG)));
    let frame = prepared.evaluate(support::DURATION as f64);
    let scene = geometry::build(&prepared.doc, &frame);
    let figure = prepared.doc.figure(support::FIGURE).unwrap();
    let boxed = figure.box_figure.as_ref().unwrap();
    let view = |id: u32| {
        let index = figure.segments.iter().position(|s| s.id == id).unwrap();
        scene.objects[0].boxes[boxed.position[index] as usize].view
    };
    let at = |turn, tilt| boxes::View { turn, tilt, steps: 16 };
    assert_eq!(view(support::BODY), at(4, 0));
    assert_eq!(view(support::HEAD), at(2, 1), "the head's turn adds to the facing; its tilt is its own");
    assert_eq!(view(support::RIGHT_ARM), at(4, 2));
    assert_eq!(view(support::RIGHT_HAND), at(4, 0), "a part below a tilted part is not tilted");
    assert_eq!(view(support::LEFT_ARM), at(4, 0));
    // Stored values are kept as given and rounded when evaluated: 8 steps at key A, the head's 45 one step.
    let first = geometry::build(&prepared.doc, &prepared.evaluate(0.0));
    let index = figure.segments.iter().position(|s| s.id == support::HEAD).unwrap();
    assert_eq!(first.objects[0].boxes[boxed.position[index] as usize].view, boxes::View { turn: 1, tilt: 0, steps: 8 });
}

/// A part starts where its pivot falls under its parent's orientation: the shoulders move onto the body's line, one in front and
/// one behind it, when the body is seen from its side.
#[test]
fn a_shoulder_moves_when_the_body_turns() {
    let keys = [Key::new(0.0), Key::new(90.0)];
    let player = support::MODEL;
    let prepared = styk_eval::prepare(load(&model_document(player, support::BLANK_PNG, &keys)));
    // Segment indexes of the parts: the right arm, the left arm, the body.
    let (right, left, body) = (2usize, 3usize, 0usize);
    for (tick, facing) in [(0.0, 0.0), (10.0, 90.0)] {
        let frame = prepared.evaluate(tick);
        let object = &geometry::build(&prepared.doc, &frame).objects[0];
        // The body hangs from the root, the model's origin: its pivot is 12 texels above it.
        assert_eq!(object.starts[body], [200.0, 300.0 - 12.0 * UNIT], "facing {facing}");
        let (shoulder, other) = (object.starts[right], object.starts[left]);
        assert!(close(shoulder[1], 300.0 - 22.0 * UNIT) && close(other[1], 300.0 - 22.0 * UNIT));
        if facing == 0.0 {
            assert!(close(shoulder[0], 200.0 - 5.0 * UNIT) && close(other[0], 200.0 + 5.0 * UNIT), "{shoulder:?} {other:?}");
            assert_eq!(placed(&prepared.doc, object, right).depth, placed(&prepared.doc, object, left).depth);
        } else {
            assert!(close(shoulder[0], 200.0) && close(other[0], 200.0), "{shoulder:?} {other:?}");
            assert!(close(placed(&prepared.doc, object, right).depth, 5.0) && close(placed(&prepared.doc, object, left).depth, -5.0), "the right side faces the viewer");
        }
    }
}

/// Between two keys whose views differ, what tweens is each part's swing from its rest direction, never the angle between two
/// rest directions: a head pointing forward, at rest facing right and at rest facing left, is at rest in every frame between.
#[test]
fn a_turn_holds_and_the_swing_tweens() {
    let (mut right, left) = (Key::new(90.0), Key::new(270.0));
    right.pose.steps = Some(16);
    let prepared = styk_eval::prepare(load(&model_document(QUADRUPED, support::BLANK_PNG, &[right, left])));
    let model = boxes::parse_model(&json(QUADRUPED)).unwrap();
    let rest_right = model.rest_angles(Some(&Pose { facing: 90.0, steps: Some(16), ..Default::default() }), UNIT, false);
    let rest_left = model.rest_angles(Some(&Pose { facing: 270.0, ..Default::default() }), UNIT, false);
    // Facing right the head points right, facing left it points left: an angle tween would sweep it through half a turn.
    assert!(close(rest_right[HEAD], 0.0) && close(rest_left[HEAD].abs(), std::f64::consts::PI), "{} {}", rest_right[HEAD], rest_left[HEAD]);
    for tick in 1..10 {
        let frame = prepared.evaluate(tick as f64);
        let angle = frame.objects[0].angles[HEAD];
        assert!(close(angle, rest_right[HEAD]), "tick {tick}: the head is at {angle}, at rest it is at {}", rest_right[HEAD]);
        let scene = geometry::build(&prepared.doc, &frame);
        assert_eq!(placed(&prepared.doc, &scene.objects[0], HEAD).view, boxes::View { turn: 4, tilt: 0, steps: 16 }, "tick {tick}: the view holds");
    }
    assert!(close(prepared.evaluate(10.0).objects[0].angles[HEAD], rest_left[HEAD]));

    // Swung one way at the first key and the other way at the second, the swing passes through rest half way.
    let (mut first, mut second) = (Key::new(0.0), Key::new(90.0));
    first.swings = vec![(2, 0.6)];
    second.swings = vec![(2, -0.6)];
    let prepared = styk_eval::prepare(load(&model_document(support::MODEL, support::BLANK_PNG, &[first, second])));
    let model = boxes::parse_model(&json(support::MODEL)).unwrap();
    let rest = model.rest_angles(Some(&Pose::default()), UNIT, false);
    let half = prepared.evaluate(5.0).objects[0].angles[2];
    assert!((half - rest[2]).abs() < 1e-9, "half way the arm is at {half}, at rest {}", rest[2]);
}

/// The handle of a part is along its stored angle at the length its bone is drawn, and at least `LEVER` of its full length: a bone
/// that points at the viewer is still grabbed, its handle moves with its angle and never jumps.
#[test]
fn a_bone_seen_end_on_keeps_a_handle_that_does_not_jump() {
    let mut key = Key::new(0.0);
    key.pose.steps = Some(16);
    let tree = model_document(QUADRUPED, support::BLANK_PNG, &[key]);
    let prepared = styk_eval::prepare(load(&tree));
    let frame = prepared.evaluate(0.0);
    let object = &geometry::build(&prepared.doc, &frame).objects[0];
    let (start, end) = (object.starts[HEAD], object.ends[HEAD]);
    let full = 8.0 * UNIT;
    let reach = (end[0] - start[0]).hypot(end[1] - start[1]);
    assert!((reach - boxes::LEVER * full).abs() < 1e-4, "the head points at the viewer: its handle is a lever ({reach})");
    let rest = placed(&prepared.doc, object, HEAD).rest;
    assert_eq!(rest.length, 0.0);
    assert!(rest.angle().is_finite() && rest.unit()[0].hypot(rest.unit()[1]) > 0.99);
    // Dragged round, the handle follows the angle a little at a time.
    let mut previous = end;
    for step in 1..=24 {
        let mut turned = tree.clone();
        let angles = turned.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap()[0].make_obj().unwrap().get_mut("objects").unwrap().make_arr().unwrap()[0].make_obj().unwrap().get_mut("angles").unwrap();
        let mut values = angles.numbers().unwrap();
        values[HEAD] += step as f64 * 0.05;
        *angles = Value::nums(&values);
        let prepared = styk_eval::prepare(load(&turned));
        let object = &geometry::build(&prepared.doc, &prepared.evaluate(0.0)).objects[0];
        let moved = object.ends[HEAD];
        assert!((moved[0] - previous[0]).hypot(moved[1] - previous[1]) < 0.06 * full, "step {step}: the handle jumped");
        previous = moved;
    }
}

// ------------------------------------------------------------------ drawing

/// Each face is seen from its own side: the front facing the viewer, the right side turned a quarter toward the viewer's right,
/// the bottom with the front raised a quarter (looking up), the top with it lowered; a face seen edge-on is not drawn.
#[test]
fn each_face_points_at_the_viewer_from_its_own_side() {
    let model = boxes::parse_model(&json(support::MODEL)).unwrap();
    let body = &model.parts[0].part;
    let seen = |turn: u32, tilt: u32| boxes::facing_faces(&body.cubes[0], &boxes::orientation(&body.rest_matrix, boxes::View { turn, tilt, steps: 8 }));
    assert_eq!(seen(0, 0), Face::Front.bit());
    assert_eq!(seen(2, 0), Face::Right.bit());
    assert_eq!(seen(4, 0), Face::Back.bit());
    assert_eq!(seen(6, 0), Face::Left.bit());
    assert_eq!(seen(0, 2), Face::Bottom.bit());
    assert_eq!(seen(0, 6), Face::Top.bit());
    assert_eq!(seen(1, 1), Face::Front.bit() | Face::Right.bit() | Face::Bottom.bit());
    assert_eq!(seen(7, 7), Face::Front.bit() | Face::Left.bit() | Face::Top.bit());
}

/// Each face that points at the viewer is one face record; parts are drawn by the depth of their centres, cubes of a part too.
#[test]
fn faces_point_at_the_viewer_and_nearer_parts_draw_later() {
    let keys = [Key::new(0.0), Key::new(90.0), Key::new(180.0)];
    let prepared = styk_eval::prepare(load(&model_document(QUADRUPED, &opaque_texture(), &keys)));
    let model = boxes::parse_model(&json(QUADRUPED)).unwrap();
    let rect = |part: usize, cube: usize, face: Face| {
        let c = &model.parts[part].part.cubes[cube];
        let boxes::Uv::Layout(uv) = c.uv else { unreachable!() };
        layout_rect(uv, c.size, face)
    };
    let find = |list: &drawlist::DrawList, rect: [f32; 4]| faces(list).iter().position(|p| same_rect(row(list, p), rect));
    // From the front: only fronts, the snout after the head's front.
    let (_, front) = draw_list(&prepared, 0.0, true);
    for p in faces(&front) {
        assert!(model.parts.iter().enumerate().any(|(part, m)| (0..m.part.cubes.len()).any(|cube| same_rect(row(&front, &p), rect(part, cube, Face::Front)))), "only front faces: {:?}", row(&front, &p));
    }
    assert!(find(&front, rect(HEAD, 1, Face::Front)).unwrap() > find(&front, rect(HEAD, 0, Face::Front)).unwrap(), "the snout is in front of the head");
    // From behind: the snout behind the head is drawn first, and is covered.
    let (_, back) = draw_list(&prepared, 20.0, true);
    assert!(find(&back, rect(HEAD, 1, Face::Back)).unwrap() < find(&back, rect(HEAD, 0, Face::Back)).unwrap());
    // From the right side: the right legs are nearer than the left ones.
    let (_, side) = draw_list(&prepared, 10.0, true);
    assert!(find(&side, rect(2, 0, Face::Right)).unwrap() > find(&side, rect(3, 0, Face::Right)).unwrap(), "the front right leg is nearer than the front left one");
    assert!(find(&side, rect(3, 0, Face::Right)).is_some() && find(&side, rect(3, 0, Face::Left)).is_none(), "every right side faces the viewer");
    // Every record names its picture whole and is never smooth.
    let picture = faces(&side)[0].c;
    assert!(faces(&side).iter().all(|p| p.c == picture && p.kind & drawlist::F_SMOOTH == 0 && p.color == 0xffff_ffff));
}

/// Parts stack by the depth of their centres with the figure's own stacking values (seen from its right side, the left arm behind
/// the body and the right arm in front), and a part whose stacking the pose sets keeps it.
#[test]
fn parts_stack_by_depth_unless_the_pose_sets_their_order() {
    let (right_arm, left_arm, body) = (2u32, 3u32, 0u32);
    let order = |tree: &Value| {
        let prepared = styk_eval::prepare(load(tree));
        let scene = geometry::build(&prepared.doc, &prepared.evaluate(0.0));
        let at = |index: u32| scene.items.iter().position(|it| it.index == index).unwrap();
        (at(left_arm), at(body), at(right_arm))
    };
    let mut tree = model_document(support::MODEL, support::BLANK_PNG, &[Key::new(90.0)]);
    let (left, middle, right) = order(&tree);
    assert!(left < middle && middle < right, "{left} {middle} {right}");
    // The stacking values are the figure's own (1 to 6), given out by depth.
    let prepared = styk_eval::prepare(load(&tree));
    let scene = geometry::build(&prepared.doc, &prepared.evaluate(0.0));
    let mut stacking: Vec<f64> = scene.items.iter().map(|it| it.z).collect();
    stacking.sort_by(f64::total_cmp);
    assert_eq!(stacking, [1.0, 2.0, 3.0, 4.0, 5.0], "the five drawn parts (the hand is a node, not drawn)");
    // The pose sets the left arm's stacking above everything: it is drawn last.
    let object = tree.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap()[0].make_obj().unwrap().get_mut("objects").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
    object.set("_stykStyle", json(r#"{"segments":{"4":{"zIndex":99}}}"#));
    let (left, middle, right) = order(&tree);
    assert!(middle < right && right < left, "{left} {middle} {right}");
}

/// Faces that meet share their corners exactly (styk-draw `F_FACE`): a cube seen turned and tilted shows three faces with seven
/// corners between them, each the same `f32` point in every record that has it.
#[test]
fn faces_that_meet_share_their_corners_exactly() {
    let mut key = Key::new(45.0);
    key.pose.steps = Some(16);
    // The head turned a step more and tilted: three faces, at fractional places.
    key.pose.parts.insert(2, boxes::PartPose { turn: 22.5, tilt: 22.5 });
    key.root = [200.37, 300.61];
    key.scale = 1.13;
    key.swings = vec![(1, 0.3)];
    let prepared = styk_eval::prepare(load(&model_document(support::MODEL, &opaque_texture(), &[key])));
    let (scene, list) = draw_list(&prepared, 0.0, true);
    let head = scene.items.iter().find(|it| it.index == 1).unwrap();
    assert!(head.flags & ITEM_BOX != 0);
    // The head's first cube's records: the records drawing pictures of it.
    let model = boxes::parse_model(&json(support::MODEL)).unwrap();
    let cube = &model.parts[1].part.cubes[0];
    let records: Vec<Prim> = faces(&list).into_iter().filter(|p| Face::ALL.iter().any(|&face| same_rect(row(&list, p), layout_rect([0.0, 0.0], cube.size, face)))).collect();
    assert_eq!(records.len(), 3);
    let points: HashSet<[u32; 2]> = records.iter().flat_map(corners).map(|p| p.map(f32::to_bits)).collect();
    assert_eq!(points.len(), 7, "three faces of a box meet in seven corners");
    // Its second layer covers the same corners, face for face.
    let hat: Vec<Prim> = faces(&list).into_iter().filter(|p| Face::ALL.iter().any(|&face| same_rect(row(&list, p), layout_rect([32.0, 0.0], cube.size, face)))).collect();
    assert_eq!(hat.len(), 3);
    for (a, b) in records.iter().zip(&hat) {
        assert_eq!((a.a, a.b[..2].to_vec()), (b.a, b.b[..2].to_vec()), "a second layer is drawn at the size of the cube under it");
    }
    assert!(list.prims.iter().position(|p| p.a == hat[0].a && row(&list, p) == row(&list, &hat[0])) > list.prims.iter().position(|p| p.a == records[0].a && row(&list, p) == row(&list, &records[0])));
}

/// A face whose picture has no ink is not drawn once the texture has been decoded; until then every face is.
#[test]
fn a_face_without_ink_costs_nothing() {
    let mut picture = image::RgbaImage::new(64, 64);
    for (x, y, pixel) in picture.enumerate_pixels_mut() {
        // The second layer of the head (texels 32..64, 0..16) has ink on its front only.
        let hat = x >= 32 && y < 16;
        let front = (40..48).contains(&x) && (8..16).contains(&y);
        *pixel = image::Rgba([200, 100, 50, if hat && !front { 0 } else { 255 }]);
    }
    let mut key = Key::new(45.0);
    key.pose.steps = Some(8);
    let prepared = styk_eval::prepare(load(&model_document(support::MODEL, &data_url(&picture), &[key])));
    let hat = |list: &drawlist::DrawList| faces(list).iter().filter(|p| row(list, p)[0].min(row(list, p)[2]) >= 32.0 && row(list, p)[1].max(row(list, p)[3]) <= 16.0).count();
    let (_, before) = draw_list(&prepared, 0.0, false);
    assert_eq!(hat(&before), 2, "before a decode every face counts as inked: the front and the right side");
    let (_, after) = draw_list(&prepared, 0.0, true);
    assert_eq!(hat(&after), 1, "only the front has ink");
    assert_eq!(faces(&before).len() - faces(&after).len(), 1);
}

/// A mirrored pose draws the mirror image of the pose it was flipped from: the same faces, reflected about the root.
#[test]
fn a_mirrored_pose_draws_the_mirror_image() {
    let mut plain = Key::new(45.0);
    plain.swings = vec![(2, 0.4), (1, -0.2)];
    let mut flipped = Key::new(45.0);
    flipped.mirror = true;
    flipped.swings = vec![(2, -0.4), (1, 0.2)];
    let texture = opaque_texture();
    let points = |key: Key| {
        let prepared = styk_eval::prepare(load(&model_document(support::MODEL, &texture, &[key])));
        let (_, list) = draw_list(&prepared, 0.0, true);
        let mut points: Vec<[i64; 2]> = faces(&list).iter().flat_map(corners).map(|p| [((p[0] as f64 - 200.0) * 1000.0).round() as i64, (p[1] as f64 * 1000.0).round() as i64]).collect();
        points.sort();
        (faces(&list).len(), points)
    };
    let (count, a) = points(plain);
    let (mirrored, mut b) = points(flipped);
    assert_eq!(count, mirrored);
    for p in &mut b {
        p[0] = -p[0];
    }
    b.sort();
    let off = a.iter().zip(&b).filter(|(p, q)| (p[0] - q[0]).abs() > 2 || (p[1] - q[1]).abs() > 2).count();
    assert_eq!(off, 0, "the mirrored corners are the reflection of the others");
}

/// The draw list of a figure that is not a box figure is drawn as before: its image segment is one picture along its segment.
#[test]
fn a_document_without_box_figures_draws_no_faces() {
    let mut tree = support::tree(support::BLANK_PNG);
    // Without `_styk.box` the parts' records are kept and the figure is drawn from its segments alone.
    tree.make_obj().unwrap().get_mut("figure_types").unwrap().make_arr().unwrap()[0].make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().remove("box");
    let doc = styk_eval::from_value(&tree, "plain").unwrap();
    let prepared = styk_eval::prepare(doc);
    let (scene, list) = draw_list(&prepared, 0.0, false);
    assert!(faces(&list).is_empty() && scene.items.iter().all(|it| it.flags & ITEM_BOX == 0));
    assert!(scene.objects.iter().all(|object| object.boxes.is_empty()));
}

// ------------------------------------------------------------------ what the interface reads

/// A box figure's bounds are its faces' corners, not its picture laid along each segment; a click on a face picks its part, the
/// nearest of the parts under the point.
#[test]
fn bounds_and_picking_read_the_faces() {
    let prepared = styk_eval::prepare(load(&model_document(support::MODEL, &opaque_texture(), &[Key::new(0.0)])));
    let frame = prepared.evaluate(0.0);
    let scene = geometry::build_only_measured(&prepared.doc, &frame, &[0]);
    let bounds = drawlist::app_bounds(&scene, &*prepared.doc)[0].unwrap();
    // From the front: the arms' outer sides at ±8 texels, the head's top at 32, the feet... the model stands on its root.
    let (x, y) = (200.0, 300.0);
    let expected = [x - 8.0 * UNIT - 3.0, y - 32.0 * UNIT - 3.0, x + 8.0 * UNIT + 3.0];
    assert!((bounds[0] - expected[0]).abs() <= 1.0 && (bounds[1] - expected[1]).abs() <= 1.0 && (bounds[2] - expected[2]).abs() <= 1.0, "{bounds:?} against {expected:?}");
    // The tail hangs from the body's back and is drawn behind it; the lowest point is the tail's or the arms' end.
    assert!(bounds[3] < y + 3.5, "nothing is laid along the segments: {bounds:?}");

    let scene = geometry::build(&prepared.doc, &frame);
    let handles = picking::handles(&scene, &frame, &HandleOptions { selected_uid: Some(1), ..Default::default() }).unwrap();
    let pick = |point: [f64; 2]| picking::pick_segment(&scene, &frame, &handles.handles, point, &SegmentPickOptions { padding: 0.0, ..Default::default() }).unwrap().map(|hit| handles.handles[hit.handle].id);
    assert_eq!(pick([x, y - 28.0 * UNIT]), Some(support::HEAD), "the head's face");
    assert_eq!(pick([x, y - 18.0 * UNIT]), Some(support::BODY), "the body's face");
    assert_eq!(pick([x - 6.0 * UNIT, y - 18.0 * UNIT]), Some(support::RIGHT_ARM), "the arm beside the body");
    assert_eq!(pick([x + 30.0 * UNIT, y - 18.0 * UNIT]), None);
}
