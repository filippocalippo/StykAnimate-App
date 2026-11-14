//! Drawing cels in a Pivot export: Pivot files cannot carry tile blobs, so the engine writes each cel as a picture of its
//! artwork (`styk_edit::export::drawings`), on both routes an export takes: the codec's request (the desktop and browser
//! app) and the file written from the tree (the application core).
mod support;

use styk_doc::{Value, json};
use styk_engine::document::OpenSource;
use styk_engine::document_export::Output;
use styk_engine::{Budgets, Engine};
use support::*;

/// A recorded document with one drawing cel of 2248 × 382 pixels (`styk-export`'s policy fixture), opened as the app opens it.
fn drawn() -> (Engine, u64) {
    let file = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../styk-export/tests/fixtures/policy/plain-drawing.json")).unwrap();
    let engine = Engine::new(clock, Budgets::for_device(None));
    let opened = engine.open_document(OpenSource::File { bytes: &file, name: "Drawn.json" }, APP, &|| false).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    (engine, 1)
}

#[test]
fn both_routes_write_a_drawing_cel_as_the_same_picture_and_leave_nothing_to_flatten() {
    let (engine, revision) = drawn();
    let made = engine.export_document(revision, &request(), &Output::CodecRequest { format: "piv".into() }, &|| false).unwrap();
    assert!(!made.drawings, "the request holds no cel for the interface to flatten");
    let length = u32::from_le_bytes(made.bytes[..4].try_into().unwrap()) as usize;
    let body = json::parse(&made.bytes[4..4 + length]).unwrap();
    let figures = body.path(&["document", "figure_types"]).and_then(Value::elements).unwrap();
    let cel = figures.iter().find(|figure| figure.get("name").and_then(Value::as_str) == Some("Drawing")).unwrap();
    assert!(cel.path(&["_styk", "drawing"]).is_none(), "an ordinary sprite");
    let asset = cel.get("image_assets").and_then(|assets| assets.item(0)).unwrap();
    assert!(asset.get("styk_tiles").is_none());
    let png = asset.get("data_url").and_then(Value::payload_bytes).unwrap();
    let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    assert_eq!((&png[12..16], size(16), size(20)), (&b"IHDR"[..], 2248, 382), "a PNG of the cel's bounds at its own resolution");
    let (service, tree) = both_routes(&engine, revision);
    assert_eq!(service.unwrap(), tree.unwrap(), "the codec's request and the tree write the same file");
}
