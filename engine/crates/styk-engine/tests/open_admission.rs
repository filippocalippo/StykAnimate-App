//! Opens that must fit under a memory limit. The limit a test sets is its own thread's (`styk_alloc::with_limit`), but the
//! headroom an open is admitted against is that limit less every reservation of the process (`styk_alloc::headroom`), so an open
//! running beside them in the same process (`open.rs` has a dozen) leaves these too little room by chance. They run in a process of
//! their own, one at a time (`ALONE`), so the headroom each sees is exactly its limit's.
use styk_doc::Value;
use styk_engine::document::{OpenOptions, OpenSource};
use styk_engine::{Budgets, Engine};

/// Held by each test for its whole run: an open reserves memory until it ends.
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    let _alone = ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    use styk_engine::document::open_estimate;
    // 40 MB, nearly all of it one picture: by its size alone it asks for 16 times that, by its parts about twice that.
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
    let _alone = ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let engine = engine();
    // 40 MiB of file: by its size an open reserves 640 MiB, by what it inflates to a half of that.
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
