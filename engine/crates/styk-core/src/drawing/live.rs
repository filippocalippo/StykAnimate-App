//! The stroke in progress, from input events to the document (`docs/native/input.md`, `docs/engine/drawing.md`).
//!
//! - **Ink at once.** Every sample becomes wet ink in the turn it arrives: a disc of the brush's radius at the sample's
//!   pressure, in document units, which the stage draws in its own render pass over the picture on show. Nothing waits
//!   for the raster worker to show it.
//! - **Exact pixels behind it.** The same samples go to the drawing worker of the cel ([`super::worker`]), which runs
//!   today's brush and keeps the cel's tiles. When the stroke ends the worker answers with the stroke's before and after
//!   tiles and the cel's tile blob (encoded on its thread); the session records the commit (`commitDrawingPixels`, one
//!   history entry per stroke) and takes the blob (`@publishCel`). The ink stays until the stage shows a picture of a
//!   revision that holds the stroke.
//! - **Undo and redo** are the session's: the record of each pixel commit (its before and after tiles) is kept here and
//!   applied to the cel's worker around the session's own undo or redo, which republishes the cel.
//! - **Bounded.** The records the session's history no longer names are dropped when it says it retired some; the
//!   history keeps at most its 80 entries and 48 MiB. Ink holds at most [`MAX_INK_POINTS`] points.

use super::cel::{self, Target};
use super::mapping::{Mapping, apply};
use super::stroke_input::{Context, FingerDraw, StrokeCommand, StrokeInput, ToolMode};
use super::worker::{Reply, Request, Worker};
use crate::answers;
use crate::documents::{DocumentId, Documents};
use crate::i18n::Msg;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use styk_doc::{Obj, Value};
use styk_drawing::tiles::TileChange;
use styk_services::input::InputEvent;
use styk_services::{Clock, Spawner};

/// Wet-ink points kept across the strokes on show (a stroke past it shows its newest points and its exact pixels).
pub const MAX_INK_POINTS: usize = 1 << 18;

/// Replies taken from the worker in one turn.
const REPLIES_PER_TURN: usize = 256;

/// One point of wet ink: where, how large, how opaque, in document units, and when its sample was taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkPoint {
    pub x: f64,
    pub y: f64,
    pub radius: f64,
    pub alpha: f32,
    pub time_ns: u64,
}

/// What the stroke's ink waits for before it leaves the stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retire {
    /// The pen is still down.
    Drawing,
    /// The stroke ended; the worker is encoding the cel.
    Encoding,
    /// The commit was made: the ink leaves once a picture of this revision (or a later one) is on show.
    Shown(u64),
}

/// A stroke's wet ink: its colour (straight RGB, the stroke's opacity in `alpha`), whether it erases, and its points,
/// in mirrored paths each a list of points the stage joins.
#[derive(Clone, Debug, PartialEq)]
pub struct InkStroke {
    pub id: u64,
    pub color: [u8; 3],
    pub opacity: f32,
    pub erase: bool,
    pub paths: Vec<Vec<InkPoint>>,
    pub retire: Retire,
}

/// The ink on the stage, for the view: changes whenever `version` does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ink {
    pub version: u64,
    pub strokes: Vec<InkStroke>,
}

/// A stroke from its press until its commit.
struct Stroke {
    id: u64,
    document: DocumentId,
    target: Target,
    erase: bool,
    mapping: Mapping,
    flips: Vec<(bool, bool)>,
}

/// A pixel commit's tiles, for its undo and redo.
struct Record {
    cel: String,
    changes: Arc<Vec<TileChange>>,
}

/// The worker of the cel being painted, with the cel it holds.
struct Loaded {
    document: DocumentId,
    cel: String,
    worker: Worker,
    /// A figure definition the next publication of this cel starts from (the last one published).
    figure: Value,
    revision: f64,
}

/// Measures of the pen path, for the probe and the developer tools.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    /// Samples fed and samples that became ink.
    pub samples: u64,
    pub inked: u64,
    /// Strokes committed, and the last commit's time on the interface thread and the worker's encode time.
    pub commits: u64,
    pub commit_ms: f64,
    pub encode_ms: f64,
    /// Samples the worker refused.
    pub refused: u64,
}

/// What a turn of the stroke path asks of the core.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// The document was changed: a new frame.
    pub committed: bool,
    pub notices: Vec<Msg>,
    /// The person painted with the main colour (for the recent colours).
    pub painted: bool,
    /// The press was a gesture of the drawing tool, not a stroke: the colour pick, the resize, the palette.
    pub actions: Vec<super::stroke_input::Action>,
}

/// What a press needs to begin a stroke: the stage's state now.
pub struct Begin<'a> {
    pub tool: ToolMode,
    pub space_held: bool,
    pub playing: bool,
    pub finger: FingerDraw,
    /// Window pixels to document units, as the stage shows the canvas now (no cel yet).
    pub mapping: Mapping,
    /// The drawing surface's rectangle in window pixels.
    pub region: Option<(f64, f64, f64, f64)>,
    pub layer: Option<&'a str>,
    pub tick: f64,
    pub color: [u8; 3],
    pub tip: &'a super::brush::Tip,
    pub eraser: &'a super::brush::Tip,
    pub curve: [f64; 4],
    pub new_ppu: f64,
    /// The mirror axes in document units (the canvas's centre lines), for those that are on.
    pub mirror_x: Option<f64>,
    pub mirror_y: Option<f64>,
}

pub struct Live {
    spawner: Arc<dyn Spawner>,
    clock: Arc<dyn Clock>,
    waker: super::worker::Waker,
    input: StrokeInput,
    loaded: Option<Loaded>,
    open: Option<Stroke>,
    /// Ended strokes waiting for the worker's blob, oldest first.
    ending: VecDeque<Stroke>,
    /// Changes applied by an undo or redo, waiting for the worker's blob to republish the cel.
    replays: VecDeque<(DocumentId, String)>,
    records: HashMap<u64, Record>,
    next_record: u64,
    ink: Ink,
    curve: super::brush::Curve,
    curve_key: [f64; 4],
    /// The tip of the open stroke, for its ink.
    tip: super::brush::Tip,
    seed: u64,
    stats: Stats,
    commands: Vec<StrokeCommand>,
}

impl Live {
    pub fn new(spawner: Arc<dyn Spawner>, clock: Arc<dyn Clock>, waker: super::worker::Waker) -> Live {
        let seed = clock.now().as_nanos() as u64;
        Live {
            spawner,
            clock,
            waker,
            input: StrokeInput::new(),
            loaded: None,
            open: None,
            ending: VecDeque::new(),
            replays: VecDeque::new(),
            records: HashMap::new(),
            next_record: 1,
            ink: Ink::default(),
            curve: super::brush::Curve::new(super::brush::LINEAR_CURVE),
            curve_key: super::brush::LINEAR_CURVE,
            tip: super::brush::Tip::default(),
            seed,
            stats: Stats::default(),
            commands: Vec::new(),
        }
    }

    pub fn ink(&self) -> &Ink {
        &self.ink
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// A stroke is being drawn, or one is still on its way into the document (`Activity::stroke`).
    pub fn busy(&self) -> bool {
        self.input.active() || self.open.is_some() || !self.ending.is_empty() || !self.replays.is_empty()
    }
    /// The pen is down on the canvas.
    pub fn drawing(&self) -> bool {
        self.input.active()
    }
    /// Records kept for undo and redo.
    pub fn records(&self) -> usize {
        self.records.len()
    }

    fn touch(&mut self) {
        self.ink.version = self.ink.version.wrapping_add(1);
    }

    /// Feeds input events. `begin` describes the stage now; a press resolves its cel through `documents`.
    pub fn feed(&mut self, events: &[InputEvent], begin: &Begin<'_>, documents: &mut Documents, out: &mut Outcome) {
        if begin.curve != self.curve_key {
            self.curve = super::brush::Curve::new(begin.curve);
            self.curve_key = begin.curve;
        }
        for event in events {
            let continue_from = self.input.last_end();
            let context = Context { tool: begin.tool, space_held: begin.space_held, playing: begin.playing, finger: begin.finger, mapping: &begin.mapping, continue_from, region: begin.region };
            let mut commands = std::mem::take(&mut self.commands);
            self.input.feed(event, &context, &mut commands);
            if let InputEvent::Sample(_) = event {
                self.stats.samples += 1;
            }
            for command in commands.drain(..) {
                self.command(command, begin, documents, out);
            }
            self.commands = commands;
        }
    }

    /// Escape: the stroke in progress is discarded.
    pub fn discard(&mut self) {
        let mut commands = Vec::new();
        self.input.discard(&mut commands);
        for command in commands {
            if let StrokeCommand::Cancel { id } = command {
                self.cancel(id);
            }
        }
    }

    /// The window lost focus or the tool changed: the stroke ends and keeps its ink.
    pub fn finish(&mut self) {
        let mut commands = Vec::new();
        self.input.finish(&mut commands);
        for command in commands {
            if let StrokeCommand::End { id } = command {
                self.end(id);
            }
        }
    }

    fn cancel(&mut self, id: u64) {
        if self.open.as_ref().is_some_and(|stroke| stroke.id == id) {
            self.open = None;
            if let Some(loaded) = &self.loaded {
                loaded.worker.command(StrokeCommand::Cancel { id }, &Arc::from(""));
            }
        }
        self.ink.strokes.retain(|stroke| stroke.id != id);
        self.touch();
    }

    fn end(&mut self, id: u64) {
        let Some(stroke) = self.open.take_if(|stroke| stroke.id == id) else { return };
        if let Some(loaded) = &self.loaded {
            loaded.worker.command(StrokeCommand::End { id }, &Arc::from(""));
        }
        if let Some(ink) = self.ink.strokes.iter_mut().find(|ink| ink.id == id) {
            ink.retire = Retire::Encoding;
        }
        self.ending.push_back(stroke);
        self.touch();
    }

    fn command(&mut self, command: StrokeCommand, begin: &Begin<'_>, documents: &mut Documents, out: &mut Outcome) {
        match command {
            StrokeCommand::Begin { id, erase, mapping, modifiers } => match self.begin(id, erase, mapping, begin, documents) {
                Ok(()) => {}
                Err(message) => {
                    // The press stays the input's gesture; nothing reaches the worker, and its samples are dropped.
                    out.notices.push(message);
                    let mut commands = Vec::new();
                    self.input.discard(&mut commands);
                    let _ = modifiers;
                }
            },
            StrokeCommand::Sample { id, x, y, pressure, time_ms, lean } => {
                let Some(stroke) = self.open.as_ref().filter(|stroke| stroke.id == id) else { return };
                if let Some(loaded) = &self.loaded {
                    if !loaded.worker.command(StrokeCommand::Sample { id, x, y, pressure, time_ms, lean }, &Arc::from("")) {
                        self.stats.refused += 1;
                    }
                }
                // The ink of the sample, now: each mirrored path's position in document units.
                let mapped = self.curve.map(pressure);
                let radius = super::brush::dab_radius(&self.tip, mapped);
                let alpha = super::brush::dab_alpha(&self.tip, mapped) as f32;
                let time_ns = (time_ms * 1e6).round() as u64;
                let points: Vec<Option<InkPoint>> = stroke
                    .flips
                    .iter()
                    .map(|flips| {
                        let (cx, cy) = stroke.mapping.cel_point(*flips, (x, y))?;
                        let (wx, wy) = apply(&stroke.mapping.pixel_matrix, cx, cy);
                        Some(InkPoint { x: wx, y: wy, radius, alpha, time_ns })
                    })
                    .collect();
                let total: usize = self.ink.strokes.iter().map(|s| s.paths.iter().map(Vec::len).sum::<usize>()).sum();
                if let Some(ink) = self.ink.strokes.iter_mut().find(|ink| ink.id == id) {
                    for (path, point) in ink.paths.iter_mut().zip(points) {
                        if let Some(point) = point {
                            if total >= MAX_INK_POINTS && !path.is_empty() {
                                path.remove(0);
                            }
                            path.push(point);
                        }
                    }
                    self.stats.inked += 1;
                }
                self.touch();
            }
            StrokeCommand::End { id } => self.end(id),
            StrokeCommand::Cancel { id } => self.cancel(id),
            StrokeCommand::Action(action) => out.actions.push(action),
        }
    }

    fn begin(&mut self, id: u64, erase: bool, mut mapping: Mapping, begin: &Begin<'_>, documents: &mut Documents) -> Result<(), Msg> {
        let document = documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
        let document_id = document.id();
        let layer = begin.layer.ok_or_else(|| Msg::new("errors.editorDrawing.chooseADrawingLayer"))?;
        let answer = match document.read("drawingTarget", &Value::array(vec![Value::str(layer), Value::Num(begin.tick)])) {
            Some(Ok(Some(answer))) => answer,
            Some(Err(error)) => return Err(crate::commands::refusal(&error)),
            _ => return Err(Msg::new("errors.editorDrawing.chooseADrawingLayer")),
        };
        self.seed = self.seed.wrapping_add(1);
        let records = document.records().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
        let target = cel::target(records, layer, begin.tick, &answer, begin.new_ppu, self.seed).ok_or_else(|| Msg::new("errors.drawingController.theDrawingPoseIsUnavailable"))?;
        // The worker of the cel: the one loaded when it holds this cel, else a new one over the cel's published tiles.
        let same = self.loaded.as_ref().is_some_and(|loaded| loaded.document == document_id && loaded.cel == target.cel);
        if !same {
            if !self.ending.is_empty() || !self.replays.is_empty() {
                // The previous cel still has a commit on its way: its worker stays until it is in the document.
                return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
            }
            let worker = Worker::spawn_cel(target.blob.clone(), self.waker.clone(), self.clock.clone(), self.spawner.as_ref()).map_err(|_| Msg::new("errors.drawingController.theDrawingWorkerFailed"))?;
            worker.send(Request::External);
            self.loaded = Some(Loaded { document: document_id, cel: target.cel.clone(), worker, figure: target.figure.clone(), revision: target.revision });
        }
        mapping.pixel_matrix = target.matrix;
        mapping.mirror_x = begin.mirror_x;
        mapping.mirror_y = begin.mirror_y;
        let tip = if erase { begin.eraser } else { begin.tip };
        // The brush's lengths are document units; the worker paints in cel pixels.
        let scale = 1.0 / styk_math::hypot(target.matrix[0], target.matrix[1]).max(1e-9);
        let settings: Arc<str> = tip.settings(scale, begin.color, begin.curve, erase).into();
        let loaded = self.loaded.as_ref().expect("a worker was loaded");
        let modifiers = styk_services::input::Modifiers::NONE;
        if !loaded.worker.command(StrokeCommand::Begin { id, erase, mapping: mapping.clone(), modifiers }, &settings) {
            return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
        }
        self.tip = tip.clone();
        let flips = mapping.paths();
        self.ink.strokes.push(InkStroke { id, color: begin.color, opacity: tip.opacity as f32, erase, paths: vec![Vec::new(); flips.len()], retire: Retire::Drawing });
        self.open = Some(Stroke { id, document: document_id, target, erase, mapping, flips });
        self.touch();
        Ok(())
    }

    /// One turn: the worker's answers. Commits what is ready; retires ink whose picture is on show (`shown`: the revision
    /// of the picture on the stage).
    pub fn poll(&mut self, documents: &mut Documents, session: &mut answers::Session, shown: Option<u64>, out: &mut Outcome) {
        let mut replies = Vec::new();
        if let Some(loaded) = &self.loaded {
            loaded.worker.drain(&mut replies, REPLIES_PER_TURN);
        }
        for reply in replies {
            match reply {
                Reply::Tiles { seq, last, .. } => {
                    if last {
                        if let Some(loaded) = &self.loaded {
                            loaded.worker.ack(seq);
                        }
                    }
                }
                Reply::Encoded { stroke: Some(id), changes, blob, bounds, encode_ms } => {
                    self.stats.encode_ms = encode_ms;
                    let Some(at) = self.ending.iter().position(|stroke| stroke.id == id) else { continue };
                    let stroke = self.ending.remove(at).expect("found");
                    let changes = changes.unwrap_or_default();
                    self.commit(stroke, changes, &blob, bounds, documents, session, out);
                }
                Reply::Encoded { stroke: None, blob, bounds, .. } => {
                    if let Some((document, cel)) = self.replays.pop_front() {
                        self.republish(document, &cel, &blob, bounds, documents, session);
                        out.committed = true;
                    }
                }
                Reply::Cancelled { stroke, .. } => {
                    self.ending.retain(|s| s.id != stroke);
                    self.ink.strokes.retain(|s| s.id != stroke);
                    self.touch();
                }
                Reply::Failed { stroke, message, .. } => {
                    self.ending.retain(|s| s.id != stroke);
                    self.open.take_if(|s| s.id == stroke);
                    self.ink.strokes.retain(|s| s.id != stroke);
                    self.touch();
                    out.notices.push(Msg::owned(message));
                }
                Reply::EncodeFailed { stroke, message } => {
                    if let Some(id) = stroke {
                        self.ending.retain(|s| s.id != id);
                        self.ink.strokes.retain(|s| s.id != id);
                        self.touch();
                    }
                    out.notices.push(Msg::owned(message));
                }
                _ => {}
            }
        }
        // Ink whose stroke is in the picture on show leaves now.
        if let Some(shown) = shown {
            let before = self.ink.strokes.len();
            self.ink.strokes.retain(|ink| !matches!(ink.retire, Retire::Shown(revision) if shown >= revision));
            if self.ink.strokes.len() != before {
                self.touch();
            }
        }
        if std::mem::take(&mut session.drawing_retired) {
            self.prune(documents);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(&mut self, stroke: Stroke, changes: Arc<Vec<TileChange>>, blob: &[u8], bounds: Option<[i64; 4]>, documents: &mut Documents, session: &mut answers::Session, out: &mut Outcome) {
        let started = self.clock.now();
        if changes.is_empty() {
            // The stroke changed no pixel (a tap off the cel's reach): nothing to record.
            self.ink.strokes.retain(|ink| ink.id != stroke.id);
            self.touch();
            return;
        }
        let record = self.next_record;
        self.next_record += 1;
        let bytes = styk_drawing::history::history_pixel_bytes(&changes) as f64;
        let mut pixels = Obj::new();
        pixels.set("record", Value::Num(record as f64));
        pixels.set("bytes", Value::Num(bytes));
        let label = if stroke.erase { "Erase" } else { "Brush stroke" };
        let args = [stroke.target.commit_target(), Value::object(pixels), Value::str(label)];
        let committed = answers::call(documents, stroke.document, "commitDrawingPixels", &args, session);
        match committed {
            Ok(_) => {
                self.records.insert(record, Record { cel: stroke.target.cel.clone(), changes: changes.clone() });
                let revision = self.loaded.as_ref().map_or(stroke.target.revision, |loaded| loaded.revision) + 1.0;
                let base = self.loaded.as_ref().filter(|loaded| loaded.cel == stroke.target.cel).map_or(stroke.target.figure.clone(), |loaded| loaded.figure.clone());
                let figure = Target::published(&base, blob, bounds, revision);
                let _ = answers::call(documents, stroke.document, "@publishCel", &[Value::str(&stroke.target.cel), figure.clone()], session);
                if let Some(loaded) = self.loaded.as_mut().filter(|loaded| loaded.cel == stroke.target.cel) {
                    loaded.figure = figure;
                    loaded.revision = revision;
                }
                let at = documents.get(stroke.document).map_or(0, |document| document.revision());
                if let Some(ink) = self.ink.strokes.iter_mut().find(|ink| ink.id == stroke.id) {
                    ink.retire = Retire::Shown(at);
                }
                out.committed = true;
                out.painted |= !stroke.erase;
                self.stats.commits += 1;
            }
            Err(message) => {
                // The session refused the commit: the cel's worker gives the stroke back, so it holds what the document does.
                if let Some(loaded) = &self.loaded {
                    loaded.worker.send(Request::Apply { changes, after: false });
                    self.replays.push_back((stroke.document, stroke.target.cel.clone()));
                }
                self.ink.strokes.retain(|ink| ink.id != stroke.id);
                out.notices.push(message);
            }
        }
        self.stats.commit_ms = self.clock.now().saturating_sub(started).as_secs_f64() * 1000.0;
        self.touch();
    }

    fn republish(&mut self, document: DocumentId, cel: &str, blob: &[u8], bounds: Option<[i64; 4]>, documents: &mut Documents, session: &mut answers::Session) {
        let Some(loaded) = self.loaded.as_mut().filter(|loaded| loaded.cel == cel) else { return };
        // The definition as the document holds it now (an undo may have taken the cel away: then nothing is published).
        let Some(current) = documents.get(document).and_then(|d| d.records().ok()).and_then(|records| cel::figure_of(records, cel)) else { return };
        let revision = loaded.revision + 1.0;
        let figure = Target::published(&current, blob, bounds, revision);
        if answers::call(documents, document, "@publishCel", &[Value::str(cel), figure.clone()], session).is_ok() {
            loaded.figure = figure;
            loaded.revision = revision;
        }
    }

    /// Before the session's undo (`redo == false`) or after its redo: the pixel commits that entry holds, applied to their cel.
    /// Returns false when a commit's record is gone (the entry is then left to the session alone).
    pub fn replay(&mut self, documents: &mut Documents, redo: bool) -> bool {
        let Some(document) = documents.active() else { return true };
        let id = document.id();
        let steps = match document.read("drawingReplay", &Value::array(vec![Value::Bool(redo)])) {
            Some(Ok(Some(steps))) => steps,
            _ => return true,
        };
        let Some(steps) = steps.elements() else { return true };
        let mut all = true;
        for step in steps {
            let Some(cel) = step.get("celId").and_then(Value::as_str).map(str::to_string) else { continue };
            let Some(record) = step.get("record").and_then(Value::as_f64).map(|r| r as u64) else { continue };
            let Some(changes) = self.records.get(&record).filter(|r| r.cel == cel).map(|r| r.changes.clone()) else {
                all = false;
                continue;
            };
            // The cel's worker: the loaded one, else one over the cel as the document publishes it.
            if !self.loaded.as_ref().is_some_and(|loaded| loaded.document == id && loaded.cel == cel) {
                let records = documents.get(id).and_then(|d| d.records().ok());
                let figure = records.and_then(|records| cel::figure_of(records, &cel));
                let blob = figure.as_ref().and_then(|f| f.get("image_assets")).and_then(|a| a.item(0)).and_then(|a| a.get("styk_tiles").and_then(Value::payload_bytes));
                let revision = figure.as_ref().and_then(|f| f.path(&["_styk", "drawing", "revision"])).and_then(Value::as_f64).unwrap_or(0.0);
                let Ok(worker) = Worker::spawn_cel(blob, self.waker.clone(), self.clock.clone(), self.spawner.as_ref()) else { return false };
                worker.send(Request::External);
                self.loaded = Some(Loaded { document: id, cel: cel.clone(), worker, figure: figure.unwrap_or(Value::Null), revision });
            }
            if let Some(loaded) = &self.loaded {
                loaded.worker.send(Request::Apply { changes, after: redo });
                self.replays.push_back((id, cel));
            }
        }
        all
    }

    /// The session retired history entries: the records it no longer names go.
    fn prune(&mut self, documents: &Documents) {
        let Some(document) = documents.active() else { return };
        let Some(Ok(Some(refs))) = document.read("drawingRefs", &Value::Null) else { return };
        let kept: std::collections::HashSet<u64> = refs.get("records").and_then(Value::elements).map(|records| records.into_iter().filter_map(|r| r.as_f64()).map(|r| r as u64).collect()).unwrap_or_default();
        self.records.retain(|record, _| kept.contains(record));
    }

    /// The document closed or changed under the stroke: everything here lets go.
    pub fn reset(&mut self) {
        self.discard();
        self.open = None;
        self.ending.clear();
        self.replays.clear();
        self.records.clear();
        self.loaded = None;
        self.ink.strokes.clear();
        self.touch();
    }
}
