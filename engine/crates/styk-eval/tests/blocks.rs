//! Block layers read into typed views (docs/engine/blocks.md, "The document's side"): a layer's settings, the palette with each
//! block's picture interned in the document's images, the worlds as `styk_blocks::World`s whose chunks are read once per stored
//! array, the carriers, and what is released with the document. Nothing of a block layer is drawn yet, and a document that has one
//! evaluates and encodes as any other. The document is made by the test (`support/blocks.rs`): nothing of any game.

use std::sync::Arc;

use styk_blocks::{Cell, ChunkKey};
use styk_doc::Value;
use styk_eval::blocks::BlockLayer;
use styk_eval::doc::Document;
use styk_eval::load::Loader;

#[path = "support/blocks.rs"]
mod support;
use support::*;

fn load(tree: &Value) -> Document {
    styk_eval::from_value(tree, "blocks").expect("the document converts")
}

fn world<'a>(doc: &'a Document, id: &str) -> &'a styk_blocks::World {
    &doc.block_worlds.get(id).unwrap_or_else(|| panic!("world {id}")).world
}

#[test]
fn a_block_layer_its_palette_its_worlds_and_its_carriers_read_into_typed_views() {
    let doc = load(&tree());
    assert!(doc.notes.is_empty(), "{:?}", doc.notes);
    let layers = doc.layers.as_ref().unwrap();
    assert_eq!(layers.block_layer(BLOCK_LAYER), Some(&BlockLayer { cell: 16, origin: [-32, 8], darken: 0.25, tint: Some([0x33, 0x66, 0x99]) }));
    assert_eq!(layers.block_layer(FIGURE_LAYER), None, "a figure layer has no block settings");
    let grid = layers.block_layer(BLOCK_LAYER).unwrap().grid();
    assert_eq!(grid.cell_at(-32.0, 8.0), Some(Cell::new(0, 0)), "the grid starts at the layer's origin");

    let palette = &doc.block_palette;
    assert_eq!(palette.iter().map(|b| &*b.id).collect::<Vec<_>>(), ["test:stone", "test:water", "test:grass"]);
    let water = &palette[1];
    assert_eq!((water.frames, water.frametime, &*water.order), (4, 2, &[0, 1, 2, 3, 2, 1][..]));
    assert_eq!((water.tint, water.mean, &*water.name), (Some([0x33, 0x66, 0xcc]), [40, 80, 170, 180], "Water"));
    assert_eq!((palette[0].tint, palette[2].tint), (None, None));
    let image = |at: usize| palette[at].image.expect("the picture is in the document's images");
    assert_eq!(image(0), image(2), "one picture that two blocks show is one image");
    assert_ne!(image(0), image(1));
    assert!(doc.images[image(1) as usize].bytes.starts_with(&[137, 80, 78, 71]), "the picture's bytes, ready to decode");

    let a = world(&doc, "world-1");
    for (x, y, value) in WORLD_A {
        assert_eq!(a.get(Cell::new(x, y)), value, "world 1 at ({x}, {y})");
    }
    assert_eq!(a.filled(), WORLD_A.len() as u64);
    let b = world(&doc, "world-2");
    assert_eq!(b.get(Cell::new(64, 1)), 1);
    assert_eq!(b.get(Cell::new(-64, 128)), 0, "world 2 lacks world 1's second chunk");
    assert_eq!(&*doc.block_worlds["world-2"].layer, BLOCK_LAYER);
    assert_eq!(doc.figure(CARRIER_A).unwrap().block_world.as_deref(), Some("world-1"));
    assert_eq!(doc.figure(CARRIER_B).unwrap().block_world.as_deref(), Some("world-2"));
    assert_eq!(doc.figure(1).unwrap().block_world, None);
}

#[test]
fn worlds_that_store_one_chunk_hold_one_typed_chunk() {
    let doc = load(&tree());
    let key = ChunkKey::new(0, 0);
    assert!(Arc::ptr_eq(world(&doc, "world-1").chunk(key).unwrap(), world(&doc, "world-2").chunk(key).unwrap()), "keys that share a chunk share it typed");
    // Read from a file, the two arrays are two arrays: each is read, and they hold the same cells.
    let doc = load(&styk_doc::json::parse(document().as_bytes()).unwrap());
    let (a, b) = (world(&doc, "world-1").chunk(key).unwrap(), world(&doc, "world-2").chunk(key).unwrap());
    assert!(!Arc::ptr_eq(a, b) && a == b);
}

#[test]
fn an_edit_reads_only_the_world_it_replaced_and_its_new_chunks() {
    let mut loader = Loader::new();
    let mut tree = tree();
    let first = loader.document(&tree, "blocks").unwrap();
    let second = loader.document(&tree, "blocks").unwrap();
    assert!(Arc::ptr_eq(&first.block_worlds["world-1"], &second.block_worlds["world-1"]), "an unchanged record keeps its view");
    assert!(Arc::ptr_eq(&first.block_palette, &second.block_palette), "an unchanged palette keeps its view");
    // A change to world 2's record that keeps its arrays (a field this build does not know) reads the record again and no chunk.
    edit(&mut tree, &["_styk", "blockWorlds", "world-2"]).set("futureField", Value::Num(3.0));
    let third = loader.document(&tree, "blocks").unwrap();
    assert!(Arc::ptr_eq(&first.block_worlds["world-1"], &third.block_worlds["world-1"]));
    assert!(!Arc::ptr_eq(&first.block_worlds["world-2"], &third.block_worlds["world-2"]));
    for key in [ChunkKey::new(0, 0), ChunkKey::new(1, 0)] {
        assert!(Arc::ptr_eq(world(&first, "world-2").chunk(key).unwrap(), world(&third, "world-2").chunk(key).unwrap()), "chunk {key:?} is not read again");
    }
    // Adding a block reads the palette's new entry alone.
    let block = styk_doc::json::parse(format!(r#"{{"id":"test:sand","name":"Sand","data_url":"{STONE_PNG}","frames":1,"frametime":1,"mean":[200,190,120,255]}}"#).as_bytes()).unwrap();
    let mut palette = tree.path(&["_styk", "blockPalette"]).unwrap().as_arr().unwrap().to_vec();
    palette.push(block);
    edit(&mut tree, &["_styk"]).set("blockPalette", Value::array(palette));
    let fourth = loader.document(&tree, "blocks").unwrap();
    assert_eq!(fourth.block_palette.len(), 4);
    assert_eq!(fourth.block_palette[3].image, fourth.block_palette[0].image, "the same picture is the same image");
    assert!(!Arc::ptr_eq(&third.block_palette, &fourth.block_palette));
}

#[test]
fn the_views_of_a_document_are_released_with_it() {
    let mut loader = Loader::new();
    {
        let tree = tree();
        let doc = loader.document(&tree, "blocks").unwrap();
        assert_eq!(loader.cached_block_records(), [3, 2, 3, 1], "three stored chunks (one shared), two worlds, three blocks, a palette");
        drop(doc);
        loader.release_unused();
        assert_eq!(loader.cached_block_records(), [3, 2, 3, 1], "the tree still holds the records");
    }
    loader.release_unused();
    assert_eq!(loader.cached_block_records(), [0, 0, 0, 0], "nothing is held once the document is gone");
}

#[test]
fn an_animated_block_shows_its_frames_in_their_order_at_the_game_tick_rate() {
    let doc = load(&tree());
    let water = &doc.block_palette[1];
    // Two game ticks a frame: a tenth of a second.
    let frames: Vec<u32> = [0.0, 0.05, 0.1, 0.25, 0.35, 0.5, 0.6, 0.65].iter().map(|&t| water.frame_at(t)).collect();
    assert_eq!(frames, [0, 0, 1, 2, 3, 1, 0, 0]);
    assert_eq!(doc.block_palette[0].frame_at(12.3), 0, "a still block has one frame");
}

#[test]
fn a_world_that_cannot_be_read_is_left_out_with_a_note() {
    for (damage, why) in [
        (r#"{"version":1,"layer":"layer-2","at":[0,0],"cells":[[1,2]]}"#, "4096"),
        (r#"{"version":1,"layer":"layer-2","at":[0,0,1,0],"cells":[]}"#, "places 2 chunks"),
        (r#"{"version":1,"layer":"layer-2","at":[1,0,0,0],"cells":[]}"#, "out of order"),
        (r#"{"version":1,"layer":"layer-2","at":[0,5000],"cells":[[0]]}"#, "outside the world"),
        (r#"{"version":2,"layer":"layer-2","at":[],"cells":[]}"#, "version"),
        (r#"{"version":1,"at":[],"cells":[]}"#, "no layer"),
        (r#"7"#, "version"),
    ] {
        let mut tree = tree();
        edit(&mut tree, &["_styk", "blockWorlds"]).set("world-3", styk_doc::json::parse(damage.as_bytes()).unwrap());
        let doc = load(&tree);
        assert!(!doc.block_worlds.contains_key("world-3"), "{damage}");
        assert!(doc.notes.iter().any(|note| note.contains("world-3") && note.contains(why)), "{damage}: {:?}", doc.notes);
        assert!(doc.block_worlds.contains_key("world-1"), "the others are read");
    }
    let mut tree = tree();
    let cells = tree.path(&["_styk", "blockWorlds", "world-1", "cells"]).unwrap().item(0).unwrap().numbers().unwrap();
    let mut high = cells.clone();
    high[0] = 5000.0;
    edit(&mut tree, &["_styk", "blockWorlds", "world-1"]).set("cells", Value::array(vec![Value::nums(&high), Value::nums(&cells)]));
    let doc = load(&tree);
    assert!(!doc.block_worlds.contains_key("world-1") && doc.notes.iter().any(|n| n.contains("world-1")), "{:?}", doc.notes);
}

#[test]
fn a_layer_with_block_settings_that_do_not_make_sense_is_read_as_a_layer_without_them() {
    let mut tree = tree();
    edit(&mut tree, &["_styk", "layers", "byId", BLOCK_LAYER, "blocks"]).set("cell", Value::Num(3.0));
    let doc = load(&tree);
    assert_eq!(doc.layers.as_ref().unwrap().block_layer(BLOCK_LAYER), None);
}

#[test]
fn parallax_moves_a_block_layer_by_its_layer() {
    let doc = load(&tree());
    let prepared = styk_eval::prepare(doc);
    let frame = prepared.evaluate(0.0);
    let camera = styk_eval::doc::Camera { x: 100.0, y: 40.0, is_default: false, ..Default::default() };
    let parallax = styk_eval::parallax::resolve(&prepared.doc, &frame, Some(&camera)).expect("the block layer follows half the camera");
    assert_eq!(parallax.of_layer(BLOCK_LAYER), [50.0, 20.0]);
    assert_eq!(parallax.of_layer(FIGURE_LAYER), [0.0, 0.0]);
}

#[test]
fn a_document_with_block_layers_evaluates_and_encodes_and_draws_no_cell_yet() {
    let doc = load(&tree());
    let assets = styk_eval::assets::Assets::build(&doc);
    let prepared = styk_eval::prepare(doc);
    for tick in [0.0, 5.0, SECOND_KEY as f64, 19.0] {
        let frame = prepared.evaluate(tick);
        let carriers = frame.objects.iter().filter(|o| prepared.doc.figure(o.figure).is_some_and(|f| f.block_world.is_some())).count();
        assert_eq!(carriers, 1, "one carrier shows the world at tick {tick}");
        let scene = styk_eval::geometry::build(&prepared.doc, &frame);
        let list = styk_eval::drawlist::encode(&prepared.doc, &assets, &scene);
        assert!(list.prims.len() < 16, "no cell is drawn: {} records at tick {tick}", list.prims.len());
    }
}
