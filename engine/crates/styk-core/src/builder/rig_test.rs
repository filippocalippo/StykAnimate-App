//! Test rig (`src/rig-test-ui.mjs` `openRigTest`): a detached session on a copy of the figure, posed by its joints to see
//! how the rig answers, with the selected joint's length (or a connector's slide) and angle as numbers, Fit and Reset.
//!
//! The copy is the figure alone at the playhead (`figureDocument`), opened as a document of its own on an engine of its own:
//! nothing done in the test reaches the project, its history or its selection, and closing the test throws the copy away.
//! Its picture is the stage's: while the test is open the stage draws the test's frame instead of the project's (the
//! core hands it over after every change, [`super::Picture::Test`]), and a front end draws [`Model::handles`] over it.
//! Presses on the stage pose the copy: the joint under the press is chosen and follows the pointer (`poseJoint`), Ctrl
//! (the dock's stretch) stretches it, the release commits the pose in the copy's own history.

use std::sync::Arc;

use crate::answers;
use crate::documents::{DocumentId, Documents, PreparedDocument};
use crate::engine::{Budgets, Engine, Obj, Value};
use crate::i18n::{Label, Msg};

/// What the person did in the test.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Choose the joint the numbers show, by its segment id.
    Joint(f64),
    /// The selected joint's length (px), or a connector's slide in percent.
    Value(f64),
    /// The selected joint's angle, in degrees.
    Angle(f64),
    /// Back to the figure as the test opened.
    Reset,
    /// Fit the copy on the stage.
    Fit,
    /// Close the test ("Return to builder").
    Close,
}

/// One joint the test can choose (`#rig-test-joint`'s options): every part but the auxiliary ones, and the control.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub id: f64,
    pub label: Label,
}

/// A joint's handle in the test's picture, in the copy's document units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub id: f64,
    pub at: [f64; 2],
    pub selected: bool,
}

/// What the test shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    /// The dialog's title: the figure's name.
    pub name: Label,
    pub joints: Vec<Joint>,
    /// The selected joint's segment id.
    pub selected: f64,
    /// Its length in px, or (`slide`) a connector's slide in percent, rounded as the field shows it.
    pub value: f64,
    pub slide: bool,
    /// The field's largest value (100 for a slide).
    pub max: f64,
    /// Its angle in degrees; `angle_enabled` is false for a connector or a locked angle.
    pub angle: f64,
    pub angle_enabled: bool,
    /// Every joint's handle, the selected one marked (`paint`'s dots).
    pub handles: Vec<Handle>,
    /// The close button's words: "Return to builder" while Build is open.
    pub close: Msg,
}

/// An open test.
pub struct RigTest {
    documents: Documents,
    session: answers::Session,
    /// The copy as it opened, for Reset.
    source: Value,
    uid: u32,
    control: f64,
    dragging: bool,
    model: Arc<Model>,
}

impl std::fmt::Debug for RigTest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RigTest").field("uid", &self.uid).field("control", &self.control).field("dragging", &self.dragging).finish()
    }
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs { out.set(key, value.clone()); }
    Value::object(out)
}

fn round(value: f64, places: f64) -> f64 {
    let scaled = value * places;
    let floor = scaled.floor();
    (if scaled - floor >= 0.5 { floor + 1.0 } else { floor }) / places
}

fn open(document: &Value) -> Result<Documents, Msg> {
    let engine = Engine::new(|| 0.0, Budgets::for_device(None));
    let opened = engine.open_document(styk_engine::document::OpenSource::Tree { document: document.clone(), name: "rig-test" }, styk_engine::document::OpenOptions { layer_timeline: true }, &|| false)
        .map_err(|_| Msg::new("native.operationFailed"))?;
    let prepared = PreparedDocument::from_opened(opened, &|| false).map_err(|_| Msg::new("native.operationFailed"))?;
    let mut documents = Documents::new();
    documents.open(prepared).map_err(|_| Msg::new("native.operationFailed"))?;
    Ok(documents)
}

impl RigTest {
    /// Opens the test on `document` (a figure document), with the joint `selected` (a segment id) chosen when the figure has
    /// it, else its first part that is not auxiliary.
    pub fn open(document: Value, selected: Option<f64>, building: bool) -> Result<RigTest, Msg> {
        let documents = open(&document)?;
        let mut test = RigTest { documents, session: answers::Session::default(), source: document, uid: 0, control: 0.0, dragging: false, model: Arc::new(Model {
            name: Label::plain(""), joints: Vec::new(), selected: 0.0, value: 0.0, slide: false, max: 1e6, angle: 0.0, angle_enabled: true, handles: Vec::new(),
            close: Msg::new(if building { "rigTestUi.returnToBuilder" } else { "rigTestUi.close" }),
        }) };
        let segments = test.segments();
        let first = segments.iter().find(|segment| num(segment.get("aux_code")) != Some(1.0)).or(segments.first()).and_then(|segment| num(segment.get("segment_id")));
        test.control = selected.filter(|id| segments.iter().any(|segment| num(segment.get("segment_id")) == Some(*id))).or(first).ok_or_else(|| Msg::new("native.operationFailed"))?;
        test.uid = test.object().and_then(|object| num(object.get("unique_id"))).ok_or_else(|| Msg::new("native.operationFailed"))? as u32;
        test.select(test.control)?;
        test.refresh();
        Ok(test)
    }

    fn id(&self) -> DocumentId {
        self.documents.active().map(|document| document.id()).expect("the test holds its copy")
    }

    fn figure(&self) -> Option<Value> {
        self.documents.active()?.records().ok()?.get("figure_types")?.item(0)
    }

    fn segments(&self) -> Vec<Value> {
        self.figure().and_then(|figure| figure.get("segments").and_then(Value::elements).map(|items| items.iter().collect())).unwrap_or_default()
    }

    fn object(&self) -> Option<Value> {
        self.documents.active()?.frame_records().ok()?.get("objects")?.item(0)
    }

    fn call(&mut self, method: &str, args: &[Value]) -> Result<(), Msg> {
        let id = self.id();
        answers::call(&mut self.documents, id, method, args, &mut self.session).map(drop)
    }

    fn select(&mut self, id: f64) -> Result<(), Msg> {
        let index = self.segments().iter().position(|segment| num(segment.get("segment_id")) == Some(id)).ok_or_else(|| Msg::new("errors.rigTestUi.chooseAnExistingJoint"))?;
        self.call("select", &[Value::Num(f64::from(self.uid)), Value::Num(index as f64), obj(&[])])
    }

    /// The test's facts.
    pub fn model(&self) -> &Arc<Model> {
        &self.model
    }

    /// The copy's frame on show, for the stage to draw.
    pub fn shown(&mut self) -> Option<Arc<styk_edit::ShownScene>> {
        let id = self.id();
        self.documents.shown_scene(id)
    }

    /// The test's facts again, from the copy as it is now (`render`).
    fn refresh(&mut self) {
        let segments = self.segments();
        let joint = self.documents.active().and_then(|document| document.view().ok()).map_or(-1, |view| view.selection.joint);
        let Some(selected) = usize::try_from(joint).ok().and_then(|joint| segments.get(joint)) else { return };
        let selected_id = num(selected.get("segment_id")).unwrap_or(0.0);
        let object = self.object();
        let len_flag = object.as_ref().is_some_and(|object| object.get("len_flag").is_some_and(Value::truthy));
        let index = joint as usize;
        let rig = selected.get("_stykRig");
        let connector = rig.is_some_and(|rig| rig.get("connector").is_some_and(Value::truthy));
        let locked = rig.is_some_and(|rig| rig.get("angleLock").is_some_and(Value::truthy));
        let length = if len_flag { object.as_ref().and_then(|object| object.get("lengths")).and_then(|lengths| lengths.item(index)).and_then(|v| v.as_f64()) } else { num(selected.get("length")) }.unwrap_or(0.0);
        let angles = object.as_ref().and_then(|object| object.get("angles")).and_then(|angles| angles.item(index)).and_then(|v| v.as_f64());
        let angle = angles.or_else(|| num(selected.get("angle_rad"))).unwrap_or(0.0);
        let handles = self.handles(&segments, selected_id);
        let joints = segments.iter().filter(|segment| num(segment.get("aux_code")) != Some(1.0) || num(segment.get("segment_id")) == Some(self.control)).filter_map(|segment| {
            let id = num(segment.get("segment_id"))?;
            let name = segment.get("name").and_then(Value::as_str).filter(|name| !name.is_empty());
            Some(Joint { id, label: name.map_or_else(|| Label::Msg(Msg::new("builderSurfaceUi.jointNumber").with("id", id)), Label::plain) })
        }).collect();
        let model = Model {
            name: self.figure().and_then(|figure| figure.get("name").and_then(Value::as_str).map(Label::plain)).unwrap_or_else(|| Label::key("vfxInspector.figure")),
            joints,
            selected: selected_id,
            value: round(length * if connector { 100.0 } else { 1.0 }, 1000.0),
            slide: connector,
            max: if connector { 100.0 } else { 1e6 },
            angle: round(angle * 180.0 / std::f64::consts::PI, 100.0),
            angle_enabled: !connector && !locked,
            handles,
            close: self.model.close.clone(),
        };
        if *self.model != model { self.model = Arc::new(model); }
    }

    /// Where each joint's handle is in the copy's frame: the figure's evaluated joints (auxiliary parts but the selected one
    /// left out, as `paint` draws them).
    fn handles(&mut self, segments: &[Value], selected: f64) -> Vec<Handle> {
        let Some(shown) = self.shown() else { return Vec::new() };
        let Some(object) = shown.scene.objects.first() else { return Vec::new() };
        segments.iter().enumerate().filter_map(|(index, segment)| {
            let id = num(segment.get("segment_id"))?;
            if num(segment.get("aux_code")) == Some(1.0) && id != selected { return None; }
            let at = *object.ends.get(index)?;
            (!at[0].is_nan()).then_some(Handle { id, at, selected: id == selected })
        }).collect()
    }

    /// A test event; answers whether the copy changed (its picture follows).
    pub fn event(&mut self, event: Event) -> Result<bool, Msg> {
        let changed = match event {
            Event::Joint(id) => { self.select(id)?; true }
            Event::Value(value) => {
                if !value.is_finite() { return Err(Msg::new("errors.nativePropertyEdit.enterAFiniteNumberWithinTheNativeRange")); }
                if self.model.slide { self.call("setConnectorPosition", &[Value::Num(value / 100.0)])?; }
                else { self.call("updateSegment", &[obj(&[("length", Value::Num(value))])])?; }
                true
            }
            Event::Angle(degrees) => {
                if !degrees.is_finite() { return Err(Msg::new("errors.nativePropertyEdit.enterAFiniteNumberWithinTheNativeRange")); }
                self.call("updateSegment", &[obj(&[("angle_rad", Value::Num(degrees * std::f64::consts::PI / 180.0))])])?;
                true
            }
            Event::Reset => {
                self.documents = open(&self.source)?;
                self.session = answers::Session::default();
                self.dragging = false;
                self.select(self.control)?;
                true
            }
            Event::Fit | Event::Close => false,
        };
        self.refresh();
        Ok(changed)
    }

    /// A press, move, release or cancel on the stage, in the copy's document units, with the radius a press reaches (14
    /// stage points at the stage's zoom, or a finger's reach).
    pub fn pointer(&mut self, phase: super::Phase, at: [f64; 2], radius: f64, stretch: bool) -> Result<bool, Msg> {
        if !at.iter().all(|v| v.is_finite()) { return Ok(false); }
        match phase {
            super::Phase::Down => {
                let mut best = radius;
                let mut chosen = None;
                for handle in &self.model.handles {
                    if self.segments().iter().any(|segment| num(segment.get("segment_id")) == Some(handle.id) && num(segment.get("aux_code")) == Some(1.0)) { continue; }
                    let d = styk_math::hypot(at[0] - handle.at[0], at[1] - handle.at[1]);
                    if d < best { best = d; chosen = Some(handle.id); }
                }
                let Some(id) = chosen else { return Ok(false) };
                self.select(id)?;
                self.call("beginDrag", &[Value::str("Test pose")])?;
                self.dragging = true;
            }
            super::Phase::Move => {
                if !self.dragging { return Ok(false); }
                self.call("poseJoint", &[Value::Num(at[0]), Value::Num(at[1]), obj(&[("stretch", Value::Bool(stretch)), ("snap", Value::Bool(false))])])?;
            }
            super::Phase::Up => {
                if !self.dragging { return Ok(false); }
                self.dragging = false;
                self.call("commitDrag", &[])?;
            }
            super::Phase::Cancel => {
                if !self.dragging { return Ok(false); }
                self.dragging = false;
                self.call("cancelDrag", &[])?;
            }
        }
        self.refresh();
        Ok(true)
    }

    /// A drag is under way in the test.
    pub fn dragging(&self) -> bool {
        self.dragging
    }

    /// The copy's handles' extent with the test's margin (45 units), for Fit: low and high corners.
    pub fn extent(&self) -> Option<([f64; 2], [f64; 2])> {
        let handles = &self.model.handles;
        if handles.is_empty() { return None; }
        let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for handle in handles { for axis in 0..2 { low[axis] = low[axis].min(handle.at[axis]); high[axis] = high[axis].max(handle.at[axis]); } }
        Some(([low[0] - 45.0, low[1] - 45.0], [high[0] + 45.0, high[1] + 45.0]))
    }
}
