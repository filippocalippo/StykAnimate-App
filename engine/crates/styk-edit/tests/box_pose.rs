//! Box figures edited through the session (docs/engine/boxes.md "Commands", docs/BLOCKS.md "Box figures"): a figure made from a
//! box model and its picture, its views turned, tilted and stepped, its flip, a new skin or shape, the read the interface shows, and
//! what every other command does with one: works, or refuses with a message. Every edit is one history entry that undoes and redoes,
//! and the document opens as it is after each. Swings are stated through the engine's own rest-angle functions
//! (`boxes::Model::rest_angles`), never as numbers worked out here, so they hold whatever the evaluation's rule for what a part
//! carries; exact numbers are stated only for a figure whose parts all rest upright. Shapes and pictures are made by the tests.

use std::path::Path;
use std::sync::Arc;

use styk_doc::{Value, json};
use styk_edit::load::prepare_for_editor;
use styk_edit::session::Session;
use styk_eval::boxes::{self, Model, PartPose, Pose};

#[path = "../../styk-eval/tests/support/boxes.rs"]
mod box_support;

fn parse(text: &str) -> Value {
    json::parse(text.as_bytes()).unwrap()
}

fn text(value: &Value) -> String {
    json::to_string(value)
}

/// A character whose parts all rest upright: every bone along the up axis, no rest orientation. Turning it about the upright
/// axis changes no rest direction (each bone is drawn straight up or down in every view).
const UPRIGHT: &str = r#"{"version":1,"name":"Upright","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","name":"Body","pivot":[0,12,0],"end":[0,24,0],"cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
 {"id":"head","name":"Head","parent":"body","pivot":[0,24,0],"end":[0,32,0],"cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]}]},
 {"id":"rightArm","name":"Right arm","parent":"body","pivot":[-6,22,0],"end":[-6,12,0],"cubes":[{"origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]}]},
 {"id":"leftArm","name":"Left arm","parent":"body","pivot":[6,22,0],"end":[6,12,0],"cubes":[{"origin":[4,12,-2],"size":[4,12,4],"uv":[40,16],"mirror":true}]},
 {"id":"rightHand","name":"Right hand","parent":"rightArm","node":true,"pivot":[-6,12,0],"end":[-6,12,0]},
 {"id":"rightLeg","name":"Right leg","pivot":[-2,12,0],"end":[-2,0,0],"cubes":[{"origin":[-4,0,-2],"size":[4,12,4],"uv":[0,16]}]},
 {"id":"leftLeg","name":"Left leg","pivot":[2,12,0],"end":[2,0,0],"cubes":[{"origin":[0,0,-2],"size":[4,12,4],"uv":[0,16],"mirror":true}]}]}"#;

/// The same character with slim arms: three texels wide, their pictures elsewhere on the skin (a new shape with the same parts).
fn slim() -> String {
    UPRIGHT.replace(r#""origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]"#, r#""origin":[-7,12,-2],"size":[3,12,4],"uv":[40,32]"#).replace(r#""origin":[4,12,-2],"size":[4,12,4],"uv":[40,16],"mirror":true"#, r#""origin":[4,12,-2],"size":[3,12,4],"uv":[32,48]"#).replace(r#""name":"Upright""#, r#""name":"Slim""#)
}

/// An animal whose head and snout lie along its facing: the head's bone points at the viewer at facing 0 and across the picture
/// seen from the side, the tail's away from the viewer, and the legs hang from a body that lies along it too.
const SNOUT: &str = r#"{"version":1,"name":"Snout","texture":{"w":64,"h":32},"steps":8,"parts":[
 {"id":"body","name":"Body","pivot":[0,8,-6],"end":[0,8,6],"cubes":[{"origin":[-4,6,-6],"size":[8,6,12],"uv":[0,0]}]},
 {"id":"head","name":"Head","parent":"body","pivot":[0,10,6],"end":[0,10,12],"cubes":[{"origin":[-3,8,6],"size":[6,6,6],"uv":[40,0]}]},
 {"id":"snout","name":"Snout","parent":"head","pivot":[0,9,12],"end":[0,9,14],"cubes":[{"origin":[-1,8,12],"size":[2,2,2],"uv":[40,12]}]},
 {"id":"tail","name":"Tail","parent":"body","pivot":[0,10,-6],"end":[0,12,-10],"cubes":[{"origin":[-1,10,-10],"size":[2,2,4],"uv":[0,20]}]},
 {"id":"frontLeg","name":"Front leg","parent":"body","pivot":[-2,6,4],"end":[-2,0,4],"cubes":[{"origin":[-3,0,3],"size":[2,6,2],"uv":[20,20]}]}]}"#;

/// The stated default: scene units a texel.
const UNIT: f64 = 4.0;

/// A PNG of `width` × `height` pixels, `pixel(x, y)` each: stored (uncompressed) blocks, so the test needs no encoder.
fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in bytes {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { 0xedb8_8320 ^ (crc >> 1) } else { crc >> 1 };
            }
        }
        !crc
    }
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&pixel(x, y));
        }
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (at, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(at + 1 == blocks.len()));
        let length = block.len() as u16;
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc(&body).to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    out
}

/// A skin made for the test: each 8 × 8 block of texels its own colour.
fn skin(width: u32, height: u32) -> Vec<u8> {
    png(width, height, |x, y| [(x / 8 * 30) as u8, (y / 8 * 30) as u8, 128, 255])
}

/// A session on the document a recorded tape starts from (a layer sheet holding one stick figure), with the view the interface
/// would send: the selection the session answers with is the next call's.
struct Editor {
    session: Session,
    tick: f64,
    uid: Option<u32>,
    uids: Vec<u32>,
    joint: f64,
    active: String,
    /// The last call made, for what an assertion says.
    last: String,
    /// What the selection holds besides figures and a joint (a branch, segments), as the interface sends it back.
    metadata: String,
}

impl Editor {
    fn new() -> Editor {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/edit/startup-sheet.reference.json");
        let reference = parse(&std::fs::read_to_string(file).unwrap());
        let first = reference.get("steps").unwrap().item(0).unwrap();
        let mut state = first.get("state").unwrap().as_obj().unwrap().clone();
        for (key, value) in reference.get("editor").unwrap().as_obj().unwrap().iter() {
            state.set(key, value.clone());
        }
        let document = parse(first.get("document").unwrap().as_str().unwrap());
        let session = Session::start(document, &text(&Value::object(state))).unwrap();
        Editor { session, tick: 0.0, uid: Some(1), uids: vec![1], joint: -1.0, active: "layer-1".into(), last: String::new(), metadata: String::new() }
    }

    fn view(&self) -> String {
        let uuids: Vec<String> = (1..=24).map(|i| format!("[\"uuid\",\"00000000-0000-4000-8000-{i:012}\"]")).collect();
        format!(
            r#"{{"tick":{},"frameIndex":0,"selectedUid":{},"selectedUids":{},"selectedJoint":{},"activeLayerId":"{}","draws":[{}],"drawPool":true,"patch":true{}}}"#,
            self.tick,
            self.uid.map_or("null".into(), |u| u.to_string()),
            text(&Value::array(self.uids.iter().map(|&u| Value::Num(u as f64)).collect())),
            self.joint,
            self.active,
            uuids.join(","),
            self.metadata
        )
    }

    fn adopt(&mut self, answer: &Value) {
        if let Some(state) = answer.get("state") {
            self.uid = state.get("selectedUid").and_then(Value::as_f64).map(|u| u as u32);
            self.uids = state.get("selectedUids").and_then(Value::numbers).unwrap_or_default().into_iter().map(|u| u as u32).collect();
            self.joint = state.get("selectedJoint").and_then(Value::as_f64).unwrap_or(-1.0);
            self.metadata = ["polygonSelection", "segmentIds", "branch"].iter().filter_map(|key| Some(format!(r#","{key}":{}"#, text(state.get(key)?)))).collect();
        }
    }

    fn call(&mut self, method: &str, args: &str) -> Value {
        if !matches!(method, "undo" | "redo") {
            self.last = format!("{method}({args})");
        }
        let answer = parse(&self.session.call(method, args, &self.view()));
        self.adopt(&answer);
        answer
    }

    fn call_bytes(&mut self, method: &str, args: &str, bytes: Vec<u8>) -> Value {
        let payloads: Vec<Arc<[u8]>> = vec![Arc::from(bytes)];
        let answer = parse(&self.session.call_with_bytes(method, args, &self.view(), &payloads));
        self.adopt(&answer);
        answer
    }

    /// A call that must succeed, after which the document opens as it is.
    fn ok(&mut self, method: &str, args: &str) -> Value {
        let answer = self.call(method, args);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{method}({args}): {}", text(&answer));
        self.opens();
        answer.get("result").cloned().unwrap_or(Value::Null)
    }

    /// The message key a refused call answers with.
    fn refused(&mut self, method: &str, args: &str) -> String {
        let answer = self.call(method, args);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("error"), "{method} should be refused: {}", text(&answer));
        answer.get("error").and_then(Value::as_str).unwrap_or_default().to_string()
    }

    fn opens(&self) {
        let prepared = prepare_for_editor(self.report().clone(), true).unwrap_or_else(|e| panic!("the document no longer opens: {e}"));
        assert_eq!(prepared.repairs, 0, "nothing needs mending");
    }

    fn report(&self) -> &Value {
        self.session.report()
    }

    /// A box figure made from `model` with a skin of its texture's size, at `at`, selected. Answers its identity.
    fn insert(&mut self, model: &str, extra: &str) -> u32 {
        let parsed = boxes::parse_model(&parse(model)).unwrap();
        let picture = skin(parsed.texture[0], parsed.texture[1]);
        let answer = self.call_bytes("insertBoxFigure", &format!(r#"[{{"model":{model},"picture":{{"@bytes":0}},"at":{{"x":200,"y":300}}{extra}}}]"#), picture);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "insertBoxFigure: {}", text(&answer));
        self.opens();
        self.uid.expect("the new figure is selected")
    }

    /// The pose record of figure `uid` in the frame on show.
    fn object(&mut self, uid: u32) -> Value {
        let frame = parse(&self.session.query("frame", "[]", &self.view()).unwrap());
        frame.get("objects").unwrap().elements().unwrap().iter().find(|o| o.get("unique_id").and_then(Value::as_f64) == Some(uid as f64)).expect("the figure is on show")
    }

    fn definition(&self, type_id: f64) -> Value {
        self.report().get("figure_types").unwrap().elements().unwrap().iter().find(|f| f.get("figure_type_id").and_then(Value::as_f64) == Some(type_id)).expect("the definition")
    }

    fn read(&mut self, name: &str, args: &str) -> Value {
        parse(&self.session.query(name, args, &self.view()).unwrap()).get("v").cloned().unwrap_or(Value::Null)
    }

    /// Undoes and redoes the last call: undo puts back `before`, redo the document as it is now.
    fn undo_redo(&mut self, before: &Value) {
        let after = text(self.report());
        self.ok("undo", "[]");
        assert_eq!(text(self.report()), text(before), "undo puts the document back after {}", self.last);
        self.ok("redo", "[]");
        assert_eq!(text(self.report()), after, "redo makes the change again");
    }
}

fn angles(object: &Value) -> Vec<f64> {
    object.get("angles").and_then(Value::numbers).unwrap()
}

fn pose(object: &Value) -> Pose {
    object.get("_stykBox").map(|p| boxes::parse_pose(p).unwrap()).unwrap_or_default()
}

/// Each part's swing in `object`: its stored angle less its rest angle in the pose it holds (the engine's own function).
fn swings(model: &Model, object: &Value) -> Vec<f64> {
    let rest = model.rest_angles(Some(&pose(object)), UNIT * object.get("scale").and_then(Value::as_f64).unwrap_or(1.0), object.get("image_text_flags").is_some_and(Value::truthy));
    angles(object).iter().zip(rest).map(|(angle, rest)| angle - rest).collect()
}

fn close(a: &[f64], b: &[f64], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let d = (x - y).rem_euclid(std::f64::consts::TAU);
        assert!(d.min(std::f64::consts::TAU - d) < 1e-9, "{what}: part {i}: {x} against {y}");
    }
}

fn model(json: &str) -> Model {
    boxes::parse_model(&parse(json)).unwrap()
}

// ------------------------------------------------------------------ making one

#[test]
fn a_box_figure_is_made_from_its_model_and_picture_on_the_active_layer_as_one_entry() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    let source = r#","source":{"pack":"test-pack","key":"upright","sha256":"00"}"#;
    let uid = editor.insert(UPRIGHT, &format!(r#","name":"Hero","facing":45,"steps":16{source}"#));
    editor.undo_redo(&before);

    let object = editor.object(uid);
    assert_eq!((object.get("root_x").and_then(Value::as_f64), object.get("root_y").and_then(Value::as_f64)), (Some(200.0), Some(300.0)), "it stands where it was placed");
    assert_eq!(text(object.get("_stykBox").unwrap()), r#"{"facing":45,"steps":16}"#);
    let parsed = model(UPRIGHT);
    let at_rest = parsed.rest_angles(Some(&pose(&object)), UNIT, false);
    close(&angles(&object), &at_rest, "every part at rest in its view");
    assert_eq!(angles(&object), parsed.rest_angles(None, UNIT, false), "an upright figure's rest is the same in every view");

    let type_id = object.get("figure_type_id").and_then(Value::as_f64).unwrap();
    let figure = editor.definition(type_id);
    assert_eq!(figure.get("name").and_then(Value::as_str), Some("Hero"));
    assert_eq!(text(figure.path(&["_styk", "box"]).unwrap()), r#"{"version":1,"unit":4,"steps":8,"texture":{"w":64,"h":64},"source":{"pack":"test-pack","key":"upright","sha256":"00"}}"#);
    assert_eq!(figure.get("segments").and_then(Value::array_len), Some(7));
    // The picture is kept as the bytes that were handed over, the data URL a picture of an opened file has.
    match figure.get("image_assets").unwrap().item(0).unwrap().get("data_url") {
        Some(Value::Blob(blob)) => assert!(&*blob.prefix == "data:image/png;base64," && *blob.bytes == *skin(64, 64)),
        other => panic!("the picture is not the bytes handed over: {other:?}"),
    }
    let layer = editor.report().path(&["_styk", "layers", "assignments", &uid.to_string()]).and_then(Value::as_str).map(str::to_string);
    assert!(layer.as_deref().is_none_or(|l| l == "layer-1"), "on the active figure layer: {layer:?}");
    assert_eq!(editor.read("getBoxPose", "[]").get("steps").and_then(Value::as_f64), Some(16.0));

    // A data URL is taken too, a picture drawn twice as fine, and a model's item flag goes with the figure.
    let url = format!("data:image/png;base64,{}", Value::Blob(Arc::new(styk_doc::Blob { prefix: Arc::from(""), bytes: Arc::from(skin(128, 128)) })).text().unwrap());
    let item = UPRIGHT.replacen(r#""steps":8,"#, r#""steps":8,"item":true,"#, 1);
    editor.ok("insertBoxFigure", &format!(r#"[{{"model":{item},"picture":"{url}"}}]"#));
    let second = editor.object(editor.uid.unwrap());
    assert_eq!(editor.definition(second.get("figure_type_id").and_then(Value::as_f64).unwrap()).path(&["_styk", "box", "item"]), Some(&Value::Bool(true)));
}

#[test]
fn what_cannot_be_a_box_figure_is_refused_and_changes_nothing() {
    let mut editor = Editor::new();
    let before = text(editor.report());
    let refusal = |editor: &mut Editor, model: &str, picture: Vec<u8>| {
        let answer = editor.call_bytes("insertBoxFigure", &format!(r#"[{{"model":{model},"picture":{{"@bytes":0}}}}]"#), picture);
        answer.get("error").and_then(Value::as_str).unwrap_or_default().to_string()
    };
    assert_eq!(refusal(&mut editor, r#"{"version":2}"#, skin(64, 64)), "errors.boxFigures.theShapeCannotBeRead");
    assert_eq!(refusal(&mut editor, UPRIGHT, b"GIF89a, not a PNG at all".to_vec()), "errors.boxFigures.thePictureIsNotAPngOfTheShapesSize");
    assert_eq!(refusal(&mut editor, UPRIGHT, skin(64, 32)), "errors.boxFigures.thePictureIsNotAPngOfTheShapesSize");
    assert_eq!(refusal(&mut editor, UPRIGHT, skin(96, 96)), "errors.boxFigures.thePictureIsNotAPngOfTheShapesSize");
    assert_eq!(editor.refused("insertBoxFigure", &format!(r#"[{{"model":{UPRIGHT},"picture":"data:image/jpeg;base64,AAAA"}}]"#)), "errors.boxFigures.thePictureIsNotAPngOfTheShapesSize");
    assert_eq!(text(editor.report()), before);

    // A drawing layer and a block layer hold no figures.
    let drawing = editor.ok("createDrawingLayer", r#"["Ink"]"#);
    editor.active = drawing.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(refusal(&mut editor, UPRIGHT, skin(64, 64)), "errors.editorLayerSheet.drawingLayersAcceptOneDrawingCelAtA");
    let blocks = editor.ok("createBlockLayer", r#"["Ground",{}]"#);
    editor.active = blocks.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_eq!(refusal(&mut editor, UPRIGHT, skin(64, 64)), "errors.blocks.blockLayersHoldOnlyBlocks");
}

// ------------------------------------------------------------------ turning

#[test]
fn turning_an_upright_figure_changes_no_stored_angle() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, "");
    editor.ok("updateObject", r#"[{"angles":[-1.2,-1.9,1.0,2.4,1.0,1.7,1.4]}]"#);
    let posed = angles(&editor.object(uid));
    for facing in [45.0, 90.0, 135.0, 180.0, -45.0, 30.0] {
        let before = editor.report().clone();
        assert_eq!(editor.ok("setBoxFacing", &format!(r#"[{{"facing":{facing}}}]"#)), Value::Bool(true));
        editor.undo_redo(&before);
        let object = editor.object(uid);
        assert_eq!(pose(&object).facing, facing, "stored as given");
        assert_eq!(angles(&object), posed, "facing {facing}: every bone is still drawn up or down");
    }
    assert_eq!(editor.ok("setBoxFacing", r#"[{"facing":30}]"#), Value::Bool(false), "the same facing changes nothing");
}

#[test]
fn a_change_of_view_keeps_every_swing_of_a_figure_whose_bones_lie_along_its_facing() {
    let parsed = model(SNOUT);
    let mut editor = Editor::new();
    let uid = editor.insert(SNOUT, "");
    // Each part swung away from its rest.
    let rest = parsed.rest_angles(None, UNIT, false);
    let posed: Vec<f64> = rest.iter().enumerate().map(|(i, r)| r + 0.1 * (i as f64 + 1.0)).collect();
    editor.ok("updateObject", &format!(r#"[{{"angles":{}}}]"#, text(&Value::nums(&posed))));
    let swung = swings(&parsed, &editor.object(uid));
    close(&swung, &[0.1, 0.2, 0.3, 0.4, 0.5], "the swings set");

    let views: [(&str, &str); 8] = [
        ("setBoxFacing", r#"{"facing":90}"#),
        ("setBoxFacing", r#"{"facing":-135}"#),
        ("setBoxPart", r#"{"segment":2,"turn":45}"#),
        ("setBoxPart", r#"{"segment":1,"tilt":45}"#),
        ("setBoxPart", r#"{"segment":2,"turn":-90,"tilt":-45}"#),
        ("stepBoxTurn", r#"{"segment":1,"turn":1}"#),
        ("stepBoxTurn", r#"{"turn":-3}"#),
        ("setBoxSteps", r#"{"steps":16}"#),
    ];
    for (method, args) in views {
        let before = editor.report().clone();
        assert_eq!(editor.ok(method, &format!("[{args}]")), Value::Bool(true), "{method}({args})");
        editor.undo_redo(&before);
        let object = editor.object(uid);
        close(&swings(&parsed, &object), &swung, &format!("after {method}({args})"));
    }
    let shown = pose(&editor.object(uid));
    assert_eq!(shown.facing, -135.0 - 135.0 + 360.0, "three steps back from -135, wrapped");
    assert_eq!(shown.parts.get(&1), Some(&PartPose { turn: 45.0, tilt: 45.0, ..Default::default() }));
    assert_eq!(shown.parts.get(&2), Some(&PartPose { turn: -90.0, tilt: -45.0, ..Default::default() }));
    assert_eq!(shown.steps, Some(16));
    assert_eq!(editor.ok("setBoxSteps", r#"[{"steps":null}]"#), Value::Bool(true));
    assert_eq!(pose(&editor.object(uid)).steps, None, "the figure's own count again");
    close(&swings(&parsed, &editor.object(uid)), &swung, "after the figure's count again");
}

#[test]
fn a_dragged_turn_of_many_steps_is_one_undo() {
    let mut editor = Editor::new();
    let uid = editor.insert(SNOUT, "");
    let before = editor.report().clone();
    editor.ok("beginDrag", r#"["Turn"]"#);
    for _ in 0..3 {
        editor.ok("stepBoxTurn", r#"[{"turn":1}]"#);
        editor.ok("stepBoxTurn", r#"[{"segment":2,"turn":1,"tilt":-1}]"#);
    }
    editor.ok("commitDrag", "[]");
    let object = editor.object(uid);
    assert_eq!(pose(&object).facing, 135.0, "whole steps from the front");
    assert_eq!(pose(&object).parts.get(&2), Some(&PartPose { turn: 135.0, tilt: -135.0, ..Default::default() }));
    editor.ok("undo", "[]");
    assert_eq!(text(editor.report()), text(&before), "one undo takes the whole gesture back");
}

/// The stage draws a turn as it is dragged: the frame the session shows during the gesture is seen in the view each step made, a
/// part's own turn too (an upright part's turn changes no stored angle, only the box pose).
#[test]
fn the_frame_on_show_during_a_dragged_turn_shows_each_view() {
    let mut editor = Editor::new();
    editor.insert(UPRIGHT, "");
    let head = |editor: &mut Editor| {
        let view = editor.view();
        let shown = editor.session.show(&view, false).unwrap();
        let slot = shown.frame.objects.iter().position(|o| Some(o.uid) == editor.uid).unwrap();
        let figure = shown.prepared.doc.figure(shown.frame.objects[slot].figure).unwrap();
        let index = figure.segments.iter().position(|s| s.id == 2).unwrap();
        let position = figure.box_figure.as_ref().unwrap().position[index] as usize;
        shown.scene.objects[slot].boxes[position].view.turn
    };
    assert_eq!(head(&mut editor), 0);
    editor.ok("beginDrag", r#"["Turn"]"#);
    editor.ok("stepBoxTurn", r#"[{"segment":2,"turn":1}]"#);
    assert_eq!(head(&mut editor), 1, "the head's first step is drawn while the gesture is open");
    editor.ok("stepBoxTurn", r#"[{"segment":2,"turn":1}]"#);
    assert_eq!(head(&mut editor), 2, "and its second");
    editor.ok("commitDrag", "[]");
    assert_eq!(head(&mut editor), 2);
}

#[test]
fn turn_commands_refuse_what_they_cannot_turn() {
    let mut editor = Editor::new();
    assert_eq!(editor.refused("setBoxFacing", r#"[{"facing":45}]"#), "errors.boxFigures.selectABoxFigure", "a stick figure is selected");
    let uid = editor.insert(UPRIGHT, "");
    assert_eq!(editor.refused("setBoxFacing", r#"[{"facing":"left"}]"#), "errors.boxFigures.anglesMustBeFiniteDegrees");
    assert_eq!(editor.refused("setBoxPart", r#"[{"segment":40,"turn":45}]"#), "errors.boxFigures.chooseAPartOfTheBoxFigure");
    assert_eq!(editor.refused("stepBoxTurn", r#"[{"turn":0.5}]"#), "errors.boxFigures.turnByWholeSteps");
    assert_eq!(editor.refused("setBoxSteps", r#"[{"steps":12}]"#), "errors.boxFigures.chooseEightOrSixteenViews");
    assert_eq!(editor.refused("setBoxFacing", r#"[{"object":1,"facing":45}]"#), "errors.boxFigures.selectTheBoxFigureFirst", "a figure that is not selected");
    editor.ok("select", &format!("[{uid}, -1]"));
    editor.ok("setLayerLocked", r#"["layer-1", true]"#);
    assert_eq!(editor.refused("setBoxFacing", r#"[{"facing":45}]"#), "errors.boxFigures.unlockTheLayerBeforeTurningTheFigure");
}

// ------------------------------------------------------------------ moving a part

/// Where the part that is segment `id` has its base (`"base"`) or its handle (`"end"`) on the stage, as the read gives it.
fn stage(read: &Value, id: u32, key: &str) -> [f64; 2] {
    let part = read.get("parts").unwrap().elements().unwrap().iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(id as f64)).unwrap();
    let point = part.get(key).unwrap();
    [point.get("x").and_then(Value::as_f64).unwrap(), point.get("y").and_then(Value::as_f64).unwrap()]
}

/// A part dragged by its base follows the pointer exactly whatever the figure's roll, mirror and scale: `moveBoxPart` takes each
/// move in scene units, and the part's base and handle, and the hand that hangs from it, end up moved by the pointer's whole move,
/// every other part where it was and every swing kept. The drag is one undo. Its handle dragged after still swings it, about the
/// base where it was moved to.
#[test]
fn a_part_dragged_by_its_base_follows_the_pointer_at_any_roll_mirror_and_scale() {
    let parsed = model(UPRIGHT);
    for (roll, mirror, scale) in [(0.0, false, 1.0), (0.7, false, 1.0), (-1.5707963267948966, true, 1.0), (2.1, true, 1.6), (-0.4, false, 0.5)] {
        let what = format!("rotated {roll}, mirrored {mirror}, scale {scale}");
        let mut editor = Editor::new();
        let (uid, _) = swung_figure(&mut editor, &parsed);
        if mirror {
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
        }
        if scale != 1.0 {
            editor.ok("scaleSelection", &format!("[{scale}, {{}}]"));
        }
        if roll != 0.0 {
            editor.ok("rotateFigure", &format!("[{roll}]"));
        }
        let (was, swung) = (editor.read("getBoxPose", "[]"), swings(&parsed, &editor.object(uid)));
        let before = editor.report().clone();
        editor.ok("beginDrag", r#"["Move part"]"#);
        for (dx, dy) in [(5.0, -3.0), (7.5, 2.25), (-1.0, 10.0)] {
            assert_eq!(editor.ok("moveBoxPart", &format!(r#"[{{"segment":3,"dx":{dx},"dy":{dy}}}]"#)), Value::Bool(true));
        }
        editor.ok("commitDrag", "[]");
        editor.undo_redo(&before);
        let now = editor.read("getBoxPose", "[]");
        let d = [11.5, 9.25];
        for (id, moves) in [(3, true), (5, true), (1, false), (2, false), (4, false), (6, false), (7, false)] {
            for key in ["base", "end"] {
                let (a, b) = (stage(&was, id, key), stage(&now, id, key));
                let expected = if moves { [a[0] + d[0], a[1] + d[1]] } else { a };
                assert!((b[0] - expected[0]).abs() < 1e-3 && (b[1] - expected[1]).abs() < 1e-3, "{what}: part {id}'s {key} at {b:?}, not {expected:?}");
            }
        }
        close(&swings(&parsed, &editor.object(uid)), &swung, &format!("{what}: moving a part swings nothing"));
        assert_ne!(pose(&editor.object(uid)).part(3).offset, [0.0; 2], "{what}");

        // Its handle dragged toward a point swings it about its moved base.
        let base = stage(&now, 3, "base");
        editor.joint = 2.0;
        editor.ok("poseJoint", &format!("[{}, {}, {{}}]", base[0] + 30.0, base[1] + 40.0));
        let angle = angles(&editor.object(uid))[2];
        let d = (angle - 40f64.atan2(30.0)).rem_euclid(std::f64::consts::TAU);
        assert!(d.min(std::f64::consts::TAU - d) < 1e-9, "{what}: the arm points at the pointer from its base ({angle})");
        assert_eq!(stage(&editor.read("getBoxPose", "[]"), 3, "base"), base, "{what}: swinging it does not move its base");
        editor.joint = -1.0;
    }
}

/// `setBoxPart` sets a part's offset as stored (texels of the figure's own frame), `moveBoxPart` keeps it within reach, and
/// `resetBoxPart` puts back the offset, the view, the swing (carrying what hangs from the part) or all of them, of one part or of the
/// whole figure, each one undo that keeps every other swing. What they cannot do is refused and changes nothing.
#[test]
fn a_part_is_moved_and_put_back_part_by_part() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, _) = swung_figure(&mut editor, &parsed);
    let step = |editor: &mut Editor, method: &str, args: &str| {
        let before = editor.report().clone();
        assert_eq!(editor.ok(method, &format!("[{args}]")), Value::Bool(true), "{method}({args})");
        editor.undo_redo(&before);
    };
    step(&mut editor, "setBoxPart", r#"{"segment":3,"tilt":-45,"offset":[2,-1.5]}"#);
    step(&mut editor, "setBoxPart", r#"{"segment":2,"tilt":45,"offset":[0,3]}"#);
    let object = editor.object(uid);
    assert_eq!(text(object.get("_stykBox").unwrap()), r#"{"facing":45,"parts":{"2":{"turn":45,"tilt":45,"offset":[0,3]},"3":{"tilt":-45,"offset":[2,-1.5]}}}"#);
    let read = editor.read("getBoxPose", "[]");
    let offset = |read: &Value, id: u32| read.get("parts").unwrap().elements().unwrap().iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(id as f64)).unwrap().get("offset").map(text).unwrap();
    assert_eq!((offset(&read, 3), offset(&read, 1)), ("[2,-1.5]".to_string(), "[0,0]".to_string()), "the read gives each part's offset");
    let swung = swings(&parsed, &object);
    assert_eq!(editor.ok("setBoxPart", r#"[{"segment":3,"offset":[2,-1.5]}]"#), Value::Bool(false), "the same offset changes nothing");

    // Put back one thing at a time: the offset, then the view, each keeping every swing.
    step(&mut editor, "resetBoxPart", r#"{"segment":2,"what":"offset"}"#);
    assert_eq!(pose(&editor.object(uid)).part(2), PartPose { turn: 45.0, tilt: 45.0, ..Default::default() });
    step(&mut editor, "resetBoxPart", r#"{"segment":3,"what":"view"}"#);
    assert_eq!(pose(&editor.object(uid)).part(3).offset, [2.0, -1.5], "a view put back keeps the offset");
    step(&mut editor, "resetBoxPart", r#"{"segment":2,"what":"view"}"#);
    assert_eq!(pose(&editor.object(uid)).part(2), PartPose::default());
    close(&swings(&parsed, &editor.object(uid)), &swung, "putting back offsets and views keeps the swings");
    // The swing: the arm back on its rest direction, its hand turned with it; nothing else moves.
    step(&mut editor, "resetBoxPart", r#"{"segment":3,"what":"swing"}"#);
    let now = swings(&parsed, &editor.object(uid));
    let expected: Vec<f64> = swung.iter().enumerate().map(|(i, s)| match i { 2 => 0.0, 4 => s - swung[2], _ => *s }).collect();
    close(&now, &expected, "the arm at rest, its hand carried");
    // Everything of every part: the figure at rest where it hangs, its facing kept.
    editor.ok("setBoxPart", r#"[{"segment":6,"turn":-45,"offset":[1,1]}]"#);
    step(&mut editor, "resetBoxPart", "{}");
    let object = editor.object(uid);
    assert_eq!(pose(&object), Pose { facing: 45.0, ..Default::default() });
    close(&swings(&parsed, &object), &[0.0; 7], "every part at rest");
    assert_eq!(editor.ok("resetBoxPart", "[{}]"), Value::Bool(false), "a figure at rest has nothing to put back");

    // Far moves stay within reach; what cannot be done is refused.
    editor.ok("moveBoxPart", r#"[{"segment":3,"dx":1e9,"dy":-1e9}]"#);
    assert_eq!(pose(&editor.object(uid)).part(3).offset, [boxes::MAX_OFFSET, boxes::MAX_OFFSET], "at most the limit either way (y is up)");
    let before = text(editor.report());
    for (method, args, key) in [
        ("setBoxPart", r#"{"segment":3,"offset":[1]}"#, "errors.boxFigures.movePartsByANumberOfTexels"),
        ("setBoxPart", r#"{"segment":3,"offset":[0,20000]}"#, "errors.boxFigures.movePartsByANumberOfTexels"),
        ("moveBoxPart", r#"{"segment":3,"dx":"left"}"#, "errors.boxFigures.movePartsByANumberOfTexels"),
        ("moveBoxPart", r#"{"segment":40,"dx":1}"#, "errors.boxFigures.chooseAPartOfTheBoxFigure"),
        ("resetBoxPart", r#"{"what":"everything"}"#, "errors.boxFigures.chooseWhatToPutBack"),
        ("resetBoxPart", r#"{"segment":40}"#, "errors.boxFigures.chooseAPartOfTheBoxFigure"),
    ] {
        assert_eq!(editor.refused(method, &format!("[{args}]")), key, "{method}({args})");
    }
    assert_eq!(text(editor.report()), before, "nothing refused changed anything");
    assert_eq!(editor.ok("moveBoxPart", r#"[{"segment":3}]"#), Value::Bool(false), "no move moves nothing");
}

/// A flipped figure keeps the pose it had: each part takes its mirror image's offset, mirrored, so the arm pulled out on one side is
/// pulled out on the other and every base is the mirror image of where it was (sideways about the figure's upright line, upside
/// down about its level one); flipped twice it is as it was. Rotated and scaled, the offsets stay as stored (they turn and scale with
/// the figure), and Reset pose takes them away.
#[test]
fn a_flip_mirrors_offsets_and_reset_pose_takes_them_away() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, _) = swung_figure(&mut editor, &parsed);
    editor.ok("setBoxPart", r#"[{"segment":3,"offset":[-3,2]}]"#);
    editor.ok("setBoxPart", r#"[{"segment":1,"offset":[1,0.5]}]"#);
    let (original, was) = (editor.object(uid), editor.read("getBoxPose", "[]"));
    let root = [200.0, 300.0];
    let twin = [1, 2, 4, 3, 5, 7, 6];
    for (axis, method) in [("horizontal", "mirrorFigure"), ("vertical", "mirrorFigure"), ("horizontal", "mirrorFiguresInFrames")] {
        let before = editor.report().clone();
        editor.ok(method, &format!(r#"["{axis}"]"#));
        editor.undo_redo(&before);
        let flipped = pose(&editor.object(uid));
        assert_eq!((flipped.part(4).offset, flipped.part(3).offset, flipped.part(1).offset), ([3.0, 2.0], [0.0; 2], [-1.0, 0.5]), "{method} {axis}");
        let now = editor.read("getBoxPose", "[]");
        // The hand hangs from the right arm, which takes the left arm's pose: it has no mirror image of its own to be at.
        for id in [1, 2, 3, 4, 6, 7u32] {
            let (a, b) = (stage(&was, twin[id as usize - 1], "base"), stage(&now, id, "base"));
            let expected = if axis == "horizontal" { [2.0 * root[0] - a[0], a[1]] } else { [a[0], 2.0 * root[1] - a[1]] };
            assert!((b[0] - expected[0]).abs() < 1e-3 && (b[1] - expected[1]).abs() < 1e-3, "{method} {axis}: part {id}'s base at {b:?}, not {expected:?}");
        }
        editor.ok(method, &format!(r#"["{axis}"]"#));
        assert_eq!(pose(&editor.object(uid)), pose(&original), "{method} {axis} twice");
    }
    for (method, args) in [("rotateFigure", "[0.6]"), ("rotateFiguresInFrames", "[0.25]"), ("scaleSelection", "[1.5, {}]"), ("scaleFiguresInFrames", "[2]")] {
        editor.ok(method, args);
        let shown = pose(&editor.object(uid));
        assert_eq!((shown.part(3).offset, shown.part(1).offset), ([-3.0, 2.0], [1.0, 0.5]), "{method}: offsets are the figure's own");
    }
    let before = editor.report().clone();
    editor.ok("resetPose", "[]");
    editor.undo_redo(&before);
    let reset = pose(&editor.object(uid));
    assert!(reset.parts.values().all(|part| part.offset == [0.0; 2]), "{reset:?}");
    assert_eq!(reset.part(2).turn, 45.0, "the views are kept");
}

// ------------------------------------------------------------------ flip

#[test]
fn a_flipped_box_figure_faces_the_other_way_looking_the_same() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":45"#);
    editor.ok("setBoxPart", r#"[{"segment":3,"turn":45,"tilt":-45}]"#);
    let rest = parsed.rest_angles(Some(&pose(&editor.object(uid))), UNIT, false);
    let posed: Vec<f64> = rest.iter().enumerate().map(|(i, r)| r + [0.1, 0.2, 0.7, -0.3, 0.0, 0.25, -0.15][i]).collect();
    editor.ok("updateObject", &format!(r#"[{{"angles":{}}}]"#, text(&Value::nums(&posed))));
    let original = editor.object(uid);
    let before = editor.report().clone();
    editor.ok("mirrorFigure", r#"["horizontal"]"#);
    editor.undo_redo(&before);
    let flipped = editor.object(uid);
    assert!(!flipped.get("image_text_flags").is_some_and(Value::truthy), "the skin is not mirrored");
    let shown = pose(&flipped);
    assert_eq!(shown.facing, -45.0);
    // The right arm (3) takes the left arm's pose (none) and the left arm (4) the right arm's, turned the other way.
    assert_eq!(shown.parts.get(&3), None);
    assert_eq!(shown.parts.get(&4), Some(&PartPose { turn: -45.0, tilt: -45.0, ..Default::default() }));
    let (was, now) = (swings(&parsed, &original), swings(&parsed, &flipped));
    let twin = [0, 1, 3, 2, 4, 6, 5];
    close(&now, &twin.map(|t| -was[t]), "each part has its mirror image's swing, mirrored");
    assert_eq!(flipped.get("root_x").and_then(Value::as_f64), Some(200.0), "it flips where it stands");

    // Flipped back, it is as it was.
    editor.ok("mirrorFigure", r#"["horizontal"]"#);
    let back = editor.object(uid);
    close(&angles(&back), &angles(&original), "flipped twice");
    assert_eq!(pose(&back), pose(&original));
    // Upside down it is the sideways flip turned a half turn more (the mirror image across the other axis), its skin unmirrored,
    // where it stands; turned over again it is as it was.
    let before = editor.report().clone();
    editor.ok("mirrorFigure", r#"["vertical"]"#);
    editor.undo_redo(&before);
    let over = editor.object(uid);
    assert!(!over.get("image_text_flags").is_some_and(Value::truthy));
    assert_eq!((pose(&over).facing, pose(&over).roll), (-45.0, 180.0));
    assert_eq!(pose(&over).parts.get(&4), Some(&PartPose { turn: -45.0, tilt: -45.0, ..Default::default() }));
    close(&swings(&parsed, &over), &twin.map(|t| -was[t]), "upside down, each part has its mirror image's swing, mirrored");
    assert_eq!((over.get("root_x").and_then(Value::as_f64), over.get("root_y").and_then(Value::as_f64)), (Some(200.0), Some(300.0)));
    editor.ok("mirrorFigure", r#"["vertical"]"#);
    close(&angles(&editor.object(uid)), &angles(&original), "turned over twice");
    assert_eq!(pose(&editor.object(uid)), pose(&original));
    // A flip of the selection, and across frames, are the same flip.
    editor.ok("mirrorSelection", r#"["horizontal", {}]"#);
    assert_eq!(pose(&editor.object(uid)), shown);
    editor.ok("mirrorFiguresInFrames", r#"["horizontal"]"#);
    assert_eq!(pose(&editor.object(uid)), pose(&original));
}

// ------------------------------------------------------------------ the whole figure

/// A three-quarter view of [`UPRIGHT`] at `at`, its head turned and every part swung away from its rest.
fn swung_figure(editor: &mut Editor, parsed: &Model) -> (u32, Vec<f64>) {
    let uid = editor.insert(UPRIGHT, r#","facing":45"#);
    editor.ok("setBoxPart", r#"[{"segment":2,"turn":45}]"#);
    let rest = parsed.rest_angles(Some(&pose(&editor.object(uid))), UNIT, false);
    let posed: Vec<f64> = rest.iter().enumerate().map(|(i, r)| r + [0.2, -0.1, 0.6, -0.4, 0.0, 0.3, -0.25][i]).collect();
    editor.ok("updateObject", &format!(r#"[{{"angles":{}}}]"#, text(&Value::nums(&posed))));
    let swung = swings(parsed, &editor.object(uid));
    (uid, swung)
}

fn root(object: &Value) -> [f64; 2] {
    [object.get("root_x").and_then(Value::as_f64).unwrap(), object.get("root_y").and_then(Value::as_f64).unwrap()]
}

/// Every command that turns a whole figure turns a box figure as one piece: it changes its roll (clockwise as the viewer sees it, by
/// as much as the figure turns) and nothing else of its pose, every part keeping its swing, its root turned about the centre when it
/// has one. Rotate figure (what the inspector's Angle calls), the selection turned about a point, the figure transform dragged on the
/// canvas, a range of frames, and the inspector's Angle across frames; each one history entry that undoes and redoes.
#[test]
fn every_whole_figure_rotation_rolls_a_box_figure() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, swung) = swung_figure(&mut editor, &parsed);
    let views = pose(&editor.object(uid));
    let quarter = std::f64::consts::FRAC_PI_2;
    let steps: [(&str, &str, f64, Option<[f64; 2]>); 4] = [
        ("rotateFigure", "[1.5707963267948966]", quarter, None),
        ("rotateSelection", r#"[-0.4, {"center":{"x":100,"y":250}}]"#, -0.4, Some([100.0, 250.0])),
        ("rotateFiguresInFrames", "[0.25]", 0.25, None),
        ("setPoseProperty", r#"["rotation", 0]"#, 0.0, None),
    ];
    let mut roll = 0.0;
    for (method, args, by, center) in steps {
        let object = editor.object(uid);
        let before = editor.report().clone();
        // The inspector's Angle is the first segment's angle less its definition's: it shows the roll plus the body's own swing, and
        // setting it to 0 takes the roll and that swing away.
        let by = if method == "setPoseProperty" { -(angles(&object)[0] - (-quarter)) } else { by };
        editor.ok(method, args);
        editor.undo_redo(&before);
        let after = editor.object(uid);
        roll += by.to_degrees();
        let what = format!("after {method}({args})");
        assert!((pose(&after).roll - roll).abs() < 1e-9, "{what}: rolled {} not {roll}", pose(&after).roll);
        assert_eq!(Pose { roll: 0.0, ..pose(&after) }, views, "{what}: the views are kept");
        close(&swings(&parsed, &after), &swung, &what);
        let expected = center.map_or(root(&object), |c| {
            let (s, k) = by.sin_cos();
            let (x, y) = (root(&object)[0] - c[0], root(&object)[1] - c[1]);
            [c[0] + x * k - y * s, c[1] + x * s + y * k]
        });
        assert!((root(&after)[0] - expected[0]).abs() < 1e-9 && (root(&after)[1] - expected[1]).abs() < 1e-9, "{what}: its root is at {:?}", root(&after));
    }
    // The figure transform dragged on the canvas: a quarter turn clockwise about its origin, one entry, the roll from where it began.
    let object = editor.object(uid);
    let [x, y] = root(&object);
    let before = editor.report().clone();
    editor.ok("beginFigureHandleDrag", &format!(r#"[{}, {y}, {{"joint":2,"scale":false}}]"#, x + 100.0));
    editor.ok("transformFigureHandle", &format!("[{}, {}, {{}}]", x + 70.0, y + 70.0));
    editor.ok("transformFigureHandle", &format!("[{x}, {}, {{}}]", y + 100.0));
    editor.ok("commitFigureHandleDrag", "[]");
    editor.undo_redo(&before);
    let after = editor.object(uid);
    assert!((pose(&after).roll - (pose(&object).roll + 90.0)).abs() < 1e-9, "dragged: rolled {}", pose(&after).roll);
    close(&swings(&parsed, &after), &swung, "dragged");
    assert_eq!(root(&after), [x, y], "it turned about its origin");
}

/// A pose drawn mirrored rolls the other way: the roll is made before the mirror, so a figure turned clockwise on the canvas has its
/// roll taken back, and every part keeps its swing.
#[test]
fn a_mirrored_box_figure_rolls_the_other_way() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, _) = swung_figure(&mut editor, &parsed);
    editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
    let swung = swings(&parsed, &editor.object(uid));
    editor.ok("rotateFigure", "[0.3]");
    let after = editor.object(uid);
    assert!((pose(&after).roll + 0.3f64.to_degrees()).abs() < 1e-9, "rolled {}", pose(&after).roll);
    close(&swings(&parsed, &after), &swung, "mirrored, rotated");
}

/// Scaling a box figure scales it about its origin: its root stays, its views and its roll are kept, every part keeps its swing.
#[test]
fn a_scaled_box_figure_keeps_its_pose() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, swung) = swung_figure(&mut editor, &parsed);
    editor.ok("rotateFigure", "[0.7]");
    let object = editor.object(uid);
    for (method, args) in [("scaleSelection", "[1.5, {}]"), ("scaleFiguresInFrames", "[2]"), ("setPoseProperty", r#"["scale", 50]"#)] {
        let before = editor.report().clone();
        editor.ok(method, args);
        editor.undo_redo(&before);
        let after = editor.object(uid);
        assert_eq!(root(&after), root(&object), "{method}: about its origin");
        assert_eq!(pose(&after), pose(&object), "{method}: the same views and roll");
        close(&swings(&parsed, &after), &swung, method);
    }
    assert_eq!(editor.object(uid).get("scale").and_then(Value::as_f64), Some(0.5));
}

/// A flip composes with a roll as a mirror does: a figure lying down, flipped sideways, faces the other way lying the same way (the
/// roll mirrored with the facing, so a figure on its back is still on its back); flipped again it is as it was. Upside down, a
/// half turn more.
#[test]
fn a_rolled_box_figure_flips_as_its_mirror_image() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, _) = swung_figure(&mut editor, &parsed);
    editor.ok("rotateFigure", "[-1.5707963267948966]");
    let lying = editor.object(uid);
    let was = swings(&parsed, &lying);
    let twin = [0, 1, 3, 2, 4, 6, 5];
    for (axis, roll) in [("horizontal", 90.0), ("vertical", 270.0)] {
        let before = editor.report().clone();
        editor.ok("mirrorFigure", &format!(r#"["{axis}"]"#));
        editor.undo_redo(&before);
        let flipped = editor.object(uid);
        assert_eq!((pose(&flipped).facing, pose(&flipped).roll), (-45.0, roll), "{axis}");
        close(&swings(&parsed, &flipped), &twin.map(|t| -was[t]), axis);
        editor.ok("mirrorFigure", &format!(r#"["{axis}"]"#));
        let back = editor.object(uid);
        assert_eq!(pose(&back), pose(&lying), "{axis} twice");
        close(&angles(&back), &angles(&lying), &format!("{axis} twice"));
    }
}

/// Reset pose stands a box figure up again: its roll is taken away and every part rests in the views it has (its facing and
/// turns kept, as a flipped figure stays flipped). Reset across frames stands it the same way, not in its definition's angles.
#[test]
fn reset_pose_stands_a_box_figure_up_at_rest_in_its_views() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let (uid, _) = swung_figure(&mut editor, &parsed);
    editor.ok("rotateFigure", "[2.1]");
    let views = Pose { roll: 0.0, ..pose(&editor.object(uid)) };
    let before = editor.report().clone();
    editor.ok("resetPose", "[]");
    editor.undo_redo(&before);
    let reset = editor.object(uid);
    assert_eq!(pose(&reset), views);
    assert!(reset.get("_stykBox").unwrap().get("roll").is_none(), "no roll is stored");
    close(&swings(&parsed, &reset), &[0.0; 7], "every part at rest");
    editor.ok("undo", "[]");
    editor.ok("resetPoseInFrames", &format!(r#"[null, {{"uids":[{uid}],"atPlayhead":true}}]"#));
    editor.undo_redo(&before);
    let across = editor.object(uid);
    assert_eq!(pose(&across), views, "across frames");
    assert!(across.get("_stykBox").unwrap().get("roll").is_none(), "no roll is stored across frames");
    close(&angles(&across), &angles(&reset), "across frames, as on one");
}

/// The read gives the roll as stored, and the tween gesture writes the roll and the offsets it tweened: a breakdown half way between
/// a standing key and a key lying on its back with an arm pulled out is half way down with the arm half way out, in the earlier
/// key's views, every part at rest.
#[test]
fn the_read_and_the_tween_gesture_carry_the_roll_and_offsets() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":90"#);
    assert_eq!(editor.read("getBoxPose", "[]").get("roll").and_then(Value::as_f64), Some(0.0));
    editor.tick = 8.0;
    editor.ok("sheetInsertKey", r#"[["layer-1"], 8, {"blank":false}]"#);
    editor.ok("rotateFigure", "[-1.5707963267948966]");
    editor.ok("setBoxPart", r#"[{"segment":3,"offset":[4,-2]}]"#);
    assert_eq!(editor.read("getBoxPose", "[]").get("roll").and_then(Value::as_f64), Some(-90.0));
    editor.tick = 4.0;
    editor.ok("beginTween", "[]");
    editor.ok("updateTween", r#"[0.5, "breakdown"]"#);
    editor.ok("commitDrag", "[]");
    let tweened = editor.object(uid);
    assert_eq!((pose(&tweened).facing, pose(&tweened).roll), (90.0, -45.0), "half way down, seen from the right");
    assert_eq!(pose(&tweened).part(3).offset, [2.0, -1.0], "the arm half way out");
    close(&swings(&parsed, &tweened), &[0.0; 7], "both keys rest, so the breakdown rests");
}

/// A held item through its holder's whole-figure commands: rotated with its holder it keeps its own roll (the hand it inherits from
/// carries the holder's) and its swing; flipped with its holder, its swing is mirrored from what its hand gives it before to what the
/// flipped hand gives it after; given a new shape in the hand, it keeps its swing under the hand.
#[test]
fn a_held_item_keeps_its_swing_through_its_holders_rotation_flip_and_a_new_shape() {
    let mut editor = Editor::new();
    let holder = editor.insert(UPRIGHT, r#","facing":90"#);
    let item = editor.insert(ITEM, r#","facing":270"#);
    editor.ok("joinFigure", &format!("[{holder}, 5]"));
    // Its swing as drawn: its stored angle less its rest angle under the orientation the hand gives it (the engine's functions).
    let swing = |editor: &mut Editor| {
        let tree = editor.report().clone();
        let document = styk_eval::load::Loader::new().document(&tree, "").unwrap();
        let (hand, sword) = (editor.object(holder), editor.object(item));
        let figure = |object: &Value| document.figure(object.get("figure_type_id").and_then(Value::as_f64).unwrap() as u32).unwrap().clone();
        let (holding, held) = (figure(&hand), figure(&sword));
        let index = holding.segments.iter().position(|s| s.id == 5).unwrap();
        let orientation = boxes::locate(&holding, Some(&pose(&hand)), None, index).unwrap().orientation;
        let mut rest = vec![0.0; held.segments.len()];
        boxes::rest_angles_held(&held, Some(&pose(&sword)), Some(&orientation), UNIT, false, &mut rest);
        angles(&sword)[0] - rest[0]
    };
    let at_rest = swing(&mut editor);
    let stored = angles(&editor.object(item))[0];
    editor.ok("updateObject", &format!(r#"[{{"angles":[{}]}}]"#, stored + 0.3 - at_rest));
    editor.ok("select", &format!("[{holder}, -1]"));
    let before = editor.report().clone();
    editor.ok("rotateFigure", "[1.2]");
    editor.undo_redo(&before);
    assert!((pose(&editor.object(holder)).roll - 1.2f64.to_degrees()).abs() < 1e-9);
    assert_eq!(pose(&editor.object(item)).roll, 0.0, "the item's own roll is not changed: its hand carries the holder's");
    close(&[swing(&mut editor)], &[0.3], "rotated with its holder");
    // Flipped with its holder (a root flip takes what is joined to it): the item's swing is mirrored under what the hand gives it.
    for method in ["mirrorFigure", "mirrorSelection", "mirrorFiguresInFrames"] {
        let before = editor.report().clone();
        editor.ok(method, if method == "mirrorSelection" { r#"["horizontal", {}]"# } else { r#"["horizontal"]"# });
        editor.undo_redo(&before);
        close(&[swing(&mut editor)], &[-0.3], &format!("{method} with its holder"));
        editor.ok(method, if method == "mirrorSelection" { r#"["horizontal", {}]"# } else { r#"["horizontal"]"# });
        close(&[swing(&mut editor)], &[0.3], &format!("{method} twice"));
    }
    // A new shape for the item, held: its swing under the hand is kept.
    let type_id = editor.object(item).get("figure_type_id").and_then(Value::as_f64).unwrap();
    let longer = ITEM.replace(r#""end":[8,8,0]"#, r#""end":[8,4,0]"#);
    let answer = editor.call_bytes("replaceBoxModel", &format!(r#"[{{"figure":{type_id},"model":{longer},"picture":{{"@bytes":0}}}}]"#), skin(32, 16));
    assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{}", text(&answer));
    close(&[swing(&mut editor)], &[0.3], "a new shape in the hand");
}

/// A figure held in a hand of a figure that flips moves to the mirror-image hand, which the flip gives the first hand's pose: the
/// flipped picture is the mirror image, a sword raised in the right hand raised in the left, its swing mirrored under that hand. It
/// is the same for a figure that keeps its own view, and for every flip command; flipped back it is in the first hand again.
#[test]
fn a_flip_puts_what_a_hand_holds_in_the_mirror_image_hand() {
    // Both hands hold a tool the same way (the same rest, as the player's hands have): they are each other's mirror image all the same.
    let two_handed = UPRIGHT.replace(r#""node":true,"pivot":[-6,12,0]"#, r#""node":true,"rest":[0,-90,0],"pivot":[-6,12,0]"#).replace(
        r#"{"id":"rightLeg""#,
        r#"{"id":"leftHand","name":"Left hand","parent":"leftArm","node":true,"rest":[0,-90,0],"pivot":[6,12,0],"end":[6,12,0]},
 {"id":"rightLeg""#,
    );
    assert!(two_handed.contains(r#""rest":[0,-90,0],"pivot":[-6,12,0]"#), "the right hand's rest is set");
    let mut editor = Editor::new();
    let holder = editor.insert(&two_handed, r#","facing":30"#);
    let hand = |editor: &mut Editor, name: &str| {
        let parts = editor.read("getBoxPose", &format!(r#"[{{"object":{holder}}}]"#));
        let parts: Vec<Value> = parts.get("parts").and_then(Value::elements).unwrap().iter().collect();
        parts.iter().find(|p| p.get("name").and_then(Value::as_str) == Some(name)).and_then(|p| p.get("segment").and_then(Value::as_f64)).unwrap() as u32
    };
    let (right, left) = (hand(&mut editor, "Right hand"), hand(&mut editor, "Left hand"));
    let item = editor.insert(ITEM, "");
    editor.ok("joinFigure", &format!("[{holder}, {right}]"));
    let held_at = |editor: &mut Editor| editor.object(item).path(&["join", "target_handle_id"]).and_then(Value::as_f64).unwrap() as u32;
    // Its swing as drawn, under the hand it is held at now (as the test above measures it).
    let swing = |editor: &mut Editor| {
        let handle = held_at(editor);
        let tree = editor.report().clone();
        let document = styk_eval::load::Loader::new().document(&tree, "").unwrap();
        let (holding_object, sword) = (editor.object(holder), editor.object(item));
        let figure = |object: &Value| document.figure(object.get("figure_type_id").and_then(Value::as_f64).unwrap() as u32).unwrap().clone();
        let (holding, held) = (figure(&holding_object), figure(&sword));
        let index = holding.segments.iter().position(|s| s.id == handle).unwrap();
        let orientation = boxes::locate(&holding, Some(&pose(&holding_object)), None, index).unwrap().orientation;
        let mut rest = vec![0.0; held.segments.len()];
        boxes::rest_angles_held(&held, Some(&pose(&sword)), Some(&orientation), UNIT, false, &mut rest);
        angles(&sword)[0] - rest[0]
    };
    let at_rest = swing(&mut editor);
    let stored = angles(&editor.object(item))[0];
    editor.ok("updateObject", &format!(r#"[{{"angles":[{}]}}]"#, stored + 0.3 - at_rest));
    editor.ok("select", &format!("[{holder}, -1]"));
    for method in ["mirrorFigure", "mirrorSelection", "mirrorFiguresInFrames"] {
        let args = if method == "mirrorSelection" { r#"["horizontal", {}]"# } else { r#"["horizontal"]"# };
        let before = editor.report().clone();
        editor.ok(method, args);
        editor.undo_redo(&before);
        assert_eq!(held_at(&mut editor), left, "{method}: in the left hand");
        close(&[swing(&mut editor)], &[-0.3], &format!("{method}: its swing mirrored under the left hand"));
        editor.ok(method, args);
        assert_eq!(held_at(&mut editor), right, "{method} twice: in the right hand again");
        close(&[swing(&mut editor)], &[0.3], &format!("{method} twice"));
    }
    // Upside down is the sideways flip turned a half turn more: the same hand.
    editor.ok("mirrorFigure", r#"["vertical"]"#);
    assert_eq!(held_at(&mut editor), left, "upside down");
    editor.ok("mirrorFigure", r#"["vertical"]"#);
    // A figure that does not take its hand's view (an item that asks not to, as any other figure) moves the same.
    let own = editor.insert(&ITEM.replace(r#""inherit":true"#, r#""inherit":false"#), "");
    editor.ok("joinFigure", &format!("[{holder}, {right}]"));
    editor.ok("select", &format!("[{holder}, -1]"));
    editor.ok("mirrorFigure", r#"["horizontal"]"#);
    assert_eq!(editor.object(own).path(&["join", "target_handle_id"]).and_then(Value::as_f64), Some(left as f64), "a figure of its own view too");
    assert_eq!(held_at(&mut editor), left, "and the first item with it");
}

// ------------------------------------------------------------------ a new skin, a new shape

#[test]
fn a_new_skin_reaches_every_instance_in_one_entry() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, "");
    editor.ok("duplicateSelection", r#"[{}]"#);
    let type_id = editor.object(uid).get("figure_type_id").and_then(Value::as_f64).unwrap();
    let before = editor.report().clone();
    let answer = editor.call_bytes("replaceBoxPicture", &format!(r#"[{{"figure":{type_id},"picture":{{"@bytes":0}},"source":{{"pack":"other"}}}}]"#), png(64, 64, |_, _| [9, 9, 9, 255]));
    assert_eq!(answer.get("result"), Some(&Value::Bool(true)), "{}", text(&answer));
    editor.opens();
    editor.undo_redo(&before);
    let figure = editor.definition(type_id);
    assert_eq!(*figure.get("image_assets").unwrap().item(0).unwrap().get("data_url").unwrap().payload_bytes().unwrap(), *png(64, 64, |_, _| [9, 9, 9, 255]));
    assert_eq!(text(figure.path(&["_styk", "box", "source"]).unwrap()), r#"{"pack":"other"}"#);
    let objects = editor.report().path(&["_styk", "frameSources"]).map(text).unwrap_or_default() + &text(editor.report().get("keyframes").unwrap());
    assert!(objects.matches(&format!(r#""figure_type_id":{type_id}"#)).count() >= 2, "both figures draw the definition");
    let wrong = editor.call_bytes("replaceBoxPicture", &format!(r#"[{{"figure":{type_id},"picture":{{"@bytes":0}}}}]"#), skin(32, 32));
    assert_eq!(wrong.get("error").and_then(Value::as_str), Some("errors.boxFigures.thePictureIsNotAPngOfTheShapesSize"));
    assert_eq!(editor.refused("replaceBoxPicture", r#"[{"figure":1,"picture":"data:image/png;base64,AAAA"}]"#), "errors.boxFigures.chooseABoxFigure");
}

#[test]
fn a_new_shape_keeps_poses_by_part_and_what_is_joined_to_them() {
    let (classic, thin) = (model(UPRIGHT), model(&slim()));
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":90"#);
    editor.ok("setBoxPart", r#"[{"segment":3,"turn":45,"offset":[-2,1]}]"#);
    let rest = classic.rest_angles(Some(&pose(&editor.object(uid))), UNIT, false);
    let posed: Vec<f64> = rest.iter().enumerate().map(|(i, r)| r + 0.05 * i as f64).collect();
    editor.ok("updateObject", &format!(r#"[{{"angles":{}}}]"#, text(&Value::nums(&posed))));
    let swung = swings(&classic, &editor.object(uid));
    // The stick figure holds on to the right hand (segment 5).
    editor.ok("select", "[1, -1]");
    editor.ok("joinFigure", &format!("[{uid}, 5]"));
    editor.ok("select", &format!("[{uid}, -1]"));
    let type_id = editor.object(uid).get("figure_type_id").and_then(Value::as_f64).unwrap();
    let before = editor.report().clone();
    let slim = slim();
    let answer = editor.call_bytes("replaceBoxModel", &format!(r#"[{{"figure":{type_id},"model":{slim},"picture":{{"@bytes":0}}}}]"#), skin(64, 64));
    assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{}", text(&answer));
    editor.opens();
    editor.undo_redo(&before);
    let object = editor.object(uid);
    assert_eq!(pose(&object).parts.get(&3), Some(&PartPose { turn: 45.0, tilt: 0.0, offset: [-2.0, 1.0] }), "the right arm keeps its turn and its offset");
    close(&swings(&thin, &object), &swung, "every part keeps its swing");
    let figure = editor.definition(type_id);
    assert_eq!(figure.path(&["_styk", "box", "unit"]).and_then(Value::as_f64), Some(UNIT));
    assert_eq!(figure.get("name").and_then(Value::as_str), Some("Upright"), "the figure keeps its name");
    let arm = figure.get("segments").unwrap().item(2).unwrap();
    assert_eq!(arm.path(&["_stykBox", "cubes"]).and_then(|c| c.item(0)).map(|c| text(c.get("size").unwrap())), Some("[3,12,4]".into()));
    let stick = editor.object(1);
    assert_eq!(stick.path(&["join", "target_handle_id"]).and_then(Value::as_f64), Some(5.0), "the stick figure still holds the hand");
    // A shape on another texture needs its picture.
    let wide = UPRIGHT.replace(r#""texture":{"w":64,"h":64}"#, r#""texture":{"w":128,"h":64}"#);
    assert_eq!(editor.refused("replaceBoxModel", &format!(r#"[{{"figure":{type_id},"model":{wide}}}]"#)), "errors.boxFigures.aNewShapeNeedsItsPicture");
}

// ------------------------------------------------------------------ the read

#[test]
fn the_read_names_each_part_and_the_view_the_evaluation_shows() {
    let mut editor = Editor::new();
    assert!(editor.read("getBoxPose", "[]").is_null(), "a stick figure has no box pose");
    let uid = editor.insert(UPRIGHT, r#","facing":100"#);
    editor.ok("setBoxPart", r#"[{"segment":2,"turn":45,"tilt":22}]"#);
    let read = editor.read("getBoxPose", &format!(r#"[{{"object":{uid}}}]"#));
    assert_eq!(read.get("facing").and_then(Value::as_f64), Some(100.0), "as stored");
    assert_eq!(text(read.get("view").unwrap()), r#"{"turn":2,"tilt":0,"steps":8,"turnDegrees":90,"tiltDegrees":0}"#, "100 degrees shows the side");
    assert_eq!((read.get("steps").and_then(Value::as_f64), read.get("ownSteps").cloned(), read.get("figureSteps").and_then(Value::as_f64)), (Some(8.0), Some(Value::Null), Some(8.0)));
    let parts: Vec<Value> = read.get("parts").unwrap().elements().unwrap().iter().collect();
    assert_eq!(parts.len(), 7);
    let head = parts.iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(2.0)).unwrap();
    // Where its points are drawn (`orient`, `linear`) is stated by the_read_places_a_parts_points_as_the_stage_draws_them.
    let mut head = head.as_obj().unwrap().clone();
    head.remove_all(["orient", "linear"]);
    let head = &Value::object(head);
    assert_eq!(text(head), r#"{"segment":2,"index":1,"parent":1,"name":"Head","node":false,"turn":45,"tilt":22,"offset":[0,0],"swing":0,"view":{"turn":1,"tilt":0,"steps":8,"turnDegrees":45,"tiltDegrees":0},"seen":{"turnDegrees":135,"upright":true},"base":{"x":200,"y":204},"end":{"x":200,"y":172}}"#);
    let hand = parts.iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(5.0)).unwrap();
    assert_eq!((hand.get("node"), hand.get("parent").and_then(Value::as_f64)), (Some(&Value::Bool(true)), Some(3.0)));
    let leg = parts.iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(6.0)).unwrap();
    assert_eq!(leg.get("parent"), Some(&Value::Null), "a leg hangs from the root");
}

/// [`SNOUT`] with rests of its own (relative to the body they hang from): a tail raised and turned, a leg splayed.
fn rested() -> String {
    SNOUT
        .replace(r#""id":"tail","name":"Tail","parent":"body","#, r#""id":"tail","name":"Tail","parent":"body","rest":[30,20,0],"#)
        .replace(r#""id":"frontLeg","name":"Front leg","parent":"body","#, r#""id":"frontLeg","name":"Front leg","parent":"body","rest":[0,0,15],"#)
}

/// What the read says of a part's orientation and picture is what the stage draws, so the interface can work out where a point of
/// a part lands in another view (docs/engine/boxes.md, "What the interface reads"): a part's `orient` is its parent's (the figure's
/// own `orient` for a part at the root, its facing) times its own turn, tilt and rest; its handle is `base` plus its bone drawn by
/// `linear · (orient · bone).xy`, at least `LEVER` of the bone's length (along an axis across it for a bone seen end-on); and the
/// figure's `linear` draws a part's offset as the stage moves it. For a figure turned, tilted, leaning, swung, rolled, mirrored and
/// scaled.
#[test]
fn the_read_places_a_parts_points_as_the_stage_draws_them() {
    type M = [[f64; 3]; 3];
    let matrix = |value: Option<&Value>| -> M {
        let n = value.and_then(Value::numbers).expect("nine numbers");
        assert_eq!(n.len(), 9);
        [[n[0], n[1], n[2]], [n[3], n[4], n[5]], [n[6], n[7], n[8]]]
    };
    let product = |a: &M, b: &M| -> M { std::array::from_fn(|r| std::array::from_fn(|c| a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c])) };
    let apply = |m: &M, v: [f64; 3]| -> [f64; 3] { std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2]) };
    // `Ry(turn) · Rx(−tilt)`, degrees: a part's own view (docs/engine/boxes.md, "Evaluation").
    let own = |turn: f64, tilt: f64| -> M {
        let (st, ct, sa, ca) = (turn.to_radians().sin(), turn.to_radians().cos(), tilt.to_radians().sin(), tilt.to_radians().cos());
        [[ct, -st * sa, st * ca], [0.0, ca, sa], [-st, -ct * sa, ct * ca]]
    };
    let near = |a: &M, b: &M, what: &str| {
        for r in 0..3 {
            for c in 0..3 {
                assert!((a[r][c] - b[r][c]).abs() < 1e-9, "{what}: {a:?} against {b:?}");
            }
        }
    };
    let degrees = |view: &Value, key: &str| view.get(key).and_then(Value::as_f64).unwrap();
    let json = rested();
    let parsed = model(&json);
    let poses: [(f64, &[(u32, f64, f64)], f64, bool, f64); 4] = [
        (0.0, &[], 0.0, false, 1.0),
        (90.0, &[(2, 45.0, 45.0), (5, -90.0, 45.0)], 0.0, false, 1.0),
        (135.0, &[(1, 0.0, 45.0), (2, 90.0, -45.0), (4, 45.0, 0.0)], 0.7, true, 1.6),
        (-45.0, &[(3, 45.0, 0.0), (5, 0.0, 90.0)], -1.5707963267948966, false, 0.5),
    ];
    for (facing, turns, roll, mirror, scale) in poses {
        let what = format!("facing {facing}, turns {turns:?}, rolled {roll}, mirrored {mirror}, scale {scale}");
        let mut editor = Editor::new();
        let uid = editor.insert(&json, &format!(r#","facing":{facing}"#));
        for (segment, turn, tilt) in turns {
            editor.ok("setBoxPart", &format!(r#"[{{"segment":{segment},"turn":{turn},"tilt":{tilt}}}]"#));
        }
        // Every part swung away from its rest.
        let swung: Vec<f64> = angles(&editor.object(uid)).iter().zip([0.2, -0.1, 0.6, -0.4, 0.3]).map(|(angle, swing)| angle + swing).collect();
        editor.ok("updateObject", &format!(r#"[{{"angles":{}}}]"#, text(&Value::nums(&swung))));
        if mirror {
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
        }
        if scale != 1.0 {
            editor.ok("scaleSelection", &format!("[{scale}, {{}}]"));
        }
        if roll != 0.0 {
            editor.ok("rotateFigure", &format!("[{roll}]"));
        }
        let read = editor.read("getBoxPose", "[]");
        let root = matrix(read.get("orient"));
        near(&root, &own(degrees(read.get("view").unwrap(), "turnDegrees"), 0.0), &format!("{what}: the figure's own orientation is its facing"));
        let parts: Vec<Value> = read.get("parts").unwrap().elements().unwrap().iter().collect();
        let part_of = |id: u32| parts.iter().find(|p| p.get("segment").and_then(Value::as_f64) == Some(id as f64)).unwrap();
        for (position, model_part) in parsed.parts.iter().enumerate() {
            let id = position as u32 + 1;
            let (part, shape) = (part_of(id), &model_part.part);
            let orient = matrix(part.get("orient"));
            let above = model_part.parent.map_or(root, |parent| matrix(part_of(parent as u32 + 1).get("orient")));
            let view = part.get("view").unwrap();
            let carried = product(&product(&above, &own(degrees(view, "turnDegrees"), degrees(view, "tiltDegrees"))), &boxes::rotation_matrix(shape.rest));
            near(&orient, &carried, &format!("{what}: part {id}'s orientation is its parent's carrying its own view and rest"));
            let l = part.get("linear").and_then(Value::numbers).expect("four numbers");
            let drawn = |v: [f64; 3]| [l[0] * v[0] + l[1] * v[1], l[2] * v[0] + l[3] * v[1]];
            let bone: [f64; 3] = std::array::from_fn(|axis| shape.end[axis] - shape.pivot[axis]);
            let k = (l[0] * l[3] - l[1] * l[2]).abs().sqrt();
            let full = bone.iter().map(|b| b * b).sum::<f64>().sqrt() * k;
            let along = drawn(apply(&orient, bone));
            let length = along[0].hypot(along[1]);
            let direction = if length > full * 1e-9 {
                along
            } else {
                let across = [bone[1].abs(), bone[0].abs(), bone[2].abs()];
                let axis = if across[0] <= across[1] && across[0] <= across[2] { [0.0, 1.0, 0.0] } else if across[1] <= across[2] { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
                drawn(apply(&orient, axis))
            };
            let (norm, handle) = (direction[0].hypot(direction[1]), length.max(boxes::LEVER * full));
            let base = stage(&read, id, "base");
            let expected = [base[0] + direction[0] / norm * handle, base[1] + direction[1] / norm * handle];
            let end = stage(&read, id, "end");
            assert!((end[0] - expected[0]).abs() < 1e-3 && (end[1] - expected[1]).abs() < 1e-3, "{what}: part {id}'s handle at {end:?}, not {expected:?}");
        }
        // The figure's picture draws an offset as the stage moves the part by it.
        let (was, offset) = (stage(&read, 3, "base"), [3.0, -2.0]);
        let l = read.get("linear").and_then(Value::numbers).expect("four numbers");
        editor.ok("setBoxPart", &format!(r#"[{{"segment":3,"offset":{}}}]"#, text(&Value::nums(&offset))));
        let now = stage(&editor.read("getBoxPose", "[]"), 3, "base");
        let expected = [was[0] + l[0] * offset[0] + l[1] * offset[1], was[1] + l[2] * offset[0] + l[3] * offset[1]];
        assert!((now[0] - expected[0]).abs() < 1e-3 && (now[1] - expected[1]).abs() < 1e-3, "{what}: the snout moved to {now:?}, not {expected:?}");
    }
}

/// Each part's swing as the read gives it (`swing`, degrees): its stored angle less its rest direction in the view on show, 0 at rest
/// in every view, rolled and mirrored, where the stored angle holds the rest direction too (a head facing right is stored at -90).
fn read_swings(editor: &mut Editor) -> Vec<(u32, f64)> {
    let read = editor.read("getBoxPose", "[]");
    read.get("parts").unwrap().elements().unwrap().iter().map(|p| (p.get("segment").and_then(Value::as_f64).unwrap() as u32, p.get("swing").and_then(Value::as_f64).unwrap())).collect()
}

/// A part's swing reads 0 at rest whatever view, roll or mirror it is seen in, and `setBoxPart({segment, swing})` sets it: the stored
/// angle becomes its rest angle plus the swing (what hangs from the part turning with it), one entry that undoes and redoes, the read
/// giving back what was set, wrapped to a half turn either way. In a dragged gesture each call sets the swing anew and the whole
/// drag is one undo.
#[test]
fn a_parts_swing_reads_0_at_rest_in_every_view_and_is_set_as_a_swing() {
    let parsed = model(UPRIGHT);
    for (facing, roll, mirror) in [(0.0, 0.0, false), (90.0, 0.0, false), (45.0, 0.0, false), (-90.0, 0.0, false), (135.0, 1.2, false), (90.0, 0.0, true), (225.0, -0.7, true)] {
        let what = format!("facing {facing}, rolled {roll}, mirrored {mirror}");
        let mut editor = Editor::new();
        let uid = editor.insert(UPRIGHT, &format!(r#","facing":{facing}"#));
        editor.ok("setBoxPart", r#"[{"segment":2,"turn":45}]"#);
        if mirror {
            // Mirrored as the app draws a picture mirrored, then every part put back at rest in what it shows.
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
            editor.ok("resetBoxPart", r#"[{"what":"swing"}]"#);
        }
        if roll != 0.0 {
            editor.ok("rotateFigure", &format!("[{roll}]"));
        }
        for (segment, swing) in read_swings(&mut editor) {
            assert!(swing == 0.0, "{what}: part {segment} reads {swing} at rest");
        }
        let at_rest = angles(&editor.object(uid));
        assert!(at_rest[1].abs() > 0.1 || facing == 0.0, "{what}: the head's stored angle ({}) holds its rest direction", at_rest[1]);

        // The head swung 30 degrees: one entry, its stored angle 30 degrees from its rest angle, the read 30, every other part at rest.
        let before = editor.report().clone();
        assert_eq!(editor.ok("setBoxPart", r#"[{"segment":2,"swing":30}]"#), Value::Bool(true));
        editor.undo_redo(&before);
        let swung = swings(&parsed, &editor.object(uid));
        close(&[swung[1]], &[30f64.to_radians()], &format!("{what}: the head's stored angle"));
        for (segment, swing) in read_swings(&mut editor) {
            let expected = if segment == 2 { 30.0 } else { 0.0 };
            assert!((swing - expected).abs() < 1e-9, "{what}: part {segment} reads {swing}, not {expected}");
        }
        // Setting what it has changes nothing; a swing past half a turn reads the other way round.
        assert_eq!(editor.ok("setBoxPart", r#"[{"segment":2,"swing":30}]"#), Value::Bool(false), "{what}");
        editor.ok("setBoxPart", r#"[{"segment":2,"swing":200}]"#);
        let head = read_swings(&mut editor).into_iter().find(|&(segment, _)| segment == 2).unwrap().1;
        assert!((head + 160.0).abs() < 1e-9, "{what}: 200 reads {head}");

        // The right arm swung carries its hand: both turn by as much, the hand's swing with it.
        editor.ok("setBoxPart", r#"[{"segment":3,"swing":-45}]"#);
        let read: std::collections::HashMap<u32, f64> = read_swings(&mut editor).into_iter().collect();
        assert!((read[&3] + 45.0).abs() < 1e-9 && (read[&5] + 45.0).abs() < 1e-9, "{what}: the arm and its hand {read:?}");

        // Dragged: each call sets the swing anew, and the drag is one undo.
        let before = editor.report().clone();
        editor.ok("beginDrag", r#"["Swing part"]"#);
        for swing in [10.0, 25.5, -12.0] {
            editor.ok("setBoxPart", &format!(r#"[{{"segment":6,"swing":{swing}}}]"#));
        }
        editor.ok("commitDrag", "[]");
        let leg = read_swings(&mut editor).into_iter().find(|&(segment, _)| segment == 6).unwrap().1;
        assert!((leg + 12.0).abs() < 1e-9, "{what}: the leg reads {leg}");
        editor.undo_redo(&before);
    }
    // A swing that is not a finite number of degrees is refused.
    let mut editor = Editor::new();
    editor.insert(UPRIGHT, "");
    assert_eq!(editor.refused("setBoxPart", r#"[{"segment":2,"swing":"far"}]"#), "errors.boxFigures.anglesMustBeFiniteDegrees");
}

#[test]
fn the_record_a_preview_draws_is_the_figure_an_insertion_makes_and_changes_nothing() {
    let mut editor = Editor::new();
    let before = text(editor.report());
    let read = editor.read("boxFigureRecord", &format!(r#"[{{"model":{UPRIGHT},"name":"Preview","facing":90,"steps":16}}]"#));
    assert_eq!(text(editor.report()), before, "a read changes nothing");
    let figure = read.get("figure").unwrap();
    let object = read.get("object").unwrap();
    assert_eq!(figure.get("name").and_then(Value::as_str), Some("Preview"));
    assert_eq!(text(figure.path(&["_styk", "box"]).unwrap()), r#"{"version":1,"unit":4,"steps":8,"texture":{"w":64,"h":64}}"#);
    let asset = figure.get("image_assets").and_then(|a| a.item(0));
    assert!(asset.as_ref().and_then(|a| a.get("data_url")).is_none_or(|url| !url.truthy()), "no picture was given");
    assert_eq!(text(object.get("_stykBox").unwrap()), r#"{"facing":90,"steps":16}"#);
    // What an insertion of the same options stores: the same definition and the same pose, there at its place.
    let uid = editor.insert(UPRIGHT, r#","name":"Preview","facing":90,"steps":16"#);
    let inserted = editor.object(uid);
    assert_eq!(angles(&inserted), angles(object), "every part at rest in the same view");
    assert_eq!(text(inserted.get("_stykBox").unwrap()), text(object.get("_stykBox").unwrap()));
    let stored = editor.definition(inserted.get("figure_type_id").and_then(Value::as_f64).unwrap());
    assert_eq!(text(stored.get("segments").unwrap()), text(figure.get("segments").unwrap()), "the same parts");
    assert_eq!(editor.refused("insertBoxFigure", &format!(r#"[{{"model":{UPRIGHT}}}]"#)), "errors.boxFigures.thePictureIsNotAPngOfTheShapesSize", "an insertion needs its picture");
}

// ------------------------------------------------------------------ every other command

#[test]
fn box_figures_refuse_what_would_change_their_joints_and_combining() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, "");
    let shape = "errors.boxFigures.aBoxFiguresJointsComeFromItsShape";
    editor.joint = 2.0;
    for (method, args) in [
        ("addSegment", r#"[{}]"#),
        ("deleteSegment", "[]"),
        ("splitSegment", "[]"),
        ("duplicateSegment", "[]"),
        ("mirrorSegment", "[]"),
        ("setOrigin", "[3]"),
        ("disconnectSegment", "[]"),
        ("convertSegment", r#"["curve"]"#),
    ] {
        let before = text(editor.report());
        assert_eq!(editor.refused(method, args), shape, "{method}");
        assert_eq!(text(editor.report()), before, "{method} changed nothing");
    }
    editor.ok("selectBranch", &format!("[{uid}, 2]"));
    assert_eq!(editor.refused("copySelection", "[{}]"), "errors.boxFigures.copyTheWholeBoxFigure", "a branch of it");
    editor.ok("select", &format!("[{uid}, -1]"));
}

#[test]
fn a_box_figure_is_not_combined_with_the_figures_joined_to_it() {
    // Combining reads the stored keyframes: the shared box document stores its figures there, the plain figure joined to the hand.
    let joined = r#""join":{"target_object_slot":0,"target_unique_id":1,"target_handle_id":5}"#;
    let document = box_support::document(box_support::BLANK_PNG);
    let plain = format!(r#""unique_id":{},"figure_type_id":{}"#, box_support::PLAIN, box_support::PLAIN_FIGURE);
    let at = document.find(&plain).unwrap();
    let end = at + document[at..].find(r#""join":null"#).unwrap();
    let tree = parse(&format!("{}{joined}{}", &document[..end], &document[end + r#""join":null"#.len()..]));
    let state = r#"{"tick":0,"frameIndex":0,"selectedUid":2,"selectedUids":[2],"selectedJoint":-1,"nextUid":10}"#;
    let mut editor = Editor { session: Session::start(tree, state).unwrap(), tick: 0.0, uid: Some(box_support::PLAIN), uids: vec![box_support::PLAIN], joint: -1.0, active: String::new(), last: String::new(), metadata: String::new() };
    let before = text(editor.report());
    assert_eq!(editor.refused("combineJoinedFigure", &format!("[{}]", box_support::BOXED)), "errors.boxFigures.boxFiguresCannotBeCombined");
    assert_eq!(text(editor.report()), before);
}

/// The frame the stage draws while editing orders a held figure as playback and export do (`eval::apply_box_holds`): just behind
/// its holder when the hand is turned away from the viewer, just in front when turned toward it.
#[test]
fn the_frame_on_show_draws_a_held_figure_behind_its_holder_turned_away() {
    let joined = r#""join":{"target_object_slot":0,"target_unique_id":1,"target_handle_id":5}"#;
    let document = box_support::document(box_support::BLANK_PNG);
    let plain = format!(r#""unique_id":{},"figure_type_id":{}"#, box_support::PLAIN, box_support::PLAIN_FIGURE);
    let at = document.find(&plain).unwrap();
    let end = at + document[at..].find(r#""join":null"#).unwrap();
    let tree = parse(&format!("{}{joined}{}", &document[..end], &document[end + r#""join":null"#.len()..]));
    let state = format!(r#"{{"tick":0,"frameIndex":0,"selectedUid":{boxed},"selectedUids":[{boxed}],"selectedJoint":-1,"nextUid":10}}"#, boxed = box_support::BOXED);
    let mut editor = Editor { session: Session::start(tree, &state).unwrap(), tick: 0.0, uid: Some(box_support::BOXED), uids: vec![box_support::BOXED], joint: -1.0, active: String::new(), last: String::new(), metadata: String::new() };
    let mut held_first = Vec::new();
    for facing in [90, 270] {
        editor.ok("setBoxFacing", &format!(r#"[{{"facing":{facing}}}]"#));
        let view = editor.view();
        let shown = editor.session.show(&view, false).unwrap();
        let slot = |uid: u32| shown.frame.objects.iter().position(|o| o.uid == uid).unwrap() as u32;
        let position = |uid: u32| shown.frame.draw_order.iter().position(|&s| s == slot(uid)).unwrap();
        held_first.push(position(box_support::PLAIN) < position(box_support::BOXED));
    }
    assert_eq!(held_first.iter().filter(|&&first| first).count(), 1, "behind its holder in one view and in front in the other: {held_first:?}");
}

#[test]
fn a_box_figure_is_copied_pasted_duplicated_stacked_scaled_and_deleted_as_any_figure() {
    let parsed = model(UPRIGHT);
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":-90"#);
    editor.ok("setBoxPart", r#"[{"segment":2,"turn":45}]"#);
    let original = editor.object(uid);
    let swung = swings(&parsed, &original);
    for (method, args) in [("copySelection", "[{}]"), ("pasteSelection", "[{}]"), ("duplicateSelection", "[{}]")] {
        editor.ok(method, args);
    }
    let copy = editor.object(editor.uid.unwrap());
    assert_ne!(copy.get("unique_id"), original.get("unique_id"));
    assert_eq!(text(copy.get("_stykBox").unwrap()), text(original.get("_stykBox").unwrap()), "a copy keeps its pose");
    for (method, args) in [("scaleSelection", "[2, {}]"), ("updateObject", r#"[{"field28":128}]"#), ("rotateFigure", "[0.5]")] {
        let before = editor.report().clone();
        editor.ok(method, args);
        editor.undo_redo(&before);
    }
    // Brought to the front (a layer of its own above the others), it keeps its pose: its views, and the roll the rotation gave it.
    let rolled = Pose { roll: 0.5f64.to_degrees(), ..pose(&original) };
    editor.ok("bringToFront", "[]");
    assert_eq!(pose(&editor.object(editor.uid.unwrap())), rolled);
    let scaled = editor.object(editor.uid.unwrap());
    assert_eq!(scaled.get("scale").and_then(Value::as_f64), Some(2.0));
    assert_eq!(pose(&scaled), rolled, "scaled, it keeps its views");
    let rest = parsed.rest_angles(Some(&pose(&scaled)), UNIT * 2.0, false);
    assert_eq!(angles(&scaled).len(), rest.len());
    close(&swings(&parsed, &original), &swung, "the original is untouched");
    let before = editor.report().clone();
    editor.ok("deleteSelection", "[]");
    editor.undo_redo(&before);
}

#[test]
fn a_box_figure_leaves_and_reenters_as_a_figure_file_and_a_clipboard_from_another_document() {
    let mut editor = Editor::new();
    let uid = editor.insert(SNOUT, r#","facing":45"#);
    editor.ok("setBoxPart", r#"[{"segment":3,"tilt":45}]"#);
    let original = editor.object(uid);
    // The figure file (a library save): the figure with its pose, as a document of its own.
    let file = parse(&editor.session.query("figureDocument", &format!(r#"{{"figureUid":{uid}}}"#), &editor.view()).unwrap());
    let figure = file.get("figure_types").unwrap().item(0).unwrap();
    assert!(figure.path(&["_styk", "box"]).is_some(), "the figure file keeps the box figure");
    let object = file.get("keyframes").unwrap().item(0).unwrap().get("objects").unwrap().item(0).unwrap();
    assert_eq!(text(object.get("_stykBox").unwrap()), text(original.get("_stykBox").unwrap()));
    // Loaded back (a library load), into another document.
    let mut other = Editor::new();
    let result = other.ok("importFigure", &format!(r#"[{}, {{}}]"#, text(&file)));
    assert_eq!(text(result.get("_stykBox").unwrap()), text(original.get("_stykBox").unwrap()));
    assert_eq!(angles(&result), angles(&original), "the same pose");

    // The clipboard between two documents: copied in one, handed to the other, pasted.
    editor.ok("select", &format!("[{uid}, -1]"));
    let copied = editor.call("copySelection", "[{}]");
    let clipboard = copied.get("clipboard").and_then(|c| c.get("data")).cloned().or_else(|| parse(&editor.session.query("clipboard", r#"["figures"]"#, &editor.view()).unwrap()).get("v").cloned()).expect("the copy's clipboard");
    let handed = other.call("@setClipboard", &format!(r#"["figures", {}, true]"#, text(&clipboard)));
    assert_eq!(handed.get("status").and_then(Value::as_str), Some("ok"), "{}", text(&handed));
    other.ok("pasteSelection", "[{}]");
    let pasted = other.object(other.uid.unwrap());
    assert_eq!(text(pasted.get("_stykBox").unwrap()), text(original.get("_stykBox").unwrap()));
    let pasted_figure = other.definition(pasted.get("figure_type_id").and_then(Value::as_f64).unwrap());
    assert_eq!(text(pasted_figure.path(&["_styk", "box"]).unwrap()), text(editor.definition(original.get("figure_type_id").and_then(Value::as_f64).unwrap()).path(&["_styk", "box"]).unwrap()));
}

#[test]
fn a_pivot_file_cannot_keep_a_box_figure_and_says_so() {
    use styk_edit::export::{FigureRequest, Format, Hold, Request, export_document};
    let mut editor = Editor::new();
    editor.insert(UPRIGHT, "");
    let tree = editor.report().clone();
    let export = |format: Format| {
        let mut loader = styk_eval::load::Loader::new();
        let document = loader.document(&tree, "").unwrap();
        let prepared = Arc::new(styk_eval::eval::Prepared::new(Arc::new(document)));
        let request = Request { format, name: Some("Test".into()), figure: FigureRequest { figure_type_id: Some(1.0), figure_uid: Some(1.0), figure_uids: Vec::new(), tick: 0.0 } };
        export_document(&tree, &loader, &prepared, &request, &Hold { cancel: &|| false }).map(|_| ()).map_err(|error| error.to_string())
    };
    assert_eq!(export(Format::Piv), Err("errors.documentExportWorker.pivotCannotKeepBoxFigures".into()));
    assert_eq!(export(Format::Stk), Ok(()), "the stick figure beside it still saves as a Pivot figure");
    assert_eq!(export(Format::Stkz), Ok(()), "a figure file keeps it");
}

#[test]
fn a_tweened_pose_takes_the_views_its_angles_were_tweened_in() {
    let parsed = model(SNOUT);
    let mut editor = Editor::new();
    let uid = editor.insert(SNOUT, "");
    // Keys at 0 (facing 0) and 8 (facing 90), and a key at 4 turned on its own to 45.
    editor.tick = 8.0;
    editor.ok("sheetInsertKey", r#"[["layer-1"], 8, {"blank":false}]"#);
    editor.ok("setBoxFacing", r#"[{"facing":90}]"#);
    editor.tick = 4.0;
    editor.ok("sheetInsertKey", r#"[["layer-1"], 4, {"blank":false}]"#);
    editor.ok("setBoxFacing", r#"[{"facing":45}]"#);
    editor.ok("beginTween", "[]");
    editor.ok("updateTween", r#"[0.5, "breakdown"]"#);
    editor.ok("commitDrag", "[]");
    let tweened = editor.object(uid);
    assert_eq!(pose(&tweened).facing, 0.0, "the breakdown holds the earlier key's view, as the evaluation does between keys");
    let swung = swings(&parsed, &tweened);
    close(&swung, &vec![0.0; swung.len()], "both keys rest, so the breakdown rests in the view it shows");
}

#[test]
fn a_box_figure_moves_to_another_layer_and_into_a_movieclip_with_its_pose() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":90"#);
    editor.ok("setBoxPart", r#"[{"segment":2,"turn":45}]"#);
    let pose_before = pose(&editor.object(uid));
    let layer = editor.ok("createLayer", r#"["Back", {}]"#);
    let id = layer.get("id").and_then(Value::as_str).unwrap().to_string();
    editor.ok("select", &format!("[{uid}, -1]"));
    let before = editor.report().clone();
    editor.ok("assignFiguresToLayer", &format!(r#"[[{uid}], "{id}"]"#));
    editor.undo_redo(&before);
    assert_eq!(editor.report().path(&["_styk", "layers", "assignments", &uid.to_string()]).and_then(Value::as_str), Some(id.as_str()));
    assert_eq!(pose(&editor.object(uid)), pose_before, "on another layer it keeps its pose");
    // A movieclip made of it holds the box figure and its pose.
    editor.ok("select", &format!("[{uid}, -1]"));
    let clip = editor.ok("createMovieclip", "[{}]");
    let document = clip.path(&["_styk", "movieclip", "document"]).cloned().or_else(|| {
        let type_id = clip.get("figure_type_id").and_then(Value::as_f64)?;
        editor.definition(type_id).path(&["_styk", "movieclip", "document"]).cloned()
    });
    let document = document.expect("the movieclip's document");
    let inner = document.get("figure_types").unwrap().elements().unwrap().iter().find(|f| f.path(&["_styk", "box"]).is_some()).expect("the box figure in the clip");
    assert_eq!(inner.path(&["_styk", "box", "unit"]).and_then(Value::as_f64), Some(UNIT));
    let text_of = text(&document);
    assert!(text_of.contains(r#""_stykBox":{"facing":90,"parts":{"2":{"turn":45}}}"#), "the clip keeps the pose");
}

/// An item made for the test: one thin slab whose bone runs up and across its picture, marked an item that inherits.
const ITEM: &str = r#"{"version":1,"name":"Test item","texture":{"w":32,"h":16},"steps":8,"item":true,"inherit":true,"parts":[
 {"id":"blade","name":"Blade","pivot":[0,0,0],"end":[8,8,0],"cubes":[{"origin":[0,0,-0.5],"size":[8,8,1],"uv":[0,0]}]}]}"#;

#[test]
fn an_item_held_in_a_hand_keeps_its_swing_when_the_hand_or_the_item_turns() {
    let mut editor = Editor::new();
    let holder = editor.insert(UPRIGHT, "");
    let item = editor.insert(ITEM, "");
    // The item in the right hand (segment 5).
    editor.ok("joinFigure", &format!("[{holder}, 5]"));
    // Its swing as drawn: its stored angle less its rest angle under the orientation the hand gives it (the engine's functions).
    let swing = |editor: &mut Editor| {
        let tree = editor.report().clone();
        let document = styk_eval::load::Loader::new().document(&tree, "").unwrap();
        let (hand, sword) = (editor.object(holder), editor.object(item));
        let figure = |object: &Value| document.figure(object.get("figure_type_id").and_then(Value::as_f64).unwrap() as u32).unwrap().clone();
        let (holding, held) = (figure(&hand), figure(&sword));
        let index = holding.segments.iter().position(|s| s.id == 5).unwrap();
        let orientation = boxes::locate(&holding, Some(&pose(&hand)), None, index).unwrap().orientation;
        let mut rest = vec![0.0; held.segments.len()];
        boxes::rest_angles_held(&held, Some(&pose(&sword)), Some(&orientation), UNIT, false, &mut rest);
        angles(&sword)[0] - rest[0]
    };
    let at_rest = swing(&mut editor);
    let stored = angles(&editor.object(item))[0];
    editor.ok("updateObject", &format!(r#"[{{"angles":[{}]}}]"#, stored + 0.3 - at_rest));
    close(&[swing(&mut editor)], &[0.3], "the swing set");
    // The arm turns and tilts: the item it holds keeps its swing, in the same entry.
    editor.ok("select", &format!("[{holder}, -1]"));
    for args in [r#"{"segment":3,"turn":45}"#, r#"{"segment":3,"tilt":45}"#, r#"{"segment":1,"turn":-90}"#] {
        let before = editor.report().clone();
        editor.ok("setBoxPart", &format!("[{args}]"));
        editor.undo_redo(&before);
        close(&[swing(&mut editor)], &[0.3], &format!("after the holder's {args}"));
    }
    editor.ok("setBoxFacing", r#"[{"facing":135}]"#);
    close(&[swing(&mut editor)], &[0.3], "after the holder's facing");
    // The item turns in the hand: its own swing, under what the hand gives it, is kept too.
    editor.ok("select", &format!("[{item}, -1]"));
    editor.ok("setBoxFacing", r#"[{"facing":90}]"#);
    close(&[swing(&mut editor)], &[0.3], "after the item's own facing");
}

// ------------------------------------------------------------------ inverse kinematics

/// A long animal whose legs hang from its body (the body's pivot at the model's origin), made for the test.
const ANIMAL: &str = r#"{"version":1,"name":"Animal","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","name":"Body","pivot":[0,0,0],"end":[0,0,8],"cubes":[{"origin":[-4,6,-8],"size":[8,6,16],"uv":[0,32]}]},
 {"id":"head","name":"Head","parent":"body","pivot":[0,10,8],"end":[0,10,14],"cubes":[{"origin":[-3,7,8],"size":[6,6,6],"uv":[0,0]}]},
 {"id":"frontLeg","name":"Front leg","parent":"body","pivot":[-3,6,6],"end":[-3,0,6],"cubes":[{"origin":[-5,0,4],"size":[4,6,4],"uv":[0,16]}]},
 {"id":"backLeg","name":"Back leg","parent":"body","pivot":[-3,6,-6],"end":[-3,0,-6],"cubes":[{"origin":[-5,0,-8],"size":[4,6,4],"uv":[32,16]}]}]}"#;

/// A figure whose leg has a thigh and a shin, hanging from the root.
const STRIDER: &str = r#"{"version":1,"name":"Strider","texture":{"w":64,"h":64},"steps":8,"parts":[
 {"id":"body","name":"Body","pivot":[0,14,0],"end":[0,24,0],"cubes":[{"origin":[-4,14,-2],"size":[8,10,4],"uv":[16,16]}]},
 {"id":"thigh","name":"Thigh","pivot":[-2,14,0],"end":[-2,7,0],"cubes":[{"origin":[-4,7,-2],"size":[4,7,4],"uv":[0,16]}]},
 {"id":"shin","name":"Shin","parent":"thigh","pivot":[-2,7,0],"end":[-2,0,0],"cubes":[{"origin":[-4,0,-2],"size":[4,7,4],"uv":[0,32]}]}]}"#;

/// UPRIGHT's legs: segment ids (their joints are the ids less one).
const RIGHT_LEG: u32 = 6;
const LEFT_LEG: u32 = 7;

/// Switches IK on for the joint of segment `id` of figure `uid`.
fn pin_joint(editor: &mut Editor, uid: u32, id: u32) {
    editor.ok("select", &format!("[{uid}, {}]", id - 1));
    editor.ok("setNodeIK", r#"[{"enabled":true}]"#);
}

/// The pin of the controller ending at segment `id` of figure `uid`.
fn pin_of(editor: &mut Editor, uid: u32, id: u32) -> [f64; 2] {
    let target = editor.object(uid).path(&["_stykIK", &id.to_string(), "target"]).cloned().expect("a controller");
    [target.get("x").and_then(Value::as_f64).unwrap(), target.get("y").and_then(Value::as_f64).unwrap()]
}

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-3
}

/// The part that is segment `id` points straight from its base at `pin`, its handle on the pin when it reaches that far.
fn points_at(read: &Value, id: u32, pin: [f64; 2]) -> bool {
    let (base, end) = (stage(read, id, "base"), stage(read, id, "end"));
    let (length, reach) = ((end[0] - base[0]).hypot(end[1] - base[1]), (pin[0] - base[0]).hypot(pin[1] - base[1]));
    reach < 1e-6 || near(end, [base[0] + (pin[0] - base[0]) / reach * length, base[1] + (pin[1] - base[1]) / reach * length])
}

/// Every part's base and handle where `was` has them.
fn unmoved(was: &Value, now: &Value, ids: std::ops::RangeInclusive<u32>, what: &str) {
    for id in ids {
        for key in ["base", "end"] {
            assert!(near(stage(was, id, key), stage(now, id, key)), "{what}: part {id}'s {key} moved from {:?} to {:?}", stage(was, id, key), stage(now, id, key));
        }
    }
}

/// IK switched on for a foot or a hand of a box figure pins it where it is drawn, and nothing moves, in every view; switched off,
/// the limb stays as drawn. A leg or an arm drives itself alone by default (a part above it that carries other parts, the body,
/// is not taken along); a hand at the end of an arm takes the arm; a thigh and a shin go together. The inspector is told that a
/// rigid part does not stretch and that a chain of one part has no bend to choose. Each switch is one undo.
#[test]
fn ik_switched_on_for_a_part_pins_it_where_it_is_drawn() {
    for (facing, roll, mirror) in [(0.0, 0.0, false), (90.0, 0.0, false), (135.0, 0.5, true), (270.0, -0.3, false)] {
        let what = format!("facing {facing}, rolled {roll}, mirrored {mirror}");
        let mut editor = Editor::new();
        let uid = editor.insert(UPRIGHT, &format!(r#","facing":{facing}"#));
        editor.ok("updateObject", r#"[{"angles":[-1.5707963267948966,-1.5707963267948966,1.9,1.3,1.5707963267948966,1.9,1.2]}]"#);
        if mirror {
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
        }
        if roll != 0.0 {
            editor.ok("rotateFigure", &format!("[{roll}]"));
        }
        for (id, chain) in [(RIGHT_LEG, 1.0), (LEFT_LEG, 1.0), (3, 1.0), (5, 2.0)] {
            editor.ok("select", &format!("[{uid}, {}]", id - 1));
            let settings = editor.read("getIKSettings", "[]");
            assert_eq!(settings.get("chainLength").and_then(Value::as_f64), Some(chain), "{what}: the chain part {id} drives by default");
            assert_eq!(settings.get("canStretch"), Some(&Value::Bool(false)), "{what}: a part does not stretch");
            assert_eq!(settings.get("canBend"), Some(&Value::Bool(chain > 1.0)), "{what}: a bend to choose only for a chain of parts");
            let (was, before) = (editor.read("getBoxPose", "[]"), editor.report().clone());
            editor.ok("setNodeIK", r#"[{"enabled":true}]"#);
            editor.undo_redo(&before);
            let now = editor.read("getBoxPose", "[]");
            unmoved(&was, &now, 1..=7, &format!("{what}, IK on for part {id}"));
            assert!(near(pin_of(&mut editor, uid, id), stage(&was, id, "end")), "{what}: part {id} is pinned where it is drawn");
            editor.ok("setNodeIK", r#"[{"enabled":false}]"#);
            unmoved(&was, &editor.read("getBoxPose", "[]"), 1..=7, &format!("{what}, IK off for part {id}"));
        }
    }
    // An animal's leg hangs from its body: it drives itself alone. A shin takes its thigh, and has a bend to choose.
    for (model, parts, id, chain, bend) in [(ANIMAL, 4, 3, 1.0, false), (ANIMAL, 4, 4, 1.0, false), (STRIDER, 3, 3, 2.0, true)] {
        let mut editor = Editor::new();
        let uid = editor.insert(model, r#","facing":45"#);
        editor.ok("select", &format!("[{uid}, {}]", id - 1));
        let settings = editor.read("getIKSettings", "[]");
        assert_eq!(settings.get("chainLength").and_then(Value::as_f64), Some(chain), "part {id} of a model drives {chain} parts");
        assert_eq!(settings.get("canBend"), Some(&Value::Bool(bend)));
        let was = editor.read("getBoxPose", "[]");
        editor.ok("setNodeIK", r#"[{"enabled":true}]"#);
        unmoved(&was, &editor.read("getBoxPose", "[]"), 1..=parts, "IK on");
    }
}

/// A stretch, or a side to bend to for a chain of one part, cannot mean anything for a rigid part: both are refused and change
/// nothing. A chain of a thigh and a shin takes a side.
#[test]
fn a_rigid_part_refuses_a_stretch_and_a_bend_it_cannot_have() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, "");
    pin_joint(&mut editor, uid, RIGHT_LEG);
    let before = text(editor.report());
    assert_eq!(editor.refused("setNodeIK", r#"[{"allowStretch":true}]"#), "errors.boxFigures.aPartCannotStretch");
    assert_eq!(editor.refused("setNodeIK", r#"[{"bendDirection":1}]"#), "errors.boxFigures.aSinglePartHasNoBend");
    assert_eq!(text(editor.report()), before, "a refusal changes nothing");
    editor.ok("setNodeIK", r#"[{"bendDirection":0,"allowStretch":false}]"#);

    let mut editor = Editor::new();
    let uid = editor.insert(STRIDER, "");
    pin_joint(&mut editor, uid, 3);
    assert_eq!(editor.refused("setNodeIK", r#"[{"allowStretch":true}]"#), "errors.boxFigures.aPartCannotStretch");
    let was = editor.read("getBoxPose", "[]");
    editor.ok("setNodeIK", r#"[{"bendDirection":-1}]"#);
    assert!(near(stage(&editor.read("getBoxPose", "[]"), 3, "end"), stage(&was, 3, "end")), "the foot stays on its pin with a side chosen");
}

/// With its feet pinned, a box figure moved by its origin, rolled, turned to another view or leaned keeps each foot on its pin, the
/// leg swinging about its hip and sliding along itself; past its Reach the leg points at its pin. Each edit is one undo.
#[test]
fn pinned_feet_stay_put_while_the_figure_moves_rolls_and_turns() {
    // Standing between its feet, and at its hips as the rigs make every figure.
    let hips = box_support::lowered(UPRIGHT, 12.0);
    for (model, mirror) in [(UPRIGHT, false), (UPRIGHT, true), (hips.as_str(), false)] {
        let mut editor = Editor::new();
        let uid = editor.insert(model, r#","facing":45"#);
        if mirror {
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
        }
        pin_joint(&mut editor, uid, RIGHT_LEG);
        pin_joint(&mut editor, uid, LEFT_LEG);
        let pins = [(RIGHT_LEG, pin_of(&mut editor, uid, RIGHT_LEG)), (LEFT_LEG, pin_of(&mut editor, uid, LEFT_LEG))];
        editor.ok("select", &format!("[{uid}, -1]"));
        for (method, args) in [
            ("moveSelection", "[30, -4, {}]"),
            ("moveSelection", "[-50, 6, {}]"),
            ("rotateFigure", "[0.35]"),
            ("setBoxFacing", r#"[{"facing":90}]"#),
            ("stepBoxTurn", r#"[{"turn":1}]"#),
            ("setBoxPart", r#"[{"segment":1,"tilt":45}]"#),
        ] {
            let before = editor.report().clone();
            editor.ok(method, args);
            editor.undo_redo(&before);
            let now = editor.read("getBoxPose", "[]");
            for (id, pin) in pins {
                assert!(points_at(&now, id, pin), "mirrored {mirror}, after {method}({args}): leg {id} misses its pin {pin:?}");
                assert_eq!(pin_of(&mut editor, uid, id), pin, "{method} keeps the pin where it is");
            }
        }
    }
    // An animal's legs hang from its body: its body swung keeps them on their pins.
    let mut editor = Editor::new();
    let uid = editor.insert(ANIMAL, r#","facing":90"#);
    pin_joint(&mut editor, uid, 3);
    pin_joint(&mut editor, uid, 4);
    let pins = [(3, pin_of(&mut editor, uid, 3)), (4, pin_of(&mut editor, uid, 4))];
    let body = stage(&editor.read("getBoxPose", "[]"), 1, "base");
    editor.ok("select", &format!("[{uid}, 0]"));
    editor.ok("rotateJoint", "[0.2, {}]");
    let now = editor.read("getBoxPose", "[]");
    assert!(near(stage(&now, 1, "base"), body), "the body turns about its own base");
    for (id, pin) in pins {
        assert!(points_at(&now, id, pin), "the animal's body swung: leg {id} misses its pin");
    }
}

/// A pinned foot's handle dragged moves its pin and the leg follows; with IK on but not pinned, a part's handle dragged swings it
/// to point at the pointer exactly as without IK (a chain of one rigid part has nothing else to solve). Each drag is one undo.
#[test]
fn dragging_a_part_with_ik_moves_its_pin_or_swings_it() {
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":135"#);
    pin_joint(&mut editor, uid, RIGHT_LEG);
    let base = stage(&editor.read("getBoxPose", "[]"), RIGHT_LEG, "base");
    let before = editor.report().clone();
    editor.ok("beginDrag", r#"["Pose"]"#);
    for (dx, dy) in [(10.0, 30.0), (25.0, 38.0), (40.0, 20.0)] {
        editor.ok("poseJoint", &format!("[{}, {}, {{}}]", base[0] + dx, base[1] + dy));
    }
    editor.ok("commitDrag", "[]");
    editor.undo_redo(&before);
    let pin = [base[0] + 40.0, base[1] + 20.0];
    assert_eq!(pin_of(&mut editor, uid, RIGHT_LEG), pin, "the pin moved to the pointer");
    assert!(near(stage(&editor.read("getBoxPose", "[]"), RIGHT_LEG, "end"), pin), "the leg follows its pin, its end on it");

    // Dragged straight up by a third of a leg, the foot goes up with the pointer: the leg slides up into the body.
    let up = [pin[0], pin[1] - 4.0 * UNIT];
    let before = editor.report().clone();
    editor.ok("beginDrag", r#"["Pose"]"#);
    editor.ok("poseJoint", &format!("[{}, {}, {{}}]", up[0], up[1]));
    editor.ok("commitDrag", "[]");
    editor.undo_redo(&before);
    let now = editor.read("getBoxPose", "[]");
    assert!(near(stage(&now, RIGHT_LEG, "end"), up), "a pinned foot dragged up is under the pointer: {:?}", stage(&now, RIGHT_LEG, "end"));
    assert_eq!(pose(&editor.object(uid)).part(RIGHT_LEG).offset, [0.0; 2], "the slide is the solver's: the stored offset is untouched");

    // Unpinned: the leg stays where it was drawn (its slide kept as its offset), and its handle dragged swings it about its base as
    // it swings without IK.
    editor.ok("setNodeIK", r#"[{"pinned":false}]"#);
    assert!(near(stage(&editor.read("getBoxPose", "[]"), RIGHT_LEG, "end"), up), "released, the foot stays where it was");
    let mut plain = Editor::new();
    let other = plain.insert(UPRIGHT, r#","facing":135"#);
    for (editor, uid) in [(&mut editor, uid), (&mut plain, other)] {
        let base = stage(&editor.read("getBoxPose", "[]"), RIGHT_LEG, "base");
        editor.ok("select", &format!("[{uid}, {}]", RIGHT_LEG - 1));
        editor.ok("beginDrag", r#"["Pose"]"#);
        editor.ok("poseJoint", &format!("[{}, {}, {{}}]", base[0] - 20.0, base[1] + 35.0));
        editor.ok("commitDrag", "[]");
    }
    let (with, without) = (angles(&editor.object(uid))[RIGHT_LEG as usize - 1], angles(&plain.object(other))[RIGHT_LEG as usize - 1]);
    assert!((with - without).abs() < 1e-9 && (with - 35f64.atan2(-20.0)).abs() < 1e-9, "IK off a pin swings the leg as a drag does ({with}, {without})");
    assert_eq!(editor.object(uid).path(&["_stykIK", &RIGHT_LEG.to_string(), "pinned"]), Some(&Value::Bool(false)), "the controller stays unpinned");
}

/// The Reach of a pinned limb, as `getIKSettings` gives it (default `DEFAULT_REACH`).
fn reach_of(editor: &mut Editor) -> Option<f64> {
    editor.read("getIKSettings", "[]").get("reach").and_then(Value::as_f64)
}

/// The share of a part's length its leg slides out by when nobody chose.
const DEFAULT_REACH: f64 = 0.25;

/// A character standing at its hips with both feet pinned, its hips moved down by half a leg and up within the legs' Reach (each
/// move one undo): both feet are exactly on their pins at every step, the legs sliding up into the body and back out, and the
/// stored offsets stay the person's (the slide is the solver's). Then IK switched off for one leg and the other's pin released
/// (each one undo) move nothing: each leg takes its slide into its offset. Moved afterwards, the legs go with the body.
#[test]
fn pinned_feet_stay_on_their_pins_as_the_hips_go_down_and_up_and_letting_go_moves_nothing() {
    let hips = box_support::lowered(UPRIGHT, 12.0);
    let leg = 12.0 * UNIT;
    for (facing, mirror, roll) in [(90.0, false, 0.0), (45.0, true, 0.0), (0.0, false, 0.4)] {
        let what = format!("facing {facing}, mirrored {mirror}, rolled {roll}");
        let mut editor = Editor::new();
        let uid = editor.insert(&hips, &format!(r#","facing":{facing}"#));
        if mirror {
            editor.ok("updateObject", r#"[{"image_text_flags":1}]"#);
        }
        if roll != 0.0 {
            editor.ok("rotateFigure", &format!("[{roll}]"));
        }
        pin_joint(&mut editor, uid, RIGHT_LEG);
        assert_eq!(reach_of(&mut editor), Some(DEFAULT_REACH), "{what}: a leg's Reach is the default");
        pin_joint(&mut editor, uid, LEFT_LEG);
        let pins = [(RIGHT_LEG, pin_of(&mut editor, uid, RIGHT_LEG)), (LEFT_LEG, pin_of(&mut editor, uid, LEFT_LEG))];
        editor.ok("select", &format!("[{uid}, -1]"));
        for (step, dy) in [("down by half a leg", leg / 2.0), ("up past standing", -leg * 0.7), ("down again", leg * 0.7)] {
            let before = editor.report().clone();
            editor.ok("moveSelection", &format!("[0, {dy}, {{}}]"));
            editor.undo_redo(&before);
            let now = editor.read("getBoxPose", "[]");
            for (id, pin) in pins {
                assert!(near(stage(&now, id, "end"), pin), "{what}, {step}: leg {id}'s foot at {:?}, not on its pin {pin:?}", stage(&now, id, "end"));
                assert_eq!(pose(&editor.object(uid)).part(id).offset, [0.0; 2], "{what}, {step}: leg {id}'s stored offset stays the person's");
            }
        }
        // Crouched: IK off for the right leg, the left's pin released. Nothing moves, and each leg's slide is now its offset.
        let crouched = editor.read("getBoxPose", "[]");
        for (id, patch) in [(RIGHT_LEG, r#"[{"enabled":false}]"#), (LEFT_LEG, r#"[{"pinned":false}]"#)] {
            editor.ok("select", &format!("[{uid}, {}]", id - 1));
            let before = editor.report().clone();
            editor.ok("setNodeIK", patch);
            editor.undo_redo(&before);
            unmoved(&crouched, &editor.read("getBoxPose", "[]"), 1..=7, &format!("{what}, setNodeIK({patch}) on leg {id}"));
            assert_ne!(pose(&editor.object(uid)).part(id).offset, [0.0; 2], "{what}: leg {id}'s slide is kept in its offset");
        }
        editor.ok("select", &format!("[{uid}, -1]"));
        editor.ok("moveSelection", "[10, -5, {}]");
        let moved = editor.read("getBoxPose", "[]");
        for id in 1..=7 {
            for key in ["base", "end"] {
                let (a, b) = (stage(&crouched, id, key), stage(&moved, id, key));
                assert!(near(b, [a[0] + 10.0, a[1] - 5.0]), "{what}: let go of, part {id}'s {key} moves with the figure");
            }
        }
    }
}

/// A part's Reach is set with one undo and lets its leg further out onto its pin; a value that is not a share from 0 to 1, or a
/// Reach for a stick figure's limb, is refused and changes nothing, and a stick figure's settings have none.
#[test]
fn reach_is_set_for_a_part_and_refused_where_it_cannot_apply() {
    let hips = box_support::lowered(UPRIGHT, 12.0);
    let leg = 12.0 * UNIT;
    let mut editor = Editor::new();
    let uid = editor.insert(&hips, r#","facing":90"#);
    pin_joint(&mut editor, uid, RIGHT_LEG);
    let pin = pin_of(&mut editor, uid, RIGHT_LEG);
    // Raised by four tenths of a leg, past the default Reach: the leg points at its pin and stops short.
    editor.ok("select", &format!("[{uid}, -1]"));
    editor.ok("moveSelection", &format!("[0, {}, {{}}]", -leg * 0.4));
    let short = editor.read("getBoxPose", "[]");
    assert!(!near(stage(&short, RIGHT_LEG, "end"), pin) && points_at(&short, RIGHT_LEG, pin), "past its Reach the leg stops short, pointing at its pin");
    editor.ok("select", &format!("[{uid}, {}]", RIGHT_LEG - 1));
    let before = editor.report().clone();
    editor.ok("setNodeIK", r#"[{"reach":0.5}]"#);
    editor.undo_redo(&before);
    assert_eq!(reach_of(&mut editor), Some(0.5));
    assert!(near(stage(&editor.read("getBoxPose", "[]"), RIGHT_LEG, "end"), pin), "a larger Reach lets the leg out onto its pin");
    let before = text(editor.report());
    for bad in ["1.5", "-0.1", r#""far""#, "null"] {
        let refused = editor.refused("setNodeIK", &format!(r#"[{{"reach":{bad}}}]"#));
        assert!(refused.starts_with("errors.boxFigures.reachIsAShareOfThePart"), "Reach {bad}: {refused}");
    }
    assert_eq!(text(editor.report()), before, "a refusal changes nothing");
    // A stick figure's limb has no Reach.
    editor.ok("select", "[1, 3]");
    assert_eq!(editor.refused("setNodeIK", r#"[{"enabled":true,"reach":0.5}]"#), "errors.boxFigures.onlyAPartHasAReach");
    assert_eq!(reach_of(&mut editor), None, "a stick figure's settings have no Reach");
}

/// A hand (a node part) is a place to hold, not a joint a person poses: it reads as static whatever its stored bits say, so a
/// figure made before the rule reads the same and nothing is written. Posing it does nothing; the arm's end, where the hand is,
/// swings the arm and the hand with it, and IK switched on there drives the arm alone.
#[test]
fn a_hand_is_a_place_to_hold_not_a_joint_to_pose() {
    const HAND: u32 = 5;
    let mut editor = Editor::new();
    let uid = editor.insert(UPRIGHT, r#","facing":45"#);
    let stored = segment_record(&mut editor, uid, HAND);
    assert!(stored.get("_stykBox").and_then(|b| b.get("node")) == Some(&Value::Bool(true)), "the hand is a node");
    let was = editor.read("getBoxPose", "[]");
    let at = stage(&was, HAND, "end");
    assert!(near(at, stage(&was, 3, "end")), "the hand is where the arm ends");
    let before = text(editor.report());
    editor.ok("select", &format!("[{uid}, {}]", HAND - 1));
    editor.ok("beginDrag", r#"["Pose"]"#);
    assert_eq!(editor.ok("poseJoint", &format!("[{}, {}, {{}}]", at[0] + 30.0, at[1] - 10.0)), Value::Bool(false), "a hand is not posed");
    editor.ok("cancelDrag", "[]");
    assert_eq!(text(editor.report()), before, "posing a hand changes nothing");
    assert_eq!(text(&segment_record(&mut editor, uid, HAND)), text(&stored), "nothing is written to make it static");

    // The arm's end swings the arm; the hand goes with it.
    editor.ok("select", &format!("[{uid}, 2]"));
    let base = stage(&was, 3, "base");
    editor.ok("beginDrag", r#"["Pose"]"#);
    assert_eq!(editor.ok("poseJoint", &format!("[{}, {}, {{}}]", base[0] + 30.0, base[1] + 30.0)), Value::Bool(true));
    editor.ok("commitDrag", "[]");
    let now = editor.read("getBoxPose", "[]");
    assert!(near(stage(&now, HAND, "end"), stage(&now, 3, "end")), "the hand stays at the arm's end");
    assert!(!near(stage(&now, 3, "end"), stage(&was, 3, "end")), "the arm swung");
    let settings = editor.read("getIKSettings", "[]");
    assert_eq!(settings.get("chainLength").and_then(Value::as_f64), Some(1.0), "IK at the arm's end drives the arm alone");
}

/// The definition record of segment `id` of the figure `uid` draws.
fn segment_record(editor: &mut Editor, uid: u32, id: u32) -> Value {
    let type_id = editor.object(uid).get("figure_type_id").and_then(Value::as_f64).unwrap();
    editor.definition(type_id).get("segments").and_then(Value::elements).unwrap().into_iter().find(|s| s.get("segment_id").and_then(Value::as_f64) == Some(id as f64)).expect("the segment")
}
