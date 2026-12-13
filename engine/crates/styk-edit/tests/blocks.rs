//! Block layers in the editor (docs/engine/blocks.md, docs/BLOCKS.md "Block layers"): what the load accepts, refuses and mends, and
//! the structure commands, each one history entry that undoes and redoes, whose answer names the worlds it changed and never carries
//! their cells. After every command the document is one opening accepts as it is. The documents are made by the tests
//! (`styk-eval/tests/support/blocks.rs`): nothing of any game.

use styk_doc::{Value, json};
use styk_edit::load::prepare_for_editor;
use styk_edit::session::Session;

#[path = "../../styk-eval/tests/support/blocks.rs"]
mod support;
use support::*;

fn parse(text: &str) -> Value {
    json::parse(text.as_bytes()).unwrap()
}

fn text(value: &Value) -> String {
    json::to_string(value)
}

/// The refusal the load gives `tree`, or `None` when it opens.
fn refusal(tree: Value) -> Option<String> {
    match prepare_for_editor(tree, true) {
        Ok(_) => None,
        Err(error) => Some(error.to_string()),
    }
}

// ------------------------------------------------------------------ the load

#[test]
fn a_document_with_a_block_layer_opens_with_its_records_as_stored() {
    let tree = tree();
    let prepared = prepare_for_editor(tree.clone(), true).expect("the document opens");
    assert_eq!(prepared.repairs, 0);
    for path in [&["_styk", "blockPalette"][..], &["_styk", "blockWorlds"], &["_styk", "layers", "byId", BLOCK_LAYER], &["figure_types"]] {
        assert!(prepared.report.path(path).unwrap().same_data(tree.path(path).unwrap()), "{path:?} is as stored");
    }
    assert_eq!(prepared.report.path(&["_styk", "layers", "byId", BLOCK_LAYER, "blocks", "futureField"]).and_then(Value::as_str), Some("kept"));
    assert_eq!(prepared.report.path(&["_styk", "blockWorlds", "world-2", "futureField"]).map(text).as_deref(), Some("[1,2]"));
    let shared = |report: &Value| report.path(&["_styk", "blockWorlds", "world-1", "cells"]).unwrap().item(0).unwrap().same_node(&report.path(&["_styk", "blockWorlds", "world-2", "cells"]).unwrap().item(0).unwrap());
    assert!(shared(&prepared.report), "a chunk two worlds share stays shared");
}

#[test]
fn what_breaks_a_limit_or_names_what_is_not_there_is_refused_with_its_message() {
    type Damage = fn(&mut Value);
    let cases: Vec<(&str, Damage, &str)> = vec![
        ("a cell size below 4", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks"]).set("cell", Value::Num(3.0)); }, "errors.layers.invalidBlockLayerMetadata"),
        ("a cell size that is not whole", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks"]).set("cell", Value::Num(16.5)); }, "errors.layers.invalidBlockLayerMetadata"),
        ("an origin out of reach", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks", "origin"]).set("x", Value::Num(9e6)); }, "errors.layers.invalidBlockLayerMetadata"),
        ("a darkening above 1", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks", "shade"]).set("darken", Value::Num(2.0)); }, "errors.layers.invalidBlockLayerMetadata"),
        ("a tint that is not a colour", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks", "shade"]).set("tint", Value::str("red")); }, "errors.layers.invalidBlockLayerMetadata"),
        ("a block layer that is a drawing layer too", |t| { edit(t, &["_styk", "layers", "byId", BLOCK_LAYER]).set("drawing", parse(r#"{"version":1}"#)); }, "errors.layers.invalidBlockLayerMetadata"),
        ("a block without frames", |t| { palette_entry(t, 0).set("frames", Value::Num(0.0)); }, "errors.blocks.invalidBlockPalette"),
        ("a block whose order names a frame it lacks", |t| { palette_entry(t, 1).set("order", parse("[0,4]")); }, "errors.blocks.invalidBlockPalette"),
        ("a block whose picture is not a PNG", |t| { palette_entry(t, 0).set("data_url", Value::str("data:image/jpeg;base64,AAAA")); }, "errors.blocks.invalidBlockPalette"),
        ("a block without its mean colour", |t| { palette_entry(t, 0).remove("mean"); }, "errors.blocks.invalidBlockPalette"),
        ("two blocks with one id", |t| { palette_entry(t, 2).set("id", Value::str("test:stone")); }, "errors.blocks.blockIdsMustBeUnique"),
        ("a cell beyond the palette", |t| { cell(t, "world-1", 7, 4.0); }, "errors.blocks.aCellHoldsABlockThePaletteLacks"),
        ("a cell that is not whole", |t| { cell(t, "world-1", 7, 1.5); }, "errors.blocks.invalidBlockWorld"),
        ("a chunk outside the world", |t| { edit(t, &["_styk", "blockWorlds", "world-1"]).set("at", parse("[0,0,-1,1024]")); }, "errors.blocks.invalidBlockWorld"),
        ("chunks out of order", |t| { edit(t, &["_styk", "blockWorlds", "world-1"]).set("at", parse("[-1,2,0,0]")); }, "errors.blocks.invalidBlockWorld"),
        ("a chunk short of cells", |t| { edit(t, &["_styk", "blockWorlds", "world-1"]).set("cells", parse("[[0],[1]]")); }, "errors.blocks.invalidBlockWorld"),
        ("a world id with a space", |t| { let world = t.path(&["_styk", "blockWorlds", "world-1"]).cloned().unwrap(); edit(t, &["_styk", "blockWorlds"]).set("a world", world); }, "errors.blocks.invalidBlockWorld"),
        ("a world of a figure layer", |t| { edit(t, &["_styk", "blockWorlds", "world-1"]).set("layer", Value::str(FIGURE_LAYER)); }, "errors.blocks.aBlockWorldNamesALayerThatIsNotABlockLayer"),
        ("a world of no layer", |t| { edit(t, &["_styk", "blockWorlds", "world-1"]).set("layer", Value::str("layer-9")); }, "errors.blocks.aBlockWorldNamesALayerThatIsNotABlockLayer"),
        ("a carrier that is a drawing too", |t| { carrier_record(t, 1).set("drawing", parse(r#"{"version":2,"celId":"cel-a","pixelsPerUnit":1,"revision":0,"bounds":null}"#)); }, "errors.blocks.invalidBlockCarrier"),
        ("a carrier naming a world by no id", |t| { carrier_record(t, 1).set("blocks", parse(r#"{"version":1,"world":""}"#)); }, "errors.blocks.invalidBlockCarrier"),
        ("a key showing a world the document lacks", |t| { carrier_record(t, 2).set("blocks", parse(r#"{"version":1,"world":"world-9"}"#)); }, "errors.blocks.aBlockKeyNamesAMissingWorld"),
        ("a key showing two worlds", |t| { two_carriers(t); }, "errors.blocks.blockLayersHoldOneWorldPerKey"),
    ];
    for (what, damage, key) in cases {
        let mut tree = tree();
        damage(&mut tree);
        assert_eq!(refusal(tree).as_deref(), Some(key), "{what}");
    }
}

#[test]
fn a_document_holds_at_most_4096_distinct_chunks() {
    // Five worlds of 1,024 chunks each, every chunk its own array (4,097 would be refused at the last): slow-ish, a few seconds in a
    // debug build, as it reads 16 million cells.
    let mut tree = tree();
    let mut worlds = tree.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj).cloned().unwrap();
    let mut cells = vec![0.0; 4096];
    cells[0] = 1.0;
    // The document's own three, three worlds of 1,024, and a fourth that brings the count to 4,097.
    let mut distinct = 3usize;
    for w in 0..4 {
        let count = if w == 3 { 4096 - distinct + 1 } else { 1024 };
        let at: Vec<f64> = (0..count).flat_map(|i| [(i % 32) as f64, (i / 32) as f64]).collect();
        let chunks: Vec<Value> = (0..count).map(|_| Value::nums(&cells)).collect();
        worlds.set(&format!("world-{}", 10 + w), parse(&format!(r#"{{"version":1,"layer":"{BLOCK_LAYER}","at":[],"cells":[]}}"#)));
        let record = worlds.get_mut(&format!("world-{}", 10 + w)).unwrap().make_obj().unwrap();
        record.set("at", Value::nums(&at));
        record.set("cells", Value::array(chunks));
        distinct += count;
    }
    edit(&mut tree, &["_styk"]).set("blockWorlds", Value::object(worlds));
    assert_eq!(refusal(tree.clone()).as_deref(), Some("errors.blocks.tooManyBlockChunks"), "4,097 distinct chunks");
    let last = edit(&mut tree, &["_styk", "blockWorlds", "world-13"]);
    let at = last.get("at").unwrap().numbers().unwrap();
    let cells: Vec<Value> = last.get("cells").unwrap().elements().unwrap().iter().collect();
    last.set("at", Value::nums(&at[2..]));
    last.set("cells", Value::array(cells[1..].to_vec()));
    assert_eq!(refusal(tree), None, "4,096 open");
}

#[test]
fn a_figure_assigned_to_a_block_layer_is_given_the_default_layer_and_the_repair_counted() {
    // A figure a key of the block layer shows beside its carrier, as a movieclip placed while a drawing layer was active once was.
    let mut tree = tree();
    let stick = tree.path(&["keyframes"]).unwrap().item(0).unwrap().get("objects").unwrap().item(0).unwrap();
    let source = edit(&mut tree, &["_styk", "frameSources", "frame-2"]);
    let mut objects: Vec<Value> = source.get("objects").unwrap().elements().unwrap().iter().collect();
    objects.push(stick);
    source.set("objects", Value::array(objects));
    source.set("object_draw_order", parse("[0,1]"));
    source.set("object_draw_order_unique_ids", parse(&format!("[{CARRIER_UID},1]")));
    edit(&mut tree, &["_styk", "layers", "assignments"]).set("1", Value::str(BLOCK_LAYER));
    let prepared = prepare_for_editor(tree, true).unwrap_or_else(|e| panic!("the document opens, mended: {e}"));
    assert_eq!(prepared.repairs, 1);
    assert_eq!(prepared.report.path(&["_styk", "layers", "assignments", "1"]).and_then(Value::as_str), Some(FIGURE_LAYER));
    assert_eq!(prepared.report.path(&["_styk", "layers", "assignments", &CARRIER_UID.to_string()]).and_then(Value::as_str), Some(BLOCK_LAYER), "the carrier stays");
}

fn palette_entry(tree: &mut Value, at: usize) -> &mut styk_doc::Obj {
    let palette = tree.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("blockPalette").unwrap().make_arr().unwrap();
    palette[at].make_obj().unwrap()
}

fn carrier_record(tree: &mut Value, at: usize) -> &mut styk_doc::Obj {
    let figures = tree.make_obj().unwrap().get_mut("figure_types").unwrap().make_arr().unwrap();
    figures[at].make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap()
}

fn cell(tree: &mut Value, world: &str, index: usize, value: f64) {
    let record = edit(tree, &["_styk", "blockWorlds", world]);
    let mut cells: Vec<Value> = record.get("cells").unwrap().elements().unwrap().iter().collect();
    let mut numbers = cells[0].numbers().unwrap();
    numbers[index] = value;
    cells[0] = Value::array(numbers.into_iter().map(Value::Num).collect());
    record.set("cells", Value::array(cells));
}

/// The first key of the block layer shows a second carrier object beside the first.
fn two_carriers(tree: &mut Value) {
    let source = edit(tree, &["_styk", "frameSources", "frame-2"]);
    let mut objects: Vec<Value> = source.get("objects").unwrap().elements().unwrap().iter().collect();
    let mut second = objects[0].as_obj().cloned().unwrap();
    second.set("unique_id", Value::Num(6.0));
    second.set("figure_type_id", Value::Num(CARRIER_B as f64));
    objects.push(Value::object(second));
    source.set("objects", Value::array(objects));
    edit(tree, &["_styk", "layers", "assignments"]).set("6", Value::str(BLOCK_LAYER));
}

// ------------------------------------------------------------------ the commands

const STATE: &str = r#"{"layerTimeline":true,"propertyChannels":true,"tick":0,"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"layer-1","nextFrameIdentity":100,"nextUid":60}"#;

struct Editor {
    session: Session,
    active: String,
    tick: f64,
}

impl Editor {
    fn new() -> Editor {
        Editor { session: Session::start(tree(), STATE).unwrap(), active: FIGURE_LAYER.into(), tick: 0.0 }
    }

    /// The session's answer to `method`: a view that holds none of the records of its lazy tables (the interface reads no world).
    fn call(&mut self, method: &str, args: &str) -> Value {
        let uuids: Vec<String> = (1..=24).map(|i| format!("[\"uuid\",\"00000000-0000-4000-8000-{i:012}\"]")).collect();
        let view = format!(
            r#"{{"tick":{},"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"{}","draws":[{}],"drawPool":true,"patch":true,"lazy":{{"keyframes":[],"figure_types":[],"_styk.frameSources":[],"_styk.blockWorlds":[]}}}}"#,
            self.tick,
            self.active,
            uuids.join(",")
        );
        parse(&self.session.call(method, args, &view))
    }

    /// A call that must succeed: its answer, after checking that its patch carries no cells and that the document opens as it is.
    fn ok(&mut self, method: &str, args: &str) -> Value {
        let answer = self.call(method, args);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{method}: {}", text(&answer));
        let patch = answer.get("patch").map(text).unwrap_or_default();
        assert!(!patch.contains("\"cells\""), "{method}: the patch carries cells: {patch}");
        self.opens();
        answer
    }

    fn refused(&mut self, method: &str, args: &str) -> String {
        let answer = self.call(method, args);
        assert_ne!(answer.get("status").and_then(Value::as_str), Some("ok"), "{method} should be refused");
        text(&answer)
    }

    /// The session's answer to the read `kind` (a query: nothing changes), parsed; the refusal's text as an error.
    fn read(&mut self, kind: &str, args: &str) -> Result<Value, String> {
        let view = format!(r#"{{"tick":{},"frameIndex":0,"activeLayerId":"{}"}}"#, self.tick, self.active);
        self.session.query(kind, args, &view).map(|answer| parse(&answer))
    }

    fn opens(&self) {
        let prepared = prepare_for_editor(self.session.report().clone(), true).unwrap_or_else(|e| panic!("the document no longer opens: {e}"));
        assert_eq!(prepared.repairs, 0, "nothing needs mending");
    }

    fn report(&self) -> &Value {
        self.session.report()
    }

    fn worlds(&self) -> Vec<String> {
        self.report().path(&["_styk", "blockWorlds"]).and_then(Value::as_obj).map(|t| t.keys().map(|k| k.to_string()).collect()).unwrap_or_default()
    }

    /// The world each key of `layer` shows, in order (`None` for a key that shows none).
    fn keyed_worlds(&self, layer: &str) -> Vec<Option<String>> {
        let report = self.report();
        let keys: Vec<Value> = report.path(&["_styk", "layerSheet", "tracks", layer, "keys"]).and_then(Value::elements).map(|e| e.iter().collect()).unwrap_or_default();
        keys.iter()
            .map(|key| {
                let frame = key.path(&["value", "frameId"]).and_then(Value::as_str)?;
                let object = report.path(&["_styk", "frameSources", frame, "objects"])?.item(0)?;
                let type_id = object.get("figure_type_id")?.clone();
                let figure = report.get("figure_types")?.elements()?.iter().find(|f| f.get("figure_type_id") == Some(&type_id))?;
                figure.path(&["_styk", "blocks", "world"]).and_then(Value::as_str).map(str::to_string)
            })
            .collect()
    }

    fn undo_redo(&mut self, after: &Value) -> Value {
        let before_undo = self.report().clone();
        self.ok("undo", "[]");
        let undone = self.report().clone();
        self.ok("redo", "[]");
        assert_eq!(text(self.report()), text(after), "redo puts the document back");
        assert_eq!(text(&before_undo), text(after));
        undone
    }
}

#[test]
fn a_block_layer_is_made_with_its_first_key_showing_an_empty_world_as_one_entry() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    let answer = editor.ok("createBlockLayer", r#"["Wall",{"cell":32,"darken":0.5}]"#);
    let id = answer.path(&["result", "id"]).and_then(Value::as_str).unwrap().to_string();
    assert_eq!(answer.path(&["result", "blocks"]).map(text).as_deref(), Some(r#"{"version":1,"cell":32,"origin":{"x":0,"y":0},"shade":{"darken":0.5,"tint":null}}"#));
    let worlds = editor.keyed_worlds(&id);
    assert_eq!(worlds.len(), 1);
    let world = worlds[0].clone().expect("the first key shows a world");
    assert_eq!(text(editor.report().path(&["_styk", "blockWorlds", &world]).unwrap()), format!(r#"{{"version":1,"layer":"{id}","at":[],"cells":[]}}"#));
    assert!(answer.get("patch").map(text).unwrap().contains(&format!(r#"["_styk","blockWorlds","{world}"],"lz":1"#)), "the patch names the world");
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert_eq!(text(&undone), text(&before), "undo takes the layer, its key, its carrier and its world away");
    // A document without worlds gets the table with its first block layer, and loses it with it.
    let fixture = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/edit/sheet-movieclip.document.json")).unwrap();
    let mut fresh = Editor { session: Session::start(json::parse(&fixture).unwrap(), STATE).unwrap(), active: "layer-1".into(), tick: 0.0 };
    let made = fresh.ok("createBlockLayer", "[null]");
    assert_eq!(made.path(&["result", "blocks", "cell"]).and_then(Value::as_f64), Some(24.0), "540 / 22.5");
    assert_eq!(made.path(&["result", "name"]).and_then(Value::as_str), Some("Blocks"));
    assert!(made.get("patch").map(text).unwrap().contains(r#"["_styk","blockWorlds"],"lz":["world-1"]"#), "{}", text(&made));
    fresh.ok("undo", "[]");
    assert!(fresh.report().path(&["_styk", "blockWorlds"]).is_none());
    assert!(fresh.refused("createBlockLayer", r#"["Bad",{"cell":200}]"#).contains("invalidBlockLayerSettings"));
}

#[test]
fn a_blank_key_shows_an_empty_world_and_a_copied_key_shares_its_worlds_chunks() {
    let mut editor = Editor::new();
    editor.active = BLOCK_LAYER.into();
    // A copy at tick 5, inside the first key's hold.
    let copied = editor.ok("sheetInsertKey", &format!(r#"[["{BLOCK_LAYER}"],5,{{"blank":false}}]"#));
    let worlds = editor.keyed_worlds(BLOCK_LAYER);
    assert_eq!(worlds.len(), 3);
    let copy = worlds[1].clone().unwrap();
    assert!(!["world-1", "world-2"].contains(&copy.as_str()), "a world of its own: {copy}");
    let cells = |editor: &Editor, world: &str| editor.report().path(&["_styk", "blockWorlds", world, "cells"]).cloned().unwrap();
    assert!(cells(&editor, &copy).same_node(&cells(&editor, "world-1")), "a copy shares every chunk until an edit");
    assert_eq!(editor.report().path(&["_styk", "blockWorlds", &copy, "layer"]).and_then(Value::as_str), Some(BLOCK_LAYER));
    assert!(!text(copied.get("patch").unwrap()).contains("cells"));
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert!(undone.path(&["_styk", "blockWorlds", &copy]).is_none(), "undo takes the copy's world away");
    // A blank key at 15.
    editor.ok("sheetInsertKey", &format!(r#"[["{BLOCK_LAYER}"],15,{{"blank":true}}]"#));
    let blank = editor.keyed_worlds(BLOCK_LAYER)[3].clone().unwrap();
    assert_eq!(editor.report().path(&["_styk", "blockWorlds", &blank, "at"]).map(text).as_deref(), Some("[]"));
    let after = editor.report().clone();
    editor.undo_redo(&after);
    // The next frame after the second key is a copy of it.
    editor.tick = SECOND_KEY as f64;
    editor.ok("sheetDuplicateFrameAfter", &format!(r#"[["{BLOCK_LAYER}"],{SECOND_KEY}]"#));
    let keyed = editor.keyed_worlds(BLOCK_LAYER);
    let next = keyed[3].clone().unwrap();
    assert!(cells(&editor, &next).same_node(&cells(&editor, "world-2")));
    let after = editor.report().clone();
    editor.undo_redo(&after);
    // Hold is the only easing a block key takes.
    assert!(editor.refused("sheetSetEasing", &format!(r#"[["{BLOCK_LAYER}"],0,0,{{"interpolation":"linear"}}]"#)).contains("blockKeysHoldTheirWorld"));
}

#[test]
fn copied_and_pasted_keys_fork_their_worlds_onto_the_layer_they_land_on() {
    let mut editor = Editor::new();
    let made = editor.ok("createBlockLayer", r#"["Wall"]"#);
    let wall = made.path(&["result", "id"]).and_then(Value::as_str).unwrap().to_string();
    // Moving a copy of the second key to tick 15 on its own layer.
    editor.ok("sheetMoveFrames", &format!(r#"[["{BLOCK_LAYER}"],{SECOND_KEY},{SECOND_KEY},5,{{"copy":true}}]"#));
    let keyed = editor.keyed_worlds(BLOCK_LAYER);
    let moved = keyed.last().cloned().flatten().unwrap();
    assert_ne!(moved, "world-2");
    let after = editor.report().clone();
    editor.undo_redo(&after);
    // The timeline's copy and paste onto the other block layer.
    editor.ok("sheetCopyFrames", &format!(r#"[["{BLOCK_LAYER}"],0,{SECOND_KEY}]"#));
    editor.ok("sheetPasteFrames", &format!(r#"[["{wall}"],2]"#));
    let pasted: Vec<String> = editor.keyed_worlds(&wall).into_iter().flatten().collect();
    let landed: Vec<&str> = pasted.iter().map(|w| editor.report().path(&["_styk", "blockWorlds", w, "layer"]).and_then(Value::as_str).unwrap()).collect();
    assert!(pasted.len() >= 3 && landed.iter().all(|layer| *layer == wall), "{pasted:?} {landed:?}");
    let after = editor.report().clone();
    editor.undo_redo(&after);
    assert!(editor.refused("sheetPasteFrames", &format!(r#"[["{FIGURE_LAYER}"],2]"#)).contains("pasteBlockKeysIntoBlockLayers"));
}

#[test]
fn a_block_layers_settings_change_as_one_entry() {
    let mut editor = Editor::new();
    editor.ok("setBlockLayer", &format!(r##"["{BLOCK_LAYER}",{{"cell":24,"origin":{{"x":5,"y":-7}},"tint":"#aabbcc"}}]"##));
    let blocks = editor.report().path(&["_styk", "layers", "byId", BLOCK_LAYER, "blocks"]).cloned().unwrap();
    assert_eq!(text(&blocks), r##"{"version":1,"cell":24,"origin":{"x":5,"y":-7},"shade":{"darken":0.25,"tint":"#aabbcc"},"futureField":"kept"}"##);
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert_eq!(undone.path(&["_styk", "layers", "byId", BLOCK_LAYER, "blocks", "cell"]).and_then(Value::as_f64), Some(16.0));
    for bad in [r#"{"cell":2}"#, r#"{"darken":-1}"#, r#"{"tint":"blue"}"#, r#"{"origin":{"x":0.5,"y":0}}"#, r#"{"size":4}"#] {
        assert!(editor.refused("setBlockLayer", &format!(r#"["{BLOCK_LAYER}",{bad}]"#)).contains("invalidBlockLayerSettings"), "{bad}");
    }
    assert!(editor.refused("setBlockLayer", &format!(r#"["{FIGURE_LAYER}",{{"cell":24}}]"#)).contains("chooseABlockLayer"));
}

#[test]
fn blocks_join_the_palette_by_id_and_change_pack_by_id() {
    let mut editor = Editor::new();
    let sand = format!(r#"{{"id":"test:sand","name":"Sand","data_url":"{STONE_PNG}","mean":[200,190,120,255]}}"#);
    let stone = format!(r#"{{"id":"test:stone","name":"Stone","data_url":"{WATER_PNG}","mean":[1,2,3,4]}}"#);
    let added = editor.ok("addBlockDefinitions", &format!("[[{sand},{stone}]]"));
    assert_eq!(added.get("result").map(text).as_deref(), Some("[4,1]"), "a new block takes the next value; one the palette has keeps its own");
    let palette = editor.report().path(&["_styk", "blockPalette"]).cloned().unwrap();
    assert_eq!(palette.array_len(), Some(4));
    assert_eq!(text(&palette.item(3).unwrap()), format!(r#"{{"id":"test:sand","name":"Sand","data_url":"{STONE_PNG}","frames":1,"frametime":1,"mean":[200,190,120,255]}}"#));
    assert_eq!(palette.item(0).unwrap().get("data_url").and_then(Value::as_str), Some(STONE_PNG), "adding a block the palette has changes nothing of it");
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert_eq!(undone.path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(3));
    let again = editor.call("addBlockDefinitions", &format!("[[{sand}]]"));
    assert_eq!(again.get("result").map(text).as_deref(), Some("[4]"));
    // A change of pack: the stone's picture replaced, nothing else.
    editor.ok("replaceBlockPictures", &format!(r#"[[{{"id":"test:stone","data_url":"{WATER_PNG}","frames":4,"frametime":3,"mean":[9,9,9,255]}}]]"#));
    let stone = editor.report().path(&["_styk", "blockPalette"]).unwrap().item(0).unwrap();
    assert_eq!(text(&stone), format!(r#"{{"id":"test:stone","name":"Stone","data_url":"{WATER_PNG}","frames":4,"frametime":3,"mean":[9,9,9,255]}}"#));
    let after = editor.report().clone();
    editor.undo_redo(&after);
    assert!(editor.refused("replaceBlockPictures", r#"[[{"id":"test:nothing","data_url":"x"}]]"#).contains("blockNotInPalette"));
}

/// A change of pack replaces everything a pack decides about a block's look (its picture, frames, frame time and order, tint and
/// mean colour) and where the picture came from, as one entry: what the new pack does not give (no animation, no tint) goes, and the
/// block's id, name, place and fields this build does not know stay. No cell changes.
#[test]
fn a_change_of_pack_replaces_a_blocks_whole_look_and_nothing_else() {
    let mut editor = Editor::new();
    let worlds = editor.report().path(&["_styk", "blockWorlds"]).map(text);
    // The water: animated in the old pack (four frames in an order), tinted blue; still in the new one and tinted green. The grass:
    // tinted by the new pack where the old one gave `null`. The stone: tinted by neither.
    let water = format!(r##"{{"id":"test:water","data_url":"{STONE_PNG}","frames":1,"frametime":1,"tint":"#22aa44","mean":[30,150,60,200],"source":{{"pack":"other","key":"water","sha256":"11"}}}}"##);
    let grass = format!(r##"{{"id":"test:grass","data_url":"{WATER_PNG}","frames":4,"frametime":5,"order":[3,2,1,0],"tint":"#55cc55","mean":[80,200,80,255]}}"##);
    let stone = format!(r#"{{"id":"test:stone","name":"Not a pack's to change","data_url":"{WATER_PNG}","frames":4,"mean":[9,9,9,255]}}"#);
    editor.ok("replaceBlockPictures", &format!("[[{water},{grass},{stone}]]"));
    let palette = editor.report().path(&["_styk", "blockPalette"]).cloned().unwrap();
    assert_eq!(
        text(&palette.item(1).unwrap()),
        format!(r##"{{"id":"test:water","name":"Water","data_url":"{STONE_PNG}","frames":1,"frametime":1,"tint":"#22aa44","mean":[30,150,60,200],"source":{{"pack":"other","key":"water","sha256":"11"}},"futureField":true}}"##),
        "the new pack's tint, a still picture without the old order, the new source; the name and an unknown field stay"
    );
    assert_eq!(text(&palette.item(2).unwrap()), format!(r##"{{"id":"test:grass","name":"Grass","data_url":"{WATER_PNG}","frames":4,"frametime":5,"tint":"#55cc55","mean":[80,200,80,255],"order":[3,2,1,0]}}"##));
    assert_eq!(text(&palette.item(0).unwrap()), format!(r#"{{"id":"test:stone","name":"Stone","data_url":"{WATER_PNG}","frames":4,"frametime":1,"mean":[9,9,9,255]}}"#), "a name given is not the pack's");
    assert_eq!(editor.report().path(&["_styk", "blockWorlds"]).map(text), worlds, "no cell changes");
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert_eq!(undone.path(&["_styk", "blockPalette"]).unwrap().item(1).unwrap().get("tint").and_then(Value::as_str), Some("#3366cc"), "one entry: undo gives the old look back");
    // A pack that does not tint the water takes the tint away.
    editor.ok("replaceBlockPictures", &format!(r#"[[{{"id":"test:water","data_url":"{STONE_PNG}","mean":[30,150,60,200]}}]]"#));
    let water = editor.report().path(&["_styk", "blockPalette"]).unwrap().item(1).unwrap();
    assert_eq!(text(&water), format!(r#"{{"id":"test:water","name":"Water","data_url":"{STONE_PNG}","frames":1,"frametime":1,"mean":[30,150,60,200],"futureField":true}}"#));
    // A record without a picture or a mean colour is no pack's look.
    assert!(editor.refused("replaceBlockPictures", r##"[[{"id":"test:water","tint":"#123456"}]]"##).contains("invalidBlock"));
    assert!(editor.refused("addBlockDefinitions", r#"[[{"id":"test:bad","name":"Bad","data_url":"data:image/gif;base64,R0","mean":[0,0,0,0]}]]"#).contains("invalidBlock"));
    assert!(editor.refused("addBlockDefinitions", "[[]]").contains("invalidBlock"));
}

#[test]
fn the_palette_holds_at_most_4095_blocks() {
    let mut editor = Editor::new();
    let blocks: Vec<String> = (3..4095).map(|i| format!(r#"{{"id":"test:{i}","name":"B{i}","data_url":"{STONE_PNG}","mean":[0,0,0,255]}}"#)).collect();
    editor.ok("addBlockDefinitions", &format!("[[{}]]", blocks.join(",")));
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(4095));
    assert!(editor.refused("addBlockDefinitions", &format!(r#"[[{{"id":"test:one-more","name":"More","data_url":"{STONE_PNG}","mean":[0,0,0,255]}}]]"#)).contains("thePaletteIsFull"));
}

#[test]
fn deleting_a_block_layer_takes_its_worlds_and_undo_brings_them_back() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    editor.ok("deleteLayer", &format!(r#"["{BLOCK_LAYER}",null]"#));
    assert!(editor.report().path(&["_styk", "blockWorlds"]).is_none(), "the layer's worlds go with it: {:?}", editor.worlds());
    assert!(editor.report().path(&["_styk", "layers", "byId", BLOCK_LAYER]).is_none());
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(3), "the palette is the document's");
    let after = editor.report().clone();
    let undone = editor.undo_redo(&after);
    assert!(undone.path(&["_styk", "blockWorlds"]).unwrap().same_data(before.path(&["_styk", "blockWorlds"]).unwrap()), "the worlds come back as they were");
    // A figure layer deleted before a block layer gives its figures to a layer that holds figures, never to the block layer.
    let mut editor = Editor::new();
    editor.ok("reorderLayers", &format!(r#"[["{BLOCK_LAYER}","{FIGURE_LAYER}"]]"#));
    editor.ok("createLayer", r#"["Other",{}]"#);
    editor.ok("deleteLayer", &format!(r#"["{FIGURE_LAYER}",null]"#));
    let default = editor.report().path(&["_styk", "layers", "defaultLayerId"]).and_then(Value::as_str).unwrap().to_string();
    assert_ne!(default, BLOCK_LAYER, "new figures never go to a block layer by default");
}

#[test]
fn a_block_layer_refuses_figures_drawings_and_for_now_effects() {
    let mut editor = Editor::new();
    editor.active = BLOCK_LAYER.into();
    assert!(editor.refused("addFigure", "[1]").contains("blockLayersHoldOnlyBlocks"));
    editor.active = FIGURE_LAYER.into();
    assert!(editor.refused("assignFiguresToLayer", &format!(r#"[[1],"{BLOCK_LAYER}"]"#)).contains("blocksStayOnTheirBlockLayer"));
    assert!(editor.refused("assignFiguresToLayer", &format!(r#"[[{CARRIER_UID}],"{FIGURE_LAYER}"]"#)).contains("blocksStayOnTheirBlockLayer"));
    assert!(editor.refused("drawingKey", &format!(r#"[["{BLOCK_LAYER}"],3,{{"blank":true}}]"#)).contains("chooseADrawingLayer"));
    assert!(editor.refused("addVfx", &format!(r#"[{{"kind":"figure","uid":{CARRIER_UID}}},"glow"]"#)).contains("blockLayersHaveNoEffectsYet"));
    assert!(editor.refused("addVfxClip", &format!(r#"[{{"kind":"figure","uid":{CARRIER_UID}}},"glow",null]"#)).contains("blockLayersHaveNoEffectsYet"));
    assert!(editor.refused("sheetInsertKey", &format!(r#"[["{BLOCK_LAYER}","{FIGURE_LAYER}"],3,{{"blank":true}}]"#)).contains("chooseABlockLayer"), "a block layer is keyed apart");
}

#[test]
fn a_drawing_layer_copies_its_cels_as_before() {
    // The one fork every copy of a key goes through (`Editor::fork_content`) gives a drawing cel a cel of its own, as it did.
    let mut editor = Editor::new();
    let made = editor.ok("createDrawingLayer", r#"["Ink"]"#);
    let ink = made.path(&["result", "id"]).and_then(Value::as_str).unwrap().to_string();
    let figures = editor.report().get("figure_types").and_then(Value::array_len).unwrap();
    // A blank drawing key shows no cel; the cel comes with the first stroke, which the interface makes.
    editor.ok("drawingKey", &format!(r#"[["{ink}"],4,{{"blank":true}}]"#));
    assert_eq!(editor.report().get("figure_types").and_then(Value::array_len), Some(figures), "no cel is made for a blank drawing key");
    assert!(editor.worlds().len() == 2, "and no world");
}

// ------------------------------------------------------------------ the reads

#[test]
fn block_at_answers_the_cell_under_a_point_as_the_stage_draws_it() {
    let mut editor = Editor::new();
    let revision = text(editor.report());
    let at = |editor: &mut Editor, x: f64, y: f64| editor.read("blockAt", &format!(r#"{{"layer":"{BLOCK_LAYER}","x":{x},"y":{y}}}"#)).unwrap();
    // Cell (5, 5) of world 1 holds water: 16 units a cell from the layer's origin (-32, 8).
    let water = at(&mut editor, 56.0, 96.0);
    assert_eq!(text(&water), r#"{"cell":[5,5],"value":2,"id":"test:water","name":"Water","rect":[48,88,16,16],"world":"world-1","parallax":[0,0]}"#);
    // A border belongs to the cell right of it and below it; an empty cell answers its square with no block.
    assert_eq!(text(&at(&mut editor, 64.0, 104.0).get("cell").unwrap().clone()), "[6,6]");
    let empty = at(&mut editor, 70.0, 96.0);
    assert_eq!((empty.get("value").and_then(Value::as_f64), empty.get("id").cloned()), (Some(0.0), Some(Value::Null)));
    // Negative cells: (-64, 128) holds grass.
    assert_eq!(at(&mut editor, -32.0 - 64.0 * 16.0 + 1.0, 8.0 + 128.0 * 16.0 + 1.0).get("id").and_then(Value::as_str), Some("test:grass"));
    // At the second key the layer shows world 2.
    let second = editor.read("blockAt", &format!(r#"{{"layer":"{BLOCK_LAYER}","tick":{SECOND_KEY},"x":{},"y":{}}}"#, -32.0 + 64.0 * 16.0 + 1.0, 8.0 + 16.0 + 1.0)).unwrap();
    assert_eq!((second.get("world").and_then(Value::as_str), second.get("id").and_then(Value::as_str)), (Some("world-2"), Some("test:stone")));
    // The point is in the layer's own space whatever the camera does; through the camera the answer says how far the layer moves
    // (at rest here: nowhere).
    let camera = editor.read("blockAt", &format!(r#"{{"layer":"{BLOCK_LAYER}","x":56,"y":96,"camera":true}}"#)).unwrap();
    assert_eq!(text(&camera), text(&water));
    // Not a block layer, or no point: refused. Nothing changed.
    let refused = editor.read("blockAt", &format!(r#"{{"layer":"{FIGURE_LAYER}","x":0,"y":0}}"#)).unwrap_err();
    assert!(refused.contains("errors.blocks.chooseABlockLayer"), "{refused}");
    assert!(editor.read("blockAt", &format!(r#"{{"layer":"{BLOCK_LAYER}","x":"left"}}"#)).is_err());
    assert_eq!(text(editor.report()), revision, "a read changes nothing");
}

#[test]
fn block_changes_lists_the_cells_that_appear_and_vanish_at_a_key() {
    let mut editor = Editor::new();
    let changes = |editor: &mut Editor, tick: u32| editor.read("blockChanges", &format!(r#"{{"layer":"{BLOCK_LAYER}","tick":{tick}}}"#)).unwrap();
    // World 2 shares world 1's first chunk (skipped unread), adds a stone at (64, 1) and lacks the grass at (-64, 128).
    let at_key = changes(&mut editor, SECOND_KEY);
    assert_eq!(text(&at_key), r#"{"key":true,"world":"world-2","before":"world-1","total":2,"cells":[64,1,0,1,-64,128,3,0]}"#);
    // Inside a hold nothing changes.
    assert_eq!(text(&changes(&mut editor, 5)), r#"{"key":false,"world":"world-1","before":"world-1","total":0,"cells":[]}"#);
    // At the first key every cell of its world appears.
    let first = changes(&mut editor, 0);
    assert_eq!(first.get("total").and_then(Value::as_f64), Some(WORLD_A.len() as f64));
    assert!(first.get("cells").and_then(Value::numbers).unwrap().chunks(4).all(|c| c[2] == 0.0 && c[3] > 0.0), "all appear");
}

#[test]
fn a_million_cell_world_reports_total_without_a_partial_list() {
    let (tree, filled) = million_cells(2);
    let mut editor = Editor { session: Session::start(tree, STATE).unwrap(), active: BLOCK_LAYER.into(), tick: 0.0 };
    assert!(filled > styk_blocks::FILL_CAP as u64);
    let first = editor.read("blockChanges", &format!(r#"{{"layer":"{BLOCK_LAYER}","tick":0}}"#)).unwrap();
    assert_eq!(first.get("total").and_then(Value::as_f64), Some(filled as f64));
    assert_eq!(first.get("cells").and_then(Value::array_len), Some(0));
    let second = editor.read("blockChanges", &format!(r#"{{"layer":"{BLOCK_LAYER}","tick":5}}"#)).unwrap();
    assert_eq!(second.get("total").and_then(Value::as_f64), Some(1.0));
    assert_eq!(second.get("cells").and_then(Value::array_len), Some(4));
}
