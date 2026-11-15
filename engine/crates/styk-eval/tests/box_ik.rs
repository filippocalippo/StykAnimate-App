//! Inverse kinematics on box figures (docs/engine/boxes.md, "Inverse kinematics"): a part is solved from where the geometry draws
//! it (its pivot as the part it hangs from places it, with its offset) and its joint is its handle along its stored angle, not
//! its segment's stored length. A pinned foot stays exactly on its pin while the figure moves, rolls, leans and turns: the leg
//! swings about where it hangs to point at the pin and slides along itself so that its end is on it, up into the body as far as
//! it must, out of it within its Reach; past that the leg points at its pin and stops short. Every model and picture is made
//! here: nothing of any game.

use styk_doc::Value;
use styk_eval::boxes::{self, PartPose, Pose};
use styk_eval::doc::Document;
use styk_eval::geometry;

#[path = "support/boxes.rs"]
mod support;

// ------------------------------------------------------------------ models

/// An upright character made for the test: a body turning about the waist with a head and two arms, a node at each hand, and two
/// legs hanging from the root (the model's origin, between the feet). Segment ids are the parts' places plus one.
const CHARACTER: &str = r#"{"version":1,"name":"Character","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,12,0],"end":[0,24,0],"cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
 {"id":"head","parent":"body","pivot":[0,24,0],"end":[0,32,0],"cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]}]},
 {"id":"rightArm","parent":"body","pivot":[-5,22,0],"end":[-6,12,0],"cubes":[{"origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]}]},
 {"id":"rightHand","parent":"rightArm","node":true,"pivot":[-6,12,0],"end":[-6,12,0],"rest":[0,-90,0],"cubes":[]},
 {"id":"leftArm","parent":"body","pivot":[5,22,0],"end":[6,12,0],"cubes":[{"origin":[4,12,-2],"size":[4,12,4],"uv":[32,48]}]},
 {"id":"leftHand","parent":"leftArm","node":true,"pivot":[6,12,0],"end":[6,12,0],"rest":[0,-90,0],"cubes":[]},
 {"id":"rightLeg","parent":null,"pivot":[-2,12,0],"end":[-2,0,0],"cubes":[{"origin":[-4,0,-2],"size":[4,12,4],"uv":[0,16]}]},
 {"id":"leftLeg","parent":null,"pivot":[2,12,0],"end":[2,0,0],"cubes":[{"origin":[0,0,-2],"size":[4,12,4],"uv":[16,48]}]}]}"#;
const BODY: u32 = 1;
const RIGHT_ARM: u32 = 3;
const RIGHT_HAND: u32 = 4;
const RIGHT_LEG: u32 = 7;
const LEFT_LEG: u32 = 8;

/// A long animal made for the test: a body whose pivot is the model's origin and whose bone points forward, everything else
/// hanging from it: a head, four legs and a tail of two parts.
const ANIMAL: &str = r#"{"version":1,"name":"Animal","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,0,0],"end":[0,0,8],"cubes":[{"origin":[-4,6,-8],"size":[8,6,16],"uv":[0,32]}]},
 {"id":"head","parent":"body","pivot":[0,10,8],"end":[0,10,14],"cubes":[{"origin":[-3,7,8],"size":[6,6,6],"uv":[0,0]}]},
 {"id":"frontRightLeg","parent":"body","pivot":[-3,6,6],"end":[-3,0,6],"cubes":[{"origin":[-5,0,4],"size":[4,6,4],"uv":[0,16]}]},
 {"id":"frontLeftLeg","parent":"body","pivot":[3,6,6],"end":[3,0,6],"cubes":[{"origin":[1,0,4],"size":[4,6,4],"uv":[16,16]}]},
 {"id":"backRightLeg","parent":"body","pivot":[-3,6,-6],"end":[-3,0,-6],"cubes":[{"origin":[-5,0,-8],"size":[4,6,4],"uv":[32,16]}]},
 {"id":"backLeftLeg","parent":"body","pivot":[3,6,-6],"end":[3,0,-6],"cubes":[{"origin":[1,0,-8],"size":[4,6,4],"uv":[48,16]}]},
 {"id":"tail","parent":"body","pivot":[0,11,-8],"end":[0,8,-12],"cubes":[{"origin":[-1,8,-12],"size":[2,3,4],"uv":[40,0]}]},
 {"id":"tailTip","parent":"tail","pivot":[0,8,-12],"end":[0,4,-15],"cubes":[{"origin":[-1,4,-15],"size":[2,4,3],"uv":[52,0]}]}]}"#;
const ANIMAL_BODY: u32 = 1;
const ANIMAL_LEGS: [u32; 4] = [3, 4, 5, 6];
const TAIL_TIP: u32 = 8;

/// A figure whose legs have a thigh and a shin, hanging from the root, and a body.
const STRIDER: &str = r#"{"version":1,"name":"Strider","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","parent":null,"pivot":[0,14,0],"end":[0,24,0],"cubes":[{"origin":[-4,14,-2],"size":[8,10,4],"uv":[16,16]}]},
 {"id":"thigh","parent":null,"pivot":[-2,14,0],"end":[-2,7,0],"cubes":[{"origin":[-4,7,-2],"size":[4,7,4],"uv":[0,16]}]},
 {"id":"shin","parent":"thigh","pivot":[-2,7,0],"end":[-2,0,0],"cubes":[{"origin":[-4,0,-2],"size":[4,7,4],"uv":[0,32]}]}]}"#;
const THIGH: u32 = 2;
const SHIN: u32 = 3;

/// An item made for the test: one flat part that inherits the orientation of the hand holding it, a node at its tip.
const ITEM: &str = r#"{"version":1,"name":"Item","texture":{"w":32,"h":16},"steps":8,"item":true,"inherit":true,"parts":[
 {"id":"item","parent":null,"pivot":[0,0,0],"end":[10,10,0],"cubes":[{"origin":[-1,-1,-0.5],"size":[12,12,1],"uv":[0,0]}]},
 {"id":"tip","parent":"item","node":true,"pivot":[10,10,0],"end":[10,10,0],"cubes":[]}]}"#;

/// Scene units a texel.
const UNIT: f64 = 4.0;
const SUBJECT: u32 = 1;
const HELD: u32 = 2;

// ------------------------------------------------------------------ documents

/// A controller pinning the end of `handle` at `at`, driving `chain` parts; `reach` its stored Reach (absent: the default).
#[derive(Clone, Copy)]
struct Pin {
    handle: u32,
    chain: u32,
    at: [f64; 2],
    bend: f64,
    reach: Option<f64>,
}

fn pin(handle: u32, at: [f64; 2]) -> Pin {
    Pin { handle, chain: 1, at, bend: 0.0, reach: None }
}

impl Pin {
    fn reach(mut self, reach: f64) -> Pin {
        self.reach = Some(reach);
        self
    }
}

/// One figure of a key: its model, where and how it stands, each part's swing (radians, by segment id) on top of its rest
/// direction in the key's own views, its pins and what it is joined to (`(uid, handle)` of an object of the same key).
#[derive(Clone)]
struct Figure {
    uid: u32,
    model: &'static str,
    root: [f64; 2],
    scale: f64,
    mirror: bool,
    pose: Pose,
    swings: Vec<(u32, f64)>,
    pins: Vec<Pin>,
    join: Option<(u32, u32)>,
}

fn standing(model: &'static str, facing: f64) -> Figure {
    Figure { uid: SUBJECT, model, root: [320.0, 400.0], scale: 1.0, mirror: false, pose: Pose { facing, ..Default::default() }, swings: Vec::new(), pins: Vec::new(), join: None }
}

impl Figure {
    fn rolled(mut self, roll: f64) -> Figure {
        self.pose.roll = roll;
        self
    }
    fn mirrored(mut self, mirror: bool) -> Figure {
        self.mirror = mirror;
        self
    }
    fn at(mut self, root: [f64; 2]) -> Figure {
        self.root = root;
        self
    }
    fn swung(mut self, id: u32, swing: f64) -> Figure {
        self.swings.push((id, swing));
        self
    }
    fn part(mut self, id: u32, part: PartPose) -> Figure {
        self.pose.parts.insert(id, part);
        self
    }
    fn pinned(mut self, pins: &[Pin]) -> Figure {
        self.pins = pins.to_vec();
        self
    }
}

fn json(text: &str) -> Value {
    styk_doc::json::parse(text.as_bytes()).expect("JSON")
}

/// The character standing at its hips, as the rigs make every figure: its origin where its body turns, its legs hanging from it down
/// to the ground twelve texels below.
fn at_hips() -> &'static str {
    static MODEL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MODEL.get_or_init(|| support::lowered(CHARACTER, 12.0))
}

/// The models, in the order the document defines them (their figure ids).
fn models() -> [&'static str; 5] {
    [CHARACTER, ANIMAL, STRIDER, ITEM, at_hips()]
}

fn figure_id(model: &str) -> u32 {
    models().iter().position(|m| *m == model).expect("a test model") as u32 + 1
}

fn object(slot: usize, figure: &Figure, slot_of: &dyn Fn(u32) -> usize) -> String {
    let record = json(figure.model);
    let parsed = boxes::parse_model(&record).expect("the test model reads");
    let mut angles = parsed.rest_angles(Some(&figure.pose), UNIT * figure.scale, figure.mirror);
    for &(id, swing) in &figure.swings {
        angles[id as usize - 1] += swing;
    }
    let parts: Vec<String> = figure
        .pose
        .parts
        .iter()
        .map(|(id, part)| format!(r#""{id}":{{"turn":{:?},"tilt":{:?},"offset":[{:?},{:?}]}}"#, part.turn, part.tilt, part.offset[0], part.offset[1]))
        .collect();
    let pins: Vec<String> = figure
        .pins
        .iter()
        .map(|p| {
            let reach = p.reach.map_or(String::new(), |reach| format!(r#","reach":{reach:?}"#));
            format!(
                r#""{}":{{"enabled":true,"pinned":true,"allowStretch":false,"bendDirection":{:?},"chainLength":{},"target":{{"x":{:?},"y":{:?},"rotation":0}},"followers":{{}}{reach}}}"#,
                p.handle, p.bend, p.chain, p.at[0], p.at[1]
            )
        })
        .collect();
    let ik = if pins.is_empty() { String::new() } else { format!(r#","_stykIK":{{{}}}"#, pins.join(",")) };
    let join = figure.join.map_or("null".to_string(), |(uid, handle)| format!(r#"{{"target_object_slot":{},"target_unique_id":{uid},"target_handle_id":{handle}}}"#, slot_of(uid)));
    let angles: Vec<String> = angles.iter().map(|a| format!("{a:?}")).collect();
    format!(
        r#"{{"object_slot":{slot},"unique_id":{},"figure_type_id":{},"root_x":{:?},"root_y":{:?},"scale":{:?},"color_override_raw":0,"field28":0,"image_text_flags":{},"angles":[{}],"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":{join},"_stykBox":{{"facing":{:?},"roll":{:?},"parts":{{{}}}}}{ik}}}"#,
        figure.uid,
        figure_id(figure.model),
        figure.root[0],
        figure.root[1],
        figure.scale,
        figure.mirror as u8,
        angles.join(","),
        figure.pose.facing,
        figure.pose.roll,
        parts.join(",")
    )
}

/// A document of the test models with one key per entry, each `DURATION` ticks long.
const DURATION: u32 = 6;

fn document(keys: &[Vec<Figure>]) -> Document {
    let figures: Vec<String> = models()
        .iter()
        .enumerate()
        .map(|(at, model)| {
            let record = json(model);
            let parsed = boxes::parse_model(&record).expect("the test model reads");
            styk_doc::json::to_string(&boxes::figure_from_model(&record, &parsed, at as u32 + 1, support::BLANK_PNG, UNIT))
        })
        .collect();
    let keyframes: Vec<String> = keys
        .iter()
        .enumerate()
        .map(|(at, figures)| {
            let slot_of = |uid: u32| figures.iter().position(|f| f.uid == uid).expect("a joined figure is in the key");
            let objects: Vec<String> = figures.iter().enumerate().map(|(slot, f)| object(slot, f, &slot_of)).collect();
            let order: Vec<String> = (0..figures.len()).map(|slot| slot.to_string()).collect();
            let uids: Vec<String> = figures.iter().map(|f| f.uid.to_string()).collect();
            format!(
                r#"{{"duration_raw":{DURATION},"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{}],"object_count":{},"object_draw_order":[{}],"object_draw_order_unique_ids":[{}],"_styk":{{"frameId":"key-{at}"}}}}"#,
                objects.join(","),
                figures.len(),
                order.join(","),
                uids.join(",")
            )
        })
        .collect();
    let tree = json(&format!(
        r#"{{"version":5,"canvas_width":640,"canvas_height":480,"fps":24,"auto_easing":false,"backgrounds":[],"figure_types":[{}],"keyframes":[{}]}}"#,
        figures.join(","),
        keyframes.join(",")
    ));
    let doc = styk_eval::from_value(&tree, "box-ik").expect("the document converts");
    assert!(!doc.notes.iter().any(|note| note.contains("box")), "{:?}", doc.notes);
    doc
}

/// Where the geometry draws each segment of the figure `uid` at `tick`: (starts, ends), by segment index.
struct Drawn {
    starts: Vec<[f64; 2]>,
    ends: Vec<[f64; 2]>,
    root: [f64; 2],
}

impl Drawn {
    fn start(&self, id: u32) -> [f64; 2] {
        self.starts[id as usize - 1]
    }
    fn end(&self, id: u32) -> [f64; 2] {
        self.ends[id as usize - 1]
    }
    /// Where a part's handle is from its start.
    fn handle(&self, id: u32) -> f64 {
        distance(self.start(id), self.end(id))
    }
    /// The direction a part is drawn in: its handle lies along its stored angle.
    fn angle(&self, id: u32) -> f64 {
        let (s, e) = (self.start(id), self.end(id));
        (e[1] - s[1]).atan2(e[0] - s[0])
    }
}

fn drawn_in(doc: &Document, tick: f64, uid: u32) -> Drawn {
    let prepared = styk_eval::prepare(doc.clone());
    let frame = prepared.evaluate(tick);
    let scene = geometry::build(&prepared.doc, &frame);
    let object = scene.objects.iter().find(|o| o.uid == uid).expect("the figure is drawn");
    Drawn { starts: object.starts.clone(), ends: object.ends.clone(), root: object.root }
}

fn drawn(figures: &[Figure]) -> Drawn {
    drawn_in(&document(&[figures.to_vec()]), 0.0, SUBJECT)
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Two drawn points within a thousandth of a scene unit (joints are rounded to `f32`).
fn same(a: [f64; 2], b: [f64; 2]) -> bool {
    distance(a, b) < 1e-3
}

/// The limb from `start` to `end` points straight at `pin`, its end on the pin when it reaches that far: where a rigid part of
/// that length comes closest to its pin. A pin where the part starts is as close in any direction.
fn points_at(start: [f64; 2], end: [f64; 2], pin: [f64; 2]) -> bool {
    let (length, reach) = (distance(start, end), distance(start, pin));
    if reach < 1e-6 {
        return true;
    }
    let closest = [start[0] + (pin[0] - start[0]) / reach * length, start[1] + (pin[1] - start[1]) / reach * length];
    same(end, closest)
}

// ------------------------------------------------------------------ tests

/// Switching IK on pins a foot where it is drawn, and nothing moves: the leg starts at its hip (its pivot as the root places it),
/// not at the root, and its handle is as long as its view draws it, not its stored length. Before box parts were placed by the
/// solver, the leg of an upright figure was solved from the root between the feet and swung out flat.
#[test]
fn a_pinned_foot_is_drawn_where_it_was_pinned_in_every_view() {
    let character = vec![RIGHT_LEG, LEFT_LEG, RIGHT_ARM, RIGHT_HAND];
    for (name, model, limbs) in [("the character", CHARACTER, character.clone()), ("the character at its hips", at_hips(), character), ("the animal", ANIMAL, ANIMAL_LEGS.to_vec())] {
        for facing in [0.0, 45.0, 90.0, 135.0, 225.0, 270.0] {
            for mirror in [false, true] {
                for roll in [0.0, 30.0] {
                    let free = standing(model, facing).mirrored(mirror).rolled(roll).swung(limbs[0], 0.3).swung(limbs[1], -0.2);
                    let before = drawn(&[free.clone()]);
                    for &limb in &limbs {
                        let pinned = drawn(&[free.clone().pinned(&[pin(limb, before.end(limb))])]);
                        for id in 1..=before.ends.len() as u32 {
                            assert!(
                                same(pinned.start(id), before.start(id)) && same(pinned.end(id), before.end(id)),
                                "{name} facing {facing} mirror {mirror} roll {roll}, pinned {limb}: part {id} moved from {:?}-{:?} to {:?}-{:?}",
                                before.start(id),
                                before.end(id),
                                pinned.start(id),
                                pinned.end(id)
                            );
                        }
                    }
                }
            }
        }
    }
}

/// A pinned foot stays on its pin while the figure is moved by its origin, rolled, or its body swung or leaned: the leg swings
/// about its hip to point at the pin, its end on the pin for as far as it reaches. Past its reach the leg points straight at the
/// pin and stops short.
#[test]
fn a_pinned_foot_stays_put_while_the_figure_moves_rolls_and_leans() {
    // An upright figure moved by its origin and rolled: its legs hang from the root (between its feet, or at its hips).
    for (model, facing) in [CHARACTER, at_hips()].into_iter().flat_map(|model| [0.0, 90.0, 135.0].map(|facing| (model, facing))) {
        for mirror in [false, true] {
            let free = standing(model, facing).mirrored(mirror);
            let at = drawn(&[free.clone()]);
            let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG)), pin(LEFT_LEG, at.end(LEFT_LEG))];
            for (dx, dy, roll) in [(0.0, 0.0, 0.0), (10.0, 0.0, 0.0), (-25.0, 0.0, 0.0), (0.0, -6.0, 0.0), (0.0, 9.0, 0.0), (60.0, -30.0, 0.0), (0.0, 0.0, 20.0), (8.0, 4.0, -35.0)] {
                let moved = drawn(&[free.clone().at([320.0 + dx, 400.0 + dy]).rolled(roll).pinned(&pins)]);
                for p in pins {
                    assert!(points_at(moved.start(p.handle), moved.end(p.handle), p.at), "{} facing {facing} mirror {mirror} moved {dx},{dy} rolled {roll}: leg {} misses its pin", figure_id(model), p.handle);
                }
                if (dx, dy, roll) == (0.0, 0.0, 0.0) {
                    assert!(pins.iter().all(|p| same(moved.end(p.handle), p.at)), "unmoved, both feet are on their pins");
                }
            }
            // Lowered by less than a leg, the hips come closer to the pins than the legs are long: each leg slides up into the body
            // and its end is on its pin (before the slide, a rigid leg pointing at its pin pushed its end past it).
            let lowered = drawn(&[free.clone().at([320.0, 404.0]).pinned(&pins)]);
            assert!(pins.iter().all(|p| same(lowered.end(p.handle), p.at)), "{} facing {facing} mirror {mirror} lowered: the feet stay on their pins", figure_id(model));
        }
    }
    // A long animal's legs hang from its body: swinging the body, leaning it (a tilt) or moving it keeps each foot on its pin.
    for facing in [90.0, 45.0, 0.0] {
        let free = standing(ANIMAL, facing);
        let at = drawn(&[free.clone()]);
        let pins: Vec<Pin> = ANIMAL_LEGS.iter().map(|&leg| pin(leg, at.end(leg))).collect();
        for (variant, leaned) in [
            free.clone().swung(ANIMAL_BODY, 0.15),
            free.clone().swung(ANIMAL_BODY, -0.25).at([330.0, 396.0]),
            free.clone().part(ANIMAL_BODY, PartPose { tilt: 45.0, ..Default::default() }),
            free.clone().rolled(-15.0),
        ]
        .into_iter()
        .enumerate()
        {
            let moved = drawn(&[leaned.pinned(&pins)]);
            for p in &pins {
                assert!(points_at(moved.start(p.handle), moved.end(p.handle), p.at), "the animal facing {facing}, variant {variant}: leg {} misses its pin: {:?}-{:?} for {:?}", p.handle, moved.start(p.handle), moved.end(p.handle), p.at);
            }
        }
    }
}

/// A part moved from where it hangs (its offset) starts that much further: its pin holds with the offset too, and switching IK on
/// still moves nothing.
#[test]
fn a_leg_moved_from_where_it_hangs_keeps_its_foot_on_its_pin() {
    for facing in [0.0, 90.0] {
        let free = standing(CHARACTER, facing).part(RIGHT_LEG, PartPose { offset: [1.5, -2.0], ..Default::default() }).part(BODY, PartPose { offset: [0.0, 1.0], ..Default::default() });
        let at = drawn(&[free.clone()]);
        let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG))];
        let pinned = drawn(&[free.clone().pinned(&pins)]);
        assert!(same(pinned.start(RIGHT_LEG), at.start(RIGHT_LEG)) && same(pinned.end(RIGHT_LEG), at.end(RIGHT_LEG)), "facing {facing}: switching IK on moved the leg");
        let moved = drawn(&[free.clone().at([300.0, 398.0]).pinned(&pins)]);
        assert!(points_at(moved.start(RIGHT_LEG), moved.end(RIGHT_LEG), pins[0].at), "facing {facing}: a leg with an offset misses its pin");
    }
}

/// A walk made with pins: the hips move along while the feet are planted in turn (one foot's pin stays while the other's moves to
/// its next step). At every tick each pinned foot is exactly on its pin, the leg sliding in and out of the hip as the hips pass over
/// it (a rigid leg that only swung lifted its foot there), or where a long stride takes the hips past the leg's Reach it points at
/// its pin and stops short; no leg flips, spins or jitters between ticks.
#[test]
fn a_walk_with_planted_feet_keeps_each_foot_on_its_pin() {
    for (model, facing) in [(CHARACTER, 90.0), (CHARACTER, 45.0), (CHARACTER, 0.0), (at_hips(), 90.0), (at_hips(), 45.0)] {
        let free = standing(model, facing);
        let at = drawn(&[free.clone()]);
        let (right, left) = (at.end(RIGHT_LEG), at.end(LEFT_LEG));
        let step = 16.0;
        let keys: Vec<Vec<Figure>> = (0..8)
            .map(|k| {
                let k = k as f64;
                // The right foot is planted on even steps' places, the left on odd ones'; each moves while the other is planted.
                let plant = |foot: [f64; 2], phase: f64| [foot[0] + step * (((k + phase) / 2.0).floor() * 2.0 - phase).max(0.0), foot[1]];
                let hips = [320.0 + step * k / 2.0 + step / 4.0, 400.0 - 1.5 * (k * std::f64::consts::PI).cos().abs()];
                vec![free.clone().at(hips).pinned(&[pin(RIGHT_LEG, plant(right, 0.0)), pin(LEFT_LEG, plant(left, 1.0))])]
            })
            .collect();
        let doc = document(&keys);
        let unpinned = document(&keys.iter().map(|key| key.iter().map(|f| f.clone().pinned(&[])).collect()).collect::<Vec<_>>());
        let prepared = styk_eval::prepare(doc.clone());
        let mut last: Option<Drawn> = None;
        for tick in 0..(keys.len() as u32 - 1) * DURATION {
            let frame = prepared.evaluate(tick as f64);
            let table = frame.objects[0].ik.as_ref().expect("the pins tween with the key");
            let (now, hangs) = (drawn_in(&doc, tick as f64, SUBJECT), drawn_in(&unpinned, tick as f64, SUBJECT));
            for leg in [RIGHT_LEG, LEFT_LEG] {
                let target = table.get(leg).expect("a pinned leg").target;
                holds_its_pin(&now, leg, hangs.start(leg), [target.x, target.y], DEFAULT_REACH, &format!("model {} facing {facing} tick {tick}", figure_id(model)));
                if let Some(last) = &last {
                    let turned = styk_eval::ik::wrap(now.angle(leg) - last.angle(leg)).abs();
                    assert!(turned < 0.2, "facing {facing} tick {tick}: leg {leg} jumped {turned} radians");
                }
            }
            last = Some(now);
        }
    }
}

/// A limb of several parts is solved along where each part really starts: a thigh and a shin reach a pin within their reach
/// exactly, bend to the side asked for, and stay on one side as the hips rise past full reach and come back; a tail of two parts
/// hanging from a body reaches its pin.
#[test]
fn a_limb_of_several_parts_solves_along_where_each_part_starts() {
    for facing in [0.0, 90.0, 135.0] {
        let free = standing(STRIDER, facing).swung(THIGH, 0.4).swung(SHIN, -0.5);
        let at = drawn(&[free.clone()]);
        let foot = at.end(SHIN);
        for bend in [0.0, 1.0, -1.0] {
            let pins = [Pin { handle: SHIN, chain: 2, at: foot, bend, reach: None }];
            let pinned = drawn(&[free.clone().pinned(&pins)]);
            assert!(same(pinned.end(SHIN), foot), "facing {facing} bend {bend}: the foot left its pin");
            // Hips lowered and raised: the foot stays on its pin while the two parts reach; the knee keeps its side.
            let mut side = None;
            for dy in [-2.0, 4.0, 10.0, 16.0, 30.0, 60.0, 16.0, 4.0, -2.0] {
                let moved = drawn(&[free.clone().at([326.0, 400.0 - dy]).pinned(&pins)]);
                let (hip, knee, end) = (moved.start(THIGH), moved.start(SHIN), moved.end(SHIN));
                let reach = distance(hip, knee) + moved.handle(SHIN);
                if distance(hip, foot) < reach - 1e-6 {
                    assert!(same(end, foot), "facing {facing} bend {bend} raised {dy}: the foot left its pin within reach");
                }
                let cross = (end[0] - hip[0]) * (knee[1] - hip[1]) - (end[1] - hip[1]) * (knee[0] - hip[0]);
                if cross.abs() > 1e-3 {
                    let now = cross.signum();
                    assert!(side.is_none_or(|side| side == now), "facing {facing} bend {bend} raised {dy}: the knee flipped");
                    side = Some(now);
                }
            }
        }
    }
    // The tail of two parts reaches a pin moved within its reach; the body it hangs from does not move.
    let free = standing(ANIMAL, 90.0);
    let at = drawn(&[free.clone()]);
    let target = [at.end(TAIL_TIP)[0] + 3.0, at.end(TAIL_TIP)[1] - 4.0];
    let pinned = drawn(&[free.pinned(&[Pin { handle: TAIL_TIP, chain: 2, at: target, bend: 0.0, reach: None }])]);
    assert!(same(pinned.end(TAIL_TIP), target), "the tail reaches its pin");
    assert!(same(pinned.end(ANIMAL_BODY), at.end(ANIMAL_BODY)) && same(pinned.start(ANIMAL_BODY), at.start(ANIMAL_BODY)), "the body stays");
}

/// A figure holding an item is solved with the item as one assembly: its legs are placed as when it holds nothing, slide onto their
/// pins as they do then, and an arm pinned by its end keeps the item in its hand.
#[test]
fn a_figure_holding_an_item_is_solved_as_one_without_it() {
    for (model, facing) in [(CHARACTER, 0.0), (CHARACTER, 90.0), (CHARACTER, 225.0), (at_hips(), 45.0)] {
        let holder = standing(model, facing).swung(RIGHT_ARM, -0.6);
        let item = Figure { uid: HELD, join: Some((SUBJECT, RIGHT_HAND)), ..standing(ITEM, 0.0) };
        let at = drawn(&[holder.clone(), item.clone()]);
        let pins = [pin(LEFT_LEG, at.end(LEFT_LEG)), pin(RIGHT_ARM, at.end(RIGHT_ARM))];
        let pinned = drawn(&[holder.clone().pinned(&pins), item.clone()]);
        assert!(pins.iter().all(|p| same(pinned.end(p.handle), p.at)), "facing {facing}: switching IK on in an assembly moved a limb");
        let moved = document(&[vec![holder.clone().at([300.0, 396.0]).pinned(&pins), item.clone()]]);
        let hangs = drawn_in(&document(&[vec![holder.clone().at([300.0, 396.0]), item.clone()]]), 0.0, SUBJECT);
        let (subject, held) = (drawn_in(&moved, 0.0, SUBJECT), drawn_in(&moved, 0.0, HELD));
        for p in pins {
            holds_its_pin(&subject, p.handle, hangs.start(p.handle), p.at, DEFAULT_REACH, &format!("{} facing {facing}, holding an item", figure_id(model)));
        }
        assert!(same(held.root, subject.end(RIGHT_HAND)), "facing {facing}: the item stays in the hand");
    }
}

/// Keys with a pinned foot tween as a stick figure's do, and a turn to another view (held until the next key) keeps the foot on its
/// pin in the new view.
#[test]
fn a_pinned_foot_stays_on_its_pin_between_keys_and_across_views() {
    let free = standing(CHARACTER, 0.0);
    let at = drawn(&[free.clone()]);
    let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG)), pin(LEFT_LEG, at.end(LEFT_LEG))];
    let keys = vec![
        vec![free.clone().pinned(&pins)],
        vec![standing(CHARACTER, 90.0).at([340.0, 398.0]).pinned(&pins)],
        vec![standing(CHARACTER, 135.0).rolled(10.0).at([330.0, 402.0]).pinned(&pins)],
    ];
    let doc = document(&keys);
    for tick in 0..=2 * DURATION {
        let now = drawn_in(&doc, tick as f64, SUBJECT);
        for p in pins {
            assert!(same(now.end(p.handle), p.at), "tick {tick}: leg {} is off its pin", p.handle);
        }
    }
}

// ------------------------------------------------------------------ a pinned end stays on its pin

/// The Reach a controller has when it stores none: a quarter of the part's length.
const DEFAULT_REACH: f64 = 0.25;

/// The legs of each model that slide in and out of what they hang from, and their length as drawn (scene units).
fn legged() -> [(&'static str, Vec<u32>, f64); 3] {
    [(CHARACTER, vec![RIGHT_LEG, LEFT_LEG], 12.0 * UNIT), (at_hips(), vec![RIGHT_LEG, LEFT_LEG], 12.0 * UNIT), (ANIMAL, ANIMAL_LEGS.to_vec(), 6.0 * UNIT)]
}

/// How far the part `id` of `pinned` slid along the line from where it hangs (`hang`: its start as drawn without IK, the figure
/// placed alike) toward its pin: negative up into what it hangs from, positive out of it. `None` when its start is off that line.
fn slide(pinned: &Drawn, id: u32, hang: [f64; 2], pin: [f64; 2]) -> Option<f64> {
    let (start, reach) = (pinned.start(id), distance(hang, pin));
    let moved = [start[0] - hang[0], start[1] - hang[1]];
    if reach < 1e-6 {
        return Some(-moved[0].hypot(moved[1]));
    }
    let along = [(pin[0] - hang[0]) / reach, (pin[1] - hang[1]) / reach];
    let across = moved[0] * along[1] - moved[1] * along[0];
    (across.abs() < 1e-3).then_some(moved[0] * along[0] + moved[1] * along[1])
}

/// Checks a pinned part against the rule: it slid along the line from where it hangs to its pin by how far the pin is from there
/// less its length, out of what it hangs from no further than `share` of its length; its end is on the pin, or past the limit it
/// points at the pin and stops short by what the limit kept.
fn holds_its_pin(pinned: &Drawn, id: u32, hang: [f64; 2], pin: [f64; 2], share: f64, what: &str) {
    let reach = share * pinned.handle(id);
    let slid = slide(pinned, id, hang, pin).unwrap_or_else(|| panic!("{what}: part {id} left the line from where it hangs to its pin"));
    let wanted = distance(hang, pin) - pinned.handle(id);
    let (start, end) = (pinned.start(id), pinned.end(id));
    if wanted <= reach {
        assert!(same(end, pin), "{what}: part {id} is off its pin: {end:?} for {pin:?}");
        assert!((slid - wanted).abs() < 1e-3, "{what}: part {id} slid {slid}, not {wanted}");
    } else {
        assert!((slid - reach).abs() < 1e-3, "{what}: part {id} is out by {slid}, not by its Reach {reach}");
        assert!(points_at(start, end, pin) && (distance(end, pin) - (wanted - reach)).abs() < 1e-3, "{what}: part {id} points at its pin and stops short of it by what its Reach kept");
    }
}

/// Feet pinned where they stand, the hips lowered by half a leg: each leg slides up into the body along the line from its hip to
/// its pin, its end exactly on the pin; raised within the legs' Reach, each slides out and stays on its pin; raised past it, each
/// leg is out by its Reach, points at its pin and stops short. Seen from the front, the side and three-quarters, mirrored and
/// rolled, standing between its feet, at its hips and as a long animal, with and without a person's own offset on a leg.
#[test]
fn pinned_feet_stay_on_their_pins_as_the_hips_go_down_and_up() {
    for (model, legs, length) in legged() {
        let reach = DEFAULT_REACH * length;
        for facing in [0.0, 90.0, 45.0, 135.0] {
            for (mirror, roll) in [(false, 0.0), (true, 0.0), (false, 25.0), (true, -40.0)] {
                for offset in [None, Some([1.5, -2.0])] {
                    let mut free = standing(model, facing).mirrored(mirror).rolled(roll);
                    if let Some(offset) = offset {
                        free = free.part(legs[0], PartPose { offset, ..Default::default() });
                    }
                    let at = drawn(&[free.clone()]);
                    let pins: Vec<Pin> = legs.iter().map(|&leg| pin(leg, at.end(leg))).collect();
                    for dy in [length / 2.0, length / 5.0, -reach / 2.0, -reach, -(reach + length / 5.0), -(reach + length)] {
                        let moved = free.clone().at([320.0, 400.0 + dy]);
                        let (hangs, pinned) = (drawn(&[moved.clone()]), drawn(&[moved.pinned(&pins)]));
                        for p in &pins {
                            let what = format!("{} facing {facing} mirror {mirror} roll {roll} offset {offset:?} moved down {dy}", figure_id(model));
                            holds_its_pin(&pinned, p.handle, hangs.start(p.handle), p.at, DEFAULT_REACH, &what);
                        }
                    }
                }
            }
        }
    }
}

/// The hips swept a unit a step up through the edge of the legs' Reach, sideways past it and both at once: each pinned leg's start
/// and end move by about the hips' step at most and its direction turns smoothly, never flipping or jumping where the slide meets
/// its limit.
#[test]
fn the_edge_of_reach_is_crossed_without_a_flip_or_a_jump() {
    for (facing, mirror) in [(0.0, false), (90.0, false), (135.0, true)] {
        let free = standing(at_hips(), facing).mirrored(mirror);
        let at = drawn(&[free.clone()]);
        let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG)), pin(LEFT_LEG, at.end(LEFT_LEG))];
        for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (1.0, -0.5)] {
            let mut last: Option<Drawn> = None;
            for step in 0..=80 {
                let k = step as f64 - 20.0;
                let now = drawn(&[free.clone().at([320.0 + dx * k, 400.0 + dy * k]).pinned(&pins)]);
                if let Some(last) = &last {
                    for p in pins {
                        let moved = distance(now.start(p.handle), last.start(p.handle)).max(distance(now.end(p.handle), last.end(p.handle)));
                        let turned = styk_eval::ik::wrap(now.angle(p.handle) - last.angle(p.handle)).abs();
                        assert!(moved < 1.5 && turned < 0.05, "facing {facing} step {step} along {dx},{dy}: leg {} jumped {moved} units and turned {turned}", p.handle);
                    }
                }
                last = Some(now);
            }
        }
    }
}

/// A pinned foot's pin moved straight up by a third of a leg (a foot dragged up): the leg slides up into the body and its end is on
/// the new pin, and nothing else moves; moved further up, sideways and down it swings and slides to it within its Reach. In every
/// view, mirrored, rolled and with a person's own offset on the leg.
#[test]
fn a_pinned_foot_moved_up_goes_up_onto_its_pin() {
    let length = 12.0 * UNIT;
    let cases = [
        (0.0, false, 0.0, None),
        (90.0, false, 0.0, None),
        (45.0, false, 0.0, None),
        (135.0, true, 0.0, None),
        (90.0, false, 30.0, None),
        (0.0, false, 0.0, Some([1.5, -2.0])),
        (270.0, true, -20.0, Some([-1.0, 3.0])),
    ];
    for (facing, mirror, roll, offset) in cases {
        let mut free = standing(at_hips(), facing).mirrored(mirror).rolled(roll);
        if let Some(offset) = offset {
            free = free.part(RIGHT_LEG, PartPose { offset, ..Default::default() });
        }
        let at = drawn(&[free.clone()]);
        let foot = at.end(RIGHT_LEG);
        for (dx, dy) in [(0.0, -length / 3.0), (0.0, -length * 0.9), (length / 4.0, -length / 6.0), (-length / 3.0, 2.0), (0.0, length / 2.0)] {
            let what = format!("facing {facing} mirror {mirror} roll {roll} offset {offset:?}, foot moved {dx},{dy}");
            let to = [foot[0] + dx, foot[1] + dy];
            let pinned = drawn(&[free.clone().pinned(&[pin(RIGHT_LEG, to)])]);
            holds_its_pin(&pinned, RIGHT_LEG, at.start(RIGHT_LEG), to, DEFAULT_REACH, &what);
            if dx == 0.0 && dy < 0.0 {
                assert!(same(pinned.end(RIGHT_LEG), to), "{what}: a foot dragged up is under the pointer");
            }
            for id in (1..=at.ends.len() as u32).filter(|&id| id != RIGHT_LEG) {
                assert!(same(pinned.start(id), at.start(id)) && same(pinned.end(id), at.end(id)), "{what}: part {id} moved");
            }
        }
    }
}

/// The Reach a controller stores bounds how far its part comes out: 0 never pulls a leg out of its hip (raised, it points at its pin
/// from where it hangs and stops short; lowered, it still slides in onto its pin), a larger one lets it out further, and a value
/// that is not a share from 0 to 1 reads as the default.
#[test]
fn reach_bounds_how_far_a_leg_comes_out() {
    let length = 12.0 * UNIT;
    let free = standing(at_hips(), 90.0);
    let at = drawn(&[free.clone()]);
    for (stored, share) in [(Some(0.0), 0.0), (Some(0.25), 0.25), (Some(0.6), 0.6), (Some(1.0), 1.0), (None, DEFAULT_REACH), (Some(-0.5), DEFAULT_REACH), (Some(1.5), DEFAULT_REACH)] {
        for dy in [length / 3.0, -length / 6.0, -length / 2.0, -length] {
            let moved = free.clone().at([320.0, 400.0 + dy]);
            let p = pin(RIGHT_LEG, at.end(RIGHT_LEG));
            let p = match stored {
                Some(reach) => p.reach(reach),
                None => p,
            };
            let pinned = drawn(&[moved.clone().pinned(&[p])]);
            let hang = drawn(&[moved]).start(RIGHT_LEG);
            holds_its_pin(&pinned, RIGHT_LEG, hang, p.at, share, &format!("Reach {stored:?}, moved down {dy}"));
            if share == 0.0 && dy < 0.0 {
                assert!(same(pinned.start(RIGHT_LEG), hang), "Reach 0, raised {dy}: the leg stays in its hip");
            }
        }
    }
}

/// Keys of a crouch and a jump with both feet pinned where they stand: the hips tween down by half a leg, up within the legs'
/// Reach and back, and at every tick between the keys both feet are exactly on their pins, the legs sliding as far as the tweened
/// hips need (the slide is solved on every frame, not stored in a key).
#[test]
fn a_crouch_and_a_jump_keep_the_feet_on_their_pins_at_every_tick() {
    let length = 12.0 * UNIT;
    for facing in [90.0, 45.0, 0.0] {
        let free = standing(at_hips(), facing);
        let at = drawn(&[free.clone()]);
        let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG)), pin(LEFT_LEG, at.end(LEFT_LEG))];
        let keys = vec![
            vec![free.clone().pinned(&pins)],
            vec![free.clone().at([320.0, 400.0 + length / 2.0]).swung(BODY, 0.2).pinned(&pins)],
            vec![free.clone().at([322.0, 400.0 - DEFAULT_REACH * length * 0.8]).pinned(&pins)],
            vec![free.clone().pinned(&pins)],
        ];
        let doc = document(&keys);
        for tick in 0..=3 * DURATION {
            let now = drawn_in(&doc, tick as f64, SUBJECT);
            for p in pins {
                assert!(same(now.end(p.handle), p.at), "facing {facing} tick {tick}: leg {} is off its pin: {:?} for {:?}", p.handle, now.end(p.handle), p.at);
            }
        }
    }
}

/// The figure `uid`'s parts in the order they are drawn (segment ids, first drawn first) in `doc` at `tick`.
fn drawn_order(doc: &Document, tick: f64, uid: u32) -> Vec<u32> {
    let prepared = styk_eval::prepare(doc.clone());
    let frame = prepared.evaluate(tick);
    let slot = frame.objects.iter().position(|o| o.uid == uid).expect("the figure is in the frame") as u32;
    let scene = geometry::build(&prepared.doc, &frame);
    scene.items.iter().filter(|item| item.slot == slot && item.kind == geometry::ItemKind::Image).map(|item| item.index + 1).collect()
}

/// A leg slid up into the body disappears into it: crouched with its feet pinned, both legs are drawn behind the body (the leg
/// nearer the viewer still in front of the farther one), where standing the nearer leg is drawn in front of it; an animal's leg
/// slid up into the body it hangs from goes behind that body too. A leg slid out of the hip is drawn as standing.
#[test]
fn a_leg_slid_into_the_body_is_drawn_behind_it() {
    let length = 12.0 * UNIT;
    for (facing, mirror) in [(45.0, false), (135.0, false), (45.0, true), (90.0, false)] {
        let free = standing(at_hips(), facing).mirrored(mirror);
        let at = drawn(&[free.clone()]);
        let pins = [pin(RIGHT_LEG, at.end(RIGHT_LEG)), pin(LEFT_LEG, at.end(LEFT_LEG))];
        let place = |order: &[u32], id: u32| order.iter().position(|&o| o == id).expect("the part is drawn");
        let standing_order = drawn_order(&document(&[vec![free.clone().pinned(&pins)]]), 0.0, SUBJECT);
        let (near, far) = if place(&standing_order, RIGHT_LEG) > place(&standing_order, LEFT_LEG) { (RIGHT_LEG, LEFT_LEG) } else { (LEFT_LEG, RIGHT_LEG) };
        assert!(place(&standing_order, near) > place(&standing_order, BODY), "facing {facing}: standing, the nearer leg is drawn in front of the body");
        let crouched = drawn_order(&document(&[vec![free.clone().at([320.0, 400.0 + length / 2.0]).pinned(&pins)]]), 0.0, SUBJECT);
        assert!(place(&crouched, far) < place(&crouched, near) && place(&crouched, near) < place(&crouched, BODY), "facing {facing} mirror {mirror}: crouched, both legs behind the body ({crouched:?})");
        let raised = drawn_order(&document(&[vec![free.clone().at([320.0, 400.0 - length / 8.0]).pinned(&pins)]]), 0.0, SUBJECT);
        assert_eq!(raised, standing_order, "facing {facing}: a leg slid out is drawn as standing");
    }
    // An animal's legs hang from its body: one slid up into it is drawn behind it.
    let free = standing(ANIMAL, 45.0);
    let at = drawn(&[free.clone()]);
    let pins: Vec<Pin> = ANIMAL_LEGS.iter().map(|&leg| pin(leg, at.end(leg))).collect();
    let lowered = drawn_order(&document(&[vec![free.at([320.0, 410.0]).pinned(&pins)]]), 0.0, SUBJECT);
    let body = lowered.iter().position(|&o| o == ANIMAL_BODY).unwrap();
    assert!(ANIMAL_LEGS.iter().all(|leg| lowered.iter().position(|o| o == leg).unwrap() < body), "the animal's legs slid into its body are behind it ({lowered:?})");
}

/// A chain of a thigh and a shin bends first: within its reach the knee takes the pin and nothing slides; pulled past it, the
/// thigh slides out of the hip within its Reach (a share of the thigh) and the foot stays on its pin; past that the straight leg
/// points at its pin and stops short.
#[test]
fn a_chain_of_parts_bends_first_and_slides_only_what_the_bend_cannot_reach() {
    let (thigh, shin) = (7.0 * UNIT, 7.0 * UNIT);
    let reach = DEFAULT_REACH * thigh;
    for facing in [0.0, 90.0, 135.0] {
        let free = standing(STRIDER, facing).swung(THIGH, 0.4).swung(SHIN, -0.5);
        let foot = drawn(&[free.clone()]).end(SHIN);
        let pins = [Pin { handle: SHIN, chain: 2, at: foot, bend: 0.0, reach: None }];
        for dy in [-4.0, 10.0, 20.0, 30.0, 34.0, 40.0, 60.0] {
            let what = format!("facing {facing} raised {dy}");
            let moved = free.clone().at([326.0, 400.0 - dy]);
            let (hangs, pinned) = (drawn(&[moved.clone()]), drawn(&[moved.pinned(&pins)]));
            let hip = hangs.start(THIGH);
            let (wanted, end) = (distance(hip, foot) - (thigh + shin), pinned.end(SHIN));
            let slid = slide(&pinned, THIGH, hip, foot).unwrap_or_else(|| panic!("{what}: the thigh left the line from its hip to the pin"));
            if wanted <= 0.0 {
                assert!(same(end, foot) && slid.abs() < 1e-3, "{what}: within the bend's reach the foot is on its pin and nothing slides ({slid})");
            } else if wanted <= reach {
                assert!(same(end, foot) && (slid - wanted).abs() < 1e-3, "{what}: the thigh slides out {slid}, not {wanted}, its foot on its pin");
            } else {
                assert!((slid - reach).abs() < 1e-3 && (distance(end, foot) - (wanted - reach)).abs() < 1e-3, "{what}: out by its Reach and short of the pin");
                assert!(points_at(pinned.start(THIGH), end, foot), "{what}: the straight leg points at its pin");
            }
        }
    }
}
