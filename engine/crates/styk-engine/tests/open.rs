//! Documents entering the engine: opened from JSON text and from a file, normalized as the editor's load
//! does, published, edited by a session whose changes the published document follows, and refused with the
//! message the interface shows.
use styk_doc::{Value, json};
use styk_engine::document::{OpenOptions, OpenSource};
use styk_engine::{Budgets, Engine};

fn clock() -> f64 {
    0.0
}

fn engine() -> Engine {
    Engine::new(clock, Budgets::for_device(None))
}

fn repo(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").join(path)
}

const APP: OpenOptions = OpenOptions { layer_timeline: true };
const STATE: &str = r#"{"propertyChannels":true,"layerTimeline":true,"tick":0,"frameIndex":0,"layerRevision":1,"nextFrameIdentity":2,"nextUid":2}"#;

#[test]
fn a_json_document_opens_normalized_and_is_published() {
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap();
    assert_eq!(opened.kind, "json");
    assert_eq!(opened.indexes.next_uid, 2.0);
    assert!(opened.tree.path(&["_styk", "layerSheet"]).is_some());
    assert!(engine.generation().is_none(), "opening publishes nothing");
    let id = engine.activate(&opened.typed, &opened.tree, 7).unwrap().generation;
    let generation = engine.generation().expect("the document is published");
    assert_eq!((generation.id, generation.revision), (id, 7));
    assert_eq!(generation.prepared.doc.keyframes.len(), 1);
}

#[test]
fn a_file_opens_like_the_document_it_holds() {
    let engine = engine();
    let folder = repo("engine/tests/containers");
    let mut opened_any = false;
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".styk") {
            continue;
        }
        let bytes = std::fs::read(entry.path()).unwrap();
        // A file may be refused (a figure file is no project); one that opens must publish.
        if let Ok(opened) = engine.open_document(OpenSource::File { bytes: &bytes, name: &name }, APP, &|| false) {
            opened_any = true;
            assert_eq!(opened.kind, "styk", "{name}");
            engine.activate(&opened.typed, &opened.tree, 1).unwrap();
            assert!(engine.generation().unwrap().prepared.doc.keyframes.len() >= 1, "{name}");
        }
    }
    assert!(opened_any, "the container fixtures hold a project");
}

#[test]
fn the_published_document_follows_the_session() {
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    let before = engine.generation().unwrap();
    let mut session = opened.start_session(STATE).unwrap();
    let answer = json::parse(session.call("setFPS", "[30]", "null").as_bytes()).unwrap();
    assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{answer}");
    let committed = engine.publish_tree(opened.lineage(), session.report().clone(), session.revision()).unwrap().expect("nothing reads the document");
    let after = engine.generation().unwrap();
    assert_eq!(after.id, committed.generation);
    assert_ne!(after.id, before.id);
    assert_eq!(after.lineage, before.lineage, "an edit stays in the document's lineage");
    assert_eq!(after.prepared.doc.fps, 30.0);
    assert_eq!(before.prepared.doc.fps, 24.0);
    assert_eq!(committed.converted.keyframes, 0, "no keyframe was converted again");
    assert_eq!(engine.stored().unwrap().1.get("fps").and_then(Value::as_f64), Some(30.0));
}

#[test]
fn a_document_that_cannot_open_says_why() {
    let engine = engine();
    let refused = |source: OpenSource| engine.open_document(source, APP, &|| false).err().expect("refused");
    let broken = refused(OpenSource::Json { bytes: b"{not json", name: "x" });
    assert_eq!(broken.key.as_deref(), Some("errors.importWorker.unreadableProject"));
    let mut document = json::parse(&std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap()).unwrap();
    document.make_obj().unwrap().set("figure_types", Value::str("not a table"));
    let bytes = json::to_string(&document).into_bytes();
    let damaged = refused(OpenSource::Json { bytes: &bytes, name: "x" });
    assert!(damaged.key.is_some(), "a damaged project is refused with a message key: {damaged:?}");
    assert!(damaged.to_json().contains("\"messageKey\""));
    let unsupported = refused(OpenSource::File { bytes: b"abc", name: "notes.txt" });
    assert!(unsupported.message.contains("Choose a"), "{}", unsupported.message);
    let piv = refused(OpenSource::File { bytes: b"definitely not a pivot file", name: "x.piv" });
    assert_eq!(piv.code.as_deref(), Some("invalid_project"));
    assert_eq!(piv.status, Some(422));
    let cancelled = engine.open_document(OpenSource::Json { bytes: &json::to_string(&document).into_bytes(), name: "x" }, APP, &|| true).err().expect("cancelled");
    assert_eq!(cancelled.code.as_deref(), Some("cancelled"));
}

#[test]
fn the_document_is_converted_once_whichever_side_does_it() {
    use std::sync::Arc;
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    let mut session = opened.start_session(STATE).unwrap();
    let shown_at = "{\"tick\":0,\"frameIndex\":0}";
    let call = |session: &mut styk_edit::session::Session, fps: u32| {
        let answer = json::parse(session.call("setFPS", &format!("[{fps}]"), "null").as_bytes()).unwrap();
        assert_eq!(answer.get("status").and_then(Value::as_str), Some("ok"), "{answer}");
    };
    // The session reads the edited document (the frame on show) and so converts it: the engine publishes those views.
    call(&mut session, 30);
    session.show(shown_at, false).unwrap();
    let made = session.views().expect("the session converted the document it reads");
    engine.publish_tree_with(opened.lineage(), session.report().clone(), session.revision(), Some(made.clone())).unwrap().expect("the document is in front");
    assert!(Arc::ptr_eq(&engine.generation().unwrap().prepared, &made), "the engine publishes the views the session made");
    assert_eq!(engine.generation().unwrap().prepared.doc.fps, 30.0);
    // The engine converts it when the session did not, and the session takes its views.
    call(&mut session, 12);
    engine.publish_tree(opened.lineage(), session.report().clone(), session.revision()).unwrap().expect("the document is in front");
    let published = engine.views_of(session.report()).expect("the engine holds the views of what it published");
    assert_eq!(published.doc.fps, 12.0);
    session.adopt_views(session.report(), published.clone());
    assert!(Arc::ptr_eq(&session.views().unwrap(), &published), "the session reads the engine's views");
    // The frame the session shows is then drawn against the engine's document.
    assert!(Arc::ptr_eq(&session.show(shown_at, false).unwrap().prepared, &engine.generation().unwrap().prepared));
}

#[test]
fn a_revision_that_moves_with_the_tree_untouched_is_published_without_converting_anything() {
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    let before = engine.generation().unwrap();
    // `dirty = true` in the editor: a new revision, the same document.
    let committed = engine.publish_tree(opened.lineage(), opened.tree.clone(), 2).unwrap().expect("nothing reads the document");
    let after = engine.generation().unwrap();
    assert_eq!((before.revision, after.revision), (1, 2));
    assert_eq!(committed.converted.keyframes, 0);
    assert!(std::sync::Arc::ptr_eq(&before.prepared, &after.prepared), "the typed views are the same");
    assert_eq!(engine.stored().unwrap().0, 2);
}

#[test]
fn a_draft_is_drawn_with_the_document_until_the_document_is_published_again() {
    use styk_engine::document::Draft;
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let opened = engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 3).unwrap();
    let before = engine.generation().unwrap();
    let held = before.prepared.doc.figures.len();
    // A figure the document does not hold yet, on a layer.
    let mut figure = json::parse(json::to_string(&opened.tree.path(&["figure_types"]).unwrap().item(0).unwrap()).as_bytes()).unwrap();
    figure.make_obj().unwrap().set("figure_type_id", Value::Num(40.0));
    let assignments = json::parse(br#"{"41":"layer-1"}"#).unwrap();
    let draft = Draft { figures: vec![figure], assignments: assignments.as_obj().unwrap().clone() };

    assert!(!engine.draft_held(1));
    let committed = engine.publish_draft(1, &draft).unwrap().expect("a document is open");
    let drawn = engine.generation().unwrap();
    assert_eq!(drawn.id, committed.generation);
    assert!(drawn.id > before.id);
    assert_eq!((drawn.revision, drawn.prepared.doc.figures.len()), (3, held + 1), "the draft's figure is drawn, at the editor's revision");
    assert!(engine.draft_held(1) && !engine.draft_held(2));
    // What an edit session or a planner reads never includes it.
    let (revision, tree) = engine.stored().unwrap();
    assert_eq!((revision, tree.path(&["figure_types"]).unwrap().array_len()), (3, Some(held)));
    assert!(tree.path(&["_styk", "layers", "assignments"]).and_then(|assignments| assignments.get("41")).is_none());

    // The same draft again, under a new token, replaces the one in front instead of stacking on it.
    engine.publish_draft(2, &draft).unwrap();
    assert_eq!(engine.generation().unwrap().prepared.doc.figures.len(), held + 1);
    assert!(engine.draft_held(2) && !engine.draft_held(1));

    // Taking it out draws the document again; nothing is held after.
    let cleared = engine.clear_draft().expect("a draft was held");
    let after = engine.generation().unwrap();
    assert_eq!((after.id, after.revision, after.prepared.doc.figures.len()), (cleared.generation, 3, held));
    assert!(std::sync::Arc::ptr_eq(&after.prepared, &before.prepared), "the document's own views are drawn again");
    assert!(!engine.draft_held(2));
    assert!(engine.clear_draft().is_none(), "nothing to take out");

    // A publication of the document takes a draft out too.
    engine.publish_draft(3, &draft).unwrap();
    engine.publish_tree(opened.lineage(), opened.tree.clone(), 4).unwrap().expect("the document is in front");
    assert!(!engine.draft_held(3));
    assert_eq!(engine.generation().unwrap().prepared.doc.figures.len(), held);
}

#[test]
fn an_open_the_memory_cannot_hold_is_refused_with_the_message_the_interface_shows() {
    let engine = engine();
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    // The engine's memory is 96 MiB here, less its reserve: no open (which reserves at least 96 MiB) fits.
    let refused = styk_alloc::with_limit(96 << 20, || engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false));
    let error = refused.err().expect("the open is refused");
    assert_eq!(error.key.as_deref(), Some("errors.engine.outOfMemory"));
    assert_eq!(error.code.as_deref(), Some("out_of_memory"));
    let json = json::parse(error.to_json().as_bytes()).unwrap();
    assert_eq!(json.get("messageKey").and_then(Value::as_str), Some("errors.engine.outOfMemory"));
    assert_eq!(json.get("code").and_then(Value::as_str), Some("out_of_memory"));
    assert!(engine.generation().is_none(), "a refused open changes nothing");
    // The same open, once the memory is there, goes through: the engine is as it was.
    assert!(engine.open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).is_ok());
}

#[test]
fn a_large_file_asks_for_more_memory_than_a_small_one() {
    use styk_engine::document::{OPEN_BYTES_PER_BYTE, open_estimate};
    assert_eq!(open_estimate(0), open_estimate(1000), "a small file still takes the least an open takes");
    assert!(open_estimate(1000) >= 96 << 20);
    assert_eq!(open_estimate(40 << 20), (40 << 20) * OPEN_BYTES_PER_BYTE, "a 40 MiB file");
    assert_eq!(open_estimate(usize::MAX), usize::MAX, "no overflow");
}

#[test]
fn the_interface_asks_before_it_copies_a_file_in() {
    use styk_engine::document::admit_open;
    assert!(admit_open(1 << 20).is_ok());
    let refused = styk_alloc::with_limit(64 << 20, || admit_open(1 << 20)).unwrap_err();
    assert_eq!(refused.key.as_deref(), Some("errors.engine.outOfMemory"));
    // A file that is larger than the address space the module could ever have is refused without a block being made.
    assert_eq!(admit_open(usize::MAX / 2).unwrap_err().code.as_deref(), Some("out_of_memory"));
    // Keeping the Pivot original with the document takes the file in once more.
    assert!(styk_engine::document::admit_copy(1 << 20).is_ok());
    assert!(styk_alloc::with_limit(64 << 20, || styk_engine::document::admit_copy(61 << 20)).is_err());
}

#[test]
fn a_file_the_open_owns_opens_to_the_same_document() {
    let engine = engine();
    let folder = repo("engine/crates/styk-piv/tests/fixtures");
    let mut compared = 0;
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".piv") {
            continue;
        }
        let bytes = std::fs::read(entry.path()).unwrap();
        let by_reference = engine.open_document(OpenSource::File { bytes: &bytes, name: &name }, APP, &|| false);
        let by_owner = engine.open_document(OpenSource::Owned { bytes: bytes.clone(), name: &name }, APP, &|| false);
        match (by_reference, by_owner) {
            (Ok(a), Ok(b)) => {
                let (x, y) = (json::to_string(&a.tree), json::to_string(&b.tree));
                if x != y {
                    let at = x.bytes().zip(y.bytes()).position(|(p, q)| p != q).unwrap_or(x.len().min(y.len()));
                    let around = |text: &str| text.chars().skip(at.saturating_sub(80)).take(200).collect::<String>();
                    panic!("{name}: the trees differ at byte {at}
 by reference: {}
 by owner:     {}", around(&x), around(&y));
                }
                assert_eq!((a.kind, a.version, &a.name), (b.kind, b.version, &b.name), "{name}");
            }
            (Err(a), Err(b)) => assert_eq!(a.to_json(), b.to_json(), "{name}"),
            (a, b) => panic!("{name}: by reference {}, by owner {}", a.is_ok(), b.is_ok()),
        }
        compared += 1;
    }
    assert!(compared >= 5, "{compared} Pivot fixtures compared");
}

#[test]
fn the_frame_cache_is_a_sixteenth_of_the_memory_however_much_the_device_has() {
    styk_alloc::with_limit(2 << 30, || {
        let budgets = Budgets::for_device(Some(8.0));
        assert_eq!(budgets.frame_cache_bytes, 120 << 20, "an 8 GiB device gets 120 MiB of a 2 GiB memory, not 240");
        assert_eq!(Budgets::for_device(Some(2.0)).frame_cache_bytes, 48 << 20, "a small device keeps its smaller cache");
    });
}

/// How an open ended, for the tests of stopping one: the document's name, or the code of the refusal.
fn ended(result: Result<styk_engine::document::OpenedDocument, styk_engine::document::OpenError>) -> Result<String, Option<String>> {
    result.map(|opened| opened.name).map_err(|error| error.code)
}

#[test]
fn an_open_is_stopped_between_its_steps_not_only_before_the_first() {
    let engine = engine();
    for (name, bytes) in [
        ("startup", std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap()),
        ("project", std::fs::read(repo("engine/tests/containers/project-arrays.styk")).unwrap()),
    ] {
        let source = |bytes: &'static [u8]| if name == "project" { OpenSource::File { bytes, name: "project.styk" } } else { OpenSource::Json { bytes, name: "Untitled" } };
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        // How often the open asks whether to stop.
        let asked = std::cell::Cell::new(0usize);
        let counting = || {
            asked.set(asked.get() + 1);
            false
        };
        let finished = ended(engine.open_document(source(bytes), APP, &counting)).unwrap();
        let polls = asked.get();
        assert!(polls >= 4, "{name}: the open asked {polls} times; it asks before it prepares, after, after the views and at the end");
        // Stopped at each of those questions, it ends stopped, never as an open that finished.
        for stop_at in 1..=polls {
            let asked = std::cell::Cell::new(0usize);
            let stopping = || {
                asked.set(asked.get() + 1);
                asked.get() >= stop_at
            };
            assert_eq!(ended(engine.open_document(source(bytes), APP, &stopping)), Err(Some("cancelled".to_string())), "{name}: stopped at question {stop_at} of {polls}");
        }
        assert!(!finished.is_empty(), "{name}: an open that is not stopped finishes");
        // With helpers and without, the same.
        for helpers in [0, 3] {
            let asked = std::cell::Cell::new(0usize);
            let stopping = || {
                asked.set(asked.get() + 1);
                asked.get() >= polls
            };
            assert_eq!(ended(engine.open_document_with(source(bytes), APP, &stopping, helpers)), Err(Some("cancelled".to_string())), "{name}: {helpers} helpers");
        }
    }
}

// with_limit is thread-local, but admission subtracts process-wide reservations. A padded
// Pivot fixture can reserve 320 MiB while the project fixture tests its entire 300 MiB
// budget. Keep these two large opens apart without relaxing either test's limit.
static LARGE_OPEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A project container with `payload` incompressible bytes in one picture, as the app saves it.
fn project_with_a_picture(payload: usize) -> Vec<u8> {
    use styk_engine::save::{ProjectRequest, save_project};
    let text = std::fs::read(repo("engine/tests/edit/startup.document.json")).unwrap();
    let mut tree = engine().open_document(OpenSource::Json { bytes: &text, name: "Untitled" }, APP, &|| false).unwrap().tree;
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let bytes: Vec<u8> = (0..payload)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect();
    tree.make_obj().unwrap().set("data_base64", Value::Blob(std::sync::Arc::new(styk_doc::Blob { prefix: "".into(), bytes: bytes.into() })));
    save_project(std::slice::from_ref(&tree), &[], ProjectRequest { name: None, original_first: false, reservation: None }, &|| false).unwrap().bytes
}

#[test]
fn a_project_is_admitted_by_the_size_of_its_parts_and_not_by_the_size_of_its_file() {
    use styk_engine::document::open_estimate;
    // 40 MB, nearly all of it one picture: by its size alone it asks for 16 times that, by its parts about twice that.
    let _guard = LARGE_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let file = project_with_a_picture(40 << 20);
    assert!(open_estimate(file.len()) > 600 << 20);
    let engine = engine();
    let opened = styk_alloc::with_limit(300 << 20, || engine.open_document(OpenSource::File { bytes: &file, name: "Project.styk" }, APP, &|| false));
    assert!(opened.is_ok(), "{:?}", opened.err().map(|error| error.message));
    // The same bytes under another name are a file of unknown layout, asked for by their size.
    let refused = styk_alloc::with_limit(300 << 20, || engine.open_document(OpenSource::File { bytes: &file, name: "Project.bin" }, APP, &|| false));
    assert_eq!(refused.err().and_then(|error| error.code), Some("out_of_memory".to_string()));
}

/// A Pivot file of the fixtures with `padding` bytes of noise after its project, stored as they are: the file is as large as what it
/// inflates to, as a project of pictures kept as they were is.
fn pivot_file_padded_with_noise(padding: usize) -> Vec<u8> {
    let original = std::fs::read(repo("engine/crates/styk-piv/tests/fixtures/modern-identities.piv")).unwrap();
    let mut payload = miniz_oxide::inflate::decompress_to_vec_zlib(&original).unwrap();
    let mut state = 0x2545_f491_4f6c_dd1du64;
    payload.extend((0..padding).map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 24) as u8
    }));
    miniz_oxide::deflate::compress_to_vec_zlib(&payload, 0)
}

#[test]
fn a_pivot_file_the_size_estimate_refuses_is_asked_what_it_inflates_to() {
    let engine = engine();
    // 40 MiB of file: by its size an open reserves 640 MiB, by what it inflates to a half of that.
    let _guard = LARGE_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let fits = pivot_file_padded_with_noise(40 << 20);
    assert!(styk_engine::document::open_estimate(fits.len()) > 600 << 20);
    let opened = styk_alloc::with_limit(500 << 20, || engine.open_document(OpenSource::File { bytes: &fits, name: "Padded.piv" }, APP, &|| false));
    assert!(opened.is_ok(), "{:?}", opened.err().map(|error| error.message));
    // 70 MiB does not fit by either measure, and says so as it always has.
    let too_large = pivot_file_padded_with_noise(70 << 20);
    let refused = styk_alloc::with_limit(500 << 20, || engine.open_document(OpenSource::File { bytes: &too_large, name: "Padded.piv" }, APP, &|| false));
    let error = refused.err().expect("the open is refused");
    assert_eq!((error.code.as_deref(), error.key.as_deref()), (Some("out_of_memory"), Some("errors.engine.outOfMemory")));
    // A cancelled open says that, not that the memory is short.
    let cancelled = styk_alloc::with_limit(500 << 20, || engine.open_document(OpenSource::File { bytes: &fits, name: "Padded.piv" }, APP, &|| true));
    assert!(cancelled.is_err());
    assert!(engine.generation().is_none(), "a refused open changes nothing");
}
