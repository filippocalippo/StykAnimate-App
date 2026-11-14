//! A figure's own commands on the stage (`docs/native/stage.md`, "Figures"): Join and Unjoin with the attach pick, Detach,
//! Combine, Disconnect segment, the segment values and Locate previous and next. One route (`routes.rs`, `Owner::Figures`)
//! and the facts a front end shows for them. Today's handlers are `toggleFigureJoin`, `disconnectSegment`,
//! `combine-figures`, `showSegmentValues` and `locateHovered` in `src/app.mjs`.

use crate::app::Core;
use crate::commands::{CommandId, Effect, Notice, Severity};
use crate::documents::Document;
use crate::i18n::Msg;
use styk_doc::Value;

/// The route of `Owner::Figures`.
pub(crate) fn route(core: &mut Core, id: CommandId) -> Option<Vec<Effect>> {
    Some(match id {
        CommandId::JoinFigure | CommandId::AttachFigure => join(core, false),
        CommandId::DetachFigure => join(core, true),
        CommandId::CombineFigures => combine(core),
        CommandId::DisconnectSegment => disconnect(core),
        CommandId::SegmentValues => segment_values(core),
        CommandId::LocatePrevious => locate(core, -1.0),
        CommandId::LocateNext => locate(core, 1.0),
        _ => return None,
    })
}

/// What a front end sends for the segment values' sheet (today's Exact values dialog, `I`).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Apply these values to the selected segment (any of them), one history entry. `relative`: the angle is measured from
    /// the parent segment's.
    SetSegmentValues { angle: Option<f64>, bend: Option<f64>, length: Option<f64>, relative: bool },
    /// Copy the selected segment's values (as `Angle:Bend:Length`, the session's segment-values clipboard).
    CopySegmentValues,
    /// Paste values onto the selected segment: from the clipboard, or from this text (`Angle:Bend:Length`).
    PasteSegmentValues(Option<String>),
}

/// The selected segment's values, for the sheet (angle and bend in degrees, length unscaled).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentValues {
    pub angle: f64,
    pub bend: f64,
    pub length: f64,
}

/// What Join does for the selection now: join the selected figure to another (by picking a joint of it), or unjoin it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JoinAction {
    pub uid: u32,
    pub unjoin: bool,
}

fn warn(message: Msg) -> Effect { Effect::Notice(Notice { message, severity: Severity::Warning }) }
fn info(message: Msg) -> Effect { Effect::Notice(Notice { message, severity: Severity::Info }) }

/// The figures of the frame on show (today's `selectionFrame.objects`): read for a command, never on a pointer's move.
fn objects(document: &Document) -> Vec<Value> {
    document.frame_records_ready().or_else(|| document.frame_records().ok()).and_then(|frame| frame.get("objects").and_then(Value::as_arr).map(<[Value]>::to_vec)).unwrap_or_default()
}
fn uid_of(object: &Value) -> Option<u32> { object.get("unique_id").and_then(Value::as_f64).map(|uid| uid as u32) }
/// The slot a joined figure hangs from.
fn parent_slot(object: &Value) -> Option<usize> {
    object.get("join").filter(|join| join.truthy()).and_then(|join| join.get("target_object_slot")).and_then(Value::as_f64).map(|slot| slot as usize)
}

/// Whether a figure's layer is hidden, and whether it is locked (the stage's pick skips both).
pub(crate) fn hidden_or_locked(document: &Document, uid: u32) -> (bool, bool) {
    let records = document.records().ok();
    document.with_document(|doc| {
        let Some(layers) = &doc.layers else { return (false, false) };
        let layer = layers.layer_of(uid);
        let hidden = layers.hidden.iter().any(|id| id == layer);
        let locked = records.and_then(|records| records.path(&["_styk", "layers", "byId", layer, "locked"])).is_some_and(|value| matches!(value, Value::Bool(true)));
        (hidden, locked)
    }).unwrap_or((false, false))
}

/// Today's `selectedFigureJoinAction`: one figure selected, visible and unlocked, outside Build.
pub fn join_action(core: &Core) -> Option<JoinAction> {
    if core.builder.active() { return None; }
    let document = core.documents.active()?;
    let view = document.view().ok()?;
    let uid = view.selection.uid.filter(|_| view.selection.uids.len() == 1)?;
    if hidden_or_locked(document, uid) != (false, false) { return None; }
    let objects = objects(document);
    let object = objects.iter().find(|object| uid_of(object) == Some(uid))?;
    Some(JoinAction { uid, unjoin: parent_slot(object).is_some() })
}

/// Today's `joinTargetUids`: every figure of the frame but the source and what hangs below it (joining to them would make a
/// loop), less the hidden and the locked ones.
fn join_targets(document: &Document, objects: &[Value], source: u32) -> Vec<u32> {
    let Some(source) = objects.iter().position(|object| uid_of(object) == Some(source)) else { return Vec::new() };
    let mut excluded = vec![false; objects.len()];
    excluded[source] = true;
    let mut queue = vec![source];
    while let Some(slot) = queue.pop() {
        for (child, object) in objects.iter().enumerate() {
            if parent_slot(object) == Some(slot) && !excluded[child] { excluded[child] = true; queue.push(child); }
        }
    }
    objects.iter().enumerate().filter(|(slot, _)| !excluded[*slot]).filter_map(|(_, object)| uid_of(object))
        .filter(|uid| hidden_or_locked(document, *uid) == (false, false)).collect()
}


/// Whether a figure has another to join to (Join is enabled then; without one it would say so and do nothing).
pub fn has_join_targets(core: &Core, uid: u32) -> bool {
    core.documents.active().is_some_and(|document| !join_targets(document, &objects(document), uid).is_empty())
}
/// The chosen frames of Edit together, or `null` (the playhead's frame).
fn range(core: &Core) -> Value {
    core.documents.active().and_then(|document| crate::range::Range::of(&core.view, document)).map_or(Value::Null, |range| range.value())
}

fn options(fields: &[(&str, Value)]) -> Value {
    let mut object = styk_doc::Obj::new();
    for (key, value) in fields { object.set(key, value.clone()); }
    Value::object(object)
}

fn call(core: &mut Core, method: &str, args: &[Value]) -> Result<Value, Msg> {
    let Some(document) = core.documents.active().map(|document| document.id()) else { return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")) };
    crate::answers::call(&mut core.documents, document, method, args, &mut core.session)
}

/// Join (J): unjoin a joined figure at once; otherwise the attach pick begins, and the next press on a joint of another
/// figure joins the selected one to it. Pressed again while picking, it cancels the pick. `detach_only`: Detach figure,
/// which only unjoins.
fn join(core: &mut Core, detach_only: bool) -> Vec<Effect> {
    if core.tools.as_ref().is_some_and(|tools| tools.attaching().is_some()) {
        if let Some(tools) = &mut core.tools { tools.end_attach(); }
        return vec![Effect::RequestFrame];
    }
    let Some(action) = join_action(core) else { return Vec::new() };
    let range = range(core);
    if action.unjoin {
        let options = options(&[("uids", Value::array(vec![Value::Num(f64::from(action.uid))])), ("atPlayhead", Value::Bool(range.is_null()))]);
        return match call(core, "detachFiguresInFrames", &[range, options]) {
            Ok(_) => vec![info(Msg::new("app.figureUnjoined")), Effect::RequestFrame],
            Err(message) => vec![warn(message)],
        };
    }
    if detach_only { return Vec::new(); }
    let Some(document) = core.documents.active() else { return Vec::new() };
    let objects = objects(document);
    let targets = join_targets(document, &objects, action.uid);
    if targets.is_empty() { return vec![warn(Msg::new("app.addOrUnlockAnotherFigureToJoinTo"))]; }
    let attach = crate::tools::Attach { document: document.id(), revision: document.revision(), uid: action.uid, targets, range };
    if let Some(tools) = &mut core.tools { tools.begin_attach(attach); }
    vec![Effect::RequestFrame]
}

/// Combine: the selection's one connected group becomes one figure (`combineJoinedFigure` on its root).
fn combine(core: &mut Core) -> Vec<Effect> {
    let Some(document) = core.documents.active() else { return Vec::new() };
    let Ok(view) = document.view() else { return Vec::new() };
    let objects = objects(document);
    let mut roots: Vec<u32> = Vec::new();
    for uid in &view.selection.uids {
        let Some(mut slot) = objects.iter().position(|object| uid_of(object) == Some(*uid)) else { continue };
        // Up the joins to the figure everything hangs from (bounded by the frame's figures: a loop cannot hold it).
        for _ in 0..objects.len() {
            match parent_slot(&objects[slot]) { Some(parent) if parent < objects.len() => slot = parent, _ => break }
        }
        if let Some(root) = uid_of(&objects[slot]) && !roots.contains(&root) { roots.push(root); }
    }
    if roots.len() != 1 { return vec![warn(Msg::new("errors.app.selectFiguresInOneConnectedGroup"))]; }
    match call(core, "combineJoinedFigure", &[Value::Num(f64::from(roots[0]))]) {
        Ok(_) => vec![Effect::RequestFrame],
        Err(message) => vec![warn(message)],
    }
}

/// Whether Disconnect segment applies: a joint of a visible, unlocked figure is selected, outside Build.
pub fn can_disconnect(core: &Core) -> bool {
    !core.builder.active() && core.documents.active().is_some_and(|document| document.view().is_ok_and(|view| {
        view.selection.joint >= 0 && view.selection.uid.is_some_and(|uid| hidden_or_locked(document, uid) == (false, false))
    }))
}

/// Disconnect segment: the selected segment and what hangs from it become a figure of their own, in every frame.
fn disconnect(core: &mut Core) -> Vec<Effect> {
    if core.builder.active() { return Vec::new(); }
    let Some(document) = core.documents.active() else { return Vec::new() };
    let Some(uid) = document.view().ok().and_then(|view| view.selection.uid) else { return Vec::new() };
    match hidden_or_locked(document, uid) {
        (true, _) => return Vec::new(),
        (_, true) => return vec![warn(Msg::new("errors.editorDisconnect.unlockTheFigureBeforeDisconnectingASegment"))],
        _ => {}
    }
    match call(core, "disconnectSegment", &[]) {
        Ok(_) => vec![info(Msg::new("app.segmentDisconnected")), Effect::RequestFrame],
        Err(message) => vec![warn(message)],
    }
}

/// Exact values (I): the front end shows its sheet ([`Core::segment_values`] fills it, [`Event`] applies it).
fn segment_values(core: &mut Core) -> Vec<Effect> {
    let joint = core.documents.active().and_then(|document| document.view().ok().map(|view| view.selection.joint >= 0)).unwrap_or(false);
    if !joint { return vec![warn(Msg::new("overlays.requires.joint"))]; }
    vec![Effect::ShellCommand(CommandId::SegmentValues)]
}

/// Locate in the previous or next frame (L, Shift+L): the selected joint goes where it is in the neighbouring key.
fn locate(core: &mut Core, direction: f64) -> Vec<Effect> {
    let Some(document) = core.documents.active() else { return Vec::new() };
    let Some((uid, joint)) = document.view().ok().and_then(|view| view.selection.uid.map(|uid| (uid, view.selection.joint))) else { return Vec::new() };
    if hidden_or_locked(document, uid) != (false, false) { return Vec::new(); }
    let edit = core.tools.as_ref().is_some_and(|tools| tools.hold(crate::tools::Hold::HandleEdit));
    let options = options(&[("uid", Value::Num(f64::from(uid))), ("jointIndex", Value::Num(joint as f64)), ("editMode", Value::Bool(edit))]);
    match call(core, "locateHandle", &[Value::Num(direction), options]) {
        Ok(_) => vec![Effect::RequestFrame],
        Err(message) => vec![warn(message)],
    }
}

/// The segment values' sheet's events.
pub(crate) fn event(core: &mut Core, event: Event) -> Vec<Effect> {
    let result = match event {
        Event::SetSegmentValues { angle, bend, length, relative } => {
            let values: Vec<(&str, Value)> = [("angle", angle), ("bend", bend), ("length", length)].into_iter()
                .filter_map(|(key, value)| value.map(|value| (key, Value::Num(value)))).collect();
            call(core, "setSegmentValues", &[options(&values), options(&[("relative", Value::Bool(relative))])])
        }
        Event::CopySegmentValues => call(core, "copySegmentValues", &[Value::Null]),
        // Without text the session pastes what it copied (an argument of `null` would be pasted as text).
        Event::PasteSegmentValues(text) => match text { Some(text) => call(core, "pasteSegmentValues", &[Value::str(&text)]), None => call(core, "pasteSegmentValues", &[]) },
    };
    match result { Ok(_) => vec![Effect::RequestFrame], Err(message) => vec![warn(message)] }
}

impl Core {
    /// The selected segment's values for the segment values' sheet (`relative`: the angle from the parent segment's);
    /// `None` without a selected joint.
    pub fn segment_values(&mut self, relative: bool) -> Option<SegmentValues> {
        let value = call(self, "segmentValues", &[options(&[("relative", Value::Bool(relative))])]).ok()?;
        let number = |key: &str| value.get(key).and_then(Value::as_f64);
        Some(SegmentValues { angle: number("angle")?, bend: number("bend")?, length: number("length")? })
    }

    /// The figure being joined while the attach pick is on: the next press on a joint of another figure joins it there
    /// (the front end shows today's "Click the joint … to join to"; Escape or Join again cancels).
    pub fn attaching(&self) -> Option<u32> { self.tools.as_ref().and_then(crate::tools::Tools::attaching) }
}
