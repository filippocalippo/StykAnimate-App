//! Stick Nodes import (`styk-sticknodes`) for the import worker (`src/sticknodes/adapter.mjs`).
//!
//! One call decodes a file into the document the app opens, or lists an archive's entries. The worker passes a host
//! object: `cancelled()` (polled between steps, answered from a `SharedArrayBuffer` flag the page sets),
//! `progress(phase, fraction)`, and the text compiler the decoder has none of, `hasGlyph(codePoint)` and
//! `figure(text, name, figureTypeId)` (the figure's JSON). The document comes back as JSON text.

use styk_doc::Value;
use styk_sticknodes::{Imported, Options, Refusal, TextFigures};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// What `src/sticknodes/adapter.mjs` passes to [`import_sticknodes`].
    pub type StickNodesHost;
    #[wasm_bindgen(method)]
    fn cancelled(this: &StickNodesHost) -> bool;
    #[wasm_bindgen(method)]
    fn progress(this: &StickNodesHost, phase: &str, fraction: f64);
    #[wasm_bindgen(method, catch, js_name = hasGlyph)]
    fn has_glyph(this: &StickNodesHost, code_point: u32) -> Result<bool, JsValue>;
    #[wasm_bindgen(method, catch)]
    fn figure(this: &StickNodesHost, text: &str, name: &str, figure_type_id: u32) -> Result<String, JsValue>;
}

/// Why a file was not imported, with the fields of the JavaScript error the app shows: `name` (`DecodeError`,
/// `Error` for a catalogue message, `RangeError`, `AbortError`, or `HostError` when the host's own call threw, which
/// the host then rethrows), and the code, offset and path of a decode failure or the key and parameters of a message.
#[wasm_bindgen]
pub struct StickNodesFailure {
    name: String,
    message: String,
    code: Option<String>,
    offset: f64,
    path: String,
    message_key: Option<String>,
    params: String,
}

#[wasm_bindgen]
impl StickNodesFailure {
    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.name.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn message(&self) -> String {
        self.message.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn code(&self) -> Option<String> {
        self.code.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn offset(&self) -> f64 {
        self.offset
    }

    #[wasm_bindgen(getter)]
    pub fn path(&self) -> String {
        self.path.clone()
    }

    #[wasm_bindgen(getter, js_name = messageKey)]
    pub fn message_key(&self) -> Option<String> {
        self.message_key.clone()
    }

    /// The message's parameters as a JSON object.
    #[wasm_bindgen(getter, js_name = messageParams)]
    pub fn message_params(&self) -> String {
        self.params.clone()
    }
}

impl From<Refusal> for StickNodesFailure {
    fn from(refusal: Refusal) -> Self {
        let mut failure = StickNodesFailure {
            name: refusal.name().to_string(),
            message: refusal.message().to_string(),
            code: refusal.code().map(str::to_string),
            offset: 0.0,
            path: String::new(),
            message_key: None,
            params: "{}".to_string(),
        };
        match refusal {
            Refusal::Decode(error) => {
                failure.offset = error.offset as f64;
                failure.path = error.path;
            }
            Refusal::Message { key, params, .. } => {
                failure.message_key = Some(key);
                let entries = params.into_iter().map(|(k, v)| (k, Value::str(&v)));
                let mut object = styk_doc::Obj::new();
                object.set_all(entries);
                failure.params = styk_doc::json::to_string(&Value::object(object));
            }
            _ => {}
        }
        failure
    }
}

/// A decoded file: what it imports as, and the document's JSON or the archive's entries.
#[wasm_bindgen]
pub struct StickNodesImport {
    kind: String,
    filename: String,
    document_bytes: f64,
    json: Vec<u8>,
}

#[wasm_bindgen]
impl StickNodesImport {
    /// `stkz`, `stykmov`, `styk`, or `sticknodes-archive`.
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.kind.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn filename(&self) -> String {
        self.filename.clone()
    }

    /// The transport estimate the app reports (`timings.document_bytes`).
    #[wasm_bindgen(getter, js_name = documentBytes)]
    pub fn document_bytes(&self) -> f64 {
        self.document_bytes
    }

    /// The document's JSON (an archive's: its entries, `[{index, name, bytes}]`), moved out.
    #[wasm_bindgen(js_name = takeJson)]
    pub fn take_json(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.json)
    }
}

struct HostText<'a>(&'a StickNodesHost);

fn host_failure() -> Refusal {
    Refusal::Error { name: "HostError".into(), message: "the import worker's text compiler failed".into() }
}

impl TextFigures for HostText<'_> {
    fn has_glyph(&mut self, c: char) -> Result<bool, Refusal> {
        self.0.has_glyph(c as u32).map_err(|_| host_failure())
    }

    fn figure(&mut self, text: &str, name: &str, figure_type_id: u32) -> Result<Value, Refusal> {
        let json = self.0.figure(text, name, figure_type_id).map_err(|_| host_failure())?;
        styk_doc::json::parse(json.as_bytes()).map_err(|_| host_failure())
    }
}

/// `importStickNodes(bytes, filename, entry, host)`: the file's document, or an archive's listing (`entry` undefined) or
/// chosen entry.
#[wasm_bindgen(js_name = importStickNodes)]
pub fn import_sticknodes(bytes: &[u8], filename: &str, entry: Option<u32>, host: &StickNodesHost) -> Result<StickNodesImport, StickNodesFailure> {
    let mut text = HostText(host);
    let options = Options {
        entry: entry.map(|e| e as usize),
        text: &mut text,
        cancelled: &|| host.cancelled(),
        progress: &mut |phase, fraction| host.progress(phase, fraction),
    };
    match styk_sticknodes::import(bytes, filename, options)? {
        Imported::Document { kind, filename, document, document_bytes, .. } => {
            let mut json = Vec::new();
            styk_doc::json::write(&document, &mut json);
            drop(document);
            Ok(StickNodesImport { kind: kind.to_string(), filename, document_bytes: document_bytes as f64, json })
        }
        Imported::Archive { filename, entries } => {
            let list: Vec<Value> = entries
                .into_iter()
                .map(|e| {
                    let mut object = styk_doc::Obj::new();
                    object.set_all([("index", Value::Num(e.index as f64)), ("name", Value::str(&e.name)), ("bytes", Value::Num(e.bytes as f64))]);
                    Value::object(object)
                })
                .collect();
            Ok(StickNodesImport { kind: "sticknodes-archive".into(), filename, document_bytes: 0.0, json: styk_doc::json::to_string(&Value::array(list)).into_bytes() })
        }
    }
}
