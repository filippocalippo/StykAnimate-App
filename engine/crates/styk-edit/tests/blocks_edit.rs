//! Editing the cells of a block layer (docs/engine/blocks.md "Editing", docs/BLOCKS.md "Block layers"): the paint and move gestures,
//! whose draft the stage draws while nothing is stored, published or patched; fill, clear, replace and bringing in a world; where an
//! edit lands by Auto key and how it carries forward into later keys; one history entry each, with undo and redo; what an entry
//! weighs. After every call the document is one opening accepts as it is, and no answer carries cells. The documents are made by the
//! tests (`styk-eval/tests/support/blocks.rs`): nothing of any game.

use styk_blocks::{Cell, CellRect, World};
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

const STATE: &str = r#"{"layerTimeline":true,"propertyChannels":true,"tick":0,"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"layer-2","nextFrameIdentity":100,"nextUid":60}"#;

/// The block layer's grid in the test document: 16 units a cell, cell (0, 0) at (-32, 8).
const CELL: f64 = 16.0;
const ORIGIN: (f64, f64) = (-32.0, 8.0);

/// The middle of cell `(x, y)` in scene units, as `[x, y]` text.
fn at(x: i32, y: i32) -> String {
    format!("[{},{}]", ORIGIN.0 + (x as f64 + 0.5) * CELL, ORIGIN.1 + (y as f64 + 0.5) * CELL)
}

struct Editor {
    session: Session,
    tick: f64,
    auto_key: bool,
    /// Where the identities the view hands the session start (a call that draws them more than once needs others).
    uuids: usize,
}

impl Editor {
    fn new() -> Editor {
        Editor::on(tree())
    }

    fn on(tree: Value) -> Editor {
        Editor { session: Session::start(tree, STATE).unwrap(), tick: 0.0, auto_key: false, uuids: 0 }
    }

    fn view(&self) -> String {
        let uuids: Vec<String> = (self.uuids + 1..=self.uuids + 8).map(|i| format!("[\"uuid\",\"00000000-0000-4000-8000-{i:012}\"]")).collect();
        format!(
            r#"{{"tick":{},"frameIndex":0,"selectedUid":null,"selectedUids":[],"selectedJoint":-1,"activeLayerId":"{BLOCK_LAYER}","autoKey":{},"draws":[{}],"drawPool":true,"patch":true,"lazy":{{"keyframes":[],"figure_types":[],"_styk.frameSources":[],"_styk.blockWorlds":[]}}}}"#,
            self.tick,
            self.auto_key,
            uuids.join(",")
        )
    }

    fn call(&mut self, method: &str, args: &str) -> Value {
        let view = self.view();
        parse(&self.session.call(method, args, &view))
    }

    /// A call that must succeed: its answer, after checking that it carries no cells and that the document opens as it is.
    fn ok(&mut self, method: &str, args: &str) -> Value {
        let answer = self.call(method, args);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{method}: {}", text(&answer));
        let patch = answer.get("patch").map(text).unwrap_or_default();
        assert!(!patch.contains("\"cells\""), "{method}: the patch carries cells: {patch}");
        self.opens();
        answer
    }

    /// The message key a refused call answers with, the document as it was.
    fn refused(&mut self, method: &str, args: &str) -> String {
        let before = self.report().clone();
        let answer = self.call(method, args);
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("error"), "{method} should be refused: {}", text(&answer));
        assert!(self.report().same_node(&before), "{method}: a refused call changes nothing");
        answer.get("error").and_then(Value::as_str).unwrap_or("").to_string()
    }

    fn opens(&self) {
        let prepared = prepare_for_editor(self.session.report().clone(), true).unwrap_or_else(|e| panic!("the document no longer opens: {e}"));
        assert_eq!(prepared.repairs, 0, "nothing needs mending");
    }

    fn report(&self) -> &Value {
        self.session.report()
    }

    /// The cells of world `id`, read from its record.
    fn world(&self, id: &str) -> World {
        let record = self.report().path(&["_styk", "blockWorlds", id]).unwrap_or_else(|| panic!("no world {id}"));
        let at = record.get("at").and_then(Value::numbers).unwrap_or_default();
        let cells: Vec<Vec<f64>> = record.get("cells").and_then(Value::elements).map(|items| items.iter().map(|chunk| chunk.numbers().unwrap()).collect()).unwrap_or_default();
        World::from_stored(at, cells, styk_blocks::MAX_VALUE).unwrap()
    }

    fn cell(&self, world: &str, x: i32, y: i32) -> u16 {
        self.world(world).get(Cell::new(x, y))
    }

    /// The stored array of the chunk at `(cx, cy)` of world `id`.
    fn chunk_array(&self, id: &str, cx: i32, cy: i32) -> Value {
        let record = self.report().path(&["_styk", "blockWorlds", id]).unwrap();
        let at = record.get("at").and_then(Value::numbers).unwrap();
        let index = at.chunks(2).position(|pair| pair == [cx as f64, cy as f64]).unwrap_or_else(|| panic!("{id} has no chunk ({cx}, {cy})"));
        record.get("cells").unwrap().item(index).unwrap()
    }

    /// The world each key of the block layer shows, with its tick.
    fn keys(&self) -> Vec<(f64, String)> {
        let report = self.report();
        let keys: Vec<Value> = report.path(&["_styk", "layerSheet", "tracks", BLOCK_LAYER, "keys"]).and_then(Value::elements).map(|e| e.iter().collect()).unwrap_or_default();
        keys.iter()
            .map(|key| {
                let frame = key.path(&["value", "frameId"]).and_then(Value::as_str).unwrap();
                let object = report.path(&["_styk", "frameSources", frame, "objects"]).unwrap().item(0).unwrap();
                let type_id = object.get("figure_type_id").unwrap().clone();
                let figure = report.get("figure_types").unwrap().elements().unwrap().iter().find(|f| f.get("figure_type_id") == Some(&type_id)).unwrap();
                (key.get("tick").and_then(Value::as_f64).unwrap(), figure.path(&["_styk", "blocks", "world"]).and_then(Value::as_str).unwrap().to_string())
            })
            .collect()
    }

    fn depth(&self) -> usize {
        self.session.history_marks().undo
    }

    /// Undo takes the document back to `before` and redo forward to what it is now, in one step each.
    fn undo_redo(&mut self, before: &Value) {
        let after = self.report().clone();
        self.ok("undo", "[]");
        assert_eq!(text(self.report()), text(before), "one undo takes the whole edit back");
        self.ok("redo", "[]");
        assert_eq!(text(self.report()), text(&after), "redo makes it again");
    }

    /// The cells the stage draws for world `id` now: a gesture's draft, else none (the stored world).
    fn drawn(&mut self, id: &str) -> Option<World> {
        let view = self.view();
        let shown = self.session.show(&view, false).unwrap();
        // The worlds the encoder is lent (`Overrides::block_worlds`) are the ones the frame answers for by id.
        for (world, cells) in shown.block_worlds() {
            assert!(shown.block_world(world).is_some_and(|drawn| std::ptr::eq(drawn, cells)));
        }
        assert!(shown.block_worlds().count() <= 1, "a gesture draws one world in place of its own");
        shown.block_world(id).cloned()
    }
}

// ------------------------------------------------------------------ the paint gesture

#[test]
fn a_paint_stroke_is_drawn_from_the_draft_and_stored_by_its_commit_as_one_entry() {
    let mut editor = Editor::new();
    editor.tick = 3.0;
    let before = editor.report().clone();
    let depth = editor.depth();
    let began = editor.ok("beginBlockPaint", &format!(r#"[{{"layer":"{BLOCK_LAYER}","tool":"place","block":1}}]"#));
    assert_eq!(began.path(&["blockGesture", "world"]).and_then(Value::as_str), Some("world-1"), "the draft is drawn over the world on show");
    // A stroke across three cells, in two moves.
    let step = editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(2, 3), at(3, 3)));
    assert_eq!(step.get("result"), Some(&Value::Bool(true)));
    assert_eq!(text(step.get("patch").unwrap()), "[]", "nothing is patched while the pointer moves");
    assert!(editor.report().same_node(&before), "nothing is stored while the pointer moves");
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(3, 5)));
    let drawn = editor.drawn("world-1").expect("the stage draws the draft in place of world 1");
    for (x, y) in [(2, 3), (3, 3), (3, 4), (3, 5)] {
        assert_eq!(drawn.get(Cell::new(x, y)), 1, "({x}, {y}) is in the draft");
    }
    assert_eq!(drawn.get(Cell::new(0, 10)), 1, "the draft is the world on show with the stroke");
    assert!(editor.drawn("world-2").is_none(), "another world is drawn as stored");
    assert_eq!(editor.depth(), depth);
    let committed = editor.ok("commitBlockPaint", "[]");
    assert_eq!(committed.get("result"), Some(&Value::Bool(true)));
    assert_eq!(committed.get("blockGesture"), Some(&Value::Null));
    assert_eq!(editor.depth(), depth + 1, "one entry");
    assert!(text(committed.get("patch").unwrap()).contains(r#"["_styk","blockWorlds","world-1"],"lz":1"#), "the patch names the world: {}", text(committed.get("patch").unwrap()));
    assert_eq!(editor.cell("world-1", 3, 4), 1);
    assert!(editor.drawn("world-1").is_none(), "after the commit the stage draws the stored world");
    editor.undo_redo(&before);
    // A press that moved nothing, and a cancelled stroke, change nothing.
    let depth = editor.depth();
    editor.ok("beginBlockPaint", &format!(r#"[{{"tool":"place","block":2}}]"#));
    assert_eq!(editor.ok("commitBlockPaint", "[]").get("result"), Some(&Value::Bool(false)));
    editor.ok("beginBlockPaint", &format!(r#"[{{"tool":"place","block":2}}]"#));
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(9, 9)));
    assert_eq!(editor.ok("cancelBlockPaint", "[]").get("result"), Some(&Value::Bool(true)));
    assert_eq!(editor.depth(), depth);
    assert_eq!(editor.cell("world-1", 9, 9), 0);
}

#[test]
fn break_empties_the_cells_it_passes_and_box_fills_the_rectangle_between_its_corners() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    editor.ok("beginBlockPaint", r#"[{"tool":"break"}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(-1, 10), at(1, 10)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!((editor.cell("world-1", 0, 10), editor.cell("world-1", 1, 10)), (0, 0));
    assert_eq!(editor.cell("world-1", 63, 10), 1, "only the cells it passed");
    editor.undo_redo(&before);
    // A box follows its corners: each update replaces the last, it does not add to it.
    let before = editor.report().clone();
    editor.ok("beginBlockPaint", r#"[{"tool":"box","block":3}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(20, 20), at(29, 24)));
    let moved = editor.ok("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(22, 21), at(20, 20)));
    assert_eq!(moved.path(&["blockGesture", "rect"]).map(text).as_deref(), Some(r#"{"x0":20,"y0":20,"x1":22,"y1":21}"#));
    editor.ok("commitBlockPaint", "[]");
    let world = editor.world("world-1");
    assert_eq!(world.read_rect(CellRect { x0: 20, y0: 20, x1: 22, y1: 21 }).unwrap(), vec![3; 6]);
    assert_eq!(world.get(Cell::new(29, 24)), 0, "the first box is gone");
    editor.undo_redo(&before);
}

#[test]
fn a_block_the_palette_lacks_is_added_by_the_commit_in_the_same_entry() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    let sand = format!(r#"{{"id":"test:sand","name":"Sand","data_url":"{STONE_PNG}","mean":[200,190,120,255]}}"#);
    editor.ok("beginBlockPaint", &format!(r#"[{{"tool":"place","block":{sand}}}]"#));
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(7, 7)));
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(3), "not until the commit");
    let depth = editor.depth();
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.depth(), depth + 1, "the palette and the cells are one entry");
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(4));
    assert_eq!(editor.cell("world-1", 7, 7), 4, "the cell holds the new block's place plus one");
    editor.undo_redo(&before);
    // A block the palette has is its own place, by id.
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":{"id":"test:water"}}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(8, 7)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.cell("world-1", 8, 7), 2);
    assert_eq!(editor.refused("beginBlockPaint", r#"[{"tool":"place","block":9}]"#), "errors.blocks.blockNotInPalette");
    assert_eq!(editor.refused("beginBlockPaint", r#"[{"tool":"place"}]"#), "errors.blocks.chooseABlockToPlace");
    assert_eq!(editor.refused("beginBlockPaint", r#"[{"tool":"spray","block":1}]"#), "errors.blocks.invalidBlockEdit");
}

// ------------------------------------------------------------------ keys and carrying forward

#[test]
fn with_auto_key_an_edit_away_from_a_key_makes_a_key_whose_world_starts_as_a_share_of_the_one_on_show() {
    let mut editor = Editor::new();
    editor.auto_key = true;
    editor.tick = 4.0;
    let before = editor.report().clone();
    let depth = editor.depth();
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":2}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(30, 30)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.depth(), depth + 1, "the key and the cells are one entry");
    let keys = editor.keys();
    assert_eq!(keys.iter().map(|(tick, _)| *tick).collect::<Vec<_>>(), [0.0, 4.0, SECOND_KEY as f64], "a key at the playhead");
    let made = keys[1].1.clone();
    assert_eq!(editor.cell(&made, 30, 30), 2);
    assert_eq!(editor.cell(&made, 0, 10), 1, "its world started as the world on show");
    assert_eq!(editor.cell("world-1", 30, 30), 0, "the key before keeps its world");
    assert!(editor.chunk_array(&made, -1, 2).same_node(&editor.chunk_array("world-1", -1, 2)), "chunks the edit did not change stay shared");
    assert_eq!(editor.cell("world-2", 30, 30), 2, "and the edit carries forward into the later key");
    assert!(editor.chunk_array(&made, 0, 0).same_node(&editor.chunk_array("world-2", 0, 0)), "which shares the edited chunk itself");
    editor.undo_redo(&before);
    // At a key, Auto key edits that key's world.
    editor.tick = SECOND_KEY as f64;
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":3}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(31, 30)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.keys().len(), 3, "no key was made");
    assert_eq!(editor.cell("world-2", 31, 30), 3);
}

#[test]
fn without_auto_key_an_edit_changes_the_world_on_show_for_its_whole_hold_and_carries_forward() {
    let mut editor = Editor::new();
    editor.tick = 4.0;
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":2}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(30, 30)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.keys().len(), 2, "no key is made");
    assert_eq!(editor.cell("world-1", 30, 30), 2, "the world of the key on show");
    assert_eq!(editor.cell("world-2", 30, 30), 2, "carried into the later key");
    // Past the layer's end there is nothing on show to edit.
    editor.tick = 25.0;
    assert_eq!(editor.refused("beginBlockPaint", r#"[{"tool":"place","block":1}]"#), "errors.blocks.noBlocksHereToEdit");
}

#[test]
fn an_edit_carries_into_a_later_key_only_where_it_still_held_the_cells_old_value() {
    let mut editor = Editor::new();
    // The later key makes (40, 40) water and breaks (1, 10).
    editor.tick = SECOND_KEY as f64;
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":2}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(40, 40)));
    editor.ok("commitBlockPaint", "[]");
    editor.ok("beginBlockPaint", r#"[{"tool":"break"}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(1, 10)));
    editor.ok("commitBlockPaint", "[]");
    // The first key places stone over both and next to them, and breaks (0, 10).
    editor.tick = 0.0;
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":1}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(40, 40), at(41, 40)));
    editor.ok("commitBlockPaint", "[]");
    editor.ok("beginBlockPaint", r#"[{"tool":"break"}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(0, 10), at(1, 10)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.cell("world-2", 40, 40), 2, "the later key had made the cell its own: it keeps it");
    assert_eq!(editor.cell("world-2", 41, 40), 1, "where it still held the old value it takes the edit's");
    assert_eq!(editor.cell("world-2", 0, 10), 0, "a break carries where the block was still there");
    assert_eq!(editor.cell("world-2", 1, 10), 0);
    assert_eq!(editor.cell("world-2", 64, 1), 1, "what the edit did not touch is the later key's own");
    // A blank key is an empty world: a block placed on an empty cell carries into it; a block broken does not reach it (it held none).
    editor.ok("sheetInsertKey", &format!(r#"[["{BLOCK_LAYER}"],15,{{"blank":true}}]"#));
    let blank = editor.keys()[2].1.clone();
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":3}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(50, 50)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.cell(&blank, 50, 50), 3);
    editor.ok("beginBlockPaint", r#"[{"tool":"break"}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(63, 10)));
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.world(&blank).filled(), 1, "the blank key holds only what was placed over empty cells");
}

// ------------------------------------------------------------------ fill, clear, replace

#[test]
fn a_fill_takes_the_connected_cells_of_one_value_and_refuses_an_area_beyond_the_cap() {
    let mut editor = Editor::new();
    // A closed box of stone, 5 by 4 inside.
    editor.ok("beginBlockPaint", r#"[{"tool":"box","block":1}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(100, 100), at(106, 105)));
    editor.ok("commitBlockPaint", "[]");
    editor.ok("beginBlockPaint", r#"[{"tool":"box"}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(101, 101), at(105, 104)));
    editor.ok("commitBlockPaint", "[]");
    let before = editor.report().clone();
    let point = |x: i32, y: i32| (ORIGIN.0 + (x as f64 + 0.5) * CELL, ORIGIN.1 + (y as f64 + 0.5) * CELL);
    let (x, y) = point(103, 102);
    assert_eq!(editor.ok("fillBlocks", &format!(r#"[{{"x":{x},"y":{y},"block":2,"mode":"air"}}]"#)).get("result"), Some(&Value::Bool(true)));
    let world = editor.world("world-1");
    assert_eq!(world.read_rect(CellRect { x0: 101, y0: 101, x1: 105, y1: 104 }).unwrap(), vec![2; 20]);
    assert_eq!(world.get(Cell::new(100, 100)), 1, "the walls stay");
    assert_eq!(editor.cell("world-2", 103, 102), 2, "carried forward");
    editor.undo_redo(&before);
    // The walls themselves, one value joined by their sides.
    let (x, y) = point(100, 100);
    editor.ok("fillBlocks", &format!(r#"[{{"x":{x},"y":{y},"block":3}}]"#));
    assert_eq!(editor.cell("world-1", 106, 105), 3);
    // Air started on a block fills nothing; empty space open to the world is larger than the cap.
    assert_eq!(editor.ok("fillBlocks", &format!(r#"[{{"x":{x},"y":{y},"block":2,"mode":"air"}}]"#)).get("result"), Some(&Value::Bool(false)));
    let (x, y) = point(500, 500);
    let answer = editor.call("fillBlocks", &format!(r#"[{{"x":{x},"y":{y},"block":2}}]"#));
    assert_eq!(answer.get("error").and_then(Value::as_str), Some("errors.blocks.theAreaToFillIsTooLarge"));
    assert_eq!(answer.get("errorParams").map(text).as_deref(), Some(r#"{"cells":65536}"#));
}

#[test]
fn clear_empties_a_rectangle_or_a_whole_key_and_replace_swaps_one_block_for_another() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    editor.ok("clearBlocks", r#"[{"cells":{"x0":0,"y0":0,"x1":5,"y1":10}}]"#);
    let world = editor.world("world-1");
    assert_eq!((world.get(Cell::new(0, 10)), world.get(Cell::new(5, 5)), world.get(Cell::new(63, 10))), (0, 0, 1));
    editor.undo_redo(&before);
    editor.ok("undo", "[]");
    editor.tick = SECOND_KEY as f64;
    editor.ok("clearBlocks", r#"[{"all":true}]"#);
    assert_eq!(editor.world("world-2").filled(), 0, "the whole key");
    assert_eq!(editor.world("world-1").filled(), 5, "the key before keeps its blocks");
    editor.undo_redo(&before);
    editor.ok("undo", "[]");
    // Stone to grass in the key on show, carried forward; then water to stone in every key of the layer.
    editor.tick = 0.0;
    editor.ok("replaceBlocks", r#"[{"from":1,"to":3}]"#);
    assert_eq!(editor.cell("world-1", 63, 10), 3);
    assert_eq!(editor.cell("world-2", 0, 10), 3, "carried into the later key, which still held stone there");
    assert_eq!(editor.cell("world-2", 64, 1), 1, "a cell the edit did not change is the later key's own");
    // Grass gone from every key: the chunk two keys share is replaced once, and stays shared.
    editor.ok("replaceBlocks", r#"[{"from":{"id":"test:grass"},"to":null,"scope":"layer"}]"#);
    assert_eq!((editor.world("world-1").filled(), editor.world("world-2").filled()), (1, 2));
    assert!(editor.chunk_array("world-1", 0, 0).same_node(&editor.chunk_array("world-2", 0, 0)));
    assert_eq!(editor.refused("replaceBlocks", r#"[{"from":0,"to":1}]"#), "errors.blocks.chooseABlockToReplace");
    assert_eq!(editor.refused("replaceBlocks", r#"[{"from":{"id":"test:nothing","name":"N","data_url":"x","mean":[0,0,0,0]},"to":1}]"#), "errors.blocks.blockNotInPalette");
}

// ------------------------------------------------------------------ moving a selection

#[test]
fn a_selected_rectangle_moves_copies_and_flips_as_one_entry() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    // The two stones at (0, 10) and (1, 10), moved three cells right and one down (scene units rounded to whole cells).
    let began = editor.ok("beginBlockMove", r#"[{"cells":{"x0":0,"y0":10,"x1":1,"y1":10}}]"#);
    assert_eq!(began.get("result").map(text).as_deref(), Some(r#"{"x0":0,"y0":10,"x1":1,"y1":10}"#));
    let moved = editor.ok("updateBlockMove", &format!(r#"[{{"dx":{},"dy":{}}}]"#, 3.0 * CELL + 5.0, CELL - 6.0));
    assert_eq!(moved.get("result").map(text).as_deref(), Some(r#"{"x0":3,"y0":11,"x1":4,"y1":11}"#));
    assert!(editor.report().same_node(&before));
    let drawn = editor.drawn("world-1").unwrap();
    assert_eq!((drawn.get(Cell::new(0, 10)), drawn.get(Cell::new(3, 11))), (0, 1));
    let depth = editor.depth();
    editor.ok("commitBlockMove", "[]");
    assert_eq!(editor.depth(), depth + 1);
    let world = editor.world("world-1");
    assert_eq!(world.read_rect(CellRect { x0: 0, y0: 10, x1: 4, y1: 11 }).unwrap(), vec![0, 0, 0, 0, 0, 0, 0, 0, 1, 1]);
    assert_eq!(editor.cell("world-2", 3, 11), 1, "carried forward");
    assert_eq!(editor.ok("undo", "[]").get("status").and_then(Value::as_str), Some("ok"));
    assert_eq!(text(editor.report()), text(&before));
    // A copy, mirrored left to right, its empty cells clearing what they land on: the water at (5, 5) under the copy's gap.
    editor.ok("beginBlockMove", r#"[{"cells":{"x0":0,"y0":10,"x1":2,"y1":10},"copy":true,"whole":true,"flip":{"x":true}}]"#);
    editor.ok("updateBlockMove", &format!(r#"[{{"dx":{},"dy":{}}}]"#, 5.0 * CELL, -5.0 * CELL));
    editor.ok("commitBlockMove", "[]");
    let world = editor.world("world-1");
    assert_eq!(world.read_rect(CellRect { x0: 5, y0: 5, x1: 7, y1: 5 }).unwrap(), vec![0, 1, 1], "mirrored, and its empty cell cleared the water");
    assert_eq!(world.read_rect(CellRect { x0: 0, y0: 10, x1: 1, y1: 10 }).unwrap(), vec![1, 1], "a copy leaves its source");
    assert_eq!(editor.label(), "Copy blocks");
    // A cancelled move changes nothing.
    let depth = editor.depth();
    editor.ok("beginBlockMove", r#"[{"cells":{"x0":0,"y0":10,"x1":1,"y1":10}}]"#);
    editor.ok("updateBlockMove", r#"[{"dx":64,"dy":0}]"#);
    assert_eq!(editor.refused("updateBlockMove", r#"[{"dx":1e9,"dy":0}]"#), "errors.blocks.invalidBlockEdit", "an offset no world reaches");
    assert_eq!(editor.refused("updateBlockMove", &format!(r#"[{{"dx":{},"dy":0}}]"#, 70_000.0 * CELL)), "errors.blocks.outsideTheWorld");
    assert_eq!(editor.ok("updateBlockMove", "[{}]").get("result").map(text).as_deref(), Some(r#"{"x0":4,"y0":10,"x1":5,"y1":10}"#), "a refused update leaves the move where it was");
    assert_eq!(editor.ok("cancelBlockMove", "[]").get("result"), Some(&Value::Bool(true)));
    assert_eq!(editor.depth(), depth);
    assert_eq!(editor.cell("world-1", 4, 10), 0);
}

/// The steps of a gesture as the interface sends them (`Session::gesture_step`): its arguments alone, no view; the draft the stage
/// draws changes as a call's step changes it, a refused step leaves the gesture as it was, nothing is stored, published or recorded,
/// and the answer is the step's result alone.
#[test]
fn a_gesture_step_crosses_as_its_arguments_alone_and_changes_only_the_draft() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    let depth = editor.depth();
    let step = |editor: &mut Editor, method: &str, args: &str| parse(&editor.session.gesture_step(method, args));
    editor.ok("beginBlockPaint", &format!(r#"[{{"layer":"{BLOCK_LAYER}","tool":"place","block":1}}]"#));
    let painted = step(&mut editor, "updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(2, 3), at(3, 3)));
    assert_eq!(text(&painted), r#"{"status":"ok","result":true}"#, "the step's result alone");
    assert_eq!(text(&step(&mut editor, "updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(3, 5)))), r#"{"status":"ok","result":true}"#);
    let drawn = editor.drawn("world-1").expect("the stage draws the draft");
    for (x, y) in [(2, 3), (3, 3), (3, 4), (3, 5)] {
        assert_eq!(drawn.get(Cell::new(x, y)), 1, "({x}, {y}) is in the draft");
    }
    let refused = step(&mut editor, "updateBlockPaint", r#"[{"points":"nowhere"}]"#);
    assert_eq!(refused.get("error").and_then(Value::as_str), Some("errors.blocks.invalidBlockEdit"), "{}", text(&refused));
    assert!(editor.drawn("world-1").is_some_and(|after| after == drawn), "a refused step leaves the draft as it was");
    assert!(editor.report().same_node(&before) && editor.depth() == depth, "nothing is stored or recorded while the pointer moves");
    assert_eq!(step(&mut editor, "commitBlockPaint", "[]").get("status").and_then(Value::as_str), Some("unported"), "only steps cross so");
    editor.ok("commitBlockPaint", "[]");
    assert_eq!((editor.depth(), editor.cell("world-1", 3, 4)), (depth + 1, 1), "the commit lands the stroke as one entry");
    // A move's step answers the rectangle where it lands; one the grid refuses leaves the move where it was.
    editor.ok("beginBlockMove", r#"[{"cells":{"x0":0,"y0":10,"x1":1,"y1":10}}]"#);
    let moved = step(&mut editor, "updateBlockMove", &format!(r#"[{{"dx":{},"dy":{}}}]"#, 3.0 * CELL + 5.0, CELL - 6.0));
    assert_eq!(text(&moved), r#"{"status":"ok","result":{"x0":3,"y0":11,"x1":4,"y1":11}}"#);
    let outside = step(&mut editor, "updateBlockMove", &format!(r#"[{{"dx":{},"dy":0}}]"#, 70_000.0 * CELL));
    assert_eq!(outside.get("error").and_then(Value::as_str), Some("errors.blocks.outsideTheWorld"));
    assert_eq!(step(&mut editor, "updateBlockMove", "[{}]").get("result").map(text).as_deref(), Some(r#"{"x0":3,"y0":11,"x1":4,"y1":11}"#));
    // Without a gesture open a step changes nothing.
    editor.ok("cancelBlockMove", "[]");
    assert_eq!(text(&step(&mut editor, "updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(9, 9)))), r#"{"status":"ok","result":false}"#);
}

impl Editor {
    /// The name of the entry undo would take back.
    fn label(&mut self) -> String {
        let answer = self.call("undo", "[]");
        let label = answer.get("events").and_then(Value::elements).and_then(|events| events.iter().find_map(|event| event.get("label").and_then(Value::as_str).map(str::to_string))).unwrap_or_default();
        self.call("redo", "[]");
        label
    }
}

// ------------------------------------------------------------------ bringing in a world

#[test]
fn a_world_built_elsewhere_lands_over_the_key_as_one_entry_with_its_own_palette_turned_into_the_documents() {
    let mut editor = Editor::new();
    let before = editor.report().clone();
    // The build: its own palette of two blocks, one the document has (water), one it lacks (sand).
    let mut build = World::new();
    build.fill_rect(CellRect { x0: 200, y0: 0, x1: 263, y1: 63 }, 1).unwrap();
    build.set_cell(Cell::new(1, 10), 2).unwrap();
    let stored = build.to_stored();
    let at: Vec<String> = stored.at.iter().map(i32::to_string).collect();
    let cells: Vec<String> = stored.cells.iter().map(|chunk| format!("[{}]", chunk.cells().iter().map(u16::to_string).collect::<Vec<_>>().join(","))).collect();
    let world = format!(r#"{{"at":[{}],"cells":[{}]}}"#, at.join(","), cells.join(","));
    let blocks = format!(r#"[{{"id":"test:sand","name":"Sand","data_url":"{STONE_PNG}","mean":[200,190,120,255]}},{{"id":"test:water"}}]"#);
    let depth = editor.depth();
    let answer = editor.ok("importBlockWorld", &format!(r#"[{{"layer":"{BLOCK_LAYER}","world":{world},"blocks":{blocks}}}]"#));
    assert_eq!(answer.get("result"), Some(&Value::Bool(true)));
    assert_eq!(editor.depth(), depth + 1, "the palette and the world are one entry");
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), Some(4));
    assert_eq!(editor.cell("world-1", 230, 30), 4, "the build's own block 1 is the document's new sand");
    assert_eq!(editor.cell("world-1", 1, 10), 2, "its block 2 is the document's water");
    assert_eq!(editor.cell("world-1", 63, 10), 1, "its empty cells leave what is under them");
    assert_eq!(editor.cell("world-2", 230, 30), 4, "carried forward");
    editor.undo_redo(&before);
    editor.ok("undo", "[]");
    // The packed form, crossing beside the call's arguments; with `replace` the key holds the build alone.
    let view = editor.view();
    let answer = parse(&editor.session.call_with_world("importBlockWorld", r#"[{"replace":true}]"#, &view, &build.to_packed()));
    assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{}", text(&answer));
    assert_eq!(editor.world("world-1"), build, "the build alone");
    editor.opens();
    // What breaks a limit is refused, nothing changed.
    let mut damaged = build.to_packed();
    damaged.truncate(damaged.len() - 2);
    let answer = parse(&editor.session.call_with_world("importBlockWorld", "[{}]", &view, &damaged));
    assert_eq!(answer.get("error").and_then(Value::as_str), Some("errors.blocks.invalidBlockWorld"));
    let mut far = World::new();
    far.set_cell(Cell::new(0, 0), 7).unwrap();
    let answer = parse(&editor.session.call_with_world("importBlockWorld", "[{}]", &view, &far.to_packed()));
    assert_eq!(answer.get("error").and_then(Value::as_str), Some("errors.blocks.aCellHoldsABlockThePaletteLacks"), "a value the palette lacks");
    assert_eq!(editor.refused("importBlockWorld", r#"[{"world":{"at":[0,0],"cells":[[1]]}}]"#), "errors.blocks.invalidBlockWorld");
}

// ------------------------------------------------------------------ refusals and the history

#[test]
fn an_edit_is_refused_where_the_layer_cannot_take_it_and_undo_ends_an_open_gesture() {
    let mut editor = Editor::new();
    assert_eq!(editor.refused("beginBlockPaint", &format!(r#"[{{"layer":"{FIGURE_LAYER}","block":1}}]"#)), "errors.blocks.chooseABlockLayer");
    editor.ok("setLayerLocked", &format!(r#"["{BLOCK_LAYER}",true]"#));
    let answer = editor.call("beginBlockPaint", r#"[{"block":1}]"#);
    assert_eq!(answer.get("error").and_then(Value::as_str), Some("errors.blocks.showAndUnlockBeforeEditingBlocks"));
    assert_eq!(answer.path(&["errorParams", "name"]).and_then(Value::as_str), Some("Ground"));
    editor.ok("setLayerLocked", &format!(r#"["{BLOCK_LAYER}",false]"#));
    editor.ok("beginBlockPaint", r#"[{"block":1}]"#);
    let far = (styk_blocks::CELL_MAX as f64 + 5.0) * CELL;
    assert_eq!(editor.refused("updateBlockPaint", &format!(r#"[{{"points":[[{far},0]]}}]"#)), "errors.blocks.outsideTheWorld");
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(12, 12)));
    // Undo while the stroke is open takes the stroke and the entry before it.
    let depth = editor.depth();
    editor.ok("undo", "[]");
    assert_eq!(editor.depth(), depth - 1);
    assert_eq!(editor.ok("commitBlockPaint", "[]").get("result"), Some(&Value::Bool(false)), "the stroke went with the undo");
    assert_eq!(editor.cell("world-1", 12, 12), 0);
}

#[test]
fn an_entry_weighs_the_chunks_it_changed_and_stays_within_the_history_budget() {
    let mut editor = Editor::new();
    editor.ok("@historyLimits", "[80,1048576]");
    let size = |editor: &Editor| editor.session.history_checkpoint_worker().unwrap();
    // One cell in one chunk: the chunk before and after (16 KiB each as the store keeps 4,096 numbers), shared with the later key.
    let start = size(&editor);
    editor.ok("beginBlockPaint", r#"[{"block":2}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(3, 3)));
    editor.ok("commitBlockPaint", "[]");
    let one = size(&editor) - start;
    assert!((2.0 * 16384.0..3.0 * 16384.0).contains(&one), "a one-chunk edit weighs its chunk before and after, once: {one}");
    // A box over ten chunks weighs ten times as much, and a budget of a megabyte keeps only the last few such entries.
    for i in 0..12 {
        editor.ok("beginBlockPaint", &format!(r#"[{{"tool":"box","block":{}}}]"#, 1 + i % 3));
        editor.ok("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(0, 64 * 3), at(64 * 10 - 1, 64 * 3)));
        editor.ok("commitBlockPaint", "[]");
    }
    assert!(size(&editor) <= 1048576.0, "within the budget: {}", size(&editor));
    assert!(editor.depth() < 13, "the oldest entries went: {}", editor.depth());
}

// ------------------------------------------------------------------ measured

/// Milliseconds `run` takes.
fn timed<T>(run: impl FnOnce() -> T) -> (T, f64) {
    let started = std::time::Instant::now();
    let value = run();
    (value, started.elapsed().as_secs_f64() * 1000.0)
}

/// What editing a world of a million cells over twenty keys costs, against docs/BLOCKS.md ("Measured against": a paint step within
/// 0.3 ms, a commit within 5 ms with a patch under 2 KB, a 10,000-cell fill or its undo within 100 ms). Prints what it measures
/// (`cargo test -p styk-edit --test suite -- blocks_edit::measured --nocapture`) and asserts nothing about speed: the numbers are in
/// docs/engine/blocks.md. Takes a few seconds: it builds and opens the world, and brings in a second one of a million cells.
#[test]
fn measured_a_million_cells_over_twenty_keys() {
    let (tree, filled) = million_cells(20);
    let mut editor = Editor::on(tree);
    // Session::call is what a call costs the interface thread past the module's boundary: the view read, the command, the answer
    // (a paint step: Session::gesture_step, its arguments and its result).
    editor.ok("beginBlockPaint", r#"[{"tool":"place","block":2}]"#);
    let mut steps = Vec::new();
    for step in 0..200 {
        let (x, y) = (100 + step, 200 + step / 3);
        // A step crosses as the interface sends it: its arguments alone (`Session::gesture_step`).
        let (_, ms) = timed(|| editor.session.gesture_step("updateBlockPaint", &format!(r#"[{{"points":[{},{}]}}]"#, at(x, y), at(x + 1, y))));
        steps.push(ms);
    }
    steps.sort_by(f64::total_cmp);
    let (answer, commit_ms) = timed(|| editor.call("commitBlockPaint", "[]"));
    let patch = text(answer.get("patch").unwrap()).len();
    let whole = text(&answer).len();
    // A pocket of air 100 cells square cut into the stone, then filled with water: 10,000 cells, carried into the nineteen later keys.
    editor.ok("clearBlocks", r#"[{"cells":{"x0":400,"y0":500,"x1":499,"y1":599}}]"#);
    let (x, y) = (ORIGIN.0 + 450.5 * CELL, ORIGIN.1 + 550.5 * CELL);
    let (fill, fill_ms) = timed(|| editor.call("fillBlocks", &format!(r#"[{{"x":{x},"y":{y},"block":2,"mode":"air"}}]"#)));
    assert_eq!(fill.get("result"), Some(&Value::Bool(true)), "{}", text(&fill));
    assert_eq!(editor.world("world-20").read_rect(CellRect { x0: 400, y0: 500, x1: 499, y1: 599 }).unwrap(), vec![2; 10_000]);
    let (_, undo_ms) = timed(|| editor.call("undo", "[]"));
    let (_, redo_ms) = timed(|| editor.call("redo", "[]"));
    // A build of a million cells brought in over the first key, crossing in the packed form.
    let mut builder = styk_blocks::Builder::new();
    for y in 0..1000 {
        builder.push_run(Cell::new(0, y), 1000, 1 + (y % 3) as u16).unwrap();
    }
    let build = builder.finish();
    let packed = build.to_packed();
    let view = editor.view();
    let (imported, import_ms) = timed(|| parse(&editor.session.call_with_world("importBlockWorld", "[{}]", &view, &packed)));
    assert_eq!(imported.get("result"), Some(&Value::Bool(true)), "{}", text(&imported));
    let import_patch = text(imported.get("patch").unwrap()).len();
    let (_, import_undo_ms) = timed(|| editor.call("undo", "[]"));
    println!(
        "a million cells ({filled} filled) over 20 keys: a paint step {:.3} ms (median of 200; slowest {:.3}), its commit {commit_ms:.2} ms \
         (patch {patch} bytes, answer {whole} bytes); a 10,000-cell fill {fill_ms:.1} ms, its undo {undo_ms:.1} ms, redo {redo_ms:.1} ms; \
         a million cells brought in ({} bytes packed) {import_ms:.1} ms (patch {import_patch} bytes), its undo {import_undo_ms:.1} ms",
        steps[steps.len() / 2],
        steps[steps.len() - 1],
        packed.len()
    );
}

#[test]
fn a_gesture_begun_over_an_open_one_lands_it_first_and_a_refused_box_keeps_its_corners() {
    let mut editor = Editor::new();
    let depth = editor.depth();
    editor.ok("beginBlockPaint", r#"[{"block":1}]"#);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(6, 6)));
    // The pointer went up without a commit: the next press lands the stroke first, and draws over what it left.
    editor.ok("beginBlockPaint", r#"[{"block":2}]"#);
    assert_eq!(editor.depth(), depth + 1);
    assert_eq!(editor.cell("world-1", 6, 6), 1);
    editor.ok("updateBlockPaint", &format!(r#"[{{"points":[{}]}}]"#, at(7, 6)));
    let drawn = editor.drawn("world-1").unwrap();
    assert_eq!((drawn.get(Cell::new(6, 6)), drawn.get(Cell::new(7, 6))), (1, 2));
    editor.ok("cancelBlockPaint", "[]");
    // A box the grid refuses (spread over more chunks than a key holds) leaves the box as it was.
    editor.ok("beginBlockPaint", r#"[{"tool":"box","block":1}]"#);
    let small = format!(r#"[{{"corners":[{},{}]}}]"#, at(0, 0), at(2, 2));
    editor.ok("updateBlockPaint", &small);
    assert_eq!(editor.refused("updateBlockPaint", &format!(r#"[{{"corners":[{},{}]}}]"#, at(0, 0), at(64 * 40, 64 * 40))), "errors.blocks.tooManyBlocksInAKey");
    let again = editor.ok("updateBlockPaint", &small);
    assert_eq!(again.path(&["blockGesture", "rect"]).map(text).as_deref(), Some(r#"{"x0":0,"y0":0,"x1":2,"y1":2}"#));
    assert_eq!(editor.drawn("world-1").unwrap().get(Cell::new(2, 2)), 1);
    editor.ok("commitBlockPaint", "[]");
    assert_eq!(editor.cell("world-1", 2, 2), 1);
}

// ------------------------------------------------------------------ breaking and placing as effects (docs/BLOCKS.md "Breaking, placing and drops")

impl Editor {
    /// The effect clips of the document.
    fn clips(&self) -> Vec<Value> {
        self.report().path(&["_styk", "vfxClips", "clips"]).and_then(Value::elements).map(|e| e.iter().collect()).unwrap_or_default()
    }

    /// What the engine's Break and Place effects draw at `tick`, from the document as it is.
    fn effect_sprites(&self, tick: f64) -> Vec<styk_eval::vfx::blocks::Sprite> {
        let doc = styk_eval::from_value(self.report(), "blocks").unwrap();
        let mut out = Vec::new();
        styk_eval::vfx::blocks::draw(&doc, BLOCK_LAYER, tick, &|_| None, &mut out);
        out
    }
}

const CRACKS: &str = r#"{"id":"effect/cracks","name":"Cracks","data_url":"data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=","frames":1,"frametime":1,"mean":[0,0,0,0]}"#;

#[test]
fn promotion_is_an_atomic_undoable_transfer_not_a_second_copy_or_a_clip() {
    let mut editor = Editor::new();
    editor.tick = 2.0;
    let before = editor.report().clone();
    let depth = editor.depth();
    assert_eq!(editor.refused("convertBlockEntity", r#"[{"x":1,"y":10,"expected":2}]"#), "errors.blocks.invalidBlockEdit");
    assert_eq!(editor.refused("convertBlockEntity", &format!(r#"[{{"x":1,"y":10,"cracks":{CRACKS}}}]"#)), "errors.blocks.invalidBlockEdit");
    let cracks = CRACKS.replace(r#""frames":1"#, r#""frames":10"#);
    let response = editor.ok("convertBlockEntity", &format!(r#"[{{"x":1,"y":10,"cracks":{cracks}}}]"#));
    assert_eq!(editor.depth(), depth + 1);
    let object = response.get("result").unwrap();
    assert_eq!(object.get("root_x").and_then(Value::as_f64), Some(-8.0));
    assert_eq!(object.get("root_y").and_then(Value::as_f64), Some(176.0));
    assert_eq!(object.path(&["_stykBlock", "progress"]).and_then(Value::as_f64), Some(0.0));
    assert_eq!(editor.cell("world-1", 1, 10), 1);
    assert_eq!(editor.cell(&editor.keys()[1].1, 1, 10), 0);
    assert_eq!(editor.cell("world-2", 1, 10), 0);
    assert!(editor.clips().is_empty());
    editor.undo_redo(&before);
    // Conversion changes the selected layer. Send the test's fixed block-layer selection
    // first so it is not itself a change during the no-op below.
    editor.ok("selectSheetLayer", &format!(r#"["{BLOCK_LAYER}"]"#));
    assert_eq!(editor.refused("convertBlockEntity", r#"[{"x":1,"y":10}]"#), "errors.blocks.nothingToBreakHere");
}

#[test]
fn an_animated_break_makes_its_clip_and_the_key_where_the_block_leaves_in_one_step() {
    let mut editor = Editor::new();
    // Auto key off: the effect's key is made all the same, where the cracks end.
    editor.tick = 2.0;
    let before = editor.report().clone();
    let depth = editor.depth();
    let answer = editor.ok("addBlockEffect", &format!(r#"[{{"kind":"break","length":5,"cells":{{"x0":1,"y0":10,"x1":1,"y1":10}},"cracks":{CRACKS}}}]"#));
    assert_eq!(editor.depth(), depth + 1, "the clip, the key and the cracks are one entry");
    assert_eq!(answer.get("result").and_then(Value::array_len), Some(1), "one clip: {}", text(&answer));
    let keys = editor.keys();
    assert_eq!(keys.iter().map(|(tick, _)| *tick).collect::<Vec<_>>(), [0.0, 7.0, SECOND_KEY as f64], "a key where the cracks end");
    assert_eq!(editor.cell(&keys[1].1, 1, 10), 0, "the block has left there");
    assert_eq!(editor.cell("world-1", 1, 10), 1, "and is still there before it");
    assert_eq!(editor.cell("world-2", 1, 10), 0, "carried into the later key, which still held it");
    let clips = editor.clips();
    assert_eq!(clips.len(), 1);
    let clip = &clips[0];
    assert_eq!(text(clip.get("target").unwrap()), format!(r#"{{"kind":"layer","id":"{BLOCK_LAYER}"}}"#));
    assert_eq!((clip.get("start").and_then(Value::as_f64), clip.get("duration").and_then(Value::as_f64)), (Some(2.0), Some(5.0 + 14.0 + 36.0)), "the cracks, the pieces and the drop");
    for layer in [FIGURE_LAYER, BLOCK_LAYER, "scene"] {
        let end = editor.report().path(&["_styk", "layerSheet", "tracks", layer, "end"]).and_then(Value::as_f64);
        assert_eq!(end, Some(57.0), "{layer}: a clip past the animation's end lengthens every layer, the figure that collects the drop's too");
    }
    let effect = clip.get("effects").unwrap().item(0).unwrap();
    assert_eq!(effect.get("type").and_then(Value::as_str), Some("blockBreak"));
    let params = effect.get("params").unwrap();
    for (key, value) in [("x", 1.0), ("y", 10.0), ("width", 1.0), ("height", 1.0), ("pieces", 16.0), ("drop", 1.0), ("collector", 0.0)] {
        assert_eq!(params.get(key).and_then(Value::as_f64), Some(value), "{key}");
    }
    let palette = editor.report().path(&["_styk", "blockPalette"]).unwrap();
    assert_eq!(palette.item(palette.array_len().unwrap() - 1).unwrap().get("id").and_then(Value::as_str), Some("effect/cracks"), "the cracks joined the palette");
    // What the engine draws of it: cracks until the key, then the stone's pieces and its drop.
    let cracks = editor.effect_sprites(3.0);
    assert_eq!(cracks.len(), 1);
    assert!(matches!(cracks[0].picture, styk_eval::vfx::blocks::Picture::Cracks { .. }));
    assert_eq!(editor.effect_sprites(7.0).len(), 17);
    assert!(editor.effect_sprites(57.0).is_empty(), "nothing after the clip");
    editor.undo_redo(&before);
    // A second Break brings no second copy of the cracks.
    let count = editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len);
    editor.tick = 12.0;
    editor.uuids = 100;
    editor.ok("addBlockEffect", &format!(r#"[{{"kind":"break","length":3,"drop":false,"cells":[{{"x0":0,"y0":10,"x1":0,"y1":10}},{{"x0":63,"y0":10,"x1":63,"y1":10}}],"cracks":{CRACKS}}}]"#));
    assert_eq!(editor.report().path(&["_styk", "blockPalette"]).and_then(Value::array_len), count);
    let clips = editor.clips();
    assert_eq!(clips.len(), 3, "one clip a rectangle");
    assert_eq!(clips[2].get("duration").and_then(Value::as_f64), Some(3.0 + 14.0), "without a drop");
    let last = editor.keys().last().unwrap().clone();
    assert_eq!((last.0, editor.cell(&last.1, 0, 10), editor.cell(&last.1, 63, 10)), (15.0, 0, 0));
}

#[test]
fn an_animated_place_makes_its_clip_and_the_key_where_the_block_arrives_in_one_step() {
    let mut editor = Editor::new();
    editor.tick = 3.0;
    let before = editor.report().clone();
    editor.ok("addBlockEffect", r#"[{"kind":"place","length":3,"block":2,"puff":true,"cells":{"x0":40,"y0":40,"x1":41,"y1":40}}]"#);
    let keys = editor.keys();
    assert_eq!(keys.iter().map(|(tick, _)| *tick).collect::<Vec<_>>(), [0.0, 6.0, SECOND_KEY as f64]);
    assert_eq!((editor.cell(&keys[1].1, 40, 40), editor.cell(&keys[1].1, 41, 40), editor.cell("world-1", 40, 40)), (2, 2, 0));
    let clip = editor.clips().remove(0);
    assert_eq!((clip.get("start").and_then(Value::as_f64), clip.get("duration").and_then(Value::as_f64)), (Some(3.0), Some(3.0 + 8.0)));
    let effect = clip.get("effects").unwrap().item(0).unwrap();
    let params = effect.get("params").unwrap();
    assert_eq!([params.get("width"), params.get("height"), params.get("puff")].map(|v| v.and_then(Value::as_f64)), [Some(2.0), Some(1.0), Some(1.0)]);
    // The two blocks grow into their cells until the key, where they overshoot, then puff.
    assert_eq!(editor.effect_sprites(3.0).len(), 2);
    assert_eq!(editor.effect_sprites(6.0).len(), 2 + 12, "on the key: both blocks, and both puffs");
    editor.undo_redo(&before);
}

#[test]
fn an_animated_break_or_place_is_refused_where_it_cannot_be_made() {
    let mut editor = Editor::new();
    let cell = |x: i32, y: i32| format!(r#""cells":{{"x0":{x},"y0":{y},"x1":{x},"y1":{y}}}"#);
    assert_eq!(editor.refused("addBlockEffect", &format!(r#"[{{"kind":"break",{}}}]"#, cell(30, 30))), "errors.blocks.nothingToBreakHere");
    assert_eq!(editor.refused("addBlockEffect", &format!(r#"[{{"kind":"place",{}}}]"#, cell(30, 30))), "errors.blocks.chooseABlockToPlace");
    assert_eq!(editor.refused("addBlockEffect", &format!(r#"[{{"kind":"place","block":1,{}}}]"#, cell(0, 10))), "errors.blocks.theseCellsHoldThisBlock");
    assert_eq!(editor.refused("addBlockEffect", r#"[{"kind":"break","cells":{"x0":0,"y0":10,"x1":8,"y1":10}}]"#), "errors.blocks.effectCellsTooMany");
    assert_eq!(editor.refused("addBlockEffect", &format!(r#"[{{"kind":"break","length":0,{}}}]"#, cell(0, 10))), "errors.blocks.effectLengthOutOfRange");
    assert_eq!(editor.refused("addBlockEffect", &format!(r#"[{{"kind":"break","layer":"{FIGURE_LAYER}",{}}}]"#, cell(0, 10))), "errors.blocks.chooseABlockLayer");
    // A block layer takes only its own effects, and they go on no other target.
    assert_eq!(editor.refused("addVfxClip", &format!(r#"[{{"kind":"layer","id":"{BLOCK_LAYER}"}},"glow",{{}}]"#)), "errors.blocks.blockLayersTakeOnlyTheirEffects");
    assert_eq!(editor.refused("addVfxClip", r#"[{"kind":"figure","uid":1},"blockBreak",{}]"#), "errors.blocks.chooseABlockLayer");
}

#[test]
fn a_block_effects_clip_is_edited_copied_and_pasted_as_any_clip_and_never_moves_its_key() {
    let mut editor = Editor::new();
    editor.tick = 2.0;
    let answer = editor.ok("addBlockEffect", r#"[{"kind":"break","length":5,"cells":{"x0":1,"y0":10,"x1":1,"y1":10}}]"#);
    let id = answer.get("result").unwrap().item(0).unwrap();
    let id = text(&id);
    let keys = editor.keys();
    editor.ok("setVfxClip", &format!(r#"[{id},{{"start":4}}]"#));
    editor.ok("setVfxClipParameters", &format!(r#"[{id},"{}",{{"pieces":4,"drop":0}},{{}}]"#, editor.clips()[0].get("effects").unwrap().item(0).unwrap().get("id").and_then(Value::as_str).unwrap()));
    assert_eq!(editor.keys(), keys, "the key stays where it was");
    assert_eq!(editor.effect_sprites(7.0).len(), 4, "the cracks now take three frames, then four pieces and no drop");
    editor.uuids = 100;
    editor.ok("duplicateVfxClip", &format!("[{id}]"));
    assert_eq!(editor.clips().len(), 2);
    assert_eq!(text(editor.clips()[1].get("target").unwrap()), format!(r#"{{"kind":"layer","id":"{BLOCK_LAYER}"}}"#));
    // A copy after the key finds the cell empty already and draws nothing.
    let copy_start = editor.clips()[1].get("start").and_then(Value::as_f64).unwrap();
    assert!(copy_start > 7.0);
    assert!(editor.effect_sprites(copy_start + 1.0).is_empty(), "the copy, after the key, finds the cell empty");
}
