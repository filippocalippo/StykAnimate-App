//! A small document with a box figure, made for the tests (no game data): a body, a head with a second layer, two arms
//! (the left one mirrored), a hand that is a node and a tail whose cube has a picture per face and its own rotation, on a
//! 64 × 64 texture the caller gives as a data URL. Two keys pose it differently. Shared by the tests of styk-eval,
//! styk-edit and styk-engine (`#[path]`).
#![allow(dead_code)]

/// The box figure's id, the id of a plain figure beside it, and the posed figures' ids.
pub const FIGURE: u32 = 7;
pub const PLAIN_FIGURE: u32 = 8;
pub const BOXED: u32 = 1;
pub const PLAIN: u32 = 2;
/// Segment ids.
pub const BODY: u32 = 1;
pub const HEAD: u32 = 2;
pub const RIGHT_ARM: u32 = 3;
pub const LEFT_ARM: u32 = 4;
pub const RIGHT_HAND: u32 = 5;
pub const TAIL: u32 = 6;
/// The first key lasts this many ticks.
pub const DURATION: u32 = 10;

/// A 1 × 1 transparent PNG, for tests that never decode the texture.
pub const BLANK_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// The pose of the box figure at the first key and at the second: the head moved the same way at both, so its offset holds.
pub const POSE_A: &str = r#"{"facing":0,"parts":{"2":{"turn":45,"offset":[1.5,-2]},"6":{"tilt":-22.5}}}"#;
pub const POSE_B: &str = r#"{"facing":90,"steps":16,"parts":{"2":{"turn":-45,"tilt":22.5,"offset":[1.5,-2]},"3":{"tilt":45}}}"#;

/// The parts as a box model (`docs/engine/boxes.md`), the same shape the figure stores.
pub const MODEL: &str = r#"{"version":1,"name":"Test character","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","name":"Body","parent":null,"pivot":[0,12,0],"end":[0,24,0],"rest":[0,0,0],
  "cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
 {"id":"head","name":"Head","parent":"body","pivot":[0,24,0],"end":[0,32,0],
  "cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]},{"origin":[-4,24,-4],"size":[8,8,8],"uv":[32,0],"layer":1}]},
 {"id":"rightArm","name":"Right arm","parent":"body","pivot":[-5,22,0],"end":[-6,12,0],
  "cubes":[{"origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]}]},
 {"id":"leftArm","name":"Left arm","parent":"body","pivot":[5,22,0],"end":[6,12,0],
  "cubes":[{"origin":[4,12,-2],"size":[4,12,4],"uv":[40,16],"mirror":true}]},
 {"id":"rightHand","name":"Right hand","parent":"rightArm","node":true,"pivot":[-6,12,0],"end":[-6,12,0],"cubes":[]},
 {"id":"tail","name":"Tail","parent":"body","pivot":[0,11,-2],"end":[0,8,-6],"rest":[-30,0,0],
  "cubes":[{"origin":[-1,10,-6],"size":[2,2,4],"rotation":[0,0,45],"pivot":[0,11,-4],
   "uv":{"back":{"uv":[0,32],"size":[2,2]},"top":{"uv":[2,36],"size":[2,-4]},"left":{"uv":[4,32],"size":[4,2]}}}]}]}"#;

/// One segment record: `fields` is the `_stykBox` record (JSON) or empty for none.
fn segment(id: u32, parent: u32, length: f64, angle: f64, image: bool, z: u32, name: &str, part: &str) -> String {
    // `flags` is the primitive code with the aux code above it, and a line without thickness (the node) is not visible, as the
    // app writes them.
    let primitive = if image { r#""primitive_code":2,"segment_type":"image","segment_kind":"image","extra_u16":0,"extra_u8_a":0,"extra_u8_b":0,"aux_code":0,"flags":2"# } else { r#""primitive_code":0,"segment_type":"line","segment_kind":"line","aux_code":0,"flags":0"# };
    let part = if part.is_empty() { String::new() } else { format!(r#","_stykBox":{part}"#) };
    format!(
        r#"{{"segment_id":{id},"parent_id":{parent},"length":{length},"angle_rad":{angle},"thickness":0,"bend_rad":0,{primitive},"color_rgb":[0,0,0],"transparency":0,"visible":{image},"z_order":{z},"name":"{name}"{part}}}"#
    )
}

/// The `_stykBox` of each part, as the box model holds it without its id, name and parent.
pub fn part_records() -> Vec<(u32, u32, &'static str, String)> {
    let model = styk_doc::json::parse(MODEL.as_bytes()).expect("the test model is JSON");
    let ids = [BODY, HEAD, RIGHT_ARM, LEFT_ARM, RIGHT_HAND, TAIL];
    let parents = [0, BODY, BODY, BODY, RIGHT_ARM, BODY];
    let names = ["Body", "Head", "Right arm", "Left arm", "Right hand", "Tail"];
    model
        .get("parts")
        .and_then(styk_doc::Value::as_arr)
        .expect("parts")
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let mut record = part.as_obj().expect("a part").clone();
            record.remove_all(["id", "name", "parent"]);
            (ids[at], parents[at], names[at], styk_doc::json::to_string(&styk_doc::Value::object(record)))
        })
        .collect()
}

/// The box figure's definition (JSON).
pub fn figure(texture: &str) -> String {
    let half = std::f64::consts::FRAC_PI_2;
    let geometry = [(48.0, -half), (32.0, -half), (40.0, half), (40.0, half), (0.0, half), (20.0, half)];
    let segments: Vec<String> = part_records()
        .iter()
        .enumerate()
        .map(|(at, (id, parent, name, part))| segment(*id, *parent, geometry[at].0, geometry[at].1, *id != RIGHT_HAND, at as u32 + 1, name, part))
        .collect();
    format!(
        r#"{{"figure_type_id":{FIGURE},"name":"Box character","segment_count":6,"segments":[{}],"image_assets":[{{"kind":"image","asset_index":0,"table_index":0,"data_url":"{texture}","width":64,"height":64}}],"_styk":{{"box":{{"version":1,"unit":4,"steps":8,"texture":{{"w":64,"h":64}},"source":{{"pack":"test","key":"character"}},"futureField":[1,2]}}}}}}"#,
        segments.join(",")
    )
}

/// A plain stick figure of two segments.
pub fn plain_figure() -> String {
    format!(
        r#"{{"figure_type_id":{PLAIN_FIGURE},"name":"Plain","segment_count":2,"segments":[{},{}]}}"#,
        segment(1, 0, 40.0, -1.5, false, 1, "Torso", ""),
        segment(2, 1, 20.0, -1.5, false, 2, "Head", "")
    )
}

fn object(uid: u32, figure: u32, x: f64, angles: &str, pose: &str) -> String {
    let pose = if pose.is_empty() { String::new() } else { format!(r#","_stykBox":{pose}"#) };
    format!(r#"{{"object_slot":{},"unique_id":{uid},"figure_type_id":{figure},"root_x":{x},"root_y":200,"scale":1,"color_override_raw":0,"field28":0,"angles":{angles},"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null{pose}}}"#, uid - 1)
}

fn keyframe(duration: u32, x: f64, pose: &str, frame: &str) -> String {
    let boxed = object(BOXED, FIGURE, x, "[-1.5707963267948966,-1.5707963267948966,1.5,1.6,1.5,2]", pose);
    let plain = object(PLAIN, PLAIN_FIGURE, x + 100.0, "[-1.5,-1.4]", "");
    format!(
        r#"{{"duration_raw":{duration},"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{boxed},{plain}],"object_count":2,"object_draw_order":[0,1],"object_draw_order_unique_ids":[1,2],"_styk":{{"frameId":"{frame}"}}}}"#
    )
}

/// The whole document (JSON), its texture `texture` (a data URL).
pub fn document(texture: &str) -> String {
    format!(
        r#"{{"version":5,"canvas_width":640,"canvas_height":480,"fps":24,"auto_easing":true,"backgrounds":[],"figure_types":[{},{}],"keyframes":[{},{}]}}"#,
        figure(texture),
        plain_figure(),
        keyframe(DURATION, 100.0, POSE_A, "frame-a"),
        keyframe(DURATION, 300.0, POSE_B, "frame-b")
    )
}

/// [`document`] as a tree.
pub fn tree(texture: &str) -> styk_doc::Value {
    styk_doc::json::parse(document(texture).as_bytes()).expect("the test document is JSON")
}

/// `model` (a box model's JSON) with its origin `by` texels higher: every pivot, end, cube origin and cube pivot lowered by it. A
/// character made with its feet at the origin then stands at its hips, as the rigs make every figure (docs/BLOCKS.md, "A model made
/// for posing").
pub fn lowered(model: &str, by: f64) -> String {
    use styk_doc::Value;
    let lower = |object: &mut styk_doc::Obj, keys: &[&str]| {
        for key in keys {
            if let Some(mut point) = object.get(key).and_then(Value::numbers) {
                point[1] -= by;
                object.set(key, Value::nums(&point));
            }
        }
    };
    let record = styk_doc::json::parse(model.as_bytes()).expect("a model");
    let mut top = record.as_obj().expect("a model is a record").clone();
    let parts: Vec<Value> = record
        .get("parts")
        .and_then(Value::as_arr)
        .expect("parts")
        .iter()
        .map(|part| {
            let mut part = part.as_obj().expect("a part").clone();
            lower(&mut part, &["pivot", "end"]);
            let cubes: Vec<Value> = part.get("cubes").and_then(Value::as_arr).map(|cubes| cubes.to_vec()).unwrap_or_default();
            let cubes = cubes.iter().map(|cube| {
                let mut cube = cube.as_obj().expect("a cube").clone();
                lower(&mut cube, &["origin", "pivot"]);
                Value::object(cube)
            });
            part.set("cubes", Value::array(cubes.collect()));
            Value::object(part)
        })
        .collect();
    top.set("parts", Value::array(parts));
    styk_doc::json::to_string(&Value::object(top))
}
