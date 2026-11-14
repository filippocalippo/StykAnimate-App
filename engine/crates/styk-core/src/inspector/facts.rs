//! What the Inspector reads of a document: the session's frame on show (`editor.selectionFrame`: live gestures and
//! previews included), its typed figures and its records, projected into plain values. Nothing here is kept: the view
//! model holds what it displays, never a borrowed engine object.

use std::sync::Arc;

use styk_doc::Value;
use styk_eval::doc::Figure;

use crate::documents::Document;
use crate::engine::Selection;

/// The session's reads while it is busy (an asynchronous open, a save in progress) are empty, never an error the
/// panel has to thread through: a busy active document keeps the panel's previous model ([`super::Panel::refresh`]).
static NO_SELECTION: Selection = Selection { uid: None, uids: Vec::new(), joint: -1 };
static NO_RECORDS: Value = Value::Null;

pub(crate) fn selection(document: &Document) -> &Selection {
    document.selection().unwrap_or(&NO_SELECTION)
}

/// The figures facts are made for: the selection, or the one figure a selected joint belongs to.
pub(crate) fn subjects(document: &Document) -> &[u32] {
    let selection = selection(document);
    if selection.uids.is_empty() { selection.uid.as_slice() } else { &selection.uids }
}

pub(crate) fn records(document: &Document) -> &Value {
    document.records().unwrap_or(&NO_RECORDS)
}

pub(crate) fn tick(document: &Document) -> f64 {
    document.view().map_or(0.0, |view| view.tick)
}

pub(crate) fn frame_index(document: &Document) -> usize {
    document.view().map_or(0, |view| view.frame_index)
}

pub(crate) fn num(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

pub(crate) fn item_f64(value: Option<&Value>, index: usize) -> Option<f64> {
    value.and_then(|items| items.item(index)).and_then(|item| item.as_f64())
}

/// `value * 180 / Math.PI`, as today's `degrees`.
pub(crate) fn degrees(radians: f64) -> f64 {
    radians * 180.0 / std::f64::consts::PI
}

/// A joint's pose as its Properties show it: its Angle and Bend in degrees and its Length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointValues {
    pub angle: f64,
    pub length: f64,
    pub bend: f64,
}

/// Joint `joint` (segment `segment`) of a figure's pose `object`: the pose's own length and bend where its flags say it
/// keeps them, else the figure's.
pub(crate) fn joint_values(object: &Value, segment: &styk_eval::doc::Segment, joint: usize) -> JointValues {
    let len_flag = num(object.get("len_flag")).unwrap_or(0.0) != 0.0;
    let bend_flag = num(object.get("bend_flag")).unwrap_or(0.0) != 0.0;
    JointValues {
        angle: degrees(item_f64(object.get("angles"), joint).unwrap_or(segment.angle)),
        length: if len_flag { item_f64(object.get("lengths"), joint).unwrap_or(segment.length) } else { segment.length },
        bend: degrees(if bend_flag { item_f64(object.get("bends"), joint).unwrap_or(0.0) } else { segment.bend }),
    }
}

/// The selected joint's values in the frame on show (the session's, live gestures included), or `None` without one.
pub(crate) fn joint_of_selection(document: &Document) -> Option<JointValues> {
    let joint = usize::try_from(selection(document).joint).ok()?;
    let (figure, object) = figure_of_selection(document)?;
    Some(joint_values(&object, figure.segments.get(joint)?, joint))
}

/// How many times this thread scanned a frame's whole object list (what tests count to show an interface-thread read does not).
#[cfg(any(test, feature = "testing"))]
thread_local! { pub(crate) static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// The objects of the frame on show.
/// How many times the panel walked a frame's objects on this thread (a regression count: an unchanged refresh walks
/// nothing).
pub fn walks() -> u64 {
    WALKS.with(std::cell::Cell::get)
}

thread_local! {
    static WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

pub(crate) fn frame_objects(frame: &Value) -> Vec<Value> {
    WALKS.with(|walks| walks.set(walks.get() + 1));
    #[cfg(any(test, feature = "testing"))]
    SCANS.with(|scans| scans.set(scans.get() + 1));
    frame.get("objects").and_then(Value::elements).map(|items| items.iter().collect()).unwrap_or_default()
}

pub(super) fn uid_of(object: &Value) -> Option<u32> {
    object.get("unique_id").and_then(Value::as_f64).and_then(|uid| (uid >= 0.0 && uid.fract() == 0.0 && uid <= f64::from(u32::MAX)).then_some(uid as u32))
}

/// `editor.object`: the selected figure's pose in the frame on show, else the last selected one there.
pub(crate) fn selected_object(document: &Document, frame: &Value) -> Option<Value> {
    let selection = self::selection(document);
    let objects = frame_objects(frame);
    let by_uid = |uid: u32| objects.iter().find(|object| uid_of(object) == Some(uid)).cloned();
    selection.uid.and_then(by_uid).or_else(|| selection.uids.iter().rev().find_map(|uid| by_uid(*uid)))
}

/// `editor.selectedObjects`: every selected figure's pose in the frame on show, in frame order.
pub(crate) fn selected_objects(document: &Document, frame: &Value) -> Vec<Value> {
    let selection = self::selection(document);
    frame_objects(frame).into_iter().filter(|object| uid_of(object).is_some_and(|uid| selection.uids.contains(&uid))).collect()
}

/// The typed figure of a pose record, from the views the session holds (the model is built only once they are ready:
/// never a conversion on the interface thread).
pub(crate) fn figure_of(document: &Document, object: &Value) -> Option<Arc<Figure>> {
    let id = object.get("figure_type_id").and_then(Value::as_f64)? as u32;
    document.figure_ready(id)
}

/// The selected figure's definition and pose, for a gesture: it runs inside a dispatch, where the session's calls
/// evaluate anyway, so these reads may too.
pub(crate) fn figure_of_selection(document: &Document) -> Option<(Arc<Figure>, Value)> {
    let frame = document.frame_records().ok()?;
    let object = selected_object(document, &frame)?;
    let id = object.get("figure_type_id").and_then(Value::as_f64)? as u32;
    let figure = document.with_document(|typed| typed.figure(id).cloned()).ok().flatten()?;
    Some((figure, object))
}

/// The Angle row: the pose's rotation relative to the figure's first segment, in degrees.
pub(crate) fn rotation(figure: &Figure, object: &Value) -> f64 {
    let first = item_f64(object.get("angles"), 0).unwrap_or(0.0);
    degrees(first - figure.segments.first().map_or(0.0, |segment| segment.angle))
}

pub(crate) fn rotation_of_selection(document: &Document) -> Option<f64> {
    figure_of_selection(document).map(|(figure, object)| rotation(&figure, &object))
}

/// A figure's kind as the Inspector names it (`figureDescriptor`'s `kind`): all text, all images, or a figure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FigureKind {
    Figure,
    Text,
    Image,
}

pub(crate) fn figure_kind(figure: &Figure) -> FigureKind {
    use styk_eval::doc::Prim;
    if !figure.segments.is_empty() && figure.segments.iter().all(|segment| segment.prim == Prim::Text) {
        FigureKind::Text
    } else if !figure.segments.is_empty() && figure.segments.iter().all(|segment| segment.prim == Prim::Image) {
        FigureKind::Image
    } else {
        FigureKind::Figure
    }
}

/// A layer of `_styk.layers`, front first as the Layer select lists them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayerFact {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub locked: bool,
}

/// `editor.layers.filter(kind === 'layer').reverse()`: the figure layers, the front one first.
pub(crate) fn layers(records: &Value) -> Vec<LayerFact> {
    let Some(layers) = records.path(&["_styk", "layers"]) else {
        return vec![LayerFact { id: "layer-1".into(), name: "Layer 1".into(), locked: false }];
    };
    let by_id = layers.get("byId");
    let order: Vec<Arc<str>> = layers.get("order").and_then(Value::elements).map(|items| items.iter().filter_map(|id| id.as_str().map(Arc::from)).collect()).unwrap_or_default();
    order
        .into_iter()
        .rev()
        .map(|id| {
            let record = by_id.and_then(|by_id| by_id.get(&id));
            let name = record.and_then(|record| record.get("name")).and_then(Value::as_str).map(Arc::from).unwrap_or_else(|| id.clone());
            let locked = record.and_then(|record| record.get("locked")).is_some_and(Value::truthy);
            LayerFact { id, name, locked }
        })
        .collect()
}

/// `editor.layerForUid(uid)`: the layer a figure is assigned to, else the default layer.
pub(crate) fn layer_of(records: &Value, uid: u32) -> Arc<str> {
    let layers = records.path(&["_styk", "layers"]);
    let assigned = layers.and_then(|layers| layers.get("assignments")).and_then(|assignments| assignments.get(&uid.to_string())).and_then(Value::as_str);
    let default = layers.and_then(|layers| layers.get("defaultLayerId")).and_then(Value::as_str).unwrap_or("layer-1");
    Arc::from(assigned.unwrap_or(default))
}

/// `editor.activeLayerId`.
pub(crate) fn active_layer(records: &Value) -> Arc<str> {
    let layers = records.path(&["_styk", "layers"]);
    let id = layers.and_then(|layers| layers.get("activeId")).or_else(|| layers.and_then(|layers| layers.get("defaultLayerId"))).and_then(Value::as_str);
    Arc::from(id.unwrap_or("layer-1"))
}

/// The camera of the frame on show (`cameraValues`): x, y, scale, angle in radians.
pub(crate) fn camera(frame: &Value) -> [f64; 4] {
    let camera = frame.get("camera").filter(|camera| camera.is_object() && !camera.get("is_default").is_some_and(Value::truthy));
    let field = |name: &str| camera.and_then(|camera| camera.get(name)).and_then(Value::as_f64);
    [field("x").unwrap_or(0.0), field("y").unwrap_or(0.0), field("scale").unwrap_or(1.0), field("angle_rad").unwrap_or(0.0)]
}

/// `#rrggbb` of three bytes, as the Inspector's `hex`.
pub(crate) fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

pub(crate) fn same_optional(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) { (Some(a), Some(b)) => a.same_node(b), (None, None) => true, _ => false }
}

/// A joint's paint does not depend on its width or stacking order. Inspect only that
/// handle's paint operands; a figure/palette still requires the whole style identity.
pub(super) fn same_appearance(previous: &Value, current: &Value, handle: Option<u32>) -> bool {
    if !same_optional(previous.path(&["_styk", "colorMode"]), current.path(&["_styk", "colorMode"]))
        || !same_optional(previous.path(&["_stykStyle", "colorMode"]), current.path(&["_stykStyle", "colorMode"]))
        || !same_optional(previous.get("color_override_raw"), current.get("color_override_raw")) { return false; }
    if same_optional(previous.get("_stykStyle"), current.get("_stykStyle")) { return true; }
    let Some(handle) = handle else { return false; };
    let handle = handle.to_string();
    let before = previous.path(&["_stykStyle", "segments", &handle]);
    let after = current.path(&["_stykStyle", "segments", &handle]);
    ["paint", "color", "opacity", "gradientColor", "gradientOpacity"].iter()
        .all(|key| same_optional(before.and_then(|value| value.get(key)), after.and_then(|value| value.get(key))))
}
