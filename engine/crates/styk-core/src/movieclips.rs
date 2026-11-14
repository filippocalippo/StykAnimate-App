//! Movieclips (today's `src/movieclip-ui.mjs`): making one through its dialog (New, from the selection, from a range of
//! frames), Export, Break apart and Bake, adding the selected one to the next keyframes with a count and the message it
//! leaves, and the scope path while one is edited. Entering and leaving one is the `movieclip` claim of the routing
//! table (`movieclip-edit`, `movieclip-done`, `movieclip-cancel`).
//!
//! The commands that run on the session's worker (`addMovieclipToNextKeyframes`, `breakApartMovieclip`, `bakeMovieclip`)
//! are sent as one job each, one undo step; Extend's answer (how many keyframes it reached) becomes its message.

use styk_doc::{Obj, Value};

use crate::app::Core;
use crate::commands::{CommandId, Effect, Notice, Severity};
use crate::documents::{DocumentId, JobId};
use crate::i18n::{Label, Msg};

/// What a new movieclip is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// New movieclip: an empty one, entered at once to draw it.
    Empty,
    /// Create movieclip: the figures of the frame on show (or every figure) from the playhead.
    Selection,
    /// Create from range: the figures over a range of frames.
    Range,
}

/// Which figures a movieclip made from the scene takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contents {
    Selected,
    All,
}

/// The movieclip dialog (today's `.movieclip-dialog`), as the front end shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    pub mode: Mode,
    /// "New movieclip" or "Create movieclip".
    pub title: Msg,
    /// The name typed so far (at most 120 characters); it starts as "<figure> clip" or "Movieclip".
    pub name: String,
    /// The range's first and last frame, from 1 as the person types them (a range is `start..=end`); in the other modes
    /// `start` is the playhead's frame and `end` follows it.
    pub start: u32,
    pub end: u32,
    /// The animation's frames: the fields' largest value.
    pub frames: u32,
    pub contents: Contents,
    /// "Selected figures" can be chosen (something is selected).
    pub selected_available: bool,
    /// Replace the figures it takes with the new movieclip (on by default).
    pub replace: bool,
    /// Why the last Create was refused, under the fields.
    pub error: Option<Msg>,
    /// Create can be pressed: a name and, for a range, frames in order inside the animation.
    pub can_create: bool,
    document: DocumentId,
    lineage: u64,
    revision: u64,
}

/// The message Extend left, shown in the Extend section while the same movieclip, frame and revision are on show.
#[derive(Clone, Debug, PartialEq)]
pub struct Feedback {
    pub uid: u32,
    pub tick: f64,
    pub revision: u64,
    pub message: Msg,
}

/// What the front end sends to the movieclip dialog (Extend's count is a Properties field).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Name(String),
    Start(f64),
    End(f64),
    Contents(Contents),
    Replace(bool),
    Create,
    Cancel,
}

struct ExtendJob {
    job: JobId,
    document: DocumentId,
    uid: u32,
    tick: f64,
    count: u32,
    available: u32,
}

/// The movieclips' state between turns.
pub struct Movieclips {
    dialog: Option<Dialog>,
    feedback: Option<Feedback>,
    extend: Option<ExtendJob>,
    /// Other worker jobs of ours (Break apart, Bake): their refusals are told like any job's.
    jobs: Vec<JobId>,
    /// The keyframes after the frame on show for the selected movieclip, and what they were counted for.
    later: Option<((DocumentId, u32, f64, u64), u32)>,
}

impl Default for Movieclips {
    fn default() -> Self { Self { dialog: None, feedback: None, extend: None, jobs: Vec::new(), later: None } }
}

const NAME_LIMIT: usize = 120;

impl Movieclips {
    pub fn dialog(&self) -> Option<&Dialog> { self.dialog.as_ref() }
    /// Extend's message, when it is for this movieclip at this frame and revision (today's `validFeedback`).
    pub fn feedback(&self, uid: u32, tick: f64, revision: u64) -> Option<&Msg> {
        self.feedback.as_ref().filter(|f| f.uid == uid && f.tick == tick && f.revision == revision).map(|f| &f.message)
    }
    pub(crate) fn owns(&self, job: JobId) -> bool { self.extend.as_ref().is_some_and(|e| e.job == job) || self.jobs.contains(&job) }
    /// Extend is on its worker.
    pub fn extending(&self) -> bool { self.extend.is_some() }
}

impl Dialog {
    fn check(&mut self) {
        let named = !self.name.trim().is_empty();
        let in_range = self.start >= 1 && self.start <= self.frames.max(1) && (self.mode != Mode::Range || (self.end >= self.start && self.end <= self.frames.max(1)));
        self.can_create = named && in_range;
    }
}

fn warn(message: Msg) -> Effect { Effect::Notice(Notice { message, severity: Severity::Warning }) }

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut obj = Obj::new();
    for (key, value) in pairs { obj.set(key, value.clone()); }
    Value::object(obj)
}

/// The route of `Owner::Movieclip`.
pub(crate) fn route(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    Some(match id {
        CommandId::MovieclipNew => open(core, Mode::Empty),
        CommandId::MovieclipCreate => open(core, Mode::Selection),
        CommandId::MovieclipRange => open(core, Mode::Range),
        // Today's `exportFlow.exportPivot('stykmov')`: the export of the selected figure as a movieclip file.
        CommandId::MovieclipExport => crate::app::routes::walk(core, CommandId::ExportStykmov).1,
        CommandId::MovieclipExtend => extend(core),
        CommandId::MovieclipBreak => on_worker(core, "breakApartMovieclip", Vec::new()),
        CommandId::MovieclipBake => on_worker(core, "bakeMovieclip", Vec::new()),
        _ => return None,
    })
}

/// Today's `open(mode)`: the dialog with its defaults (the playback pauses and open edits finish before, as every owner
/// below the panels' settling has them).
fn open(core: &mut Core, mode: Mode) -> Vec<Effect> {
    if core.documents.active().is_none_or(|document| document.view().is_err()) { return Vec::new(); }
    let mut effects = Vec::new();
    if core.timeline.playing() { effects.extend(core.timeline_event(crate::timeline::Event::Action { id: CommandId::Play, payload: crate::timeline::Payload::None, now: core.now })); }
    let Some(document) = core.documents.active() else { return effects };
    let Ok(view_now) = document.view() else { return effects };
    let tick = view_now.tick.max(0.0).floor() as u32;
    let frames = document.records().map_or(0, total_frames).max(tick + 1);
    let (start, end) = if mode == Mode::Range { range(core, tick) } else { (tick, tick + 1) };
    let selected = !view_now.selection.uids.is_empty();
    let figure = view_now.selection.uid.and_then(|uid| {
        let frame = document.frame_records_ready()?;
        let type_id = frame.get("objects")?.as_arr()?.iter().find(|o| o.get("unique_id").and_then(Value::as_f64) == Some(f64::from(uid)))?.get("figure_type_id")?.as_f64()?;
        document.figure_ready(type_id as u32).map(|figure| figure.name.clone())
    }).filter(|name| !name.is_empty());
    let name = match figure {
        Some(figure) => format!("{figure} clip"),
        None => core.presentation.text(&Msg::new("movieclipUi.movieclip")),
    };
    let mut dialog = Dialog {
        mode,
        title: Msg::new(if mode == Mode::Empty { "movieclipUi.newMovieclip" } else { "movieclipUi.createMovieclip" }),
        name: name.chars().take(NAME_LIMIT).collect(),
        start: start + 1,
        end: end.min(frames).max(start + 1),
        frames,
        contents: if selected { Contents::Selected } else { Contents::All },
        selected_available: selected,
        replace: true,
        error: None,
        can_create: false,
        document: document.id(),
        lineage: document.lineage(),
        revision: document.revision(),
    };
    dialog.check();
    core.movieclips.dialog = Some(dialog);
    effects.push(Effect::RequestFrame);
    effects
}

/// A range's default: the frames chosen on the timeline (a sheet's ticks, a classic document's keyframes), else the frame
/// on show (today's `selectedTimeRange` and `selectedFrameIndices`). `end` is the frame after its last.
fn range(core: &Core, tick: u32) -> (u32, u32) {
    let Some(document) = core.documents.active() else { return (tick, tick + 1) };
    let chosen = core.view.edit_range();
    if chosen.is_empty() { return (tick, tick + 1); }
    let Ok(records) = document.records() else { return (tick, tick + 1) };
    let indices: Vec<usize> = (0..chosen.len().min(1_000_000)).filter_map(|n| nth(chosen, n)).collect();
    let sheet = records.path(&["_styk", "layerSheet"]).is_some_and(Value::is_object);
    if sheet {
        let first = indices.iter().min().copied().unwrap_or(tick as usize) as u32;
        let last = indices.iter().max().copied().unwrap_or(tick as usize) as u32;
        return (first, last + 1);
    }
    let rows = styk_edit::timeline_rows(records);
    let start = indices.iter().filter_map(|i| rows.get(*i)).map(|row| row.0).fold(f64::INFINITY, f64::min);
    let end = indices.iter().filter_map(|i| rows.get(*i)).map(|row| row.0 + row.1).fold(f64::NEG_INFINITY, f64::max);
    if start.is_finite() && end.is_finite() { (start.max(0.0) as u32, end.max(start + 1.0) as u32) } else { (tick, tick + 1) }
}

fn nth(selection: &crate::timeline::Selection, n: usize) -> Option<usize> {
    match selection {
        crate::timeline::Selection::Empty => None,
        crate::timeline::Selection::Span { first, .. } => Some(first + n),
        crate::timeline::Selection::Items(items) => items.get(n).copied(),
    }
}

/// The dialog's and Extend's events.
pub(crate) fn event(core: &mut Core, event: Event) -> Vec<Effect> {
    let Some(dialog) = core.movieclips.dialog.as_mut() else { return Vec::new() };
    let number = |value: f64| if value.is_finite() { value.round().clamp(1.0, f64::from(u32::MAX)) as u32 } else { 0 };
    match event {
        Event::Name(name) => dialog.name = name.chars().take(NAME_LIMIT).collect(),
        Event::Start(value) => dialog.start = number(value),
        Event::End(value) => dialog.end = number(value),
        Event::Contents(contents) => dialog.contents = if contents == Contents::Selected && !dialog.selected_available { Contents::All } else { contents },
        Event::Replace(on) => dialog.replace = on,
        Event::Cancel => { core.movieclips.dialog = None; return vec![Effect::RequestFrame]; }
        Event::Create => return create(core),
    }
    dialog.error = None;
    dialog.check();
    vec![Effect::RequestFrame]
}

/// Today's submit: the scene must be as it was when the dialog opened; an empty movieclip is entered at once.
fn create(core: &mut Core) -> Vec<Effect> {
    let Some(dialog) = core.movieclips.dialog.clone() else { return Vec::new() };
    let name = dialog.name.trim().to_string();
    if name.is_empty() || !dialog.can_create { return Vec::new(); }
    let Some(document) = core.documents.active() else { return Vec::new() };
    let refuse = |core: &mut Core, message: Msg| {
        if let Some(open) = core.movieclips.dialog.as_mut() { open.error = Some(message); }
        vec![Effect::RequestFrame]
    };
    if (document.id(), document.lineage(), document.revision()) != (dialog.document, dialog.lineage, dialog.revision) {
        return refuse(core, Msg::new("errors.movieclipUi.theSceneChangedTryCreatingTheMovieclipAgain"));
    }
    let id = document.id();
    let uids: Vec<Value> = match dialog.contents {
        Contents::All => Vec::new(),
        Contents::Selected => document.view().map(|view| view.selection.uids.iter().map(|uid| Value::Num(f64::from(*uid))).collect()).unwrap_or_default(),
    };
    let result = if dialog.mode == Mode::Empty {
        crate::answers::call(&mut core.documents, id, "createEmptyMovieclip", &[Value::str(&name)], &mut core.session)
    } else {
        let mut options = vec![("name", Value::str(&name)), ("start", Value::Num(f64::from(dialog.start) - 1.0)), ("uids", Value::array(uids)), ("replace", Value::Bool(dialog.replace))];
        if dialog.mode == Mode::Range { options.push(("end", Value::Num(f64::from(dialog.end)))); }
        crate::answers::call(&mut core.documents, id, "createMovieclip", &[object(&options)], &mut core.session)
    };
    match result {
        Err(message) => refuse(core, message),
        Ok(figure) => {
            core.movieclips.dialog = None;
            let mut effects = core.stage_event(crate::stage::Event::Tool(crate::stage::Tool::Select));
            effects.push(Effect::RequestFrame);
            if dialog.mode == Mode::Empty && let Some(type_id) = figure.get("figure_type_id").and_then(Value::as_f64) {
                effects.extend(core.file_request(crate::documents::Request::EnterMovieclip { document: id, type_id }));
            }
            effects
        }
    }
}

/// The animation's frames as the session counts them (today's `editor.totalTicks`).
pub(crate) fn total_frames(records: &Value) -> u32 {
    styk_edit::timeline_rows(records).iter().map(|(start, count)| start + count).fold(0.0, f64::max).max(0.0).min(f64::from(u32::MAX)) as u32
}

/// The figures after the playhead that a movieclip could still be added to (today's `nextKeys`): the keys of its layer's
/// track after this frame, or on a classic document the keyframes after it.
pub(crate) fn later_keys(core: &Core) -> u32 {
    let Some(document) = core.documents.active() else { return 0 };
    let (Ok(view), Ok(records)) = (document.view(), document.records()) else { return 0 };
    let tick = view.tick;
    if let Some(sheet) = records.path(&["_styk", "layerSheet"]).filter(|sheet| sheet.is_object()) {
        let Some(uid) = view.selection.uid else { return 0 };
        let layer = styk_edit::vfx::layer_of(records.path(&["_styk", "layers"]), uid);
        let Some(track) = sheet.path(&["tracks", &layer]) else { return 0 };
        let end = track.get("end").and_then(Value::as_f64).unwrap_or(f64::INFINITY);
        return track.get("keys").and_then(Value::as_arr).map_or(0, |keys| keys.iter().filter(|key| {
            !key.get("patchOnly").is_some_and(Value::truthy) && key.get("tick").and_then(Value::as_f64).is_some_and(|t| t > tick && t < end)
        }).count() as u32);
    }
    styk_edit::timeline_rows(records).iter().filter(|(start, count)| *start > tick && *count > 0.0).count() as u32
}

/// Extend: the selected movieclip added to the next `next_keys` keyframes, on the session's worker; its message says
/// how many it reached and how many already had it.
fn extend(core: &mut Core) -> Vec<Effect> {
    let Some(document) = core.documents.active() else { return Vec::new() };
    let Ok(view) = document.view() else { return Vec::new() };
    let Some(uid) = view.selection.uid else { return vec![warn(Msg::new("errors.editorMovieclips.selectAMovieclip"))] };
    let tick = view.tick;
    let id = document.id();
    let count = core.inspector.next_keys();
    let available = later_keys(core);
    match core.documents.dispatch(crate::documents::Request::Call { document: id, method: "addMovieclipToNextKeyframes".into(), args: vec![Value::Num(f64::from(count))], view: Value::Null }) {
        Ok(crate::documents::Effect::Started(job)) => {
            core.movieclips.extend = Some(ExtendJob { job, document: id, uid, tick, count, available });
            vec![Effect::PollDocuments]
        }
        Ok(_) => vec![warn(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))],
        Err((error, _)) => vec![warn(crate::inspector::host_refusal(&error))],
    }
}

/// A movieclip command that runs on the session's worker: one job, one undo step; its refusal is told when it ends.
fn on_worker(core: &mut Core, method: &str, args: Vec<Value>) -> Vec<Effect> {
    let Some(id) = core.documents.active().map(|document| document.id()) else { return Vec::new() };
    match core.documents.dispatch(crate::documents::Request::Call { document: id, method: method.into(), args, view: Value::Null }) {
        Ok(crate::documents::Effect::Started(job)) => {
            core.movieclips.jobs.push(job);
            vec![Effect::PollDocuments]
        }
        Ok(_) => vec![warn(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))],
        Err((error, _)) => vec![warn(crate::inspector::host_refusal(&error))],
    }
}

/// One of our worker jobs ended (`DocumentEffect::Called`, `Failed`, `Cancelled`, `Stale`): Extend's message, or the
/// refusal.
pub(crate) fn finished(core: &mut Core, job: JobId, result: Option<Result<Value, Msg>>) -> Vec<Effect> {
    core.movieclips.jobs.retain(|other| *other != job);
    let extend = core.movieclips.extend.take_if(|e| e.job == job);
    let Some(result) = result else { return vec![Effect::RequestFrame] };
    let added = match result {
        Err(message) => return vec![warn(message), Effect::RequestFrame],
        Ok(value) => value.as_f64().unwrap_or(0.0).max(0.0) as u32,
    };
    let Some(extend) = extend else { return vec![Effect::RequestFrame] };
    // Today's message: added (and already present), none added though there were keyframes, or none later.
    let skipped = extend.count.min(extend.available).saturating_sub(added);
    let message = if added > 0 {
        let added_message = Msg::new("movieclipUi.addedToKeyframes").with("count", f64::from(added));
        if skipped > 0 { Msg::new("movieclipUi.extensionWithSkipped").with("added", added_message).with("skipped", f64::from(skipped)) } else { added_message }
    } else if extend.available > 0 {
        Msg::new("movieclipUi.alreadyPresentInTheseKeyframes")
    } else {
        Msg::new("movieclipUi.noLaterKeyframes")
    };
    let revision = core.documents.get(extend.document).map_or(0, |document| document.revision());
    core.movieclips.feedback = Some(Feedback { uid: extend.uid, tick: extend.tick, revision, message });
    vec![Effect::RequestFrame]
}

impl Core {
    /// What the movieclip's Extend section shows besides its count, for the selection now: the keyframes after this
    /// frame and the last Extend's message there.
    pub(crate) fn sync_movieclip_section(&mut self) {
        // Only while Properties shows a movieclip; the count of later keyframes is made once per frame and revision.
        let shown = self.inspector.model().is_some_and(|model| model.kind == crate::inspector::model::Kind::Movieclip);
        let state = self.documents.active().filter(|_| shown).and_then(|document| document.view().ok().and_then(|view| view.selection.uid.map(|uid| (document.id(), uid, view.tick, view.revision))));
        let Some(key) = state else { return self.inspector.set_movieclip(0, None) };
        let later = match self.movieclips.later {
            Some((at, later)) if at == key => later,
            _ => {
                let later = later_keys(self);
                self.movieclips.later = Some((key, later));
                later
            }
        };
        let message = self.movieclips.feedback(key.1, key.2, key.3).cloned();
        self.inspector.set_movieclip(later, message);
    }

    /// The movieclip dialog and Extend's message ([`Movieclips`]).
    pub fn movieclips(&self) -> &Movieclips { &self.movieclips }

    /// The movieclips the stage is inside, outermost first, while one is edited (today's breadcrumb "Scene / A / B"); empty
    /// on the scene.
    pub fn movieclip_path(&self) -> Vec<Label> {
        self.documents.active().map(|document| document.scope_path().into_iter().map(Label::plain).collect()).unwrap_or_default()
    }
}

