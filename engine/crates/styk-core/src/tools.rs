//! Stage tools own input interpretation, never selection or history. V0 supplies Select's click.
//! Geometry and artwork queries run only on this bounded worker, through the existing pickers.
use std::collections::HashSet;
use std::sync::Arc;
use crate::{answers, documents::{DocumentId, Documents}, engine::Value, frames::FrameDocument, i18n::Msg};
use crate::stage::{Surface, View, input::{Button, Pointer, PointerPhase}};
use styk_services::{Cancel, Spawner, SpawnError, input::Modifiers, worker::Worker};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key { document: DocumentId, lineage: u64, revision: u64, tick: f64, view: View, focus_version: u64 }
/// A short, motionless joint tap remembered only until the next press. Never a document change.
#[derive(Clone, Copy)]
struct JointTap { key: Key, at: [f64; 2], up: u64, selected: (u32, i32) }

impl JointTap {
    fn repeats(self, key: Key, point: [f64; 2], down: u64, uid: Option<u32>, joint: i64) -> bool {
        self.key == key && Some(self.selected.0) == uid && i64::from(self.selected.1) == joint
            && down.checked_sub(self.up).is_some_and(|gap| gap <= 900)
            && (self.at[0] - point[0]).hypot(self.at[1] - point[1]) < crate::stage::input::PointerKind::Finger.slop()
    }
}

struct Press {
    serial: u64, key: Key, cancel: Cancel, focus: Option<Arc<[String]>>,
    point: [f64; 2], selected: Option<u32>, joint: i64, modifiers: Modifiers, job: Job,
    /// Today's `pick` options: handles are shown (the Joints switch), segment bodies are picked (not by the Tweener),
    /// and neither artwork nor segment bodies are picked while handles are being edited (R held).
    handles: bool, segments: bool, handle_edit: bool, repeat_tap: bool,
    /// What made the press: how near a joint or a segment it must be to take it.
    kind: crate::stage::input::PointerKind,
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
    /// A finger's tap while another finger stays down: the figure under it joins the selection, or leaves it.
    Toggle,
    /// The attach pick: the joint of one of these figures under the press (`Core::attaching`).
    Attach(Vec<u32>),
}
#[derive(Clone, Debug, PartialEq)]
enum Answer { Hit(Option<Hit>), Ids(Vec<u32>), Bounds(Option<[f64; 4]>) }

/// What today's `pick` names under a press: a figure and its joint (-1: the figure itself), how it was found, whether
/// it only selects (a static or 3D joint's handle, the figure's artwork: `action === 'select'`), and its point (the
/// handle's; for a segment's body the joint it poses; for artwork the figure's origin).
#[derive(Clone, Copy, Debug, PartialEq)]
/// `root`: its figure's origin, which a two-finger turn of the figure pivots on (document units).
/// `id`: the handle's id (`segment_id`, 0 for an origin or artwork), which a join names.
struct Hit {
    uid: u32, joint: i32, kind: HitKind, select_only: bool, point: [f64; 2], root: [f64; 2], id: u32,
    /// Another handle underneath. Never drag it; select it only on a short, still release.
    behind: Option<(u32, i32)>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HitKind { Origin, Joint, Body, Artwork }
impl Hit { fn pair(self) -> (u32, i32) { (self.uid, self.joint) } }
struct Request { press: Press, source: Arc<dyn FrameDocument>, records: Value }
impl std::ops::Deref for Request { type Target = Press; fn deref(&self) -> &Press { &self.press } }
struct Reply { serial: u64, key: Key, modifiers: Modifiers, job: Job, answer: Result<Answer, Msg> }

/// A marquee smaller than this selects nothing new (today's `endDrag`).
const MARQUEE_MIN: f64 = 3.0;

/// A press on the stage, from Down to Up: once its pick names a joint or a figure, the press drags it; once it names
/// empty canvas, the press draws a marquee (`toggle` with Shift or Ctrl, against the selection it started from).
struct Gesture { pointer: u32, start: [f64; 2], last: [f64; 2], held: bool, drag: Option<Drag>, marquee: Option<(bool, Vec<u32>)>,
    /// How far the press may travel and still be a tap (its pointer's kind), and whether it has left that slop: a pen's or a
    /// finger's drag edits nothing until then, so a tap on a joint selects it and moves nothing (today's `pastSlop`).
    slop: f64, past: bool,
    /// First-down time, then the release time. None after slop, hold, cancellation or another finger.
    tap: Option<u64>,
    /// The Tweener: the figure a Shift press toggles on release when the press did not become a drag.
    toggle: Option<u32>,
    /// The modifiers of the last pointer event: each move reads its own, as today's `moveCanvasPointer` does.
    modifiers: Modifiers,
    /// A press whose meaning waits for the pointer to travel (today's `toggle-selection` and `duplicate-pending`).
    wait: Option<Wait>,
    /// What the press's pick named, once it answered (a second finger's gesture reads it).
    hit: Option<Hit>,
    /// A second finger is down on this joint's drag: the segment stretches to follow it, as Ctrl makes it.
    stretch: bool,
    /// A right press (or a finger with the dock'"'"'s Bend): a joint'"'"'s drag bends it.
    bend: bool }
/// Ctrl, or Shift on a figure, toggles the figure on a release that did not travel, else drags it; Alt on a figure's
/// origin duplicates the figure once the pointer travels. `moved`: the press travelled past the slop.
#[derive(Clone, Copy, Debug)]
/// A right press on a joint bends it once the pointer travels 4 points (today's `maybe-bend`).
enum Wait { Toggle { hit: Hit, modifiers: Modifiers, moved: bool }, Duplicate { hit: Hit, modifiers: Modifiers }, Bend { hit: Hit, modifiers: Modifiers } }
/// Every drag is edited by the session on every move, and the stage draws the session's frame of that move (joined
/// figures, IK chains and all). Each is one history entry, from its begin call to `commitDrag`.
struct Drag { document: DocumentId, kind: DragKind, start: [f64; 2], moved: bool,
    /// Ctrl at the press locks a figure move to the axis of its first half unit (`drag.constrain`, `drag.axis`).
    constrain: bool, axis: Option<Axis>,
    /// A press on a segment's body: the joint it poses less the press, so the joint does not jump to the pointer.
    offset: Option<[f64; 2]>,
    /// A figure move's offset and Shift (carry the pinned IK targets along) as last applied.
    delta: [f64; 2], move_pins: bool,
    /// The figures moved are the duplicates the press made (Alt on an origin).
    duplicate: bool,
    /// The stage point last applied (a release elsewhere is applied before the commit, as `endDrag` does).
    applied: [f64; 2] }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis { X, Y }
/// A joint posed, figures moved, a figure rotated and scaled by a joint (Alt), a handle's position edited (R held), and
/// the Tweener's drag: the tween's value and the pointer's x it was last moved from (stage pixels).
/// `Bend`: a joint bent with the right button (`bendJoint`); `HandleEdit` bends the handle with it (`bend`).
enum DragKind { Joint, Bend, Figures, Transform, HandleEdit { bend: bool }, Tween { value: f64, last_x: f64 } }

/// What a drag under way does, for the label beside the finger (the phone's gesture label): a joint turned, stretched or
/// bent, figures moved, a figure turned and scaled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragReadout { Rotate, Stretch, Bend, Move, Transform }

/// The label beside the finger while a drag is under way: what it does, the value the joint's Properties row shows for it
/// (Angle and Bend in degrees, Length in pixels; none for a move), and where the pointer is, in stage points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readout {
    pub kind: DragReadout,
    pub value: Option<f64>,
    pub at: [f64; 2],
}

impl crate::app::Core {
    /// What the drag under way does and by how much, read from the frame on show (the session's, the drag included), or
    /// `None` when nothing is dragged. The same numbers as the joint's Properties rows.
    pub fn readout(&self) -> Option<Readout> {
        let (kind, at) = self.tools.as_ref()?.drag_readout()?;
        let joint = || self.documents.active().and_then(crate::inspector::facts::joint_of_selection);
        let value = match kind {
            DragReadout::Rotate => joint().map(|values| values.angle),
            DragReadout::Stretch => joint().map(|values| values.length),
            DragReadout::Bend => joint().map(|values| values.bend),
            DragReadout::Move | DragReadout::Transform => None,
        };
        Some(Readout { kind, value, at })
    }
}

/// How far a waiting press travels, in stage points, before it drags (`Math.max(3, dragSlop(press))` for a mouse).
const WAIT_SLOP: f64 = 3.0;
/// How far a right press travels before it bends (today'"'"'s 4 pixels).
const BEND_SLOP: f64 = 4.0;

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
    cycle_taps: bool, last_tap: Option<JointTap>,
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
    /// What today's poses read besides the pointer: Isolate (CapsLock held, or the Isolate switch), Depth (D held), Edit
    /// handles (R held).
    isolate_held: bool, isolate_mode: bool, depth_held: bool, handle_edit_held: bool,
    /// Two fingers turning and spreading a figure (`crate::stage::touch`).
    twist: Option<Twist>,
    /// The attach pick of Join (`crate::figures`), and a status a finished edit of the tools leaves for the core to show.
    attach: Option<Attach>,
    notice: Option<Msg>,
    /// What the last menu press landed on, until the core takes it.
    pressed: Option<crate::actions::Pressed>,
    /// Alt+drag on a figure's origin duplicates it as an independent copy rather than a linked instance (`altDragDuplicate`).
    unique_duplicates: bool,
    /// The kind of pointer that pressed last: its pick's reach (`PointerKind::reach`).
    kind: crate::stage::input::PointerKind,
}

/// The holds a stage drag reads (`state.isolateHeld`, `state.isolateMode`, `state.depthHeld`, `state.handleEditHeld`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold { Isolate, IsolateMode, Depth, HandleEdit }

impl Tools {
    /// A hold went down or up (or the Isolate switch was turned); a pose in progress reads it on its next move.
    pub fn set_hold(&mut self, hold: Hold, on: bool) {
        match hold { Hold::Isolate => self.isolate_held = on, Hold::IsolateMode => self.isolate_mode = on, Hold::Depth => self.depth_held = on, Hold::HandleEdit => self.handle_edit_held = on }
    }
    pub(crate) fn cycle_taps(&mut self, enabled: bool) {
        self.cycle_taps = enabled;
        if !enabled { self.last_tap = None; }
    }
    pub fn hold(&self, hold: Hold) -> bool {
        match hold { Hold::Isolate => self.isolate_held, Hold::IsolateMode => self.isolate_mode, Hold::Depth => self.depth_held, Hold::HandleEdit => self.handle_edit_held }
    }
    /// Alt+drag duplicates as independent copies (`altDragDuplicate: "unique"`) rather than linked instances.
    pub fn set_unique_duplicates(&mut self, unique: bool) { self.unique_duplicates = unique; }

    /// The rail's tool. Only Select and pose picks and drags; Pan is the stage's navigation; the Tweener's drag is not built.
    pub fn tool(&self) -> crate::stage::Tool { self.tool }
    pub fn set_tool(&mut self, tool: crate::stage::Tool) {
        // Another tool ends the attach pick, as today'"'"'s `setTool` does.
        if tool != self.tool { self.attach = None; self.last_tap = None; }
        self.tool = tool;
    }
    /// Rectangle selects: Bounds (`true`) or Origins.
    pub fn set_marquee_bounds(&mut self, bounds: bool) { self.bounds = bounds; }

    /// The marquee being drawn, in stage pixels (left, top, width, height), from the press to the pointer now.
    pub fn marquee(&self) -> Option<[f64; 4]> {
        let gesture = self.gesture.as_ref().filter(|gesture| gesture.marquee.is_some() && gesture.held && (gesture.past || gesture.travelled()))?;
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
        Ok(Self { lane: Some(Worker::start(spawner, "styk-select", query, wake)?), retired: Vec::new(), current: None, serial: 0, pointer: None, waiting: None, submitted: false, ready: None, gesture: None, cycle_taps: false, last_tap: None, shown: 0, tool: crate::stage::Tool::Select, bounds: false, fit: None, menu: None, twice: None, tween: TweenType::Breakdown,
            isolate_held: false, isolate_mode: false, depth_held: false, handle_edit_held: false, unique_duplicates: false, twist: None, kind: crate::stage::input::PointerKind::Mouse, attach: None, notice: None, pressed: None })
    }
    pub fn cancel(&mut self) {
        if let Some((_, cancel)) = self.current.take() { cancel.cancel(); }
        self.serial = self.serial.wrapping_add(1); self.waiting = None; self.ready = None; self.pointer = None;
    }
    pub fn cancel_pointer(&mut self, pointer: Option<u32>) { if pointer.is_none() || pointer == self.pointer { self.cancel(); } }
    pub fn pending(&self) -> bool { self.waiting.is_some() || self.submitted || self.ready.is_some() }

    /// Whether a press is dragging a joint or figures now.
    pub fn dragging(&self) -> bool { self.gesture.as_ref().is_some_and(|gesture| gesture.drag.is_some()) }

    /// The drag under way once it has moved, and where its pointer is (stage points): what the label beside the finger
    /// names. `None` before the press leaves its slop, for a marquee, a tween and a handle's edit.
    pub fn drag_readout(&self) -> Option<(DragReadout, [f64; 2])> {
        let gesture = self.gesture.as_ref()?;
        let drag = gesture.drag.as_ref().filter(|drag| drag.moved)?;
        let kind = match drag.kind {
            DragKind::Joint if gesture.stretch || gesture.modifiers.contains(Modifiers::CTRL) => DragReadout::Stretch,
            DragKind::Joint => DragReadout::Rotate,
            DragKind::Bend => DragReadout::Bend,
            DragKind::Figures => DragReadout::Move,
            DragKind::Transform => DragReadout::Transform,
            DragKind::HandleEdit { .. } | DragKind::Tween { .. } => return None,
        };
        Some((kind, gesture.last))
    }

    pub fn pointer(&mut self, pointer: Pointer, documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState, session: &mut answers::Session) -> Result<(), Msg> {
        if pointer.phase == PointerPhase::Cancel {
            self.last_tap = None;
            self.cancel_pointer(Some(pointer.id));
            if self.gesture.as_ref().is_some_and(|gesture| gesture.pointer == pointer.id) { self.abort(documents, surface, session); }
            return Ok(());
        }
        if pointer.phase == PointerPhase::Move || pointer.phase == PointerPhase::Up {
            let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.pointer == pointer.id) else { return Ok(()); };
            gesture.last = pointer.point;
            gesture.modifiers = pointer.modifiers;
            if gesture.tap.is_some_and(|down| pointer.time.checked_sub(down).is_none_or(|t| t > crate::stage::touch::MULTI_TAP_MS))
                || gesture.tap.is_some() && (gesture.travelled() || pointer.modifiers != Modifiers::NONE) {
                gesture.tap = None;
            }
            if pointer.phase == PointerPhase::Up {
                gesture.held = false;
                gesture.tap = gesture.tap.map(|_| pointer.time);
            }
            // The Tweener's press becomes a tween once it travels 3 px sideways (its pick has answered by then).
            if self.tool == crate::stage::Tool::Tweener && pointer.phase == PointerPhase::Move && !self.pending()
                && let Some(gesture) = self.gesture.as_ref().filter(|g| g.drag.is_none() && g.held && (g.last[0] - g.start[0]).abs() >= WAIT_SLOP.max(g.slop)) {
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
            // A waiting press drags once it travels past the slop (a toggle on artwork only stops being a click).
            if pointer.phase == PointerPhase::Move && !self.pending()
                && let Some(gesture) = self.gesture.as_mut().filter(|g| g.drag.is_none() && g.held && g.travelled())
                && let Some(wait) = gesture.wait {
                match wait {
                    Wait::Toggle { hit, modifiers, moved: false } => {
                        gesture.wait = Some(Wait::Toggle { hit, modifiers, moved: true });
                        if !hit.select_only { gesture.wait = None; return self.begin_figure(hit, modifiers, false, documents, surface, session); }
                        return Ok(());
                    }
                    Wait::Duplicate { hit, modifiers } => { gesture.wait = None; return self.begin_figure(hit, modifiers, true, documents, surface, session); }
                    Wait::Bend { hit, modifiers } if (gesture.last[0] - gesture.start[0]).hypot(gesture.last[1] - gesture.start[1]) >= BEND_SLOP.max(gesture.slop) => {
                        gesture.wait = None;
                        return self.begin_figure(hit, modifiers, false, documents, surface, session);
                    }
                    Wait::Bend { .. } => {}
                    Wait::Toggle { .. } => {}
                }
            }
            let result = self.apply(pointer.phase == PointerPhase::Up, documents, surface, session);
            if pointer.phase == PointerPhase::Up {
                let finished = self.finish(documents, surface, view_state, session);
                if result.is_ok() && finished.is_ok() {
                    self.complete_tap(documents, surface, view_state, session, false)?;
                }
                // A released marquee asks the worker which figures it takes.
                if let Some(gesture) = self.gesture.take_if(|gesture| gesture.marquee.is_some()) {
                    let (toggle, initial) = gesture.marquee.unwrap_or_default();
                    let rect = rect(gesture.start, gesture.last);
                    if (rect[2] - rect[0]).hypot(rect[3] - rect[1]) > MARQUEE_MIN.max(gesture.slop) {
                        let job = Job::Marquee { rect, bounds: self.bounds, toggle, initial };
                        return result.and(finished).and(self.submit_job(job, gesture.start, pointer.modifiers, documents, surface, view_state));
                    }
                    if !toggle && pointer.kind == crate::stage::input::PointerKind::Finger
                        && let Some(id) = documents.active().map(|doc| doc.id()) {
                        result?;
                        finished?;
                        select(documents, id, None, -1, false, false, session)?;
                        return Ok(());
                    }
                    return result.and(finished);
                }
                // A press whose pick has not answered yet still selects when it does, without dragging.
                if self.gesture.as_ref().is_some_and(|gesture| gesture.drag.is_some() || !self.pending()) { self.gesture = None; }
                return result.and(finished);
            }
            return result;
        }
        if pointer.phase != PointerPhase::Down { return Ok(()); }
        // The attach pick: the press names the joint of another figure the selected one joins (`crate::figures`).
        if pointer.button == Button::Left && let Some(targets) = self.attach.as_ref().map(|attach| attach.targets.clone()) {
            self.cancel();
            if self.gesture.is_some() { self.abort(documents, surface, session); }
            self.pointer = Some(pointer.id);
            self.kind = pointer.kind;
            return self.submit_job(Job::Attach(targets), pointer.point, pointer.modifiers, documents, surface, view_state);
        }
        // The left button selects and drags with Select and pose and the Tweener; the right one bends with Select and pose.
        let takes = match pointer.button {
            Button::Left => matches!(self.tool, crate::stage::Tool::Select | crate::stage::Tool::Tweener),
            Button::Right => self.tool == crate::stage::Tool::Select,
            Button::Middle => false,
        };
        if !takes { return Ok(()); }
        self.cancel();
        if self.gesture.is_some() { self.abort(documents, surface, session); }
        let tap = (self.cycle_taps && pointer.kind == crate::stage::input::PointerKind::Finger
            && pointer.button == Button::Left && pointer.modifiers == Modifiers::NONE && !self.handle_edit_held
            && self.tool == crate::stage::Tool::Select).then_some(pointer.time);
        self.gesture = Some(Gesture { tap, pointer: pointer.id, start: pointer.point, last: pointer.point, held: true, drag: None, marquee: None, slop: pointer.kind.slop(), past: pointer.kind.slop() == 0.0, toggle: None, modifiers: pointer.modifiers, wait: None, hit: None, stretch: false, bend: pointer.button == Button::Right });
        self.pointer = Some(pointer.id);
        self.kind = pointer.kind;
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
        let handles = surface.switches().joints;
        let previous = self.last_tap.take();
        if let Some(gesture) = &mut self.gesture
            && (view.selection.uids.len() > 1 || job != Job::Press || !handles) {
            gesture.tap = None;
        }
        let repeat_tap = previous.zip(self.gesture.as_ref().and_then(|gesture| gesture.tap))
            .is_some_and(|(tap, down)| tap.repeats(key, point, down, view.selection.uid, view.selection.joint));
        self.waiting = Some(Press { repeat_tap, serial: self.serial, key, cancel, focus: view_state.layer_focus_lock(document.id(), document.lineage()), point,
            selected: view.selection.uid, joint: view.selection.joint, modifiers, job,
            handles, segments: handles && self.tool != crate::stage::Tool::Tweener, handle_edit: self.handle_edit_held, kind: self.kind });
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
        // The attach pick ends when its document changed under it (an edit, an undo, another tab), as today's does.
        if self.attach.as_ref().is_some_and(|attach| documents.active().is_none_or(|doc| doc.id() != attach.document || doc.revision() != attach.revision)) {
            self.attach = None;
        }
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
        let modifiers = reply.modifiers;
        let shift = modifiers.contains(Modifiers::SHIFT);
        let ctrl = modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META);
        let alt = modifiers.contains(Modifiers::ALT);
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
            (Job::Twice, Answer::Hit(hit)) => { self.twice = Some(hit.map(Hit::pair)); return Ok(true); }
            (Job::Attach(_), Answer::Hit(hit)) => {
                let Some(attach) = self.attach.take() else { return Ok(false) };
                // Today's `joinFiguresInFrames(target, handle, frames, {uids, atPlayhead})`: one history entry.
                let Some(hit) = hit else { self.attach = Some(attach); return Err(Msg::new("app.clickAJointOnTheParentFigure")) };
                let options = object(&[("uids", Value::array(vec![Value::Num(f64::from(attach.uid))])), ("atPlayhead", Value::Bool(attach.range.is_null()))]);
                answers::call(documents, id, "joinFiguresInFrames", &[Value::Num(f64::from(hit.uid)), Value::Num(f64::from(hit.id)), attach.range.clone(), options], session)?;
                self.notice = Some(Msg::new("app.figuresAttached"));
                return Ok(true);
            }
            (Job::Toggle, Answer::Hit(hit)) => {
                if let Some(hit) = hit { select(documents, id, Some(hit.uid), -1, true, false, session)?; }
                return Ok(true);
            }
            (Job::Menu(window), Answer::Hit(hit)) => {
                // What the press landed on, for the commands that apply there (`crate::actions`).
                let several = hit.is_some_and(|hit| view.selection.uids.len() > 1 && view.selection.uids.contains(&hit.uid));
                self.pressed = Some(match hit {
                    None => crate::actions::Pressed::Empty,
                    Some(_) if several => crate::actions::Pressed::Several,
                    Some(Hit { uid, joint, kind: HitKind::Joint, .. }) => crate::actions::Pressed::Joint { uid, joint },
                    Some(Hit { uid, joint, kind: HitKind::Body, .. }) => crate::actions::Pressed::Part { uid, joint },
                    Some(Hit { uid, .. }) => crate::actions::Pressed::Figure { uid },
                });
                let hit = hit.map(Hit::pair);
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
            if let Some(Hit { uid, joint, .. }) = hit {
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
        if let (Some(hit), Some(gesture)) = (hit, self.gesture.as_mut()) { gesture.hit = Some(hit); }
        // A right press (`maybe-bend`): nothing changes until it is known. On a joint it bends once it travels 4 points; with
        // Shift at once; with R held it bends the joint's handle. Elsewhere (empty canvas, a handle that only selects, an
        // origin) it does nothing: the front end's context menu is its own event.
        if self.gesture.as_ref().is_some_and(|gesture| gesture.bend) {
            let Some(hit) = hit.filter(|hit| hit.joint >= 0 && !hit.select_only) else {
                if self.gesture.as_ref().is_some_and(|gesture| !gesture.held) { self.gesture = None; }
                return Ok(false);
            };
            let Some(surface) = surface else { return Ok(false) };
            if shift || self.handle_edit_held {
                self.begin_figure(hit, modifiers, false, documents, surface, session)?;
                return Ok(true);
            }
            let Some(gesture) = self.gesture.as_mut() else { return Ok(false) };
            if !gesture.held { self.gesture = None; return Ok(false); }
            let travelled = (gesture.last[0] - gesture.start[0]).hypot(gesture.last[1] - gesture.start[1]) >= BEND_SLOP.max(gesture.slop);
            if travelled { self.begin_figure(hit, modifiers, false, documents, surface, session)?; } else { gesture.wait = Some(Wait::Bend { hit, modifiers }); }
            return Ok(true);
        }
        let Some(hit) = hit else {
            // Empty canvas: Shift or Ctrl draws a marquee that toggles against the selection as it is; a plain press
            // clears the selection and, held, draws one that replaces it.
            if shift || ctrl {
                let initial = view.selection.uids.clone();
                if let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.held) { gesture.marquee = Some((true, initial)); }
                return Ok(false);
            }
            // The first finger may still become a two-finger camera gesture. A quick pick should not
            // deselect earlier than a slow one: commit empty finger taps only after release.
            if self.kind == crate::stage::input::PointerKind::Finger
                && let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.held) {
                gesture.marquee = Some((false, Vec::new()));
                return Ok(false);
            }
            select(documents, id, None, -1, false, false, session)?;
            if self.gesture.as_ref().is_some_and(|gesture| !gesture.held) { self.gesture = None; }
            if let Some(gesture) = self.gesture.as_mut() { gesture.marquee = Some((false, Vec::new())); }
            return Ok(true);
        };
        let selected = view.selection.uids.contains(&hit.uid);
        let handle_edit = self.handle_edit_held;
        let Some(surface) = surface else { return Ok(false) };
        // Today's press on a figure (`overlay` pointerdown in `src/app.mjs`), in its order. Shift on a joint toggles the
        // figure at once.
        if shift && !alt && !(hit.joint < 0 && !handle_edit) {
            select(documents, id, Some(hit.uid), -1, true, false, session)?;
            if self.gesture.as_ref().is_some_and(|gesture| !gesture.held) { self.gesture = None; }
            return Ok(true);
        }
        // Ctrl, or Shift on a figure: a release that did not travel toggles it, travel drags it (selection and history
        // stay as they are until the press is known).
        if (ctrl || shift && hit.joint < 0) && !alt && !handle_edit {
            let Some(gesture) = self.gesture.as_mut() else { return Ok(false) };
            let travelled = gesture.travelled();
            if !gesture.held {
                self.gesture = None;
                if !travelled { select(documents, id, Some(hit.uid), -1, true, false, session)?; }
                return Ok(true);
            }
            gesture.wait = Some(Wait::Toggle { hit, modifiers, moved: travelled });
            if travelled && !hit.select_only {
                gesture.wait = None;
                self.begin_figure(hit, modifiers, false, documents, surface, session)?;
            }
            return Ok(true);
        }
        // Alt on a figure's origin selects it; travel then drags a duplicate of it.
        if alt && hit.kind == HitKind::Origin && !handle_edit {
            select(documents, id, Some(hit.uid), -1, false, selected, session)?;
            let Some(gesture) = self.gesture.as_mut() else { return Ok(true) };
            if !gesture.held { self.gesture = None; return Ok(true); }
            if gesture.travelled() {
                self.begin_figure(hit, modifiers, true, documents, surface, session)?;
            } else {
                gesture.wait = Some(Wait::Duplicate { hit, modifiers });
            }
            return Ok(true);
        }
        // A release may beat the worker's answer. It is the same tap, without even a provisional drag.
        if self.complete_tap(documents, surface, view_state, session, true)? {
            self.gesture = None;
            return Ok(true);
        }
        self.begin_figure(hit, modifiers, false, documents, surface, session)?;
        Ok(true)
    }

    /// A resolved press already selected its joint. A still release may now take the next; once the finger
    /// moved, the original drag owns the whole gesture. Both asynchronous orderings converge here.
    fn complete_tap(&mut self, documents: &mut Documents, surface: &Surface, state: &crate::view_state::ViewState, session: &mut answers::Session, delayed: bool) -> Result<bool, Msg> {
        let Some(gesture) = self.gesture.as_ref().filter(|g| !g.held) else { return Ok(false); };
        let Some((up, hit)) = gesture.tap.zip(gesture.hit) else { return Ok(false); };
        if !matches!(hit.kind, HitKind::Joint | HitKind::Origin) { return Ok(false); }
        let Some((key, _)) = self.current.as_ref() else { return Ok(false); };
        let Some(doc) = documents.active() else { return Ok(false); };
        if doc.id() != key.document || doc.lineage() != key.lineage || doc.revision() != key.revision
            || state.version() != key.focus_version || surface.view() != Some(key.view)
            || !doc.view().is_ok_and(|view| view.tick == key.tick) { return Ok(false); }
        let selected = hit.behind.unwrap_or_else(|| hit.pair());
        if delayed || hit.behind.is_some() { select(documents, key.document, Some(selected.0), selected.1, false, false, session)?; }
        self.last_tap = Some(JointTap { key: *key, at: gesture.start, up, selected });
        Ok(true)
    }

    /// Today's `beginFigurePointerDrag`: the press selects what it named and, held on something that poses or moves,
    /// begins its drag (one history entry), which catches up with the pointer if it already moved. `modifiers` are the
    /// press's.
    fn begin_figure(&mut self, hit: Hit, modifiers: Modifiers, duplicate: bool, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let document = documents.active().ok_or_else(unavailable)?;
        let (id, selected) = (document.id(), document.view().is_ok_and(|view| view.selection.uids.contains(&hit.uid)));
        let handle_edit = self.handle_edit_held;
        // Alt on a joint rotates and scales the whole figure about it.
        let transform = modifiers.contains(Modifiers::ALT) && hit.joint >= 0 && !handle_edit;
        select(documents, id, Some(hit.uid), hit.joint, false, (hit.joint < 0 || transform) && selected, session)?;
        // A press released before its pick answered was a click: it selected and drags nothing.
        let Some(gesture) = self.gesture.as_ref() else { return Ok(()) };
        if !gesture.held { self.gesture = None; return Ok(()); }
        // A static or 3D joint's handle and a figure's artwork only select.
        if hit.select_only && !transform { return Ok(()); }
        let Some(start) = document_point(surface, gesture.start) else { return Ok(()) };
        // The right button (or the dock'"'"'s Bend): the joint'"'"'s drag bends it, and R'"'"'s handle drag bends the handle.
        let bend = gesture.bend;
        let (kind, begun) = if duplicate {
            let options = object(&[("pasteMode", Value::str(if self.unique_duplicates { "unique" } else { "instance" }))]);
            (DragKind::Figures, answers::call(documents, id, "beginDuplicateDrag", &[options], session)?.truthy())
        } else if handle_edit {
            answers::call(documents, id, "beginHandleEditDrag", &[object(&[("bend", Value::Bool(bend))])], session)?;
            (DragKind::HandleEdit { bend }, true)
        } else if transform {
            let options = object(&[("rotate", Value::Bool(true)), ("scale", Value::Bool(true)), ("joint", Value::Num(f64::from(hit.joint)))]);
            answers::call(documents, id, "beginFigureHandleDrag", &[Value::Num(start[0]), Value::Num(start[1]), options], session)?;
            (DragKind::Transform, true)
        } else if hit.joint >= 0 {
            answers::call(documents, id, "beginDrag", &[Value::str("Pose joint")], session)?;
            (if bend { DragKind::Bend } else { DragKind::Joint }, true)
        } else {
            answers::call(documents, id, "beginTranslationDrag", &[Value::str("Move connected figures")], session)?;
            (DragKind::Figures, true)
        };
        if !begun { self.gesture = None; return Ok(()); }
        let offset = (hit.kind == HitKind::Body && !transform).then(|| [hit.point[0] - start[0], hit.point[1] - start[1]]);
        let constrain = modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META);
        let Some(gesture) = self.gesture.as_mut() else { return Ok(()) };
        gesture.drag = Some(Drag { document: id, kind, start, moved: false, constrain, axis: None, offset, delta: [0.0; 2], move_pins: false, duplicate, applied: gesture.start });
        if gesture.last != gesture.start { return self.apply(false, documents, surface, session); }
        Ok(())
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
            gesture.drag = Some(Drag { document: id, kind: DragKind::Tween { value, last_x: start_x }, start: [0.0; 2], moved: false, constrain: false, axis: None, offset: None, delta: [0.0; 2], move_pins: false, duplicate: false, applied: [0.0; 2] });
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

    /// The drawn picture is the session's frame on show, made at once (the stage's next refresh shows it).
    fn show(&mut self, documents: &mut Documents, document: DocumentId, surface: &Surface) {
        if let Some(shown) = documents.shown_scene(document) {
            self.shown = self.shown.wrapping_add(1);
            surface.set_shown(Some(crate::engine::Shown { serial: self.shown, prepared: shown.prepared.clone(), frame: shown.frame.clone(), scene: shown.scene.clone() }));
        }
    }

    /// The drag follows the pointer, as today's `moveCanvasPointer` makes it: the session edits the gesture for this
    /// move (a joint posed, figures moved with every figure joined to them, a figure rotated and scaled, a handle edited)
    /// and the stage draws the session's frame of it. A release (`up`) is applied only where it differs from the last
    /// move, as `endDrag` does.
    fn apply(&mut self, up: bool, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let mode = self.tween;
        let pose = (self.isolate_held || self.isolate_mode, self.depth_held);
        let Some(gesture) = self.gesture.as_mut() else { return Ok(()); };
        let Some(drag) = gesture.drag.as_mut() else { return Ok(()); };
        let shift = gesture.modifiers.contains(Modifiers::SHIFT);
        let ctrl = gesture.modifiers.contains(Modifiers::CTRL) || gesture.modifiers.contains(Modifiers::META);
        // The tween: the pointer's sideways travel moves the value (dx / 300, dx / 3000 with Shift), every move one call.
        if let DragKind::Tween { value, last_x } = &mut drag.kind {
            let x = gesture.last[0];
            if x == *last_x { return Ok(()); }
            let low = if mode == TweenType::Neighbor { -1.0 } else { 0.0 };
            *value = (*value + (x - *last_x) / if shift { 3000.0 } else { 300.0 }).clamp(low, 1.0);
            *last_x = x;
            drag.moved = true;
            let (document, value) = (drag.document, *value);
            answers::call(documents, document, "updateTween", &[Value::Num(value), Value::str(mode.mode())], session)?;
            self.show(documents, document, surface);
            return Ok(());
        }
        if up && (gesture.last == drag.applied || matches!(drag.kind, DragKind::Transform)) { return Ok(()); }
        // A pen or a finger wobbles: the drag edits nothing until the press leaves its slop (a release inside it neither).
        gesture.past = gesture.past || (gesture.last[0] - gesture.start[0]).hypot(gesture.last[1] - gesture.start[1]) >= gesture.slop;
        if !gesture.past { return Ok(()); }
        let (Some(point), Some(view)) = (document_point(surface, gesture.last), surface.view()) else { return Ok(()); };
        drag.applied = gesture.last;
        drag.moved = true;
        let document = drag.document;
        match drag.kind {
            // Today's `bendJoint(p + offset, {stretch, isolate, snapTolerance, pixel})` on every move.
            DragKind::Bend => {
                let offset = drag.offset.unwrap_or([0.0; 2]);
                let options = object(&[
                    ("stretch", Value::Bool(ctrl || gesture.stretch)), ("isolate", Value::Bool(pose.0)),
                    ("snapTolerance", Value::Num(6.0 / view.zoom)), ("pixel", Value::Num(1.0 / view.zoom)),
                ]);
                answers::call(documents, document, "bendJoint", &[Value::Num(point[0] + offset[0]), Value::Num(point[1] + offset[1]), options], session)?;
            }
            DragKind::Joint => {
                let offset = drag.offset.unwrap_or([0.0; 2]);
                let anchor = drag.offset.map_or(drag.start, |offset| [drag.start[0] + offset[0], drag.start[1] + offset[1]]);
                let options = object(&[
                    ("stretch", Value::Bool(ctrl || gesture.stretch)), ("isolate", Value::Bool(pose.0)), ("snapTolerance", Value::Num(6.0 / view.zoom)),
                    ("alternate", Value::Bool(shift)), ("depth", Value::Bool(pose.1)), ("pixel", Value::Num(1.0 / view.zoom)),
                    ("anchor", object(&[("x", Value::Num(anchor[0])), ("y", Value::Num(anchor[1]))])),
                ]);
                answers::call(documents, document, "poseJoint", &[Value::Num(point[0] + offset[0]), Value::Num(point[1] + offset[1]), options], session)?;
            }
            DragKind::Figures => {
                let (dx, dy) = (point[0] - drag.start[0], point[1] - drag.start[1]);
                if drag.constrain && drag.axis.is_none() && dx.hypot(dy) > 0.5 { drag.axis = Some(if dx.abs() >= dy.abs() { Axis::X } else { Axis::Y }); }
                drag.delta = [if drag.axis == Some(Axis::Y) { 0.0 } else { dx }, if drag.axis == Some(Axis::X) { 0.0 } else { dy }];
                drag.move_pins = shift;
                let options = object(&[("fromStart", Value::Bool(true)), ("movePins", Value::Bool(shift))]);
                answers::call(documents, document, "moveSelection", &[Value::Num(drag.delta[0]), Value::Num(drag.delta[1]), options], session)?;
            }
            DragKind::HandleEdit { bend } => {
                answers::call(documents, document, "editHandlePosition", &[Value::Num(point[0]), Value::Num(point[1]), object(&[("bend", Value::Bool(bend))])], session)?;
            }
            DragKind::Transform => {
                answers::call(documents, document, "transformFigureHandle", &[Value::Num(point[0]), Value::Num(point[1]), object(&[("ctrlKey", Value::Bool(ctrl)), ("shiftKey", Value::Bool(shift))])], session)?;
            }
            DragKind::Tween { .. } => {}
        }
        self.show(documents, document, surface);
        Ok(())
    }

    /// The button went up: a waiting press that did not travel toggles its figure; a drag is committed as one history
    /// entry (with Edit together on, a figure move is made on every chosen frame instead, as `moveSelected` makes it).
    fn finish(&mut self, documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState, session: &mut answers::Session) -> Result<(), Msg> {
        if let Some(Wait::Toggle { hit, moved: false, .. }) = self.gesture.as_mut().and_then(|gesture| gesture.wait.take())
            && let Some(id) = documents.active().map(|doc| doc.id()) {
            select(documents, id, Some(hit.uid), -1, true, false, session)?;
        }
        let Some(drag) = self.gesture.as_mut().and_then(|gesture| gesture.drag.take()) else { return Ok(()); };
        // A tween that never moved changes nothing: it is cancelled, not committed.
        if let DragKind::Tween { .. } = &drag.kind && !drag.moved {
            surface.set_shown(None);
            return answers::call(documents, drag.document, "cancelDrag", &[], session).map(drop);
        }
        let range = documents.get(drag.document).and_then(|doc| crate::range::Range::of(view_state, doc));
        if let (DragKind::Figures, true, false, Some(range)) = (&drag.kind, drag.moved, drag.duplicate, range) {
            answers::call(documents, drag.document, "cancelDrag", &[], session)?;
            let options = object(&[("movePins", Value::Bool(drag.move_pins))]);
            let moved = answers::call(documents, drag.document, "moveSelectionInFrames", &[Value::Num(drag.delta[0]), Value::Num(drag.delta[1]), range.value(), options], session);
            if moved.is_err() { surface.set_shown(None); } else { surface.release_translations(); }
            return moved.map(drop);
        }
        let committed = answers::call(documents, drag.document, "commitDrag", &[], session);
        // What the drag drew ends with the revision that holds it, so no frame shows the old pose; a drag that changed
        // nothing has no such revision and the document's picture is the same.
        if committed.as_ref().is_ok_and(Value::truthy) { surface.release_translations(); } else { surface.set_shown(None); }
        committed.map(drop)
    }

    /// The press ended without a release (the pointer was lost, the window blurred): the drag is undone.
    pub fn abort(&mut self, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) {
        let Some(gesture) = self.gesture.take() else { return; };
        if let Some(drag) = gesture.drag {
            surface.set_shown(None);
            let _ = answers::call(documents, drag.document, "cancelDrag", &[], session);
        }
    }

    /// A pointer was lost (the platform cancelled it: a palm, a gesture the system took, a second finger): its pick is
    /// dropped and the edit its press began is undone. `None`: every pointer.
    pub fn cancel_gesture(&mut self, pointer: Option<u32>, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) {
        self.last_tap = None;
        self.cancel_pointer(pointer);
        if self.gesture.as_ref().is_some_and(|gesture| pointer.is_none_or(|id| gesture.pointer == id)) { self.abort(documents, surface, session); }
    }

    /// A second finger landed while this press is down (`crate::stage::touch`): what the pair means. A press dragging a
    /// joint keeps dragging it, and its segment stretches while another finger is down; a press on a figure's origin or
    /// artwork lets the pair turn and spread that figure (its move so far is undone). Anything else (empty canvas, a pick
    /// that has not answered, the Tweener) is left for the caller to undo, and the fingers move the view.
    pub fn second_finger(&mut self, documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> crate::stage::touch::Together {
        use crate::stage::touch::Together;
        self.last_tap = None;
        let Some(gesture) = self.gesture.as_mut().filter(|gesture| gesture.held) else { return Together::View };
        gesture.tap = None;
        let joint_drag = gesture.drag.as_ref().is_some_and(|drag| matches!(drag.kind, DragKind::Joint));
        let hit = gesture.hit;
        match hit {
            Some(hit) if joint_drag && matches!(hit.kind, HitKind::Joint | HitKind::Body) => {
                self.set_stretch(true);
                Together::Stretch
            }
            Some(hit) if self.tool == crate::stage::Tool::Select && matches!(hit.kind, HitKind::Origin | HitKind::Artwork) && hit.root.iter().all(|v| v.is_finite()) => {
                let Some(document) = documents.active().map(|document| document.id()) else { return Together::View };
                self.cancel();
                self.abort(documents, surface, session);
                self.twist = Some(Twist { document, joint: hit.joint.max(0), root: hit.root, begun: false });
                Together::Twist
            }
            _ => Together::View,
        }
    }

    /// The joint's drag stretches its segment (a second finger is down), or poses it again.
    pub fn set_stretch(&mut self, on: bool) {
        if let Some(gesture) = self.gesture.as_mut() { gesture.stretch = on; }
    }

    /// Two fingers turn and spread a figure: begun, and not yet committed or undone.
    pub fn twisting(&self) -> bool { self.twist.is_some_and(|twist| twist.begun) }

    /// The pair moved from `start` (where the two fingers were when the second landed) to `now`, in stage points: the
    /// figure turns by the turn of the line between them and scales by its change of length, about its origin. The
    /// session's Transform figure edit (what Alt and a joint's drag make) follows a handle at the origin plus that line,
    /// so the whole gesture is one history entry, from `beginFigureHandleDrag` to `commitDrag`.
    pub fn twist(&mut self, start: [[f64; 2]; 2], now: [[f64; 2]; 2], documents: &mut Documents, surface: &Surface, session: &mut answers::Session) -> Result<(), Msg> {
        let Some(twist) = self.twist else { return Ok(()) };
        let points = [start[0], start[1], now[0], now[1]].map(|point| document_point(surface, point));
        let [Some(a0), Some(b0), Some(a), Some(b)] = points else { return Ok(()) };
        let handle = |a: [f64; 2], b: [f64; 2]| [twist.root[0] + b[0] - a[0], twist.root[1] + b[1] - a[1]];
        if !twist.begun {
            let [x, y] = handle(a0, b0);
            let options = object(&[("rotate", Value::Bool(true)), ("scale", Value::Bool(true)), ("joint", Value::Num(f64::from(twist.joint)))]);
            let begun = answers::call(documents, twist.document, "beginFigureHandleDrag", &[Value::Num(x), Value::Num(y), options], session);
            match begun {
                Ok(value) if value.truthy() => self.twist = Some(Twist { begun: true, ..twist }),
                Ok(_) => { self.twist = None; return Ok(()); }
                Err(message) => { self.twist = None; return Err(message); }
            }
        }
        let [x, y] = handle(a, b);
        answers::call(documents, twist.document, "transformFigureHandle", &[Value::Num(x), Value::Num(y), object(&[("ctrlKey", Value::Bool(false)), ("shiftKey", Value::Bool(false))])], session)?;
        self.show(documents, twist.document, surface);
        Ok(())
    }

    /// The pair lifted (`commit`: one history entry) or was cancelled (the figure is as it was).
    pub fn end_twist(&mut self, commit: bool, documents: &mut Documents, surface: Option<&Surface>, session: &mut answers::Session) -> Result<(), Msg> {
        let Some(twist) = self.twist.take().filter(|twist| twist.begun) else { return Ok(()) };
        let result = answers::call(documents, twist.document, if commit { "commitDrag" } else { "cancelDrag" }, &[], session);
        if let Some(surface) = surface {
            if commit && result.as_ref().is_ok_and(Value::truthy) { surface.release_translations(); } else { surface.set_shown(None); }
        }
        result.map(drop)
    }

    /// A finger's tap while another stays down: the pick under it toggles that figure in the selection (Shift's click).
    pub fn toggle_at(&mut self, point: [f64; 2], documents: &mut Documents, surface: &Surface, view_state: &crate::view_state::ViewState) -> Result<(), Msg> {
        self.submit_job(Job::Toggle, point, Modifiers::NONE, documents, surface, view_state)
    }
}

/// Join's attach pick (`crate::figures`): the figure to join, the figures it may join, Edit together's frames (`null`: the
/// playhead's), and the document and revision it began on (any change ends it).
#[derive(Clone, Debug, PartialEq)]
pub struct Attach {
    pub document: DocumentId,
    pub revision: u64,
    pub uid: u32,
    pub targets: Vec<u32>,
    pub range: Value,
}

impl Tools {
    /// The attach pick begins: the next left press on a joint of a target joins `attach.uid` there.
    pub fn begin_attach(&mut self, attach: Attach) {
        self.cancel();
        self.attach = Some(attach);
    }
    pub fn end_attach(&mut self) { self.attach = None; }
    /// The figure the attach pick joins, while it is on.
    pub fn attaching(&self) -> Option<u32> { self.attach.as_ref().map(|attach| attach.uid) }
    /// A status a finished edit of the tools left (today's "Figures attached"), once.
    pub fn take_notice(&mut self) -> Option<Msg> { self.notice.take() }
    /// What the last menu press landed on, once.
    pub fn take_pressed(&mut self) -> Option<crate::actions::Pressed> { self.pressed.take() }
}

/// Two fingers on a figure: the selected figures (and what is joined below them) turn and scale about its origin.
#[derive(Clone, Copy, Debug)]
struct Twist { document: DocumentId, joint: i32, root: [f64; 2], begun: bool }

impl Gesture {
    /// Whether the press travelled past the slop a waiting press needs before it drags (`Math.max(3, dragSlop(press))`).
    fn travelled(&self) -> bool { (self.last[0] - self.start[0]).hypot(self.last[1] - self.start[1]) >= WAIT_SLOP.max(self.slop) }
}

fn object(fields: &[(&str, Value)]) -> Value {
    let mut object = styk_doc::Obj::new();
    for (key, value) in fields { object.set(key, value.clone()); }
    Value::object(object)
}

/// `select(uid, joint, {toggle, add})`; no figure clears the selection.
fn select(documents: &mut Documents, id: DocumentId, uid: Option<u32>, joint: i32, toggle: bool, add: bool, session: &mut answers::Session) -> Result<Value, Msg> {
    let uid = uid.map_or(Value::Null, |uid| Value::Num(f64::from(uid)));
    answers::call(documents, id, "select", &[uid, Value::Num(f64::from(joint)), object(&[("toggle", Value::Bool(toggle)), ("add", Value::Bool(add))])], session)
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
        Job::Press | Job::Menu(_) | Job::Twice | Job::Toggle | Job::Attach(_) => query(&request).map(Answer::Hit),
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

fn query(request: &Request) -> Result<Option<Hit>, ()> {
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
    // The attach pick shows, and takes, only the joints of the figures the selected one may join (today's `attaching`).
    let targets: Option<HashSet<u32>> = match &request.job { Job::Attach(targets) => Some(targets.iter().copied().collect()), _ => None };
    let options = picking::HandleOptions { selected_uid: request.selected, selected_joint: request.joint as i32, attaching: targets.is_some(), join_target_uids: targets.as_ref(),
        hidden_uids: Some(&hidden), locked_uids: Some(&locked), view_scale: request.key.view.zoom, ..Default::default() };
    let handles = picking::handles(&scene, &frame, &options).map_err(|_| ())?;
    let prepared = crate::stage::picking::Prepared { scene: &scene, frame: &frame, handles: &handles.handles };
    // Today's `pick(p, {preferSelected: altKey && !handleEditHeld, artwork: true})`: visible handles first, then the
    // hidden static endpoints, then the artwork (a segment's body before the figure's).
    let preferred = (request.modifiers.contains(Modifiers::ALT) && !request.handle_edit).then_some(request.selected).flatten();
    let root = |uid: u32| scene.objects.iter().find(|object| object.uid == uid).map_or([f64::NAN; 2], |object| object.root);
    let handle_hit = |handle: &picking::Handle| Hit { behind: None, uid: handle.uid, joint: handle.joint, root: root(handle.uid), id: handle.id,
        kind: if handle.kind == picking::Kind::Origin { HitKind::Origin } else { HitKind::Joint },
        select_only: handle.action == picking::Action::Select, point: handle.point };
    if targets.is_some() {
        return Ok(prepared.hover(world, matrix, None, request.kind.reach()).map(|hit| handle_hit(&handles.handles[hit.handle])));
    }
    if request.handles {
        if let Some(hit) = prepared.hover(world, matrix, preferred, request.kind.reach()) {
            if request.repeat_tap && let Some(uid) = request.selected
                && let Some((current, next)) = crate::stage::picking::overlapping(&handles.handles, (uid, request.joint as i32), hit.handle, world, matrix) {
                let other = &handles.handles[next];
                return Ok(Some(Hit { behind: Some((other.uid, other.joint)), ..handle_hit(&handles.handles[current]) }));
            }
            return Ok(Some(handle_hit(&handles.handles[hit.handle])));
        }
        let static_handles = picking::handles(&scene, &frame, &picking::HandleOptions { select_static: true, ..options }).map_err(|_| ())?;
        let static_prepared = crate::stage::picking::Prepared { scene: &scene, frame: &frame, handles: &static_handles.handles };
        if let Some(hit) = static_prepared.hover(world, matrix, preferred, request.kind.reach()) { return Ok(Some(handle_hit(&static_handles.handles[hit.handle]))); }
    }
    // Neither artwork nor a segment's body is pressed while handles are being edited.
    if request.handle_edit { return Ok(None); }
    // Use the same alpha-aware, topmost artwork query as today's stage; no bounds-only substitute.
    // The picker is local to a press, so decoded pictures cannot accumulate across documents.
    if cancelled() { return Err(()); }
    let body = styk_export::pick::artwork_cancellable(&mut styk_export::pick::Picker::default(), doc, &generation.assets, &frame, world, request.key.view.zoom, &hidden, &locked, &cancelled).map_err(|_| ())?;
    if cancelled() { return Err(()); }
    // A press on a line's body poses the joint it ends in (`segment-body`, at that joint's point).
    if request.segments && let Some(hit) = prepared.segment(world, &picking::SegmentPickOptions { uid: body.map(|hit| hit.uid), scale: request.key.view.zoom, padding: request.kind.segment_reach() }).map_err(|_| ())? {
        let handle = &handles.handles[hit.handle];
        return Ok(Some(Hit { kind: HitKind::Body, ..handle_hit(handle) }));
    }
    // The figure's artwork only selects it.
    Ok(body.map(|hit| Hit { behind: None, uid: hit.uid, joint: -1, kind: HitKind::Artwork, select_only: true, root: root(hit.uid), id: 0,
        point: root(hit.uid) }))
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
                cancel: Cancel::new(), focus: focus.map(|id| vec![id.to_owned()].into()), point: view.document_to_stage([480., 280.], [960, 540], None), selected: None, joint: -1, modifiers: Modifiers::NONE, job: Job::Press, handles: true, segments: true, handle_edit: false, repeat_tap: false, kind: crate::stage::input::PointerKind::Mouse,
            }, records, source: source.clone() };
            assert_eq!(query(&request).unwrap().map(Hit::pair), expected, "saved={saved}, focus={focus:?}");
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
            let request = Request { press: Press { serial: 1, key, cancel: cancel.clone(), focus: None, point: [0., 0.], selected: None, joint: -1, modifiers: Modifiers::NONE, job: Job::Press, handles: true, segments: true, handle_edit: false, repeat_tap: false, kind: crate::stage::input::PointerKind::Mouse }, source: Arc::new(Source { generation, dropped }), records: Value::Null };
            assert!(tools.lane.as_ref().unwrap().submit(request).is_ok());
            entered_rx.recv_timeout(Duration::from_secs(20)).unwrap();
            if teardown { drop(tools); } else { tools.cancel(); drop(tools); }
            assert!(cancel.is_cancelled());
            finished_rx.recv_timeout(Duration::from_secs(20)).unwrap();
            assert_ne!(dropped_rx.recv_timeout(Duration::from_secs(20)).unwrap(), std::thread::current().id());
        }
    }
}
