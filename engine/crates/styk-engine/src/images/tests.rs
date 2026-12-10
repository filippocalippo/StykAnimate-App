use super::*;
use crate::Budgets;
use std::sync::{Barrier, atomic::{AtomicUsize, Ordering}};

fn clock() -> f64 { 0.0 }
fn drawing() -> Engine {
    let engine = Engine::new(clock, Budgets::for_device(None));
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json");
    engine.open(&std::fs::read(file).unwrap(), "json", "decode lifetime").unwrap();
    while engine.step() {}
    engine.take_images(usize::MAX);
    assert_eq!(engine.images_pending(), 0);
    assert_eq!(engine.inner.state.lock().tasks.len(), 0);
    engine
}
fn image(index: u32) -> Arc<DecodedImage> {
    Arc::new(DecodedImage { index, drawing: true, soft: false, width: 512, height: 512, rgba: vec![index as u8; 1024 * 1024], placement: 0 })
}
fn pause_worker(engine: &Engine, nth: usize, work: impl FnOnce(Engine) + Send + 'static) -> (Arc<[Barrier; 2]>, std::thread::JoinHandle<()>) {
    let worker = engine.clone();
    let barriers = Arc::new([Barrier::new(2), Barrier::new(2)]);
    let wait = barriers.clone();
    let pointer = &engine.inner.state as *const _ as usize;
    let thread = std::thread::spawn(move || crate::allocation::with_pause(pointer, nth, wait, || work(worker)));
    barriers[0].wait();
    (barriers, thread)
}

#[test]
fn repeated_redecode_requests_coalesce_and_keep_ui_head_exchange_allocation_free() {
    let engine = drawing();
    let count = engine.generation().unwrap().assets.cels.len();
    assert!(count > 0);
    let pointer = &engine.inner.state as *const _ as usize;
    let (_, counts) = crate::allocation::watch(pointer, || for _ in 0..100_000 { engine.redecode_images(); });
    assert_eq!((counts.allocations, counts.deallocations), (0, 0), "{counts:?}");
    assert_eq!(engine.images_backlog(), (count, 0));
    assert_eq!(engine.inner.state.lock().tasks.len(), 1);
    assert_eq!(engine.inner.state.lock().retained_tasks.len(), 0);
    // Each superseded decode generation may retain its existing decode nodes,
    // plus one coalesced preparation. Old nodes precede and drain before it.
    for _ in 0..10 {
        assert!(engine.step());
        engine.redecode_images();
        for _ in 0..1000 { engine.redecode_images(); }
        assert!(engine.inner.state.lock().tasks.len() <= count + 1);
        while engine.inner.state.lock().images.redecode_pending { assert!(engine.step()); }
    }
    while engine.step() {}
    assert_eq!(engine.images_backlog().0, 0);
    assert!(engine.images_backlog().1 > 0);
}

#[test]
fn redecode_retains_old_pixels_until_worker_disposal_and_preserves_lifo_upload_policy() {
    let engine = drawing();
    let old = image(9);
    let weak = Arc::downgrade(&old);
    let mut ready = std::collections::LinkedList::new(); ready.push_back(old);
    engine.inner.state.lock().images.ready.append(&mut ready);
    let pointer = &engine.inner.state as *const _ as usize;
    let (_, counts) = crate::allocation::watch(pointer, || engine.redecode_images());
    assert_eq!((counts.allocations, counts.deallocations), (0, 0), "{counts:?}");
    assert!(weak.upgrade().is_some(), "UI reset does not dispose the final strong pixel owner");
    assert_eq!(engine.inner.state.lock().retained_tasks.len(), 1);
    assert!(engine.step());
    assert!(weak.upgrade().is_none(), "the retained cleanup task owns final disposal");
    while engine.step() {}
    engine.take_images(usize::MAX);
    let mut ready = std::collections::LinkedList::new();
    for index in 1..=3 { ready.push_back(image(index)); }
    engine.inner.state.lock().images.ready.append(&mut ready);
    let (taken, counts) = crate::allocation::watch(pointer, || engine.take_images(1024 * 1024));
    assert_eq!(taken.iter().map(|image| image.index).collect::<Vec<_>>(), [3]);
    assert_eq!((counts.allocations, counts.deallocations), (0, 0), "{counts:?}");
    let (taken, counts) = crate::allocation::watch(pointer, || engine.take_images(usize::MAX));
    assert_eq!(taken.iter().map(|image| image.index).collect::<Vec<_>>(), [2, 1]);
    assert_eq!((counts.allocations, counts.deallocations), (0, 0), "{counts:?}");
}

#[test]
fn prepared_redecode_nodes_precede_later_commands_and_allocate_outside_state() {
    let engine = drawing();
    engine.redecode_images();
    let observed = Arc::new(AtomicUsize::new(0));
    let counter = observed.clone();
    engine.spawn(move |engine| counter.store(engine.images_backlog().1, Ordering::SeqCst));
    let pointer = &engine.inner.state as *const _ as usize;
    let (_, counts) = crate::allocation::watch(pointer, || assert!(engine.step()));
    assert_eq!((counts.allocations, counts.deallocations), (0, 0), "{counts:?}");
    while engine.step() {}
    assert!(observed.load(Ordering::SeqCst) > 0, "a later ordinary command observes the existing decode-before-command order");
}

#[test]
fn replaced_generation_cannot_receive_a_superseded_redecode_preparation() {
    let engine = drawing();
    let before = engine.generation().unwrap();
    engine.redecode_images();
    // step pop -> snapshot -> final install: stop before the third State lock.
    let (barriers, thread) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    engine.open(br#"{"version":5,"canvas_width":20,"canvas_height":20,"fps":12,"figure_types":[],"keyframes":[{"duration_raw":1,"objects":[]}],"backgrounds":[]}"#, "json", "replacement").unwrap();
    let current = engine.generation().unwrap();
    assert_ne!(before.lineage, current.lineage);
    barriers[1].wait(); thread.join().unwrap();
    assert!(Arc::ptr_eq(&current, &engine.generation().unwrap()));
    assert_eq!(engine.images_backlog(), (0, 0));
    assert_eq!(engine.inner.state.lock().images.lineage, current.lineage);
    assert!(!engine.inner.state.lock().images.redecode_pending);
    assert_eq!(engine.inner.state.lock().tasks.len(), 0);
}

#[test]
fn stopping_before_final_redecode_install_cannot_publish_prepared_decode_nodes() {
    let engine = drawing();
    engine.redecode_images();
    let (barriers, thread) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    engine.stop();
    assert!(!engine.inner.state.lock().images.preparation_active());
    barriers[1].wait(); thread.join().unwrap();
    assert_eq!(engine.inner.state.lock().tasks.len(), 0);
    while engine.step() {}
}

#[test]
fn a_new_redecode_epoch_refuses_an_actual_inflight_cel_result() {
    let engine = drawing();
    let generation = engine.generation().unwrap();
    let cel = *generation.assets.cels.keys().next().unwrap();
    let count = generation.assets.cels.len();
    let (barriers, thread) = pause_worker(&engine, 2, move |worker| worker.decode_picture(&generation, Picture::Cel(cel)));
    engine.redecode_images();
    barriers[1].wait(); thread.join().unwrap();
    assert_eq!(engine.images_backlog(), (count, 0), "a superseded worker cannot mark the new epoch decoded or restore old ready pixels");
    while engine.step() {}
    assert_eq!(engine.images_backlog().0, 0);
    assert!(engine.images_backlog().1 > 0);
}


#[test]
fn a_second_worker_cannot_select_later_commands_while_decode_nodes_are_being_prepared() {
    let engine = drawing();
    let selected = Arc::new(AtomicUsize::new(0));
    engine.redecode_images();
    let observed = selected.clone();
    engine.spawn(move |_| { observed.fetch_add(1, Ordering::SeqCst); });
    let (barriers, first) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    let other = engine.clone();
    let second = std::thread::spawn(move || other.step()).join().unwrap();
    let before = selected.load(Ordering::SeqCst);
    barriers[1].wait(); first.join().unwrap();
    assert!(!second, "later ordinary work cannot be selected before decoder nodes exist");
    assert_eq!(before, 0);
    while engine.step() {}
    assert_eq!(selected.load(Ordering::SeqCst), 1);
}


#[test]
fn retained_cleanup_runs_while_preparation_defers_ordinary_frames() {
    let engine = drawing();
    engine.redecode_images();
    engine.request(0, &[0]);
    let (barriers, first) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    assert!(engine.inner.state.lock().images.preparation_active());
    assert!(!engine.step(), "wanted frames remain deferred until decode jobs are installed");
    let retired = Arc::new(AtomicUsize::new(0));
    let observed = retired.clone();
    engine.spawn_retained(move |_| { observed.fetch_add(1, Ordering::SeqCst); });
    let other = engine.clone();
    assert!(std::thread::spawn(move || other.step()).join().unwrap());
    assert_eq!(retired.load(Ordering::SeqCst), 1);
    assert!(!engine.step());
    assert!(engine.frame(0).is_none());
    barriers[1].wait(); first.join().unwrap();
    assert!(!engine.inner.state.lock().images.preparation_active());
    while engine.step() {}
    assert!(engine.frame(0).is_some());
}

#[test]
fn old_preparation_cannot_clear_a_new_generations_active_barrier() {
    let engine = drawing();
    engine.redecode_images();
    let (old_barriers, old_worker) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    let old = engine.inner.state.lock().images.preparing.unwrap();
    engine.open(br#"{"version":5,"canvas_width":20,"canvas_height":20,"fps":12,"figure_types":[],"keyframes":[{"duration_raw":1,"objects":[]}],"backgrounds":[]}"#, "json", "replacement").unwrap();
    engine.redecode_images();
    while !engine.inner.state.lock().retained_tasks.is_empty() { assert!(engine.step()); }
    let (new_barriers, new_worker) = pause_worker(&engine, 3, |worker| assert!(worker.step()));
    let new = engine.inner.state.lock().images.preparing.unwrap();
    assert_ne!(old, new);
    old_barriers[1].wait(); old_worker.join().unwrap();
    assert_eq!(engine.inner.state.lock().images.preparing, Some(new));
    assert!(!engine.step(), "stale cleanup cannot release the new selection barrier");
    new_barriers[1].wait(); new_worker.join().unwrap();
    assert!(!engine.inner.state.lock().images.preparation_active());
    let completed = Arc::new(AtomicUsize::new(0));
    let observed = completed.clone();
    engine.spawn(move |_| { observed.fetch_add(1, Ordering::SeqCst); });
    while engine.step() {}
    assert_eq!(completed.load(Ordering::SeqCst), 1);
}

#[test]
fn worker_unwind_releases_its_actual_preparation_and_allows_a_retry() {
    let engine = drawing();
    engine.redecode_images();
    let completed = Arc::new(AtomicUsize::new(0));
    let observed = completed.clone();
    engine.spawn(move |_| { observed.fetch_add(1, Ordering::SeqCst); });
    let worker = engine.clone();
    let pointer = &engine.inner.state as *const _ as usize;
    // The ordinary placeholder was selected/marked active, then the actual
    // preparation fails before its snapshot lock, with no Shared lock held.
    let result = std::thread::spawn(move || crate::allocation::with_failure(pointer, 2, || worker.step())).join();
    assert!(result.is_err());
    assert!(!engine.inner.state.lock().images.preparation_active());
    assert!(!engine.inner.state.lock().images.redecode_pending);
    assert!(engine.step());
    assert_eq!(completed.load(Ordering::SeqCst), 1, "the failed job cannot starve later ordinary work");
    assert!(engine.images_backlog().0 > 0, "no failed preparation certifies undecoded pixels ready");
    engine.redecode_images();
    while engine.step() {}
    assert_eq!(engine.images_backlog().0, 0);
    assert!(engine.images_backlog().1 > 0);
}

/// The drawing fixture opened by an engine whose pictures may wait for the renderer only up to `picture_bytes`,
/// with its cel queued for decoding twice (two pictures).
fn bounded(picture_bytes: usize) -> Engine {
    let engine = Engine::new(clock, Budgets { picture_bytes, ..Budgets::for_device(None) });
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json");
    engine.open(&std::fs::read(file).unwrap(), "json", "picture budget").unwrap();
    let generation = engine.generation().unwrap();
    let cel = *generation.assets.cels.keys().next().unwrap();
    let mut state = engine.inner.state.lock();
    state.tasks.push_back(crate::OrdinaryTask::Decode(generation, Picture::Cel(cel)));
    state.images.grow(1);
    drop(state);
    engine
}

#[test]
fn pictures_beyond_the_budget_wait_until_the_renderer_takes_some() {
    let unbounded = bounded(usize::MAX);
    while unbounded.step() {}
    let total = unbounded.take_images(usize::MAX).len();
    assert!(total > 2, "the tiles of a cel, twice");

    let engine = bounded(1);
    assert_eq!(engine.images_backlog(), (2, 0), "two pictures are to be decoded");
    while engine.step() {}
    let (decoding, decoded) = engine.images_backlog();
    let first = decoded;
    assert_eq!((decoding, first > 0), (1, true), "the second picture waits for the first to be taken");
    assert_eq!(engine.inner.state.lock().images.parked.len(), 1);
    assert_eq!(engine.inner.state.lock().tasks.len(), 0);
    let mut taken = engine.take_images(usize::MAX).len();
    assert_eq!(taken, first);
    assert_eq!(engine.inner.state.lock().images.parked.len(), 0, "taking the first makes room: the second is queued again");
    assert_eq!(engine.inner.state.lock().tasks.len(), 1);
    while engine.step() {}
    taken += engine.take_images(usize::MAX).len();
    assert_eq!(taken, total, "every picture arrives, a slice at a time");
    assert_eq!(engine.images_backlog(), (0, 0));
    assert_eq!(engine.inner.state.lock().images.ready_bytes, 0);
}

#[test]
fn a_picture_waits_in_the_store_and_is_dropped_with_it_when_the_document_is_replaced() {
    let engine = bounded(1);
    while engine.step() {}
    let parked = engine.generation().unwrap();
    assert_eq!(engine.inner.state.lock().images.parked.len(), 1);
    let before = Arc::strong_count(&parked);
    engine.open(br#"{"version":5,"canvas_width":20,"canvas_height":20,"fps":12,"figure_types":[],"keyframes":[{"duration_raw":1,"objects":[]}],"backgrounds":[]}"#, "json", "replacement").unwrap();
    while engine.step() {}
    assert_eq!(engine.inner.state.lock().images.parked.len(), 0);
    assert!(Arc::strong_count(&parked) < before, "the parked task no longer holds the replaced document");
    assert_eq!(engine.images_backlog(), (0, 0));
}

#[test]
fn a_picture_the_memory_cannot_hold_is_not_decoded_and_the_engine_goes_on() {
    let engine = bounded(usize::MAX);
    assert_eq!(engine.pictures_refused(), 0);
    // Decoding reserves what it works with; with 1 MiB of memory a cel of hundreds of tiles does not fit.
    styk_alloc::with_limit(1 << 20, || while engine.step() {});
    assert_eq!(engine.pictures_refused(), 2, "both pictures were refused");
    assert_eq!(engine.images_backlog(), (0, 0), "a refused picture ends the waiting like one that cannot be decoded");
    assert_eq!(engine.inner.state.lock().images.ready_bytes, 0);
    assert_eq!(engine.inner.state.lock().images.inflight_bytes, 0);
    // The document is still the engine's, and a later decode (after a redecode) finds the memory.
    engine.redecode_images();
    while engine.step() {}
    assert!(engine.images_backlog().1 > 0, "the pictures are decoded once the memory is there");
}

#[test]
fn pictures_a_frame_waits_for_are_decoded_several_at_a_time() {
    let budget = 64 << 20;
    let mut whole = Store::default();
    assert!(whole.admit_decode(budget, budget));
    assert!(!whole.admit_decode(budget, budget), "a document decoded whole decodes one 4K picture at a time");
    let mut demanded = Store { demand: true, ..Store::default() };
    for _ in 0..3 {
        assert!(demanded.admit_decode(budget, budget));
    }
    assert!(!demanded.admit_decode(budget, budget), "the pictures a frame waits for are decoded three at a time, not more");
}

#[test]
fn live_pages_that_move_keep_what_was_written_to_them() {
    let mut uploaded = Uploaded::default();
    uploaded.mark(1, 2, 3);
    uploaded.mark(2, 4, 5);
    uploaded.mark(0, 6, 7);
    // Two live pages that began at page 1 begin at page 2 now.
    uploaded.move_pages(1, 2, 2);
    let held: std::collections::HashSet<u64> = uploaded.places.clone();
    assert_eq!(held, [place(0, 6, 7), place(2, 2, 3), place(3, 4, 5)].into_iter().collect());
    uploaded.move_pages(3, 3, 1);
    assert_eq!(uploaded.len(), 3, "a page that stays is not touched");
}

#[test]
fn a_tile_decoded_for_a_placement_given_up_is_dropped_and_one_for_the_placement_held_is_taken() {
    let engine = drawing();
    let generation = engine.generation().unwrap();
    let key = *generation.assets.cels.keys().next().unwrap();
    let serial = generation.assets.placement(key);
    assert_ne!(serial, 0);
    let tile = |placement| Arc::new(DecodedImage { index: 0, drawing: true, soft: false, width: 68, height: 68, rgba: vec![1; 68 * 68 * 4], placement });
    {
        let mut state = engine.inner.state.lock();
        state.images.ready.push_back(tile(serial + 1000));
        state.images.ready.push_back(tile(serial));
        state.images.ready.push_back(tile(serial + 1000));
        state.images.ready_bytes = 3 * 68 * 68 * 4;
    }
    let taken = engine.take_images(usize::MAX);
    assert_eq!(taken.iter().map(|image| image.placement).collect::<Vec<_>>(), vec![serial], "only the placement the document holds");
    let state = engine.inner.state.lock();
    assert_eq!((state.images.ready.len(), state.images.ready_bytes), (0, 0), "the stale tiles are gone, and are not counted");
}

#[test]
fn a_cel_the_document_replaced_is_not_decoded_and_does_not_hold_the_pictures_pending_back() {
    let engine = drawing();
    let generation = engine.generation().unwrap();
    let key = *generation.assets.cels.keys().next().unwrap();
    // The document in front places no cel: the one decoded for `generation` was replaced.
    let replaced = Arc::new(Generation { id: generation.id + 1, lineage: generation.lineage, revision: generation.revision + 1, prepared: generation.prepared.clone(), assets: Arc::new(Assets::default()), open_ms: 0.0, anchors: None });
    {
        let mut state = engine.inner.state.lock();
        state.current = Some(replaced);
        state.images.remaining = 1;
    }
    engine.decode_picture(&generation, Picture::Cel(key));
    assert_eq!(engine.images_backlog(), (0, 0), "nothing decoded, nothing left to wait for");
    // The document that still places it has it decoded.
    engine.inner.state.lock().current = Some(generation.clone());
    engine.inner.state.lock().images.remaining = 1;
    engine.decode_picture(&generation, Picture::Cel(key));
    let (left, decoded) = engine.images_backlog();
    assert_eq!(left, 0);
    assert!(decoded > 0, "the cel the document places is decoded");
}

#[test]
fn a_frame_that_draws_the_slots_a_replaced_cel_gave_waits_until_the_new_tiles_are_all_in() {
    use styk_draw::{DrawList, Prim, K_IMAGE};
    use styk_eval::assets::{decode_cel, Assets};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json");
    let mut loader = styk_eval::load::Loader::new();
    let first = loader.document(&styk_doc::json::parse(&std::fs::read(&path).unwrap()).unwrap(), "p").unwrap();
    let cel = |document: &styk_eval::doc::Document| document.figures[0].images.iter().find_map(|image| image.tiles.clone()).unwrap();
    let assets = Assets::build(&first);
    let mut uploaded = Uploaded::default();
    uploaded.observe(&assets);
    for image in decode_cel(&assets, &cel(&first)) {
        uploaded.record(&assets, &image);
    }
    let sampling = |assets: &Assets, tiles: &Arc<styk_eval::doc::DrawingTiles>| {
        let entry = assets.drawing[assets.cel_slots(tiles).unwrap()[0][0] as usize];
        DrawList { prims: vec![Prim { kind: K_IMAGE, group: 0, color: 0, paint: 0, a: [0.0; 4], b: [0.0, 0.0, entry.layer as f32, 0.0], c: entry.uv() }], ..Default::default() }
    };
    assert!(!uploaded.lacks(&sampling(&assets, &cel(&first))) && !uploaded.refilling_in(&sampling(&assets, &cel(&first))), "the cel placed first is in");
    // A distinct cel payload (loaded with its own loader so it has a fresh TileSet identity) takes the slots of the one before.
    let next = styk_eval::load::Loader::new().document(&styk_doc::json::parse(&std::fs::read(&path).unwrap()).unwrap(), "p").unwrap();
    let replaced = assets.extended(&next);
    uploaded.observe(&replaced);
    let list = sampling(&replaced, &cel(&next));
    assert!(uploaded.refilling_in(&list), "its slots hold the old cel's pixels");
    assert!(uploaded.lacks(&list));
    let tiles = decode_cel(&replaced, &cel(&next));
    let sampled = replaced.cel_slots(&cel(&next)).unwrap()[0][0];
    for image in tiles.iter().filter(|image| image.index != sampled) {
        uploaded.record(&replaced, image);
    }
    assert!(uploaded.refilling_in(&list), "the tile the frame draws is still the old cel's");
    uploaded.record(&replaced, tiles.iter().find(|image| image.index == sampled).expect("the tile is decoded"));
    assert!(!uploaded.refilling_in(&list) && !uploaded.lacks(&list), "every tile in: the frame is drawn");
    // Assets seen again, or a cel that is not new, refill nothing.
    uploaded.observe(&replaced);
    assert!(!uploaded.refilling_in(&list));
}

#[test]
fn a_cel_that_keeps_the_slots_of_the_tiles_it_shares_marks_only_the_slots_it_writes_as_being_refilled() {
    use styk_draw::{DrawList, Prim, K_IMAGE};
    use styk_eval::assets::{decode_cel_changed, Assets};
    use styk_eval::doc::DrawingTiles;
    let png = |value: u8| -> Arc<[u8]> {
        let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([value, 0, 0, 255]));
        let mut bytes = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes.into()
    };
    let cel = |tiles: Vec<(i32, i32, Arc<[u8]>)>| {
        let levels = styk_eval::drawing::level_tiles(&tiles);
        Arc::new(DrawingTiles::new([0.0; 2], 1.0, None, tiles, levels))
    };
    let document_of = |tiles: &Arc<DrawingTiles>| {
        let mut doc = styk_eval::open(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json")).unwrap();
        for image in Arc::make_mut(&mut doc.figures[0]).images.iter_mut().filter(|image| image.tiles.is_some()) {
            image.tiles = Some(tiles.clone());
        }
        doc
    };
    // Two tiles far apart (their level-0 neighbourhoods do not touch); the second is painted again by the next cel.
    let (kept, old_second) = (png(10), png(20));
    let before = cel(vec![(0, 0, kept.clone()), (50, 50, old_second)]);
    let after = cel(vec![(0, 0, kept), (50, 50, png(30))]);
    let (first_doc, next_doc) = (document_of(&before), document_of(&after));
    let a = Assets::build(&first_doc);
    let mut uploaded = Uploaded::default();
    uploaded.observe(&a);
    for image in decode_cel_changed(&a, &before) {
        uploaded.record(&a, &image);
    }
    // The old cel's decode left its ink for the next.
    assert!(before.tile_ink.get().is_some());
    let b = a.extended_inheriting(&next_doc, true);
    uploaded.observe(&b);
    let list = |coord: (i32, i32)| {
        let at = after.levels[0].binary_search_by_key(&(coord.1, coord.0), |&(x, y)| (y, x)).unwrap();
        let entry = b.drawing[b.cel_slots(&after).unwrap()[0][at] as usize];
        DrawList { prims: vec![Prim { kind: K_IMAGE, group: 0, color: 0, paint: 0, a: [0.0; 4], b: [0.0, 0.0, entry.layer as f32, 0.0], c: entry.uv() }], ..Default::default() }
    };
    assert!(!uploaded.refilling_in(&list((0, 0))) && !uploaded.lacks(&list((0, 0))), "the tile it shares is in its slot: a frame that draws it is drawn");
    assert!(uploaded.refilling_in(&list((50, 50))) && uploaded.lacks(&list((50, 50))), "the tile it paints again holds the old cel's pixels until it is written");
    let written = decode_cel_changed(&b, &after);
    assert!(written.iter().all(|image| image.placement == b.placement(after.key())));
    for image in &written {
        uploaded.record(&b, image);
    }
    assert!(!uploaded.refilling_in(&list((50, 50))) && !uploaded.lacks(&list((50, 50))));
}

/// The places a refused decode leaves to write over with nothing are not tiles until the renderer takes them: a large replacement refused
/// because the memory is short must not allocate a tile for each place at once.
#[test]
fn the_places_of_a_refused_cel_become_tiles_only_as_the_renderer_takes_them() {
    use crate::document::{OpenOptions, OpenSource};
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json");
    let text = std::fs::read(file).unwrap();
    let engine = Engine::new(clock, Budgets::for_device(None));
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "refused cel" }, OpenOptions::default(), &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    // The first publication is decoded and not taken, so the atlas holds nothing the next may share: it is written whole.
    while engine.step() {}
    // A changed cel (first two tiles' PNGs swapped): its slots are the ones of the cel before, and its decode is refused.
    let mut next = opened.tree.clone();
    let asset = &mut next.make_obj().unwrap().get_mut("figure_types").unwrap().make_arr().unwrap()[0].make_obj().unwrap().get_mut("image_assets").unwrap().make_arr().unwrap()[0];
    let blob = asset.get("styk_tiles").and_then(styk_doc::Value::payload_bytes).expect("the cel's tiles");
    let mut parsed = styk_eval::drawing::parse_tiles(&blob).expect("tiles");
    let swap = parsed[0].2.clone();
    parsed[0].2 = parsed[1].2.clone();
    parsed[1].2 = swap;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x5459_5453u32.to_be_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&64u32.to_le_bytes());
    bytes.extend_from_slice(&(parsed.len() as u32).to_le_bytes());
    for (x, y, png) in &parsed {
        bytes.extend_from_slice(&(*x as u32).to_le_bytes());
        bytes.extend_from_slice(&(*y as u32).to_le_bytes());
        bytes.extend_from_slice(&(png.len() as u32).to_le_bytes());
        bytes.extend_from_slice(png);
    }
    use base64::Engine as _;
    let payload = format!("data:application/x-styk-tiles;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
    asset.make_obj().unwrap().set("styk_tiles", styk_doc::Value::str(&payload));
    engine.publish_tree(opened.lineage(), next, 2).unwrap().expect("the document is the engine's");
    assert!(engine.take_images(usize::MAX).is_empty(), "what the first publication decoded is for the cel the second replaced: dropped");
    let tiles: usize = engine.generation().unwrap().assets.cels.values().map(|(_, slots)| slots.iter().map(Vec::len).sum::<usize>()).sum();
    styk_alloc::with_limit(1 << 20, || while engine.step() {});
    assert!(engine.pictures_refused() > 0, "the decode was refused");
    {
        let state = engine.inner.state.lock();
        assert!(state.images.ready.is_empty() && state.images.ready_bytes == 0, "no tile is held for the places");
        assert_eq!(state.images.cleared.len(), tiles, "the places are named");
    }
    assert_eq!(engine.images_backlog(), (0, tiles), "and the renderer is to take them");
    let one = engine.take_images(1);
    assert_eq!(one.len(), 1, "one at least, no more than the budget leaves room for");
    let some = engine.take_images(3 * styk_eval::assets::BLANK_TILE_BYTES);
    assert_eq!(some.len(), 3);
    let rest = engine.take_images(usize::MAX);
    assert_eq!(1 + 3 + rest.len(), tiles);
    assert_eq!(engine.images_backlog(), (0, 0));
}

#[test]
fn on_demand_publication_defers_drawing_cels_and_decodes_them_when_asked() {
    use base64::Engine as _;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-eval/tests/fixtures/drawlist/drawing-cel.json");
    let mut tree = styk_doc::json::parse(&std::fs::read(file).unwrap()).unwrap();
    // A 4,094² PNG fills page 0 so the drawing cel packs onto page 1 (2 pages > atlas_pages(1)).
    let mut png = Vec::new();
    let img = image::RgbaImage::new(4094, 4094);
    img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(&png));
    let bg = styk_doc::json::parse(format!(r#"{{"background_id":1,"kind":1,"width":4094,"height":4094,"data_url":"{url}"}}"#).as_bytes()).unwrap();
    tree.make_obj().unwrap().set("backgrounds", styk_doc::Value::Arr(Arc::new(vec![bg])));
    let json = styk_doc::json::to_string(&tree);

    let engine = Engine::new(clock, Budgets::for_device(None));
    engine.set_atlas_pages(1);
    engine.open(json.as_bytes(), "json", "on-demand cel").unwrap();
    let generation = engine.generation().unwrap();
    assert!(on_demand(&generation.assets, engine.atlas_pages()), "2-page document uses on-demand residency when atlas_pages=1");
    // Only the 1 image's soft copy is queued on open; the drawing cel is deferred until requested.
    assert_eq!(engine.images_pending(), 1, "only soft picture copy queued; drawing cel deferred");
    while engine.step() {}
    let initial = engine.take_images(usize::MAX);
    assert!(initial.iter().all(|image| image.soft && !image.drawing), "no cel tiles decoded until requested");
    assert_eq!(engine.images_pending(), 0);

    let cel = *generation.assets.cels.keys().next().expect("one cel");
    engine.decode_cels(&generation, &[cel], true);
    assert!(engine.images_pending() > 0, "requested cel is queued");
    while engine.step() {}
    let decoded = engine.take_images(usize::MAX);
    let expected: usize = generation.assets.cels[&cel].1.iter().map(Vec::len).sum();
    assert_eq!(decoded.iter().filter(|image| image.drawing).count(), expected, "all tile levels of the requested cel decode on demand");
    assert_eq!(engine.images_pending(), 0);
}

#[test]
fn clearing_tiles_carry_refusal_provenance_to_complete_frame_presenters() {
    let engine=drawing();
    let generation=engine.generation().unwrap();
    let cel=*generation.assets.cels.keys().next().unwrap();
    let placement=generation.assets.placement(cel);
    let slot=generation.assets.cels[&cel].1[0][0];
    engine.inner.state.lock().images.cleared.push((slot,placement));
    let batch=engine.take_picture_batch(1);
    assert_eq!(batch.refused,vec![placement]);
    assert_eq!(batch.images.len(),1);
    assert_eq!(batch.images[0].placement,placement);
    assert!(batch.images[0].rgba.iter().all(|&byte| byte==0));
    assert!(engine.take_picture_batch(1).refused.is_empty());
}

/// A drawing tile of the root at `(x, y)` of the scene, `side` units square, sampling the slot at texel `(u, v)` of `layer` and, with
/// `parent`, the paint row of its parent tile.
fn tile(x: f32, y: f32, side: f32, layer: u32, u: u32, v: u32, parent: Option<u32>) -> styk_draw::Prim {
    let page = PAGE as f32;
    styk_draw::Prim { kind: K_IMAGE | styk_draw::F_DRAWING, group: 0, color: 0xffff_ffff, paint: parent.unwrap_or(styk_draw::NO_PAINT), a: [x, y, side, 0.0], b: [0.0, side, layer as f32, 0.0], c: [u as f32 / page, v as f32 / page, (u + 64) as f32 / page, (v + 64) as f32 / page] }
}

/// The part a frame differs in: the quads of the drawing tiles whose slot or parent slot was written since the frame on show, and the
/// drawing tiles the list changed in, before and after, through the view; the frame whole when something else changed.
#[test]
fn a_frame_differs_in_the_tiles_written_and_changed_since_the_frame_on_show() {
    // Two units a pixel, the scene's origin at (10, 20).
    let matrix = [2.0, 0.0, 0.0, 2.0, 10.0, 20.0];
    let background = styk_draw::Prim { kind: styk_draw::K_FILL_VIEW, ..Default::default() };
    let capsule = styk_draw::Prim { kind: styk_draw::K_CAPSULE, a: [0.0, 0.0, 400.0, 300.0], ..Default::default() };
    let list = DrawList {
        prims: vec![background, capsule, tile(0.0, 0.0, 32.0, 3, 2, 2, None), tile(32.0, 0.0, 32.0, 3, 70, 2, Some(0)), tile(100.0, 100.0, 64.0, 3, 138, 2, None)],
        paints: vec![[3.0, 206.0, 2.0, 1.0]],
        ..Default::default()
    };
    let mut written = LiveWrites::default();
    let mut runs = DrawingRuns::default();
    assert_eq!(written.part(&list, None, runs.of(&Arc::new(list.clone()), None), matrix), Some([0.0; 4]), "nothing changed: an empty part");
    // The first tile's slot: its quad, (0, 0)–(32, 32) in the scene, is (10, 20)–(74, 84) on the target, with the margin.
    written.mark(3, 2, 2);
    assert_eq!(written.part(&list, None, runs.of(&Arc::new(list.clone()), None), matrix), Some([8.0, 18.0, 76.0, 86.0]));
    // The second tile's parent: the second tile, beside the first.
    written.clear();
    written.mark(3, 206, 2);
    assert_eq!(written.part(&list, None, runs.of(&Arc::new(list.clone()), None), matrix), Some([72.0, 18.0, 140.0, 86.0]));
    // A tile that moved: where it was and where it is.
    written.clear();
    let mut moved = list.clone();
    moved.prims[4] = tile(120.0, 100.0, 64.0, 3, 138, 2, None);
    assert_eq!(written.part(&moved, Some((&list, &[(4, 5)])), runs.of(&Arc::new(moved.clone()), None), matrix), Some([208.0, 218.0, 380.0, 350.0]));
    // A tile that became room: where it was.
    let mut gone = list.clone();
    gone.prims[4] = styk_eval::drawlist::room_quad(&list.prims[4]);
    assert_eq!(written.part(&gone, Some((&list, &[(4, 5)])), runs.of(&Arc::new(gone.clone()), None), matrix), Some([208.0, 218.0, 340.0, 350.0]));
    // A tile of a level the view does not show draws nothing, moved or written: it adds nothing (this view shows a level-3 tile 64 units
    // square at two pixels a texel, where it shows level 0).
    let mut upper = list.clone();
    upper.prims[4].b[3] = 3.0;
    let mut upper_moved = upper.clone();
    upper_moved.prims[4].a[0] += 500.0;
    assert_eq!(written.part(&upper_moved, Some((&upper, &[(4, 5)])), runs.of(&Arc::new(upper_moved.clone()), None), matrix), Some([0.0; 4]));
    // Anything else that changed can reach anywhere: the frame is drawn whole.
    let mut other = list.clone();
    other.prims[1].a[2] += 1.0;
    assert_eq!(written.part(&other, Some((&list, &[(1, 2)])), runs.of(&Arc::new(other.clone()), None), matrix), None);
    let mut nested = list.clone();
    nested.prims[2].group = 1;
    written.mark(3, 2, 2);
    assert_eq!(written.part(&nested, None, runs.of(&Arc::new(nested.clone()), None), matrix), None, "a tile in an isolation group is drawn through its group");
    let longer = DrawList { prims: [list.prims.clone(), vec![background]].concat(), ..list.clone() };
    assert_eq!(written.part(&longer, Some((&list, &[])), runs.of(&Arc::new(longer.clone()), None), matrix), None, "a list laid out anew");
}

/// The runs of a list's drawing tiles are kept for a list encoded over the one they were found in, and read again for any other.
#[test]
fn drawing_runs_are_kept_while_lists_keep_their_layout() {
    let capsule = styk_draw::Prim { kind: styk_draw::K_CAPSULE, ..Default::default() };
    let first = Arc::new(DrawList { prims: vec![capsule, tile(0.0, 0.0, 32.0, 3, 2, 2, None), tile(32.0, 0.0, 32.0, 3, 70, 2, None), capsule, tile(0.0, 32.0, 32.0, 3, 138, 2, None)], ..Default::default() });
    let mut runs = DrawingRuns::default();
    assert_eq!(runs.of(&first, None), &[(1, 3), (4, 5)]);
    // Encoded over it, a tile changed: the same runs, without reading the list.
    let mut next = (*first).clone();
    next.prims[2].a[0] += 1.0;
    let next = Arc::new(next);
    assert_eq!(runs.of(&next, Some((&first, &[(2, 3)]))), &[(1, 3), (4, 5)], "kept while the change lies in them");
    // A change outside them (a capsule became a tile), a list laid out anew, or over a list they were not found in: read again.
    let mut third = (*next).clone();
    third.prims[0] = tile(0.0, 0.0, 1.0, 3, 2, 2, None);
    let third = Arc::new(third);
    assert_eq!(runs.of(&third, Some((&next, &[(0, 1)]))), &[(0, 3), (4, 5)]);
    let other = Arc::new((*first).clone());
    assert_eq!(runs.of(&other, None), &[(1, 3), (4, 5)]);
    let unrelated = Arc::new(DrawList { prims: vec![capsule; 5], ..Default::default() });
    assert_eq!(runs.of(&unrelated, Some((&first, &[]))), &[] as &[(u32, u32)], "over a list they were not found in");
}
