//! Every Stick Nodes file the JavaScript tests use, decoded in Rust and compared with what the JavaScript importer
//! returned for it, byte for byte.
//!
//! The fixtures under `tests/fixtures/` were recorded once, from `main` at commit 6ae56bdb (Node v24.11.0, whose zlib is
//! Chromium's 1.3.1-470d3a2), by a script kept outside the repository. It ran `importStickNodes` of
//! `src/sticknodes/adapter.mjs` on each input and wrote the input (`inputs/`), the document as `JSON.stringify` printed it
//! (`documents/`), and the kind, file name, archive listing or refusal (`cases.json`). The inputs are those of
//! `tests/sticknodes-import.test.mjs` and `tests/sticknodes-synthetic.json` (with the test's own relabellings, gzip
//! wrappings and damage), plus archives, byte orders, wrappers and hostile files built by the script. From then on the
//! recordings are frozen: when the behaviour changes on purpose, change this test's expectations, not the recording.
//!
//! Text figures are compiled by the app's text compiler, which this crate does not hold ([`styk_sticknodes::TextFigures`]).
//! The recorder answered the font's glyph questions and recorded the answers (`glyphs`); here they are replayed, and each
//! text figure is the one the recording holds. Everything the importer does with them (which characters become `?`,
//! names, ids, placement, sharing) is compared like the rest.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use styk_doc::Value;
use styk_sticknodes::{Imported, Options, Refusal, TextFigures};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The recorded answers of the font and the recorded text figures, by figure type id.
struct RecordedText {
    glyphs: HashMap<u32, bool>,
    figures: HashMap<u32, Value>,
    asked: usize,
}

impl RecordedText {
    fn new(case: &Value, expected: Option<&Value>) -> RecordedText {
        let mut glyphs = HashMap::new();
        if let Some(recorded) = case.get("glyphs").and_then(Value::as_obj) {
            for (code, answer) in recorded.iter() {
                glyphs.insert(code.parse().unwrap(), answer.as_bool().unwrap());
            }
        }
        let mut figures = HashMap::new();
        if let Some(list) = expected.and_then(|d| d.get("figure_types")).and_then(Value::elements) {
            for figure in list.iter() {
                if figure.path(&["_styk", "sticknodesText"]).is_some() {
                    let mut styk = figure.get("_styk").unwrap().as_obj().unwrap().clone();
                    styk.remove("sticknodesText");
                    let mut compiled = figure.as_obj().unwrap().clone();
                    compiled.set("_styk", Value::object(styk));
                    figures.insert(figure.get("figure_type_id").unwrap().as_f64().unwrap() as u32, Value::object(compiled));
                }
            }
        }
        RecordedText { glyphs, figures, asked: 0 }
    }
}

impl TextFigures for RecordedText {
    fn has_glyph(&mut self, c: char) -> Result<bool, Refusal> {
        self.asked += 1;
        Ok(*self.glyphs.get(&(c as u32)).unwrap_or_else(|| panic!("the JavaScript never asked the font about {c:?}")))
    }

    fn figure(&mut self, text: &str, name: &str, figure_type_id: u32) -> Result<Value, Refusal> {
        let figure = self.figures.get(&figure_type_id).unwrap_or_else(|| panic!("no recorded text figure {figure_type_id}")).clone();
        assert_eq!(figure.path(&["_styk", "sourceName"]).and_then(Value::as_str), Some(name), "the name of text figure {figure_type_id}");
        let compiled = figure.path(&["_styk", "textAuthoring", "text"]).and_then(Value::as_str).unwrap();
        if text.is_ascii() {
            assert_eq!(compiled, text, "the text of figure {figure_type_id}");
        }
        Ok(figure)
    }
}

fn input(case: &Value) -> Vec<u8> {
    let input = case.get("input").unwrap();
    if let Some(file) = input.get("file").and_then(Value::as_str) {
        return std::fs::read(fixtures().join(file)).unwrap();
    }
    vec![0u8; input.get("zeros").and_then(Value::as_f64).unwrap() as usize]
}

/// The refusal as the recording states it: name, code, message, catalogue key, offset and path.
fn refusal_text(refusal: &Refusal) -> String {
    let mut parts = vec![format!("name={}", refusal.name())];
    if let Some(code) = refusal.code() {
        parts.push(format!("code={code}"));
    }
    parts.push(format!("message={}", refusal.message()));
    match refusal {
        Refusal::Message { key, params, .. } => {
            parts.push(format!("messageKey={key}"));
            parts.push(format!("messageParams={params:?}"));
        }
        Refusal::Decode(error) => {
            parts.push(format!("offset={}", error.offset));
            parts.push(format!("path={}", error.path));
        }
        _ => {}
    }
    parts.join(" | ")
}

fn recorded_refusal(r: &Value) -> String {
    let field = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
    let mut parts = vec![format!("name={}", field("name").unwrap())];
    if let Some(code) = field("code") {
        parts.push(format!("code={code}"));
    }
    parts.push(format!("message={}", field("message").unwrap()));
    if let Some(key) = field("messageKey") {
        parts.push(format!("messageKey={key}"));
        let params: Vec<(String, String)> = r
            .get("messageParams")
            .and_then(Value::as_obj)
            .map(|p| p.iter().map(|(k, v)| (k.to_string(), v.as_str().map_or_else(|| styk_doc::json::to_string(v), str::to_string))).collect())
            .unwrap_or_default();
        parts.push(format!("messageParams={params:?}"));
    }
    if field("name").as_deref() == Some("DecodeError") {
        parts.push(format!("offset={}", r.get("offset").and_then(Value::as_f64).unwrap()));
        parts.push(format!("path={}", field("path").unwrap()));
    }
    parts.join(" | ")
}

#[test]
fn every_recorded_file_imports_as_the_javascript_imported_it() {
    let index = styk_doc::json::parse(&std::fs::read(fixtures().join("cases.json")).unwrap()).unwrap();
    assert_eq!(index.get("recordedFrom").and_then(Value::as_str), Some("6ae56bdb03cfd2a981b36877a77bf11fa457f7a1"));
    let cases = index.get("cases").and_then(Value::elements).unwrap();
    let (mut files, mut bytes_compared, mut documents, mut refusals, mut archives) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut failures = Vec::new();
    for case in cases.iter() {
        let name = case.get("name").and_then(Value::as_str).unwrap().to_string();
        let filename = case.get("filename").and_then(Value::as_str).unwrap();
        let entry = case.get("entryIndex").and_then(Value::as_f64).map(|i| i as usize);
        let bytes = input(&case);
        let expected_text = case.path(&["result", "document"]).and_then(Value::as_str).map(|file| std::fs::read(fixtures().join(file)).unwrap());
        let expected = expected_text.as_ref().map(|text| styk_doc::json::parse(text).unwrap());
        let mut text = RecordedText::new(&case, expected.as_ref());
        let result = styk_sticknodes::import(&bytes, filename, Options { entry, text: &mut text, cancelled: &|| false, progress: &mut |_, _| {} });
        files += 1;
        bytes_compared += bytes.len();
        match (result, case.get("refusal"), case.get("result")) {
            (Err(refusal), Some(recorded), _) => {
                refusals += 1;
                let (got, want) = (refusal_text(&refusal), recorded_refusal(recorded));
                if got != want {
                    failures.push(format!("{name}: refused as\n    {got}\n  the JavaScript refused as\n    {want}"));
                }
            }
            (Ok(Imported::Archive { filename: got_name, entries }), None, Some(recorded)) => {
                archives += 1;
                let want: Vec<(usize, String, usize)> = recorded
                    .get("entries")
                    .and_then(Value::elements)
                    .unwrap()
                    .iter()
                    .map(|e| (e.get("index").unwrap().as_f64().unwrap() as usize, e.get("name").unwrap().as_str().unwrap().to_string(), e.get("bytes").unwrap().as_f64().unwrap() as usize))
                    .collect();
                let got: Vec<(usize, String, usize)> = entries.into_iter().map(|e| (e.index, e.name, e.bytes)).collect();
                if got != want || recorded.get("filename").and_then(Value::as_str) != Some(got_name.as_str()) {
                    failures.push(format!("{name}: listed {got:?}, the JavaScript listed {want:?}"));
                }
            }
            (Ok(Imported::Document { kind, filename: got_name, document, warnings, document_bytes }), None, Some(recorded)) => {
                documents += 1;
                let text = styk_doc::json::to_string(&document);
                let want = expected_text.as_ref().unwrap();
                bytes_compared += want.len();
                if recorded.get("kind").and_then(Value::as_str) != Some(kind)
                    || recorded.get("filename").and_then(Value::as_str) != Some(got_name.as_str())
                    || recorded.get("documentBytes").and_then(Value::as_f64) != Some(document_bytes as f64)
                {
                    failures.push(format!("{name}: {kind} {got_name} {document_bytes}, the JavaScript gave {}", styk_doc::json::to_string(recorded)));
                }
                if styk_doc::json::to_string(&warnings) != styk_doc::json::to_string(document.path(&["_styk", "sticknodes", "warnings"]).unwrap()) {
                    failures.push(format!("{name}: the warnings returned are not the document's"));
                }
                if text.as_bytes() != want.as_slice() {
                    let at = text.bytes().zip(want.iter()).position(|(a, b)| a != *b).unwrap_or(text.len().min(want.len()));
                    let from = at.saturating_sub(120);
                    let show = |s: &[u8]| String::from_utf8_lossy(&s[from.min(s.len())..(at + 120).min(s.len())]).to_string();
                    failures.push(format!(
                        "{name}: the document differs at byte {at} of {} (the JavaScript's has {})\n    got  {}\n    want {}",
                        text.len(),
                        want.len(),
                        show(text.as_bytes()),
                        show(want)
                    ));
                }
            }
            (Ok(_), Some(recorded), _) => failures.push(format!("{name}: imported, the JavaScript refused: {}", recorded_refusal(recorded))),
            (Err(refusal), None, _) => failures.push(format!("{name}: refused ({}), the JavaScript imported it", refusal_text(&refusal))),
            (Ok(_), None, _) => failures.push(format!("{name}: imported as another kind than the JavaScript")),
        }
    }
    println!("{files} files ({documents} documents, {archives} archive listings, {refusals} refusals), {bytes_compared} bytes of input and recorded documents compared");
    assert!(failures.is_empty(), "{} of {files} files differ from the JavaScript:\n{}", failures.len(), failures.join("\n"));
    assert!(files >= 72 && documents >= 25 && refusals >= 35, "the recording is complete");
}
