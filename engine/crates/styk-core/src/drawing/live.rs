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

mod selection;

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
use styk_services::input::{InputEvent, Modifiers, PenSample, Phase, Tool as Device};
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
    /// The history entry's name.
    label: &'static str,
}

/// Android may revoke an accepted contact after pressure samples have already arrived. A shape is only
/// previewed, and a fill is kept as a tap on the original seed, until the same pointer releases.
struct PrimitiveContact {
    pointer: u32,
    device: Device,
    document: DocumentId,
    lineage: u64,
    revision: u64,
    layer: Option<String>,
    tick: f64,
    mapping: Mapping,
    start: (f64, f64),
    fill: Option<(f64, f64, f64)>,
}

impl PrimitiveContact {
    fn current(&self, begin: &Begin<'_>, documents: &Documents) -> bool {
        !begin.playing && !begin.space_held && begin.tick == self.tick && self.layer.as_deref() == begin.layer
            && self.mapping == begin.mapping && documents.active().is_some_and(|doc| {
                doc.id() == self.document && doc.lineage() == self.lineage
                    && doc.view().is_ok_and(|view| view.revision == self.revision)
            })
    }
}

/// A shape being dragged out: where it began and ends, in window pixels.
struct ShapeDrag {
    stroke: Stroke,
    kind: super::studio::ShapeKind,
    fill: Option<[f64; 4]>,
    start: (f64, f64),
    end: (f64, f64),
    constrain: bool,
    settings: Arc<str>,
}

/// Identities of the gestures that are not pen strokes (fills, shapes): far above the stroke input's own.
const GESTURE_IDS: u64 = 1 << 48;

/// A pixel commit's tiles, for its undo and redo.
struct Record {
    cel: String,
    changes: Arc<Vec<TileChange>>,
    /// For the stroke that migrated a version 1 cel: the old cel's pixels, which a worker made for its redo starts from
    /// (the migrated cel the redo puts back holds no tiles until this stroke's are published).
    seed: Option<cel::Source>,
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
    shape: Option<ShapeDrag>,
    primitive: Option<PrimitiveContact>,
    pixels: selection::PixelState,
    clipboard: Option<(u64, super::pixels::Selection)>,
    next_gesture: u64,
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
            shape: None,
            primitive: None,
            pixels: selection::PixelState::default(),
            clipboard: None,
            next_gesture: GESTURE_IDS,
        }
    }

    pub(super) fn set_revocable(&mut self, yes: bool) { self.input.set_revocable(yes); }

    pub(super) fn admits(&self, sample: &PenSample, finger: FingerDraw) -> bool { self.input.admitted(sample, finger) }

    /// The release is owned by a pointer and its tool, not by the last sample in an Android MotionEvent.
    pub(super) fn primitive_input(
        &mut self, events: &[InputEvent], begin: &Begin<'_>, documents: &mut Documents,
        studio: &super::studio::Studio, canvas: [u32; 2],
    ) -> Result<(), Msg> {
        let fill = studio.tool() == super::studio::Tool::Fill;
        for event in events {
            self.input.observe_contact(event);
            let sample = match event {
                InputEvent::Sample(sample) if sample.phase == Phase::Hover => continue,
                InputEvent::Sample(sample) => sample,
                InputEvent::Interrupted { pointer, .. } => {
                    if self.primitive.as_ref().is_some_and(|p| p.pointer == *pointer) { self.discard(); }
                    continue;
                }
                InputEvent::Overflowed { .. } => {
                    self.discard();
                    continue;
                }
            };
            let at = (sample.x, sample.y);
            let shift = sample.modifiers.contains(Modifiers::SHIFT);
            if let Some(contact) = &self.primitive
                && (contact.pointer != sample.pointer || contact.device != sample.tool)
            {
                if sample.phase == Phase::Down && contact.device == Device::Touch { self.discard(); }
                continue;
            }
            if !at.0.is_finite() || !at.1.is_finite() {
                self.discard();
                continue;
            }
            if sample.phase == Phase::Down {
                if begin.playing || begin.space_held || !self.input.admitted(sample, begin.finger)
                    || begin.region.is_some_and(|(l, t, r, b)| !(l..r).contains(&at.0) || !(t..b).contains(&at.1)) { continue; }
                if self.busy() { return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")); }
                let Some(document) = documents.active() else { continue };
                let contact = PrimitiveContact {
                    pointer: sample.pointer, device: sample.tool, document: document.id(), lineage: document.lineage(),
                    revision: document.view().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?.revision,
                    layer: begin.layer.map(str::to_owned), tick: begin.tick, mapping: begin.mapping.clone(), start: at,
                    fill: fill.then(|| studio.fill_options()),
                };
                if !fill {
                    self.shape(Phase::Down, at, shift, studio.shape_kind(), studio.fill_shape(), begin, documents)?;
                }
                self.primitive = Some(contact);
                continue;
            }
            let Some(contact) = self.primitive.as_ref() else { continue };
            if sample.phase == Phase::Move {
                if !fill { self.shape(Phase::Move, at, shift, studio.shape_kind(), studio.fill_shape(), begin, documents)?; }
                continue;
            }
            if sample.phase != Phase::Up { continue; }
            if contact.fill.is_some() != fill || !contact.current(begin, documents) {
                self.discard();
                continue;
            }
            let Some(contact) = self.primitive.take() else { continue };
            if let Some((tolerance, gap, expansion)) = contact.fill {
                self.fill(contact.start, begin, documents, tolerance, gap, expansion, canvas)?;
            } else {
                self.shape(Phase::Up, at, shift, studio.shape_kind(), studio.fill_shape(), begin, documents)?;
            }
        }
        Ok(())
    }

    /// Resolves real sheet identities at the point they are needed: on press for an existing layer, or
    /// at first commit for a new one. The two paths use the same pose, object and cel code.
    fn target(documents: &Documents, layer: &str, tick: f64, ppu: f64, seed: u64) -> Result<Target, Msg> {
        let document = documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
        let answer = match document.read("drawingTarget", &Value::array(vec![Value::str(layer), Value::Num(tick)])) {
            Some(Ok(Some(answer))) => answer,
            Some(Err(error)) => return Err(crate::commands::refusal(&error)),
            _ => return Err(Msg::new("errors.editorDrawing.chooseADrawingLayer")),
        };
        let records = document.records().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
        cel::target(records, layer, tick, &answer, ppu, seed).ok_or_else(|| Msg::new("errors.drawingController.theDrawingPoseIsUnavailable"))
    }

    /// The cel a gesture at `begin` paints, its worker loaded.
    fn prepare(&mut self, begin: &Begin<'_>, documents: &mut Documents) -> Result<(DocumentId, Target), Msg> {
        let document = documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
        let document_id = document.id();
        self.seed = self.seed.wrapping_add(1);
        let target = match begin.layer {
            Some(layer) => Self::target(documents, layer, begin.tick, begin.new_ppu, self.seed)?,
            None => {
                let records = document.records().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
                Target::pending(records, begin.tick, begin.new_ppu, self.seed)
                    .ok_or_else(|| Msg::new("errors.drawingController.theDrawingPoseIsUnavailable"))?
            }
        };
        self.load_cel(document_id, &target)?;
        Ok((document_id, target))
    }

    fn load_cel(&mut self, document_id: DocumentId, target: &Target) -> Result<(), Msg> {
        let same = self.loaded.as_ref().is_some_and(|loaded| loaded.document == document_id && loaded.cel == target.cel);
        if !same {
            if !self.ending.is_empty() || !self.replays.is_empty() {
                // The previous cel still has a commit on its way: its worker stays until it is in the document.
                return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
            }
            let worker = Worker::spawn_cel(target.source.clone(), self.waker.clone(), self.clock.clone(), self.spawner.as_ref()).map_err(|_| Msg::new("errors.drawingController.theDrawingWorkerFailed"))?;
            worker.send(Request::External);
            self.loaded = Some(Loaded { document: document_id, cel: target.cel.clone(), worker, figure: target.figure.clone(), revision: target.revision });
        }
        Ok(())
    }

    /// A fill at window pixel `at` (`floodTiles` on the cel), committed like a stroke.
    #[allow(clippy::too_many_arguments)]
    pub fn fill(&mut self, at: (f64, f64), begin: &Begin<'_>, documents: &mut Documents, tolerance: f64, gap: f64, expansion: f64, canvas: [u32; 2]) -> Result<(), Msg> {
        if self.busy() {
            return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
        }
        let (document, target) = self.prepare(begin, documents)?;
        let mut mapping = begin.mapping.clone();
        mapping.pixel_matrix = target.matrix;
        let (x, y) = mapping.cel_point((false, false), at).ok_or_else(|| Msg::new("errors.drawingModel.setANonzeroDrawingScaleBeforePainting"))?;
        // The fill's reach: the canvas and the cel's own pixels, in cel pixels (independent of the zoom).
        let mut bounds = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
        let mut grow = |px: f64, py: f64| {
            bounds = [bounds[0].min(px.floor() as i64), bounds[1].min(py.floor() as i64), bounds[2].max(px.ceil() as i64), bounds[3].max(py.ceil() as i64)];
        };
        for (cx, cy) in [(0.0, 0.0), (f64::from(canvas[0]), 0.0), (0.0, f64::from(canvas[1])), (f64::from(canvas[0]), f64::from(canvas[1]))] {
            if let Some((px, py)) = super::mapping::inverse_point(&target.matrix, cx, cy) {
                grow(px, py);
            }
        }
        if let Some(b) = target.figure.path(&["_styk", "drawing", "bounds"]).filter(|b| b.is_object()) {
            let n = |k: &str| b.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            grow(n("x"), n("y"));
            grow(n("x") + n("width"), n("y") + n("height"));
        }
        grow(x, y);
        let rect = [bounds[0] - 64, bounds[1] - 64, bounds[2] - bounds[0] + 128, bounds[3] - bounds[1] + 128];
        let id = self.next_gesture;
        self.next_gesture += 1;
        let color = [f64::from(begin.color[0]), f64::from(begin.color[1]), f64::from(begin.color[2]), (begin.tip.opacity * 255.0).round()];
        if !self.loaded.as_ref().is_some_and(|loaded| {
            loaded.worker.send(Request::Fill { id, x, y, color, tolerance, expansion, gap, bounds: rect })
        }) { return Err(Msg::new("errors.drawingController.theDrawingWorkerFailed")); }
        self.ending.push_back(Stroke { id, document, target, erase: false, mapping, flips: Vec::new(), label: "Fill" });
        Ok(())
    }

    /// A shape (line, rectangle, ellipse) dragged from a press to its release: its ink follows the drag, and the release
    /// commits a single outline or a solid interior. Shift makes 45° lines, squares and circles.
    #[allow(clippy::too_many_arguments)]
    pub fn shape(&mut self, phase: styk_services::input::Phase, at: (f64, f64), constrain: bool, kind: super::studio::ShapeKind, filled: bool, begin: &Begin<'_>, documents: &mut Documents) -> Result<(), Msg> {
        use styk_services::input::Phase;
        match phase {
            Phase::Down => {
                if self.busy() || self.shape.is_some() {
                    return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
                }
                let (document, target) = self.prepare(begin, documents)?;
                let mut mapping = begin.mapping.clone();
                mapping.pixel_matrix = target.matrix;
                mapping.mirror_x = None;
                mapping.mirror_y = None;
                let scale = 1.0 / styk_math::hypot(target.matrix[0], target.matrix[1]).max(1e-9);
                let settings: Arc<str> = begin.tip.settings(scale, begin.color, begin.curve, false).into();
                let id = self.next_gesture;
                self.next_gesture += 1;
                self.tip = begin.tip.clone();
                self.ink.strokes.push(InkStroke { id, color: begin.color, opacity: begin.tip.opacity as f32, erase: false, paths: vec![Vec::new()], retire: Retire::Drawing });
                let stroke = Stroke { id, document, target, erase: false, mapping, flips: vec![(false, false)], label: "Shape" };
                let [r, g, b] = begin.color.map(f64::from);
                let fill = (filled && kind != super::studio::ShapeKind::Line)
                    .then_some([r, g, b, (begin.tip.opacity * 255.).round()]);
                self.shape = Some(ShapeDrag { stroke, kind, fill, start: at, end: at, constrain, settings });
                self.shape_ink();
            }
            Phase::Move | Phase::Hover => {
                if let Some(drag) = self.shape.as_mut() {
                    drag.end = at;
                    drag.constrain = constrain;
                    self.shape_ink();
                }
            }
            Phase::Up => {
                let Some(mut drag) = self.shape.take() else { return Ok(()) };
                drag.end = at;
                drag.constrain = constrain;
                let id = drag.stroke.id;
                if let Some(color) = drag.fill {
                    let points = shape_vertices(drag.kind, drag.start, drag.end, drag.constrain)
                        .into_iter().map(|window| drag.stroke.mapping.cel_point((false, false), window)).collect::<Option<Vec<_>>>();
                    let sent = points.is_some_and(|points| self.loaded.as_ref().is_some_and(|loaded| {
                        loaded.worker.send(Request::FillShape { id, points, color })
                    }));
                    if !sent {
                        self.ink.strokes.retain(|ink| ink.id != id);
                        self.touch();
                        return Err(Msg::new("errors.drawingController.theDrawingWorkerFailed"));
                    }
                } else if let Some(loaded) = &self.loaded {
                    let points = outline(drag.kind, drag.start, drag.end, drag.constrain);
                    let modifiers = styk_services::input::Modifiers::NONE;
                    loaded.worker.command(StrokeCommand::Begin { id, erase: false, mapping: drag.stroke.mapping.clone(), modifiers }, &drag.settings);
                    for (index, (x, y)) in points.iter().enumerate() {
                        loaded.worker.command(StrokeCommand::Sample { id, x: *x, y: *y, pressure: 1.0, time_ms: index as f64, lean: None }, &drag.settings);
                    }
                    loaded.worker.command(StrokeCommand::End { id }, &drag.settings);
                }
                if let Some(ink) = self.ink.strokes.iter_mut().find(|ink| ink.id == id) {
                    ink.retire = Retire::Encoding;
                }
                self.ending.push_back(drag.stroke);
                self.touch();
            }
        }
        Ok(())
    }

    /// The shape's ink: its outline as points of the brush at full pressure.
    fn shape_ink(&mut self) {
        let Some(drag) = &self.shape else { return };
        let radius = super::brush::dab_radius(&self.tip, 1.0);
        let alpha = super::brush::dab_alpha(&self.tip, 1.0) as f32;
        let points: Vec<InkPoint> = outline(drag.kind, drag.start, drag.end, drag.constrain)
            .into_iter()
            .filter_map(|window| {
                let (cx, cy) = drag.stroke.mapping.cel_point((false, false), window)?;
                let (x, y) = apply(&drag.stroke.mapping.pixel_matrix, cx, cy);
                Some(InkPoint { x, y, radius, alpha, time_ns: 0 })
            })
            .collect();
        let id = drag.stroke.id;
        if let Some(ink) = self.ink.strokes.iter_mut().find(|ink| ink.id == id) {
            ink.paths = vec![points];
        }
        self.touch();
    }

    /// A shape is being dragged out.
    pub fn shaping(&self) -> bool {
        self.shape.is_some()
    }

    pub fn ink(&self) -> &Ink {
        &self.ink
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    /// A stroke is being drawn, or one is still on its way into the document (`Activity::stroke`).
    pub fn busy(&self) -> bool {
        self.primitive.is_some() || self.input.active() || self.shaping() || self.pixels.busy() || self.open.is_some() || !self.ending.is_empty() || !self.replays.is_empty()
    }
    /// The pen is down on the canvas.
    pub fn drawing(&self) -> bool {
        self.primitive.is_some() || self.input.active() || self.shaping() || self.pixels.drawing()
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
        self.primitive = None;
        self.pixels.finish_drag();
        if let Some(drag) = self.shape.take() {
            self.ink.strokes.retain(|stroke| stroke.id != drag.stroke.id);
            self.touch();
        }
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
        // An outline that was never released is only a preview, not a committed brush stroke.
        if self.primitive.is_some() || self.shaping() { self.discard(); }
        self.pixels.finish_drag();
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
        // The worker of the cel: the one loaded when it holds this cel, else a new one over the cel's published tiles.
        let (document_id, target) = self.prepare(begin, documents)?;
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
        self.open = Some(Stroke { id, document: document_id, target, erase, mapping, flips, label: if erase { "Erase" } else { "Brush stroke" } });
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
                Reply::PixelMask { token, result } => {
                    self.pixels.answered(token, result, out);
                    self.touch();
                }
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

    /// Nothing enters history until there are actual painted pixels. A first stroke and the layer it
    /// needs are a single undo entry. Never roll back by undoing an unrelated earlier command.
    fn record(stroke: &mut Stroke, pixels: Value, documents: &mut Documents, session: &mut answers::Session) -> Result<Option<Msg>, Msg> {
        let publish = |target: &Target, documents: &mut Documents, session: &mut answers::Session| {
            let args = [target.commit_target(), pixels, Value::str(stroke.label)];
            answers::call(documents, stroke.document, "commitDrawingPixels", &args, session).map(drop)
        };
        let Some(seed) = stroke.target.pending_layer else {
            return publish(&stroke.target, documents, session).map(|()| None);
        };
        if !documents.active().is_some_and(|doc| doc.id() == stroke.document) {
            return Err(Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"));
        }
        answers::call(documents, stroke.document, "beginBatch", &[Value::str(stroke.label)], session)?;
        let result = (|| {
            let (layer, notice) = super::paint_layer(documents, session, None, stroke.target.tick)?;
            let target = Self::target(documents, &layer, stroke.target.tick, stroke.target.ppu, seed)?;
            if !target.created || target.cel != stroke.target.cel {
                return Err(Msg::new("errors.editorDrawing.theDrawingExposureChangedBeforeTheEditFinished"));
            }
            publish(&target, documents, session)?;
            answers::call(documents, stroke.document, "endBatch", &[], session)?;
            stroke.target = target;
            Ok(Some(notice))
        })();
        if result.is_err() {
            let _ = answers::call(documents, stroke.document, "abortBatch", &[], session);
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(&mut self, mut stroke: Stroke, changes: Arc<Vec<TileChange>>, blob: &Arc<[u8]>, bounds: Option<[i64; 4]>, documents: &mut Documents, session: &mut answers::Session, out: &mut Outcome) {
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
        let committed = Self::record(&mut stroke, Value::object(pixels), documents, session);
        match committed {
            Ok(created) => {
                if let Some(notice) = created {
                    // Before the commit the worker's cel was provisional. Use the allocated figure type
                    // from now on, including when publishing the first tile blob.
                    if let Some(loaded) = self.loaded.as_mut().filter(|loaded| loaded.cel == stroke.target.cel) {
                        loaded.figure = stroke.target.figure.clone();
                    }
                    out.notices.push(notice);
                }
                let seed = stroke.target.migrated_from.as_ref().map(|_| stroke.target.source.clone());
                self.records.insert(record, Record { cel: stroke.target.cel.clone(), changes: changes.clone(), seed });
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

    fn republish(&mut self, document: DocumentId, cel: &str, blob: &Arc<[u8]>, bounds: Option<[i64; 4]>, documents: &mut Documents, session: &mut answers::Session) {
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
        self.deselect();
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
            let Some((changes, seed)) = self.records.get(&record).filter(|r| r.cel == cel).map(|r| (r.changes.clone(), r.seed.clone())) else {
                all = false;
                continue;
            };
            // The cel's worker: the loaded one, else one over the cel as the document publishes it (a migrated cel that has
            // no tiles yet starts from the version 1 pixels it was made from).
            if !self.loaded.as_ref().is_some_and(|loaded| loaded.document == id && loaded.cel == cel) {
                let records = documents.get(id).and_then(|d| d.records().ok());
                let figure = records.and_then(|records| cel::figure_of(records, &cel));
                let source = match (figure.as_ref().map_or(cel::Source::Blank, cel::source), seed) {
                    (cel::Source::Blank, Some(seed)) => seed,
                    (source, _) => source,
                };
                let revision = figure.as_ref().and_then(|f| f.path(&["_styk", "drawing", "revision"])).and_then(Value::as_f64).unwrap_or(0.0);
                let Ok(worker) = Worker::spawn_cel(source, self.waker.clone(), self.clock.clone(), self.spawner.as_ref()) else { return false };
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
        self.deselect();
        self.clipboard = None;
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

/// A shape's outline in window pixels, a point every 1.5 pixels (today's dense outline samples): a line, a rectangle's
/// four sides closed, an ellipse of 128 segments. `constrain` snaps a line to 45 degrees and makes squares and circles.
pub fn shape_vertices(kind: super::studio::ShapeKind, start: (f64, f64), end: (f64, f64), constrain: bool) -> Vec<(f64, f64)> {
    use super::studio::ShapeKind;
    let (mut dx, mut dy) = (end.0 - start.0, end.1 - start.1);
    if constrain {
        match kind {
            ShapeKind::Line => {
                let length = styk_math::hypot(dx, dy);
                let step = std::f64::consts::FRAC_PI_4;
                let angle = (styk_math::atan2(dy, dx) / step).round() * step;
                dx = styk_math::cos(angle) * length;
                dy = styk_math::sin(angle) * length;
            }
            _ => {
                let side = dx.abs().max(dy.abs());
                dx = side.copysign(dx);
                dy = side.copysign(dy);
            }
        }
    }
    let corners: Vec<(f64, f64)> = match kind {
        ShapeKind::Line => vec![start, (start.0 + dx, start.1 + dy)],
        ShapeKind::Rectangle => vec![start, (start.0 + dx, start.1), (start.0 + dx, start.1 + dy), (start.0, start.1 + dy), start],
        ShapeKind::Ellipse => {
            let (cx, cy, rx, ry) = (start.0 + dx / 2.0, start.1 + dy / 2.0, dx.abs() / 2.0, dy.abs() / 2.0);
            (0..=128)
                .map(|i| {
                    let a = f64::from(i) / 128.0 * std::f64::consts::TAU;
                    (cx + rx * styk_math::cos(a), cy + ry * styk_math::sin(a))
                })
                .collect()
        }
    };
    corners
}

fn outline(kind: super::studio::ShapeKind, start: (f64, f64), end: (f64, f64), constrain: bool) -> Vec<(f64, f64)> {
    let corners = shape_vertices(kind, start, end, constrain);
    let mut out = vec![corners[0]];
    for pair in corners.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        // Bounded even when a device sends an extreme coordinate after pointer capture leaves the stage.
        let limit = (8192 / (corners.len() - 1)).max(1) as f64;
        let steps = (styk_math::hypot(b.0 - a.0, b.1 - a.1) / 1.5).ceil().clamp(1.0, limit) as usize;
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::studio::ShapeKind;

    #[test]
    fn a_shapes_outline_is_dense_closed_and_constrained() {
        let line = outline(ShapeKind::Line, (0.0, 0.0), (30.0, 3.0), false);
        assert_eq!(line.len(), 22);
        assert!(line.windows(2).all(|w| styk_math::hypot(w[1].0 - w[0].0, w[1].1 - w[0].1) <= 1.5 + 1e-9));
        let snapped = outline(ShapeKind::Line, (0.0, 0.0), (30.0, 3.0), true);
        assert!(snapped.last().unwrap().1.abs() < 1e-9, "Shift snaps a near-flat line to 0 degrees");
        let square = outline(ShapeKind::Rectangle, (0.0, 0.0), (20.0, 10.0), true);
        assert_eq!(square.first(), square.last(), "a rectangle closes");
        assert!(square.iter().any(|p| (p.1 - 20.0).abs() < 1e-9), "Shift makes a square");
        let circle = outline(ShapeKind::Ellipse, (0.0, 0.0), (40.0, 20.0), false);
        assert!(circle.iter().all(|p| ((p.0 - 20.0) / 20.0).powi(2) + ((p.1 - 10.0) / 10.0).powi(2) <= 1.0 + 1e-6));
    }
}
