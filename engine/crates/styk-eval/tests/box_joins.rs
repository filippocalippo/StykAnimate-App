//! Figures joined to the parts of box figures (docs/engine/boxes.md, "Joins"): where a held figure starts in every view, its place
//! in painter order beside its holder by the depth of the part it is held by, the orientation an item inherits from that part, chains
//! of held figures, stick figures as holders and as held figures, and a build kept across a change of the holder's view. Every
//! document is made here or by `support/boxes.rs`: nothing of any game.

use std::sync::Arc;

use styk_doc::Value;
use styk_eval::boxes::{self, Orientation, View};
use styk_eval::doc::Document;
use styk_eval::eval::Frame;
use styk_eval::geometry;

#[path = "support/boxes.rs"]
mod support;

/// A made-up sword shaped as the item builder (`src/game-art/item-shapes.mjs`) shapes one, with its picture's ink taken as one slab:
/// one part a texel deep, the picture on the front and mirrored on the back, the grip at the origin and a node at the tip. It
/// inherits.
const SWORD: &str = r#"{"version":1,"name":"Test sword","texture":{"w":14,"h":14},"steps":8,"item":true,"inherit":true,"parts":[
 {"id":"item","name":"Test sword","parent":null,"pivot":[0,0,0],"end":[12,12,0],"cubes":[{"origin":[-1.5,-1.5,-0.5],"size":[14,14,1],
  "uv":{"front":{"uv":[0,0],"size":[14,14]},"back":{"uv":[14,0],"size":[-14,14]},"right":{"uv":[0,0],"size":[1,14]},
   "left":{"uv":[13,0],"size":[1,14]},"top":{"uv":[0,0],"size":[14,1]},"bottom":{"uv":[0,13],"size":[14,1]}}}]},
 {"id":"tip","name":"Tip","parent":"item","node":true,"pivot":[12,12,0],"end":[12,12,0],"cubes":[]}]}"#;

const SWORD_FIGURE: u32 = 9;
/// The sword's segments: its part and the node at its tip.
const BLADE: u32 = 1;
const TIP: u32 = 2;
const HOLDER_ANGLES: &str = "[-1.5707963267948966,-1.5707963267948966,1.5,1.6,1.5,2]";
const SWORD_ANGLES: &str = "[-0.7853981633974483,-0.7853981633974483]";
const PLAIN_ANGLES: &str = "[-1.5,-1.4]";

/// One object of a key.
#[derive(Clone)]
struct Placed {
    uid: u32,
    figure: u32,
    root: [f64; 2],
    angles: String,
    pose: String,
    /// The object it is joined to (its uid) and the handle.
    join: Option<(u32, u32)>,
    z: f64,
}

fn placed(uid: u32, figure: u32, angles: &str, pose: &str) -> Placed {
    Placed { uid, figure, root: [100.0 * uid as f64, 200.0], angles: angles.to_string(), pose: pose.to_string(), join: None, z: 0.0 }
}

impl Placed {
    fn held_by(mut self, uid: u32, handle: u32) -> Placed {
        self.join = Some((uid, handle));
        self
    }
}

fn json(text: &str) -> Value {
    styk_doc::json::parse(text.as_bytes()).expect("JSON")
}

fn sword_figure() -> String {
    let record = json(SWORD);
    let model = boxes::parse_model(&record).expect("the sword reads");
    styk_doc::json::to_string(&boxes::figure_from_model(&record, &model, SWORD_FIGURE, support::BLANK_PNG, 3.0))
}

/// A document of the test figures with one key a list, objects in the order given (their slots and draw order), `layers` the
/// document's `_styk.layers` when given.
fn document(keys: &[Vec<Placed>], layers: Option<&str>) -> Value {
    let keyframes: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(at, objects)| {
            let slot_of = |uid: u32| objects.iter().position(|o| o.uid == uid).expect("a joined object is in the key");
            let records: Vec<String> = objects
                .iter()
                .enumerate()
                .map(|(slot, o)| {
                    let join = o.join.map_or("null".to_string(), |(uid, handle)| format!(r#"{{"target_object_slot":{},"target_unique_id":{uid},"target_handle_id":{handle}}}"#, slot_of(uid)));
                    let pose = if o.pose.is_empty() { String::new() } else { format!(r#","_stykBox":{}"#, o.pose) };
                    let z = if o.z == 0.0 { String::new() } else { format!(r#","_stykZIndex":{}"#, o.z) };
                    format!(
                        r#"{{"object_slot":{slot},"unique_id":{},"figure_type_id":{},"root_x":{},"root_y":{},"scale":1,"color_override_raw":0,"field28":0,"angles":{},"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":{join}{pose}{z}}}"#,
                        o.uid, o.figure, o.root[0], o.root[1], o.angles
                    )
                })
                .collect();
            let order: Vec<String> = (0..objects.len()).map(|slot| slot.to_string()).collect();
            let uids: Vec<String> = objects.iter().map(|o| o.uid.to_string()).collect();
            format!(
                r#"{{"duration_raw":10,"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{}],"object_count":{},"object_draw_order":[{}],"object_draw_order_unique_ids":[{}],"_styk":{{"frameId":"key-{at}"}}}}"#,
                records.join(","),
                objects.len(),
                order.join(","),
                uids.join(",")
            )
        })
        .collect();
    let layers = layers.map_or(String::new(), |layers| format!(r#","_styk":{{"layers":{layers}}}"#));
    json(&format!(
        r#"{{"version":5,"canvas_width":800,"canvas_height":600,"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{},{},{}],"keyframes":[{}]{layers}}}"#,
        support::figure(support::BLANK_PNG),
        support::plain_figure(),
        sword_figure(),
        keyframes.join(",")
    ))
}

fn load(tree: &Value) -> Document {
    let doc = styk_eval::from_value(tree, "joins").expect("the document converts");
    assert!(!doc.notes.iter().any(|note| note.contains("box")), "{:?}", doc.notes);
    doc
}

/// The slot of the object `uid` in a frame.
fn slot(frame: &Frame, uid: u32) -> usize {
    frame.objects.iter().position(|o| o.uid == uid).unwrap()
}

/// Where `uid` comes in the frame's painter order.
fn painted(frame: &Frame, uid: u32) -> usize {
    let at = slot(frame, uid) as u32;
    frame.draw_order.iter().position(|&s| s == at).unwrap()
}

/// The segment index of segment id `id` of figure `figure`.
fn index(doc: &Document, figure: u32, id: u32) -> usize {
    doc.figure(figure).unwrap().segments.iter().position(|s| s.id == id).unwrap()
}

/// Where the part that is segment `id` of the box figure of object `uid` is seen from, in the built scene.
fn orientation(doc: &Document, frame: &Frame, scene: &geometry::Scene, uid: u32, id: u32) -> Orientation {
    let object = &frame.objects[slot(frame, uid)];
    let figure = doc.figure(object.figure).unwrap();
    let position = figure.box_figure.as_ref().unwrap().position[index(doc, object.figure, id)] as usize;
    scene.objects[slot(frame, uid)].boxes[position].orientation
}

fn holder_pose(facing: f64, arm_tilt: f64) -> String {
    format!(r#"{{"facing":{facing},"steps":16,"parts":{{"3":{{"tilt":{arm_tilt}}}}}}}"#)
}

const SWORD_POSE: &str = r#"{"facing":270}"#;

/// A sword in the right hand of a box figure starts at the hand in every view, arm down and arm raised; it is drawn in front of
/// its holder when the hand is nearer the viewer than the holder's upright axis (or level with it) and behind it when farther;
/// and it is seen in the hand's orientation, turned by its own facing.
#[test]
fn a_held_sword_sits_in_the_hand_in_front_or_behind_and_turns_with_it() {
    for tilt in [0.0, -90.0] {
        let mut seen = (0, 0);
        for step in 0..16 {
            let facing = step as f64 * 22.5;
            let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(facing, tilt)), placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
            let prepared = styk_eval::prepare(load(&document(&keys, None)));
            let frame = prepared.evaluate(0.0);
            let scene = geometry::build(&prepared.doc, &frame);
            let holder = prepared.doc.figure(support::FIGURE).unwrap();
            let hand = index(&prepared.doc, support::FIGURE, support::RIGHT_HAND);
            // In the hand.
            assert_eq!(scene.objects[1].root, scene.objects[0].joint(holder, support::RIGHT_HAND).unwrap(), "facing {facing}, tilt {tilt}");
            // In front or behind, by the hand's depth; level with the holder's axis, by the way the sword points.
            let found = boxes::locate(holder, frame.objects[0].box_pose.as_deref(), None, hand).unwrap();
            let front = painted(&frame, 2) > painted(&frame, 1);
            let sword = prepared.doc.figure(SWORD_FIGURE).unwrap();
            let points = boxes::locate(sword, frame.objects[1].box_pose.as_deref(), Some(&found.orientation), 0).unwrap().end_depth;
            let expected = if found.end_depth != 0.0 { found.end_depth > 0.0 } else { points >= 0.0 };
            assert_eq!(front, expected, "facing {facing}, tilt {tilt}: the hand is {} deep, the sword points {points}", found.end_depth);
            if front { seen.0 += 1 } else { seen.1 += 1 }
            // Turned with the hand: the hand's orientation, then the sword's own facing.
            let expected = found.orientation.carry(&boxes::IDENTITY, View::facing(frame.objects[1].box_pose.as_deref(), 8));
            assert_eq!(orientation(&prepared.doc, &frame, &scene, 2, BLADE), expected, "facing {facing}, tilt {tilt}");
            assert_eq!(orientation(&prepared.doc, &frame, &scene, 1, support::RIGHT_HAND), found.orientation);
        }
        // Arm down the hand is level with the axis seen from the front and the back (in front), nearer from the right (front),
        // farther from the left (behind); raised forward it is nearer whenever the front is.
        assert!(seen.0 > 0 && seen.1 > 0, "tilt {tilt}: {seen:?}");
    }
    // Seen from the holder's right, the right hand is in front; from its left, behind. Seen from the front or the back the hand is
    // level with the holder's axis, and the sword held forward is in front from the front and behind from the back.
    for (facing, front) in [(90.0, true), (270.0, false), (0.0, true), (180.0, false)] {
        let keys = [vec![placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND), placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(facing, 0.0))]];
        let prepared = styk_eval::prepare(load(&document(&keys, None)));
        let frame = prepared.evaluate(0.0);
        assert_eq!(painted(&frame, 2) > painted(&frame, 1), front, "facing {facing}: listed before its holder, it is placed by depth");
    }
}

/// A person's own stacking wins: a held figure whose stacking order (`_stykZIndex`) is not its holder's keeps the place it gives,
/// and so does one on another layer.
#[test]
fn a_stacking_order_or_a_layer_of_its_own_keeps_a_held_figure_where_it_is() {
    for (z, front) in [(1.0, true), (-1.0, false)] {
        // Seen from the left the hand is behind: a higher stacking order still draws the sword in front.
        let mut sword = placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND);
        sword.z = z;
        let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(if front { 270.0 } else { 90.0 }, 0.0)), sword]];
        let prepared = styk_eval::prepare(load(&document(&keys, None)));
        let frame = prepared.evaluate(0.0);
        assert_eq!(painted(&frame, 2) > painted(&frame, 1), front, "stacking {z}");
    }
    // On a layer above its holder's, the sword is drawn in front even where the hand is behind.
    let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(270.0, 0.0)), placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
    let layers = r#"{"order":["back","front"],"assignments":{"1":"back","2":"front"},"defaultLayerId":"back"}"#;
    let prepared = styk_eval::prepare(load(&document(&keys, Some(layers))));
    let frame = prepared.evaluate(0.0);
    assert!(painted(&frame, 2) > painted(&frame, 1));
    // On the same layer, the hand's depth decides.
    let same = r#"{"order":["back","front"],"assignments":{"1":"back","2":"back"},"defaultLayerId":"back"}"#;
    let prepared = styk_eval::prepare(load(&document(&keys, Some(same))));
    let frame = prepared.evaluate(0.0);
    assert!(painted(&frame, 2) < painted(&frame, 1));
}

/// Only an item inherits: a box figure that does not ask for it keeps its own facing when joined to a hand, and an item joined to a
/// stick figure, or to nothing, has only its own facing. A stick figure held by a box part is ordered by the same rule.
#[test]
fn only_an_item_inherits_and_stick_figures_hold_and_are_held() {
    let keys = [vec![
        placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(90.0, 45.0)),
        placed(2, support::FIGURE, HOLDER_ANGLES, r#"{"facing":45}"#).held_by(1, support::RIGHT_HAND),
        placed(3, support::PLAIN_FIGURE, PLAIN_ANGLES, ""),
        placed(4, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(3, 2),
        placed(5, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE),
        placed(6, support::PLAIN_FIGURE, PLAIN_ANGLES, "").held_by(1, support::RIGHT_HAND),
    ]];
    let prepared = styk_eval::prepare(load(&document(&keys, None)));
    let frame = prepared.evaluate(0.0);
    let scene = geometry::build(&prepared.doc, &frame);
    let doll_root = orientation(&prepared.doc, &frame, &scene, 2, support::BODY);
    assert_eq!(doll_root.turn, 2, "a box figure that does not inherit has its own facing: 45 degrees, two sixteenths");
    let own = Orientation::facing(View { turn: 6, tilt: 0, steps: 8 });
    // The sword in a stick figure's hand: at the hand, in its own facing.
    let stick = prepared.doc.figure(support::PLAIN_FIGURE).unwrap();
    assert_eq!(scene.objects[3].root, scene.objects[2].joint(stick, 2).unwrap());
    assert_eq!(orientation(&prepared.doc, &frame, &scene, 4, BLADE), own);
    assert_eq!(orientation(&prepared.doc, &frame, &scene, 5, BLADE), own, "joined to nothing");
    // A stick figure in the right hand, seen from the holder's right, is in front of it, after the doll in the same hand (the doll
    // stays where it was listed among the figures held in front: they are level).
    assert_eq!(scene.objects[5].root, scene.objects[0].joint(prepared.doc.figure(support::FIGURE).unwrap(), support::RIGHT_HAND).unwrap());
    assert!(painted(&frame, 6) > painted(&frame, 1) && painted(&frame, 2) > painted(&frame, 1));
    assert_eq!(painted(&frame, 6), painted(&frame, 1) + 2, "the figures a holder holds in front come right after it");
}

/// Chains: a sword held by a figure held by a box figure comes with its holder, wherever the depth puts that one; and an item held
/// by an item's tip takes the orientation of that tip, which the first item took from the hand.
#[test]
fn chains_of_held_figures_stay_together() {
    for facing in [90.0, 270.0] {
        let keys = [vec![
            placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(facing, 0.0)),
            placed(3, support::PLAIN_FIGURE, PLAIN_ANGLES, ""),
            placed(2, support::FIGURE, HOLDER_ANGLES, r#"{"facing":90}"#).held_by(1, support::RIGHT_HAND),
            placed(4, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(2, support::RIGHT_HAND),
            placed(5, SWORD_FIGURE, SWORD_ANGLES, r#"{"facing":315}"#).held_by(4, TIP),
        ]];
        let prepared = styk_eval::prepare(load(&document(&keys, None)));
        let frame = prepared.evaluate(0.0);
        let scene = geometry::build(&prepared.doc, &frame);
        let (holder, doll, sword, second) = (painted(&frame, 1), painted(&frame, 2), painted(&frame, 4), painted(&frame, 5));
        // The doll is in front of the holder from its right, behind from its left; its sword (in front: the doll's right hand faces
        // the viewer) right after it, and the sword on the sword's tip (level with the first sword's axis, pointing at the viewer)
        // after that, all next to one another.
        assert_eq!(doll > holder, facing == 90.0, "facing {facing}");
        assert_eq!((sword, second), (doll + 1, doll + 2), "facing {facing}: {:?}", frame.draw_order);
        assert!(painted(&frame, 3) < holder.min(doll) || painted(&frame, 3) > holder.max(second), "the stick figure is not inside the chain");
        // The second sword takes the first one's tip, which carries the first one's orientation.
        let tip = orientation(&prepared.doc, &frame, &scene, 4, TIP);
        assert_eq!(tip, orientation(&prepared.doc, &frame, &scene, 4, BLADE));
        assert_eq!(orientation(&prepared.doc, &frame, &scene, 5, BLADE), tip.carry(&boxes::IDENTITY, View { turn: 7, tilt: 0, steps: 8 }));
        let sword_figure = prepared.doc.figure(SWORD_FIGURE).unwrap();
        assert_eq!(scene.objects[4].root, scene.objects[3].joint(sword_figure, TIP).unwrap());
    }
}

/// A held item is built again when its hand turns though the hand stays where it was (a node turned about its own pivot): the build
/// of the item a memory kept is reused only while the orientation it inherited is the same.
#[test]
fn a_kept_build_follows_the_holders_view() {
    let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, &holder_pose(90.0, 0.0)), placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
    let prepared = styk_eval::prepare(load(&document(&keys, None)));
    let first = prepared.evaluate(0.0);
    let mut memory = geometry::BuildMemory::default();
    let before = geometry::build_remembering(&prepared.doc, &first, &mut memory);
    let kept = memory.built_in(1);
    // Built again with nothing changed: the sword is the build kept.
    let again = geometry::build_remembering(&prepared.doc, &first, &mut memory);
    assert_eq!(memory.built_in(1), kept);
    assert_eq!(again.objects[1].boxes[0].orientation, before.objects[1].boxes[0].orientation);
    // The holder's hand turned a quarter about its own pivot: the joint stays, the sword object is the same node of the frame.
    let mut turned = first.clone();
    let mut holder = (*turned.objects[0]).clone();
    let mut pose = (**holder.box_pose.as_ref().unwrap()).clone();
    pose.parts.entry(support::RIGHT_HAND).or_default().turn = 90.0;
    holder.box_pose = Some(Arc::new(pose));
    turned.objects[0] = Arc::new(holder);
    assert!(Arc::ptr_eq(&turned.objects[1], &first.objects[1]));
    let after = geometry::build_remembering(&prepared.doc, &turned, &mut memory);
    assert_eq!(after.objects[1].root, before.objects[1].root, "the hand did not move");
    assert_ne!(memory.built_in(1), kept, "the sword was built again");
    let hand = boxes::locate(prepared.doc.figure(support::FIGURE).unwrap(), turned.objects[0].box_pose.as_deref(), None, index(&prepared.doc, support::FIGURE, support::RIGHT_HAND)).unwrap();
    assert_eq!(after.objects[1].boxes[0].orientation, hand.orientation.carry(&boxes::IDENTITY, View { turn: 6, tilt: 0, steps: 8 }));
    assert_ne!(after.objects[1].boxes[0].orientation, before.objects[1].boxes[0].orientation);
    // Built from scratch, the frame gives the same scene.
    assert_eq!(geometry::build(&prepared.doc, &turned).objects[1].boxes[0].orientation, after.objects[1].boxes[0].orientation);
}

/// `p` turned `degrees` clockwise as the viewer sees it about `about` (the scene's Y grows downward).
fn turned(p: [f64; 2], about: [f64; 2], degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    let (x, y) = (p[0] - about[0], p[1] - about[1]);
    [about[0] + x * c - y * s, about[1] + x * s + y * c]
}

/// The stored angles of the sword in the right hand of a holder posed `holder` (its box pose's JSON): at rest in the orientation
/// the hand gives it, its blade swung `swing` more (the engine's own functions).
fn sword_angles(holder: &str, swing: f64) -> String {
    let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, holder), placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
    let doc = load(&document(&keys, None));
    let figure = doc.figure(support::FIGURE).unwrap();
    let pose = boxes::parse_pose(&json(holder)).unwrap();
    let hand = boxes::locate(figure, Some(&pose), None, index(&doc, support::FIGURE, support::RIGHT_HAND)).unwrap().orientation;
    let sword = doc.figure(SWORD_FIGURE).unwrap();
    let mut rest = vec![0.0; sword.segments.len()];
    boxes::rest_angles_held(sword, Some(&boxes::parse_pose(&json(SWORD_POSE)).unwrap()), Some(&hand), 1.0, false, &mut rest);
    rest[0] += swing;
    styk_doc::json::to_string(&Value::nums(&rest))
}

/// A sword in a rolling figure's hand stays in the hand: whatever its holder's roll, it starts at the hand, it is seen in the
/// hand's orientation (which carries the roll) turned by its own facing, and resting in the hand alike, the holder and the sword
/// together are the upright picture turned about the holder's origin.
#[test]
fn a_sword_in_a_rolled_figures_hand_stays_in_the_hand() {
    // The holder's parts keep their swings rolled: each stored angle turned by the roll, as rotating a figure turns them.
    let build = |holder: &str, roll: f64| {
        let angles: Vec<f64> = json(HOLDER_ANGLES).numbers().unwrap().iter().map(|a| a + roll.to_radians()).collect();
        let keys = [vec![placed(1, support::FIGURE, &styk_doc::json::to_string(&Value::nums(&angles)), holder), placed(2, SWORD_FIGURE, &sword_angles(holder, 0.2), SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
        let prepared = styk_eval::prepare(load(&document(&keys, None)));
        let frame = prepared.evaluate(0.0);
        let scene = geometry::build(&prepared.doc, &frame);
        (prepared, frame, scene)
    };
    let (_, _, upright) = build(r#"{"facing":90}"#, 0.0);
    for roll in [90.0, -45.0, 180.0] {
        let (prepared, frame, rolled) = build(&format!(r#"{{"facing":90,"roll":{roll}}}"#), roll);
        let holder = prepared.doc.figure(support::FIGURE).unwrap();
        assert_eq!(rolled.objects[1].root, rolled.objects[0].joint(holder, support::RIGHT_HAND).unwrap(), "roll {roll}: in the hand");
        let hand = orientation(&prepared.doc, &frame, &rolled, 1, support::RIGHT_HAND);
        assert_eq!(hand.roll, boxes::roll_trig(roll), "roll {roll}: the hand carries the roll");
        assert_eq!(orientation(&prepared.doc, &frame, &rolled, 2, BLADE), hand.carry(&boxes::IDENTITY, View { turn: 6, tilt: 0, steps: 8 }), "roll {roll}");
        let root = rolled.objects[0].root;
        for object in [0, 1] {
            for (at, (p, q)) in upright.objects[object].ends.iter().zip(&rolled.objects[object].ends).enumerate() {
                let expected = turned(*p, root, roll);
                assert!((q[0] - expected[0]).abs() < 1e-3 && (q[1] - expected[1]).abs() < 1e-3, "roll {roll}: figure {object}, handle {at} at {q:?}, not {expected:?}");
            }
        }
        let sword = prepared.doc.figure(SWORD_FIGURE).unwrap();
        let (a, b) = (upright.objects[1].boxes[0].picture, rolled.objects[1].boxes[0].picture);
        for corner in sword.segments[0].box_part.as_ref().unwrap().cubes[0].corners {
            let (p, q) = (turned(a.point(corner), root, roll), b.point(corner));
            assert!((p[0] - q[0]).abs() < 1e-3 && (p[1] - q[1]).abs() < 1e-3, "roll {roll}: the blade's corner at {q:?}, not {p:?} (it starts at the hand's joint, rounded as joints are)");
        }
    }
}

/// A sword in a hand that was pulled away stays in the hand: the arm's offset (in the holder's own frame, so turned by its roll)
/// moves the hand and the sword in it by as much, in every view and rolled, and the sword is seen and ordered as it was.
#[test]
fn a_sword_in_a_hand_pulled_away_stays_in_the_hand() {
    for facing in [0.0, 90.0, 225.0] {
        for roll in [0.0, -90.0, 30.0] {
            let build = |offset: &str| {
                let holder = format!(r#"{{"facing":{facing},"roll":{roll},"steps":16,"parts":{{"3":{{"tilt":-45{offset}}}}}}}"#);
                let keys = [vec![placed(1, support::FIGURE, HOLDER_ANGLES, &holder), placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE).held_by(1, support::RIGHT_HAND)]];
                let prepared = styk_eval::prepare(load(&document(&keys, None)));
                let frame = prepared.evaluate(0.0);
                let scene = geometry::build(&prepared.doc, &frame);
                (prepared, frame, scene)
            };
            let (_, still_frame, still) = build("");
            let (prepared, frame, pulled) = build(r#","offset":[-4,3]"#);
            let what = format!("facing {facing}, roll {roll}");
            let holder = prepared.doc.figure(support::FIGURE).unwrap();
            // Four scene units a texel, y up, then rolled with the holder.
            let d = turned([-16.0, -12.0], [0.0, 0.0], roll);
            let (hand, before) = (pulled.objects[0].joint(holder, support::RIGHT_HAND).unwrap(), still.objects[0].joint(holder, support::RIGHT_HAND).unwrap());
            assert!((hand[0] - before[0] - d[0]).abs() < 1e-3 && (hand[1] - before[1] - d[1]).abs() < 1e-3, "{what}: the hand at {hand:?}, from {before:?}");
            assert_eq!(pulled.objects[1].root, hand, "{what}: the sword is in the hand");
            // Every part of the sword moved with the hand and seen, swung and as deep as it was.
            for (p, q) in still.objects[1].boxes.iter().zip(&pulled.objects[1].boxes) {
                let (a, b) = (p.picture.start, q.picture.start);
                assert!((b[0] - a[0] - d[0]).abs() < 1e-3 && (b[1] - a[1] - d[1]).abs() < 1e-3, "{what}: a part of the sword at {b:?}, from {a:?}");
                assert_eq!((p.orientation, p.rest, p.picture.linear, p.depth, p.end_depth), (q.orientation, q.rest, q.picture.linear, q.depth, q.end_depth), "{what}: seen as it was");
            }
            assert_eq!(painted(&frame, 2) > painted(&frame, 1), painted(&still_frame, 2) > painted(&still_frame, 1), "{what}: in front or behind as it was");
        }
    }
}

/// A held item's swing tweens from the rest direction its hand gave it at each key to the one it gives it at the next, laid on the
/// hand's orientation on show: between a key where its holder faces right and one where it faces the viewer (the holder's view held
/// between them), and between a key where its holder stands and one where it lies on its back (the roll tweened), the sword swings
/// from one key's swing to the other's and never sweeps through the difference of its rest directions.
#[test]
fn a_held_items_swing_tweens_against_what_its_hand_gives_it() {
    for (first, second) in [(r#"{"facing":90}"#, r#"{"facing":0}"#), (r#"{"facing":90}"#, r#"{"facing":90,"roll":-90}"#), (r#"{"facing":45,"roll":30}"#, r#"{"facing":180,"roll":120}"#)] {
        let keys = [
            vec![placed(1, support::FIGURE, HOLDER_ANGLES, first), placed(2, SWORD_FIGURE, &sword_angles(first, 0.3), SWORD_POSE).held_by(1, support::RIGHT_HAND)],
            vec![placed(1, support::FIGURE, HOLDER_ANGLES, second), placed(2, SWORD_FIGURE, &sword_angles(second, -0.3), SWORD_POSE).held_by(1, support::RIGHT_HAND)],
        ];
        let prepared = styk_eval::prepare(load(&document(&keys, None)));
        let holder = prepared.doc.figure(support::FIGURE).unwrap();
        let sword = prepared.doc.figure(SWORD_FIGURE).unwrap();
        for tick in 1..10 {
            let t = tick as f64 / 10.0;
            let frame = prepared.evaluate(tick as f64);
            // The hand on show: the holder's pose as the tween shows it.
            let hand = boxes::locate(holder, frame.objects[0].box_pose.as_deref(), None, index(&prepared.doc, support::FIGURE, support::RIGHT_HAND)).unwrap().orientation;
            let mut rest = vec![0.0; sword.segments.len()];
            boxes::rest_angles_held(sword, frame.objects[1].box_pose.as_deref(), Some(&hand), 1.0, false, &mut rest);
            let swing = frame.objects[1].angles[0] - rest[0];
            let d = (swing - (0.3 - 0.6 * t)).rem_euclid(std::f64::consts::TAU);
            assert!(d.min(std::f64::consts::TAU - d) < 1e-9, "{first} to {second}, tick {tick}: the sword swings {swing} from its rest in the hand");
            // What the geometry draws it in is that hand's orientation.
            let scene = geometry::build(&prepared.doc, &frame);
            assert_eq!(orientation(&prepared.doc, &frame, &scene, 2, BLADE), hand.carry(&boxes::IDENTITY, View { turn: 6, tilt: 0, steps: 8 }), "tick {tick}");
        }
    }
}

/// A figure made from an item's model asks to inherit and keeps the model's mark of an item, which the engine does not read.
#[test]
fn an_items_figure_inherits_and_is_marked_an_item() {
    let figure = json(&sword_figure());
    assert_eq!(figure.path(&["_styk", "box", "inherit"]), Some(&Value::Bool(true)));
    assert_eq!(figure.path(&["_styk", "box", "item"]), Some(&Value::Bool(true)));
    let prepared = styk_eval::prepare(load(&document(&[vec![placed(2, SWORD_FIGURE, SWORD_ANGLES, SWORD_POSE)]], None)));
    assert!(prepared.doc.figure(SWORD_FIGURE).unwrap().box_figure.as_ref().unwrap().inherit);
    assert!(!prepared.doc.figure(support::FIGURE).unwrap().box_figure.as_ref().unwrap().inherit, "absent, a box figure does not inherit");
}

/// Stick figures joined to stick figures keep the order their key gives: nothing moves without a box part to hold.
#[test]
fn without_a_box_part_the_order_is_the_keys() {
    let keys = [vec![placed(3, support::PLAIN_FIGURE, PLAIN_ANGLES, "").held_by(4, 2), placed(4, support::PLAIN_FIGURE, PLAIN_ANGLES, ""), placed(5, SWORD_FIGURE, SWORD_ANGLES, "").held_by(4, 1)]];
    let prepared = styk_eval::prepare(load(&document(&keys, None)));
    assert_eq!(prepared.evaluate(0.0).draw_order, vec![0, 1, 2]);
}
