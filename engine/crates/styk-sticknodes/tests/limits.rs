//! A hostile file cannot make the importer allocate what the file claims: every count, size and expansion is checked
//! against the JavaScript's limits before memory is spent on it. This binary counts every allocation (its own global
//! allocator) and measures the most memory an import held beyond its input. Which refusal each of these files gets is
//! `fixtures.rs`'s business; this states what they cost.

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use styk_sticknodes::{Imported, Options, PlaceholderText, Refusal};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = CURRENT.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
        PEAK.fetch_max(now, Ordering::SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let now = CURRENT.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
        PEAK.fetch_max(now, Ordering::SeqCst);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CURRENT.fetch_sub(layout.size(), Ordering::SeqCst);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if size > layout.size() {
            let now = CURRENT.fetch_add(size - layout.size(), Ordering::SeqCst) + size - layout.size();
            PEAK.fetch_max(now, Ordering::SeqCst);
        } else {
            CURRENT.fetch_sub(layout.size() - size, Ordering::SeqCst);
        }
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const MIB: usize = 1024 * 1024;

/// The import's result and the most memory it held at once beyond what was held before it.
fn import(bytes: &[u8], filename: &str) -> (Result<Imported, Refusal>, usize) {
    let before = CURRENT.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let result = styk_sticknodes::import(bytes, filename, Options { entry: None, text: &mut PlaceholderText, cancelled: &|| false, progress: &mut |_, _| {} });
    (result, PEAK.load(Ordering::SeqCst) - before)
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inputs").join(format!("{name}.bin"))).unwrap()
}

fn code(result: &Result<Imported, Refusal>) -> String {
    match result {
        Err(refusal) => refusal.code().unwrap_or(refusal.name()).to_string(),
        Ok(_) => "imported".to_string(),
    }
}

// One test, so that no other test allocates while one is measured.
#[test]
fn hostile_files_are_refused_before_memory_is_spent_on_them() {
    // Counts and sizes far beyond the file: a 2^31 - 1 figure library, a 32768 x 32768 sprite, 100 000 thumbnails of
    // 32768 x 32768, a root with 2^31 - 1 children, more frames than the whole-project limit.
    for (name, filename, refusal) in [
        ("future-project-bad-count", "future.stknds", "COUNT_LIMIT"),
        ("project-sprite-pixel-limit", "pixels.stknds", "PIXEL_LIMIT"),
        ("clip-thumbnail-limit", "thumbs.nodemc", "THUMBNAIL_LIMIT"),
        ("figure-child-count-huge", "huge.nodes", "COUNT_LIMIT"),
        ("project-frame-count-limit", "frames.stknds", "COUNT_LIMIT"),
        ("future-project-bad-reference", "future.stknds", "BAD_ASSET_REFERENCE"),
    ] {
        let bytes = fixture(name);
        let (result, peak) = import(&bytes, filename);
        assert_eq!(code(&result), refusal, "{name}");
        assert!(peak < bytes.len() * 4 + MIB, "{name}: held {peak} bytes for a {}-byte file", bytes.len());
    }
    // Files over the input limits are refused before they are read or copied.
    for (size, filename, refusal) in [(32 * MIB + 1, "big.nodes", "INPUT_LIMIT"), (256 * MIB + 1, "big.stknds", "INPUT_LIMIT"), (32 * MIB + 1, "big.zip", "ZIP_SIZE")] {
        let bytes = vec![0u8; size];
        let (result, peak) = import(&bytes, filename);
        assert_eq!(code(&result), refusal, "{filename}");
        assert!(peak < MIB, "{filename}: held {peak} bytes");
    }
    // A figure that inflates past its 64 MiB budget: no more than the budget and one chunk is ever held.
    let bomb = fixture("figure-gzip-bomb");
    let (result, peak) = import(&bomb, "bomb.nodes");
    assert_eq!(code(&result), "BAD_NODE_ID");
    assert!(peak <= 64 * MIB + 16 * 1024 + bomb.len() + MIB, "a gzip bomb held {peak} bytes");
    // A ZIP entry that inflates past the size its directory declares stops at the declaration.
    let entry = fixture("archive-bad-size");
    let (result, peak) = import(&entry, "size.zip");
    assert_eq!(code(&result), "DECOMPRESSION_FAILED");
    assert!(peak < MIB, "a lying ZIP entry held {peak} bytes");
}
