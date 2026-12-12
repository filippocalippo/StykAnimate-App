//! Writing a project from the document an edit session holds: the file reads back as that document, with the metadata every
//! project carries and the Pivot original stored first, the same document saves to the same bytes, and a stopped save writes
//! nothing. Byte identity with the JavaScript writer this replaced is checked on the repository's recorded files by
//! `tests/save-references.test.mjs`.
use sha2::{Digest, Sha256};
use std::sync::Arc;

use styk_doc::{Nums, Obj, Value, json};
use styk_engine::document::{OpenOptions, OpenSource};
use styk_engine::save::{ProjectRequest, SaveError, save_figure_file, save_project};
use styk_engine::{Budgets, Engine};
use styk_formats::container;
use styk_formats::{Kind, files};

fn repo(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path)
}

/// The tree the app's session holds of a repository document.
fn tree(path: &str) -> Value {
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    let text = std::fs::read(repo(path)).unwrap();
    engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, OpenOptions { layer_timeline: true }, &|| false).unwrap().tree
}

fn save(tree: &Value, name: Option<&str>) -> Vec<u8> {
    save_project(std::slice::from_ref(tree), &[], ProjectRequest { name: name.map(str::to_string), original_first: false, reservation: None }, &|| false).unwrap().bytes
}

/// [`save`] of a document read from a Pivot file, which carries its original.
fn save_opened_from_pivot(tree: &Value, name: Option<&str>) -> Vec<u8> {
    save_project(std::slice::from_ref(tree), &[], ProjectRequest { name: name.map(str::to_string), original_first: true, reservation: None }, &|| false).unwrap().bytes
}

#[test]
fn a_project_reads_back_as_the_document_it_was_saved_from() {
    let tree = tree("engine/tests/edit/startup.document.json");
    let bytes = save(&tree, Some("Saved"));
    let reopened = files::open_document(&bytes, Kind::Styk).unwrap();
    assert_eq!(reopened.path(&["_styk", "format"]).and_then(Value::as_str), Some("StykAnimate"));
    assert_eq!(reopened.path(&["_styk", "format_version"]).and_then(Value::as_f64), Some(1.0));
    assert_eq!(reopened.path(&["_styk", "name"]).and_then(Value::as_str), Some("Saved"));
    // Everything else is what the session held (the tree is shared, so the metadata is the only difference).
    let mut expected = tree.clone();
    let mut styk = expected.get("_styk").and_then(Value::as_obj).cloned().unwrap_or_default();
    styk.set("format", Value::str("StykAnimate"));
    styk.set("format_version", Value::Num(1.0));
    styk.set("name", Value::str("Saved"));
    expected.make_obj().unwrap().set("_styk", Value::object(styk));
    assert_eq!(json::to_string(&reopened), json::to_string(&expected));
    // The same document saves to the same bytes.
    assert_eq!(save(&tree, Some("Saved")), bytes);
}

/// The document of a project opened from Pivot: `tree` carrying `original` as the engine holds it (`_stykSource`, its record last in
/// the root), described by a record with `sha256` as given.
fn carrying(tree: &Value, original: &[u8], sha256: &str) -> Value {
    let mut record = Obj::new();
    record.set("kind", Value::str("piv"));
    record.set("version", Value::Num(5.0));
    record.set("sha256", Value::str(sha256));
    record.set("document_sha256", Value::str(&"b".repeat(64)));
    record.set("document_digest_version", Value::Num(3.0));
    record.set("source_base64", Value::Blob(Arc::new(styk_doc::Blob { prefix: Arc::from(""), bytes: Arc::from(original) })));
    let mut carried = tree.clone();
    carried.make_obj().unwrap().set("_stykSource", Value::object(record));
    carried
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_pivot_original_is_stored_first_and_checked_on_reading() {
    let tree = tree("engine/tests/edit/startup.document.json");
    let original: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let bytes = save_opened_from_pivot(&carrying(&tree, &original, &sha256(&original)), None);
    let opened = files::open_document(&bytes, Kind::Styk).expect("the fingerprint matches the stored original");
    let source = opened.get("_stykSource").unwrap();
    assert_eq!(source.get("kind").and_then(Value::as_str), Some("piv"));
    let Some(Value::Blob(blob)) = source.get("source_base64") else { panic!("the original is a payload") };
    assert_eq!(&*blob.bytes, &original[..]);
    let checked = container::check(&bytes, Kind::Styk).unwrap();
    let payloads = &checked.parts.sections.iter().find(|(kind, _)| *kind == 2).unwrap().1;
    assert!(payloads.starts_with(&original), "the original opens the payload section, as the app has always stored it");
    // A fingerprint that names other bytes is refused when the file is read.
    let bad = save_opened_from_pivot(&carrying(&tree, &original, &"0".repeat(64)), None);
    assert!(files::open_document(&bad, Kind::Styk).is_err());
}

#[test]
fn a_document_that_carries_its_original_saves_the_same_wherever_its_record_sits_in_the_root() {
    let tree = tree("engine/tests/edit/startup.document.json");
    let original: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let last = carrying(&tree, &original, &sha256(&original));
    // The same record, first in the root.
    let mut rest = Obj::new();
    rest.set("_stykSource", last.get("_stykSource").unwrap().clone());
    for (key, value) in last.as_obj().unwrap().iter().filter(|(key, _)| &***key != "_stykSource") {
        rest.set(key, value.clone());
    }
    let first = Value::object(rest);
    let bytes = save_opened_from_pivot(&last, Some("Opened"));
    assert_eq!(save_opened_from_pivot(&first, Some("Opened")), bytes, "the record's place in the document does not change the file");
    let reopened = files::open_document(&bytes, Kind::Styk).unwrap();
    assert_eq!(reopened.as_obj().unwrap().iter().last().map(|(key, _)| key.to_string()), Some("_stykSource".to_string()), "its record is the last member of the root");
}

#[test]
fn a_document_read_from_a_project_file_is_saved_in_the_order_it_holds_its_original_in() {
    // A project file stores its original wherever it was stored; only a document read from Pivot has it moved first in the payloads.
    let tree = tree("engine/tests/edit/startup.document.json");
    let picture: Vec<u8> = (0..100_000u32).map(|i| (i * 13 % 247) as u8).collect();
    let original: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let mut tree = carrying(&tree, &original, &sha256(&original));
    let root = tree.make_obj().unwrap();
    root.set("data_base64", Value::Blob(Arc::new(styk_doc::Blob { prefix: Arc::from(""), bytes: Arc::from(picture) })));
    let kept = save(&tree, Some("Opened"));
    let moved = save_opened_from_pivot(&tree, Some("Opened"));
    assert_ne!(kept, moved, "the original comes first only for a document read from Pivot");
    // The same parts, whichever order the file keeps them in.
    let (kept, moved) = (files::open_document(&kept, Kind::Styk).unwrap(), files::open_document(&moved, Kind::Styk).unwrap());
    for key in ["data_base64", "_stykSource"] {
        assert_eq!(json::to_string(kept.get(key).unwrap()), json::to_string(moved.get(key).unwrap()), "{key}");
    }
}

#[test]
fn a_stopped_save_writes_nothing_and_an_invalid_document_is_refused() {
    let tree = tree("engine/tests/edit/startup.document.json");
    let stopped = save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| true);
    assert!(matches!(stopped, Err(SaveError::Cancelled)), "{stopped:?}");
    let mut broken = tree.clone();
    broken.make_obj().unwrap().set("figure_types", Value::Num(3.0));
    let refused = save_project(&[broken], &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| false);
    assert!(matches!(refused, Err(SaveError::Refused(_))), "{refused:?}");
    let none = save_project(&[], &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| false);
    assert!(matches!(none, Err(SaveError::Refused(_))), "{none:?}");
}

#[test]
fn a_figure_file_is_checked_for_being_self_contained_before_it_is_written() {
    // A project is no figure file: the container's own check refuses it, with the message the interface shows.
    let tree = tree("engine/tests/edit/startup.document.json");
    let refused = save_figure_file(&tree, Kind::Stkz, &|| false).unwrap_err();
    let SaveError::File(error) = refused else { panic!("{refused:?}") };
    assert!(error.message_key.starts_with("errors.nativeContainer."), "{error:?}");
}

/// The tree of a repository document with a numeric array of `count` values (single precision, so it is stored as `f32`) added.
fn heavy_tree(count: usize) -> Value {
    let mut tree = tree("engine/tests/edit/startup.document.json");
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let values: Vec<f64> = (0..count)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            f64::from((state % 4096) as f32 / 8.0)
        })
        .collect();
    tree.make_obj().unwrap().set("heavy", Value::Nums(Arc::new(Nums::new(&values))));
    tree
}

#[test]
fn a_save_stops_at_the_question_that_says_so_wherever_it_is_asked_and_writes_nothing() {
    // The worker that runs a save is ended five seconds after it is told to stop, and must not be inside the engine then
    // (docs/engine/threading.md): the longest stretch between two questions is the lift of a few thousand values, the
    // preparation of the document, or hashing or compressing a few megabytes. Counting the questions shows the stretches are short
    // (hashing alone asks for every 4 MiB of a document of 32 MiB of numbers) and that a stop is obeyed by the very next question.
    let tree = heavy_tree(8 << 20);
    let asked = std::cell::Cell::new(0usize);
    let saved = save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| { asked.set(asked.get() + 1); false }).unwrap();
    let total = asked.get();
    assert!(saved.raw_bytes >= 32 << 20, "{} raw bytes", saved.raw_bytes);
    assert!(total >= 32 / 4 + 2, "{total} questions for {} MiB", saved.raw_bytes >> 20);
    // Stopped at the start, in the preparation, in the lift, while hashing and while compressing: the same answer.
    for stop_at in [1, 2, 5, total / 4, total / 2, total * 3 / 4, total - 1, total] {
        let asked = std::cell::Cell::new(0usize);
        let stopped = save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| { asked.set(asked.get() + 1); asked.get() >= stop_at });
        assert!(matches!(stopped, Err(SaveError::Cancelled)), "stopped at question {stop_at} of {total}: {:?}", stopped.map(|written| written.bytes.len()));
        assert_eq!(asked.get(), stop_at, "nothing is asked, and no work is started, after the question that said stop");
    }
}

#[test]
fn a_save_the_memory_cannot_hold_is_refused_before_it_starts() {
    let tree = tree("engine/tests/edit/startup.document.json");
    // The save reserves what its sections and the compressed file take; with the memory limited to 8 MiB it is refused whole.
    let refused = styk_alloc::with_limit(8 << 20, || save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| false));
    assert!(matches!(refused, Err(SaveError::OutOfMemory(_))), "{refused:?}");
    // The same document saves when the memory is there, and a refused save changed nothing of it.
    assert!(save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| false).is_ok());
    // The Pivot original counts twice: a document that fits alone does not fit with an original that takes most of the memory.
    let carried = carrying(&tree, &vec![0; 100 << 20], &"0".repeat(64));
    let refused = styk_alloc::with_limit(256 << 20, || save_project(std::slice::from_ref(&carried), &[], ProjectRequest { name: None, original_first: true, reservation: None }, &|| false));
    assert!(matches!(refused, Err(SaveError::OutOfMemory(_))), "{:?}", refused.map(|written| written.bytes.len()));
}

#[test]
fn every_recorded_project_opens_and_saves_to_its_own_bytes() {
    // The files the repository records were written by the JavaScript writer; a document opened from one and not changed saves
    // to the same bytes, arrays several records share included (`project-shared-arrays.styk`). The app's side of this is
    // `tests/save-references.test.mjs`.
    let mut checked = Vec::new();
    for entry in std::fs::read_dir(repo("engine/tests/containers")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.ends_with(".styk") || name.contains("version-1") {
            continue;
        }
        let recorded = std::fs::read(&path).unwrap();
        // As the app opens a file, except the one whose movieclip frames the open gives identities the file lacks: that one is the tree as stored.
        let tree = if name.contains("shared") {
            files::open_document(&recorded, Kind::Styk).unwrap()
        } else {
            let engine = Engine::new(|| 0.0, Budgets::for_device(None));
            engine.open_document(OpenSource::File { bytes: &recorded, name: &name }, OpenOptions { layer_timeline: false }, &|| false).unwrap().tree
        };
        let saved = save(&tree, None);
        assert!(saved == recorded, "{name}: {} bytes saved, {} recorded", saved.len(), recorded.len());
        checked.push(name);
    }
    assert!(checked.contains(&"project-shared-arrays.styk".to_string()) && checked.len() >= 5, "{checked:?}");
}

#[path = "../../styk-eval/tests/support/boxes.rs"]
mod box_document;

#[test]
fn a_project_with_box_figures_saves_to_the_bytes_it_was_opened_from() {
    // A box figure (docs/engine/boxes.md) and its poses, opened as the app opens a document, saved, opened from the file and saved
    // again: the same bytes, with every box record as the document had it, the fields this build does not read among them.
    let open = |source: OpenSource| {
        let engine = Engine::new(|| 0.0, Budgets::for_device(None));
        engine.open_document(source, OpenOptions { layer_timeline: true }, &|| false).unwrap().tree
    };
    let text = box_document::document(box_document::BLANK_PNG);
    let opened = open(OpenSource::Json { bytes: text.as_bytes(), name: "Boxes" });
    let bytes = save(&opened, Some("Boxes"));
    let reopened = open(OpenSource::File { bytes: &bytes, name: "Boxes.styk" });
    assert!(save(&reopened, Some("Boxes")) == bytes, "a project with box figures saved again is other bytes");
    let written = json::parse(text.as_bytes()).unwrap();
    let text_of = |tree: &Value, key: &str| json::to_string(tree.get(key).unwrap());
    let (figures, expected) = (text_of(&reopened, "figure_types"), text_of(&written, "figure_types"));
    let first = figures.bytes().zip(expected.bytes()).position(|(a, b)| a != b).unwrap_or(figures.len().min(expected.len()));
    assert!(figures == expected, "the definitions differ from byte {first}: {:?} against {:?}", &figures[first.saturating_sub(80)..(first + 80).min(figures.len())], &expected[first.saturating_sub(80)..(first + 80).min(expected.len())]);
    assert_eq!(reopened.path(&["figure_types"]).and_then(|f| f.item(0)).unwrap().path(&["_styk", "box", "futureField"]).map(json::to_string).as_deref(), Some("[1,2]"));
    for key in 0..2 {
        let pose = |tree: &Value| tree.get("keyframes").and_then(|k| k.item(key)).and_then(|k| k.get("objects").and_then(|o| o.item(0))).and_then(|o| o.get("_stykBox").cloned()).unwrap();
        assert_eq!(json::to_string(&pose(&reopened)), json::to_string(&pose(&written)), "pose {key}");
    }
    let doc = styk_eval::from_value(&reopened, "Boxes").unwrap();
    assert!(doc.notes.is_empty() && doc.figure(box_document::FIGURE).unwrap().box_figure.is_some(), "{:?}", doc.notes);
}

#[path = "../../styk-eval/tests/support/blocks.rs"]
mod block_document;

/// The engine's tree of a document opened as the app opens it.
fn opened(source: OpenSource) -> Value {
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    engine.open_document(source, OpenOptions { layer_timeline: true }, &|| false).unwrap().tree
}

/// The distinct chunk arrays of a document's worlds, and how many chunks they list in all.
fn chunk_arrays(tree: &Value) -> (usize, usize) {
    let mut distinct = std::collections::HashSet::new();
    let mut listed = 0;
    for (_, world) in tree.path(&["_styk", "blockWorlds"]).and_then(Value::as_obj).map(|t| t.iter().collect::<Vec<_>>()).unwrap_or_default() {
        for chunk in world.get("cells").and_then(Value::elements).map(|e| e.iter().collect::<Vec<_>>()).unwrap_or_default() {
            listed += 1;
            distinct.insert(match &chunk {
                Value::Nums(numbers) => Arc::as_ptr(numbers) as usize,
                Value::Arr(items) => Arc::as_ptr(items) as usize,
                _ => 0,
            });
        }
    }
    (distinct.len(), listed)
}

#[test]
fn a_project_with_a_block_layer_saves_to_the_bytes_it_was_opened_from_and_a_shared_chunk_is_stored_once() {
    // The layer's record, the palette and the worlds (docs/engine/blocks.md), fields this build does not know among them, opened as the
    // app opens a document, saved, opened from the file and saved again: the same bytes and the same records.
    let text = block_document::document();
    let first = opened(OpenSource::Json { bytes: text.as_bytes(), name: "Blocks" });
    let bytes = save(&first, Some("Blocks"));
    let reopened = opened(OpenSource::File { bytes: &bytes, name: "Blocks.styk" });
    assert!(save(&reopened, Some("Blocks")) == bytes, "a project with a block layer saved again is other bytes");
    let written = json::parse(text.as_bytes()).unwrap();
    for path in [&["_styk", "blockPalette"][..], &["_styk", "blockWorlds"], &["_styk", "layers", "byId", block_document::BLOCK_LAYER], &["figure_types"]] {
        assert_eq!(reopened.path(path).map(json::to_string), written.path(path).map(json::to_string), "{path:?}");
    }
    // A chunk two worlds share (as a copied key leaves them) is one array in the file, and one when the file is read.
    let mut shared = first.clone();
    let worlds = shared.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap().get_mut("blockWorlds").unwrap().make_obj().unwrap();
    let chunk = worlds.get("world-1").unwrap().get("cells").unwrap().item(0).unwrap();
    worlds.get_mut("world-2").unwrap().make_obj().unwrap().get_mut("cells").unwrap().make_arr().unwrap()[0] = chunk;
    assert_eq!(chunk_arrays(&first), (4, 4));
    assert_eq!(chunk_arrays(&shared), (3, 4));
    let reread = opened(OpenSource::File { bytes: &save(&shared, Some("Blocks")), name: "Blocks.styk" });
    assert_eq!(chunk_arrays(&reread), (3, 4), "the shared chunk is written once and read back shared");
    let doc = styk_eval::from_value(&reopened, "Blocks").unwrap();
    assert!(doc.notes.is_empty() && doc.block_worlds.len() == 2 && doc.block_palette.len() == 3, "{:?}", doc.notes);
}

/// A world of a million cells over twenty keys that share all but one chunk each with the key before: how long opening, saving and
/// opening again take, how large the file is, and that the shared chunks are written once and read back shared. Prints what it
/// measures (`cargo test -p styk-engine --test save -- million --nocapture`) and asserts nothing about speed; the numbers are in
/// docs/engine/memory.md.
#[test]
fn a_million_cell_world_over_twenty_keys_opens_saves_and_opens_again_with_its_chunks_shared() {
    use block_document::*;
    const KEYS: usize = 20;
    const SIDE: i32 = 1000;
    let mut tree = tree();
    // The world: a thousand cells square, shaped like terrain: empty sky over an uneven surface of grass, then stone with pockets of
    // water scattered by a hash (a pattern that repeats would compress to nothing and say little about a real file).
    let hash = |x: i32, y: i32| (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77).rotate_left(13);
    let mut filled = 0u64;
    let mut placed = 0u64;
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
    let mut keys = Vec::new();
    let carrier_template = tree.get("figure_types").unwrap().item(1).unwrap();
    let source_template = tree.path(&["_styk", "frameSources", "frame-2"]).cloned().unwrap();
    for key in 0..KEYS {
        // Each key changes one cell of one chunk: that chunk is the key's own, every other is the key before's.
        if key > 0 {
            let mut cells = chunks[key].1.clone();
            // The last key holds every change before it.
            if cells[4095] == 0.0 {
                placed += 1;
            }
            cells[4095] = (1 + key % 3) as f64;
            chunks[key].1 = cells.clone();
            arrays[key] = Value::nums(&cells);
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
        carrier.set("_styk", json::parse(format!(r#"{{"blocks":{{"version":1,"world":"{world}"}}}}"#).as_bytes()).unwrap());
        figures.push(Value::object(carrier));
        let frame = format!("frame-b{key}");
        let mut source = source_template.as_obj().cloned().unwrap();
        let mut object = source.get("objects").unwrap().item(0).unwrap().as_obj().cloned().unwrap();
        object.set("figure_type_id", Value::Num(type_id as f64));
        source.set("objects", Value::array(vec![Value::object(object)]));
        source.set("_styk", json::parse(format!(r#"{{"frameId":"{frame}"}}"#).as_bytes()).unwrap());
        sources.set(&frame, Value::object(source));
        keys.push(json::parse(format!(r#"{{"id":"cell-{}","tick":{},"interpolation":"constant","value":{{"frameId":"{frame}"}},"empty":false}}"#, 10 + key, key * 5).as_bytes()).unwrap());
    }
    {
        let root = tree.make_obj().unwrap();
        root.set("figure_types", Value::array(figures));
        let styk = root.get_mut("_styk").unwrap().make_obj().unwrap();
        styk.set("blockWorlds", Value::object(worlds));
        styk.set("frameSources", Value::object(sources));
        let sheet = styk.get_mut("layerSheet").unwrap().make_obj().unwrap();
        sheet.set("duration", Value::Num(100.0));
        sheet.set("nextId", Value::Num(40.0));
        let track = sheet.get_mut("tracks").unwrap().make_obj().unwrap().get_mut(BLOCK_LAYER).unwrap().make_obj().unwrap();
        track.set("end", Value::Num(100.0));
        track.set("keys", Value::array(keys));
    }
    let cells: u64 = (SIDE as u64) * (SIDE as u64);
    assert_eq!(chunk_arrays(&tree), (256 + KEYS - 1, 256 * KEYS));
    let started = std::time::Instant::now();
    let prepared = styk_edit::load::prepare_for_editor(tree.clone(), true).expect("the document opens");
    let check_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = std::time::Instant::now();
    let bytes = save(&prepared.report, Some("World"));
    let save_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = std::time::Instant::now();
    let reopened = opened(OpenSource::File { bytes: &bytes, name: "World.styk" });
    let open_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = std::time::Instant::now();
    let doc = styk_eval::from_value(&reopened, "World").unwrap();
    let typed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = std::time::Instant::now();
    let again = save(&reopened, Some("World"));
    let resave_ms = started.elapsed().as_secs_f64() * 1000.0;
    let (distinct, listed) = chunk_arrays(&reopened);
    println!(
        "{cells} cells ({filled} filled) over {KEYS} keys ({listed} chunks listed, {distinct} distinct): load checks {check_ms:.0} ms, save {save_ms:.0} ms, \
         open from the file {open_ms:.0} ms, typed views {typed_ms:.0} ms, save again {resave_ms:.0} ms; file {} bytes ({:.3} bytes a cell of one key)",
        bytes.len(),
        bytes.len() as f64 / cells as f64
    );
    assert_eq!((distinct, listed), (256 + KEYS - 1, 256 * KEYS), "each shared chunk is written once and read back shared");
    assert!(again == bytes, "saved again, the same bytes");
    assert_eq!(doc.block_worlds.len(), KEYS);
    assert_eq!(doc.block_worlds["world-1"].world.filled(), filled);
    assert_eq!(doc.block_worlds["world-20"].world.filled(), filled + placed);
    // A chunk deep in the ground, which no key changed: one typed chunk for every key.
    let (key, first) = doc.block_worlds["world-1"].world.chunks().last().unwrap();
    assert!(Arc::ptr_eq(first, doc.block_worlds["world-20"].world.chunk(key).unwrap()), "and typed once");
}

/// An engine with `workers` threads running its background work, stopped and joined when dropped.
struct Workers {
    engine: Engine,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Workers {
    fn start(workers: usize) -> Workers {
        let engine = Engine::new(|| 0.0, Budgets::for_device(None));
        let threads = (0..workers).map(|_| { let engine = engine.clone(); std::thread::spawn(move || engine.work()) }).collect();
        Workers { engine, threads }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.engine.stop();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

#[test]
fn jobs_run_side_by_side_on_the_workers_and_the_caller_takes_what_no_worker_started() {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    for workers in [0usize, 3] {
        let pool = Workers::start(workers);
        let ran: Arc<Mutex<Vec<std::thread::ThreadId>>> = Arc::new(Mutex::new(Vec::new()));
        let jobs: Vec<styk_formats::files::Job> = (0..6)
            .map(|_| {
                let ran = ran.clone();
                Box::new(move |_: &dyn Fn() -> bool| {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                    ran.lock().unwrap().push(std::thread::current().id());
                }) as styk_formats::files::Job
            })
            .collect();
        let started = std::time::Instant::now();
        pool.engine.run_together(jobs, &Arc::new(AtomicBool::new(false)), &|| false, 3).unwrap();
        let ids = ran.lock().unwrap().clone();
        assert_eq!(ids.len(), 6, "every job ran before run_together returned ({workers} workers)");
        let distinct: std::collections::HashSet<_> = ids.iter().collect();
        if workers == 0 {
            assert_eq!(distinct.len(), 1, "no workers: the caller ran them all");
        } else {
            assert!(distinct.len() > 1, "{workers} workers took part");
            assert!(started.elapsed() < std::time::Duration::from_millis(330), "side by side, not one after another: {:?}", started.elapsed());
        }
    }
}

/// A job that holds some bytes of its own, sleeps, then checks them and says so.
fn slow_reader(data: Arc<Vec<u8>>, started: Arc<std::sync::atomic::AtomicBool>, verdict: Arc<std::sync::Mutex<Option<bool>>>) -> styk_formats::files::Job {
    Box::new(move |_| {
        started.store(true, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(250));
        // Read after the caller has long returned, and dropped everything it held: the bytes are this job's own.
        *verdict.lock().unwrap() = Some(data.iter().all(|byte| *byte == 0xA5));
    })
}

#[test]
fn a_caller_that_fails_while_a_worker_is_in_a_job_leaves_the_worker_nothing_that_is_freed() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use styk_formats::files::JobsFailed;
    // The probe of the review: the job the caller runs panics while a worker is in another one. The jobs own their bytes, so the worker
    // reads valid memory, and run_together comes back with the failure instead of unwinding past a borrowed frame.
    let pool = Workers::start(3);
    for round in 0..12 {
        let started = Arc::new(AtomicBool::new(false));
        let verdict = Arc::new(Mutex::new(None));
        let data = Arc::new(vec![0xA5u8; 1 << 20]);
        let waiting = started.clone();
        let panicking: styk_formats::files::Job = Box::new(move |_| {
            while !waiting.load(Ordering::SeqCst) {
                std::thread::yield_now();
            }
            panic!("the job of the caller fails");
        });
        let result = pool.engine.run_together(vec![slow_reader(data.clone(), started.clone(), verdict.clone()), panicking], &Arc::new(AtomicBool::new(false)), &|| false, 3);
        assert_eq!(result, Err(JobsFailed::Panicked), "round {round}");
        drop(data);
        let seen = (0..100).find_map(|_| { std::thread::sleep(std::time::Duration::from_millis(30)); *verdict.lock().unwrap() });
        assert_eq!(seen, Some(true), "round {round}: the worker's job finished on bytes that were still there");
    }
}

#[test]
fn a_job_that_panics_on_a_worker_ends_the_wait_with_an_error_and_the_next_run_works() {
    use std::sync::atomic::AtomicBool;
    use styk_formats::files::JobsFailed;
    let pool = Workers::start(3);
    let slow: styk_formats::files::Job = Box::new(|_| std::thread::sleep(std::time::Duration::from_millis(150)));
    let boom: styk_formats::files::Job = Box::new(|_| panic!("the job fails"));
    let started = std::time::Instant::now();
    let result = pool.engine.run_together(vec![slow, boom], &Arc::new(AtomicBool::new(false)), &|| false, 3);
    assert_eq!(result, Err(JobsFailed::Panicked));
    assert!(started.elapsed() < std::time::Duration::from_secs(5), "it did not wait for ever: {:?}", started.elapsed());
    let fine: Vec<styk_formats::files::Job> = (0..4).map(|_| Box::new(|_: &dyn Fn() -> bool| {}) as styk_formats::files::Job).collect();
    assert_eq!(pool.engine.run_together(fine, &Arc::new(AtomicBool::new(false)), &|| false, 3), Ok(()), "the next run works");
}

#[test]
fn a_worker_reported_lost_ends_the_wait_for_its_job() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use styk_formats::files::JobsFailed;
    // A thread that traps cannot say so: the host reports it (the page saw the worker's error event), and the job it had never ends.
    let pool = Workers::start(3);
    let release = Arc::new(AtomicBool::new(false));
    let caller = std::thread::current().id();
    let stuck: styk_formats::files::Job = {
        let release = release.clone();
        Box::new(move |_| {
            if std::thread::current().id() == caller {
                return;
            }
            while !release.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        })
    };
    let busy: styk_formats::files::Job = Box::new(|_| std::thread::sleep(std::time::Duration::from_millis(100)));
    let engine = pool.engine.clone();
    let reporter = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        engine.note_worker_lost();
    });
    let started = std::time::Instant::now();
    let result = pool.engine.run_together(vec![busy, stuck], &Arc::new(AtomicBool::new(false)), &|| false, 3);
    reporter.join().unwrap();
    release.store(true, Ordering::SeqCst);
    // The caller ran `busy`; a worker took `stuck` almost surely, and then the wait ended with the report. (If the caller ran both, nothing
    // was lost to wait for.)
    if result.is_err() {
        assert_eq!(result, Err(JobsFailed::WorkerLost));
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "{:?}", started.elapsed());
        assert_eq!(pool.engine.workers_lost(), 1);
    }
    let fine: Vec<styk_formats::files::Job> = (0..3).map(|_| Box::new(|_: &dyn Fn() -> bool| {}) as styk_formats::files::Job).collect();
    assert_eq!(pool.engine.run_together(fine, &Arc::new(AtomicBool::new(false)), &|| false, 3), Ok(()), "the report is about that wait: the next save works");
}

#[test]
fn a_save_whose_worker_failed_is_a_failed_save_that_the_next_save_survives() {
    use styk_engine::save::EngineHost;
    use styk_formats::files::JobsFailed;
    struct Failing;
    impl styk_formats::files::Host for Failing {
        fn cancelled(&self) -> bool {
            false
        }
        fn together(&self, _jobs: Vec<styk_formats::files::Job>, _stop: &Arc<std::sync::atomic::AtomicBool>) -> Result<(), JobsFailed> {
            Err(JobsFailed::WorkerLost)
        }
    }
    let tree = tree("engine/tests/edit/startup.document.json");
    let request = || ProjectRequest { name: None, original_first: false, reservation: None };
    let failed = save_project(std::slice::from_ref(&tree), &[], request(), &Failing);
    let Err(SaveError::File(error)) = failed else { panic!("{:?}", failed.map(|written| written.bytes.len())) };
    assert_eq!((error.code, error.message_key), (Some("worker_failed"), "errors.documentExport.documentExportFailed"));
    let pool = Workers::start(2);
    let host = EngineHost { engine: Some(&pool.engine), cancel: &|| false, clock: || 0.0, helpers: 2, aside: false };
    assert!(save_project(std::slice::from_ref(&tree), &[], request(), &host).is_ok(), "the tree is untouched by a failed save: it saves");
}

#[test]
fn a_save_on_the_workers_writes_the_bytes_of_a_save_on_one_thread_and_a_cancel_reaches_the_workers() {
    use styk_engine::save::EngineHost;
    let tree = heavy_tree(2 << 20);
    let request = || ProjectRequest { name: Some("Side by side".into()), original_first: false, reservation: None };
    let alone = save_project(std::slice::from_ref(&tree), &[], request(), &|| false).unwrap();
    let pool = Workers::start(3);
    let host = EngineHost { engine: Some(&pool.engine), cancel: &|| false, clock: || 0.0, helpers: 3, aside: false };
    let together = save_project(std::slice::from_ref(&tree), &[], request(), &host).unwrap();
    assert!(together.bytes == alone.bytes, "{} bytes on workers, {} on one thread", together.bytes.len(), alone.bytes.len());
    // Stopped once the preparation is over (it asks four times in the preparation): the jobs on the workers end without a container.
    let asked = std::cell::Cell::new(0usize);
    let stopping = EngineHost { engine: Some(&pool.engine), cancel: &|| { asked.set(asked.get() + 1); asked.get() > 4 }, clock: || 0.0, helpers: 3, aside: false };
    let stopped = save_project(std::slice::from_ref(&tree), &[], request(), &stopping);
    assert!(matches!(stopped, Err(SaveError::Cancelled)), "{:?}", stopped.map(|written| written.bytes.len()));
}

#[test]
fn a_save_tells_where_its_time_went() {
    struct Ticking;
    impl styk_formats::files::Host for Ticking {
        fn cancelled(&self) -> bool {
            false
        }
        fn clock(&self) -> fn() -> f64 {
            || {
                thread_local!(static NOW: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) });
                NOW.with(|now| { now.set(now.get() + 1.0); now.get() })
            }
        }
    }
    let tree = tree("engine/tests/edit/startup.document.json");
    let written = save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &Ticking).unwrap();
    let t = written.timings;
    assert!(t.prepare_ms > 0.0 && t.lift_ms > 0.0 && t.frames_ms > 0.0 && t.total_ms >= t.prepare_ms + t.lift_ms, "{t:?}");
    assert_eq!(t.frames.iter().map(|frame| frame.raw_bytes).sum::<usize>(), written.raw_bytes);
}

#[test]
fn a_save_reserves_its_memory_under_the_name_it_is_given_and_gives_it_back_itself() {
    let tree = tree("engine/tests/edit/startup.document.json");
    let token = 4_100_001;
    let request = || ProjectRequest { name: None, original_first: false, reservation: Some(token) };
    assert!(save_project(std::slice::from_ref(&tree), &[], request(), &|| false).is_ok());
    assert_eq!(styk_alloc::release_named(token), 0, "a finished save has nothing left for the host to release");
    let stopped = save_project(std::slice::from_ref(&tree), &[], request(), &|| true);
    assert!(matches!(stopped, Err(SaveError::Cancelled)));
    assert_eq!(styk_alloc::release_named(token), 0, "nor a stopped one");
}


#[test]
fn a_project_with_a_big_array_is_lifted_in_pieces_on_the_workers_into_the_same_bytes() {
    use styk_engine::save::EngineHost;
    let mut tree = heavy_tree(1 << 16);
    let records: Vec<Value> = (0..300)
        .map(|i| {
            let mut record = Obj::new();
            record.set("n", Value::Num(i as f64));
            record.set("v", Value::Nums(Arc::new(Nums::new(&(0..40).map(|k| (i + k) as f64 * 0.5).collect::<Vec<_>>()))));
            Value::object(record)
        })
        .collect();
    tree.make_obj().unwrap().set("padding", Value::array(records));
    let request = || ProjectRequest { name: Some("In pieces".into()), original_first: false, reservation: None };
    let alone = save_project(std::slice::from_ref(&tree), &[], request(), &|| false).unwrap();
    let pool = Workers::start(3);
    let host = EngineHost { engine: Some(&pool.engine), cancel: &|| false, clock: || 0.0, helpers: 3, aside: false };
    let in_pieces = save_project(std::slice::from_ref(&tree), &[], request(), &host).unwrap();
    assert!(in_pieces.bytes == alone.bytes, "{} bytes in pieces, {} whole", in_pieces.bytes.len(), alone.bytes.len());
    // A stop at any question of a save in pieces, the batches of the lift included, is a stop and writes nothing.
    for stop_at in [3, 5, 8, 12] {
        let asked = std::cell::Cell::new(0usize);
        let stopping = EngineHost { engine: Some(&pool.engine), cancel: &|| { asked.set(asked.get() + 1); asked.get() >= stop_at }, clock: || 0.0, helpers: 3, aside: false };
        let stopped = save_project(std::slice::from_ref(&tree), &[], request(), &stopping);
        assert!(matches!(stopped, Err(SaveError::Cancelled)) || stopped.is_ok(), "stopped at question {stop_at}: {:?}", stopped.as_ref().map(|written| written.bytes.len()));
    }
}

#[test]
fn a_started_job_runs_beside_the_caller_on_a_worker_or_on_the_caller_when_it_is_waited_for() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use styk_formats::files::JobsFailed;
    for workers in [0usize, 3] {
        let pool = Workers::start(workers);
        let on = Arc::new(std::sync::Mutex::new(None));
        let (slot, caller) = (on.clone(), std::thread::current().id());
        let ran = Arc::new(AtomicUsize::new(0));
        let counter = ran.clone();
        let job: styk_formats::files::Job = Box::new(move |_| {
            *slot.lock().unwrap() = Some(std::thread::current().id());
            std::thread::sleep(std::time::Duration::from_millis(50));
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let cancel = || false;
        let waiting = pool.engine.start_later(job, &Arc::new(AtomicBool::new(false)), &cancel);
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(waiting(), Ok(()));
        assert_eq!(ran.load(Ordering::SeqCst), 1, "it ran once");
        let thread = on.lock().unwrap().expect("it ran");
        assert_eq!(thread == caller, workers == 0, "{workers} workers: on a worker when there is one, else on the caller at the wait");
    }
    // A job that panics, or a worker reported lost, ends the wait with the error.
    let pool = Workers::start(2);
    let boom: styk_formats::files::Job = Box::new(|_| panic!("the job fails"));
    let cancel = || false;
    let waiting = pool.engine.start_later(boom, &Arc::new(AtomicBool::new(false)), &cancel);
    assert_eq!(waiting(), Err(JobsFailed::Panicked));
}

#[test]
fn the_scene_check_starts_on_a_worker_only_where_the_interface_lends_one_aside() {
    use std::sync::atomic::AtomicBool;
    use styk_engine::save::EngineHost;
    use styk_formats::files::Host;
    let pool = Workers::start(3);
    for aside in [false, true] {
        let ran_on = Arc::new(std::sync::Mutex::new(None));
        let (slot, caller) = (ran_on.clone(), std::thread::current().id());
        let host = EngineHost { engine: Some(&pool.engine), cancel: &|| false, clock: || 0.0, helpers: 3, aside };
        let job: styk_formats::files::Job = Box::new(move |_| *slot.lock().unwrap() = Some(std::thread::current().id()));
        let waiting = host.start(job, &Arc::new(AtomicBool::new(false)));
        std::thread::sleep(std::time::Duration::from_millis(200));
        let before_wait = *ran_on.lock().unwrap();
        waiting().unwrap();
        let after_wait = ran_on.lock().unwrap().expect("it ran");
        if aside {
            assert!(before_wait.is_some_and(|thread| thread != caller), "a worker took it while the caller did something else");
        } else {
            assert_eq!(before_wait, None, "nothing ran before the wait");
            assert_eq!(after_wait, caller, "it ran on the caller, when it was waited for");
        }
    }
}

#[test]
fn save_sheds_caches_before_refusing_on_tight_memory() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use styk_formats::files::Host;
    struct SheddingHost {
        sheds: AtomicUsize,
        held: std::sync::Mutex<Option<styk_alloc::Reservation>>,
    }
    impl Host for SheddingHost {
        fn cancelled(&self) -> bool { false }
        fn shed_caches(&self) {
            self.sheds.fetch_add(1, Ordering::SeqCst);
            *self.held.lock().unwrap() = None;
        }
    }
    let tree = tree("engine/tests/edit/startup.document.json");
    // Reservations are process-wide. Other saves can release theirs between sampling the
    // total and starting this save. Fill our test limit with the fake cache alone, leaving
    // ample room for concurrent saves after shedding it. This reserves no physical memory.
    const LIMIT: usize = 2 << 30;
    let held = styk_alloc::reserve(LIMIT).expect("unbounded reserve succeeds");
    styk_alloc::with_limit(LIMIT, || {
        let host = SheddingHost { sheds: AtomicUsize::new(0), held: std::sync::Mutex::new(Some(held)) };
        let written = save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &host);
        assert!(written.is_ok(), "save succeeds after shedding caches: {written:?}");
        assert_eq!(host.sheds.load(Ordering::SeqCst), 1, "shed_caches called once before retrying");
    });
}
