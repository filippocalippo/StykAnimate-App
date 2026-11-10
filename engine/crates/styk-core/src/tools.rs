//! Stage tools own input interpretation, never selection or history. V0 supplies Select's click.
//! Geometry and artwork queries run only on this bounded worker, through the existing pickers.
use std::collections::HashSet;
use std::sync::Arc;
use crate::{answers, documents::{DocumentId, Documents}, engine::Value, frames::FrameDocument, i18n::Msg};
use crate::stage::{Surface, View, input::{Button, Pointer, PointerPhase}};
use styk_services::{Cancel, Spawner, SpawnError, input::Modifiers, worker::Worker};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key { document: DocumentId, lineage: u64, revision: u64, tick: f64, view: View, focus_version: u64 }
struct Press {
    serial: u64, key: Key, cancel: Cancel, focus: Option<Arc<[String]>>,
    point: [f64; 2], selected: Option<u32>, joint: i64, modifiers: Modifiers, job: Job,
}
/// What the worker is asked: the pick under a press, the figures a released marquee takes, or the selection's bounds.
#[derive(Clone, Debug, PartialEq)]
enum Job {
    Press,
    /// Stage rectangle (left, top, right, bottom); `bounds` is Rectangle selects = Bounds, else Origins.
    Marquee { rect: [f64; 4], bounds: bool, toggle: bool, initial: Vec<u32> },
    /// The conservative artwork bounds of these figures, for Fit selection.
    Bounds(Vec<u32>),
    /// A right press: the pick under it, then the context menu at this window point.
    Menu([f64; 2]),
    /// A double click: the pick under it (a movieclip there is entered).
    Twice,
}
#[derive(Clone, Debug, PartialEq)]
enum Answer { Hit(Option<(u32, i32)>), Ids(Vec<u32>), Bounds(Option<[f64; 4]>) }
struct Request { press: Press, source: Arc<dyn FrameDocument>, records: Value }
impl std::ops::Deref for Request { type Target = Press; fn deref(&self) -> &Press { &self.press } }
struct Reply { serial: u64, key: Key, modifiers: Modifiers, job: Job, answer: Result<Answer, Msg> }

/// A marquee smaller than this selects nothing new (today's `endDrag`).
const MARQUEE_MIN: f64 = 3.0;

/// A press on the stage, from Down to Up: once its pick names a joint or a figure, the press drags it; once it names
/// empty canvas, the press draws a marquee (`toggle` with Shift or Ctrl, against the selection it started from).
struct Gesture { pointer: u32, start: [f64; 2], last: [f64; 2], held: bool, drag: Option<Drag>, marquee: Option<(bool, Vec<u32>)>,
    /// The Tweener: the figure a Shift press toggles on release when the press did not become a drag; Shift held now.
    toggle: Option<u32>, fine: bool }
/// A joint is posed by the session on every move; figures are drawn moved by the stage until the release commits the
/// move, as today's app does. Either is one history entry, from `beginDrag` to `commitDrag`.
struct Drag { document: DocumentId, kind: DragKind, start: [f64; 2], moved: bool }
/// The Tweener's drag: the tween's value and the pointer's x it was last moved from (stage pixels).
enum DragKind { Joint, Figures(Vec<u32>), Tween { value: f64, last_x: f64 } }

/// The Tweener's types (today's `tweener-controls.mjs` `TYPES`), in its menu's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TweenType { #[default] Breakdown, Neighbor, Push, Relax }

impl TweenType {
    pub const ALL: [TweenType; 4] = [TweenType::Breakdown, TweenType::Neighbor, TweenType::Push, TweenType::Relax];
    /// The session's name for it (`updateTween(value, mode)`).
    pub fn mode(self) -> &'static str { match self { Self::Breakdown => "breakdown", Self::Neighbor => "neighbor", Self::Push => "push", Self::Relax => "relax" } }
    /// Its catalogue label.
    pub fn label(self) -> &'static str { match self { Self::Breakdown => "tweenerControls.breakdown", Self::Neighbor => "tweenerControls.blendToNeighbor", Self::Push => "tweenerControls.push", Self::Relax => "tweenerControls.relax" } }
}

/// One submitted query and one latest waiting press. Superseding input invalidates by event identity.
pub struct Tools {
    lane: Option<Worker<Request, Reply>>,
    retired: Vec<Box<dyn Send>>,
    current: Option<(Key, Cancel)>,
    serial: u64,
    pointer: Option<u32>,
    waiting: Option<Press>,
    submitted: bool,
    ready: Option<Reply>,
    gesture: Option<Gesture>,
    /// The serial of the last session frame handed to the stage.
    shown: u64,
    tool: crate::stage::Tool,
    /// Rectangle selects (`marqueeSelection`): Bounds, else Origins (today's default).
    bounds: bool,
    /// The Tweener's type.
    tween: TweenType,
    /// The selection's bounds a Fit selection asked for, until the core takes them.
    fit: Option<Option<[f64; 4]>>,
    /// A context menu its pick answered: the window point, and the figure and joint it selected.
    menu: Option<([f64; 2], Option<(u32, i32)>)>,
    /// What a double click's pick named, until the core takes it.
    twice: Option<Option<(u32, i32)>>,
}

impl Tools {
    /// The rail's tool. Only Select and pose picks and drags; Pan is the stage's navigation; the Tweener's drag is not built.
    pub fn tool(&self) -> crate::stage::Tool { self.tool }
    pub fn set_tool(&mut self, tool: crate::stage::Tool) { self.tool = tool; }
    /// Rectangle selects: Bounds (`true`) or Origins.
    pub fn set_marquee_bounds(&mut self, bounds: bool) { self.bounds = bounds; }

    /// The marquee being drawn, in stage pixels (left, top, width, height), from the press to the pointer now.
    pub fn marquee(&self) -> Option<[f64; 4]> {
        let gesture = self.gesture.as_ref().filter(|gesture| gesture.marquee.is_some() && gesture.held)?;
        let [left, top, right, bottom] = rect(gesture.start, gesture.last);
        Some([left, top, right - left, bottom - top])
    }

    /// Fit selection: the bounds of the selected figures are measured on the worker; [`Tools::take_fit`] has them.
    pub fn fit_selection(&mut self, documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState) -> Result<(), Msg> {
        let uids = documents.active().and_then(|doc| doc.view().ok().map(|view| view.selection.uids.clone())).unwrap_or_default();
        self.submit_job(Job::Bounds(uids), [0.0; 2], Modifiers::NONE, documents, surface, view_state)
    }

    /// The bounds a Fit selection measured (`None` inside: nothing measurable, which fits the canvas), once.
    pub fn take_fit(&mut self) -> Option<Option<[f64; 4]>> { self.fit.take() }

    /// A right press on the stage: its pick selects what is under it (as today's canvas menu does), then the core
    /// opens the menu at `window` ([`Tools::take_menu`]).
    pub fn context_menu(&mut self, point: [f64; 2], window: [f64; 2], documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState) -> Result<(), Msg> {
        self.submit_job(Job::Menu(window), point, Modifiers::NONE, documents, surface, view_state)
    }

    /// The context menu a pick answered, once.
    pub fn take_menu(&mut self) -> Option<([f64; 2], Option<(u32, i32)>)> { self.menu.take() }

    /// A double click on the stage: its pick is asked; [`Tools::take_twice`] has what it named.
    pub fn double_click(&mut self, point: [f64; 2], documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState) -> Result<(), Msg> {
        self.submit_job(Job::Twice, point, Modifiers::NONE, documents, surface, view_state)
    }

    /// What a double click named, once.
    pub fn take_twice(&mut self) -> Option<Option<(u32, i32)>> { self.twice.take() }
}

fn rect(a: [f64; 2], b: [f64; 2]) -> [f64; 4] { [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])] }

impl Tools {
    pub fn start(spawner: &dyn Spawner, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self, SpawnError> {
        Self::start_query(spawner, wake, pick)
    }
    fn start_query(spawner: &dyn Spawner, wake: Arc<dyn Fn() + Send + Sync>, query: impl FnMut(Request) -> Reply + Send + 'static) -> Result<Self, SpawnError> {
        Ok(Self { lane: Some(Worker::start(spawner, "styk-select", query, wake)?), retired: Vec::new(), current: None, serial: 0, pointer: None, waiting: None, submitted: false, ready: None, gesture: None, shown: 0, tool: crate::stage::Tool::Select, bounds: false, fit: None, menu: None, twice: None, tween: TweenType::Breakdown })
    }
    pub fn cancel(&mut self) {
        if let Some((_, cancel)) = self.current.take() { cancel.cancel(); }
        self.serial = self.serial.wrapping_add(1); self.waiting = None; self.ready = None; self.pointer = None;
    }
    pub fn cancel_pointer(&mut self, pointer: Option<u32>) { if pointer.is_none() || pointer == self.pointer { self.cancel(); } }
    pub fn pending(&self) -> bool { self.waiting.is_some() || self.submitted || self.ready.is_some() }

    /// Whether a press is dragging a joint or figures now.
    pub fn dragging(&self) -> bool { self.gesture.as_ref().is_some_and(|gesture| gesture.drag.is_some()) }

    pub fn pointer(&mut self, pointer: Pointer, documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState, session: &mut answers::Session) -> Result<(), Msg> {
        if pointer.phase == PointerPhase::Cancel {
            self.cancel_pointer(Some(pointer.id));
            if self.gesture.as_ref().is_some_and(|gesture| gesture.pointer == pointer.id) { self.abort(documents, surface, session); }
            return Ok(());
        }
        if pointer.phase == PointerPhase::Move || pointer.phase == PointerPhase::Up {
            let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.pointer == pointer.id) else { return Ok(()); };
            gesture.last = pointer.point;
            gesture.fine = pointer.modifiers.contains(Modifiers::SHIFT);
            if pointer.phase == PointerPhase::Up { gesture.held = false; }
            // The Tweener's press becomes a tween once it travels 3 px sideways (its pick has answered by then).
            if self.tool == crate::stage::Tool::Tweener && pointer.phase == PointerPhase::Move && !self.pending()
                && let Some(gesture) = self.gesture.as_ref().filter(|g| g.drag.is_none() && g.held && (g.last[0] - g.start[0]).abs() >= 3.0) {
                let (toggle, start_x) = (gesture.toggle, gesture.start[0]);
                self.begin_tween(toggle, start_x, documents, session)?;
            }
            // A Tweener click with Shift that never became a drag toggles the figure it pressed.
            if pointer.phase == PointerPhase::Up && self.tool == crate::stage::Tool::Tweener
                && let Some(uid) = self.gesture.as_ref().filter(|g| g.drag.is_none()).and_then(|g| g.toggle)
                && let Some(document) = documents.active().map(|doc| doc.id()) {
                let mut options = styk_doc::Obj::new();
                options.set("toggle", Value::Bool(true));
                answers::call(documents, document, "select", &[Value::Num(f64::from(uid)), Value::Num(-1.0), Value::object(options)], session)?;
                self.gesture = None;
                return Ok(());
            }
            let result = self.apply(documents, surface, session);
            if pointer.phase == PointerPhase::Up {
                let finished = self.finish(documents, surface, session);
                // A released marquee asks the worker which figures it takes.
                if let Some(gesture) = self.gesture.take_if(|gesture| gesture.marquee.is_some()) {
                    let (toggle, initial) = gesture.marquee.unwrap_or_default();
                    let rect = rect(gesture.start, gesture.last);
                    if (rect[2] - rect[0]).hypot(rect[3] - rect[1]) > MARQUEE_MIN {
                        let job = Job::Marquee { rect, bounds: self.bounds, toggle, initial };
                        return result.and(finished).and(self.submit_job(job, gesture.start, pointer.modifiers, documents, surface, view_state));
                    }
                    return result.and(finished);
                }
                // A press whose pick has not answered yet still selects when it does, without dragging.
                if self.gesture.as_ref().is_some_and(|gesture| gesture.drag.is_some() || !self.pending()) { self.gesture = None; }
                return result.and(finished);
            }
            return result;
        }
        if pointer.phase != PointerPhase::Down || pointer.button != Button::Left || !matches!(self.tool, crate::stage::Tool::Select | crate::stage::Tool::Tweener) { return Ok(()); }
        self.cancel();
        if self.gesture.is_some() { self.abort(documents, surface, session); }
        self.gesture = Some(Gesture { pointer: pointer.id, start: pointer.point, last: pointer.point, held: true, drag: None, marquee: None, toggle: None, fine: false });
        self.pointer = Some(pointer.id);
        self.submit_job(Job::Press, pointer.point, pointer.modifiers, documents, surface, view_state)
    }

    /// Asks the worker one job about the document and the view as they are now; it supersedes the job before it.
    fn submit_job(&mut self, job: Job, point: [f64; 2], modifiers: Modifiers, documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState) -> Result<(), Msg> {
        if job != Job::Press { self.cancel(); }
        let document = documents.active().ok_or_else(unavailable)?;
        let view = document.view().map_err(|_| unavailable())?;
        let key = Key { focus_version: view_state.version(), document: document.id(), lineage: document.lineage(), revision: document.revision(), tick: view.tick, view: surface.view().ok_or_else(unavailable)? };
        let cancel = Cancel::new();
        self.current = Some((key, cancel.clone()));
        self.waiting = Some(Press { serial: self.serial, key, cancel, focus: view_state.layer_focus_lock(document.id(), document.lineage()), point,
            selected: view.selection.uid, joint: view.selection.joint, modifiers, job });
        self.flush(documents);
        Ok(())
    }
    fn flush(&mut self, documents: &Documents) {
        let Some(lane) = &self.lane else { return; };
        if !self.retired.is_empty() && let Err(retired) = lane.retire(std::mem::take(&mut self.retired)) { self.retired = retired; return; }
        if self.submitted { return; }
        let published = documents.published();
        if self.waiting.as_ref().is_some_and(|request| published.is_some_and(|(id, rev, _)| id == request.key.document && rev == request.key.revision))
            && let Some(request) = self.waiting.take() {
            let Some(document) = documents.get(request.key.document) else { self.cancel(); return; };
            let (Ok(records), Some(source)) = (document.records(), documents.frame_source(request.key.document)) else { self.cancel(); return; };
            let request = Request { press: request, records: records.clone(), source };
            match lane.submit(request) { Ok(()) => self.submitted = true, Err(request) => { let Request { press, source, records } = request; self.waiting = Some(press); self.retired.push(Box::new((source, records))); } }
        }
    }
    pub fn progress(&mut self, documents: &mut Documents, surface: Option<&Surface>, session: &mut answers::Session, view_state: &crate::view_state::ViewState) -> Result<bool, Msg> {
        if let Some(reply) = self.lane.as_ref().and_then(Worker::take) { self.submitted = false; self.ready = Some(reply); }
        if self.current.as_ref().is_some_and(|(key, _)| {
            documents.active().is_none_or(|doc| doc.id() != key.document || doc.lineage() != key.lineage || doc.revision() != key.revision || doc.view().is_ok_and(|view| view.tick != key.tick))
                || key.focus_version != view_state.version() || surface.and_then(Surface::view) != Some(key.view)
        }) { self.cancel(); }
        self.flush(documents);
        let Some(reply) = self.ready.as_ref() else { return Ok(false); };
        let current = documents.active().is_some_and(|doc| doc.id() == reply.key.document && doc.lineage() == reply.key.lineage && doc.revision() == reply.key.revision);
        if reply.serial != self.serial || !current || surface.and_then(Surface::view) != Some(reply.key.view) {
            self.ready = None; return Ok(false);
        }
        let document = documents.active().ok_or_else(unavailable)?;
        let Ok(view) = document.view() else { return Ok(false); };
        if view.tick != reply.key.tick { self.ready = None; return Ok(false); }
        // The facts owner adopts the evaluated frame. Never make select evaluate on the interface thread.
        if document.frame_records_ready().is_none() { return Ok(false); }
        let toggle = !reply.modifiers.contains(Modifiers::ALT) && (reply.modifiers.contains(Modifiers::SHIFT) || reply.modifiers.contains(Modifiers::CTRL) || reply.modifiers.contains(Modifiers::META));
        let shift = reply.modifiers.contains(Modifiers::SHIFT);
        let id = document.id();
        let Some(reply) = self.ready.take() else { return Ok(false); };
        let hit = match (reply.job, reply.answer?) {
            (Job::Marquee { toggle, initial, .. }, Answer::Ids(ids)) => {
                // `selectMarquee`: replace the selection, or toggle each figure against the one the press started from.
                let chosen: Vec<u32> = if toggle {
                    let mut chosen: Vec<u32> = initial.iter().copied().filter(|uid| !ids.contains(uid)).collect();
                    chosen.extend(ids.iter().copied().filter(|uid| !initial.contains(uid)));
                    chosen
                } else { ids };
                answers::call(documents, id, "selectMany", &[Value::array(chosen.into_iter().map(|uid| Value::Num(f64::from(uid))).collect())], session)?;
                return Ok(true);
            }
            (Job::Bounds(_), Answer::Bounds(bounds)) => { self.fit = Some(bounds); return Ok(true); }
            (Job::Twice, Answer::Hit(hit)) => { self.twice = Some(hit); return Ok(true); }
            (Job::Menu(window), Answer::Hit(hit)) => {
                // Today's canvas menu selects the figure under it first, unless it is part of a selection of several.
                if let Some((uid, joint)) = hit && (!view.selection.uids.contains(&uid) || view.selection.uids.len() <= 1) {
                    let mut options = styk_doc::Obj::new();
                    options.set("toggle", Value::Bool(false)); options.set("add", Value::Bool(false));
                    answers::call(documents, id, "select", &[Value::Num(f64::from(uid)), Value::Num(f64::from(joint)), Value::object(options)], session)?;
                }
                self.menu = Some((window, hit));
                return Ok(true);
            }
            (_, Answer::Hit(hit)) => hit,
            _ => return Ok(false),
        };
        // The Tweener's press only selects (Shift toggles on release, unless the press becomes a tween).
        if self.tool == crate::stage::Tool::Tweener {
            if let Some((uid, joint)) = hit {
                if shift {
                    if let Some(gesture) = self.gesture.as_mut() { gesture.toggle = Some(uid); }
                } else if !view.selection.uids.contains(&uid) {
                    let mut options = styk_doc::Obj::new();
                    options.set("toggle", Value::Bool(false)); options.set("add", Value::Bool(false));
                    answers::call(documents, id, "select", &[Value::Num(f64::from(uid)), Value::Num(f64::from(joint)), Value::object(options)], session)?;
                }
            }
            if self.gesture.as_ref().is_some_and(|gesture| !gesture.held) { self.gesture = None; }
            return Ok(true);
        }
        let add = hit.is_some_and(|(uid, joint)| joint < 0 && view.selection.uids.contains(&uid));
        if hit.is_none() && toggle {
            // Shift or Ctrl on empty canvas: a marquee that toggles against the selection as it is.
            let initial = view.selection.uids.clone();
            if let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.held) { gesture.marquee = Some((true, initial)); }
            return Ok(false);
        }
        let (uid, joint) = hit.map_or((Value::Null, -1), |(uid, joint)| (Value::Num(f64::from(uid)), joint));
        let mut options = styk_doc::Obj::new();
        options.set("toggle", Value::Bool(toggle)); options.set("add", Value::Bool(!toggle && add));
        answers::call(documents, id, "select", &[uid, Value::Num(if toggle { -1. } else { f64::from(joint) }), Value::object(options)], session)?;
        // A press released before its pick answered was a click: it selects and drags nothing.
        if self.gesture.as_ref().is_some_and(|gesture| !gesture.held) { self.gesture = None; }
        // A press on empty canvas cleared the selection; held, it draws a marquee.
        if hit.is_none() && let Some(gesture) = self.gesture.as_mut() { gesture.marquee = Some((false, Vec::new())); }
        if let (Some((_, joint)), false, Some(surface)) = (hit, toggle, surface) {
            self.begin(id, joint, documents, surface, session)?;
        }
        Ok(true)
    }

    /// The press's pick named a joint or a figure and the button is still down: the drag begins, and catches up with
    /// the pointer if it already moved.
    fn begin(&mut self, document: DocumentId, joint: i32, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let Some(gesture) = self.gesture.as_ref().filter(|gesture| gesture.held && gesture.drag.is_none()) else { return Ok(()); };
        let Some(start) = document_point(surface, gesture.start) else { return Ok(()); };
        let kind = if joint >= 0 {
            answers::call(documents, document, "beginDrag", &[Value::str("Pose joint")], session)?;
            DragKind::Joint
        } else {
            answers::call(documents, document, "beginTranslationDrag", &[Value::str("Move connected figures")], session)?;
            let uids = documents.active().and_then(|doc| doc.view().ok()).map(|view| view.selection.uids.clone()).unwrap_or_default();
            DragKind::Figures(uids)
        };
        if let Some(gesture) = self.gesture.as_mut() {
            gesture.drag = Some(Drag { document, kind, start, moved: false });
        }
        self.apply(documents, surface, session)
    }

    /// The Tweener's press became a drag: a figure Shift pressed joins the selection, and the session begins the tween
    /// (one history entry, from `beginTween` to `commitDrag`), at 50% for a breakdown and 0 for the others.
    fn begin_tween(&mut self, toggle: Option<u32>, start_x: f64, documents: &mut Documents, session: &mut answers::Session) -> Result<(), Msg> {
        let document = documents.active().ok_or_else(unavailable)?;
        let (id, selected) = (document.id(), document.view().map(|view| view.selection.uids.clone()).unwrap_or_default());
        if let Some(uid) = toggle.filter(|uid| !selected.contains(uid)) {
            let mut options = styk_doc::Obj::new();
            options.set("toggle", Value::Bool(true));
            answers::call(documents, id, "select", &[Value::Num(f64::from(uid)), Value::Num(-1.0), Value::object(options)], session)?;
        }
        if let Err(message) = answers::call(documents, id, "beginTween", &[], session) {
            self.gesture = None;
            return Err(message);
        }
        let value = if self.tween == TweenType::Breakdown { 0.5 } else { 0.0 };
        if let Some(gesture) = self.gesture.as_mut() {
            gesture.toggle = None;
            gesture.drag = Some(Drag { document: id, kind: DragKind::Tween { value, last_x: start_x }, start: [0.0; 2], moved: false });
        }
        Ok(())
    }

    /// The Tweener's type, which the rail's Tweener shows and its next drag uses.
    pub fn tween(&self) -> TweenType { self.tween }
    pub fn set_tween(&mut self, tween: TweenType) { self.tween = tween; }

    /// The tween being dragged: its value (for the readout beside the pointer).
    pub fn tween_value(&self) -> Option<f64> {
        match self.gesture.as_ref()?.drag.as_ref()?.kind { DragKind::Tween { value, .. } => Some(value), _ => None }
    }

    /// The drag follows the pointer: a joint is posed by the session, figures are drawn moved by the stage.
    fn apply(&mut self, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let mode = self.tween;
        let Some(gesture) = self.gesture.as_mut() else { return Ok(()); };
        let Some(drag) = gesture.drag.as_mut() else { return Ok(()); };
        // The tween: the pointer's sideways travel moves the value (dx / 300, dx / 3000 with Shift), every move one call.
        if let DragKind::Tween { value, last_x } = &mut drag.kind {
            let x = gesture.last[0];
            if x == *last_x { return Ok(()); }
            let low = if mode == TweenType::Neighbor { -1.0 } else { 0.0 };
            *value = (*value + (x - *last_x) / if gesture.fine { 3000.0 } else { 300.0 }).clamp(low, 1.0);
            *last_x = x;
            drag.moved = true;
            let (document, value) = (drag.document, *value);
            answers::call(documents, document, "updateTween", &[Value::Num(value), Value::str(mode.mode())], session)?;
            if let Some(shown) = documents.shown_scene(document) {
                self.shown = self.shown.wrapping_add(1);
                surface.set_shown(Some(crate::engine::Shown { serial: self.shown, prepared: shown.prepared.clone(), frame: shown.frame.clone(), scene: shown.scene.clone() }));
            }
            return Ok(());
        }
        let (Some(point), Some(view)) = (document_point(surface, gesture.last), surface.view()) else { return Ok(()); };
        if point == drag.start && !drag.moved { return Ok(()); }
        drag.moved = true;
        match &drag.kind {
            DragKind::Joint => {
                let mut options = styk_doc::Obj::new();
                options.set("snapTolerance", Value::Num(6.0 / view.zoom));
                options.set("pixel", Value::Num(1.0 / view.zoom));
                let mut anchor = styk_doc::Obj::new();
                anchor.set("x", Value::Num(drag.start[0])); anchor.set("y", Value::Num(drag.start[1]));
                options.set("anchor", Value::object(anchor));
                let document = drag.document;
                answers::call(documents, document, "poseJoint", &[Value::Num(point[0]), Value::Num(point[1]), Value::object(options)], session)?;
                // The stage draws the session's posed frame at once; the document holds the pose when the drag commits.
                if let Some(shown) = documents.shown_scene(document) {
                    self.shown = self.shown.wrapping_add(1);
                    surface.set_shown(Some(crate::engine::Shown { serial: self.shown, prepared: shown.prepared.clone(), frame: shown.frame.clone(), scene: shown.scene.clone() }));
                }
            }
            DragKind::Tween { .. } => {}
            DragKind::Figures(uids) => {
                let delta = [point[0] - drag.start[0], point[1] - drag.start[1]];
                surface.set_translations(uids.iter().map(|&uid| (uid, delta)).collect());
            }
        }
        Ok(())
    }

    /// The button went up: the drag is committed as one history entry.
    fn finish(&mut self, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let Some(drag) = self.gesture.as_mut().and_then(|gesture| gesture.drag.take()) else { return Ok(()); };
        if let DragKind::Joint = &drag.kind && drag.moved { surface.release_translations(); }
        // A tween that never moved changes nothing: it is cancelled, not committed.
        if let DragKind::Tween { .. } = &drag.kind {
            if !drag.moved {
                surface.set_shown(None);
                return answers::call(documents, drag.document, "cancelDrag", &[], session).map(drop);
            }
            surface.release_translations();
        }
        if let DragKind::Figures(_) = &drag.kind {
            let point = self.gesture.as_ref().and_then(|gesture| document_point(surface, gesture.last));
            if let (true, Some(point)) = (drag.moved, point) {
                let mut options = styk_doc::Obj::new();
                options.set("fromStart", Value::Bool(true));
                let moved = answers::call(documents, drag.document, "moveSelection", &[Value::Num(point[0] - drag.start[0]), Value::Num(point[1] - drag.start[1]), Value::object(options)], session);
                if moved.is_err() { surface.set_translations(Vec::new()); }
                moved?;
            }
            // The offsets end with the revision that holds the move, so no frame shows the figures twice.
            surface.release_translations();
        }
        answers::call(documents, drag.document, "commitDrag", &[], session).map(drop)
    }

    /// The press ended without a release (the pointer was lost, the window blurred): the drag is undone.
    pub fn abort(&mut self, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) {
        let Some(gesture) = self.gesture.take() else { return; };
        if let Some(drag) = gesture.drag {
            match drag.kind { DragKind::Figures(_) => surface.set_translations(Vec::new()), DragKind::Joint | DragKind::Tween { .. } => surface.set_shown(None) }
            let _ = answers::call(documents, drag.document, "cancelDrag", &[], session);
        }
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        self.cancel();
        if let Some(lane) = self.lane.take() { lane.shutdown(Box::new(std::mem::take(&mut self.retired))); }
    }
}

/// A point of the stage in document units, as the view on show places the canvas.
fn document_point(surface: &Surface, point: [f64; 2]) -> Option<[f64; 2]> {
    Some(surface.view()?.stage_to_document(point, surface.canvas()?, None))
}

fn unavailable() -> Msg { Msg::new("errors.editorSessions.finishTheCurrentOperationFirst") }

fn pick(request: Request) -> Reply {
    let answer = match &request.job {
        Job::Press | Job::Menu(_) | Job::Twice => query(&request).map(Answer::Hit),
        Job::Marquee { rect, bounds, .. } => marquee(&request, *rect, *bounds).map(Answer::Ids),
        Job::Bounds(uids) => selection_bounds(&request, uids).map(Answer::Bounds),
    };
    Reply { serial: request.serial, key: request.key, modifiers: request.modifiers, job: request.press.job.clone(), answer: answer.map_err(|_| Msg::new("errors.engineOwner.notSupported")) }
}

/// The figures a person can press on this frame: not on a hidden layer, not on a locked one, inside the layer focus.
fn hidden_and_locked(request: &Request, doc: &crate::engine::doc::Document, frame: &styk_eval::eval::Frame) -> (HashSet<u32>, HashSet<u32>) {
    let mut hidden = HashSet::new(); let mut locked = HashSet::new();
    if let Some(layers) = &doc.layers {
        for object in &frame.objects {
            let layer = layers.layer_of(object.uid);
            if layers.hidden.iter().any(|id| id == layer) { hidden.insert(object.uid); }
            if request.records.path(&["_styk", "layers", "byId", layer, "locked"]).is_some_and(|value| matches!(value, Value::Bool(true))) || request.focus.as_ref().is_some_and(|focused| !focused.iter().any(|id| id == layer)) { locked.insert(object.uid); }
        }
    }
    (hidden, locked)
}

/// `figureIntersectsMarquee` over the scene's figures in slot order: Origins takes a figure whose origin is inside, Bounds
/// one whose projected bounds touch the rectangle. Hidden and locked figures are skipped.
fn marquee(request: &Request, [left, top, right, bottom]: [f64; 4], bounds: bool) -> Result<Vec<u32>, ()> {
    use crate::engine::geometry;
    let cancelled = || request.cancel.is_cancelled();
    let generation = request.source.snapshot(request.key.revision, 0).ok_or(())?;
    let doc = &generation.prepared.doc;
    let frame = generation.prepared.evaluate_cancellable(request.key.tick, &cancelled).ok_or(())?;
    let scene = geometry::build_shapes_cancellable(doc, &frame, None, &cancelled).ok_or(())?;
    let (hidden, locked) = hidden_and_locked(request, doc, &frame);
    let measured = bounds.then(|| styk_eval::drawlist::app_bounds(&scene, &*generation.assets));
    let project = |point: [f64; 2]| request.key.view.document_to_stage(point, doc.canvas, None);
    let mut ids = Vec::new();
    for (slot, object) in scene.objects.iter().enumerate() {
        if cancelled() { return Err(()); }
        if hidden.contains(&object.uid) || locked.contains(&object.uid) { continue; }
        let inside = match &measured {
            None => { let [x, y] = project(object.root); x >= left && x <= right && y >= top && y <= bottom }
            Some(measured) => measured.get(slot).copied().flatten().is_some_and(|[x0, y0, x1, y1]| {
                let corners = [project([x0, y0]), project([x1, y0]), project([x1, y1]), project([x0, y1])];
                corners.iter().map(|p| p[0]).fold(f64::MIN, f64::max) >= left && corners.iter().map(|p| p[0]).fold(f64::MAX, f64::min) <= right
                    && corners.iter().map(|p| p[1]).fold(f64::MIN, f64::max) >= top && corners.iter().map(|p| p[1]).fold(f64::MAX, f64::min) <= bottom
            }),
        };
        if inside { ids.push(object.uid); }
    }
    Ok(ids)
}

/// The union of these figures' conservative artwork bounds, in document units; `None` when none is measurable.
fn selection_bounds(request: &Request, uids: &[u32]) -> Result<Option<[f64; 4]>, ()> {
    use crate::engine::geometry;
    let cancelled = || request.cancel.is_cancelled();
    let generation = request.source.snapshot(request.key.revision, 0).ok_or(())?;
    let doc = &generation.prepared.doc;
    let frame = generation.prepared.evaluate_cancellable(request.key.tick, &cancelled).ok_or(())?;
    let scene = geometry::build_shapes_cancellable(doc, &frame, None, &cancelled).ok_or(())?;
    let slots: Vec<usize> = scene.objects.iter().enumerate().filter(|(_, object)| uids.contains(&object.uid)).map(|(slot, _)| slot).collect();
    let measured = styk_eval::drawlist::app_bounds_of_cancellable(&scene, &*generation.assets, &slots, &cancelled).ok_or(())?;
    Ok(measured.into_iter().flatten().reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)]))
}

fn query(request: &Request) -> Result<Option<(u32, i32)>, ()> {
    use crate::engine::{geometry, picking};
    let cancelled = || request.cancel.is_cancelled();
    if cancelled() { return Err(()); }
    let generation = request.source.snapshot(request.key.revision, 0).ok_or(())?;
    let doc = &generation.prepared.doc;
    let frame = generation.prepared.evaluate_cancellable(request.key.tick, &cancelled).ok_or(())?;
    let scene = geometry::build_shapes_cancellable(doc, &frame, None, &cancelled).ok_or(())?;
    let mut hidden = HashSet::new(); let mut locked = HashSet::new();
    if let Some(layers) = &doc.layers {
        for object in &frame.objects {
            let layer = layers.layer_of(object.uid);
            if layers.hidden.iter().any(|id| id == layer) { hidden.insert(object.uid); }
            if request.records.path(&["_styk", "layers", "byId", layer, "locked"]).is_some_and(|value| matches!(value, Value::Bool(true))) || request.focus.as_ref().is_some_and(|focused| !focused.iter().any(|id| id == layer)) { locked.insert(object.uid); }
        }
    }
    let canvas = doc.canvas;
    let matrix = request.key.view.matrix(canvas, None);
    let world = request.key.view.stage_to_document(request.point, canvas, None);
    let options = picking::HandleOptions { selected_uid: request.selected, selected_joint: request.joint as i32,
        hidden_uids: Some(&hidden), locked_uids: Some(&locked), view_scale: request.key.view.zoom, ..Default::default() };
    let handles = picking::handles(&scene, &frame, &options).map_err(|_| ())?;
    let prepared = crate::stage::picking::Prepared { scene: &scene, frame: &frame, handles: &handles.handles };
    let preferred = request.modifiers.contains(Modifiers::ALT).then_some(request.selected).flatten();
    if let Some(hit) = prepared.hover(world, matrix, preferred) {
        let handle = &handles.handles[hit.handle]; return Ok(Some((handle.uid, handle.joint)));
    }
    let static_handles = picking::handles(&scene, &frame, &picking::HandleOptions { select_static: true, ..options }).map_err(|_| ())?;
    let static_prepared = crate::stage::picking::Prepared { scene: &scene, frame: &frame, handles: &static_handles.handles };
    if let Some(hit) = static_prepared.hover(world, matrix, preferred) {
        let handle = &static_handles.handles[hit.handle]; return Ok(Some((handle.uid, handle.joint)));
    }
    // Use the same alpha-aware, topmost artwork query as today's stage; no bounds-only substitute.
    // The picker is local to a press, so decoded pictures cannot accumulate across documents.
    if cancelled() { return Err(()); }
    let body = styk_export::pick::artwork_cancellable(&mut styk_export::pick::Picker::default(), doc, &generation.assets, &frame, world, request.key.view.zoom, &hidden, &locked, &cancelled).map_err(|_| ())?;
    if cancelled() { return Err(()); }
    if let Some(hit) = prepared.segment(world, &picking::SegmentPickOptions { uid: body.map(|hit| hit.uid), scale: request.key.view.zoom, ..Default::default() }).map_err(|_| ())? {
        let handle = &handles.handles[hit.handle]; return Ok(Some((handle.uid, handle.joint)));
    }
    Ok(body.map(|hit| (hit.uid, -1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, atomic::{AtomicBool, Ordering}};
    use std::time::Duration;
    struct Threads;
    impl Spawner for Threads {
        fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), SpawnError> {
            std::thread::Builder::new().name(name.into()).spawn(job).map(|_| ()).map_err(|e| SpawnError(e.to_string()))
        }
    }
    struct Source { generation: Arc<styk_engine::Generation>, dropped: mpsc::Sender<std::thread::ThreadId> }
    impl FrameDocument for Source { fn snapshot(&self, _: u64, _: u64) -> Option<Arc<styk_engine::Generation>> { Some(self.generation.clone()) } }
    impl Drop for Source { fn drop(&mut self) { let _ = self.dropped.send(std::thread::current().id()); } }

    #[test]
    fn production_pick_locks_only_a_boolean_true_or_layers_outside_focus() {
        let engine = styk_engine::Engine::new(|| 0., styk_engine::Budgets::for_device(None));
        engine.open(include_bytes!("../../../tests/edit/startup.document.json"), "json", "test").unwrap();
        let generation = engine.generation().unwrap();
        let (dropped, _) = mpsc::channel();
        let source = Arc::new(Source { generation: generation.clone(), dropped });
        for (saved, focus, expected) in [("true", None, None), ("1", None, Some((1, -1))), ("false", Some("other"), None), ("false", Some("layer-1"), Some((1, -1)))] {
            let mut records = styk_doc::json::parse(include_bytes!("../../../tests/edit/startup.document.json")).unwrap();
            records.make_obj().unwrap().get_mut("_styk").unwrap().make_obj().unwrap()
                .get_mut("layers").unwrap().make_obj().unwrap().get_mut("byId").unwrap().make_obj().unwrap()
                .get_mut("layer-1").unwrap().make_obj().unwrap().set("locked", styk_doc::json::parse(saved.as_bytes()).unwrap());
            let view = View::default();
            let request = Request { press: Press {
                serial: 1, key: Key { document: DocumentId::preview(1), lineage: generation.lineage, revision: generation.revision, tick: 0., view, focus_version: 0 },
                cancel: Cancel::new(), focus: focus.map(|id| vec![id.to_owned()].into()), point: view.document_to_stage([480., 280.], [960, 540], None), selected: None, joint: -1, modifiers: Modifiers::NONE, job: Job::Press,
            }, records, source: source.clone() };
            assert_eq!(query(&request).unwrap(), expected, "saved={saved}, focus={focus:?}");
        }
    }

    #[test]
    fn cancellation_and_teardown_end_a_slow_artwork_miss_and_dispose_on_the_worker() {
        // A repository PNG starts cold on every job. Hold its first decoder read until
        // the press is cancelled; no sleep, image-size threshold or desktop input.
        for teardown in [false, true] {
            let engine = styk_engine::Engine::new(|| 0., styk_engine::Budgets::for_device(None));
            engine.open(include_bytes!("../../styk-eval/tests/fixtures/clip-paint/image-identity.json"), "json", "test").unwrap();
            let generation = engine.generation().unwrap(); assert!(!generation.prepared.doc.images.is_empty());
            let (entered, entered_rx) = mpsc::channel(); let (finished, finished_rx) = mpsc::channel();
            let (dropped, dropped_rx) = mpsc::channel();
            let mut tools = Tools::start_query(&Threads, Arc::new(|| {}), move |request| {
                let source = request.source.snapshot(0, 0).unwrap();
                let first = AtomicBool::new(true);
                let (wake, wait) = mpsc::channel();
                request.cancel.on_cancel(move || { let _ = wake.send(()); });
                let result = styk_eval::assets::decode_picture_cancellable(&source.prepared.doc, &source.assets, styk_eval::assets::Picture::Image(0), &|| {
                    if first.swap(false, Ordering::SeqCst) { return false; }
                    if !request.cancel.is_cancelled() { entered.send(()).unwrap(); wait.recv_timeout(Duration::from_secs(20)).unwrap(); }
                    request.cancel.is_cancelled()
                }).unwrap();
                assert!(result.is_empty()); assert!(request.cancel.is_cancelled());
                finished.send(()).unwrap();
                pick(request)
            }).unwrap();
            let cancel = Cancel::new();
            let key = Key { document: DocumentId::preview(1), lineage: generation.lineage, revision: generation.revision, tick: 0., view: View::default(), focus_version: 0 };
            tools.current = Some((key, cancel.clone()));
            let request = Request { press: Press { serial: 1, key, cancel: cancel.clone(), focus: None, point: [0., 0.], selected: None, joint: -1, modifiers: Modifiers::NONE, job: Job::Press }, source: Arc::new(Source { generation, dropped }), records: Value::Null };
            assert!(tools.lane.as_ref().unwrap().submit(request).is_ok());
            entered_rx.recv_timeout(Duration::from_secs(20)).unwrap();
            if teardown { drop(tools); } else { tools.cancel(); drop(tools); }
            assert!(cancel.is_cancelled());
            finished_rx.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_ne!(dropped_rx.recv_timeout(Duration::from_secs(20)).unwrap(), std::thread::current().id());
        }
    }
}
