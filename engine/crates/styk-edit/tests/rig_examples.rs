//! Every rig example built in Rust and compared with the document the JavaScript builders made for it, byte for byte.
//!
//! The fixtures under `tests/fixtures/rig-examples/` were recorded once, from `main` at commit 6c05f59d (Node v24.11.0),
//! by a script kept outside the repository: it called `rigExampleDocument(id)` of `src/rig-examples.mjs` for each of the
//! sixteen gallery examples and the six constraint rigs, and wrote the document as `JSON.stringify` printed it
//! (`documents/<id>.json`) and the gallery's list (`cases.json`). None of the documents holds a -0, a NaN or an
//! infinity, which JSON could not show; the solids' `description` was `undefined` and is absent. From then on the
//! recordings are frozen: when an example changes on purpose, change this test's expectations, not the recording.

use std::path::{Path, PathBuf};

use styk_doc::Value;
use styk_edit::rig_examples;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rig-examples")
}

fn cases() -> Value {
    styk_doc::json::parse(&std::fs::read(fixtures().join("cases.json")).unwrap()).unwrap()
}

#[test]
fn every_example_builds_the_recorded_document_byte_for_byte() {
    let cases = cases();
    let ids: Vec<String> = cases
        .get("documents")
        .and_then(Value::elements)
        .unwrap()
        .iter()
        .map(|case| case.get("id").unwrap().as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        ids.len(),
        22,
        "sixteen gallery examples and six constraint rigs"
    );
    let mut different = Vec::new();
    for id in &ids {
        let expected =
            std::fs::read_to_string(fixtures().join("documents").join(format!("{id}.json")))
                .unwrap();
        let built = rig_examples::document_json(id).unwrap_or_else(|| panic!("{id} is an example"));
        if built != expected {
            let at = built
                .bytes()
                .zip(expected.bytes())
                .position(|(a, b)| a != b)
                .unwrap_or(built.len().min(expected.len()));
            let from = at.saturating_sub(120);
            different.push(format!(
                "{id}: first difference at byte {at}\n  built:    …{}\n  recorded: …{}",
                &built[from..(at + 80).min(built.len())],
                &expected[from..(at + 80).min(expected.len())]
            ));
        }
    }
    assert!(different.is_empty(), "{}", different.join("\n"));
}

#[test]
fn the_gallery_lists_the_sixteen_examples_in_order() {
    let cases = cases();
    let recorded = cases.get("gallery").and_then(Value::elements).unwrap();
    let gallery: Vec<rig_examples::Example> = rig_examples::gallery().collect();
    assert_eq!(gallery.len(), recorded.len());
    for (example, case) in gallery.iter().zip(recorded.iter()) {
        assert_eq!(example.id, case.get("id").unwrap().as_str().unwrap());
        assert_eq!(example.name, case.get("name").unwrap().as_str().unwrap());
        assert_eq!(
            example.description,
            case.get("description").and_then(Value::as_str)
        );
        assert_eq!(
            example.control as f64,
            case.get("control").unwrap().as_f64().unwrap()
        );
    }
}

#[test]
fn an_unknown_id_builds_nothing() {
    assert!(rig_examples::document("no-such-example").is_none());
    assert!(rig_examples::document("").is_none());
    // The constraint rigs are built but not listed.
    assert!(rig_examples::document("sliding-carriage").is_some());
    assert!(rig_examples::gallery().all(|example| example.id != "sliding-carriage"));
}

#[test]
fn each_call_builds_a_new_document() {
    let (a, b) = (
        rig_examples::document("folding-fan").unwrap(),
        rig_examples::document("folding-fan").unwrap(),
    );
    assert!(styk_doc::json::same_text(&a, &b));
    assert!(!a.same_node(&b));
}
