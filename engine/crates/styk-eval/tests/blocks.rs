//! Block layers read into typed views (docs/engine/blocks.md, "The document's side"): a layer's settings, the palette with each
//! block's picture interned in the document's images, the worlds as `styk_blocks::World`s whose chunks are read once per stored
//! array, the carriers, and what is released with the document; and drawn ("Drawn"): one `K_BLOCKS` record a chunk in the
//! carrier's place, the typed view's chunks handed to the list, the palette's rows once a list, animated by the tick, under the
//! layer's shade, parallax, drags, movieclips and the session's drafts. The document is made by the test (`support/blocks.rs`):
//! nothing of any game.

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
    assert!(!doc.figure(CARRIER_A).unwrap().is_direct_drawable(), "the plain fast path would skip the block layer");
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
fn a_document_with_block_layers_shows_one_carrier_a_key() {
    let doc = load(&tree());
    let prepared = styk_eval::prepare(doc);
    for tick in [0.0, 5.0, SECOND_KEY as f64, 19.0] {
        let frame = prepared.evaluate(tick);
        let carriers = frame.objects.iter().filter(|o| prepared.doc.figure(o.figure).is_some_and(|f| f.block_world.is_some())).count();
        assert_eq!(carriers, 1, "one carrier shows the world at tick {tick}");
    }
}

#[test]
fn block_reads_match_the_stage_at_holds_key_boundaries_and_outside_the_track() {
    let prepared = styk_eval::prepare(load(&tree()));
    let carrier = |frame: &styk_eval::eval::Frame| {
        frame.objects.iter().find(|o| o.uid == CARRIER_UID).map(|o| o.figure)
    };
    for tick in [-1.0, 0.0, 4.5, 9.999, SECOND_KEY as f64, 19.999, 20.0, 21.0] {
        let stage = prepared.evaluate(tick);
        let local = prepared.block_query_frame(BLOCK_LAYER, tick, false);
        assert!(local.objects.len() <= 1, "the other layer is not needed to pick a cell");
        assert_eq!(carrier(&local), carrier(&stage), "carrier at {tick}");
        let camera = prepared.block_query_frame(BLOCK_LAYER, tick, true);
        assert_eq!(carrier(&camera), carrier(&stage));
        assert_eq!(camera.parallax, stage.parallax, "camera at {tick}");
    }
}

// Drawn: what the encoder makes of the test document's block layer (docs/engine/blocks.md, "Drawn").

use styk_eval::assets::Assets;
use styk_draw::BlockRow;
use styk_eval::drawlist::{DrawList, Ghost, Overrides, Prim};
use styk_eval::eval::Prepared;

fn prepared() -> (Prepared, Assets) {
    let doc = load(&tree());
    let assets = Assets::build(&doc);
    (styk_eval::prepare(doc), assets)
}

fn encode_at(prepared: &Prepared, assets: &Assets, tick: f64, overrides: Overrides<'_>) -> DrawList {
    let frame = prepared.evaluate(tick);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    styk_eval::drawlist::encode_with(&prepared.doc, assets, &scene, &Overrides { tick, ..overrides })
}

fn blocks_of(list: &DrawList) -> Vec<(usize, styk_draw::Blocks, Prim)> {
    list.prims.iter().enumerate().filter_map(|(at, p)| p.blocks().map(|b| (at, b, *p))).collect()
}

/// The scene rectangle a record's chunk covers, `[x0, y0, x1, y1]`.
fn chunk_rect(b: &styk_draw::Blocks) -> [f32; 4] {
    let c = b.corners();
    [c[0][0], c[0][1], c[3][0], c[3][1]]
}

#[test]
fn a_carrier_draws_one_record_for_each_chunk_of_its_world_in_its_place() {
    let (prepared, assets) = prepared();
    let list = encode_at(&prepared, &assets, 0.0, Overrides::default());
    let records = blocks_of(&list);
    assert_eq!(records.len(), 2, "world 1 holds two chunks");
    let at: Vec<[f32; 2]> = records.iter().map(|(_, b, _)| b.at).collect();
    assert_eq!(at, [[0.0, 0.0], [-1.0, 2.0]], "in the stored order");
    for (_, b, _) in &records {
        assert_eq!((b.o, b.u, b.v), ([-32.0, 8.0], [1024.0, 0.0], [0.0, 1024.0]), "the grid's corner and a chunk of 64 cells of 16 units");
        assert_eq!(b.count, 3, "the palette's size");
        assert_eq!(b.mean_below, styk_draw::BLOCK_MEAN_BELOW);
    }
    // Cell (x, y) of the world lies where the grid puts it: the record's quad is the chunk's square.
    let grid = prepared.doc.layers.as_ref().unwrap().block_layer(BLOCK_LAYER).unwrap().grid();
    for (_, b, _) in &records {
        let square = grid.chunk_rect(ChunkKey::new(b.at[0] as i32, b.at[1] as i32));
        assert_eq!(chunk_rect(b), [square.x as f32, square.y as f32, (square.x + square.w) as f32, (square.y + square.h) as f32]);
    }
    // The chunks are the typed view's own arrays, each once.
    let world = world(&prepared.doc, "world-1");
    assert_eq!(list.blocks.len(), 2);
    for (_, b, _) in &records {
        let chunk = world.chunk(ChunkKey::new(b.at[0] as i32, b.at[1] as i32)).unwrap();
        assert_eq!(list.blocks[b.chunk as usize].key(), Arc::as_ptr(chunk) as *const u8 as usize, "handed over, not copied");
        assert_eq!(list.blocks[b.chunk as usize].cells(), &chunk.cells()[..]);
    }
}

#[test]
fn the_records_carry_the_layers_shade_and_the_palette_once() {
    let (prepared, assets) = prepared();
    let list = encode_at(&prepared, &assets, 0.0, Overrides::default());
    let records = blocks_of(&list);
    // Darken 0.25 of tint #336699: each channel three quarters of the tint, rounded; opaque.
    let shade = [(0x33 as f64 * 0.75).round() as u32, (0x66 as f64 * 0.75).round() as u32, (0x99 as f64 * 0.75).round() as u32];
    for (_, _, p) in &records {
        assert_eq!(p.color, shade[0] | shade[1] << 8 | shade[2] << 16 | 255 << 24);
        assert_eq!(p.kind, styk_draw::K_BLOCKS, "no onion tint");
    }
    let palette = records[0].1.palette;
    assert!(records.iter().all(|(_, b, _)| b.palette == palette), "the world's records share one palette");
    let row = |n: u32| BlockRow::read(&list.paints, palette + n * styk_draw::BLOCK_ROWS).expect("three rows a block");
    let place = |n: usize| assets.image(prepared.doc.block_palette[n].image.unwrap()).unwrap();
    let (stone, water) = (row(0), row(1));
    assert_eq!((stone.page, stone.x, stone.y, stone.side, stone.frame), (place(0).layer, place(0).x, place(0).y, 16, 0));
    assert_eq!(stone.mean, [130.0 / 255.0, 130.0 / 255.0, 130.0 / 255.0, 1.0], "premultiplied by its alpha");
    assert_eq!(stone.tint, [1.0; 3], "no tint is white");
    assert_eq!((water.page, water.x, water.y, water.side), (place(1).layer, place(1).x, place(1).y, 16));
    assert_eq!(water.tint, [0x33 as f32 / 255.0, 0x66 as f32 / 255.0, 0xcc as f32 / 255.0]);
    let a = 180.0f32 / 255.0;
    assert_eq!(water.mean, [40.0 / 255.0 * a, 80.0 / 255.0 * a, 170.0 / 255.0 * a, a]);
    assert_eq!(row(2).x, stone.x, "grass shows the stone's picture");
    assert_eq!(list.block_pictures().len(), 2, "the cells hold all three blocks, two of which show one picture");
}

#[test]
fn an_animated_block_advances_by_its_rows_at_the_frames_tick() {
    let (prepared, assets) = prepared();
    let fps = prepared.doc.fps;
    for tick in [0.0, 1.0, 3.0, 6.0, 9.0] {
        let list = encode_at(&prepared, &assets, tick, Overrides::default());
        let (_, b, _) = blocks_of(&list)[0];
        let water = BlockRow::read(&list.paints, b.palette + styk_draw::BLOCK_ROWS).unwrap();
        let frame = prepared.doc.block_palette[1].frame_at(tick / fps);
        assert_eq!(water.frame, frame * 16, "tick {tick}: frame {frame}");
        assert_eq!(BlockRow::read(&list.paints, b.palette).unwrap().frame, 0, "a still block stays");
    }
    // Two ticks that show different frames draw the same records over the same cells.
    let (early, late) = (encode_at(&prepared, &assets, 0.0, Overrides::default()), encode_at(&prepared, &assets, 3.0, Overrides::default()));
    assert_eq!(early.prims, late.prims);
    assert_eq!(early.blocks.iter().map(|c| c.key()).collect::<Vec<_>>(), late.blocks.iter().map(|c| c.key()).collect::<Vec<_>>());
    assert_ne!(early.paints, late.paints);
}

#[test]
fn onion_skins_of_keys_that_share_chunks_name_each_chunk_once() {
    let (prepared, assets) = prepared();
    let (frame, ghost_frame) = (prepared.evaluate(0.0), prepared.evaluate(SECOND_KEY as f64));
    let (scene, ghost_scene) = (styk_eval::geometry::build(&prepared.doc, &frame), styk_eval::geometry::build(&prepared.doc, &ghost_frame));
    let hidden = vec![false; ghost_frame.objects.len()];
    let place = styk_eval::onion::GhostPlace { frame: &ghost_frame, scene: &ghost_scene, hidden: &hidden, show_on_top: false };
    let order = styk_eval::onion::compose(prepared.doc.layers.as_deref(), &frame, &scene, &[place]);
    let ghost = Ghost { scene: &ghost_scene, opacity: 0.5, tint: Some([255, 0, 0]), hidden: &hidden };
    let list = styk_eval::drawlist::encode_composed(&prepared.doc, &assets, &scene, &Overrides::default(), &[ghost], Some(&order));
    let records = blocks_of(&list);
    assert_eq!(records.len(), 4, "two chunks of the frame's world, two of the skin's");
    assert_eq!(list.blocks.len(), 3, "the chunk both worlds hold is named once");
    let shared = world(&prepared.doc, "world-1").chunk(ChunkKey::new(0, 0)).unwrap();
    let named: Vec<u32> = records.iter().filter(|(_, b, _)| b.at == [0.0, 0.0]).map(|(_, b, _)| b.chunk).collect();
    assert_eq!(named.len(), 2);
    assert!(named.iter().all(|&at| list.blocks[at as usize].key() == Arc::as_ptr(shared) as *const u8 as usize));
    assert!(records.iter().all(|(_, b, _)| b.palette == records[0].1.palette), "one palette's rows a list");
    let tinted: Vec<&Prim> = records.iter().filter(|(_, _, p)| p.kind & styk_draw::F_TINT != 0).map(|(_, _, p)| p).collect();
    assert_eq!(tinted.len(), 2, "the skin's chunks draw their coverage in its colour");
    assert!(tinted.iter().all(|p| p.color & 0x00ff_ffff == 0x0000_00ff));
}

#[test]
fn a_block_layer_takes_its_place_among_the_layers() {
    let (prepared, assets) = prepared();
    let list = encode_at(&prepared, &assets, 0.0, Overrides::default());
    let first_block = blocks_of(&list)[0].0;
    let stick = list.prims.iter().position(|p| p.kind & 255 == styk_draw::K_CAPSULE).expect("the stick figure");
    // Swap the layers' order: the blocks move to the other side of the figure.
    let mut tree = tree();
    let order = format!(r#"["{BLOCK_LAYER}","{FIGURE_LAYER}"]"#);
    edit(&mut tree, &["_styk", "layers"]).set("order", styk_doc::json::parse(order.as_bytes()).unwrap());
    let doc = load(&tree);
    let assets_b = Assets::build(&doc);
    let swapped = styk_eval::prepare(doc);
    let other = encode_at(&swapped, &assets_b, 0.0, Overrides::default());
    let (first_block_b, stick_b) = (blocks_of(&other)[0].0, other.prims.iter().position(|p| p.kind & 255 == styk_draw::K_CAPSULE).unwrap());
    assert_ne!(first_block < stick, first_block_b < stick_b, "the layer order decides which is painted first");
}

#[test]
fn parallax_and_drags_move_the_worlds_corner_alone() {
    let (prepared, assets) = prepared();
    let frame = prepared.evaluate(0.0);
    let camera = styk_eval::doc::Camera { x: 100.0, y: 40.0, is_default: false, ..Default::default() };
    let parallax = styk_eval::parallax::resolve(&prepared.doc, &frame, Some(&camera)).unwrap();
    let carrier = frame.objects.iter().position(|o| o.uid == CARRIER_UID).unwrap() as u32;
    let translations = parallax.translations(&[(carrier, [3.0, -2.0])]);
    let list = encode_at(&prepared, &assets, 0.0, Overrides { translations: &translations, ..Default::default() });
    for (_, b, _) in blocks_of(&list) {
        assert_eq!((b.o, b.u, b.v), ([-32.0 + 50.0 + 3.0, 8.0 + 20.0 - 2.0], [1024.0, 0.0], [0.0, 1024.0]), "half the camera's travel and the drag");
    }
}

#[test]
fn a_world_the_session_draws_in_place_of_the_stored_one_is_drawn_as_given() {
    let (prepared, assets) = prepared();
    let mut draft = world(&prepared.doc, "world-1").clone();
    draft.set_cell(Cell::new(200, 10), 2).unwrap();
    draft.set_cell(Cell::new(0, 10), 0).unwrap();
    let overrides = [("world-1", &draft)];
    let list = encode_at(&prepared, &assets, 0.0, Overrides { block_worlds: &overrides, ..Default::default() });
    let records = blocks_of(&list);
    assert_eq!(records.iter().map(|(_, b, _)| b.at).collect::<Vec<_>>(), [[0.0, 0.0], [3.0, 0.0], [-1.0, 2.0]]);
    let first = &list.blocks[records[0].1.chunk as usize];
    assert_eq!(first.key(), Arc::as_ptr(draft.chunk(ChunkKey::new(0, 0)).unwrap()) as *const u8 as usize, "the draft's own chunk");
    assert_eq!(first.cells()[10 * 64], 0);
    let stored = &list.blocks[records[2].1.chunk as usize];
    let kept = world(&prepared.doc, "world-1").chunk(ChunkKey::new(-1, 2)).unwrap();
    assert_eq!(stored.key(), Arc::as_ptr(kept) as *const u8 as usize, "an untouched chunk is still the stored one");
    // Another world's id changes nothing; at the second key the stored world 2 is drawn.
    let other = [("world-9", &draft)];
    let plain = encode_at(&prepared, &assets, 0.0, Overrides::default());
    assert_eq!(encode_at(&prepared, &assets, 0.0, Overrides { block_worlds: &other, ..Default::default() }).prims, plain.prims);
    assert_eq!(blocks_of(&encode_at(&prepared, &assets, SECOND_KEY as f64, Overrides { block_worlds: &overrides, ..Default::default() })).len(), 2);
}

#[test]
fn a_list_encoded_over_the_last_frame_is_the_list_encoded_whole() {
    let (prepared, assets) = prepared();
    let mut memory = styk_eval::drawlist::EncodeMemory::default();
    let mut build = styk_eval::geometry::BuildMemory::default();
    let mut draft = world(&prepared.doc, "world-1").clone();
    for (step, tick) in [0.0, 0.0, 3.0, 3.0, 9.0, SECOND_KEY as f64, 12.0, 0.0].into_iter().enumerate() {
        if step == 3 {
            draft.set_cell(Cell::new(7, 7), 1).unwrap();
        }
        let overrides_list = [("world-1", &draft)];
        let worlds: &[(&str, &styk_blocks::World)] = if step >= 3 { &overrides_list } else { &[] };
        let frame = prepared.evaluate(tick);
        let scene = styk_eval::geometry::build_remembering_plain(&prepared.doc, &frame, &mut build);
        let overrides = Overrides { block_worlds: worlds, tick, ..Default::default() };
        let (shared, _) = styk_eval::drawlist::encode_composed_shared(&prepared.doc, &assets, &scene, &overrides, &[], None, &mut memory);
        let whole = styk_eval::drawlist::encode_with(&prepared.doc, &assets, &scene, &overrides);
        assert_eq!(shared.prims, whole.prims, "step {step}");
        assert_eq!(shared.paints, whole.paints, "step {step}");
        let keys = |list: &DrawList| list.blocks.iter().map(|c| c.key()).collect::<Vec<_>>();
        assert_eq!(keys(&shared), keys(&whole), "step {step}");
        assert!(styk_eval::drawlist::retained_bytes_checked(&shared).unwrap() >= shared.blocks.len() * std::mem::size_of::<styk_draw::BlockCells>());
    }
    assert_eq!(memory.kept(), 1, "the stick figure is kept; the carrier is encoded every frame");
}

#[test]
fn a_carrier_measures_as_its_worlds_cells() {
    let (prepared, assets) = prepared();
    let frame = prepared.evaluate(0.0);
    let slot = frame.objects.iter().position(|o| o.uid == CARRIER_UID).unwrap();
    let scene = styk_eval::geometry::build_only_measured(&prepared.doc, &frame, &[slot]);
    // World 1's cells run from (-64, 5) to (63, 128): 16 units a cell from (-32, 8), and the measure's padding of 3.
    let bounds = styk_eval::drawlist::app_bounds(&scene, prepared.doc.as_ref())[slot].unwrap();
    assert_eq!(bounds, [-32.0 - 64.0 * 16.0 - 3.0, 8.0 + 5.0 * 16.0 - 3.0, -32.0 + 64.0 * 16.0 + 3.0, 8.0 + 129.0 * 16.0 + 3.0]);
    // Measured against the pictures alone (no document) it is the transparent pixel it holds.
    let pixel = styk_eval::drawlist::app_bounds(&scene, &assets)[slot].unwrap();
    assert!(pixel[2] - pixel[0] < 16.0, "{pixel:?}");
}

#[test]
fn a_prepared_frame_leaves_out_the_chunks_outside_the_artboard() {
    let (prepared, assets) = prepared();
    let mut list = encode_at(&prepared, &assets, 0.0, Overrides::default());
    let dropped = styk_eval::drawlist::cull_outside(&mut list, &prepared.doc, None);
    assert_eq!(dropped, 1, "chunk (-1, 2) lies far below and left of a 640 by 480 artboard");
    assert_eq!(blocks_of(&list).iter().map(|(_, b, _)| b.at).collect::<Vec<_>>(), [[0.0, 0.0]]);
}

#[test]
fn a_carrier_inside_a_movieclip_turns_scales_and_mirrors_with_it() {
    use styk_eval::blocks::Placement;
    let figure = load(&tree()).figure(CARRIER_A).unwrap().clone();
    let mut item = load_item();
    assert_eq!(Placement::of(&figure, &item), Some(Placement::IDENTITY), "a carrier at rest places its world as its grid");
    // A clip at (100, 50), turned a quarter, twice the size, mirrored.
    item.start = [100.0, 50.0];
    item.end = [100.0, 52.0];
    item.image_text_flags = true;
    let placed = Placement::of(&figure, &item).unwrap();
    assert_eq!(placed.point([1.0, 0.0]), [100.0, 52.0]);
    assert_eq!(placed.point([0.0, 1.0]), [102.0, 50.0], "mirrored: y turns the other way");
    assert_eq!(placed.inverse([102.0, 52.0]), Some([1.0, 1.0]));
}

/// The carrier's item of the test document's first key, as the scene builds it.
fn load_item() -> styk_eval::geometry::Item {
    let (prepared, _) = prepared();
    let frame = prepared.evaluate(0.0);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    let slot = frame.objects.iter().position(|o| o.uid == CARRIER_UID).unwrap() as u32;
    *scene.items.iter().find(|it| it.slot == slot).expect("the carrier's picture")
}

#[test]
fn a_draft_is_drawn_in_the_frame_being_edited_and_not_in_its_onion_skins() {
    let (prepared, assets) = prepared();
    // The frame at tick 0 and a skin at tick 5 show the same world (one hold); the draft adds a chunk at (3, 0).
    let (frame, ghost_frame) = (prepared.evaluate(0.0), prepared.evaluate(5.0));
    let (scene, ghost_scene) = (styk_eval::geometry::build(&prepared.doc, &frame), styk_eval::geometry::build(&prepared.doc, &ghost_frame));
    let mut draft = world(&prepared.doc, "world-1").clone();
    draft.set_cell(Cell::new(200, 10), 2).unwrap();
    let drafts = [("world-1", &draft)];
    let hidden = vec![false; ghost_frame.objects.len()];
    let place = styk_eval::onion::GhostPlace { frame: &ghost_frame, scene: &ghost_scene, hidden: &hidden, show_on_top: false };
    let order = styk_eval::onion::compose(prepared.doc.layers.as_deref(), &frame, &scene, &[place]);
    let ghost = Ghost { scene: &ghost_scene, opacity: 0.5, tint: Some([255, 0, 0]), hidden: &hidden };
    let list = styk_eval::drawlist::encode_composed(&prepared.doc, &assets, &scene, &Overrides { block_worlds: &drafts, ..Default::default() }, &[ghost], Some(&order));
    let at = |tinted: bool| -> Vec<[f32; 2]> { blocks_of(&list).iter().filter(|(_, _, p)| (p.kind & styk_draw::F_TINT != 0) == tinted).map(|(_, b, _)| b.at).collect() };
    assert_eq!(at(false), [[0.0, 0.0], [3.0, 0.0], [-1.0, 2.0]], "the frame draws the draft");
    assert_eq!(at(true), [[0.0, 0.0], [-1.0, 2.0]], "its onion skin draws the stored world");
}

#[test]
fn a_list_written_over_the_last_says_a_record_changed_when_its_chunk_or_palette_did() {
    // The stage redraws only the parts of a frame whose records changed: a draft's step and an animated block's next frame change
    // what a chunk record draws without changing its bytes.
    let (prepared, assets) = prepared();
    let mut memory = styk_eval::drawlist::EncodeMemory::default();
    let mut build = styk_eval::geometry::BuildMemory::default();
    let mut draft = world(&prepared.doc, "world-1").clone();
    let mut encode = |tick: f64, worlds: &[(&str, &styk_blocks::World)]| {
        let frame = prepared.evaluate(tick);
        let scene = styk_eval::geometry::build_remembering_plain(&prepared.doc, &frame, &mut build);
        styk_eval::drawlist::encode_composed_shared(&prepared.doc, &assets, &scene, &Overrides { block_worlds: worlds, tick, ..Default::default() }, &[], None, &mut memory)
    };
    let covered = |changes: &Option<styk_eval::drawlist::ListChanges>, index: usize| changes.as_ref().is_some_and(|c| c.prims.iter().any(|&(a, b)| (a as usize..b as usize).contains(&index)));
    let (first, _) = encode(0.0, &[]);
    let chunk_00 = blocks_of(&first).iter().find(|(_, b, _)| b.at == [0.0, 0.0]).unwrap().0;
    // The same tick again: nothing changed.
    let (_, same) = encode(0.0, &[]);
    assert!(same.as_ref().is_some_and(|c| c.prims.is_empty()), "an unchanged frame reports no change");
    // A draft's step: the record is the same bytes, its chunk another.
    draft.set_cell(Cell::new(7, 7), 1).unwrap();
    let (stepped, changes) = encode(0.0, &[("world-1", &draft)]);
    assert_eq!(stepped.prims[chunk_00], first.prims[chunk_00], "the record's bytes are the same");
    assert!(covered(&changes, chunk_00), "the record of the chunk the step changed is reported");
    // The water's next frame (a tenth of a second later at 24 frames a second: tick 3): its rows changed.
    let (_, animated) = encode(3.0, &[("world-1", &draft)]);
    assert!(covered(&animated, chunk_00), "a record whose palette rows changed is reported");
}

// Breaking and placing (docs/BLOCKS.md "Breaking, placing and drops"): what the Break and Place effects of a block layer draw. In the
// test document the cell (-64, 128) holds grass in the first key's world and nothing in the second's (from `SECOND_KEY`), and the cell
// (64, 1) is empty in the first and holds stone in the second; (0, 10) holds stone in both.

use styk_eval::vfx::blocks::{Picture, Sprite, CRACKS_ID, PIECE_LIFE};

/// A strip of ten 16 × 16 crack frames, made here: frame `k` has `k + 1` dark texels on its diagonal.
fn cracks_png() -> String {
    use base64::Engine;
    let mut picture = image::RgbaImage::new(16, 160);
    for k in 0..10u32 {
        for d in 0..=k {
            picture.put_pixel(d, k * 16 + d, image::Rgba([20, 20, 20, 200]));
        }
    }
    let mut bytes = Vec::new();
    picture.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// An effect clip of the block layer: `kind` (`blockBreak`, `blockPlace`) on the cell `(x, y)` from `start` for `duration` ticks.
fn block_clip(id: &str, kind: &str, x: i32, y: i32, start: u32, duration: u32, params: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"","target":{{"kind":"layer","id":"{BLOCK_LAYER}"}},"start":{start},"duration":{duration},"offset":0,"enabled":true,"strength":1,"fadeIn":0,"fadeOut":0,"includeAttached":false,"effects":[{{"version":2,"id":"fx-{id}","type":"{kind}","enabled":true,"params":{{"x":{x},"y":{y},"width":1,"height":1{params}}}}}],"keys":{{}}}}"#
    )
}

/// The test document with these clips and, with `cracks`, the cracks' palette entry.
fn with_effects(clips: &[String], cracks: bool) -> Value {
    let mut tree = tree();
    let styk = edit(&mut tree, &["_styk"]);
    styk.set("vfxClips", styk_doc::json::parse(format!(r#"{{"version":1,"clips":[{}]}}"#, clips.join(",")).as_bytes()).unwrap());
    if cracks {
        let entry = styk_doc::json::parse(format!(r#"{{"id":"{CRACKS_ID}","name":"Cracks","data_url":"{}","frames":10,"frametime":1,"mean":[0,0,0,0]}}"#, cracks_png()).as_bytes()).unwrap();
        let palette = styk.get_mut("blockPalette").unwrap().make_arr().unwrap();
        palette.push(entry);
    }
    tree
}

fn sprites(doc: &Document, tick: f64) -> Vec<Sprite> {
    let mut out = Vec::new();
    styk_eval::vfx::blocks::draw(doc, BLOCK_LAYER, tick, &|_| None, &mut out);
    out
}

/// The layer-space corner of cell `(x, y)` of the test layer (16 units a cell, its corner at (-32, 8)).
fn cell_corner(x: i32, y: i32) -> [f64; 2] {
    [-32.0 + 16.0 * x as f64, 8.0 + 16.0 * y as f64]
}

fn centre(s: &Sprite) -> [f64; 2] {
    [s.o[0] + (s.u[0] + s.v[0]) / 2.0, s.o[1] + (s.u[1] + s.v[1]) / 2.0]
}

#[test]
fn a_break_draws_cracks_until_the_block_leaves_then_its_pieces_and_a_drop_until_the_clip_ends() {
    let doc = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, "")], true));
    assert!(doc.notes.is_empty(), "{:?}", doc.notes);
    let cracks = doc.block_palette.iter().position(|d| &*d.id == CRACKS_ID).unwrap() as u32;
    assert!(sprites(&doc, 3.0).is_empty(), "nothing before the clip");
    // Cracks over the cell from the clip's start to the moment the block leaves (the second key, tick 10), in ten even stages.
    for (tick, stage) in [(4.0, 0), (5.0, 1), (7.0, 5), (9.0, 8)] {
        let drawn = sprites(&doc, tick);
        assert_eq!(drawn.len(), 1, "tick {tick}: the cracks alone");
        assert_eq!(drawn[0].picture, Picture::Cracks { entry: cracks, stage }, "tick {tick}");
        assert_eq!((drawn[0].o, drawn[0].u, drawn[0].v), (cell_corner(-64, 128), [16.0, 0.0], [0.0, 16.0]), "over the cell");
        assert_eq!(drawn[0].rect, [0.0, stage as f64, 1.0, stage as f64 + 1.0], "the stage's frame");
    }
    // At the moment the grass (palette entry 2) flies apart in sixteen pieces a quarter of the cell, and a drop a third of it hops out.
    let burst = sprites(&doc, 10.0);
    assert_eq!(burst.len(), 17);
    assert!(burst.iter().all(|s| s.picture == Picture::Block(2)));
    let (pieces, drop) = burst.split_at(16);
    let mut quarters: Vec<[f64; 4]> = pieces.iter().map(|s| s.rect).collect();
    quarters.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let all: Vec<[f64; 4]> = (0..4).flat_map(|i| (0..4).map(move |j| [i as f64 / 4.0, j as f64 / 4.0, (i + 1) as f64 / 4.0, (j + 1) as f64 / 4.0])).collect();
    assert_eq!(quarters, all, "every quarter of the picture once");
    let corner = cell_corner(-64, 128);
    for s in pieces {
        let side = (s.u[0] * s.u[0] + s.u[1] * s.u[1]).sqrt();
        assert!(side > 2.0 && side < 3.5, "a piece starts smaller than a quarter of the cell: {side}");
        let at = [corner[0] + (s.rect[0] * 4.0 + 0.5) * 4.0, corner[1] + (s.rect[1] * 4.0 + 0.5) * 4.0];
        let c = centre(s);
        let moved = (c[0] - at[0]).hypot(c[1] - at[1]);
        assert!(moved > 0.5 && moved < 6.0, "a frame's flight from where it was in the block: {moved}");
    }
    assert!((drop[0].u[0] - 16.0 / 3.0 * 0.5).abs() < 1e-9, "the drop pops out from half its size");
    // The pieces fly outwards and up, then fall and fade over their life.
    let later = sprites(&doc, 14.0);
    let piece = |list: &[Sprite], rect: [f64; 4]| *list.iter().find(|s| s.rect == rect).unwrap();
    let (left, right) = (piece(&later, [0.0, 0.0, 0.25, 0.25]), piece(&later, [0.75, 0.0, 1.0, 0.25]));
    assert!(centre(&left)[0] < centre(&piece(pieces, [0.0, 0.0, 0.25, 0.25]))[0], "the left pieces fly left");
    assert!(centre(&right)[0] > centre(&piece(pieces, [0.75, 0.0, 1.0, 0.25]))[0], "the right pieces fly right");
    assert!(centre(&left)[1] < centre(&piece(pieces, [0.0, 0.0, 0.25, 0.25]))[1], "and up");
    assert!(sprites(&doc, 10.0 + PIECE_LIFE - 1.0).iter().take(16).all(|s| s.alpha < 1.0), "fading at the end of their life");
    // After the pieces, the drop alone bobs until the clip's last frame; nothing is drawn after the clip.
    for tick in [24.0, 25.0] {
        let drawn = sprites(&doc, tick);
        assert_eq!(drawn.len(), 1, "tick {tick}: the drop");
        assert!((drawn[0].u[0] - 16.0 / 3.0).abs() < 1e-9, "a third of the cell");
    }
    assert!(sprites(&doc, 26.0).is_empty(), "the clip has ended");
    // Without the cracks' entry the cracks are not drawn; the rest is.
    let plain = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, "")], false));
    assert!(sprites(&plain, 6.0).is_empty());
    assert_eq!(sprites(&plain, 10.0).len(), 17);
}

#[test]
fn a_break_with_fewer_pieces_no_drop_or_a_figure_that_collects_it() {
    let few = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, r#","pieces":5,"drop":0"#)], true));
    assert_eq!(sprites(&few, 10.0).len(), 5, "five pieces, no drop");
    assert!(sprites(&few, 25.0).is_empty());
    // The drop flies to the figure that collects it over the clip's last eight frames (the moment is 10, the clip ends at 26).
    let collected = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, r#","collector":1"#)], true));
    let target = [400.0, -300.0];
    let at = |tick: f64| {
        let mut out = Vec::new();
        styk_eval::vfx::blocks::draw(&collected, BLOCK_LAYER, tick, &|uid| (uid == 1).then_some(target), &mut out);
        centre(out.last().unwrap())
    };
    let distance = |p: [f64; 2]| (p[0] - target[0]).hypot(p[1] - target[1]);
    let (resting, starting, nearly) = (at(17.0), at(18.0), at(25.0));
    assert!((distance(starting) - distance(resting)).abs() < 2.0, "it rests until its last eight frames");
    assert!(distance(nearly) < distance(starting) * 0.3, "then flies to the figure");
}

#[test]
fn a_cell_whose_block_does_not_change_inside_the_clip_draws_nothing() {
    // Stone stays at (0, 10); a clip moved after the key finds the cell empty already; a clip before the key ends before it; a Place on
    // a cell that already holds its block.
    let doc = load(&with_effects(
        &[
            block_clip("stays", "blockBreak", 0, 10, 4, 22, ""),
            block_clip("after", "blockBreak", -64, 128, 12, 10, ""),
            block_clip("before", "blockBreak", -64, 128, 0, 6, ""),
            block_clip("placed", "blockPlace", 0, 10, 4, 10, ""),
        ],
        true,
    ));
    for tick in 0..30 {
        assert!(sprites(&doc, tick as f64).is_empty(), "tick {tick}");
    }
}

#[test]
fn a_place_grows_the_block_into_its_cell_until_it_arrives_and_pops() {
    let doc = load(&with_effects(&[block_clip("p", "blockPlace", 64, 1, 7, 11, "")], true));
    assert!(sprites(&doc, 6.0).is_empty());
    let size = |tick: f64| {
        let drawn = sprites(&doc, tick);
        assert_eq!(drawn.len(), 1, "tick {tick}");
        assert_eq!(drawn[0].picture, Picture::Block(0), "the stone the cell holds on the clip's last frame");
        let (c, corner) = (centre(&drawn[0]), cell_corner(64, 1));
        assert!((c[0] - corner[0] - 8.0).abs() < 1e-9 && (c[1] - corner[1] - 8.0).abs() < 1e-9, "centred on the cell");
        drawn[0].u[0]
    };
    assert!((size(7.0) - 16.0 * 0.7).abs() < 1e-9, "from seven tenths of the cell");
    assert!(size(8.0) > size(7.0) && size(9.0) > size(8.0) && size(9.0) < 16.0, "growing");
    assert!((size(10.0) - 16.0 * (1.0 + 1.0 / 12.0)).abs() < 1e-9, "a twelfth larger on the moment, over the world's block");
    assert!((size(11.0) - 16.0 * (1.0 + 1.0 / 36.0)).abs() < 1e-9);
    assert!(sprites(&doc, 12.0).is_empty(), "then the world draws it alone");
    // On a block below, it grows up from where it rests rather than from its middle, so it never floats.
    let mut resting = with_effects(&[block_clip("p", "blockPlace", 64, 1, 7, 11, "")], true);
    let cells = edit(&mut resting, &["_styk", "blockWorlds", "world-2"]).get_mut("cells").unwrap().make_arr().unwrap();
    let mut chunk: Vec<f64> = cells[1].numbers().unwrap();
    chunk[2 * 64] = 1.0;
    cells[1] = Value::nums(&chunk);
    let resting = load(&resting);
    let grown = sprites(&resting, 7.0)[0];
    let bottom = grown.o[1] + grown.v[1];
    assert!((bottom - (cell_corner(64, 1)[1] + 16.0)).abs() < 1e-9, "its foot on the block below: {bottom}");
    let puff = load(&with_effects(&[block_clip("p", "blockPlace", 64, 1, 7, 11, r#","puff":1"#)], true));
    assert_eq!(sprites(&puff, 12.0).len(), 6, "a puff of six pieces from its lower edge");
    assert!(sprites(&puff, 18.0).is_empty(), "gone after eight frames");
}

#[test]
fn effects_are_drawn_as_faces_of_their_pictures_in_the_carriers_place() {
    let doc = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, "")], true));
    let assets = Assets::build(&doc);
    let prepared = styk_eval::prepare(doc);
    let face = styk_draw::K_IMAGE | styk_draw::F_FACE;
    let faces = |list: &DrawList| list.prims.iter().enumerate().filter(|(_, p)| p.kind == face).map(|(at, p)| (at, *p)).collect::<Vec<_>>();
    let place = |n: usize| *assets.image(prepared.doc.block_palette[n].image.unwrap()).unwrap();
    // The cracks: one face of the cracks' picture over the cell, its stage's frame as its row, after the layer's chunks.
    let list = encode_at(&prepared, &assets, 9.0, Overrides::default());
    let cracks = faces(&list);
    assert_eq!(cracks.len(), 1);
    let (at, p) = cracks[0];
    assert!(blocks_of(&list).iter().all(|(chunk, _, _)| *chunk < at), "drawn over the world, in its place");
    assert_eq!(p.c, place(3).uv(), "the cracks' picture");
    assert_eq!(list.paints[p.paint as usize], [0.0, 128.0, 16.0, 144.0], "stage 8's frame");
    let corner = cell_corner(-64, 128);
    assert_eq!(([p.a[0], p.a[1]], [p.a[2], p.a[3]], [p.b[0], p.b[1]]), ([corner[0] as f32, corner[1] as f32], [16.0, 0.0], [0.0, 16.0]));
    // The pieces: faces of the grass's picture, a quarter of it each, in the layer's shade (no tint of their own), opaque.
    let list = encode_at(&prepared, &assets, 10.0, Overrides::default());
    let pieces = faces(&list);
    assert_eq!(pieces.len(), 17);
    let shade = (0x33 as f64 * 0.75).round() as u32 | ((0x66 as f64 * 0.75).round() as u32) << 8 | ((0x99 as f64 * 0.75).round() as u32) << 16 | 255 << 24;
    assert!(pieces.iter().all(|(_, p)| p.c == place(2).uv() && p.color == shade));
    let rows: Vec<[f32; 4]> = pieces.iter().take(16).map(|(_, p)| list.paints[p.paint as usize]).collect();
    assert!(rows.contains(&[0.0, 0.0, 4.0, 4.0]) && rows.contains(&[12.0, 12.0, 16.0, 16.0]), "quarters of the picture's texels");
    // A stage drawn without effects draws none, and an onion skin draws none of its own.
    let none = encode_at(&prepared, &assets, 10.0, Overrides { bypass_effects: true, ..Default::default() });
    assert!(faces(&none).is_empty());
    let frame = prepared.evaluate(10.0);
    let scene = styk_eval::geometry::build(&prepared.doc, &frame);
    let ghost_frame = prepared.evaluate(10.0);
    let ghost_scene = styk_eval::geometry::build(&prepared.doc, &ghost_frame);
    let hidden = vec![false; ghost_frame.objects.len()];
    let ghost = Ghost { scene: &ghost_scene, opacity: 0.5, tint: Some([255, 0, 0]), hidden: &hidden };
    let place_ghost = styk_eval::onion::GhostPlace { frame: &ghost_frame, scene: &ghost_scene, hidden: &hidden, show_on_top: false };
    let order = styk_eval::onion::compose(prepared.doc.layers.as_deref(), &frame, &scene, &[place_ghost]);
    let with_skin = styk_eval::drawlist::encode_composed(&prepared.doc, &assets, &scene, &Overrides { tick: 10.0, ..Default::default() }, &[ghost], Some(&order));
    assert_eq!(faces(&with_skin).len(), 17, "the frame's own effects, none for its onion skin");
}

#[test]
fn a_tinted_block_breaks_into_pieces_of_its_tint_in_its_layers_shade() {
    // Water (tinted #3366cc) at (5, 5) in both worlds: a second key that empties it breaks it.
    let mut tree = with_effects(&[block_clip("w", "blockBreak", 5, 5, 0, 20, "")], false);
    let cells = edit(&mut tree, &["_styk", "blockWorlds", "world-2"]).get_mut("cells").unwrap().make_arr().unwrap();
    let mut first: Vec<f64> = cells[0].numbers().unwrap();
    first[5 * 64 + 5] = 0.0;
    cells[0] = Value::nums(&first);
    let doc = load(&tree);
    let assets = Assets::build(&doc);
    let prepared = styk_eval::prepare(doc);
    let list = encode_at(&prepared, &assets, SECOND_KEY as f64, Overrides::default());
    let piece = list.prims.iter().find(|p| p.kind == styk_draw::K_IMAGE | styk_draw::F_FACE).expect("a piece");
    let shade = [(0x33 as f64 * 0.75).round() as u32, (0x66 as f64 * 0.75).round() as u32, (0x99 as f64 * 0.75).round() as u32];
    let tint = [0x33u32, 0x66, 0xcc];
    let expected: Vec<u32> = (0..3).map(|c| (shade[c] * tint[c] + 127) / 255).collect();
    assert_eq!(vec![piece.color & 255, piece.color >> 8 & 255, piece.color >> 16 & 255], expected, "the layer's shade times the block's tint");
    // The water's frame on show, as its cells show it at the tick.
    let water = &prepared.doc.block_palette[1];
    let frame = water.frame_at(SECOND_KEY as f64 / 24.0) as f32;
    let row = list.paints[piece.paint as usize];
    assert_eq!(row[1].div_euclid(16.0), frame, "the frame its animation shows: {row:?}");
}

#[test]
fn a_crack_stage_that_changes_under_the_same_record_is_reported_as_changed() {
    let doc = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 4, 22, "")], true));
    let assets = Assets::build(&doc);
    let prepared = styk_eval::prepare(doc);
    let mut memory = styk_eval::drawlist::EncodeMemory::default();
    let mut build = styk_eval::geometry::BuildMemory::default();
    let mut encode = |tick: f64| {
        let frame = prepared.evaluate(tick);
        let scene = styk_eval::geometry::build_remembering_plain(&prepared.doc, &frame, &mut build);
        styk_eval::drawlist::encode_composed_shared(&prepared.doc, &assets, &scene, &Overrides { tick, ..Default::default() }, &[], None, &mut memory)
    };
    let (first, _) = encode(5.0);
    let at = first.prims.iter().position(|p| p.kind == styk_draw::K_IMAGE | styk_draw::F_FACE).unwrap();
    let (next, changes) = encode(7.0);
    assert_eq!(next.prims[at], first.prims[at], "the record's bytes are the same");
    assert!(changes.is_some_and(|c| c.prims.iter().any(|&(a, b)| (a as usize..b as usize).contains(&at))), "its stage's row changed");
}

#[test]
fn a_document_without_block_effects_draws_as_before() {
    let (prepared, assets) = prepared();
    let before = encode_at(&prepared, &assets, 10.0, Overrides::default());
    // The same document with a clip that draws nothing at this tick.
    let doc = load(&with_effects(&[block_clip("b", "blockBreak", -64, 128, 14, 4, "")], false));
    let after = encode_at(&styk_eval::prepare(doc), &assets, 10.0, Overrides::default());
    assert_eq!((&after.prims, &after.paints), (&before.prims, &before.paints));
}

#[test]
fn a_layer_target_takes_only_block_effects_and_they_go_on_no_other_target() {
    let filter = r#"{"id":"glow","name":"","target":{"kind":"layer","id":"layer-2"},"start":0,"duration":4,"offset":0,"enabled":true,"strength":1,"fadeIn":0,"fadeOut":0,"includeAttached":false,"effects":[{"version":2,"id":"g","type":"glow","enabled":true,"params":{}}],"keys":{}}"#;
    let on_figure = r#"{"id":"fig","name":"","target":{"kind":"figure","uid":1},"start":0,"duration":4,"offset":0,"enabled":true,"strength":1,"fadeIn":0,"fadeOut":0,"includeAttached":false,"effects":[{"version":2,"id":"b","type":"blockBreak","enabled":true,"params":{}}],"keys":{}}"#;
    let no_layer = block_clip("bad", "blockBreak", 0, 0, 0, 4, "").replace(BLOCK_LAYER, "layer-02");
    let doc = load(&with_effects(&[filter.into(), on_figure.into(), no_layer, block_clip("ok", "blockPlace", 0, 0, 0, 4, "")], false));
    let clips = doc.vfx_clips.as_ref().unwrap();
    assert_eq!(clips.clips.iter().map(|c| &*c.id).collect::<Vec<_>>(), ["ok"], "{:?}", doc.notes);
    assert_eq!(clips.clips[0].target, styk_eval::vfx::Target::Layer { layer: 2 });
    assert_eq!(doc.notes.len(), 3, "each one left out says why: {:?}", doc.notes);
    assert!(!clips.clips[0].has_generators() && clips.clips[0].has_block_effects(), "drawn by the block layer, never as particles");
}
