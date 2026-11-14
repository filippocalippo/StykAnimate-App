//! Add selection's export (`Engine::export_library_asset`): a figure of the published document as a Library asset.
mod support;

use std::sync::Arc;

use styk_doc::Value;
use styk_edit::export::FigureRequest;
use styk_engine::document::OpenSource;
use styk_engine::document_export::DocumentExportError;
use styk_engine::thumbnails::library::LibraryPreview;
use styk_engine::{Budgets, Engine};
use support::*;

#[test]
fn a_selected_figure_exports_as_a_figure_file_the_library_preview_opens_and_a_stale_or_cancelled_export_refuses() {
    let file = padded_with_noise(0);
    let engine = Engine::new(clock, Budgets::for_device(None));
    let mut opened = engine.open_document(OpenSource::File { bytes: &file, name: "Padded.piv" }, APP, &|| false).unwrap();
    opened.attach_source(Arc::from(&file[..])).unwrap();
    engine.activate(&opened.typed, &opened.tree, 1).unwrap();
    let session = opened.start_session(STATE).unwrap();
    let frame = session.report().get("keyframes").and_then(|frames| frames.item(0)).expect("a first frame");
    let object = frame.get("objects").and_then(|objects| objects.item(0)).expect("a figure on the first frame");
    let uid = object.get("unique_id").and_then(Value::as_f64).expect("its identity");
    engine.publish_tree(opened.lineage(), session.report().clone(), session.revision()).unwrap().expect("nothing reads the document");
    let figure = FigureRequest { figure_uids: vec![uid], tick: 0.0, ..Default::default() };
    let asset = engine.export_library_asset(session.revision(), &figure, &|| false).unwrap();
    assert!(!asset.movieclip && !asset.set, "one figure: a .stkz figure");
    assert!(!asset.name.is_empty(), "named after the figure");
    let preview = LibraryPreview::open(&asset.bytes, "stkz").expect("the Library's preview opens what it saves");
    assert!(preview.doc().keyframes.first().is_some_and(|frame| frame.objects.len() == 1));
    assert!(matches!(engine.export_library_asset(session.revision() + 1, &figure, &|| false), Err(DocumentExportError::Stale)), "another revision is refused");
    assert!(matches!(engine.export_library_asset(session.revision(), &figure, &|| true), Err(DocumentExportError::Cancelled)));
}
