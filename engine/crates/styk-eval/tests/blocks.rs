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
