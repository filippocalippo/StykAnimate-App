//! The Build workspace: a bounded session on one figure definition (`src/builder-mode.mjs`,
//! `src/builder-session.mjs`, `src/builder-construction.mjs`, the Build parts of `src/app.mjs`).
//!
//! The builder never edits a document itself: every change is a `styk-edit` session command (`addSegment`,
//! `splitBuilderSegments`, `beginRigDrag`, …), one history entry each. It owns what today's controller owns: which
//! definition the session is bound to and what the document's history looked like when it began (so Done knows whether
//! anything changed and Discard can undo it), the tool, the gesture in progress and its smart snapping, the chain and
//! polygon drafts, the aids (snap, whole branch, static handles, highlight, construction background, timeline), the
//! copied appearance, and the Structure panel's model.
//!
//! The stage hands it the joints on show of the bound instance ([`Shown`], from the picture's handles, in document
//! units), so a press is answered on the frame it happens with no pick worker in between.

pub mod fill;
pub mod rig;
pub mod rig_test;
pub mod snap;
pub mod structure;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod rig_tests;

use std::collections::HashSet;
use std::sync::Arc;

use crate::answers;
use crate::commands::CommandId;
use crate::documents::{DocumentId, Documents};
use crate::engine::Value;
use crate::i18n::{Label, Msg};
use styk_doc::Obj;
use styk_services::input::Modifiers;

pub use structure::{Badge, Fill, Kind, Row, Tree, Zone};

/// The Build rail's tools (`RAIL_TOOLS.rig`): Edit joints, Select figure, Line, Chain pen, Circle, Polygon, Pan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Rig,
    Select,
    Line,
    Chain,
    Circle,
    Polygon,
    Hand,
}

impl Tool {
    pub const RAIL: [Tool; 7] = [Tool::Rig, Tool::Select, Tool::Line, Tool::Chain, Tool::Circle, Tool::Polygon, Tool::Hand];

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Rig => "nodes",
            Tool::Select => "cursor",
            Tool::Line => "line",
            Tool::Chain => "builder-chain",
            Tool::Circle => "circle",
            Tool::Polygon => "polygon",
            Tool::Hand => "hand",
        }
    }

    /// The rail's name for it in Build (`WORKSPACE_NAMES.rig`, else the markup's).
    pub fn label(self) -> Msg {
        Msg::new(match self {
            Tool::Rig => "rail.editJoints",
            Tool::Select => "rail.selectFigure",
            Tool::Line => "chrome.line",
            Tool::Chain => "chrome.chainPen",
            Tool::Circle => "chrome.circle",
            Tool::Polygon => "chrome.polygon",
            Tool::Hand => "chrome.panCanvas",
        })
    }

    /// The registry command that picks it, where the registry has one.
    pub fn command(self) -> Option<CommandId> {
        match self {
            Tool::Rig => Some(CommandId::ToolRig),
            Tool::Select => Some(CommandId::ToolSelect),
            Tool::Line => Some(CommandId::ToolLine),
            Tool::Circle => Some(CommandId::ToolCircle),
            Tool::Polygon => Some(CommandId::ToolPolygon),
            Tool::Hand => Some(CommandId::ToolHand),
            Tool::Chain => None,
        }
    }

    /// The tools whose presses the builder answers itself; Select poses through the stage's tools and Pan is the
    /// stage's navigation.
    pub fn constructs(self) -> bool {
        !matches!(self, Tool::Select | Tool::Hand)
    }
}

/// What Edit joints does with a dragged joint (the stage header's "Drag: Move joint / Rotate branch").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RigMode {
    #[default]
    Move,
    Rotate,
}

/// Whether the session edits a figure that existed (every instance changes) or creates a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Edit,
    Create,
}

/// The answers of the exit question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exit {
    /// Keep the edits (edit: "Update figure"; create: "Import into scene").
    Keep,
    /// Edit mode only: keep the figure as it was and add the edited one beside it ("Import as new figure").
    ImportNew,
    /// Undo everything done in the builder.
    Discard,
    /// Close the question and stay.
    KeepEditing,
}

/// The switches of Build: smart snapping, whole branch, static handles, highlight, construction background, timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Aid {
    Snap,
    Branch,
    StaticHandles,
    Highlight,
    Construction,
    Timeline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Aids {
    pub snap: bool,
    pub branch: bool,
    pub static_handles: bool,
    pub highlight: bool,
    pub construction: bool,
    pub timeline: bool,
}

impl Default for Aids {
    fn default() -> Aids {
        // Today's defaults: snapping and static handles on, highlight and the construction colour off, the timeline hidden.
        Aids { snap: true, branch: false, static_handles: true, highlight: false, construction: false, timeline: false }
    }
}

/// The aids that are settings, as Settings holds them (`builderSmartSnapping`, `builderShowStaticHandles`,
/// `builderHighlightSegment`, `useBuilderCanvasColor`), and the construction background's colour (`builderCanvasColor`).
/// The core hands them over on every refresh; switching one switches its setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    pub snap: bool,
    pub static_handles: bool,
    pub highlight: bool,
    pub construction: bool,
    pub color: Option<[u8; 3]>,
}

/// A press, a move or a release on the stage, in document units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// What the person did in Build.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The workspace switch asked for Build.
    Enter,
    /// The workspace switch or Done asked to leave: leaves at once when nothing changed, else asks.
    RequestExit,
    /// The exit question's answer.
    Answer(Exit),
    Tool(Tool),
    RigMode(RigMode),
    Toggle(Aid),
    /// A Structure row: select a part (Shift toggles it into the selection).
    Select { index: usize, toggle: bool },
    /// A Structure row double-clicked: the whole branch.
    SelectBranch(usize),
    /// A Structure fill row.
    SelectFill(usize),
    /// A Structure row's twisty.
    Fold(usize),
    /// The figure's name typed in Structure.
    Rename(String),
    /// A Structure row dropped on another.
    Reparent { dragged: usize, target: usize, zone: Zone },
    /// The chain or polygon draft: finish, cancel, remove the last point. Cancel also ends a rig pick.
    Finish,
    Cancel,
    Back,
    /// A control of the Rig section changed (its id, as [`rig::Panel`] names it, and the new value).
    Rig { id: Arc<str>, change: rig::Change },
    /// Something done in the open Test rig.
    Test(rig_test::Event),
}

/// A joint of the bound instance, as the picture on show draws it, in document units. `joint` is its place in the
/// definition's parts, or -1 for the figure's origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Joint {
    pub joint: i32,
    pub at: [f64; 2],
}

/// The bound instance on show: its joints and the stage's zoom (screen radii become document radii by it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    pub uid: Option<u32>,
    pub joints: Vec<Joint>,
    pub zoom: f64,
    /// How near a press must be to a joint to take it, in stage pixels (the pointer's: 8 for a mouse, 24 for a finger).
    pub reach: f64,
}

impl Shown {
    fn at(&self, joint: i32) -> Option<[f64; 2]> {
        self.joints.iter().find(|j| j.joint == joint).map(|j| j.at)
    }
    fn radius(&self, pixels: f64) -> f64 {
        pixels / if self.zoom > 0.0 { self.zoom } else { 1.0 }
    }
    fn nearest(&self, p: [f64; 2], radius: f64, parts_only: bool) -> Option<Joint> {
        let mut best = None;
        let mut distance = radius * radius;
        for joint in &self.joints {
            if parts_only && joint.joint < 0 { continue; }
            let d = (p[0] - joint.at[0]).powi(2) + (p[1] - joint.at[1]).powi(2);
            if d <= distance { distance = d; best = Some(*joint); }
        }
        best
    }
}

/// What the stage must do after a builder event: draw the session's frame (a drag in progress), let it go (the drag
/// was committed), or drop it (cancelled).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Picture {
    #[default]
    Keep,
    Session,
    Release,
    Drop,
    /// Draw the open Test rig's copy (it opened or changed).
    Test,
}

/// What a builder event came to, for the core.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub picture: Picture,
    /// Something to say over the stage.
    pub notice: Option<Msg>,
    /// Build began or ended: the band and the workspace switch follow.
    pub entered: bool,
    pub left: bool,
    /// The stage's own tool follows Build's (Select poses, Pan pans).
    pub stage_tool: Option<crate::stage::Tool>,
    /// The document changed: its frame and panels refresh.
    pub edited: bool,
    /// Frame this extent (document units) on the stage: the Test rig's Fit.
    pub fit: Option<([f64; 2], [f64; 2])>,
    /// A session command that runs on the document's worker (Import as new figure's `importFigure`): the method and its
    /// arguments.
    pub call: Option<(String, Vec<Value>)>,
}

/// The bound session (`BuilderSession`).
#[derive(Clone, Debug, PartialEq)]
struct Bound {
    document: DocumentId,
    lineage: u64,
    mode: Mode,
    type_id: Option<u32>,
    uid: Option<u32>,
    /// The history when the session began: anything since is the session's.
    undo: usize,
    newest: Option<u64>,
    /// The figure definitions that existed when a create session began: the first new one is adopted.
    known: Vec<u32>,
    /// The definition as an edit session found it: what a discard puts back when the history no longer holds every entry
    /// of the session (`baselineFigure`).
    baseline: Option<Value>,
}

/// A press being dragged.
#[derive(Clone, Debug, PartialEq)]
enum Gesture {
    /// Line or Circle: from the start joint to the pointer.
    Stroke { circle: bool, start: [f64; 2], current: [f64; 2], snapped: Option<snap::Snapped>, index: snap::Index },
    /// Edit joints: the joint follows the pointer through `editRigJoint`; `begun` once it moved.
    Rig { joint: usize, begun: bool, start: [f64; 2], origin: [f64; 2], index: snap::Index },
    /// Edit joints with the right button: the selected joint bends through `bendJoint`; `begun` once it travelled 4 points.
    Bend { begun: bool, start: [f64; 2] },
}

/// The chain pen's points.
#[derive(Clone, Debug, PartialEq)]
struct Chain {
    points: Vec<[f64; 2]>,
    parent: f64,
    current: [f64; 2],
    index: snap::Index,
}

/// The polygon's joints so far (segment ids; 0 is the origin), and where they are.
#[derive(Clone, Debug, PartialEq)]
struct PolygonDraft {
    handles: Vec<f64>,
    points: Vec<[f64; 2]>,
}

/// A duplicate waiting for the joint it hangs from (`state.duplicatePlacement`): the part (or branch) copied, by its handle.
#[derive(Clone, Debug, PartialEq)]
struct Placing {
    uid: u32,
    handle: f64,
    branch: bool,
    lineage: u64,
}

/// A copied appearance (`state.builderAppearance`): colour and thickness.
#[derive(Clone, Debug, PartialEq)]
struct Appearance {
    color: Value,
    thickness: f64,
}

/// What a stroke being drawn looks like: the colour and width the new part will have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub color: [u8; 3],
    /// In document units; 0 previews as a hairline.
    pub width: f64,
}

/// The construction preview over the stage, in document units.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// The path being drawn: the chain's points, a line's two ends, the polygon's joints.
    pub path: Vec<[f64; 2]>,
    /// The rubber band from the last point to the pointer.
    pub band: Option<([f64; 2], [f64; 2])>,
    /// A circle being drawn: centre and radius.
    pub circle: Option<([f64; 2], f64)>,
    /// Markers at each point of a chain or polygon.
    pub markers: Vec<[f64; 2]>,
    pub stroke: Option<Stroke>,
    /// Where the pointer snapped, and to what.
    pub snapped: Option<snap::Snapped>,
    /// The polygon draft closes back to its first point.
    pub closed: bool,
}

/// What Build draws over the stage's picture, in stage points (the stage's logical pixels), for a front end to draw on
/// top of it: the construction preview, Highlight part's guides, the rig guides, the parts selected together and the Test
/// rig's handles. Made by [`crate::app::Core::build_overlay`] from the model and the stage's view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// The chain's or polygon's points so far, joined; `closed` joins the last to the first (a polygon of three or more).
    pub path: Vec<[f64; 2]>,
    pub closed: bool,
    /// The rubber band from the last point (or a line's start) to the pointer.
    pub band: Option<[[f64; 2]; 2]>,
    /// A circle being drawn: its centre and radius.
    pub circle: Option<([f64; 2], f64)>,
    /// A dot at each point of a chain or polygon.
    pub markers: Vec<[f64; 2]>,
    /// The new part's colour and width (stage points; 0 draws a hairline, dashed).
    pub stroke: Option<([u8; 3], f64)>,
    /// Where the pointer snapped and to what (`Joint`, `Midpoint`, `Align`, `Length`, today's words).
    pub snapped: Option<([f64; 2], &'static str)>,
    /// Highlight part (F12): a guide over the selected part or its branch, each from its parent's joint to its own.
    pub highlight: Vec<[[f64; 2]; 2]>,
    /// The selected connector's anchor A, its sliding joint and its anchor B (dashed, A and B labelled).
    pub connector: Option<[[f64; 2]; 3]>,
    /// Rings on the joints a legacy follow is driven by.
    pub rings: Vec<[f64; 2]>,
    /// The parts the selected part's Smart Stretch drives (a translucent line each).
    pub driven: Vec<[[f64; 2]; 2]>,
    /// The joints of every part selected together, beyond the one the stage marks.
    pub selected: Vec<[f64; 2]>,
    /// The Test rig's handles, the selected one marked.
    pub test: Vec<([f64; 2], bool)>,
}

/// The stage header's message while a tool or draft is active (`modeMessage`).
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub icon: &'static str,
    pub title: Msg,
    pub message: Msg,
    /// The mode has a Cancel beside its message (a rig pick, a placement): it sends [`Event::Cancel`].
    pub cancel: bool,
}

/// The chain or polygon draft's controls in the stage header: a count, Finish and Cancel.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub polygon: bool,
    pub count: Msg,
    pub can_finish: bool,
}

/// The exit question (`requestExit`).
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub mode: Mode,
    pub name: Label,
}

/// Everything Build's views draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub active: bool,
    pub mode: Option<Mode>,
    /// The figure's name ("" for a new figure not drawn yet).
    pub name: String,
    pub tree: Tree,
    /// Structure's empty state.
    pub empty: Option<Msg>,
    pub tool: Tool,
    pub rig_mode: RigMode,
    pub aids: Aids,
    pub hint: Option<Hint>,
    pub draft: Option<Draft>,
    pub preview: Preview,
    pub question: Option<Question>,
    /// Every part selected together (Shift on the canvas or in Structure, the dock's Add, a tap while a finger is held), the
    /// active one among them. Structure's rows mark each.
    pub selected_parts: Vec<usize>,
    /// Visible Structure rows highlighted by Select branch. A presentation range only: actions and
    /// history must continue to distinguish one branch from several Shift-selected parts.
    pub selected_branch_rows: std::ops::Range<usize>,
    /// The selected part, if one.
    pub selected: Option<usize>,
    pub can_paste: bool,
    /// The rig pick that is open: the next press on a joint answers it.
    pub pick: Option<rig::Pick>,
    /// The selected part's rig, for the Rig section of Build's Properties.
    pub rig: Option<Arc<rig::Panel>>,
    /// The selected part's connector and Smart Stretch guides, as joints of the definition.
    pub guides: rig::Guides,
    /// The open Test rig.
    pub test: Option<Arc<rig_test::Model>>,
    /// A duplicate waits for the joint it hangs from: `Some(true)` for a whole branch.
    pub placing: Option<bool>,
    /// The construction background the stage shows while building (`builderBackgroundColor`): the colour, when the aid is on.
    pub construction_color: Option<[u8; 3]>,
}

/// Everything the model was built from: when none of it changed, it is not built again.
#[derive(Clone, Debug, Default, PartialEq)]
struct Key {
    document: Option<(DocumentId, u64)>,
    selection: Option<(Option<u32>, i64)>,
    folds: u64,
    fill: Option<usize>,
    bound: Option<Option<u32>>,
    /// The session's selected parts (their segment ids' bits).
    parts: Vec<u64>,
    branch_selected: bool,
}

/// The Build workspace's state. One per application: Build is one session at a time.
#[derive(Debug, Default)]
pub struct Builder {
    bound: Option<Bound>,
    tool: Tool,
    rig_mode: RigMode,
    aids: Aids,
    appearance: Option<Appearance>,
    folded: HashSet<u64>,
    folds: u64,
    selected_fill: Option<usize>,
    gesture: Option<Gesture>,
    chain: Option<Chain>,
    polygon: Option<PolygonDraft>,
    question: Option<Mode>,
    /// The rig pick that is open (`state.rigAnchorPick`).
    pick: Option<rig::Picking>,
    /// The open Test rig.
    test: Option<rig_test::RigTest>,
    /// A duplicate waiting for its parent joint.
    placing: Option<Placing>,
    /// The construction background's colour (Settings').
    color: Option<[u8; 3]>,
    /// The figure as the last model saw it: its name, tree and the bound instance's scale.
    tree: Tree,
    /// The parts selected together, by their place in the definition.
    parts: Vec<usize>,
    name: String,
    scale: f64,
    parents: Vec<Option<usize>>,
    /// The selected part's rig section and guides, as the last model saw them.
    rig: Option<Arc<rig::Panel>>,
    guides: rig::Guides,
    key: Key,
    model: Arc<Model>,
    version: u64,
    /// The serial of the last session frame handed to the stage (apart from the stage tools' own).
    serial: u64,
}

/// The registry commands the builder answers while Build is active.
pub fn handles(id: CommandId) -> bool {
    use CommandId as C;
    matches!(id, C::SplitSegment | C::UnsplitSegment | C::DeleteSingleSegment | C::DeleteSegment | C::MirrorSegment | C::MirrorSegmentVertical
        | C::MirrorBranch | C::MirrorBranchVertical | C::OriginSegment | C::DuplicateSegment | C::DuplicateBranch | C::SegmentOrderFront
        | C::SegmentOrderUp | C::SegmentOrderDown | C::SegmentOrderBack | C::CopyBuilderAppearance | C::PasteBuilderAppearance
        | C::ToggleBuilderBranch | C::ToggleBuilderSnap | C::BuilderHighlight | C::BuilderStaticHandles | C::BuilderCanvasColor
        | C::ToolLine | C::ToolCircle | C::ToolPolygon | C::ToolRig | C::FinishPolygon)
}

/// The everyday command a Build command stands for while building (Delete deletes the part, Ctrl+D duplicates it).
pub fn in_build(id: CommandId) -> CommandId {
    match id {
        CommandId::Delete => CommandId::DeleteSingleSegment,
        CommandId::Duplicate => CommandId::DuplicateSegment,
        CommandId::Mirror => CommandId::MirrorSegment,
        CommandId::MirrorVertical => CommandId::MirrorSegmentVertical,
        other => other,
    }
}

fn object(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs { out.set(*key, value.clone()); }
    Value::object(out)
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

fn point(p: [f64; 2]) -> Value {
    object(&[("x", Value::Num(p[0])), ("y", Value::Num(p[1]))])
}

/// `strokeSegments(points, scale)`: the parts a stroke through `points` adds, each with its length and angle in the
/// figure's own units. The arithmetic is V8's (`styk-math`): the values are stored in the document.
pub fn stroke_segments(points: &[[f64; 2]], scale: f64, kind: &str) -> Result<Vec<Value>, Msg> {
    if !scale.is_finite() || scale.abs() < 1e-8 {
        return Err(Msg::new("errors.builderConstruction.setANonzeroFigureScaleBeforeDrawing"));
    }
    let start = points.first().copied().unwrap_or([0.0, 0.0]);
    Ok(points.windows(2).map(|pair| {
        let (a, b) = (pair[0], pair[1]);
        let length = styk_math::hypot(b[0] - a[0], b[1] - a[1]) / scale.abs();
        let angle = styk_math::atan2(b[1] - a[1], b[0] - a[0]) - if scale < 0.0 { std::f64::consts::PI } else { 0.0 };
        object(&[("type", Value::str(kind)), ("length", Value::Num(length)), ("angle", Value::Num(angle)), ("start", point(start))])
    }).collect())
}

impl Builder {
    pub fn active(&self) -> bool {
        self.bound.is_some()
    }
    pub fn tool(&self) -> Tool {
        self.tool
    }
    pub fn aids(&self) -> Aids {
        self.aids
    }
    /// The scope Properties' style edits follow: the whole branch, or every part selected together (`usesBuilderBranch() ||
    /// editor.selectedSegmentIds.size > 1`).
    pub fn branch(&self) -> bool {
        self.bound.is_some() && (self.aids.branch || self.parts.len() > 1)
    }
    pub fn model(&self) -> &Arc<Model> {
        &self.model
    }
    /// Bumps whenever the model changes: a view runs again only then.
    /// A new serial for a session frame handed to the stage.
    pub fn next_serial(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1);
        (1 << 40) + self.serial
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    /// The bound instance, whose joints the stage hands back in [`Shown`].
    pub fn bound_uid(&self) -> Option<u32> {
        self.bound.as_ref().and_then(|bound| bound.uid)
    }

    /// The parts Highlight part draws a guide over: the selected part, or its whole branch while the branch scope is
    /// on, each with its parent (-1: the origin), as joints of the definition.
    pub fn highlight(&self, joint: i64) -> Vec<(i32, i32)> {
        let Ok(joint) = usize::try_from(joint) else { return Vec::new() };
        if joint >= self.parents.len() { return Vec::new(); }
        let mut parts = vec![joint];
        if self.aids.branch {
            let mut inside = vec![false; self.parents.len()];
            inside[joint] = true;
            loop {
                let mut grew = false;
                for (child, parent) in self.parents.iter().enumerate() {
                    if !inside[child] && parent.is_some_and(|parent| inside[parent]) { inside[child] = true; grew = true; }
                }
                if !grew { break; }
            }
            parts = (0..self.parents.len()).filter(|&i| inside[i]).collect();
        }
        parts.into_iter().map(|part| (part as i32, self.parents[part].map_or(-1, |parent| parent as i32))).collect()
    }
    /// Whether a press on the stage is the builder's (a construction tool, a draft or a rig pick open).
    pub fn takes_pointer(&self) -> bool {
        self.bound.is_some() && (self.tool.constructs() || self.chain.is_some() || self.polygon.is_some() || self.pick.is_some() || self.placing.is_some())
    }
    /// A rig pick or a duplicate placement waits for a press: Escape and the hint's Cancel end it.
    pub fn waiting(&self) -> bool {
        self.pick.is_some() || self.placing.is_some()
    }
    /// Whether a drag is under way (the stage's tool switches wait for it).
    pub fn dragging(&self) -> bool {
        self.gesture.is_some()
    }
    /// A chain or polygon draft is open: Enter, Escape and Backspace are its.
    pub fn drafting(&self) -> bool {
        self.chain.is_some() || self.polygon.is_some()
    }

    fn dirty(&mut self) {
        self.key = Key::default();
    }

    /// Runs one Build event.
    pub fn event(&mut self, event: Event, documents: &mut Documents, session: &mut answers::Session) -> Result<Outcome, Msg> {
        let mut outcome = Outcome::default();
        match event {
            Event::Enter => self.enter(documents, session, &mut outcome)?,
            Event::RequestExit => self.request_exit(documents, &mut outcome),
            Event::Answer(answer) => self.answer(answer, documents, session, &mut outcome)?,
            Event::Tool(tool) => {
                if self.gesture.is_some() { return Ok(outcome); }
                self.cancel_drafts();
                self.tool = tool;
                outcome.stage_tool = Some(if tool == Tool::Hand { crate::stage::Tool::Hand } else { crate::stage::Tool::Select });
            }
            Event::RigMode(mode) => self.rig_mode = mode,
            Event::Toggle(aid) => self.toggle(aid),
            Event::Select { index, toggle } => {
                let uid = self.instance(documents)?;
                self.selected_fill = None;
                let method = if toggle { "toggleSegment" } else { "select" };
                let args = if toggle { vec![Value::Num(f64::from(uid)), Value::Num(index as f64)] } else { vec![Value::Num(f64::from(uid)), Value::Num(index as f64), object(&[])] };
                self.call(documents, method, &args, session)?;
            }
            Event::SelectBranch(index) => {
                let uid = self.instance(documents)?;
                self.selected_fill = None;
                self.call(documents, "selectBranch", &[Value::Num(f64::from(uid)), Value::Num(index as f64)], session)?;
            }
            Event::SelectFill(index) => self.choose_fill(index as u32, documents, session)?,
            Event::Fold(index) => {
                if let Some(row) = self.tree.rows.iter().find(|row| row.index == index) {
                    let id = row.id.to_bits();
                    if !self.folded.remove(&id) { self.folded.insert(id); }
                    self.folds += 1;
                }
            }
            Event::Rename(name) => {
                let name = name.trim();
                if name.is_empty() || name == self.name { return Ok(outcome); }
                let name: String = name.chars().take(255).collect();
                self.instance(documents)?;
                self.call(documents, "updateFigureStyle", &[object(&[("name", Value::str(&name))])], session)?;
                outcome.edited = true;
            }
            Event::Reparent { dragged, target, zone } => {
                let segments = self.segments(documents);
                let Some((parent, before)) = structure::drop_plan(&segments, dragged, target, zone) else { return Ok(outcome); };
                let id = number(segments[dragged].get("segment_id")).unwrap_or(0.0);
                self.instance(documents)?;
                let mut options = vec![("parentId", Value::Num(parent))];
                if let Some(before) = before { options.push(("beforeId", Value::Num(before))); }
                self.call(documents, "moveBuilderSegment", &[Value::Num(id), object(&options)], session)?;
                outcome.edited = true;
            }
            Event::Finish => {
                if self.chain.is_some() { self.finish_chain(documents, session, &mut outcome)?; }
                else if self.polygon.is_some() { self.finish_polygon(documents, session, &mut outcome)?; }
            }
            Event::Cancel => { self.cancel_drafts(); self.pick = None; self.placing = None; }
            Event::Rig { id, change } => {
                if self.rig_change(&id, change, documents, session)? { outcome.edited = true; }
            }
            Event::Test(event) => {
                let Some(test) = &mut self.test else { return Ok(outcome) };
                match event {
                    rig_test::Event::Close => { self.test = None; outcome.picture = Picture::Drop; }
                    rig_test::Event::Fit => outcome.fit = test.extent(),
                    other => if test.event(other)? { outcome.picture = Picture::Test; },
                }
            }
            Event::Back => {
                if let Some(chain) = &mut self.chain {
                    if chain.points.len() > 1 { chain.points.pop(); } else { self.chain = None; }
                } else if let Some(polygon) = &mut self.polygon {
                    polygon.handles.pop();
                    polygon.points.pop();
                    if polygon.handles.is_empty() { self.polygon = None; }
                }
            }
        }
        self.dirty();
        Ok(outcome)
    }

    /// The aids that are settings, as Settings holds them now.
    pub fn set_saved(&mut self, saved: Saved) {
        let aids = &mut self.aids;
        (aids.snap, aids.static_handles, aids.highlight, aids.construction) = (saved.snap, saved.static_handles, saved.highlight, saved.construction);
        self.color = saved.color;
    }

    fn toggle(&mut self, aid: Aid) {
        let aids = &mut self.aids;
        match aid {
            Aid::Snap => aids.snap = !aids.snap,
            Aid::Branch => aids.branch = !aids.branch,
            Aid::StaticHandles => aids.static_handles = !aids.static_handles,
            Aid::Highlight => aids.highlight = !aids.highlight,
            Aid::Construction => aids.construction = !aids.construction,
            Aid::Timeline => aids.timeline = !aids.timeline,
        }
    }

    fn call(&self, documents: &mut Documents, method: &str, args: &[Value], session: &mut answers::Session) -> Result<Value, Msg> {
        let document = self.bound.as_ref().map(|bound| bound.document).or_else(|| documents.active().map(|document| document.id())).ok_or_else(|| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
        answers::call(documents, document, method, args, session)
    }

    /// The bound instance, selected if it is not: a Structure row or a tool acts on it.
    fn instance(&self, documents: &mut Documents) -> Result<u32, Msg> {
        self.bound.as_ref().and_then(|bound| bound.uid).filter(|_| documents.active().is_some()).ok_or_else(|| Msg::new("app.selectAFigureFirst"))
    }

    /// The bound definition's parts, as the session holds them now.
    fn segments(&self, documents: &Documents) -> Vec<Value> {
        let Some(type_id) = self.bound.as_ref().and_then(|bound| bound.type_id) else { return Vec::new(); };
        documents.active().and_then(|document| document.records().ok()).and_then(|records| definition(records, type_id))
            .and_then(|figure| figure.get("segments").and_then(Value::elements).map(|items| items.iter().collect())).unwrap_or_default()
    }

    // ---- Entering and leaving -------------------------------------------------------------------------------------

    /// `enter`: binds to the selected figure (edit) or to the next one drawn (create).
    fn enter(&mut self, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        if self.bound.is_some() { return Ok(()); }
        let document = documents.active().ok_or_else(|| Msg::new("app.selectAFigureFirst"))?;
        let view = document.view().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
        let (id, lineage, undo, newest) = (document.id(), document.lineage(), view.history.undo, view.history.newest);
        let selected = view.selection.uid;
        let records = document.records().map_err(|_| Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"))?;
        let known: Vec<u32> = records.get("figure_types").and_then(Value::elements).map(|figures| figures.iter().filter_map(|figure| number(figure.get("figure_type_id")).map(|id| id as u32)).collect()).unwrap_or_default();
        let frame = document.frame_records_ready().or_else(|| document.frame_records().ok());
        let instance = selected.and_then(|uid| frame.as_ref().and_then(|frame| object_of(frame, uid)).map(|object| (uid, object)));
        // Movieclips and drawing cels are not built here.
        let editable = instance.as_ref().and_then(|(uid, object)| {
            let type_id = number(object.get("figure_type_id"))? as u32;
            let figure = definition(records, type_id)?;
            let plain = figure.get("movieclip").is_none_or(|clip| !clip.truthy()) && figure.path(&["_styk", "drawing"]).is_none();
            plain.then_some((*uid, type_id))
        });
        let baseline = editable.and_then(|(_, type_id)| definition(records, type_id));
        self.bound = Some(match editable {
            Some((uid, type_id)) => Bound { document: id, lineage, mode: Mode::Edit, type_id: Some(type_id), uid: Some(uid), undo, newest, known, baseline },
            None => Bound { document: id, lineage, mode: Mode::Create, type_id: None, uid: None, undo, newest, known, baseline: None },
        });
        let edit = editable.is_some();
        if !edit && selected.is_some() {
            answers::call(documents, id, "select", &[Value::Null, Value::Num(-1.0), object(&[])], session)?;
        }
        self.tool = if edit { Tool::Rig } else { Tool::Line };
        self.cancel_drafts();
        self.selected_fill = None;
        self.question = None;
        outcome.entered = true;
        outcome.stage_tool = Some(crate::stage::Tool::Select);
        let name = editable.and_then(|(_, type_id)| definition(records_of(documents)?, type_id)).and_then(|figure| figure.get("name").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
        outcome.notice = Some(if edit {
            Msg::new("builderMode.buildingFigure").with("name", if name.is_empty() { Label::Msg(Msg::new("vfxInspector.figure")) } else { Label::plain(name) })
        } else {
            Msg::new("builderMode.newFigureDrawALineOrCircleTo")
        });
        Ok(())
    }

    /// Whether anything was recorded since the session began.
    fn changed(&self, documents: &Documents) -> bool {
        let Some(bound) = &self.bound else { return false };
        documents.get(bound.document).and_then(|document| document.view().ok()).is_some_and(|view| view.history.undo != bound.undo || view.history.newest != bound.newest)
    }

    /// The document the session is bound to is gone or was replaced: the session ends at once.
    fn stale(&self, documents: &Documents) -> bool {
        self.bound.as_ref().is_some_and(|bound| documents.get(bound.document).is_none_or(|document| document.lineage() != bound.lineage))
    }

    /// `requestExit`: unchanged, it ends; changed, it asks.
    fn request_exit(&mut self, documents: &Documents, outcome: &mut Outcome) {
        let Some(bound) = &self.bound else { outcome.left = true; return };
        if self.stale(documents) || !self.changed(documents) {
            self.leave(outcome);
            return;
        }
        self.question = Some(bound.mode);
    }

    fn answer(&mut self, answer: Exit, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        self.question = None;
        let Some(bound) = self.bound.clone() else { return Ok(()) };
        match answer {
            Exit::KeepEditing => return Ok(()),
            // Today's status for both "Update figure" and "Import into scene".
            Exit::Keep => outcome.notice = Some(Msg::new("builderMode.figureUpdated")),
            Exit::ImportNew if bound.mode == Mode::Edit => {
                // The import runs on the document's worker (`importFigure` is a background command); it selects what it adds.
                outcome.call = Some(self.import_new(&bound, documents, session)?);
                outcome.edited = true;
                outcome.notice = Some(Msg::new("builderMode.importedAsANewFigure"));
            }
            Exit::ImportNew => return Ok(()),
            Exit::Discard => {
                outcome.edited = self.undo_session(&bound, documents, session)? > 0;
                outcome.edited |= self.repair_discard(&bound, documents, session)?;
                outcome.notice = Some(Msg::new("builderMode.builderChangesDiscarded"));
            }
        }
        self.leave(outcome);
        Ok(())
    }

    /// `undoSession`: undoes every entry recorded since the session began (the newest entry's revision says whether it is
    /// the session's: a full history drops its oldest entries, so its depth does not). They move to the redo stack, so a
    /// discard can be taken back. Answers how many were undone.
    fn undo_session(&self, bound: &Bound, documents: &mut Documents, session: &mut answers::Session) -> Result<usize, Msg> {
        let start = bound.newest.unwrap_or(0);
        let mut steps = 0;
        loop {
            let marks = documents.get(bound.document).and_then(|document| document.view().ok()).map(|view| (view.history.undo, view.history.newest));
            let Some((depth, Some(newest))) = marks else { break };
            if depth == 0 || newest <= start { break; }
            match documents.undo(bound.document) {
                Ok(answer) => { session.take(answer)?; }
                Err(error) => return Err(Msg::owned(error.message_key().to_owned())),
            }
            steps += 1;
            // A history that stops moving ends the walk.
            let after = documents.get(bound.document).and_then(|document| document.view().ok()).map(|view| (view.history.undo, view.history.newest));
            if after == Some((depth, Some(newest))) { break; }
        }
        Ok(steps)
    }

    /// `_repairDiscard`: when the history dropped early entries of the session, what undoing left is put back as one entry of
    /// the engine: the definition as the session found it (edit), or the figure the session created removed (create).
    fn repair_discard(&self, bound: &Bound, documents: &mut Documents, session: &mut answers::Session) -> Result<bool, Msg> {
        let Some(type_id) = bound.type_id else { return Ok(false) };
        let current = documents.get(bound.document).and_then(|document| document.records().ok()).and_then(|records| definition(records, type_id));
        let label = |key: &'static str| object(&[("label", Value::str(&crate::i18n::english(&Msg::new(key)))), ("labelKey", Value::str(key))]);
        match bound.mode {
            Mode::Edit => {
                let Some(baseline) = &bound.baseline else { return Ok(false) };
                if current.as_ref().is_none_or(|current| current.same_data(baseline)) { return Ok(false); }
                answers::call(documents, bound.document, "replaceFigureDefinition", &[Value::Num(f64::from(type_id)), baseline.clone(), label("builderSession.discardFigureEdits")], session)?;
            }
            Mode::Create => {
                if current.is_none() { return Ok(false); }
                answers::call(documents, bound.document, "discardNewFigure", &[Value::Num(f64::from(type_id)), label("builderSession.discardNewFigure")], session)?;
            }
        }
        Ok(true)
    }

    /// `_resolveImportNew`: the edited figure as its instance shows it (pose, paint, rig) is captured and the session undone;
    /// answers the `importFigure` call that adds the capture beside the original (24 units down and right of it, else at the
    /// canvas's middle).
    fn import_new(&self, bound: &Bound, documents: &mut Documents, session: &mut answers::Session) -> Result<(String, Vec<Value>), Msg> {
        let gone = || Msg::new("errors.builderSession.theEditedFigureNoLongerExists");
        let type_id = bound.type_id.ok_or_else(gone)?;
        let segments = documents.get(bound.document).and_then(|document| document.records().ok()).and_then(|records| definition(records, type_id))
            .and_then(|figure| figure.get("segments").and_then(Value::array_len)).unwrap_or(0);
        let uid = bound.uid.ok_or_else(gone)?;
        if segments == 0 { return Err(gone()); }
        let edited = documents.figure_document(bound.document, uid).map_err(|_| gone())?;
        self.undo_session(bound, documents, session)?;
        let document = documents.get(bound.document).ok_or_else(gone)?;
        let frame = document.frame_records().ok();
        let source = frame.as_ref().and_then(|frame| object_of(frame, uid).or_else(|| frame.get("objects").and_then(Value::elements)?.iter()
            .find(|object| number(object.get("figure_type_id")) == Some(f64::from(type_id)))));
        let records = document.records().map_err(|_| gone())?;
        let position = match source.and_then(|object| Some((number(object.get("root_x"))?, number(object.get("root_y"))?))) {
            Some((x, y)) => point([x + 24.0, y + 24.0]),
            None => point([number(records.get("canvas_width")).unwrap_or(0.0) / 2.0, number(records.get("canvas_height")).unwrap_or(0.0) / 2.0]),
        };
        Ok(("importFigure".to_string(), vec![edited, object(&[("position", position)])]))
    }

    /// `leave`: the drafts end, the tool returns, the workspace goes back to Animate.
    fn leave(&mut self, outcome: &mut Outcome) {
        self.bound = None;
        self.gesture = None;
        self.cancel_drafts();
        self.pick = None;
        self.placing = None;
        if self.test.take().is_some() { outcome.picture = Picture::Drop; }
        self.question = None;
        self.selected_fill = None;
        self.aids.branch = false;
        self.tool = Tool::Rig;
        outcome.left = true;
        outcome.stage_tool = Some(crate::stage::Tool::Select);
    }

    fn cancel_drafts(&mut self) {
        self.chain = None;
        self.polygon = None;
    }

    /// The document changed under the session: a replaced document ends it, a create session adopts the first new
    /// figure, a frame change cancels drafts.
    pub fn sync(&mut self, documents: &Documents) -> Outcome {
        let mut outcome = Outcome::default();
        if self.bound.is_none() { return outcome; }
        if self.stale(documents) {
            self.leave(&mut outcome);
            self.dirty();
            return outcome;
        }
        let Some(document) = documents.active() else { return outcome };
        let Ok(view) = document.view() else { return outcome };
        let selected = view.selection.uid;
        let bound = self.bound.as_mut().expect("checked above");
        if bound.mode == Mode::Create && bound.type_id.is_none() && let Some(uid) = selected {
            // The first figure drawn in a create session is a definition that did not exist when it began.
            let fresh = document.records().ok().and_then(|records| records.get("figure_types").and_then(Value::elements).and_then(|figures| figures.iter()
                .filter_map(|figure| number(figure.get("figure_type_id")).map(|id| id as u32)).filter(|id| !bound.known.contains(id)).max()));
            if let Some(type_id) = fresh {
                bound.type_id = Some(type_id);
                bound.uid = Some(uid);
                self.dirty();
            }
        } else if bound.type_id.is_some() && let Some(uid) = selected && Some(uid) != bound.uid {
            // Another instance of the same definition is selected: it becomes the one the tools act on.
            let same = document.frame_records_ready().and_then(|frame| object_of(&frame, uid)).and_then(|object| number(object.get("figure_type_id"))).map(|id| id as u32) == bound.type_id;
            if same { bound.uid = Some(uid); self.dirty(); }
        }
        outcome
    }

    // ---- Registry commands --------------------------------------------------------------------------------------

    /// A registry command while Build is active.
    pub fn run(&mut self, id: CommandId, shift: bool, documents: &mut Documents, session: &mut answers::Session) -> Result<Outcome, Msg> {
        use CommandId as C;
        let mut outcome = Outcome::default();
        let branch = self.aids.branch || shift;
        let joint = documents.active().and_then(|document| document.view().ok().map(|view| view.selection.joint)).unwrap_or(-1);
        let selected_ids = documents.active().map(|document| document.selected_segment_ids()).unwrap_or_default();
        let need_joint = || if joint < 0 { Err(Msg::new("app.selectASegmentOrBranchToDelete")) } else { Ok(()) };
        let edit = |builder: &Self, documents: &mut Documents, session: &mut answers::Session, method: &str, args: &[Value]| -> Result<(), Msg> {
            builder.instance(documents)?;
            builder.call(documents, method, args, session).map(drop)
        };
        match id {
            C::ToolLine => return self.event(Event::Tool(Tool::Line), documents, session),
            C::ToolCircle => return self.event(Event::Tool(Tool::Circle), documents, session),
            C::ToolPolygon => return self.event(Event::Tool(Tool::Polygon), documents, session),
            C::ToolRig => return self.event(Event::Tool(Tool::Rig), documents, session),
            C::ToggleBuilderBranch => self.toggle(Aid::Branch),
            C::ToggleBuilderSnap => self.toggle(Aid::Snap),
            C::BuilderHighlight => self.toggle(Aid::Highlight),
            C::BuilderStaticHandles => self.toggle(Aid::StaticHandles),
            C::BuilderCanvasColor => self.toggle(Aid::Construction),
            C::FinishPolygon => return self.event(Event::Finish, documents, session),
            C::SplitSegment => { need_joint()?; edit(self, documents, session, "splitBuilderSegments", &[object(&[("branch", Value::Bool(branch)), ("fraction", Value::Num(0.5))])])?; }
            C::UnsplitSegment => { need_joint()?; edit(self, documents, session, "unsplitSegment", &[])?; }
            // Delete with a fill selected deletes the fill (`delete` in Build).
            C::DeleteSingleSegment | C::DeleteSegment if self.selected_fill.is_some() => {
                let index = self.selected_fill.unwrap_or_default();
                edit(self, documents, session, "removePolygon", &[Value::Num(index as f64)])?;
            }
            C::DeleteSingleSegment if branch => return self.run(C::DeleteSegment, false, documents, session),
            // Several parts selected together go together (`delete-single-segment` with more than one selected).
            C::DeleteSingleSegment if selected_ids.len() > 1 => { need_joint()?; edit(self, documents, session, "deleteSegment", &[object(&[("handleIds", Value::array(selected_ids.clone())), ("branch", Value::Bool(false))])])?; }
            C::DeleteSingleSegment => { need_joint()?; edit(self, documents, session, "deleteSingleSegment", &[])?; }
            C::DeleteSegment => {
                need_joint()?;
                let mut options = vec![("branch", Value::Bool(true))];
                if !selected_ids.is_empty() { options.push(("handleIds", Value::array(selected_ids.clone()))); }
                edit(self, documents, session, "deleteSegment", &[object(&options)])?;
            }
            C::MirrorSegment | C::MirrorSegmentVertical | C::MirrorBranch | C::MirrorBranchVertical => {
                need_joint()?;
                let axis = Value::str(if matches!(id, C::MirrorSegmentVertical | C::MirrorBranchVertical) { "vertical" } else { "horizontal" });
                let whole = branch || matches!(id, C::MirrorBranch | C::MirrorBranchVertical);
                edit(self, documents, session, "mirrorSegment", &[axis, object(&[("branch", Value::Bool(whole))])])?;
            }
            C::OriginSegment => { need_joint()?; edit(self, documents, session, "setOrigin", &[])?; }
            C::DuplicateSegment | C::DuplicateBranch => {
                // `beginDuplicatePlacement`: the copy waits for the joint it hangs from (the next press on the figure); asked
                // again while it waits, it is cancelled.
                if self.placing.take().is_some() { self.dirty(); return Ok(outcome); }
                need_joint()?;
                let uid = self.instance(documents)?;
                let handle = self.segment_id(documents, joint as usize);
                let lineage = documents.active().map_or(0, |document| document.lineage());
                self.cancel_drafts();
                self.pick = None;
                self.tool = Tool::Rig;
                outcome.stage_tool = Some(crate::stage::Tool::Select);
                self.placing = Some(Placing { uid, handle, branch: branch || id == C::DuplicateBranch, lineage });
                self.dirty();
                return Ok(outcome);
            }
            C::SegmentOrderFront | C::SegmentOrderUp | C::SegmentOrderDown | C::SegmentOrderBack => {
                let direction = match id { C::SegmentOrderFront => "front", C::SegmentOrderUp => "up", C::SegmentOrderDown => "down", _ => "back" };
                let target = match self.selected_fill {
                    Some(index) => object(&[("kind", Value::str("polygon")), ("index", Value::Num(index as f64))]),
                    None => { need_joint()?; object(&[("kind", Value::str("segment")), ("index", Value::Num(joint as f64))]) }
                };
                edit(self, documents, session, "moveBuilderOrder", &[target, Value::str(direction), object(&[("branch", Value::Bool(branch))])])?;
            }
            C::CopyBuilderAppearance => {
                need_joint()?;
                let segments = self.segments(documents);
                let segment = segments.get(joint as usize).ok_or_else(|| Msg::new("app.selectASegmentOrBranchToDelete"))?;
                self.appearance = Some(Appearance { color: segment.get("color_rgb").cloned().unwrap_or(Value::Null), thickness: number(segment.get("thickness")).unwrap_or(8.0) });
                outcome.notice = Some(Msg::new("app.appearanceCopied"));
            }
            C::PasteBuilderAppearance => {
                need_joint()?;
                let appearance = self.appearance.clone().ok_or_else(|| Msg::new("app.copyAnAppearanceFirst"))?;
                let mut style = vec![("thickness", Value::Num(appearance.thickness))];
                if let Some(rgb) = appearance.color.numbers().filter(|rgb| rgb.len() >= 3) {
                    let hex = format!("#{:02x}{:02x}{:02x}", rgb[0].clamp(0.0, 255.0) as u8, rgb[1].clamp(0.0, 255.0) as u8, rgb[2].clamp(0.0, 255.0) as u8);
                    style.push(("color", Value::str(&hex)));
                }
                edit(self, documents, session, "updateBuilderSegmentStyle", &[object(&style), object(&[("branch", Value::Bool(branch))])])?;
                outcome.notice = Some(Msg::new("app.appearancePasted"));
            }
            _ => return Ok(outcome),
        }
        if !matches!(id, C::ToggleBuilderBranch | C::ToggleBuilderSnap | C::BuilderHighlight | C::BuilderStaticHandles | C::BuilderCanvasColor | C::CopyBuilderAppearance) {
            outcome.edited = true;
            if matches!(id, C::DeleteSingleSegment | C::DeleteSegment) { self.selected_fill = None; }
        }
        self.dirty();
        Ok(outcome)
    }

    // ---- The stage ------------------------------------------------------------------------------------------------

    /// A press, move or release on the stage at `at` (document units) with a construction tool.
    pub fn pointer(&mut self, phase: Phase, at: [f64; 2], modifiers: Modifiers, shown: &Shown, documents: &mut Documents, session: &mut answers::Session) -> Result<Outcome, Msg> {
        let mut outcome = Outcome::default();
        if self.bound.is_none() || !at.iter().all(|v| v.is_finite()) { return Ok(outcome); }
        let bypass = modifiers.contains(Modifiers::ALT) || !self.aids.snap;
        let radius = shown.radius(8.0);
        let result = match phase {
            Phase::Cancel => { self.abort(documents, session, &mut outcome); Ok(()) }
            Phase::Down => self.press(at, modifiers, shown, documents, session, &mut outcome),
            Phase::Move => {
                match &mut self.gesture {
                    Some(Gesture::Stroke { start, current, snapped, index, .. }) => {
                        let snap = index.snap(at, radius, Some(*start), bypass);
                        *current = snap.at;
                        *snapped = snap.kind.map(|_| snap);
                        self.version += 1;
                    }
                    Some(Gesture::Rig { begun, origin, index, .. }) => {
                        let snap = index.snap(at, radius, Some(*origin), bypass);
                        if !*begun {
                            let mut begin = Obj::new();
                            begin.set("reposition", Value::Bool(self.rig_mode == RigMode::Move));
                            self.call(documents, "beginRigDrag", &[Value::object(begin)], session)?;
                            if let Some(Gesture::Rig { begun, .. }) = &mut self.gesture { *begun = true; }
                        }
                        let options = object(&[("reposition", Value::Bool(self.rig_mode == RigMode::Move)), ("stretch", Value::Bool(modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META))), ("isolate", Value::Bool(false))]);
                        self.call(documents, "editRigJoint", &[Value::Num(snap.at[0]), Value::Num(snap.at[1]), options], session)?;
                        if let Some(Gesture::Rig { .. }) = &self.gesture { self.preview_snap(snap); }
                        outcome.picture = Picture::Session;
                    }
                    Some(Gesture::Bend { begun, start }) => {
                        let travelled = ((at[0] - start[0]).powi(2) + (at[1] - start[1]).powi(2)).sqrt() >= shown.radius(4.0);
                        if !*begun && travelled {
                            self.call(documents, "beginDrag", &[Value::str("Pose joint")], session)?;
                            if let Some(Gesture::Bend { begun, .. }) = &mut self.gesture { *begun = true; }
                        }
                        if matches!(self.gesture, Some(Gesture::Bend { begun: true, .. })) {
                            let zoom = if shown.zoom > 0.0 { shown.zoom } else { 1.0 };
                            let stretch = modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META);
                            let options = object(&[("stretch", Value::Bool(stretch)), ("isolate", Value::Bool(false)), ("snapTolerance", Value::Num(6.0 / zoom)), ("pixel", Value::Num(1.0 / zoom))]);
                            self.call(documents, "bendJoint", &[Value::Num(at[0]), Value::Num(at[1]), options], session)?;
                            outcome.picture = Picture::Session;
                        }
                    }
                    None => {
                        if let Some(chain) = &mut self.chain {
                            let last = *chain.points.last().expect("a chain has its start");
                            let snap = chain.index.snap(at, radius, Some(last), bypass);
                            chain.current = snap.at;
                            self.version += 1;
                        }
                    }
                }
                Ok(())
            }
            Phase::Up => self.release(documents, session, &mut outcome),
        };
        if let Err(message) = result {
            self.abort(documents, session, &mut outcome);
            return Err(message);
        }
        self.dirty();
        Ok(outcome)
    }

    fn preview_snap(&mut self, _snap: snap::Snapped) {
        self.version += 1;
    }

    /// The index of a gesture's snapping: every joint and part of the bound instance, but those of `excluded`.
    fn index(&self, shown: &Shown, excluded: &[usize]) -> snap::Index {
        let joints = shown.joints.iter().filter(|j| j.joint < 0 || !excluded.contains(&(j.joint as usize))).map(|j| j.at);
        let segments = self.parents.iter().enumerate().filter(|(index, _)| !excluded.contains(index)).filter_map(|(index, parent)| {
            let end = shown.at(index as i32)?;
            let start = shown.at(parent.map_or(-1, |p| p as i32))?;
            Some((start, end))
        });
        snap::Index::new(joints, segments)
    }

    fn press(&mut self, at: [f64; 2], modifiers: Modifiers, shown: &Shown, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        // A rig pick or a placement answers the press before any tool.
        if self.pick.is_some() { return self.pick_press(at, shown, documents, session, outcome); }
        if self.placing.is_some() { return self.place(at, modifiers, shown, documents, session, outcome); }
        let selected = documents.active().and_then(|document| document.view().ok().map(|view| view.selection.joint)).unwrap_or(-1);
        let uid = shown.uid.filter(|uid| Some(*uid) == self.bound_uid());
        match self.tool {
            Tool::Rig => {
                let Some(uid) = uid else { return Ok(()) };
                // A joint under the press, else the part whose body is under it, else the fill under it.
                let hit = shown.nearest(at, shown.radius(shown.reach), true).map(|joint| joint.joint as usize).or_else(|| self.part_at(at, shown));
                let Some(joint) = hit else {
                    if let Some(fill) = self.fill_at(documents, at) { self.choose_fill(fill, documents, session)?; }
                    return Ok(());
                };
                self.selected_fill = None;
                let toggle = modifiers.contains(Modifiers::SHIFT);
                if toggle {
                    self.call(documents, "toggleSegment", &[Value::Num(f64::from(uid)), Value::Num(joint as f64)], session)?;
                    return Ok(());
                }
                self.call(documents, "select", &[Value::Num(f64::from(uid)), Value::Num(joint as f64), object(&[])], session)?;
                let start = shown.at(joint as i32).unwrap_or(at);
                let origin = shown.at(self.parents.get(joint).copied().flatten().map_or(-1, |p| p as i32)).unwrap_or(start);
                let excluded = structure::branch(&self.segments(documents), joint);
                let index = self.index(shown, &excluded);
                self.gesture = Some(Gesture::Rig { joint, begun: false, start, origin, index });
            }
            Tool::Line | Tool::Circle => {
                let (start, _) = self.start(at, selected, shown, uid, documents, session)?;
                let index = self.index(shown, &[]);
                self.gesture = Some(Gesture::Stroke { circle: self.tool == Tool::Circle, start, current: start, snapped: None, index });
            }
            Tool::Chain => {
                if let Some(chain) = &mut self.chain {
                    let count = self.tree.parts + chain.points.len();
                    if count > 30_000 { return Err(Msg::new("errors.builderConstruction.figureSegmentCapacityReachedFinishOrShortenThe")); }
                    let last = *chain.points.last().expect("a chain has its start");
                    let snap = chain.index.snap(at, shown.radius(8.0), Some(last), modifiers.contains(Modifiers::ALT) || !self.aids.snap);
                    if ((snap.at[0] - last[0]).powi(2) + (snap.at[1] - last[1]).powi(2)).sqrt() > shown.radius(1.0) {
                        chain.points.push(snap.at);
                    }
                    chain.current = snap.at;
                } else {
                    let (start, parent) = self.start(at, selected, shown, uid, documents, session)?;
                    let index = self.index(shown, &[]);
                    self.chain = Some(Chain { points: vec![start], parent, current: start, index });
                }
            }
            Tool::Polygon => {
                // Shift (the dock's Add on a phone): the paint bucket.
                if modifiers.contains(Modifiers::SHIFT) && uid.is_some() { return self.bucket(at, documents, session, outcome); }
                let hit = uid.and(shown.nearest(at, shown.radius(shown.reach.max(10.0)), false));
                let Some(hit) = hit else {
                    if self.polygon.is_none() {
                        if uid.is_some() { return self.polygon_miss(at, documents, session, outcome); }
                        return Err(Msg::new("app.chooseAFigureJointToBeginAPolygon"));
                    }
                    return Ok(());
                };
                let id = if hit.joint < 0 { 0.0 } else { self.segment_id(documents, hit.joint as usize) };
                let draft = self.polygon.get_or_insert_with(|| PolygonDraft { handles: Vec::new(), points: Vec::new() });
                // A click on the first joint again closes the outline.
                if draft.handles.len() >= 3 && draft.handles.first() == Some(&id) {
                    return self.finish_polygon(documents, session, outcome);
                }
                if draft.handles.last() != Some(&id) {
                    draft.handles.push(id);
                    draft.points.push(hit.at);
                }
            }
            Tool::Select | Tool::Hand => {}
        }
        Ok(())
    }

    /// What a long press (or a right press) in Build landed on, selected as Build's menu selects it (`showContextMenu`): a
    /// joint or a part is selected (one of several parts selected together keeps them), a fill under it is selected, else
    /// it is the canvas. Joints first, then parts, then fills, as a press picks.
    pub fn menu_target(&mut self, at: [f64; 2], shown: &Shown, documents: &mut Documents, session: &mut answers::Session) -> Result<crate::actions::Pressed, Msg> {
        use crate::actions::Pressed;
        self.dirty();
        let Some(uid) = shown.uid.filter(|uid| Some(*uid) == self.bound_uid()) else { return Ok(Pressed::Empty) };
        let joint = shown.nearest(at, shown.radius(shown.reach), true).map(|joint| (joint.joint as usize, true)).or_else(|| self.part_at(at, shown).map(|part| (part, false)));
        if let Some((joint, on_joint)) = joint {
            let ids: Vec<f64> = documents.active().map(|document| document.selected_segment_ids().iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
            if ids.len() > 1 && ids.contains(&self.segment_id(documents, joint)) { return Ok(Pressed::Several); }
            self.selected_fill = None;
            self.call(documents, "select", &[Value::Num(f64::from(uid)), Value::Num(joint as f64), object(&[])], session)?;
            let joint = joint as i32;
            return Ok(if on_joint { Pressed::Joint { uid, joint } } else { Pressed::Part { uid, joint } });
        }
        if let Some(index) = self.fill_at(documents, at) {
            self.choose_fill(index, documents, session)?;
            return Ok(Pressed::Fill { uid, index });
        }
        Ok(Pressed::Empty)
    }

    /// A right press (the dock's Bend on a phone) with Edit joints: the joint or part under it bends once the pointer travels
    /// 4 points (`maybe-bend`, `bendJoint`), one history entry for the drag.
    pub fn press_bend(&mut self, at: [f64; 2], shown: &Shown, documents: &mut Documents, session: &mut answers::Session) -> Result<Outcome, Msg> {
        let outcome = Outcome::default();
        if self.bound.is_none() || self.tool != Tool::Rig || self.gesture.is_some() || self.pick.is_some() || !at.iter().all(|v| v.is_finite()) { return Ok(outcome); }
        let Some(uid) = shown.uid.filter(|uid| Some(*uid) == self.bound_uid()) else { return Ok(outcome) };
        let Some(joint) = shown.nearest(at, shown.radius(shown.reach), true).map(|joint| joint.joint as usize).or_else(|| self.part_at(at, shown)) else { return Ok(outcome) };
        self.selected_fill = None;
        self.call(documents, "select", &[Value::Num(f64::from(uid)), Value::Num(joint as f64), object(&[])], session)?;
        self.gesture = Some(Gesture::Bend { begun: false, start: at });
        self.dirty();
        Ok(outcome)
    }

    /// A press while a duplicate waits: the joint of the source figure under it is the copy's parent (`duplicateSegment` with
    /// `parentId`, the branch's parts with it; Ctrl, the dock's stretch on a phone, mirrors the copy), one history entry; the
    /// copy is selected. A press beside every joint says so and keeps waiting.
    fn place(&mut self, at: [f64; 2], modifiers: Modifiers, shown: &Shown, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        let Some(placing) = self.placing.clone() else { return Ok(()) };
        if documents.active().map(|document| document.lineage()) != Some(placing.lineage) { self.placing = None; return Ok(()); }
        let target = shown.uid.filter(|uid| *uid == placing.uid).and(shown.nearest(at, shown.radius(shown.reach.max(8.0)), false));
        let Some(target) = target else { return Err(Msg::new("app.chooseAJointOnTheSourceFigure")) };
        self.placing = None;
        let segments = self.segments(documents);
        let Some(source) = segments.iter().position(|segment| number(segment.get("segment_id")) == Some(placing.handle)) else { return Ok(()) };
        let parent = if target.joint < 0 { 0.0 } else { self.segment_id(documents, target.joint as usize) };
        self.call(documents, "select", &[Value::Num(f64::from(placing.uid)), Value::Num(source as f64), object(&[])], session)?;
        let flip = modifiers.contains(Modifiers::CTRL) || modifiers.contains(Modifiers::META);
        let added = self.call(documents, "duplicateSegment", &[object(&[("parentId", Value::Num(parent)), ("branch", Value::Bool(placing.branch)), ("flip", Value::Bool(flip))])], session)?;
        if let Some(handle) = number(added.get("selectedHandleId")) && let Some(index) = self.segments(documents).iter().position(|segment| number(segment.get("segment_id")) == Some(handle)) {
            self.call(documents, "select", &[Value::Num(f64::from(placing.uid)), Value::Num(index as f64), object(&[])], session)?;
        }
        outcome.edited = true;
        outcome.notice = Some(Msg::new(if placing.branch { "app.branchDuplicated" } else { "app.segmentDuplicated" }));
        Ok(())
    }

    /// The part whose drawn line passes within 6 screen pixels of `at` (its end joint is what a drag moves).
    fn part_at(&self, at: [f64; 2], shown: &Shown) -> Option<usize> {
        // A part's body: 6 pixels beside its line for a mouse, three quarters of the reach for a finger.
        let reach = shown.radius((shown.reach * 0.75).max(6.0));
        let mut best = None;
        let mut distance = reach;
        for (index, parent) in self.parents.iter().enumerate() {
            let (Some(b), Some(a)) = (shown.at(index as i32), shown.at(parent.map_or(-1, |p| p as i32))) else { continue };
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx * dx + dy * dy;
            let t = if length > 0.0 { (((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
            let d = ((at[0] - a[0] - t * dx).powi(2) + (at[1] - a[1] - t * dy).powi(2)).sqrt();
            if d <= distance { distance = d; best = Some(index); }
        }
        best
    }

    fn segment_id(&self, documents: &Documents, index: usize) -> f64 {
        self.segments(documents).get(index).and_then(|segment| number(segment.get("segment_id"))).unwrap_or(0.0)
    }

    /// `construction.start(p)`: a stroke starts at the selected joint when the press is near it, else at the joint
    /// under the press (which becomes selected), else at the selected joint (or the origin). With no figure yet it
    /// starts where the press is. Answers the start and its parent's segment id.
    fn start(&mut self, at: [f64; 2], selected: i64, shown: &Shown, uid: Option<u32>, documents: &mut Documents, session: &mut answers::Session) -> Result<([f64; 2], f64), Msg> {
        let Some(uid) = uid else { return Ok((at, 0.0)) };
        let radius = shown.radius(10.0);
        let selected_at = (selected >= 0).then(|| shown.at(selected as i32)).flatten();
        let mut joint = selected;
        if selected_at.is_none_or(|p| ((p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2)).sqrt() > radius)
            && let Some(hit) = shown.nearest(at, radius, true)
        {
            joint = i64::from(hit.joint);
        }
        if joint != selected || documents.active().and_then(|document| document.view().ok()).and_then(|view| view.selection.uid) != Some(uid) {
            self.call(documents, "select", &[Value::Num(f64::from(uid)), Value::Num(joint as f64), object(&[])], session)?;
        }
        let parent = if joint >= 0 { self.segment_id(documents, joint as usize) } else { 0.0 };
        Ok((shown.at(joint.max(-1) as i32).or_else(|| shown.at(-1)).unwrap_or(at), parent))
    }

    fn release(&mut self, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        match self.gesture.take() {
            Some(Gesture::Stroke { circle, start, current, .. }) => {
                if ((current[0] - start[0]).powi(2) + (current[1] - start[1]).powi(2)).sqrt() > 1.0 {
                    let mut spec = stroke_segments(&[start, current], self.scale, if circle { "circle" } else { "line" })?.remove(0);
                    if let Some(spec) = spec.make_obj() { spec.set("type", Value::str(if circle { "circle" } else { "line" })); }
                    self.call(documents, "addSegment", &[spec], session)?;
                    outcome.notice = Some(Msg::new("app.segmentAdded"));
                    outcome.edited = true;
                }
            }
            Some(Gesture::Rig { begun, .. } | Gesture::Bend { begun, .. }) => {
                if begun {
                    outcome.picture = Picture::Release;
                    self.call(documents, "commitDrag", &[], session)?;
                    outcome.edited = true;
                }
            }
            None => {}
        }
        Ok(())
    }

    /// The press ended without a release, or a call failed: the drag is undone.
    pub fn abort(&mut self, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) {
        if let Some(Gesture::Rig { begun: true, .. } | Gesture::Bend { begun: true, .. }) = self.gesture.take() {
            let _ = self.call(documents, "cancelDrag", &[], session);
            outcome.picture = Picture::Drop;
        }
    }

    fn finish_chain(&mut self, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        let Some(chain) = self.chain.take() else { return Ok(()) };
        if chain.points.len() < 2 { self.chain = Some(chain); return Ok(()); }
        let mut specs = stroke_segments(&chain.points, self.scale, "line")?;
        if let Some(first) = specs.first_mut().and_then(Value::make_obj) { first.set("parentId", Value::Num(chain.parent)); }
        self.call(documents, "addSegments", &[Value::array(specs)], session)?;
        outcome.edited = true;
        Ok(())
    }

    fn finish_polygon(&mut self, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        let Some(draft) = self.polygon.take() else { return Ok(()) };
        if draft.handles.len() < 3 { self.polygon = Some(draft); return Ok(()); }
        let uid = self.instance(documents)?;
        self.call(documents, "select", &[Value::Num(f64::from(uid)), Value::Num(-1.0), object(&[])], session)?;
        self.call(documents, "addPolygon", &[Value::nums(&draft.handles), object(&[("color", Value::nums(&[43.0, 43.0, 43.0]))])], session)?;
        outcome.edited = true;
        Ok(())
    }

    // ---- The model ------------------------------------------------------------------------------------------------

    /// Builds the model again when the document, the selection or the builder's own state changed. Cheap otherwise.
    pub fn refresh(&mut self, documents: &Documents) {
        let document = documents.active();
        let view = document.and_then(|document| document.view().ok());
        let key = Key {
            document: document.map(|document| (document.id(), document.revision())),
            selection: view.as_ref().map(|view| (view.selection.uid, view.selection.joint)),
            folds: self.folds,
            fill: self.selected_fill,
            bound: self.bound.as_ref().map(|bound| bound.uid),
            branch_selected: self.bound.is_some() && document.is_some_and(|doc| doc.branch_selected()),
            // Read from the session only while Build is bound: the parts are Build's.
            parts: document.filter(|_| self.bound.is_some()).map(|document| document.selected_segment_ids().iter().filter_map(|id| id.as_f64().map(f64::to_bits)).collect()).unwrap_or_default(),
        };
        if key == self.key && self.model.active == self.bound.is_some() && !self.preview_changed() { return; }
        let branch_changed = key.branch_selected != self.key.branch_selected;
        let figure_changed = key.document != self.key.document || key.folds != self.key.folds || key.selection != self.key.selection || key.fill != self.key.fill || key.bound != self.key.bound || key.parts != self.key.parts;
        self.key = key;
        let selected = view.as_ref().map_or(-1, |view| view.selection.joint);
        let selected = usize::try_from(selected).ok();
        if figure_changed {
            let figure = self.bound.as_ref().and_then(|bound| bound.type_id).and_then(|type_id| document.and_then(|document| document.records().ok()).and_then(|records| definition(records, type_id)));
            match &figure {
                Some(figure) => {
                    self.parts = structure::parts_of(figure, &self.key.parts, selected);
                    self.tree = structure::tree(figure, &self.folded, &self.parts, self.selected_fill);
                    self.name = figure.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                    let segments: Vec<Value> = figure.get("segments").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
                    self.parents = structure::parents(&segments);
                    // The rig plan's stretch sources, from the typed definition the session holds (never converted here).
                    let type_id = self.bound.as_ref().and_then(|bound| bound.type_id);
                    let inputs = type_id.and_then(|id| document.and_then(|document| document.figure_ready(id))).map(|typed| rig::inputs(&typed)).unwrap_or_else(|| vec![None; segments.len()]);
                    self.rig = selected.and_then(|joint| rig::panel(&segments, joint, &inputs, false)).map(Arc::new);
                    self.guides = selected.map(|joint| rig::guides(&segments, &self.parents, joint, &inputs)).unwrap_or_default();
                }
                None => {
                    self.tree = Tree::default();
                    self.parts.clear();
                    self.name.clear();
                    self.parents.clear();
                    self.rig = None;
                    self.guides = rig::Guides::default();
                }
            }
            self.scale = self.bound_uid().and_then(|uid| document.and_then(|document| document.frame_records_ready()).and_then(|frame| object_of(&frame, uid)))
                .and_then(|object| number(object.get("scale"))).unwrap_or(1.0);
        }
        let mut model = self.build(selected, documents);
        if self.key.branch_selected {
            // Structure is preorder: descendants directly follow the root, until the next sibling.
            // Retain this span across guide-only updates, even if the root is outside the visible page.
            if !figure_changed && !branch_changed {
                model.selected_branch_rows = self.model.selected_branch_rows.clone();
            } else if let Some(first) = model.tree.rows.iter().position(|row| Some(row.index) == selected) {
                let rows = &model.tree.rows;
                let children = rows[first + 1..].iter().take_while(|row| row.depth > rows[first].depth).count();
                model.selected_branch_rows = first..first + children + 1;
            }
        }
        if *self.model != model {
            self.model = Arc::new(model);
            self.version += 1;
        }
    }

    fn preview_changed(&self) -> bool {
        // The gesture's and drafts' preview is rebuilt every refresh while one is open: they move with the pointer.
        self.gesture.is_some() || self.chain.is_some() || self.polygon.is_some() || self.question.is_some() != self.model.question.is_some()
            || self.pick.as_ref().map(|pick| pick.pick) != self.model.pick || self.placing.as_ref().map(|placing| placing.branch) != self.model.placing
            || self.test.as_ref().map(|test| Arc::as_ptr(test.model())) != self.model.test.as_ref().map(Arc::as_ptr)
            || self.tool != self.model.tool || self.aids != self.model.aids || self.rig_mode != self.model.rig_mode || self.appearance.is_some() != self.model.can_paste
    }

    fn build(&self, selected: Option<usize>, documents: &Documents) -> Model {
        let Some(bound) = &self.bound else {
            // Test rig opens outside Build too (the figure's ⋯ menu).
            return Model { tool: self.tool, rig_mode: self.rig_mode, aids: self.aids, test: self.test.as_ref().map(|test| test.model().clone()), ..Model::default() };
        };
        let started = bound.type_id.is_some();
        let empty = if !started {
            Some(Msg::new("builderOutliner.pickLineOrCircleInTheToolBar"))
        } else if bound.uid.is_none() {
            Some(Msg::new("builderOutliner.noInstanceInThisFrame"))
        } else { None };
        // `modeMessage`: an open pick first, then the tool's.
        let hint = if let Some(pick) = &self.pick {
            let (title, message) = pick.pick.hint();
            Some(Hint { icon: "link", title, message, cancel: true })
        } else if self.placing.is_some() {
            Some(Hint { icon: "duplicate", title: Msg::new("app.chooseAParentJoint"), message: Msg::new("app.forTheCopy"), cancel: true })
        } else { match self.tool {
            Tool::Line | Tool::Circle => {
                let circle = self.tool == Tool::Circle;
                Some(Hint {
                    icon: if circle { "circle" } else { "line" },
                    title: Msg::new(if started { "app.dragFromAJoint" } else { "app.dragOnTheCanvas" }),
                    message: Msg::new(match (started, circle) { (true, false) => "app.toAddALine", (true, true) => "app.toAddACircle", (false, false) => "app.toDrawTheFigureSFirstLine", (false, true) => "app.toDrawTheFigureSFirstCircle" }),
                    cancel: false,
                })
            }
            Tool::Chain => Some(Hint { icon: "builder-chain", title: Msg::new("app.clickToAddPoints"), message: Msg::new("app.enterFinishesBackspaceRemovesTheLast"), cancel: false }),
            Tool::Polygon => Some(Hint { icon: "polygon", title: Msg::new("app.clickJointsToTrace"), message: Msg::new("app.shiftClickAnAreaToFillEnterFinishes"), cancel: false }),
            _ => None,
        } };
        let draft = if let Some(chain) = &self.chain {
            Some(Draft { polygon: false, count: Msg::new("builderConstruction.links").with("value", chain.points.len().saturating_sub(1)), can_finish: chain.points.len() >= 2 })
        } else {
            self.polygon.as_ref().map(|polygon| Draft { polygon: true, count: Msg::new("app.joints").with("count", polygon.handles.len()), can_finish: polygon.handles.len() >= 3 })
        };
        Model {
            active: true,
            mode: Some(bound.mode),
            name: self.name.clone(),
            tree: self.tree.clone(),
            empty,
            tool: self.tool,
            rig_mode: self.rig_mode,
            aids: self.aids,
            hint,
            draft,
            preview: self.preview(selected, documents),
            question: self.question.map(|mode| Question { mode, name: if self.name.is_empty() { Label::Msg(Msg::new("vfxInspector.figure")) } else { Label::plain(self.name.as_str()) } }),
            selected_parts: self.parts.clone(),
            selected_branch_rows: 0..0,
            selected,
            can_paste: self.appearance.is_some(),
            pick: self.pick.as_ref().map(|pick| pick.pick),
            rig: self.rig.clone(),
            guides: self.guides.clone(),
            test: self.test.as_ref().map(|test| test.model().clone()),
            construction_color: self.color.filter(|_| self.aids.construction),
            placing: self.placing.as_ref().map(|placing| placing.branch),
        }
    }

    /// `builderStrokeAppearance`: the new part takes its parent's colour and thickness (times the figure's scale).
    fn stroke(&self, documents: &Documents) -> Stroke {
        let joint = documents.active().and_then(|document| document.view().ok().map(|view| view.selection.joint)).unwrap_or(-1);
        let segments = self.segments(documents);
        let parent = usize::try_from(joint).ok().and_then(|joint| segments.get(joint));
        let rgb = parent.and_then(|segment| segment.get("color_rgb").and_then(Value::numbers)).filter(|rgb| rgb.len() >= 3).unwrap_or_else(|| vec![48.0, 48.0, 56.0]);
        let width = parent.and_then(|segment| number(segment.get("thickness"))).unwrap_or(8.0) * self.scale.abs();
        Stroke { color: [rgb[0] as u8, rgb[1] as u8, rgb[2] as u8], width }
    }

    fn preview(&self, _selected: Option<usize>, documents: &Documents) -> Preview {
        let mut preview = Preview::default();
        match &self.gesture {
            Some(Gesture::Stroke { circle, start, current, snapped, .. }) => {
                if *circle {
                    let centre = [(start[0] + current[0]) / 2.0, (start[1] + current[1]) / 2.0];
                    preview.circle = Some((centre, ((current[0] - start[0]).powi(2) + (current[1] - start[1]).powi(2)).sqrt() / 2.0));
                } else {
                    preview.band = Some((*start, *current));
                }
                preview.stroke = Some(self.stroke(documents));
                preview.snapped = *snapped;
            }
            Some(Gesture::Rig { .. } | Gesture::Bend { .. }) | None => {}
        }
        if let Some(chain) = &self.chain {
            preview.path = chain.points.clone();
            preview.markers = chain.points.clone();
            preview.band = chain.points.last().map(|last| (*last, chain.current));
            preview.stroke = Some(self.stroke(documents));
        }
        if let Some(polygon) = &self.polygon {
            preview.path = polygon.points.clone();
            preview.markers = polygon.points.clone();
            preview.closed = polygon.points.len() >= 3;
        }
        preview
    }
}

/// The definition `type_id` in the document's records.
fn definition(records: &Value, type_id: u32) -> Option<Value> {
    records.get("figure_types").and_then(Value::elements)?.iter().find(|figure| number(figure.get("figure_type_id")) == Some(f64::from(type_id)))
}

fn records_of(documents: &Documents) -> Option<&Value> {
    documents.active().and_then(|document| document.records().ok())
}

/// The record of figure `uid` in a frame's records.
fn object_of(frame: &Value, uid: u32) -> Option<Value> {
    frame.get("objects").and_then(Value::elements)?.iter().find(|object| number(object.get("unique_id")) == Some(f64::from(uid)))
}
