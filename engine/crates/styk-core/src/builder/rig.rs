//! Rig setup in Build: the owner of every `rig-*` command (`src/app.mjs`'s `rig-*` entries and `beginRigAnchorPick`), the
//! anchor and driver pick modes, the Rig section's model and its edits (`src/rig-controls.mjs`: `rigSections`,
//! `rigControlChange`), and the connector and Smart Stretch guides (`drawConnectorGuides`, `drawRigGuides`).
//!
//! The engine does the work: `addConnector`, `addWeightedJoint`, `bindStretchParts`, `setRigBehavior`, `enableSmartStretch`,
//! `setAngleLock`, `setSecondaryAngleReference` and `setConnectorPosition` are `styk-edit` session commands, one history entry
//! each, acting on the session's selected joint. What is here is which call a control or a pick makes, and the facts a
//! panel and the stage show.
//!
//! A front end shows the [`Panel`] where the Properties panel puts its `rig` slot, sends a control's change back as
//! [`super::Event::Rig`] (its `id` and the new value), and offers the pick buttons (`rig-pick-start`, `rig-pick-end`,
//! `rig-pick-driver`) and the Link actions (`rig-connect`, `rig-weighted`) as the registry commands they name. While a pick is
//! open, the next press on a joint of the figure answers it; Cancel (Escape, or the hint's Cancel) ends it.

use std::sync::Arc;

use crate::answers;
use crate::commands::CommandId;
use crate::documents::Documents;
use crate::engine::{Obj, Value};
use crate::i18n::{Label, Msg};

use super::{Builder, Outcome};

/// What the next press on a joint answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// The second joint of a new connector (`rig-connect` with one joint selected).
    Connect,
    /// A connector's anchor A or B (`rig-pick-start`, `rig-pick-end`).
    Start,
    End,
    /// The joint whose Smart Stretch drives this one (`rig-pick-driver`).
    Driver,
}

impl Pick {
    /// The stage header's message while the pick is open (`modeMessage`'s `connect-…`): its title and the rest.
    pub fn hint(self) -> (Msg, Msg) {
        match self {
            Pick::Driver => (Msg::new("app.clickASmartStretchJoint"), Msg::new("app.onThisFigure")),
            Pick::Start | Pick::End => (Msg::new("app.clickTheNewAnchor"), Msg::new("app.onThisFigure")),
            Pick::Connect => (Msg::new("app.clickTheSecondJoint"), Msg::new("app.toConnectIt")),
        }
    }
}

/// An open pick: what it answers, the joint it began from (a new connector's first end) and the figure and document it is
/// for (another figure selected or another document on show ends it, as `pending.uid` and `pending.token` do today).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picking {
    pub pick: Pick,
    pub start: f64,
    pub uid: u32,
    pub lineage: u64,
}

/// A control's new value.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Number(f64),
    Choice(Arc<str>),
    Switch(bool),
}

/// One choice of a select.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: &'static str,
    pub label: Msg,
}

/// One row of a rig section (today's inspector descriptors, by kind). `id` is the control's id: what
/// [`super::Event::Rig`] names.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// A number field: its label, value in `unit` ("px", "%", "°", "×" or none) and the range the field offers.
    Number { id: Arc<str>, label: Label, value: f64, unit: &'static str, min: f64, max: f64, description: Option<Msg> },
    /// A select: its value is one of `options`' values.
    Select { id: Arc<str>, label: Msg, value: Arc<str>, options: Vec<Choice>, description: Option<Msg> },
    /// A switch.
    Switch { id: Arc<str>, label: Msg, on: bool, tip: Option<Msg> },
    /// A named value with a button that picks it on the canvas (an anchor, the stretch driver): `pick` is the command the
    /// button runs.
    Item { label: Msg, value: Label, pick: CommandId, action: Msg },
    /// Buttons that run registry commands (Link: Connect, Weighted), under a label.
    Actions { label: Msg, items: Vec<Action> },
    /// A quiet line of text.
    Meta(Msg),
    /// A behaviour's block: its title and its rows (a block's settings show only while its head turns them on).
    Group { title: Label, rows: Vec<Row> },
}

/// A button of an actions row.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub id: CommandId,
    pub icon: &'static str,
    pub label: Msg,
    pub tip: Msg,
}

/// A rig section: always these three, in this order, so the panel's places stay put (`rigSections`).
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// `rig-controls`, `rig-attachment` or `rig-path-keys`.
    pub id: &'static str,
    pub title: Msg,
    /// Its body shows: the Rig section while the part has a rig, Attachment while it is customised.
    pub open: bool,
    /// It does not apply to this part.
    pub hidden: bool,
    pub rows: Vec<Row>,
}

/// The selected part's rig, as Build's Properties shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    /// The part's segment id.
    pub segment: u32,
    pub sections: Vec<Section>,
}

impl Panel {
    /// The control `id`, wherever it is.
    pub fn find(&self, id: &str) -> Option<&Row> {
        fn walk<'a>(rows: &'a [Row], id: &str) -> Option<&'a Row> {
            rows.iter().find_map(|row| match row {
                Row::Number { id: own, .. } | Row::Select { id: own, .. } | Row::Switch { id: own, .. } if &**own == id => Some(row),
                Row::Group { rows, .. } => walk(rows, id),
                _ => None,
            })
        }
        self.sections.iter().find_map(|section| walk(&section.rows, id))
    }
}

/// Which parts the guides join, as joints of the definition (-1: the origin), for the stage to place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guides {
    /// The selected connector: its anchor A, its sliding joint and its anchor B (`drawConnectorGuides`).
    pub connector: Option<[i32; 3]>,
    /// A ring on the joint a legacy follow is driven by (`drawRigGuides`).
    pub rings: Vec<i32>,
    /// The parts the selected part's Smart Stretch drives, each from its parent's joint to its own.
    pub driven: Vec<[i32; 2]>,
}

/// The route of `Owner::Rig` (`routes.rs`): every `rig-*` command, Build's while it is active.
pub(crate) fn route(core: &mut crate::app::Core, id: CommandId) -> Option<Vec<crate::commands::Effect>> {
    core.build_rig(id)
}

fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut out = Obj::new();
    for (key, value) in pairs { out.set(key, value.clone()); }
    Value::object(out)
}

/// An object member the engine reads as `undefined` (`src/engine/engine-owner.mjs`'s encoding): a patch removes it.
fn undefined() -> Value {
    obj(&[("@undefined", Value::Bool(true))])
}

/// `Math.round(radians * 180 / Math.PI * 100) / 100`, as JavaScript rounds (half up).
fn degrees(radians: f64) -> f64 {
    js_round(radians * 180.0 / std::f64::consts::PI * 100.0) / 100.0
}

fn js_round(value: f64) -> f64 {
    if !value.is_finite() { return value; }
    let floor = value.floor();
    if value - floor >= 0.5 { floor + 1.0 } else { floor }
}

fn id(text: &str) -> Arc<str> {
    Arc::from(text)
}

fn number(id_: &str, label: Label, value: f64, unit: &'static str, min: f64, max: f64) -> Row {
    Row::Number { id: id(id_), label, value, unit, min, max, description: None }
}

fn described(row: Row, text: Msg) -> Row {
    match row {
        Row::Number { id, label, value, unit, min, max, .. } => Row::Number { id, label, value, unit, min, max, description: Some(text) },
        Row::Select { id, label, value, options, .. } => Row::Select { id, label, value, options, description: Some(text) },
        other => other,
    }
}

fn select(id_: &str, label: &'static str, value: &str, options: &[(&'static str, &'static str)]) -> Row {
    Row::Select { id: id(id_), label: Msg::new(label), value: id(value), options: options.iter().map(|(value, label)| Choice { value, label: Msg::new(label) }).collect(), description: None }
}

fn switch(id_: &str, label: &'static str, on: bool, tip: Option<&'static str>) -> Row {
    Row::Switch { id: id(id_), label: Msg::new(label), on, tip: tip.map(Msg::new) }
}

fn group(title: Label, rows: Vec<Option<Row>>) -> Row {
    Row::Group { title, rows: rows.into_iter().flatten().collect() }
}

/// A rig joint's name in a row (`name` in `rigSections`): the part's own name, else the origin or "Joint N".
fn joint_name(segments: &[Value], id: f64) -> Label {
    let authored = segments.iter().find(|segment| num(segment.get("segment_id")) == Some(id)).and_then(|segment| segment.get("name")).and_then(Value::as_str).filter(|name| !name.is_empty());
    match authored {
        Some(name) if id != 0.0 => Label::plain(name),
        _ if id == 0.0 => Label::key("rigControls.origin"),
        _ => Label::Msg(Msg::new("builderSurfaceUi.jointNumber").with("id", id)),
    }
}

/// A weighted joint's origin, anchor count and anchors, each a joint and its weight, under `prefix` (`anchorRows`).
fn anchor_rows(weighted: &Value, prefix: &str) -> Vec<Row> {
    let anchors: Vec<Value> = weighted.get("anchors").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
    let mut rows = vec![
        number(&format!("{prefix}origin"), Label::key("rigControls.originJoint"), num(weighted.get("origin")).unwrap_or(0.0), "", 0.0, 65535.0),
        described(number(&format!("{prefix}count"), Label::key("rigControls.anchors"), anchors.len() as f64, "", 1.0, 16.0), Msg::new("rigControls.numberOfAnchors")),
    ];
    for (i, anchor) in anchors.iter().enumerate() {
        let place = (i + 1) as f64;
        rows.push(number(&format!("{prefix}joint-{i}"), Label::Msg(Msg::new("rigControls.anchor").with("value", place)), num(anchor.get("joint")).unwrap_or(0.0), "", 0.0, 65535.0));
        rows.push(described(number(&format!("{prefix}weight-{i}"), Label::key("rigControls.weight"), num(anchor.get("weight")).unwrap_or(0.0), "×", -100.0, 100.0), Msg::new("rigControls.anchorWeight").with("value", place)));
    }
    rows
}

/// The selected part's rig sections (`rigSections`): Rig (titled, open while the part has a rig), Attachment and an
/// angle-driven path's Reference positions, each hidden where it does not apply, all three while `hidden` (a connector's
/// Slider part). `inputs` is the rig plan's stretch source of each part (`plan.inputs`), by place in the definition.
pub fn panel(segments: &[Value], selected: usize, inputs: &[Option<usize>], hidden: bool) -> Option<Panel> {
    let segment = segments.get(selected)?;
    let segment_id = num(segment.get("segment_id")).unwrap_or(0.0) as u32;
    let none = |id: &'static str| Section { id, title: Msg::new("rigControls.rig"), open: false, hidden: true, rows: Vec::new() };
    if hidden {
        return Some(Panel { segment: segment_id, sections: vec![none("rig-controls"), none("rig-attachment"), none("rig-path-keys")] });
    }
    let empty = Value::object(Obj::new());
    let r = segment.get("_stykRig").filter(|r| r.is_object()).unwrap_or(&empty);
    let has = |key: &str| r.get(key).is_some_and(Value::truthy);
    let rigged = ["connector", "stretch", "follow", "response", "angleLock", "weighted", "anglePath", "orientation"].iter().any(|key| has(key));
    let title = Msg::new(if has("weighted") { "rigControls.weightedJoint" } else if has("anglePath") { "rigControls.angleDrivenPath" } else { "rigControls.rig" });
    let rig = |rows: Vec<Row>| Section { id: "rig-controls", title: title.clone(), open: rigged, hidden: false, rows };
    if let Some(weighted) = r.get("weighted").filter(|w| w.truthy()) {
        let depth = weighted.get("depth").filter(|depth| depth.truthy());
        let mut rows = anchor_rows(weighted, "rig-weighted-");
        rows.push(switch("rig-weighted-depth-enabled", "rigControls.includeSurfaceDepth", depth.is_some(), None));
        if let Some(depth) = depth { rows.push(Row::Group { title: Label::key("rigControls.depthAnchors"), rows: anchor_rows(depth, "rig-weighted-depth-") }); }
        rows.push(Row::Meta(Msg::new("rigControls.offsetsFromTheOriginAreMultipliedByTheir")));
        return Some(Panel { segment: segment_id, sections: vec![rig(rows), none("rig-attachment"), none("rig-path-keys")] });
    }
    if let Some(path) = r.get("anglePath").filter(|p| p.truthy()) {
        let depth = path.get("source").is_some_and(|source| !source.is_null());
        let rows = if depth {
            vec![number("rig-path-source", Label::key("rigControls.depthSourceJoint"), num(path.get("source")).unwrap_or(0.0), "", 1.0, 65535.0)]
        } else {
            vec![
                number("rig-path-driver", Label::key("rigControls.turnJoint"), num(path.get("driver")).unwrap_or(0.0), "", 1.0, 65535.0),
                described(number("rig-path-pitch", Label::key("rigControls.nodJoint"), num(path.get("pitch")).unwrap_or(0.0), "", 0.0, 65535.0), Msg::new("rigControls.nodJoint0Off")),
            ]
        };
        let keys: Vec<Value> = path.get("keys").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
        let key_rows = if depth { Vec::new() } else {
            keys.iter().enumerate().map(|(i, key)| {
                let values = key.numbers().unwrap_or_default();
                let at = format!("{}°", degrees(values.first().copied().unwrap_or(0.0)));
                let axes = [Label::plain("X"), Label::plain("Y"), Label::key("rigControls.depth")];
                let rows = axes.into_iter().enumerate().map(|(j, axis)| {
                    let description = Msg::new("rigControls.at").with("axis", match &axis { Label::Plain(text) => crate::i18n::Arg::from(text.to_string()), Label::Msg(_) => crate::i18n::Arg::from(Msg::new("rigControls.depth")) }).with("at", at.clone());
                    Some(described(number(&format!("rig-path-key-{i}-{}", j + 1), axis, values.get(j + 1).copied().unwrap_or(0.0), "px", -1e6, 1e6), description))
                }).collect();
                group(Label::Msg(Msg::new("rigControls.at2").with("at", at)), rows)
            }).collect()
        };
        let keys_section = Section { id: "rig-path-keys", title: Msg::new("rigControls.referencePositions"), open: true, hidden: depth, rows: key_rows };
        return Some(Panel { segment: segment_id, sections: vec![rig(rows), none("rig-attachment"), keys_section] });
    }
    let source = inputs.get(selected).copied().flatten();
    let connector = r.get("connector").filter(|c| c.truthy());
    let stretch = r.get("stretch").filter(|d| d.truthy());
    let follow = r.get("follow").filter(|f| f.truthy());
    let response = r.get("response").filter(|v| v.truthy());
    let lock = r.get("angleLock").filter(|v| v.truthy());
    let pick_row = |key: &str, letter: &str, pick: CommandId| Row::Item {
        label: Msg::new("rigControls.anchor").with("value", letter.to_string()),
        value: joint_name(segments, connector.and_then(|c| num(c.get(key))).unwrap_or(0.0)),
        pick,
        action: Msg::new("rigControls.pickAnchorOnCanvas").with("anchor", letter.to_string()),
    };
    let link = if connector.is_some() {
        Row::Group { title: Label::key("rigControls.anchors"), rows: vec![pick_row("start", "A", CommandId::RigPickStart), pick_row("end", "B", CommandId::RigPickEnd)] }
    } else {
        Row::Actions { label: Msg::new("rigControls.link"), items: vec![
            Action { id: CommandId::RigConnect, icon: "link", label: Msg::new("rigControls.connect"), tip: Msg::new("rigControls.connectJointsLinkThisJointToAnotherWith") },
            Action { id: CommandId::RigWeighted, icon: "nodes", label: Msg::new("rigControls.weighted"), tip: Msg::new("rigControls.weightedJointAddAJointThatFollowsA") },
        ] }
    };
    let stretch_source = stretch.and_then(|d| d.get("source")).and_then(Value::as_str);
    let slide = connector.is_some() && stretch_source.is_some_and(|source| !source.is_empty() && source != "span");
    let mut stretch_rows = vec![Some(switch("rig-stretch-enabled", "rigControls.smartStretch", stretch.is_some(), Some("rigControls.holdCtrlWhileDraggingToStretchNewAttached")))];
    if let Some(d) = stretch {
        let value = |key: &str| num(d.get(key)).unwrap_or(f64::NAN);
        stretch_rows.extend([
            connector.map(|_| select("rig-source", "rigControls.drivenBy", stretch_source.unwrap_or("span"), &[("span", "rigControls.anchorDistance"), ("slide", "rigControls.slidePosition"), ("combined", "rigControls.distanceSlide")])),
            Some(number("rig-rest", Label::key("rigControls.restLength"), value("restLength"), "px", 0.0001, 1e6)),
            slide.then(|| number("rig-rest-position", Label::key("rigControls.restSlide"), value("restPosition") * 100.0, "%", 0.01, 100.0)),
            Some(number("rig-min", Label::key("rigControls.minimum"), value("min") * 100.0, "%", 0.0, 10000.0)),
            Some(number("rig-max", Label::key("rigControls.maximum"), value("max") * 100.0, "%", 1.0, 10000.0)),
            Some(described(select("rig-width", "rigControls.width", d.get("width").and_then(Value::as_str).unwrap_or(""), &[("keep", "rigControls.keepWidth"), ("inverse", "rigControls.thickenOnCompression"), ("scale", "rigControls.scaleWithLength")]), Msg::new("rigControls.widthResponse"))),
            (!d.get("branch").is_some_and(Value::truthy)).then(|| switch("rig-auto-branch", "rigControls.includeNewParts", false, Some("rigControls.newPartsAttachedBelowStretchWithThisOne"))),
        ]);
    }
    let stretch_block = group(Label::key("rigControls.smartStretch"), stretch_rows);
    let mode = response.and_then(|v| v.get("mode")).or_else(|| follow.and_then(|f| f.get("mode"))).and_then(Value::as_str).unwrap_or("stretch").to_string();
    let respond = (source.is_some() || follow.is_some() || response.is_some()).then(|| {
        let mut rows = vec![Some(select("rig-response", "rigControls.stretchResponse", &mode, &[("stretch", "rigControls.stretch"), ("rigid", "rigControls.keepRigidPassThrough"), ("stop", "rigControls.stopAtThisJoint")]))];
        if mode != "stop" {
            if mode == "stretch" { rows.push(Some(number("rig-multiplier", Label::key("rigControls.multiplier"), response.and_then(|v| num(v.get("multiplier"))).unwrap_or(1.0), "×", -10.0, 10.0))); }
            rows.push(Some(switch("rig-reset-impulse", "rigControls.resetImpulseHere", response.is_some_and(|v| v.get("reset").is_some_and(Value::truthy)), Some("rigControls.restartTheStretchAxisAtThisJointAnd"))));
        }
        group(Label::key("rigControls.stretchResponse"), rows)
    });
    let lock_mode = lock.and_then(|l| l.get("mode")).and_then(Value::as_str);
    let parent = lock_mode == Some("parent");
    let second = lock.filter(|_| parent).and_then(|l| l.get("secondary")).filter(|s| s.truthy());
    let angle = connector.is_none().then(|| {
        let mut rows = vec![Some(select("rig-angle-lock", "rigControls.angleLock", lock_mode.unwrap_or("off"), &[("off", "rigControls.off"), ("figure", "rigControls.figure"), ("parent", "rigControls.movableParent"), ("world", "rigControls.world")]))];
        if let Some(l) = lock {
            rows.push(Some(described(number("rig-lock-angle", Label::key("rigControls.angle"), degrees(num(l.get("angle")).unwrap_or(f64::NAN)), "°", -36000.0, 36000.0), Msg::new("rigControls.lockedAngle"))));
            if parent { rows.push(Some(described(number("rig-lock-multiplier", Label::key("rigControls.rotation"), num(l.get("multiplier")).unwrap_or(f64::NAN), "×", -10.0, 10.0), Msg::new("rigControls.parentRotation")))); }
            rows.push(Some(described(select("rig-lock-space", "rigControls.applies", l.get("space").and_then(Value::as_str).unwrap_or("rendered"), &[("rendered", "rigControls.afterStretch"), ("authored", "rigControls.beforeStretch")]), Msg::new("rigControls.applyAngleLock"))));
        }
        if parent {
            let mut second_rows = vec![Some(described(number("rig-lock-secondary", Label::key("rigControls.joint"), second.and_then(|s| num(s.get("reference"))).unwrap_or(0.0), "", 0.0, 65535.0), Msg::new("rigControls.secondJoint0Off")))];
            if let Some(s) = second {
                second_rows.push(Some(described(number("rig-lock-secondary-multiplier", Label::key("rigControls.rotation"), num(s.get("multiplier")).unwrap_or(f64::NAN), "×", -10.0, 10.0), Msg::new("rigControls.secondRotation"))));
                second_rows.push(Some(described(number("rig-lock-secondary-rest", Label::key("rigControls.restAngle"), num(s.get("restAngle")).unwrap_or(f64::NAN) * 180.0 / std::f64::consts::PI, "°", -36000.0, 36000.0), Msg::new("rigControls.secondRestAngle"))));
            }
            rows.push(Some(group(Label::key("rigControls.secondRotation"), second_rows)));
        }
        group(Label::key("rigControls.angleLock"), rows)
    });
    let orientation = r.get("orientation").and_then(Value::as_str);
    let automatic = follow.is_some_and(|f| f.get("automatic").is_some_and(Value::truthy));
    let custom = orientation == Some("world") || (follow.is_some() && !automatic);
    let attachment_rows = if connector.is_some() { Vec::new() } else {
        let driver = source.and_then(|driver| segments.get(driver)).and_then(|segment| num(segment.get("segment_id")));
        let mut rows = vec![
            Row::Item { label: Msg::new("rigControls.stretchDriver"), value: driver.map_or(Label::key("rigControls.automatic"), |id| joint_name(segments, id)), pick: CommandId::RigPickDriver, action: Msg::new("rigControls.pickStretchDriverOnCanvas") },
            described(select("rig-orientation", "rigControls.orientation", orientation.unwrap_or("inherit"), &[("inherit", "rigControls.followConnector"), ("world", "rigControls.keepAuthoredAngle")]), Msg::new("rigControls.attachmentOrientation")),
        ];
        if follow.is_some() && !automatic && response.and_then(|v| v.get("multiplier")).is_none() {
            rows.push(number("rig-influence", Label::key("rigControls.legacyInfluence"), follow.and_then(|f| num(f.get("influence"))).unwrap_or(f64::NAN), "×", -4.0, 4.0));
        }
        rows
    };
    let attachment = Section { id: "rig-attachment", title: Msg::new("rigControls.attachment"), open: custom, hidden: connector.is_some(), rows: attachment_rows };
    let rows = [Some(link), Some(stretch_block), respond, angle].into_iter().flatten().collect();
    Some(Panel { segment: segment_id, sections: vec![rig(rows), attachment, none("rig-path-keys")] })
}

/// The guides of the selected part (`drawConnectorGuides`, `drawRigGuides`), as joints of the definition.
pub fn guides(segments: &[Value], parents: &[Option<usize>], selected: usize, inputs: &[Option<usize>]) -> Guides {
    let mut guides = Guides::default();
    let Some(segment) = segments.get(selected) else { return guides };
    let index_of = |id: f64| -> Option<i32> {
        if id == 0.0 { return Some(-1); }
        segments.iter().position(|segment| num(segment.get("segment_id")) == Some(id)).map(|index| index as i32)
    };
    let Some(r) = segment.get("_stykRig").filter(|r| r.is_object()) else { return guides };
    if let Some(connector) = r.get("connector").filter(|c| c.truthy())
        && let (Some(a), Some(b)) = (num(connector.get("start")).and_then(index_of), num(connector.get("end")).and_then(index_of))
    {
        guides.connector = Some([a, selected as i32, b]);
    }
    if let Some(driver) = r.get("follow").filter(|f| f.truthy()).and_then(|f| num(f.get("driver"))).and_then(index_of) {
        guides.rings.push(driver);
    }
    if r.get("stretch").is_some_and(Value::truthy) {
        for (part, input) in inputs.iter().enumerate() {
            if *input == Some(selected) { guides.driven.push([parents.get(part).copied().flatten().map_or(-1, |p| p as i32), part as i32]); }
        }
    }
    guides
}

/// `plan.inputs`: each part's stretch source (the joint whose Smart Stretch drives it), by place in the definition.
pub fn inputs(figure: &styk_eval::doc::Figure) -> Vec<Option<usize>> {
    match figure.plan.rig.as_deref() {
        Some(plan) => plan.inputs.iter().map(|input| input.as_ref().map(|impulse| impulse.driver)).collect(),
        None => vec![None; figure.segments.len()],
    }
}

impl Builder {
    /// A pick is open: the next press on a joint answers it.
    pub fn picking(&self) -> Option<Pick> {
        self.pick.as_ref().map(|picking| picking.pick)
    }

    /// The selected part of the bound figure, as the session holds it: its place and its record.
    fn selected_segment(&self, documents: &Documents) -> Option<(usize, Value)> {
        let joint = documents.active()?.view().ok()?.selection.joint;
        let joint = usize::try_from(joint).ok()?;
        self.segments(documents).get(joint).cloned().map(|segment| (joint, segment))
    }

    /// A rig command (`rig-*`) while Build is active.
    pub fn rig_command(&mut self, id: CommandId, documents: &mut Documents, session: &mut answers::Session) -> Result<Outcome, Msg> {
        let mut outcome = Outcome::default();
        let segment = self.selected_segment(documents);
        let segment_id = |segment: &Option<(usize, Value)>| segment.as_ref().and_then(|(_, s)| num(s.get("segment_id")));
        match id {
            CommandId::RigConnect | CommandId::RigPickStart | CommandId::RigPickEnd | CommandId::RigPickDriver => {
                let pick = match id { CommandId::RigPickStart => Pick::Start, CommandId::RigPickEnd => Pick::End, CommandId::RigPickDriver => Pick::Driver, _ => Pick::Connect };
                let uid = self.instance(documents)?;
                if self.bound.as_ref().and_then(|bound| bound.type_id).is_none() || (segment.is_none() && pick != Pick::Connect) {
                    return Err(Msg::new("app.selectAJointFirst"));
                }
                // Two joints selected together: Connect links them at once.
                let ids: Vec<f64> = documents.active().map(|document| document.selected_segment_ids().iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                if pick == Pick::Connect && ids.len() == 2 {
                    self.call(documents, "addConnector", &[Value::Num(ids[0]), Value::Num(ids[1])], session)?;
                    outcome.notice = Some(Msg::new("app.connectorAddedDragItsMiddleJointToSlide"));
                    outcome.edited = true;
                } else {
                    self.cancel_drafts();
                    self.tool = super::Tool::Rig;
                    outcome.stage_tool = Some(crate::stage::Tool::Select);
                    let lineage = documents.active().map_or(0, |document| document.lineage());
                    self.pick = Some(Picking { pick, start: segment_id(&segment).unwrap_or(0.0), uid, lineage });
                }
            }
            CommandId::RigWeighted => {
                if let Some((_, s)) = &segment {
                    self.instance(documents)?;
                    let anchor = obj(&[("joint", s.get("segment_id").cloned().unwrap_or(Value::Null)), ("weight", Value::Num(0.5))]);
                    self.call(documents, "addWeightedJoint", &[s.get("parent_id").cloned().unwrap_or(Value::Num(0.0)), Value::array(vec![anchor])], session)?;
                    outcome.edited = true;
                }
            }
            CommandId::RigBindBranch => {
                let id = segment_id(&segment).ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
                self.instance(documents)?;
                self.call(documents, "bindStretchParts", &[Value::Num(id), obj(&[("branch", Value::Bool(true))])], session)?;
                outcome.edited = true;
            }
            CommandId::RigTest => return self.open_test(documents, session),
            _ => return Ok(outcome),
        }
        self.dirty();
        Ok(outcome)
    }

    /// A press while a pick is open (`onPointerDown`'s `state.rigAnchorPick`): the joint under it answers the pick. A press
    /// beside every joint of the figure says so and keeps the pick open.
    pub(super) fn pick_press(&mut self, at: [f64; 2], shown: &super::Shown, documents: &mut Documents, session: &mut answers::Session, outcome: &mut Outcome) -> Result<(), Msg> {
        let Some(picking) = self.pick.clone() else { return Ok(()) };
        let selected = documents.active().and_then(|document| document.view().ok()).and_then(|view| view.selection.uid);
        let lineage = documents.active().map(|document| document.lineage());
        if lineage != Some(picking.lineage) || selected != Some(picking.uid) {
            self.pick = None;
            return Ok(());
        }
        let hit = shown.uid.filter(|uid| *uid == picking.uid).and(shown.nearest(at, shown.radius(shown.reach.max(8.0)), false));
        let Some(hit) = hit else { return Err(Msg::new("app.chooseAJointOnThisFigureEscapeCancels")) };
        let target = if hit.joint < 0 { 0.0 } else { self.segment_id(documents, hit.joint as usize) };
        match picking.pick {
            Pick::Driver => { self.call(documents, "bindStretchParts", &[Value::Num(target)], session)?; }
            Pick::Start | Pick::End => {
                let key = if picking.pick == Pick::Start { "start" } else { "end" };
                self.call(documents, "setRigBehavior", &[obj(&[("connector", obj(&[(key, Value::Num(target))]))])], session)?;
            }
            Pick::Connect => { self.call(documents, "addConnector", &[Value::Num(picking.start), Value::Num(target)], session)?; }
        }
        self.pick = None;
        outcome.notice = Some(Msg::new(match picking.pick {
            Pick::Driver => "app.stretchDriverConnected",
            Pick::Start | Pick::End => "app.connectorAnchorUpdated",
            Pick::Connect => "app.connectorAddedDragItsMiddleJointToSlide",
        }));
        outcome.edited = true;
        Ok(())
    }

    /// Test rig (`openRigTest`): a copy of the bound figure at the playhead, in a session of its own.
    /// Test rig (`openRigTest`): a copy of the figure at the playhead, in a session of its own: in Build the bound figure,
    /// outside it the selected one (the figure's ⋯ menu).
    pub(super) fn open_test(&mut self, documents: &mut Documents, _session: &mut answers::Session) -> Result<Outcome, Msg> {
        let mut outcome = Outcome::default();
        let building = self.bound.is_some();
        let (uid, selected) = if building {
            let uid = self.instance(documents)?;
            if self.bound.as_ref().and_then(|bound| bound.type_id).is_none() { return Err(Msg::new("app.selectAFigureFirst")); }
            (uid, self.selected_segment(documents).and_then(|(_, segment)| num(segment.get("segment_id"))))
        } else {
            selected_figure(documents).ok_or_else(|| Msg::new("app.selectAFigureFirst"))?
        };
        let document = documents.active().map(|document| document.id()).ok_or_else(|| Msg::new("app.selectAFigureFirst"))?;
        let copy = documents.figure_document(document, uid).map_err(|_| Msg::new("native.operationFailed"))?;
        self.cancel_drafts();
        self.pick = None;
        let test = super::rig_test::RigTest::open(copy, selected, building)?;
        outcome.fit = test.extent();
        self.test = Some(test);
        outcome.picture = super::Picture::Test;
        self.dirty();
        Ok(outcome)
    }

    /// The Test rig is open: the stage's presses are its.
    pub fn testing(&self) -> bool {
        self.test.is_some()
    }

    /// The open test's frame, for the stage.
    pub fn test_shown(&mut self) -> Option<Arc<styk_edit::ShownScene>> {
        self.test.as_mut().and_then(super::rig_test::RigTest::shown)
    }

    /// A press, move, release or cancel on the stage while the Test rig is open, in document units; `radius` is how far a
    /// press reaches, in document units.
    pub fn test_pointer(&mut self, phase: super::Phase, at: [f64; 2], radius: f64, stretch: bool) -> Result<Outcome, Msg> {
        let mut outcome = Outcome::default();
        let Some(test) = &mut self.test else { return Ok(outcome) };
        if test.pointer(phase, at, radius, stretch)? { outcome.picture = super::Picture::Test; }
        self.dirty();
        Ok(outcome)
    }

    /// A rig control changed (`rigControlChange`): the session command it stands for, on the selected part.
    pub(super) fn rig_change(&mut self, id: &str, change: Change, documents: &mut Documents, session: &mut answers::Session) -> Result<bool, Msg> {
        if !id.starts_with("rig-") || id == "rig-mode" { return Ok(false); }
        let (joint, segment) = self.selected_segment(documents).ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
        self.instance(documents)?;
        let value = match &change {
            Change::Number(value) if !value.is_finite() => return Err(Msg::new("errors.nativePropertyEdit.enterAFiniteNumberWithinTheNativeRange")),
            Change::Number(value) => *value,
            _ => f64::NAN,
        };
        let text = match &change { Change::Choice(text) => text.to_string(), _ => String::new() };
        let on = matches!(change, Change::Switch(true));
        let rig = segment.get("_stykRig").cloned().unwrap_or(Value::Null);
        let behaviour = |patch: Value| ("setRigBehavior", vec![patch]);
        let call: (&str, Vec<Value>) = if let Some(rest) = id.strip_prefix("rig-weighted-") {
            let mut weighted = rig.get("weighted").cloned().ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
            if rest == "depth-enabled" {
                let w = weighted.make_obj().ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
                if on {
                    let origin = w.get("origin").cloned().unwrap_or(Value::Num(0.0));
                    let anchors: Vec<Value> = w.get("anchors").and_then(Value::elements).map(|items| items.iter().map(|mut anchor| { if let Some(a) = anchor.make_obj() { a.set("weight", Value::Num(0.0)); } anchor }).collect()).unwrap_or_default();
                    w.set("depth", obj(&[("origin", origin), ("anchors", Value::array(anchors))]));
                } else {
                    w.set("depth", undefined());
                }
            } else {
                let (depth, key) = match rest.strip_prefix("depth-") { Some(key) => (true, key), None => (false, rest) };
                let all: Vec<f64> = self.segments(documents).iter().filter_map(|segment| num(segment.get("segment_id"))).collect();
                let own = num(segment.get("segment_id")).unwrap_or(0.0);
                let root = weighted.make_obj().ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
                let target = if depth { root.get_mut("depth").and_then(Value::make_obj).ok_or_else(|| Msg::new("app.selectAJointFirst"))? } else { root };
                edit_weighted(target, key, value, own, &all)?;
            }
            behaviour(obj(&[("weighted", weighted)]))
        } else if let Some(rest) = id.strip_prefix("rig-path-") {
            let mut path = rig.get("anglePath").cloned().ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
            let p = path.make_obj().ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
            if let Some(key) = rest.strip_prefix("key-") {
                let (i, j) = key.split_once('-').and_then(|(i, j)| Some((i.parse::<usize>().ok()?, j.parse::<usize>().ok()?))).filter(|(_, j)| (1..=3).contains(j)).ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
                let mut keys: Vec<Value> = p.get("keys").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
                let mut values = keys.get(i).and_then(Value::numbers).ok_or_else(|| Msg::new("app.selectAJointFirst"))?;
                if let Some(slot) = values.get_mut(j) { *slot = value; }
                keys[i] = Value::nums(&values);
                p.set("keys", Value::array(keys));
            } else {
                match rest {
                    "pitch" => p.set("pitch", if value != 0.0 && !value.is_nan() { Value::Num(value) } else { undefined() }),
                    "driver" => p.set("driver", Value::Num(value)),
                    "source" => p.set("source", Value::Num(value)),
                    _ => return Ok(false),
                }
            }
            behaviour(obj(&[("anglePath", path)]))
        } else {
            let lock = rig.get("angleLock").cloned().unwrap_or(Value::Null);
            let secondary = |key: &str, value: f64| {
                let mut second = lock.get("secondary").cloned().filter(Value::is_object).unwrap_or_else(|| Value::object(Obj::new()));
                if let Some(s) = second.make_obj() { s.set(key, Value::Num(value)); }
                obj(&[("angleLock", obj(&[("secondary", second)]))])
            };
            let stretch = |key: &str, value: Value| obj(&[("stretch", obj(&[(key, value)]))]);
            match id {
                "rig-position" => ("setConnectorPosition", vec![Value::Num(value / 100.0)]),
                "rig-stretch-enabled" => ("enableSmartStretch", vec![Value::Bool(on)]),
                "rig-rest" => behaviour(stretch("restLength", Value::Num(value))),
                "rig-min" => behaviour(stretch("min", Value::Num(value / 100.0))),
                "rig-max" => behaviour(stretch("max", Value::Num(value / 100.0))),
                "rig-width" => behaviour(stretch("width", Value::str(&text))),
                "rig-auto-branch" => ("enableSmartStretch", vec![Value::Bool(true)]),
                "rig-source" => {
                    let object = documents.active().and_then(|document| document.frame_records_ready()).and_then(|frame| self.bound_uid().and_then(|uid| super::object_of(&frame, uid)));
                    let len_flag = object.as_ref().is_some_and(|object| object.get("len_flag").is_some_and(Value::truthy));
                    let position = if len_flag { object.as_ref().and_then(|object| object.get("lengths")).and_then(|lengths| lengths.item(joint)).and_then(|v| v.as_f64()) } else { num(segment.get("length")) }.unwrap_or(f64::NAN);
                    let rest = rig.path(&["stretch", "restPosition"]).filter(|v| !v.is_null()).cloned().unwrap_or_else(|| Value::Num(if position.is_nan() { 0.0001 } else { position.max(0.0001) }));
                    behaviour(obj(&[("stretch", obj(&[("source", Value::str(&text)), ("restPosition", rest)]))]))
                }
                "rig-rest-position" => behaviour(stretch("restPosition", Value::Num(value / 100.0))),
                "rig-response" => behaviour(obj(&[("response", obj(&[("mode", Value::str(&text))]))])),
                "rig-multiplier" => behaviour(obj(&[("response", obj(&[("multiplier", Value::Num(value))]))])),
                "rig-reset-impulse" => behaviour(obj(&[("response", obj(&[("reset", Value::Bool(on))]))])),
                "rig-angle-lock" => ("setAngleLock", vec![Value::str(&text)]),
                "rig-lock-angle" => behaviour(obj(&[("angleLock", obj(&[("angle", Value::Num(value * std::f64::consts::PI / 180.0))]))])),
                "rig-lock-multiplier" => behaviour(obj(&[("angleLock", obj(&[("multiplier", Value::Num(value))]))])),
                "rig-lock-space" => behaviour(obj(&[("angleLock", obj(&[("space", Value::str(&text))]))])),
                "rig-lock-secondary" => ("setSecondaryAngleReference", vec![Value::Num(value)]),
                "rig-lock-secondary-multiplier" => behaviour(secondary("multiplier", value)),
                "rig-lock-secondary-rest" => behaviour(secondary("restAngle", value * std::f64::consts::PI / 180.0)),
                "rig-orientation" => behaviour(obj(&[("orientation", Value::str(&text))])),
                "rig-follow-driver" => ("bindStretchParts", vec![Value::Num(value)]),
                "rig-follow-mode" => behaviour(obj(&[("follow", obj(&[("mode", Value::str(&text))]))])),
                "rig-follow-rigid" => behaviour(obj(&[("response", obj(&[("mode", Value::str(if on { "rigid" } else { "stretch" }))]))])),
                "rig-influence" => behaviour(obj(&[("follow", obj(&[("influence", Value::Num(value))]))])),
                other => match other.strip_prefix("rig-anchor-") {
                    Some(key) => behaviour(obj(&[("connector", obj(&[(key, Value::Num(value))]))])),
                    None => return Ok(false),
                },
            }
        };
        self.call(documents, call.0, &call.1, session)?;
        self.dirty();
        Ok(true)
    }
}

/// The selected figure (a plain one, not a movieclip) and the segment id of its selected joint, from the frame on show.
fn selected_figure(documents: &Documents) -> Option<(u32, Option<f64>)> {
    let document = documents.active()?;
    let selection = document.view().ok()?.selection.clone();
    let uid = selection.uid?;
    let frame = document.frame_records().ok()?;
    let object = super::object_of(&frame, uid)?;
    let figure = super::definition(document.records().ok()?, num(object.get("figure_type_id"))? as u32)?;
    if figure.get("movieclip").is_some_and(Value::truthy) { return None; }
    let joint = usize::try_from(selection.joint).ok();
    let segment = joint.and_then(|joint| figure.get("segments")?.item(joint)).and_then(|segment| num(segment.get("segment_id")));
    Some((uid, segment))
}

/// A weighted joint's origin, anchor count, anchor joint or weight set to `value` (`rigControlChange`'s `rig-weighted-…`).
fn edit_weighted(w: &mut Obj, key: &str, value: f64, own: f64, all: &[f64]) -> Result<(), Msg> {
    let mut anchors: Vec<Value> = w.get("anchors").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default();
    if let Some((field, index)) = key.split_once('-').filter(|(field, _)| matches!(*field, "joint" | "weight")).and_then(|(field, index)| Some((field, index.parse::<usize>().ok()?))) {
        let anchor = anchors.get_mut(index).and_then(Value::make_obj).ok_or_else(|| Msg::new("errors.rigControls.addAnotherAnchorJointFirst"))?;
        anchor.set(field, Value::Num(value));
    } else if key == "origin" {
        w.set("origin", Value::Num(value));
        return Ok(());
    } else if key == "count" {
        if value.fract() != 0.0 || !(1.0..=16.0).contains(&value) { return Err(Msg::new("errors.rigControls.choose116Anchors")); }
        let origin = num(w.get("origin")).unwrap_or(0.0);
        let mut used = vec![origin, own];
        used.extend(anchors.iter().filter_map(|anchor| num(anchor.get("joint"))));
        let mut available = std::iter::once(0.0).chain(all.iter().copied()).filter(|id| !used.contains(id));
        while anchors.len() < value as usize {
            let joint = available.next().ok_or_else(|| Msg::new("errors.rigControls.addAnotherAnchorJointFirst"))?;
            anchors.push(obj(&[("joint", Value::Num(joint)), ("weight", Value::Num(0.0))]));
        }
        anchors.truncate(value as usize);
    } else {
        return Err(Msg::new("app.selectAJointFirst"));
    }
    w.set("anchors", Value::array(anchors));
    Ok(())
}
