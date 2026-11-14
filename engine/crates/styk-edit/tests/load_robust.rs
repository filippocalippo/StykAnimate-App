//! A damaged document is refused, never a panic: the load runs inside WebAssembly, where a panic aborts the
//! page. Every value of some real documents is replaced in turn by values of the wrong kind, and each
//! result is loaded. Documents with box figures and with a block layer are also converted into the engine's typed views,
//! damaged (as the tools open a file) and as the editor's load left them, and evaluated as the editor's load left them: a box
//! or block record that does not make sense is refused or left out, never a panic.
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use styk_doc::{Value, json};
use styk_edit::load::prepare_for_editor;

use crate::damage;
use damage::{paths, read, replace, wrong_values};

fn run(name: &str, document: &Value, stride: usize) {
    run_with(name, document, stride, false);
}

/// [`run`], and with `typed` each damaged copy converted into typed views, and each copy the load accepted converted and
/// evaluated as well.
fn run_with(name: &str, document: &Value, stride: usize, typed: bool) {
    let mut all = Vec::new();
    paths(document, &mut Vec::new(), &mut all);
    let mut loaded = 0usize;
    let mut refused = 0usize;
    for at in all.iter().skip(1).step_by(stride) {
        let wrong = wrong_values().into_iter().map(Some).chain(std::iter::once(None));
        for with in wrong {
            let Some(damaged) = replace(document, at, with.clone()) else { continue };
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                if typed {
                    let _ = styk_eval::from_value(&damaged, "damaged");
                }
                match prepare_for_editor(damaged, true) {
                    Ok(prepared) => {
                        if typed {
                            evaluate(&prepared.report);
                        }
                        true
                    }
                    Err(_) => false,
                }
            }));
            match outcome {
                Ok(true) => loaded += 1,
                Ok(false) => refused += 1,
                Err(_) => panic!("{name}: loading panicked with {} at {at:?}", with.as_ref().map_or("the value removed".into(), json::to_string)),
            }
        }
    }
    eprintln!("{name}: {} values, {refused} refused, {loaded} loaded", all.len());
    assert!(refused > 0, "{name}: no damaged copy was refused ({loaded} loaded)");
}

/// The typed views of `document` and its frames between and at its keys.
fn evaluate(document: &Value) {
    if let Ok(doc) = styk_eval::from_value(document, "damaged") {
        let prepared = styk_eval::prepare(doc);
        for tick in [0.0, 5.0, 10.0] {
            let _ = prepared.evaluate(tick);
        }
    }
}

#[path = "../../styk-eval/tests/support/boxes.rs"]
mod box_document;

#[test]
fn a_damaged_document_with_box_figures_is_refused_or_its_boxes_left_out_never_a_panic() {
    run_with("boxes", &box_document::tree(box_document::BLANK_PNG), 1, true);
}

#[path = "../../styk-eval/tests/support/blocks.rs"]
mod block_document;

#[test]
fn a_damaged_document_with_a_block_layer_is_refused_or_its_blocks_left_out_never_a_panic() {
    // Every value of the layer's record, the palette, the worlds (the first four cells of each chunk), the carriers and their keys.
    run_with("blocks", &block_document::tree(), 1, true);
}

#[test]
fn a_damaged_startup_document_is_refused_not_a_panic() {
    run("startup", &read("engine/tests/edit/startup.document.json"), 1);
}

#[test]
fn a_damaged_document_with_effects_movieclips_and_animation_is_refused_not_a_panic() {
    let names = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/edit")).unwrap().filter_map(|entry| entry.ok()).map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".document.json")).collect::<Vec<_>>();
    let mut names = names;
    names.sort();
    // Every few documents, each at a coarse grain: the whole set would take minutes.
    for name in names.iter().step_by(23) {
        run(name, &read(&format!("engine/tests/edit/{name}")), 17);
    }
}
