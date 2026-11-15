//! Editing calls as JavaScript sees them (docs/engine/editing.md).

use std::collections::HashMap;
use std::sync::Arc;

use styk_doc::{Value, json};
use styk_engine::Engine;
use styk_engine::document::OpenedDocument;
use wasm_bindgen::prelude::*;

use crate::js_error;

/// The memory one editing call may need beyond what the document holds: the records it replaces, its history entry
/// and the conversion of what it changed for the engine (a pose, a movieclip: 2 MiB on the largest documents
/// measured). A call starts only when the memory can hold this much, so that a document the engine holds cannot be
/// edited into running it out of memory.
const CALL_WORKING_BYTES: usize = 64 << 20;

/// The same for an undo or a redo, which builds the records of the entry anew (380 MiB beyond the 230 MiB of the
/// document at the peak of undoing a movieclip edit of a 40 MiB Pivot file). A session asks for the most any of its
/// calls has taken, once it knows it.
const HISTORY_WORKING_BYTES: usize = 256 << 20;

/// Whether the module can take about `bytes` more: what a command that copies much of the document asks before it begins
/// (`styk_edit::session::Session::set_memory_gate`).
fn can_take(bytes: usize) -> bool {
    styk_alloc::admit(bytes).is_ok()
}

/// The answer to a call the engine refuses for want of memory, in the shape of an error the session raised.
fn out_of_memory_answer() -> String {
    format!("{{\"status\":\"error\",\"error\":\"{}\"}}", styk_engine::document::OUT_OF_MEMORY)
}

/// What a session publishes into: the engine, and the document it was started from (its typed views and
/// lineage), with the tree last published.
struct Publisher {
    engine: Engine,
    opened: Arc<OpenedDocument>,
    /// The tree and the revision last published.
    published: Option<(Value, u64)>,
    /// Why the last publication failed, until the next one succeeds.
    error: Option<String>,
}

/// The editor's calls run on the open document. Lives on the interface thread; a call is plain
/// computation on the session's own copy-on-write document and takes no lock. Once the session is the
/// engine's document ([`EditSession::activate`]) each call that changed the document publishes the new tree
/// at the session's revision, converting only the records that changed.
#[wasm_bindgen]
pub struct EditSession {
    /// Taken out only when the session is closed ([`Drop`]).
    session: Option<styk_edit::session::Session>,
    revision: f64,
    publisher: Option<Publisher>,
    /// The most memory a call of each kind has taken in this session beyond what it held when it began (and a quarter more), by the
    /// call's name: what the next call of that name may need. (One number for every edit made a move wait for the memory a clip once took.)
    working: HashMap<String, usize>,
    /// What the call that made each entry of the history took beyond what the document held, for the undo stack and the redo stack: a redo of
    /// an entry builds what its call built, so it is refused, nothing changed, when the module cannot take as much (a clip of every figure
    /// of a large project took about a gigabyte, and its redo trapped the module).
    costs: styk_edit::EntryCosts,
}

/// A closed session's document and history can be hundreds of megabytes: they are dropped on an engine
/// worker, never on the interface thread (D7).
impl Drop for EditSession {
    fn drop(&mut self) {
        let Some(publisher) = self.publisher.take() else { return };
        let engine = publisher.engine.clone();
        let session = self.session.take();
        engine.spawn(move |_| drop((session, publisher)));
    }
}

impl EditSession {
    /// The frame the stage draws, typed and built ([`styk_edit::session::Session::show`]).
    pub(crate) fn show(&mut self, view: &str, motion: bool) -> Result<Arc<styk_edit::ShownScene>, JsError> {
        let record = self.session.as_mut().expect("a session is open until it is dropped").show(view, motion).map_err(js_error);
        self.publish();
        record
    }

    /// The onion skins the stage draws (`Session::onions`).
    pub(crate) fn onions(&mut self, view: &str, request: &str) -> Result<Arc<styk_edit::OnionSet>, JsError> {
        let set = self.session.as_mut().expect("a session is open until it is dropped").onions(view, request).map_err(js_error);
        self.publish();
        set
    }

    /// A session that publishes into `engine` the document `opened` was made from.
    pub(crate) fn publishing(mut session: styk_edit::session::Session, engine: Engine, opened: Arc<OpenedDocument>) -> EditSession {
        session.set_clock(crate::clock);
        session.set_memory_gate(can_take);
        EditSession { session: Some(session), revision: 0.0, publisher: Some(Publisher { engine, opened, published: None, error: None }), working: HashMap::new(), costs: Default::default() }
    }

    fn session(&self) -> &styk_edit::session::Session {
        self.session.as_ref().expect("a session is open until it is dropped")
    }

    /// The document of movieclip `type_id` of the session's project, as the project holds it (sharing its arrays: nothing is copied before the
    /// open has reserved the memory for the copy, `OpenSource::Tree`), and its name; or the message that says why not.
    pub(crate) fn movieclip_document(&self, type_id: f64) -> Result<(Value, String), &'static str> {
        let report = self.session().report();
        let figure = report.get("figure_types").and_then(Value::elements).and_then(|figures| figures.iter().find(|figure| figure.get("figure_type_id").and_then(Value::as_f64) == Some(type_id)));
        let asset = figure.as_ref().and_then(|figure| figure.path(&["_styk", "movieclip"])).filter(|asset| asset.is_object()).ok_or("errors.editorMovieclips.chooseAMovieclip")?;
        if asset.get("spatialMeshes").is_some_and(Value::truthy) {
            return Err("errors.editorMovieclips.thisIsAnAttachedMeshPoseItsParent");
        }
        let document = asset.get("document").filter(|document| document.is_object()).ok_or("errors.editorMovieclips.chooseAMovieclip")?;
        let name = figure.as_ref().and_then(|figure| figure.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
        Ok((document.clone(), name))
    }

    /// Publishes the session's tree when a call changed it or moved its revision (a document marked as
    /// changed keeps its tree) and this session is the engine's document.
    fn publish(&mut self) {
        let Some(publisher) = &mut self.publisher else { return };
        let Some((published, at)) = &publisher.published else { return };
        let session = self.session.as_ref().expect("a session is open until it is dropped");
        let report = session.report();
        let revision = session.revision();
        if report.same_node(published) && revision == *at {
            return;
        }
        // The document is converted once: by the session when its own reads needed it, else by the engine, and the other takes the views.
        let made = session.views();
        match publisher.engine.publish_tree_with(publisher.opened.lineage(), report.clone(), revision, made.clone()) {
            Ok(Some(_)) => {
                if made.is_none() && let Some(views) = publisher.engine.views_of(report) {
                    session.adopt_views(report, views);
                }
                publisher.published = Some((report.clone(), revision));
                publisher.error = None;
            }
            // Another document is in front: this one is published when it comes back (`activate`).
            Ok(None) => publisher.published = None,
            Err(error) => publisher.error = Some(error.to_string()),
        }
    }
}

#[wasm_bindgen]
impl EditSession {
    /// Starts a session on `document` (its JSON, exactly as the editor holds it): the session converts what
    /// it evaluates itself (D19). It publishes nothing.
    pub fn from_document(document: &str, state: &str, revision: f64) -> Result<EditSession, JsError> {
        let tree = styk_doc::json::parse(document.as_bytes()).map_err(js_error)?;
        let mut session = styk_edit::session::Session::start(tree, state).map_err(js_error)?;
        session.set_clock(crate::clock);
        session.set_memory_gate(can_take);
        Ok(EditSession { session: Some(session), revision, publisher: None, working: HashMap::new(), costs: Default::default() })
    }

    /// Makes the session's document the engine's document at `revision` (the editor's revision counter),
    /// as it is now: the stage draws it, playback and exports read it, and every call that changes it
    /// publishes the change. Answers `{generation, revision, ms}` as JSON.
    pub fn activate(&mut self, revision: f64) -> Result<String, JsError> {
        let _working = styk_alloc::reserve(CALL_WORKING_BYTES.max(self.working.get("@activate").copied().unwrap_or(0))).map_err(|error| js_error(styk_engine::document::OpenError::out_of_memory(error).to_json()))?;
        styk_alloc::reset_peak();
        let began = styk_alloc::live_bytes();
        let tree = self.session().report().clone();
        let Some(publisher) = &mut self.publisher else { return Err(js_error("this session has no document to publish")) };
        let done = publisher.engine.activate(&publisher.opened.typed, &tree, revision as u64).map_err(|error| js_error(error.to_json()))?;
        // A document edited since it was opened was converted again: the session reads the views the engine draws.
        if let Some(views) = publisher.engine.views_of(&tree) {
            self.session.as_ref().expect("a session is open until it is dropped").adopt_views(&tree, views);
        }
        publisher.published = Some((tree, revision as u64));
        publisher.error = None;
        let took = styk_alloc::peak_bytes().saturating_sub(began);
        let learned = self.working.entry("@activate".to_string()).or_default();
        *learned = (*learned).max((took + took / 4).min(styk_alloc::ceiling() / 2));
        Ok(format!("{{\"generation\":{},\"revision\":{},\"ms\":{:.3}}}", done.generation, done.revision, done.ms))
    }

    /// Why the engine could not follow the last change of the document, or `undefined`.
    pub fn publish_error(&self) -> Option<String> {
        self.publisher.as_ref().and_then(|publisher| publisher.error.clone())
    }

    /// The session's document as JSON (tests and recovery; never on an interactive path).
    pub fn report_json(&self) -> String {
        styk_doc::json::to_string(self.session().report())
    }

    /// Record `index` of the table `table` (`keyframes`, `figure_types`) of the session's document, lifted on its own for the
    /// interface's read view, which fetches its records when something reads them.
    pub fn record(&self, table: &str, index: u32) -> Result<crate::open::ViewPart, JsError> {
        crate::open::lift_record(self.session().report(), table, index)
    }

    /// The record under `key` of the table of records by key `table` (`_styk.frameSources`) of the session's document, lifted on its own.
    pub fn keyed_record(&self, table: &str, key: &str) -> Result<crate::open::ViewPart, JsError> {
        crate::open::lift_keyed_record(self.session().report(), table, key)
    }

    /// Hands the session's document, as it is now, over for a save on a worker (`save_project`): a token that names the
    /// tree for as long as nobody saved or released it (`release_snapshot`). Copies nothing, and the session goes on
    /// editing: what the save writes is the document of this moment.
    pub fn snapshot(&self) -> f64 {
        crate::document_export::snapshot(self.session().report().clone(), self.publisher.as_ref().is_some_and(|publisher| publisher.opened.original_first))
    }

    /// The interface revision of the document the session started from.
    pub fn revision(&self) -> f64 {
        self.revision
    }

    pub fn can_undo(&self) -> bool {
        self.session().can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.session().can_redo()
    }

    /// A read of what the interface shows at `view` (the call's view): `kind` is `frame` (the frame on show),
    /// `document` (the document's own frame under any gesture), `motion` (the motion-path edit's display, `null`
    /// where it shows the document), `timeline` or `geometry` (`args`: `{since, motion}`; the groups that changed
    /// since the read `since`). Answers JSON text; the document does not change.
    pub fn query(&mut self, kind: &str, args: &str, view: &str) -> Result<String, JsError> {
        let answer = self.session.as_mut().expect("a session is open until it is dropped").query(kind, args, view).map_err(js_error);
        self.publish();
        answer
    }

    /// The frame on show stays on show (the stage has drawn nothing else for a moment): what the session keeps to build the next frame over is
    /// let go of (`styk_edit::session::Session::rest`).
    pub fn rest(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session.rest();
        }
    }

    /// The geometry packet of the frame on show (`geometry`) or of a frame the document does not hold (`previewGeometry`): words, not text
    /// (`styk_edit::session::Session::query_packet`). Empty where a motion-path edit shows the document.
    pub fn query_packet(&mut self, kind: &str, args: &str, view: &str) -> Result<Vec<f64>, JsError> {
        let answer = self.session.as_mut().expect("a session is open until it is dropped").query_packet(kind, args, view).map_err(js_error);
        self.publish();
        answer
    }

    /// Runs one editor call: its JavaScript name, its arguments as a JSON array and
    /// the editor's view before it (JSON). Answers with JSON: status, result, state,
    /// events, the gesture's draft and what a command published. With `changesOnly: true`
    /// in the view, unchanged COW figures and sheet fields are omitted (the app's owned
    /// adoption path); default responses stay complete for shadow comparison.
    pub fn call(&mut self, method: &str, args: &str, view: &str) -> String {
        let base = if matches!(method, "undo" | "redo") { HISTORY_WORKING_BYTES } else { CALL_WORKING_BYTES };
        // A redo needs what the call it redoes took.
        let redoing = if method == "redo" { self.costs.redo() } else { 0 };
        let Ok(_working) = styk_alloc::reserve(self.reservation(method, base).max(redoing)) else { return out_of_memory_answer() };
        self.measured(method, |session| session.call(method, args, view))
    }

    /// A step of the gesture of blocks in progress (`updateBlockPaint`, `updateBlockMove`), its arguments as a JSON array: the session's
    /// draft changes and nothing else, so it reads no view, publishes nothing and answers its result alone
    /// (`styk_edit::session::Session::gesture_step`). Its working memory is reserved as for a call of the same name.
    pub fn gesture_step(&mut self, method: &str, args: &str) -> String {
        let Ok(_working) = styk_alloc::reserve(self.reservation(method, CALL_WORKING_BYTES)) else { return out_of_memory_answer() };
        self.session.as_mut().expect("a session is open until it is dropped").gesture_step(method, args)
    }

    /// [`EditSession::call`] with byte payloads beside the arguments: `bytes` holds them one after another, `lengths` how long each is,
    /// and each `{"@bytes": i}` among the arguments is payload `i` (`Session::call_with_bytes`). A picture the interface holds as bytes
    /// crosses so, copied once into the module and kept by the document as it arrived, never as base64 text.
    pub fn call_with_bytes(&mut self, method: &str, args: &str, view: &str, bytes: &[u8], lengths: &[u32]) -> String {
        let mut payloads: Vec<Arc<[u8]>> = Vec::with_capacity(lengths.len());
        let mut at = 0usize;
        for &length in lengths {
            let end = at.saturating_add(length as usize);
            let Some(payload) = bytes.get(at..end) else { return "{\"status\":\"error\",\"error\":\"the call's bytes are shorter than their lengths\"}".to_string() };
            payloads.push(Arc::from(payload));
            at = end;
        }
        let Ok(_working) = styk_alloc::reserve(CALL_WORKING_BYTES.max(self.working.get(method).copied().unwrap_or(0)).saturating_add(bytes.len())) else { return out_of_memory_answer() };
        styk_alloc::reset_peak();
        let began = styk_alloc::live_bytes();
        let depths = self.session().history_marks();
        let answer = self.session.as_mut().expect("a session is open until it is dropped").call_with_bytes(method, args, view, &payloads);
        self.publish();
        let took = styk_alloc::peak_bytes().saturating_sub(began);
        let wanted = (took + took / 4).min(styk_alloc::ceiling() / 2);
        let learned = self.working.entry(method.to_string()).or_default();
        *learned = (*learned).max(wanted);
        let after = self.session().history_marks();
        self.costs.note(method, depths, after, wanted);
        answer
    }

    /// [`EditSession::call`] of a command whose second argument is the document of another session: `args` has a placeholder there, and
    /// the document is `document`'s, as it is now. Leaving a movieclip gives the clip the session of its own edited to the session of the
    /// document it was entered from (`publishMovieclipEdit`), the tree handed over as it stands, not as JSON.
    pub fn call_with_document(&mut self, method: &str, args: &str, view: &str, document: &EditSession) -> String {
        let (Ok(mut args), Ok(view)) = (json::parse(args.as_bytes()), json::parse(view.as_bytes())) else { return "{\"status\":\"error\",\"error\":\"the call's arguments are not JSON\"}".to_string() };
        let Some(mut list) = args.elements().map(|items| items.iter().collect::<Vec<Value>>()).filter(|items| items.len() >= 2) else { return "{\"status\":\"error\",\"error\":\"a call with a document takes it as its second argument\"}".to_string() };
        // The copy is asked for with the call's working memory, from the size of what is copied, before any of it is made: a clip as large as the
        // project it was made from is hundreds of megabytes.
        let copy = document.session().report().unshared_cost();
        let copy = copy.saturating_add(copy / 4);
        let Ok(_working) = styk_alloc::reserve(self.reservation(method, CALL_WORKING_BYTES).max(copy)) else { return out_of_memory_answer() };
        // The tree as text would give it: a pose array the clip's records share is one array in each place it sits, as a file saves it.
        list[1] = document.session().report().unshared();
        args = Value::array(list);
        self.measured(method, |session| json::to_string(&session.call_values(method, &args, &view)))
    }

    /// [`EditSession::call`] of a command that takes a world (`importBlockWorld`) whose cells come beside its arguments in the packed form
    /// (`styk_blocks`'s packed form: `SBW1`, a count of chunks, their places and their cells as 16-bit numbers, little-endian): a build a
    /// worker made crosses as bytes, a million cells in two megabytes, never as a number per cell in text. The bytes are read and their limits
    /// checked by the session (`styk_edit::session::Session::call_with_world`).
    pub fn call_with_world(&mut self, method: &str, args: &str, view: &str, packed: &[u8]) -> String {
        // The world is read into the session's typed form and written into the document's arrays: about four times its packed size.
        let Ok(_working) = styk_alloc::reserve(self.reservation(method, CALL_WORKING_BYTES).max(packed.len().saturating_mul(4))) else { return out_of_memory_answer() };
        self.measured(method, |session| session.call_with_world(method, args, view, packed))
    }
}

impl EditSession {
    /// The memory a call of `method` asks for before it begins: `base`, or the most a call of that name has taken in this session.
    fn reservation(&self, method: &str, base: usize) -> usize {
        base.max(self.working.get(method).copied().unwrap_or(0))
    }

    /// Runs `body` on the session as the call `method` (its working memory reserved by the caller): publishes what it changed, and learns
    /// what it took, for the next call of that name and for the history entry it made (a redo of it needs as much).
    fn measured(&mut self, method: &str, body: impl FnOnce(&mut styk_edit::session::Session) -> String) -> String {
        styk_alloc::reset_peak();
        let began = styk_alloc::live_bytes();
        let depths = self.session().history_marks();
        let answer = body(self.session.as_mut().expect("a session is open until it is dropped"));
        self.publish();
        // What this call took (and whatever the workers took meanwhile) is what the next may need.
        let took = styk_alloc::peak_bytes().saturating_sub(began);
        let wanted = (took + took / 4).min(styk_alloc::ceiling() / 2);
        let learned = self.working.entry(method.to_string()).or_default();
        *learned = (*learned).max(wanted);
        let after = self.session().history_marks();
        self.costs.note(method, depths, after, wanted);
        answer
    }
}
