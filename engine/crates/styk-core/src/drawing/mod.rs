//! Drawing input, from pointer samples to tiles (`docs/native/input.md`), and the Draw workspace (`docs/native/draw.md`).
//!
//! - [`mapping`]: window pixels to cel pixels, in the order the JavaScript drawing controller does it.
//! - [`stroke_input`]: today's rules over input events (de-duplication, pressure floor, tilt lean, eraser, barrel, palm
//!   rejection, slop, the queue bound, modifiers, interruption) as a state machine that emits stroke commands.
//! - [`wet`]: which dabs the wet-ink preview shows, and the rule that retires them with their tiles.
//! - [`worker`]: the drawing worker thread that turns stroke commands into dabs and tiles.
//! - [`brush`]: a tip's settings, the presets and the pressure curve; [`studio`]: the Draw workspace's tools, tips,
//!   colours and view models; [`cel`]: the cel a stroke paints; [`live`]: the stroke from the pen to the document, with
//!   its wet ink on the stage.

pub mod mapping;
pub mod stroke_input;
pub mod tile_sync;
pub mod wet;
pub mod worker;

pub mod brush;
pub mod cel;
pub mod live;
pub mod pixels;
pub mod studio;

pub mod pad;
pub mod probe;

use crate::answers;
use crate::documents::Documents;
use crate::i18n::Msg;
use std::sync::Arc;
use styk_services::input::{InputEvent, InputQueue, PenButtons, PenSample, Phase, Tool as Device};

/// The Draw workspace: its state, the stroke in progress and the pen's queue.
pub struct Draw {
    studio: studio::Studio,
    live: Option<live::Live>,
    /// The platform's pen, touch and mouse samples for the window, when a source is attached. Without one (a headless
    /// run, a platform with no source yet) the stage's pointer events are the samples.
    queue: Option<InputQueue>,
    clock: Option<Arc<dyn styk_services::Clock>>,
    events: Vec<InputEvent>,
    /// Settings › Interface › Draw with a finger, as the touch interface makes it (`stage::touch::finger_draws`).
    finger: stroke_input::FingerDraw,
    /// Some platforms can revoke a palm after Down. Do not materialize its layer until a stroke commits.
    defer_first_layer: bool,
}

impl Default for Draw {
    fn default() -> Draw {
        Draw { studio: studio::Studio::default(), live: None, queue: None, clock: None, events: Vec::new(), finger: stroke_input::FingerDraw::Auto, defer_first_layer: false }
    }
}

/// What the stage is now, for a press: where the canvas lies and what the person holds.
pub struct Stage {
    pub viewport: crate::stage::Viewport,
    pub view: crate::stage::View,
    pub canvas: [u32; 2],
    pub space_held: bool,
    pub playing: bool,
    pub tick: f64,
    /// The active layer and whether it is a visible, unlocked drawing layer.
    pub layer: Option<(String, bool)>,
    /// The topmost visible, unlocked drawing layer and its name, for a press on a layer that cannot be painted.
    pub fallback: Option<(String, String)>,
}

/// What a turn of Draw asks of the core.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub committed: bool,
    pub notices: Vec<Msg>,
    /// Draw's own state changed: the views read it again.
    pub changed: bool,
}

impl Draw {
    pub fn start(&mut self, spawner: Arc<dyn styk_services::Spawner>, clock: Arc<dyn styk_services::Clock>, wake: worker::Waker) {
        self.clock = Some(clock.clone());
        self.live = Some(live::Live::new(spawner, clock, wake));
    }

    pub fn studio(&self) -> &studio::Studio {
        &self.studio
    }
    pub fn studio_mut(&mut self) -> &mut studio::Studio {
        &mut self.studio
    }
    /// The ink of the strokes in progress, for the stage's render pass.
    pub fn ink(&self) -> Option<&live::Ink> {
        self.live.as_ref().map(live::Live::ink)
    }
    pub fn stats(&self) -> live::Stats {
        self.live.as_ref().map(live::Live::stats).unwrap_or_default()
    }
    /// A stroke is down or still on its way into the document.
    pub fn busy(&self) -> bool {
        self.live.as_ref().is_some_and(live::Live::busy)
    }
    pub fn drawing(&self) -> bool {
        self.live.as_ref().is_some_and(live::Live::drawing)
    }

    /// The platform's input queue: from now on samples come from it and the stage's pointer events no longer paint.
    pub fn set_queue(&mut self, queue: InputQueue) {
        self.queue = Some(queue);
    }
    pub fn has_queue(&self) -> bool {
        self.queue.is_some()
    }

    /// Settings › Interface › Draw with a finger for the strokes from now on: `Auto` draws with a finger until a pen is
    /// used (the touch interface's default), `Never` leaves a finger to pan, `Always` draws with it.
    pub fn set_finger(&mut self, finger: stroke_input::FingerDraw) {
        self.finger = finger;
    }

    /// The tool paints a press on the canvas.
    pub fn paints(&self) -> bool {
        self.studio.tool().paints() || matches!(self.studio.tool(), studio::Tool::Select | studio::Tool::Transform)
    }

    pub fn clipboard_token(&self) -> Option<u64> { self.live.as_ref()?.clipboard_token() }
    pub(crate) fn has_mask(&self) -> bool { self.live.as_ref().is_some_and(live::Live::has_mask) }

    pub(crate) fn has_anchor(&self) -> bool { self.live.as_ref().is_some_and(live::Live::has_anchor) }

    pub(crate) fn deselect(&mut self) {
        if let Some(live) = &mut self.live { live.deselect(); }
    }

    pub(crate) fn selection_overlay(&self, stage: &Stage, documents: &Documents) -> Option<pixels::Overlay> {
        self.live.as_ref()?.selection_overlay(stage, documents)
    }

    pub(crate) fn select_action(&mut self, token: Option<u64>, action: pixels::Action, stage: &Stage, documents: &Documents) -> Result<(), Msg> {
        let live = self.live.as_mut().ok_or_else(|| Msg::new("errors.drawingController.theDrawingWorkerFailed"))?;
        live.select_action(token, action, stage, documents, &self.studio)?;
        let tool = if live.pasting() {
            Some(studio::Tool::Transform)
        } else if action == pixels::Action::All || (self.studio.tool() == studio::Tool::Transform && !live.has_mask()) {
            Some(studio::Tool::Select)
        } else { None };
        if let Some(tool) = tool { self.studio.handle(studio::Event::Tool(tool), 0); }
        Ok(())
    }

    fn now_ns(&self) -> u64 {
        self.clock.as_ref().map_or(0, |clock| clock.now().as_nanos() as u64)
    }

    /// A pointer of the stage (logical stage points) as the sample a mouse makes, in window pixels.
    pub fn pointer_sample(&self, pointer: &crate::stage::input::Pointer, viewport: &crate::stage::Viewport) -> InputEvent {
        use crate::stage::input::{PointerKind, PointerPhase};
        let window = viewport.stage_to_window(pointer.point);
        // A finger's and a pen's own kind, so the finger rule and the pen's handling apply to them as to the platform's samples.
        let device = match pointer.kind { PointerKind::Mouse => Device::Mouse, PointerKind::Pen => Device::Pen, PointerKind::Finger => Device::Touch };
        let id = if pointer.kind == PointerKind::Mouse { 1 } else { pointer.id };
        let mut sample = PenSample::at(self.now_ns(), id, device, window[0] * viewport.dpr, window[1] * viewport.dpr);
        sample.phase = match pointer.phase {
            PointerPhase::Down => Phase::Down,
            PointerPhase::Move => Phase::Move,
            PointerPhase::Up | PointerPhase::Cancel => Phase::Up,
        };
        sample.buttons = if sample.phase == Phase::Up { PenButtons::NONE } else { PenButtons::TIP };
        sample.pressure = if sample.phase == Phase::Up { 0.0 } else { 1.0 };
        sample.modifiers = pointer.modifiers;
        if pointer.phase == PointerPhase::Cancel {
            return InputEvent::Interrupted { pointer: id, time_ns: sample.time_ns, reason: styk_services::input::InterruptReason::Canceled };
        }
        InputEvent::Sample(sample)
    }

    /// The queue's samples since the last turn. Outside a painting tool of Draw they are not strokes (the toolkit's own
    /// pointer events drive everything else) and are dropped.
    pub fn take_queued(&mut self, painting: bool) -> Vec<InputEvent> {
        let mut events = std::mem::take(&mut self.events);
        events.clear();
        if let Some(queue) = &self.queue {
            queue.drain(&mut events);
        }
        if !painting {
            events.clear();
        }
        events
    }

    pub(crate) fn defer_first_layer(&mut self) {
        self.defer_first_layer = true;
    }

    /// Choose an existing layer at once (DR-008). The desktop creates a missing layer on press as before.
    /// On platforms with late palm rejection a brand-new layer belongs to the first actual pixel commit.
    pub fn feed(&mut self, events: &[InputEvent], stage: &Stage, documents: &mut Documents, session: &mut answers::Session) -> Outcome {
        let mut outcome = Outcome::default();
        let Some(live) = self.live.as_mut() else { return outcome };
        if events.is_empty() {
            return outcome;
        }
        live.set_revocable(self.defer_first_layer);
        if matches!(self.studio.tool(), studio::Tool::Select | studio::Tool::Transform) {
            if let Err(message) = live.selection_input(events, stage, documents, &self.studio, self.finger) {
                outcome.notices.push(message);
            }
            return outcome;
        }
        let presses = events.iter().any(|e| matches!(e, InputEvent::Sample(s) if s.phase == Phase::Down &&
            (!self.defer_first_layer || (!stage.playing && !stage.space_held && live.admits(s, self.finger)))));
        if presses && live.has_anchor() { live.deselect(); }
        let mut layer = stage.layer.clone();
        if self.defer_first_layer && !layer.as_ref().is_some_and(|(_, ok)| *ok) && stage.fallback.is_none() {
            layer = None;
        } else if presses && !live.drawing() && !layer.as_ref().is_some_and(|(_, ok)| *ok) {
            match paint_layer(documents, session, stage.fallback.as_ref(), stage.tick.floor()) {
                Ok((id, message)) => {
                    outcome.notices.push(message);
                    outcome.committed = true;
                    layer = Some((id, true));
                }
                Err(message) => outcome.notices.push(message),
            }
        }
        let tool = match self.studio.tool() {
            studio::Tool::Brush => stroke_input::ToolMode::Brush,
            studio::Tool::Eraser => stroke_input::ToolMode::Eraser,
            studio::Tool::Pan => stroke_input::ToolMode::Pan,
            _ => stroke_input::ToolMode::Other,
        };
        let viewport = &stage.viewport;
        let dpr = viewport.dpr.max(1e-6);
        let mapping = mapping::Mapping {
            window_origin: (viewport.origin[0] * dpr, viewport.origin[1] * dpr),
            window_scale: (1.0 / dpr, 1.0 / dpr),
            camera: stage.view.matrix(stage.canvas, None),
            ..mapping::Mapping::default()
        };
        let (mx, my) = self.studio.mirror();
        let region = Some((viewport.origin[0] * dpr, viewport.origin[1] * dpr, (viewport.origin[0] + viewport.size[0]) * dpr, (viewport.origin[1] + viewport.size[1]) * dpr));
        let begin = live::Begin {
            tool,
            space_held: stage.space_held,
            playing: stage.playing,
            finger: self.finger,
            mapping,
            region,
            layer: layer.as_ref().map(|(id, _)| id.as_str()),
            tick: stage.tick.floor(),
            color: self.studio.color(),
            tip: self.studio.tip_for(false),
            eraser: self.studio.tip_for(true),
            curve: self.studio.curve(),
            new_ppu: self.studio.new_ppu(),
            mirror_x: mx.then_some(f64::from(stage.canvas[0]) / 2.0),
            mirror_y: my.then_some(f64::from(stage.canvas[1]) / 2.0),
        };
        if self.defer_first_layer && matches!(self.studio.tool(), studio::Tool::Fill | studio::Tool::Shape) {
            if let Err(message) = live.primitive_input(events, &begin, documents, &self.studio, stage.canvas) {
                outcome.notices.push(message);
            }
            return outcome;
        }
        // On desktop, Fill continues to take a press and a shape a drag.
        match self.studio.tool() {
            studio::Tool::Fill => {
                let (tolerance, gap, expansion) = self.studio.fill_options();
                for event in events {
                    if let InputEvent::Sample(sample) = event
                        && sample.phase == Phase::Down
                        && let Err(message) = live.fill((sample.x, sample.y), &begin, documents, tolerance, gap, expansion, stage.canvas)
                    {
                        outcome.notices.push(message);
                    }
                }
                return outcome;
            }
            studio::Tool::Shape => {
                let kind = self.studio.shape_kind();
                for event in events {
                    if let InputEvent::Interrupted { .. } = event {
                        live.discard();
                        continue;
                    }
                    let InputEvent::Sample(sample) = event else { continue };
                    if sample.phase == Phase::Hover && !live.shaping() {
                        continue;
                    }
                    let shift = sample.modifiers.contains(styk_services::input::Modifiers::SHIFT);
                    if let Err(message) = live.shape(sample.phase, (sample.x, sample.y), shift, kind, self.studio.fill_shape(), &begin, documents) {
                        outcome.notices.push(message);
                    }
                }
                return outcome;
            }
            _ => {}
        }
        let mut out = live::Outcome::default();
        live.feed(events, &begin, documents, &mut out);
        outcome.notices.extend(out.notices);
        outcome
    }

    /// One turn of the worker's answers; `shown` is the revision of the picture on the stage.
    pub fn poll(&mut self, documents: &mut Documents, session: &mut answers::Session, shown: Option<u64>) -> Outcome {
        let mut outcome = Outcome::default();
        let Some(live) = self.live.as_mut() else { return outcome };
        let mut out = live::Outcome::default();
        live.poll(documents, session, shown, &mut out);
        if out.painted {
            self.studio.painted();
            outcome.changed = true;
        }
        outcome.committed = out.committed;
        outcome.notices = out.notices;
        outcome
    }

    /// Around the session's undo or redo: the pixels of the entry's commits.
    pub fn replay(&mut self, documents: &mut Documents, redo: bool) {
        if let Some(live) = self.live.as_mut() {
            live.replay(documents, redo);
        }
    }

    /// Escape: the stroke in progress is discarded.
    pub fn discard(&mut self) -> bool {
        let drawing = self.drawing();
        if let Some(live) = self.live.as_mut() {
            live.discard();
        }
        drawing
    }

    /// The window lost focus, or the workspace or tool changed: the stroke ends and keeps its ink.
    pub fn finish(&mut self) {
        if let Some(live) = self.live.as_mut() {
            live.finish();
        }
    }

    /// The document went away: the strokes and records of it are let go.
    pub fn reset(&mut self) {
        if let Some(live) = self.live.as_mut() {
            live.reset();
        }
    }
}

/// DR-008: the active layer cannot be painted; paint on the topmost visible, unlocked drawing layer, else create one.
fn paint_layer(documents: &mut Documents, session: &mut answers::Session, fallback: Option<&(String, String)>, tick: f64) -> Result<(String, Msg), Msg> {
    let document = documents.active().ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
    let id = document.id();
    if let Some((layer_id, name)) = fallback {
        answers::call(documents, id, "setActiveLayer", &[styk_doc::Value::str(layer_id)], session)?;
        return Ok((layer_id.clone(), Msg::new("drawingController.paintingLayer").with("name", crate::i18n::Label::plain(name.clone()))));
    }
    let created = answers::call(documents, id, "createDrawingLayer", &[styk_doc::Value::Null], session)?;
    let layer_id = created.get("id").and_then(styk_doc::Value::as_str).ok_or_else(|| Msg::new("errors.editorDrawing.chooseADrawingLayer"))?.to_string();
    let name = created.get("name").and_then(styk_doc::Value::as_str).unwrap_or("Drawing").to_string();
    answers::call(documents, id, "setActiveLayer", &[styk_doc::Value::str(&layer_id)], session)?;
    // The new layer's blank drawing starts at the first frame; the person paints where the playhead is, so a blank
    // drawing starts there too.
    if tick > 0.0 {
        let mut blank = styk_doc::Obj::new();
        blank.set("blank", styk_doc::Value::Bool(true));
        answers::call(documents, id, "drawingKey", &[styk_doc::Value::array(vec![styk_doc::Value::str(&layer_id)]), styk_doc::Value::Num(tick), styk_doc::Value::object(blank)], session)?;
    }
    Ok((layer_id, Msg::new("drawingController.createdLayer").with("name", crate::i18n::Label::plain(name))))
}

