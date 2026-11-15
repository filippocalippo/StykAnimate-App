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
            let parts: Vec<String> = key
                .pose
                .parts
                .iter()
                .map(|(id, part)| {
                    let offset = if part.offset == [0.0; 2] { String::new() } else { format!(r#","offset":[{:?},{:?}]"#, part.offset[0], part.offset[1]) };
                    format!(r#""{id}":{{"turn":{},"tilt":{}{offset}}}"#, part.turn, part.tilt)
                })
                .collect();
            let steps = key.pose.steps.map_or(String::new(), |steps| format!(r#","steps":{steps}"#));
            let steps = if key.pose.roll == 0.0 { steps } else { format!(r#","roll":{:?}{steps}"#, key.pose.roll) };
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

/// A part is seen in its parent's orientation carrying its own view, every value rounded to the pose's steps: turns add up exactly
/// while nothing above is tilted, and a tilt carries what hangs from it (`support/boxes.rs`, key B: facing 90 in 16 steps, the head
/// turned −45 and tilted 22.5, the right arm tilted 45).
#[test]
fn a_part_is_seen_in_its_parents_orientation_carrying_its_own_view() {
    let prepared = styk_eval::prepare(load(&support::tree(support::BLANK_PNG)));
    let frame = prepared.evaluate(support::DURATION as f64);
    let scene = geometry::build(&prepared.doc, &frame);
    let figure = prepared.doc.figure(support::FIGURE).unwrap();
    let boxed = figure.box_figure.as_ref().unwrap();
    let part = |id: u32| {
        let index = figure.segments.iter().position(|s| s.id == id).unwrap();
        scene.objects[0].boxes[boxed.position[index] as usize]
    };
    let at = |turn, tilt| boxes::View { turn, tilt, steps: 16 };
    let seen = |turn, tilt| boxes::orientation(&boxes::IDENTITY, at(turn, tilt));
    // Each part's own view, as the pose rounds it.
    assert_eq!(part(support::BODY).view, at(0, 0));
    assert_eq!(part(support::HEAD).view, at(14, 1));
    assert_eq!(part(support::RIGHT_ARM).view, at(0, 2));
    assert_eq!(part(support::RIGHT_HAND).view, at(0, 0));
    // Where each is seen from: the facing turns the body, the head's turn adds to it exactly, its tilt is made after.
    assert_eq!((part(support::BODY).orientation.turn, part(support::BODY).orientation.matrix), (4, seen(4, 0)));
    assert_eq!((part(support::HEAD).orientation.turn, part(support::HEAD).orientation.matrix), (2, seen(2, 1)), "the head turns about the body's upright axis");
    assert_eq!(part(support::RIGHT_ARM).orientation.matrix, seen(4, 2));
    assert_eq!(part(support::RIGHT_HAND).orientation, part(support::RIGHT_ARM).orientation, "the hand is carried by the tilted arm");
    assert_eq!(part(support::LEFT_ARM).orientation.matrix, seen(4, 0));
    // Stored values are kept as given and rounded when evaluated: 8 steps at key A, the head's 45 one step.
    let first = geometry::build(&prepared.doc, &prepared.evaluate(0.0));
    let index = figure.segments.iter().position(|s| s.id == support::HEAD).unwrap();
    let head = first.objects[0].boxes[boxed.position[index] as usize];
    assert_eq!((head.view, head.orientation.turn), (boxes::View { turn: 1, tilt: 0, steps: 8 }, 2), "one step of eight is two sixteenths");
}

/// A neck that rests leaning, a mane with no rest of its own hanging from it, a head with a rest of its own under it, all made for
/// the test. Pivots, ends and cubes are in the model's space before any rest.
const LEANING: &str = r#"{"version":1,"name":"Leaning","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,10,0],"end":[0,20,0],"cubes":[{"origin":[-3,10,-6],"size":[6,6,12],"uv":[0,32]}]},
 {"id":"neck","parent":"body","pivot":[0,14,5],"end":[0,24,5],"rest":[30,0,0],"cubes":[{"origin":[-1,14,4],"size":[2,10,2],"uv":[0,0]}]},
 {"id":"mane","parent":"neck","pivot":[0,14,5],"end":[0,24,5],"cubes":[{"origin":[-0.5,14,3],"size":[1,10,1],"uv":[16,0]}]},
 {"id":"head","parent":"neck","pivot":[0,24,5],"end":[0,24,11],"rest":[0,0,20],"cubes":[{"origin":[-2,22,4],"size":[4,4,7],"uv":[24,0]}]}]}"#;

fn product(a: &boxes::Matrix, b: &boxes::Matrix) -> boxes::Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

fn near(a: &boxes::Matrix, b: &boxes::Matrix) -> bool {
    (0..3).all(|r| (0..3).all(|c| (a[r][c] - b[r][c]).abs() < 1e-12))
}

/// A part carries what hangs from it: a mane without a rest of its own leans with the neck it hangs from and is drawn where the
/// neck would draw its points; a head's own rest is made in the neck's frame, over the neck's; a tilt of the body tilts all three.
#[test]
fn a_part_carries_what_hangs_from_it() {
    let (neck, mane, head) = (1usize, 2usize, 3usize);
    let mut tilted = Key::new(0.0);
    tilted.pose.parts.insert(1, boxes::PartPose { turn: 0.0, tilt: 45.0, ..Default::default() });
    for (key, body_tilt) in [(Key::new(0.0), 0), (Key::new(90.0), 0), (Key::new(225.0), 0), (tilted, 1)] {
        let facing = key.pose.facing;
        let prepared = styk_eval::prepare(load(&model_document(LEANING, support::BLANK_PNG, &[key])));
        let object = &geometry::build(&prepared.doc, &prepared.evaluate(0.0)).objects[0];
        let (neck_part, mane_part, head_part) = (placed(&prepared.doc, object, neck), placed(&prepared.doc, object, mane), placed(&prepared.doc, object, head));
        let body = boxes::orientation(&boxes::IDENTITY, boxes::View { turn: boxes::step_index(facing, 8), tilt: body_tilt, steps: 8 });
        let neck_seen = product(&body, &boxes::rotation_matrix([30.0, 0.0, 0.0]));
        assert!(near(&neck_part.picture.orient, &neck_seen), "facing {facing}: the neck rests leaning in the body's frame");
        assert_eq!(mane_part.orientation, neck_part.orientation, "facing {facing}: the mane leans with the neck");
        assert!(near(&head_part.picture.orient, &product(&neck_seen, &boxes::rotation_matrix([0.0, 0.0, 20.0]))), "facing {facing}: the head's rest is made over the neck's");
        // The mane hangs from the neck's pivot with no swing of its own: each of its points is drawn where the neck draws it.
        let corners = prepared.doc.figure(1).unwrap().segments[mane].box_part.as_ref().unwrap().cubes[0].corners;
        for corner in corners {
            let (a, b) = (mane_part.picture.point(corner), neck_part.picture.point(corner));
            assert!(close(a[0], b[0]) && close(a[1], b[1]), "facing {facing}: {a:?} {b:?}");
        }
        // Where each part is found along its chain alone is where the geometry placed it.
        let figure = prepared.doc.figure(1).unwrap();
        let pose = prepared.evaluate(0.0).objects[0].box_pose.clone();
        for (index, part) in [(neck, neck_part), (mane, mane_part), (head, head_part)] {
            let found = boxes::locate(figure, pose.as_deref(), None, index).unwrap();
            assert_eq!((found.orientation, found.depth, found.end_depth), (part.orientation, part.depth, part.end_depth), "facing {facing}: part {index}");
        }
    }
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
        assert_eq!(placed(&prepared.doc, &scene.objects[0], HEAD).orientation.turn, 4, "tick {tick}: the view holds");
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

// ------------------------------------------------------------------ the roll

/// A character standing on two legs that hang from the root, as a player stands (made here from the skin layout every player skin
/// follows): a body carrying a head and two arms, a hand at the end of the right arm.
const STANDING: &str = r#"{"version":1,"name":"Standing","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,12,0],"end":[0,24,0],"cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
 {"id":"head","parent":"body","pivot":[0,24,0],"end":[0,32,0],"cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]}]},
 {"id":"rightArm","parent":"body","pivot":[-5,22,0],"end":[-6,12,0],"cubes":[{"origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]}]},
 {"id":"rightHand","parent":"rightArm","node":true,"pivot":[-6,12,0],"end":[-6,12,0],"cubes":[]},
 {"id":"leftArm","parent":"body","pivot":[5,22,0],"end":[6,12,0],"cubes":[{"origin":[4,12,-2],"size":[4,12,4],"uv":[32,48]}]},
 {"id":"rightLeg","parent":null,"pivot":[-2,12,0],"end":[-2,0,0],"cubes":[{"origin":[-4,0,-2],"size":[4,12,4],"uv":[0,16]}]},
 {"id":"leftLeg","parent":null,"pivot":[2,12,0],"end":[2,0,0],"cubes":[{"origin":[0,0,-2],"size":[4,12,4],"uv":[16,48]}]}]}"#;

/// `p` turned `degrees` clockwise as the viewer sees it about `about` (the scene's Y grows downward).
fn turned(p: [f64; 2], about: [f64; 2], degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (x, y) = (p[0] - about[0], p[1] - about[1]);
    [about[0] + x * c - y * s, about[1] + x * s + y * c]
}

/// A posed key of [`STANDING`]: the head turned, the right arm tilted, four parts swung, rolled `roll` degrees.
fn standing(facing: f64, roll: f64, mirror: bool) -> Key {
    let mut key = Key::new(facing);
    key.mirror = mirror;
    key.pose.roll = roll;
    key.pose.parts.insert(2, boxes::PartPose { turn: 45.0, tilt: 0.0, ..Default::default() });
    key.pose.parts.insert(3, boxes::PartPose { turn: 0.0, tilt: -45.0, ..Default::default() });
    key.swings = vec![(1, 0.3), (2, -0.5), (5, 0.4), (6, -0.2)];
    key
}

/// A figure rolled by a quarter turn (or any roll) is the upright figure's picture turned about its origin by as much, clockwise as
/// the viewer sees it (counter-clockwise when the pose is mirrored, which mirrors the roll with the rest), at every facing: the
/// parts that hang from the root (the body and both legs) stay together, every face is drawn turned, in the same order, and no depth
/// changes by a bit. A part at rest is at rest in the rolled figure too: its rest direction turns with the roll.
#[test]
fn a_rolled_figure_is_its_upright_picture_turned_about_its_origin() {
    let texture = opaque_texture();
    let model = boxes::parse_model(&json(STANDING)).unwrap();
    let root = [200.0, 300.0];
    for facing in [0.0, 45.0, 90.0, 225.0] {
        for mirror in [false, true] {
            let build = |roll: f64| {
                let prepared = styk_eval::prepare(load(&model_document(STANDING, &texture, &[standing(facing, roll, mirror)])));
                let (scene, list) = draw_list(&prepared, 0.0, true);
                (prepared, scene, list)
            };
            let (prepared, upright, upright_list) = build(0.0);
            let upright_rests = model.rest_angles(Some(&standing(facing, 0.0, mirror).pose), UNIT, mirror);
            for roll in [90.0, 180.0, -90.0, 30.0] {
                let what = format!("facing {facing}, roll {roll}, mirrored {mirror}");
                let shown = if mirror { -roll } else { roll };
                let (_, rolled, rolled_list) = build(roll);
                let (a, b) = (&upright.objects[0], &rolled.objects[0]);
                assert_eq!(b.root, root, "{what}");
                // Every handle, and so every part's start and the hand where an item is joined, turned about the origin.
                for (at, (p, q)) in a.ends.iter().zip(&b.ends).enumerate() {
                    let expected = turned(*p, root, shown);
                    assert!((q[0] - expected[0]).abs() < 1e-3 && (q[1] - expected[1]).abs() < 1e-3, "{what}: handle {at} at {q:?}, the upright one turned is at {expected:?}");
                }
                for position in 0..a.boxes.len() {
                    let (p, q) = (&a.boxes[position], &b.boxes[position]);
                    assert_eq!((p.depth, p.end_depth, p.centre_depth), (q.depth, q.end_depth, q.centre_depth), "{what}: part {position}'s depths");
                    assert_eq!((p.orientation.turn, p.orientation.before, p.view), (q.orientation.turn, q.orientation.before, q.view), "{what}: part {position} is seen from where it was");
                }
                // The same faces, in the same order, each turned.
                let (p, q) = (faces(&upright_list), faces(&rolled_list));
                assert_eq!(p.len(), q.len(), "{what}");
                for (face, (p, q)) in p.iter().zip(&q).enumerate() {
                    assert_eq!(row(&upright_list, p), row(&rolled_list, q), "{what}: face {face} shows the same picture");
                    for (c, d) in corners(p).iter().zip(corners(q)) {
                        let expected = turned([c[0] as f64, c[1] as f64], root, shown);
                        assert!((d[0] as f64 - expected[0]).abs() < 2e-3 && (d[1] as f64 - expected[1]).abs() < 2e-3, "{what}: face {face}: {d:?} against {expected:?}");
                    }
                }
                // At rest in the rolled view is the upright rest turned: the roll keeps every swing.
                let rests = model.rest_angles(Some(&standing(facing, roll, mirror).pose), UNIT, mirror);
                let turn = shown.to_radians();
                for (part, (r, u)) in rests.iter().zip(&upright_rests).enumerate() {
                    let d = (r - u - turn).rem_euclid(std::f64::consts::TAU);
                    assert!(d.min(std::f64::consts::TAU - d) < 1e-9, "{what}: part {part} rests at {r}, upright at {u}");
                }
            }
            drop(prepared);
        }
    }
}

/// The handles and the part picked under a point follow a rolled figure: lying on its back (a quarter turn), its head, body and
/// legs are picked where they are drawn.
#[test]
fn a_rolled_figure_is_picked_where_it_is_drawn() {
    let texture = opaque_texture();
    let (x, y) = (200.0, 300.0);
    for roll in [0.0, 90.0, -135.0] {
        let mut key = Key::new(0.0);
        key.pose.roll = roll;
        let prepared = styk_eval::prepare(load(&model_document(STANDING, &texture, &[key])));
        let frame = prepared.evaluate(0.0);
        let scene = geometry::build(&prepared.doc, &frame);
        let handles = picking::handles(&scene, &frame, &HandleOptions { selected_uid: Some(1), ..Default::default() }).unwrap();
        let pick = |point: [f64; 2]| picking::pick_segment(&scene, &frame, &handles.handles, turned(point, [x, y], roll), &SegmentPickOptions { padding: 0.0, ..Default::default() }).unwrap().map(|hit| handles.handles[hit.handle].id);
        assert_eq!(pick([x, y - 28.0 * UNIT]), Some(2), "roll {roll}: the head's face");
        assert_eq!(pick([x, y - 18.0 * UNIT]), Some(1), "roll {roll}: the body's face");
        assert_eq!(pick([x - 2.0 * UNIT, y - 6.0 * UNIT]), Some(6), "roll {roll}: the right leg");
        assert_eq!(pick([x + 2.0 * UNIT, y - 6.0 * UNIT]), Some(7), "roll {roll}: the left leg");
        assert_eq!(pick([x + 30.0 * UNIT, y - 18.0 * UNIT]), None, "roll {roll}");
    }
}

/// A roll tweens as an angle does, the shorter way round, while the facing, the turns and the tilts hold: a figure falling from
/// standing (facing right) onto its back is seen from the right all the way down, each part swinging from its rest in the view on
/// show. The record tween writes the same roll into the held `_stykBox`, every other field kept.
#[test]
fn a_roll_tweens_while_the_facing_holds() {
    let model = boxes::parse_model(&json(STANDING)).unwrap();
    let (mut first, mut second) = (Key::new(90.0), Key::new(270.0));
    second.pose.roll = -90.0;
    first.swings = vec![(2, 0.6)];
    second.swings = vec![(2, -0.6)];
    let tree = model_document(STANDING, support::BLANK_PNG, &[first, second]);
    let prepared = styk_eval::prepare(load(&tree));
    for tick in 1..10 {
        let t = tick as f64 / 10.0;
        let frame = prepared.evaluate(tick as f64);
        let pose = frame.objects[0].box_pose.as_deref().unwrap();
        assert_eq!(pose.facing, 90.0, "tick {tick}: the facing holds");
        assert!((pose.roll + 90.0 * t).abs() < 1e-9, "tick {tick}: the roll is {}", pose.roll);
        let rest = model.rest_angles(Some(pose), UNIT, false);
        for (part, (angle, rest)) in frame.objects[0].angles.iter().zip(&rest).enumerate() {
            let expected = if part == 2 { 0.6 - 1.2 * t } else { 0.0 };
            let d = (angle - rest - expected).rem_euclid(std::f64::consts::TAU);
            assert!(d.min(std::f64::consts::TAU - d) < 1e-9, "tick {tick}: part {part} swings {} from its rest, not {expected}", angle - rest);
        }
    }
    assert_eq!(prepared.evaluate(10.0).objects[0].box_pose.as_deref().unwrap().roll, -90.0, "the second key as keyed");

    // The record tween: the held pose with the tweened roll, its other fields as the earlier key stores them.
    let mut with_field = tree.clone();
    let key = with_field.make_obj().unwrap().get_mut("keyframes").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
    let object = key.get_mut("objects").unwrap().make_arr().unwrap()[0].make_obj().unwrap();
    object.get_mut("_stykBox").unwrap().make_obj().unwrap().set("later", json("[1,2]"));
    let prepared = styk_eval::prepare(load(&with_field));
    let records = styk_eval::records::Records::new(&with_field, &prepared).unwrap();
    let half = records.native_interval(0, 0.5).unwrap();
    let record = half.get("objects").unwrap().item(0).unwrap();
    assert_eq!(styk_doc::json::to_string(record.get("_stykBox").unwrap()), r#"{"facing":90,"parts":{},"later":[1,2],"roll":-45}"#);

    // From no roll to three quarters of a turn the shorter way is back a quarter; keys of the same roll keep it as stored.
    let (start, mut end) = (Key::new(0.0), Key::new(0.0));
    end.pose.roll = 270.0;
    let prepared = styk_eval::prepare(load(&model_document(STANDING, support::BLANK_PNG, &[start, end])));
    assert!((prepared.evaluate(5.0).objects[0].box_pose.as_deref().unwrap().roll + 45.0).abs() < 1e-9);
    let (mut start, mut end) = (Key::new(0.0), Key::new(45.0));
    start.pose.roll = 30.1;
    end.pose.roll = 30.1;
    let prepared = styk_eval::prepare(load(&model_document(STANDING, support::BLANK_PNG, &[start, end])));
    assert_eq!(prepared.evaluate(5.0).objects[0].box_pose.as_deref().unwrap().roll, 30.1);
}

// ------------------------------------------------------------------ a part moved from where it hangs

/// `p` moved by `d`, within `tolerance` of `q` on both axes.
fn moved_to(p: [f64; 2], d: [f64; 2], q: [f64; 2], tolerance: f64) -> bool {
    (p[0] + d[0] - q[0]).abs() <= tolerance && (p[1] + d[1] - q[1]).abs() <= tolerance
}

/// The rectangles of every face of the parts of [`STANDING`] at segment indexes `parts` (each part has one cube, on the box layout).
fn part_rects(parts: &[usize]) -> Vec<[f32; 4]> {
    let model = boxes::parse_model(&json(STANDING)).unwrap();
    parts
        .iter()
        .flat_map(|&part| model.parts[part].part.cubes.clone())
        .flat_map(|cube| {
            let boxes::Uv::Layout(uv) = cube.uv else { unreachable!() };
            Face::ALL.map(|face| layout_rect(uv, cube.size, face))
        })
        .collect()
}

/// A part's offset moves its picture in the figure's own frame by exactly that much, at every facing, rolled, mirrored and scaled: the
/// part, everything that hangs from it, their handles and their faces are drawn `k` scene units a texel further (mirrored with the
/// figure, turned by its roll), every other part exactly where it was, and nothing else changes by a bit: no view, no rest direction
/// (a part moved and not swung is at rest), no depth, no face's picture and no order. An arm pulled away from the shoulder brings its
/// hand; a body shifted over its legs brings its head and arms and leaves the legs; a leg dropped moves alone.
#[test]
fn a_part_offset_moves_its_picture_by_exactly_that_much() {
    let texture = opaque_texture();
    // By segment index of STANDING: 0 body, 1 head, 2 right arm, 3 right hand, 4 left arm, 5 right leg, 6 left leg; ids are one more.
    let cases: [(u32, [f64; 2], &[usize]); 3] = [(3, [-3.0, 1.5], &[2, 3]), (1, [2.5, -1.0], &[0, 1, 2, 3, 4]), (6, [0.0, -4.0], &[5])];
    for facing in [0.0, 45.0, 90.0, 225.0] {
        for mirror in [false, true] {
            for roll in [0.0, 90.0, -135.0, 30.0] {
                for scale in [1.0, 1.7] {
                    let key = |offset: Option<(u32, [f64; 2])>| {
                        let mut key = standing(facing, roll, mirror);
                        key.scale = scale;
                        if let Some((id, offset)) = offset {
                            key.pose.parts.entry(id).or_default().offset = offset;
                        }
                        key
                    };
                    let build = |key: Key| draw_list(&styk_eval::prepare(load(&model_document(STANDING, &texture, &[key]))), 0.0, true);
                    let (still, still_list) = build(key(None));
                    for (id, offset, moving) in cases {
                        let what = format!("part {id} moved {offset:?}, facing {facing}, roll {roll}, mirrored {mirror}, scale {scale}");
                        let (moved, moved_list) = build(key(Some((id, offset))));
                        // The offset as the scene draws it: k scene units a texel, y up, mirrored with the figure, then rolled.
                        let k = UNIT * scale;
                        let d = turned([if mirror { -k } else { k } * offset[0], -k * offset[1]], [0.0, 0.0], if mirror { -roll } else { roll });
                        let (a, b) = (&still.objects[0], &moved.objects[0]);
                        for index in 0..7 {
                            for (p, q) in [(a.starts[index], b.starts[index]), (a.ends[index], b.ends[index])] {
                                if moving.contains(&index) {
                                    assert!(moved_to(p, d, q, 1e-3), "{what}: segment {index} is at {q:?}, {p:?} moved is {:?}", [p[0] + d[0], p[1] + d[1]]);
                                } else {
                                    assert_eq!(p, q, "{what}: segment {index} stays where it was");
                                }
                            }
                        }
                        for (p, q) in a.boxes.iter().zip(&b.boxes) {
                            assert_eq!((p.view, p.orientation, p.rest, p.depth, p.end_depth, p.centre_depth), (q.view, q.orientation, q.rest, q.depth, q.end_depth, q.centre_depth), "{what}");
                        }
                        // The same faces showing the same pictures (each face's picture is its own here); those of the parts that move
                        // moved by the offset. Their order is where the pictures now overlap (`boxes::order_parts`), so parts that
                        // overlap nothing may come in another order: what is drawn is the same.
                        let (p, q) = (faces(&still_list), faces(&moved_list));
                        assert_eq!(p.len(), q.len(), "{what}");
                        let rects = part_rects(moving);
                        for (face, p) in p.iter().enumerate() {
                            let rect = row(&still_list, p);
                            let q = q.iter().find(|q| row(&moved_list, q) == rect).unwrap_or_else(|| panic!("{what}: face {face} is drawn"));
                            let along = rects.iter().any(|r| same_rect(rect, *r));
                            for (c, e) in corners(p).iter().zip(corners(q)) {
                                let (c, e) = ([c[0] as f64, c[1] as f64], [e[0] as f64, e[1] as f64]);
                                assert!(moved_to(c, if along { d } else { [0.0; 2] }, e, if along { 2e-3 } else { 0.0 }), "{what}: face {face} at {e:?} from {c:?}");
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Between keys an offset tweens as a position does while the turns hold: an arm pulled out at the second key stretches out frame by
/// frame (the head's turn held all the way), an offset the same at both keys is held exactly, and the record tween writes the
/// tweened offset into the held `_stykBox`, in its place among the parts and every other field kept.
#[test]
fn an_offset_tweens_while_a_turn_holds() {
    let pose = |turn: f64, offset: [f64; 2]| boxes::PartPose { turn, offset, ..Default::default() };
    let keys = |arm: [f64; 2]| {
        let (mut first, mut second) = (Key::new(90.0), Key::new(90.0));
        first.pose.parts.extend([(2, pose(45.0, [0.0; 2])), (6, pose(0.0, [0.0, -2.0]))]);
        second.pose.parts.extend([(2, pose(-45.0, [0.0; 2])), (3, pose(0.0, arm)), (6, pose(0.0, [0.0, -2.0]))]);
        [first, second]
    };
    let tree = model_document(STANDING, support::BLANK_PNG, &keys([8.0, 4.0]));
    let prepared = styk_eval::prepare(load(&tree));
    // The same keys with the arm never pulled: where it hangs in every frame.
    let still = styk_eval::prepare(load(&model_document(STANDING, support::BLANK_PNG, &keys([0.0; 2]))));
    for tick in 1..10 {
        let t = tick as f64 / 10.0;
        let frame = prepared.evaluate(tick as f64);
        let shown = frame.objects[0].box_pose.as_deref().unwrap();
        assert_eq!(shown.part(2).turn, 45.0, "tick {tick}: the head's turn holds");
        let arm = shown.part(3).offset;
        assert!((arm[0] - 8.0 * t).abs() < 1e-9 && (arm[1] - 4.0 * t).abs() < 1e-9, "tick {tick}: the arm is pulled {arm:?}");
        assert_eq!(shown.part(6).offset, [0.0, -2.0], "tick {tick}: an offset both keys have is held as stored");
        let (scene, reference) = (geometry::build(&prepared.doc, &frame), geometry::build(&still.doc, &still.evaluate(tick as f64)));
        let d = [UNIT * arm[0], -UNIT * arm[1]];
        assert!(moved_to(reference.objects[0].starts[2], d, scene.objects[0].starts[2], 1e-3), "tick {tick}: the arm is drawn where it is pulled to");
        assert_eq!(placed(&prepared.doc, &scene.objects[0], 1).view, placed(&still.doc, &reference.objects[0], 1).view, "tick {tick}");
    }
    assert_eq!(prepared.evaluate(10.0).objects[0].box_pose.as_deref().unwrap().part(3).offset, [8.0, 4.0], "the second key as keyed");

    // The record tween: the held pose with the tweened offset in its place, the rest as the earlier key stores it.
    let records = styk_eval::records::Records::new(&tree, &prepared).unwrap();
    let half = records.native_interval(0, 0.5).unwrap();
    let record = half.get("objects").unwrap().item(0).unwrap();
    assert_eq!(
        styk_doc::json::to_string(record.get("_stykBox").unwrap()),
        r#"{"facing":90,"parts":{"2":{"turn":45,"tilt":0},"3":{"offset":[4,2]},"6":{"turn":0,"tilt":0,"offset":[0,-2]}}}"#
    );
}

/// What the interface reads follows a part's offset: the bounds reach the arm where it was pulled to, a click there picks it and a
/// click where it hung picks nothing, and its handle is where its end was drawn. The hand at its end has no handle while posing (a
/// node part reads as static: a place to join to, docs/engine/boxes.md, Joins), and its joint, what is held there, moves with it.
#[test]
fn bounds_picking_and_handles_follow_an_offset() {
    let texture = opaque_texture();
    let (x, y) = (200.0, 300.0);
    let mut key = Key::new(0.0);
    // The right arm (to the viewer's left seen from the front) pulled ten texels further out.
    key.pose.parts.insert(3, boxes::PartPose { offset: [-10.0, 0.0], ..Default::default() });
    let prepared = styk_eval::prepare(load(&model_document(STANDING, &texture, &[key])));
    let still = styk_eval::prepare(load(&model_document(STANDING, &texture, &[Key::new(0.0)])));
    let frame = prepared.evaluate(0.0);
    let bounds = drawlist::app_bounds(&geometry::build_only_measured(&prepared.doc, &frame, &[0]), &*prepared.doc)[0].unwrap();
    assert!((bounds[0] - (x - 18.0 * UNIT - 3.0)).abs() <= 1.0, "the arm's outer side is 18 texels out: {bounds:?}");
    let scene = geometry::build(&prepared.doc, &frame);
    let handles = picking::handles(&scene, &frame, &HandleOptions { selected_uid: Some(1), ..Default::default() }).unwrap();
    let pick = |point: [f64; 2]| picking::pick_segment(&scene, &frame, &handles.handles, point, &SegmentPickOptions { padding: 0.0, ..Default::default() }).unwrap().map(|hit| handles.handles[hit.handle].id);
    assert_eq!(pick([x - 16.0 * UNIT, y - 18.0 * UNIT]), Some(3), "the arm where it was pulled to");
    assert_eq!(pick([x - 6.0 * UNIT, y - 18.0 * UNIT]), None, "nothing where it hung");
    assert_eq!(pick([x, y - 18.0 * UNIT]), Some(1), "the body stays");
    let still_frame = still.evaluate(0.0);
    let still_scene = geometry::build(&still.doc, &still_frame);
    let still_handles = picking::handles(&still_scene, &still_frame, &HandleOptions { selected_uid: Some(1), ..Default::default() }).unwrap();
    let handle = |handles: &picking::Handles, id: u32| handles.handles.iter().find(|h| h.id == id).unwrap().point;
    for (id, d) in [(3, [-10.0 * UNIT, 0.0]), (2, [0.0, 0.0])] {
        assert!(moved_to(handle(&still_handles, id), d, handle(&handles, id), 1e-3), "segment {id}'s handle");
    }
    assert!(!handles.handles.iter().any(|h| h.id == 4), "no handle at the hand while posing");
    let figure = prepared.doc.figure(1).unwrap();
    let (was, now) = (still_scene.objects[0].joint(figure, 4).unwrap(), scene.objects[0].joint(figure, 4).unwrap());
    assert!(moved_to(was, [-10.0 * UNIT, 0.0], now, 1e-3), "the hand's joint moves with the arm");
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

/// Each face that points at the viewer is one face record, drawn back to front as a depth test shows them (the faces of a part, and
/// the parts of the figure).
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

/// A shell around a body, made for the test: one part whose first cube is a coat a texel wider than the cube inside it, which
/// hangs lower. Both have the same centre across, so only the faces' own depths tell which side is nearer.
const COATED: &str = r#"{"version":1,"name":"Coated","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,0,0],"end":[0,10,0],"cubes":[
  {"origin":[-5,6,-5],"size":[10,8,10],"uv":[0,0]},{"origin":[-4.5,2,-4.5],"size":[9,11,9],"uv":[0,32]}]}]}"#;

/// Within a part the faces are drawn back to front as a depth test shows them, not by their cubes' centres: from every side a coat
/// shows its own nearer face over the body inside it (a cube listed before another can be nearer).
#[test]
fn within_a_part_a_nearer_face_draws_later_whichever_cube_it_belongs_to() {
    let keys = [Key::new(0.0), Key::new(90.0), Key::new(180.0), Key::new(270.0)];
    let prepared = styk_eval::prepare(load(&model_document(COATED, &opaque_texture(), &keys)));
    let model = boxes::parse_model(&json(COATED)).unwrap();
    let rect = |cube: usize, face: Face| {
        let c = &model.parts[0].part.cubes[cube];
        let boxes::Uv::Layout(uv) = c.uv else { unreachable!() };
        layout_rect(uv, c.size, face)
    };
    for (tick, face) in [(0.0, Face::Front), (10.0, Face::Right), (20.0, Face::Back), (30.0, Face::Left)] {
        let (_, list) = draw_list(&prepared, tick, true);
        let find = |rect: [f32; 4]| faces(&list).iter().position(|p| same_rect(row(&list, p), rect));
        let (coat, inside) = (find(rect(0, face)).expect("the coat's face"), find(rect(1, face)).expect("the body's face"));
        assert!(coat > inside, "tick {tick}: the coat's {face:?} side ({coat}) is drawn over the body's ({inside})");
    }
}

/// Parts stack back to front with the figure's own stacking values (seen from its right side, the left arm behind the body and the
/// right arm in front), and a part whose stacking the pose sets keeps it.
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

/// The order of a part's faces is worked out in its own view and kept with the part for each orientation it is seen in
/// (`boxes::face_order`): a swing, a roll, a mirror and a scale move the part's boxes together in the picture and change no depth and
/// no overlap between them, so the part's faces come in the same order whichever of them the pose has; and the part keeps at most
/// `KEPT_ORDERS` orientations.
#[test]
fn a_parts_face_order_is_its_views_whatever_swings_rolls_or_mirrors_it() {
    let model = boxes::parse_model(&json(COATED)).unwrap();
    let sequence = |key: Key| {
        let prepared = styk_eval::prepare(load(&model_document(COATED, &opaque_texture(), &[key])));
        let (_, list) = draw_list(&prepared, 0.0, true);
        faces(&list).iter().map(|p| row(&list, p)).collect::<Vec<_>>()
    };
    for facing in [45.0, 135.0, 315.0] {
        let still = sequence(Key::new(facing));
        assert!(still.len() >= 4, "facing {facing}: both cubes show faces");
        let poses = [
            Key { swings: vec![(0, 0.6)], ..Key::new(facing) },
            Key { pose: Pose { facing, roll: 37.0, ..Default::default() }, ..Key::new(facing) },
            Key { mirror: true, ..Key::new(facing) },
            Key { scale: 1.7, ..Key::new(facing) },
        ];
        for (at, key) in poses.into_iter().enumerate() {
            let posed = sequence(key);
            assert_eq!(posed, still, "facing {facing}, pose {at}: the same faces in the same order");
        }
    }
    // Seen in more orientations than it keeps, a part keeps the first of them and works the others out each time, alike.
    let part = &model.parts[0].part;
    let first = boxes::face_order(part, &boxes::orientation(&boxes::IDENTITY, boxes::View { turn: 1, tilt: 0, steps: 16 }));
    for at in 0..2 * boxes::KEPT_ORDERS as u32 {
        boxes::face_order(part, &boxes::rotation_matrix([at as f64 * 1.3, at as f64 * 2.9, 0.0]));
    }
    assert_eq!(part.orders.len(), boxes::KEPT_ORDERS);
    assert_eq!(boxes::face_order(part, &boxes::orientation(&boxes::IDENTITY, boxes::View { turn: 1, tilt: 0, steps: 16 })), first);
}

/// A bar crossing in front of a body seen at three quarters, its centre far off to the side and farther than the body's: the bar is
/// drawn after the body, and a click where they overlap takes the bar, the body behind it second (`box_parts_at`, `pick_segment`):
/// picking goes by the order the faces are drawn in.
const ACROSS: &str = r#"{"version":1,"name":"Across","texture":{"w":64,"h":64},"steps":16,"parts":[
 {"id":"body","parent":null,"pivot":[0,0,0],"end":[0,10,0],"cubes":[{"origin":[-4,0,-2],"size":[8,10,4],"uv":[0,0]}]},
 {"id":"bar","parent":null,"pivot":[-6,5,4],"end":[-6,9,4],"cubes":[{"origin":[-6,4,3],"size":[40,2,2],
  "uv":{"front":{"uv":[0,40],"size":[8,2]},"back":{"uv":[0,44],"size":[8,2]},"right":{"uv":[10,40],"size":[2,2]},"left":{"uv":[14,40],"size":[2,2]},
   "top":{"uv":[0,48],"size":[8,2]},"bottom":{"uv":[0,52],"size":[8,2]}}}]}]}"#;

#[test]
fn a_part_drawn_in_front_is_the_one_a_click_takes() {
    let (body, bar) = (0usize, 1usize);
    let prepared = styk_eval::prepare(load(&model_document(ACROSS, &opaque_texture(), &[Key::new(22.5)])));
    let frame = prepared.evaluate(0.0);
    let (scene, list) = draw_list(&prepared, 0.0, true);
    let figure = prepared.doc.figure(frame.objects[0].figure).unwrap();
    // The part each face record is of: the bar's pictures are all in the lower half of the texture.
    let drawn: Vec<usize> = faces(&list).iter().map(|p| if row(&list, p)[1] >= 40.0 { bar } else { body }).collect();
    assert!(drawn.iter().rposition(|&part| part == body) < drawn.iter().position(|&part| part == bar), "the body, then the bar: {drawn:?}");
    // A point of the bar's front at (-2, 5, 5) of the model, in front of the body there.
    let (s, c) = 22.5f64.to_radians().sin_cos();
    let point = [200.0 + UNIT * (c * -2.0 + s * 5.0), 300.0 - UNIT * 5.0];
    let segment_id = |index: usize| figure.segments[index].id;
    let under: Vec<u32> = picking::box_parts_at(&scene, &frame, 0, point, 0.0).into_iter().map(segment_id).collect();
    assert_eq!(under, [bar as u32 + 1, body as u32 + 1], "the bar, then the body behind it");
    let handles = picking::handles(&scene, &frame, &HandleOptions { selected_uid: Some(1), ..Default::default() }).unwrap();
    let hit = picking::pick_segment(&scene, &frame, &handles.handles, point, &SegmentPickOptions { padding: 0.0, ..Default::default() }).unwrap();
    assert_eq!(hit.map(|hit| handles.handles[hit.handle].id), Some(bar as u32 + 1));
}

/// Faces that meet share their corners exactly (styk-draw `F_FACE`): a cube seen turned and tilted shows three faces with seven
/// corners between them, each the same `f32` point in every record that has it.
#[test]
fn faces_that_meet_share_their_corners_exactly() {
    let mut key = Key::new(45.0);
    key.pose.steps = Some(16);
    // The head turned a step more and tilted: three faces, at fractional places.
    key.pose.parts.insert(2, boxes::PartPose { turn: 22.5, tilt: 22.5, ..Default::default() });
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
    // What a click on artwork asks of the figure it hit (`box_part_at`): the same parts, by segment index, with no handles.
    let segment_id = |index: usize| prepared.doc.figure(frame.objects[0].figure).unwrap().segments[index].id;
    let part = |point: [f64; 2]| picking::box_part_at(&scene, &frame, 0, point, 0.0).map(segment_id);
    assert_eq!(part([x, y - 28.0 * UNIT]), Some(support::HEAD));
    assert_eq!(part([x, y - 18.0 * UNIT]), Some(support::BODY));
    assert_eq!(part([x - 6.0 * UNIT, y - 18.0 * UNIT]), Some(support::RIGHT_ARM));
    assert_eq!(part([x + 30.0 * UNIT, y - 18.0 * UNIT]), None);
    assert_eq!(picking::box_part_at(&scene, &frame, 0, [f64::NAN, 0.0], 0.0), None);

    // Seen from the side the arms and the body overlap: every part under the point, nearest first (`box_parts_at`), the near arm,
    // the body, the far arm; what a click again on the place goes through.
    let prepared = styk_eval::prepare(load(&model_document(support::MODEL, &opaque_texture(), &[Key::new(90.0)])));
    let frame = prepared.evaluate(0.0);
    let scene = geometry::build_only_measured(&prepared.doc, &frame, &[0]);
    let segment_id = |index: usize| prepared.doc.figure(frame.objects[0].figure).unwrap().segments[index].id;
    let behind: Vec<u32> = picking::box_parts_at(&scene, &frame, 0, [x, y - 18.0 * UNIT], 0.0).into_iter().map(segment_id).collect();
    assert_eq!(behind.len(), 3, "{behind:?}");
    assert_eq!(behind[1], support::BODY, "the body between the arms: {behind:?}");
    assert!([support::RIGHT_ARM, support::LEFT_ARM].contains(&behind[0]) && [support::RIGHT_ARM, support::LEFT_ARM].contains(&behind[2]) && behind[0] != behind[2]);
    assert_eq!(picking::box_part_at(&scene, &frame, 0, [x, y - 18.0 * UNIT], 0.0).map(segment_id), Some(behind[0]), "the nearest is the one a click takes");
}
