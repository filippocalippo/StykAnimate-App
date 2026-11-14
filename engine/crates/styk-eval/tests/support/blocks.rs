//! A small document with a block layer, made for the tests (no game data: the pictures are made here): a figure layer with one
//! stick figure, and a block layer ("Ground") with two keys, each a carrier naming its world. The palette holds three blocks, one
//! animated and tinted; world 1 has two chunks and world 2 shares world 1's first chunk and adds one of its own. Shared by the tests
//! of styk-eval, styk-edit and styk-engine (`#[path]`).
#![allow(dead_code)]

use styk_doc::Value;

/// The block layer, its figure layer neighbour, the carriers' figure types and the carriers' object.
pub const BLOCK_LAYER: &str = "layer-2";
pub const FIGURE_LAYER: &str = "layer-1";
pub const CARRIER_A: u32 = 20;
pub const CARRIER_B: u32 = 21;
pub const CARRIER_UID: u32 = 5;
/// The second key of the block layer starts here; the document lasts twice as long.
pub const SECOND_KEY: u32 = 10;

/// A stone-like picture, 16 × 16 in two greys, and a strip of four 16 × 16 water frames.
pub const STONE_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAYAAAAf8/9hAAAALElEQVR4nGPo6en5j4wrKipQMCF5hmFgAKka0OWHgwEDHwsDb8DAx8KAGwAAvUOFHwp2QV4AAAAASUVORK5CYII=";
pub const WATER_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABAAAABACAYAAAATffeWAAAAPElEQVR4nO3MMREAIBADwZeDHIQhAhEnAlmISJe5YtudtR+JMTAwKAogYWBg0BRcEgYGBk3BIWFgYFATfOsAWGof//yiAAAAAElFTkSuQmCC";
/// A transparent pixel: the picture of a carrier.
pub const EMPTY_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

/// The cells world 1 holds: `(x, y, value)`.
pub const WORLD_A: [(i32, i32, u16); 5] = [(0, 10, 1), (1, 10, 1), (63, 10, 1), (5, 5, 2), (-64, 128, 3)];
/// The cells world 2 adds to world 1's first chunk, which it shares: chunk (1, 0).
pub const WORLD_B_EXTRA: [(i32, i32, u16); 1] = [(64, 1, 1)];

/// A chunk's 4,096 numbers as JSON, holding `cells` (in chunk-local coordinates).
fn chunk_json(cells: &[(usize, u16)]) -> String {
    let mut values = vec![0u16; 4096];
    for &(index, value) in cells {
        values[index] = value;
    }
    format!("[{}]", values.iter().map(u16::to_string).collect::<Vec<_>>().join(","))
}

/// The cells of chunk `(cx, cy)` among `cells`, as chunk-local indices.
fn local(cells: &[(i32, i32, u16)], cx: i32, cy: i32) -> Vec<(usize, u16)> {
    cells.iter().filter(|(x, y, _)| x.div_euclid(64) == cx && y.div_euclid(64) == cy).map(|&(x, y, v)| ((y.rem_euclid(64) * 64 + x.rem_euclid(64)) as usize, v)).collect()
}

fn carrier(id: u32, world: &str) -> String {
    format!(
        r#"{{"figure_type_id":{id},"name":"Blocks","segment_count":1,"segments":[{{"segment_id":1,"parent_id":0,"length":1,"angle_rad":0,"thickness":0,"bend_rad":0,"primitive_code":2,"segment_type":"image","segment_kind":"image","extra_u16":0,"extra_u8_a":0,"extra_u8_b":0,"aux_code":0,"flags":2,"color_rgb":[0,0,0],"transparency":0,"visible":true,"z_order":0}}],"polyfills":[],"image_assets":[{{"asset_index":0,"width":1,"height":1,"display_width":1,"display_height":1,"data_url":"{EMPTY_PNG}"}}],"_styk":{{"blocks":{{"version":1,"world":"{world}"}}}}}}"#
    )
}

fn object(uid: u32, figure: u32, x: f64, y: f64, angles: &str) -> String {
    format!(r#"{{"object_slot":0,"unique_id":{uid},"figure_type_id":{figure},"root_x":{x},"root_y":{y},"scale":1,"color_override_raw":0,"field28":0,"angles":{angles},"len_flag":0,"lengths":[],"bend_flag":0,"bends":[],"join":null}}"#)
}

fn frame(id: &str, duration: u32, objects: &str, uids: &str) -> String {
    format!(
        r#"{{"duration_raw":{duration},"background_id":0,"background_id_b":0,"background_mix":0,"camera":{{"is_default":true,"x":0,"y":0,"scale":1,"angle_rad":0}},"objects":[{objects}],"object_draw_order":[0],"object_draw_order_unique_ids":[{uids}],"_styk":{{"frameId":"{id}"}}}}"#
    )
}

/// The document as JSON text, as a file would hold it: every array written out (nothing shared).
pub fn document() -> String {
    let world_a = format!(
        r#"{{"version":1,"layer":"{BLOCK_LAYER}","at":[0,0,-1,2],"cells":[{},{}]}}"#,
        chunk_json(&local(&WORLD_A, 0, 0)),
        chunk_json(&local(&WORLD_A, -1, 2))
    );
    let world_b = format!(
        r#"{{"version":1,"layer":"{BLOCK_LAYER}","at":[0,0,1,0],"cells":[{},{}],"futureField":[1,2]}}"#,
        chunk_json(&local(&WORLD_A, 0, 0)),
        chunk_json(&local(&WORLD_B_EXTRA, 1, 0))
    );
    let stick = r#"{"figure_type_id":1,"name":"Stick","segment_count":1,"segments":[{"segment_id":1,"parent_id":0,"length":40,"angle_rad":-1.5707963267948966,"thickness":4,"bend_rad":0,"primitive_code":0,"segment_type":"line","segment_kind":"line","aux_code":0,"flags":0,"color_rgb":[0,0,0],"transparency":0,"visible":true,"z_order":0}],"polyfills":[]}"#;
    format!(
        r##"{{"version":5,"canvas_width":640,"canvas_height":480,"fps":24,"auto_easing":true,"backgrounds":[],
"figure_types":[{stick},{carrier_a},{carrier_b}],
"keyframes":[{native}],
"_styk":{{
 "layers":{{"version":1,"nextId":3,"order":["{FIGURE_LAYER}","{BLOCK_LAYER}"],"byId":{{"{FIGURE_LAYER}":{{"name":"Layer 1","visible":true,"locked":false}},"{BLOCK_LAYER}":{{"name":"Ground","visible":true,"locked":false,"blocks":{{"version":1,"cell":16,"origin":{{"x":-32,"y":8}},"shade":{{"darken":0.25,"tint":"#336699"}},"futureField":"kept"}},"parallax":{{"enabled":true,"linked":true,"x":0.5,"y":0.5,"reference":{{"x":0,"y":0}}}}}}}},"assignments":{{"{CARRIER_UID}":"{BLOCK_LAYER}"}},"defaultLayerId":"{FIGURE_LAYER}","activeId":"{FIGURE_LAYER}","fixed":{{"scene":{{"visible":true,"locked":false}},"camera":{{"visible":true,"locked":false}}}}}},
 "layerSheet":{{"version":1,"duration":20,"nextId":6,"tracks":{{
  "scene":{{"end":20,"keys":[{{"id":"cell-1","tick":0,"sourceTick":0,"interpolation":"linear"}}]}},
  "camera":{{"end":20,"keys":[{{"id":"cell-2","tick":0,"sourceTick":0,"interpolation":"linear"}}]}},
  "{FIGURE_LAYER}":{{"end":20,"keys":[{{"id":"cell-3","tick":0,"sourceTick":0,"interpolation":"linear","empty":false}}]}},
  "{BLOCK_LAYER}":{{"end":20,"keys":[{{"id":"cell-4","tick":0,"interpolation":"constant","value":{{"frameId":"frame-2"}},"empty":false}},{{"id":"cell-5","tick":{SECOND_KEY},"interpolation":"constant","value":{{"frameId":"frame-3"}},"empty":false}}]}}}}}},
 "frameSources":{{"frame-2":{source_a},"frame-3":{source_b}}},
 "blockPalette":[
  {{"id":"test:stone","name":"Stone","data_url":"{STONE_PNG}","frames":1,"frametime":1,"mean":[130,130,130,255]}},
  {{"id":"test:water","name":"Water","data_url":"{WATER_PNG}","frames":4,"frametime":2,"order":[0,1,2,3,2,1],"tint":"#3366cc","mean":[40,80,170,180],"source":{{"pack":"test","key":"water","sha256":"00"}},"futureField":true}},
  {{"id":"test:grass","name":"Grass","data_url":"{STONE_PNG}","frames":1,"frametime":1,"tint":null,"mean":[60,160,60,255]}}],
 "blockWorlds":{{"world-1":{world_a},"world-2":{world_b}}}
}}}}"##,
        carrier_a = carrier(CARRIER_A, "world-1"),
        carrier_b = carrier(CARRIER_B, "world-2"),
        native = frame("frame-1", 20, &object(1, 1, 320.0, 240.0, "[-1.5707963267948966]"), "1"),
        source_a = frame("frame-2", 1, &object(CARRIER_UID, CARRIER_A, 0.0, 0.0, "[0]"), &CARRIER_UID.to_string()),
        source_b = frame("frame-3", 1, &object(CARRIER_UID, CARRIER_B, 0.0, 0.0, "[0]"), &CARRIER_UID.to_string()),
    )
}

/// The document as the engine holds it after an edit that copied a key: world 2's first chunk is world 1's own array.
pub fn tree() -> Value {
    let mut tree = styk_doc::json::parse(document().as_bytes()).expect("the test document is JSON");
    let worlds = tree.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("blockWorlds").unwrap().make_obj().unwrap();
    let shared = worlds.get("world-1").unwrap().get("cells").unwrap().item(0).unwrap();
    let cells = worlds.get_mut("world-2").unwrap().make_obj().unwrap().get_mut("cells").unwrap().make_arr().unwrap();
    cells[0] = shared;
    tree
}

/// `value` at `path` of `tree`, made editable (objects only).
pub fn edit<'a>(tree: &'a mut Value, path: &[&str]) -> &'a mut styk_doc::Obj {
    let mut at = tree;
    for key in path {
        at = at.make_obj().unwrap().get_mut(key).unwrap_or_else(|| panic!("no {key} in the test document"));
    }
    at.make_obj().unwrap()
}

/// The test document with its block layer holding a world of a thousand by a thousand cells over `keys` keys, five ticks apart, each
/// key's world sharing all but one chunk with the key before (that chunk has one cell more): terrain-like, empty sky over an uneven
/// surface of grass, then stone with pockets of water scattered by a hash. Answers the document and how many cells the first key fills.
pub fn million_cells(keys: usize) -> (Value, u64) {
    const SIDE: i32 = 1000;
    let mut tree = tree();
    let hash = |x: i32, y: i32| (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77).rotate_left(13);
    let mut filled = 0u64;
    let mut chunks: Vec<((i32, i32), Vec<f64>)> = Vec::new();
    let side_chunks = (SIDE + 63) / 64;
    for cy in 0..side_chunks {
        for cx in 0..side_chunks {
            let mut cells = vec![0.0; 4096];
            for ly in 0..64 {
                for lx in 0..64 {
                    let (x, y) = (cx * 64 + lx, cy * 64 + ly);
                    let surface = 300 + (x / 9 % 7) * 6 + (hash(x / 5, 0) % 5) as i32;
                    if x < SIDE && y < SIDE && y >= surface {
                        let value = if y == surface { 3 } else if hash(x, y) % 23 == 0 { 2 } else { 1 };
                        cells[(ly * 64 + lx) as usize] = value as f64;
                        filled += 1;
                    }
                }
            }
            chunks.push(((cx, cy), cells));
        }
    }
    let mut arrays: Vec<Value> = chunks.iter().map(|(_, cells)| Value::nums(cells)).collect();
    let at: Vec<f64> = chunks.iter().flat_map(|((cx, cy), _)| [*cx as f64, *cy as f64]).collect();
    let mut worlds = styk_doc::Obj::new();
    let mut figures: Vec<Value> = tree.get("figure_types").unwrap().elements().unwrap().iter().take(1).collect();
    let mut sources = styk_doc::Obj::new();
    let mut track_keys = Vec::new();
    let carrier_template = tree.get("figure_types").unwrap().item(1).unwrap();
    let source_template = tree.path(&["_styk", "frameSources", "frame-2"]).cloned().unwrap();
    for key in 0..keys {
        if key > 0 {
            let at = key % chunks.len();
            chunks[at].1[4095] = (1 + key % 3) as f64;
            arrays[at] = Value::nums(&chunks[at].1);
        }
        let world = format!("world-{}", key + 1);
        let mut record = styk_doc::Obj::new();
        record.set("version", Value::Num(1.0));
        record.set("layer", Value::str(BLOCK_LAYER));
        record.set("at", Value::nums(&at));
        record.set("cells", Value::array(arrays.clone()));
        worlds.set(&world, Value::object(record));
        let type_id = 100 + key;
        let mut carrier = carrier_template.as_obj().cloned().unwrap();
        carrier.set("figure_type_id", Value::Num(type_id as f64));
        carrier.set("_styk", styk_doc::json::parse(format!(r#"{{"blocks":{{"version":1,"world":"{world}"}}}}"#).as_bytes()).unwrap());
        figures.push(Value::object(carrier));
        let frame = format!("frame-b{key}");
        let mut source = source_template.as_obj().cloned().unwrap();
        let mut object = source.get("objects").unwrap().item(0).unwrap().as_obj().cloned().unwrap();
        object.set("figure_type_id", Value::Num(type_id as f64));
        source.set("objects", Value::array(vec![Value::object(object)]));
        source.set("_styk", styk_doc::json::parse(format!(r#"{{"frameId":"{frame}"}}"#).as_bytes()).unwrap());
        sources.set(&frame, Value::object(source));
        track_keys.push(styk_doc::json::parse(format!(r#"{{"id":"cell-{}","tick":{},"interpolation":"constant","value":{{"frameId":"{frame}"}},"empty":false}}"#, 10 + key, key * 5).as_bytes()).unwrap());
    }
    let length = (keys * 5).max(20) as f64;
    let root = tree.make_obj().unwrap();
    root.set("figure_types", Value::array(figures));
    let styk = root.get_mut("_styk").unwrap().make_obj().unwrap();
    styk.set("blockWorlds", Value::object(worlds));
    styk.set("frameSources", Value::object(sources));
    let sheet = styk.get_mut("layerSheet").unwrap().make_obj().unwrap();
    sheet.set("duration", Value::Num(length));
    sheet.set("nextId", Value::Num(10.0 + keys as f64 + 1.0));
    let track = sheet.get_mut("tracks").unwrap().make_obj().unwrap().get_mut(BLOCK_LAYER).unwrap().make_obj().unwrap();
    track.set("end", Value::Num(length));
    track.set("keys", Value::array(track_keys));
    (tree, filled)
}
