//! One descriptor per context: a port of `inspectorDescriptor` (`src/inspector-view.mjs`) for the scene, the camera,
//! a keyframe or a sheet frame, a layer, one figure (a figure, a text or an image), several figures and a joint; the
//! movieclip, spatial-rig, fill and Draw contexts keep their target and reserve their sections' place for the chunks
//! that build them.

use std::sync::Arc;

use styk_doc::Value;
use styk_eval::doc::{Figure, PaintKind, Prim, Segment};

use super::facts::{self, FigureKind, degrees, item_f64, num};
use super::memory::SectionMemory;
use super::model::*;
use super::paint::{PaintSpec as Paint2, PaintType, Stop};
use super::property::PropertyKey;
use super::{CameraTab, ConnectorPart, PanelState};
use crate::commands::CommandId;
use crate::documents::Document;
use crate::i18n::{Label, Msg};
use crate::view_state::{InspectorContext, InspectorTab, ViewState};

/// What a context is built from besides the document.
pub(crate) struct Inputs<'a> {
    pub view: &'a ViewState,
    pub memory: &'a SectionMemory,
    pub panel: &'a PanelState,
    /// Facts made on the worker (the selection's bounds), as last ready.
    pub shown: &'a super::Shown,
    /// Whether the session holds a copied camera pose.
    pub can_paste: bool,
    /// Build is open: a part shows its Rig sections (`rigSections`).
    pub building: bool,
}

/// A selected figure as the facts lane's evaluation drew it for exactly this state, its style overlay resolved there
/// (`resolveInstanceFigure`); the definition until those facts land (the panel's controls are pending meanwhile).
fn instance_figure(document: &Document, object: &Value, shown: &super::Shown) -> Option<Arc<Figure>> {
    let definition = facts::figure_of(document, object)?;
    let resolved = facts::uid_of(object).and_then(|uid| shown.figures.get(&uid)).filter(|figure| {
        let base = figure.base.as_ref().unwrap_or(figure);
        Arc::ptr_eq(base, &definition) && (!shown.awaiting || shown.subject.as_ref().is_some_and(|subject| {
            let handle = usize::try_from(facts::selection(document).joint).ok().and_then(|index| definition.segments.get(index)).map(|segment| segment.id);
            facts::same_appearance(&subject.object, object, handle)
        }))
    });
    resolved.cloned().or(Some(definition))
}

const STEP_DOWN: &str = "step-down";
const STEP_UP: &str = "step-up";

fn msg(key: &'static str) -> Msg {
    Msg::new(key)
}

/// `restDisplayPrecision`: at rest one decimal with a unit, two without, none for integers.
fn rest_precision(precision: u32, unit: &str) -> u32 {
    match (precision, unit.is_empty()) {
        (0, _) => 0,
        (_, false) => 1,
        (_, true) => 2,
    }
}

/// A number row (`number(label, key, value, unit, extra)` of `contextDescriptor`).
fn number(key: PropertyKey, label: impl Into<Label>, value: f64, unit: &'static str) -> NumberRow {
    let precision = key.precision();
    NumberRow {
        key,
        label: label.into(),
        description: None,
        unit,
        value,
        precision,
        display_precision: rest_precision(precision, unit),
        min: f64::NEG_INFINITY,
        max: f64::INFINITY,
        mixed: false,
        disabled: false,
        pending: false,
        span: false,
    }
}

impl NumberRow {
    fn range(mut self, min: f64, max: f64) -> NumberRow {
        self.min = min;
        self.max = max;
        self
    }
    fn described(mut self, description: Msg) -> NumberRow {
        self.description = Some(description);
        self
    }
    fn pending(mut self, pending: bool) -> NumberRow {
        self.pending = pending;
        self
    }
}

/// A label today's descriptor writes as text, not a key ("X", "Y", "W", "H").
fn plain(text: &'static str) -> Label {
    Label::plain(text)
}

fn button(command: CommandId, icon: Option<&'static str>, label: &'static str) -> Button {
    Button { action: Action::Command(command), icon, label: msg(label), text: false, outline: false, tip: None, disabled: false, pressed: None }
}

impl Button {
    fn text(mut self) -> Button {
        self.text = true;
        self
    }
    fn outline(mut self) -> Button {
        self.outline = true;
        self.text = true;
        self
    }
    fn tip(mut self, tip: &'static str) -> Button {
        self.tip = Some(msg(tip));
        self
    }
    fn disabled(mut self, disabled: bool) -> Button {
        self.disabled = disabled;
        self
    }
}

/// The badge of a section by its id (`SECTION_GLYPHS`).
fn badge(id: &str) -> Option<(&'static str, Tint)> {
    Some(match id {
        "transform" => ("arrows-move", Tint::Select),
        "placement" => ("origin", Tint::Select),
        "joint" => ("joints", Tint::Select),
        "align" => ("align-horizontal-center", Tint::Select),
        "selection" => ("cursor", Tint::Select),
        "framing" => ("fit", Tint::Camera),
        "canvas" => ("frame", Tint::Select),
        "figure" => ("person", Tint::Select),
        "appearance" => ("palette", Tint::Draw),
        "colours" | "second-colour" => ("droplet", Tint::Draw),
        "style" => ("brush", Tint::Draw),
        "fill" => ("paint-bucket", Tint::Draw),
        "text" => ("text", Tint::Draw),
        "background" => ("image", Tint::Draw),
        "drawing" => ("brush", Tint::Draw),
        "timing" | "range" => ("clock", Tint::Time),
        "playback" => ("play", Tint::Time),
        "motion" => ("route", Tint::Time),
        "exposure" => ("layers", Tint::Time),
        "arrange" | "layer" | "drawing-sets" | "parallax" => ("layers", Tint::Library),
        "connection" | "connector" => ("link", Tint::Library),
        "ik" => ("pin", Tint::Library),
        "slider" => ("sliders", Tint::Library),
        "preview" => ("camera", Tint::Camera),
        _ => return None,
    })
}

/// A section, open unless titled; titled ones resolve against the memory in [`finish`].
fn section(id: &'static str, title: Option<Msg>, rows: Vec<Row>) -> Section {
    Section { id, title: title.map(Label::Msg), badge: badge(id), place: Place::Core, open: true, auto: false, actions: Vec::new(), switch: None, rows }
}

impl Section {
    fn titled(mut self, auto: bool) -> Section {
        self.place = Place::Titled;
        self.auto = auto;
        self
    }
    fn actions(mut self, actions: Vec<Button>) -> Section {
        self.actions = actions;
        self
    }
}

fn grid(rows: Vec<Row>) -> Row {
    Row::Grid { ratio: Ratio::Even, rows }
}

/// `propertyState(key)`: the value of a property channel at the playhead as the session reads it
/// (`animationValue(target, property)`), times the display factor; `None` where the channel has no value.
fn channel(document: &Document, target: &[(&str, Value)], property: &str, factor: f64) -> Option<f64> {
    let mut object = styk_doc::Obj::new();
    for (key, value) in target {
        object.set(key, value.clone());
    }
    // Read ready: the model is built only when the frame on show and the views are.
    match document.animation_value_ready(&Value::object(object), property) {
        Some(Ok(Some(Value::Num(value)))) if value.is_finite() => Some(value * factor),
        _ => None,
    }
}

fn figure_target(uid: u32) -> [(&'static str, Value); 2] {
    [("kind", Value::str("figure")), ("uid", Value::Num(f64::from(uid)))]
}

fn pct_of_transparency(raw: f64) -> f64 {
    (1.0 - raw / 255.0) * 100.0
}

/// The context `auto` resolves to (`contextDescriptor`): the Animation tab shows timing, a selection its figure.
fn resolve(view: &ViewState, has_object: bool) -> InspectorContext {
    match view.context() {
        InspectorContext::Auto if view.tab() == InspectorTab::Animation => InspectorContext::Frame,
        InspectorContext::Auto if has_object => InspectorContext::Figure,
        InspectorContext::Auto => InspectorContext::Scene,
        other => other,
    }
}

/// The Inspector for `document` in this view state.
/// `frame` is the frame on show, read ready ([`Document::frame_records_ready`]): the model is never built from an
/// evaluation made on the interface thread.
/// With it, the paint each colour row's picker opens with ([`pickers`]), from the same walk of the frame.
pub(crate) fn build(document: &Document, frame: &Value, inputs: &Inputs<'_>) -> (Inspector, Vec<(ColorTarget, Picked)>) {
    let object = facts::selected_object(document, frame);
    let model = build_for(document, frame, inputs, object.clone());
    let pickers = pickers(document, frame, &model, inputs.shown, object);
    (model, pickers)
}

fn build_for(document: &Document, frame: &Value, inputs: &Inputs<'_>, object: Option<Value>) -> Inspector {
    let records = facts::records(document);
    let frame = frame.clone();
    let count = facts::selection(document).uids.len();
    if let Some(tool) = inputs.view.drawing() {
        return drawing(tool);
    }
    let resolved = resolve(inputs.view, object.is_some());
    let mut inspector = match (resolved, object) {
        (InspectorContext::Camera, _) => camera(document, records, &frame, inputs),
        (InspectorContext::Layer, _) => layer(records),
        (InspectorContext::Frame, _) => frame_context(document, records),
        (InspectorContext::Scene, _) | (_, None) => scene(records, &frame),
        (_, Some(object)) => match instance_figure(document, &object, inputs.shown) {
            None => scene(records, &frame),
            Some(figure) if count == 1 && figure.movieclip.is_some() => movieclip(&figure, &object, records, inputs.panel, facts::tick(document)),
            Some(_) if count > 1 => figures(document, records, &frame, inputs, count),
            Some(figure) if spatial_origin(records, figure.id) => spatial_rig(&figure, &object),
            Some(figure) => {
                let joint = facts::selection(document).joint;
                match usize::try_from(joint).ok().and_then(|joint| figure.segments.get(joint)) {
                    Some(segment) => joint_context(document, records, &figure, &object, segment, inputs),
                    None => figure_context(document, records, &frame, &figure, &object, inputs),
                }
            }
        },
    };
    finish(&mut inspector, inputs.memory);
    inspector.library = count > 0;
    inspector
}

/// Titled sections take their open state from the memory and their rule.
fn finish(inspector: &mut Inspector, memory: &SectionMemory) {
    let kind = inspector.kind.id();
    for section in &mut inspector.sections {
        if section.place == Place::Titled {
            section.open = memory.is_open(kind, section.id, section.auto);
        }
    }
}

fn figure_record(records: &Value, id: u32) -> Option<Value> {
    records.get("figure_types").and_then(Value::elements)?.iter().find(|figure| num(figure.get("figure_type_id")) == Some(f64::from(id)))
}

/// A figure with a spatial origin (`segment._stykRig.spatial.origin`) shows its Placement and the spatial sections.
pub(crate) fn spatial_origin(records: &Value, id: u32) -> bool {
    figure_record(records, id)
        .and_then(|figure| figure.get("segments").and_then(Value::elements).map(|segments| segments.iter().any(|segment| segment.path(&["_stykRig", "spatial", "origin"]).is_some_and(Value::truthy))))
        .unwrap_or(false)
}

fn target(kind_label: &'static str, name: Label, glyph: Option<&'static str>, selection: &'static str) -> Target {
    Target { kind_label: Label::key(kind_label), name, glyph, rename: None, selection }
}

fn figure_rename() -> Rename {
    Rename { target: RenameTarget::Figure, description: msg("inspectorView.figureName"), tip: msg("inspectorView.doubleClickToRenameTheFigureDefinition"), max_chars: None }
}

/// The frames an edit reaches while Edit together is on: the scope line ("Editing frames 22–28 · Stop").
fn scope_line(view: &ViewState) -> Option<Scope> {
    let frames = view.range_frames()?;
    let (first, last) = (frames.first()?, frames.last()?);
    let label = if last >= first && last - first + 1 == frames.len() {
        Msg::new("inspectorView.editingFrameRange").with("first", first + 1).with("last", last + 1)
    } else {
        Msg::count("inspectorView.editingFrames", frames.len() as f64)
    };
    Some(Scope { label, stop: button(CommandId::ToggleRangeEdit, None, "inspectorView.stop").tip("inspectorView.editOnlyThisFrame") })
}

/// Edit together, shown while two or more frames are chosen.
fn range_section(view: &ViewState) -> Option<Section> {
    let length = view.edit_range().len();
    (length > 1).then(|| {
        section("range", None, vec![grid(vec![Row::Switch(SwitchRow {
            toggle: Toggle::ApplyRange,
            label: Msg::new("inspectorView.editFramesTogether").with("length", length),
            checked: view.apply_range(),
            disabled: false,
            tip: Some(msg("inspectorView.applyCanvasMovesAndFigureCommandsToEvery")),
            span: true,
        })])])
    })
}

/// The scene: summary, canvas, background and playback.
fn scene(records: &Value, frame: &Value) -> Inspector {
    let fps = num(records.get("fps")).unwrap_or(24.0);
    let figures = facts::frame_objects(frame).len();
    let frames = styk_edit::timeline_rows(records).last().map_or(0.0, |(start, count)| start + count);
    let background_id = num(frame.get("background_id"));
    let background = records.get("backgrounds").and_then(Value::elements).and_then(|items| items.iter().find(|item| background_id.is_some() && num(item.get("background_id")) == background_id));
    let raw = num(frame.get("_stykBackgroundColor")).or_else(|| background.as_ref().and_then(|item| num(item.get("color")))).unwrap_or(f64::from(0xffff_ffff_u32));
    let rgb = (raw as i64 as u32) & 0x00ff_ffff;
    let name = background.as_ref().and_then(|item| item.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).map(Label::plain)).unwrap_or_else(|| Label::key("inspectorView.white"));
    let seconds = crate::number::format(frames / fps, 2).parse().unwrap_or(0.0);
    let summary = Msg::new("inspectorView.s")
        .with("value", Msg::count("counts.figures", figures as f64))
        .with("value2", Msg::count("counts.frames", frames))
        .with("value3", seconds);
    Inspector {
        kind: Kind::Scene,
        target: target("inspectorView.scene", Label::key("inspectorView.scene"), Some("scene"), "scene"),
        scope: None,
        library: false,
        quick: None,
        sections: vec![
            section("summary", None, vec![Row::Meta(summary)]),
            section("canvas", Some(msg("inspectorView.canvas")), vec![grid(vec![
                Row::Number(number(PropertyKey::CanvasWidth, msg("inspectorView.width"), num(records.get("canvas_width")).unwrap_or(0.0), "px").range(1.0, 16384.0)),
                Row::Number(number(PropertyKey::CanvasHeight, msg("inspectorView.height"), num(records.get("canvas_height")).unwrap_or(0.0), "px").range(1.0, 16384.0)),
            ])]),
            section("background", Some(msg("inspectorView.background")), vec![grid(vec![
                Row::Color(ColorRow { paint_picker: false, disabled: false,
                    target: ColorTarget::Background,
                    label: msg("inspectorView.backgroundColor"),
                    description: None,
                    paint: Paint::Solid([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]),
                    caption: Some(name),
                    mixed: false,
                    span: false,
                }),
                Row::Actions(ActionsRow { label: None, items: vec![button(CommandId::BackgroundStyle, Some("sliders"), "inspectorView.library").outline().tip("inspectorView.backgroundSettings")] }),
            ])])
            .actions(vec![button(CommandId::ImportBackground, Some("image"), "inspectorView.importBackground").tip("inspectorView.backgroundImage")]),
            section("playback", Some(msg("inspectorView.playback")), vec![grid(vec![Row::Number(number(PropertyKey::Fps, msg("inspectorView.rate"), fps, "fps").range(1.0, 120.0))])]),
        ],
    }
}

/// The camera: its preview, the Transform │ Motion switch, Transform and Framing.
fn camera(document: &Document, records: &Value, frame: &Value, inputs: &Inputs<'_>) -> Inspector {
    let [x, y, scale, angle] = facts::camera(frame);
    let camera_target = [("kind", Value::str("camera"))];
    let x = channel(document, &camera_target, "x", 1.0).unwrap_or(x);
    let y = channel(document, &camera_target, "y", 1.0).unwrap_or(y);
    let scale = channel(document, &camera_target, "scale", 1.0).unwrap_or(scale);
    let angle = channel(document, &camera_target, "rotation", 1.0).unwrap_or(angle);
    let motion = inputs.panel.camera_tab == CameraTab::Motion;
    let selected = !facts::selection(document).uids.is_empty();
    let frame_index = facts::frame_index(document);
    let keyframes = records.get("keyframes").and_then(Value::array_len).unwrap_or(0);
    let canvas = format!("{} × {}", crate::i18n::format_number(num(records.get("canvas_width")).unwrap_or(0.0)), crate::i18n::format_number(num(records.get("canvas_height")).unwrap_or(0.0)));
    let zoom: f64 = crate::number::format(100.0 / scale, 2).parse().unwrap_or(100.0);
    let mut guides = button(CommandId::CameraGuides, Some("grid"), "inspectorView.guides").tip("inspectorView.showCompositionGuides");
    guides.pressed = Some(true);
    let mut sections = vec![
        section("preview", Some(msg("inspectorView.preview")), vec![Row::Slot(Slot::CameraMonitor), Row::Caption(vec![Label::plain(canvas), Label::Msg(Msg::new("inspectorView.zoom2").with("value", zoom))])]).actions(vec![guides]),
        section("tabs", None, vec![Row::Segmented(SegmentedRow {
            segments: Segments::CameraTab,
            description: msg("inspectorView.cameraControls"),
            value: if motion { "motion" } else { "transform" },
            options: vec![("transform", msg("inspectorView.transform")), ("motion", msg("inspectorView.motion"))],
        })]),
    ];
    if motion {
        sections.extend(motion_sections(records, inputs.panel.motion.as_deref()));
    } else {
        sections.push(
            section("transform", Some(msg("inspectorView.transform")), vec![grid(vec![
                Row::Number(number(PropertyKey::CameraX, plain("X"), x, "px")),
                Row::Number(number(PropertyKey::CameraY, plain("Y"), y, "px")),
                Row::Number(number(PropertyKey::CameraScale, msg("inspectorView.zoom"), scale * 100.0, "%").range(0.01, f64::INFINITY).described(msg("inspectorView.scale2"))),
                Row::Number(number(PropertyKey::CameraAngle, msg("inspectorView.rotation"), degrees(angle), "°")),
            ])])
            .actions(vec![
                button(CommandId::CameraCopy, Some("duplicate"), "inspectorView.copyCameraPose"),
                button(CommandId::CameraPaste, Some("clipboard"), "inspectorView.pasteCameraPose").disabled(!inputs.can_paste),
            ]),
        );
        sections.push(
            section("framing", Some(msg("inspectorView.framing")), vec![
                Row::Actions(ActionsRow { label: Some(msg("inspectorView.fit")), items: vec![button(CommandId::CameraAlignView, Some("fit"), "inspectorView.fitView").outline().tip("inspectorView.fitCameraToCurrentCanvasView")] }),
                Row::Actions(ActionsRow {
                    label: Some(msg("inspectorView.centreOnSelection")),
                    items: vec![
                        button(CommandId::CameraCenterX, Some("align-horizontal-center"), "inspectorView.centerCameraHorizontally").disabled(!selected),
                        button(CommandId::CameraCenterY, Some("align-vertical-center"), "inspectorView.centerCameraVertically").disabled(!selected),
                        button(CommandId::CameraLocatePrevious, Some("chevron-left"), "inspectorView.matchPreviousCameraPose").disabled(frame_index == 0),
                        button(CommandId::CameraLocateNext, Some("chevron-right"), "inspectorView.matchNextCameraPose").disabled(frame_index + 1 >= keyframes),
                        button(CommandId::CameraApplyFigures, Some("check"), "inspectorView.applyCameraTransformToFigures"),
                    ],
                }),
            ])
            .titled(false),
        );
    }
    Inspector { kind: Kind::Camera, target: target("inspectorView.camera", Label::key("inspectorView.camera"), Some("camera"), "camera"), scope: None, library: false, quick: Some("camera"), sections }
}

/// A keyframe's hold (classic documents) or a sheet frame's exposure (layer sheets).
fn frame_context(document: &Document, records: &Value) -> Inspector {
    let frame_index = facts::frame_index(document);
    if let Some(sheet) = records.path(&["_styk", "layerSheet"]).filter(|sheet| sheet.is_object()) {
        let layer_id = facts::active_layer(records);
        let track = sheet.get("tracks").and_then(|tracks| tracks.get(&layer_id));
        let keys: Vec<f64> = track.and_then(|track| track.get("keys")).and_then(Value::elements).map(|keys| keys.iter().filter_map(|key| num(key.get("tick"))).collect()).unwrap_or_default();
        // `sheetKeyAt`: the key at or before the playhead and the next one.
        let at = keys.iter().copied().filter(|tick| *tick <= facts::tick(document)).fold(None, |last: Option<f64>, tick| Some(last.map_or(tick, |last| last.max(tick))));
        let next = keys.iter().copied().filter(|tick| *tick > facts::tick(document)).fold(None, |first: Option<f64>, tick| Some(first.map_or(tick, |first| first.min(tick))));
        let end = next.or_else(|| track.and_then(|track| num(track.get("end")))).unwrap_or(facts::tick(document) + 1.0);
        let exposure = end - at.unwrap_or(facts::tick(document));
        let name = facts::layers(records).into_iter().find(|layer| layer.id == layer_id).map_or_else(|| Label::key("inspectorView.layer"), |layer| Label::Plain(layer.name));
        let mut exposure = section("exposure", None, vec![grid(vec![Row::Number(number(PropertyKey::Duration, msg("inspectorView.exposure"), exposure, "frames").range(1.0, 65535.0))])])
            .actions(vec![button(CommandId::AddFrame, Some("plus"), "inspectorView.insertKeyframeF6").tip("inspectorView.addFrame")]);
        // The section is titled by the layer's own name.
        exposure.title = Some(name);
        return Inspector {
            kind: Kind::Frame,
            target: target("inspectorView.timing", Label::Msg(Msg::new("filmstrip.card").with("frame", facts::tick(document) + 1.0)), None, "frame"),
            scope: None,
            library: false,
            quick: None,
            sections: vec![exposure],
        };
    }
    let duration = records.get("keyframes").and_then(|frames| frames.item(frame_index)).and_then(|frame| num(frame.get("duration_raw"))).unwrap_or(1.0);
    Inspector {
        kind: Kind::Keyframe,
        target: target("inspectorView.timing", Label::Msg(Msg::new("inspectorView.keyframe").with("frame", frame_index + 1)), None, "frame"),
        scope: None,
        library: false,
        quick: None,
        sections: vec![section("timing", Some(msg("inspectorView.timing")), vec![grid(vec![Row::Number(number(PropertyKey::Duration, msg("inspectorView.duration"), duration, "ticks").range(0.0, 65535.0))])])],
    }
}

/// A layer: its name, in the header and in its Name field; its Parallax belongs to the camera-motion chunk.
fn layer(records: &Value) -> Inspector {
    let id = facts::active_layer(records);
    let name = facts::layers(records).into_iter().find(|layer| layer.id == id).map_or_else(|| Arc::from("Layer"), |layer| layer.name);
    Inspector {
        kind: Kind::Layer,
        target: Target {
            kind_label: Label::key("inspectorView.layer"),
            name: Label::Plain(name.clone()),
            glyph: Some("layers"),
            rename: Some(Rename { target: RenameTarget::Layer, description: msg("inspectorView.layerName"), tip: msg("inspectorHeader.doubleClickToRename"), max_chars: Some(160) }),
            selection: "layer",
        },
        scope: None,
        library: false,
        quick: None,
        sections: vec![
            section("layer", Some(msg("inspectorView.layer")), vec![grid(vec![Row::Text(TextRow { key: TextKey::LayerName, label: msg("common.name"), description: msg("inspectorView.layerName"), value: name.clone(), max_chars: Some(160), span: true, disabled: false })])]),
            parallax(records, &id),
        ],
    }
}

/// A layer's Parallax (`parallaxView`): the switch in its title, then the preset, Set reference, X and Y in percent and
/// whether they move together. Read from the layer (`_styk.layers.byId[id].parallax`), today's defaults when it has none.
fn parallax(records: &Value, id: &str) -> Section {
    let layer = records.path(&["_styk", "layers", "byId", id]);
    let stored = layer.and_then(|layer| layer.get("parallax"));
    let locked = layer.and_then(|layer| layer.get("locked")).and_then(Value::as_bool).unwrap_or(false);
    let enabled = stored.and_then(|p| p.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
    let linked = stored.and_then(|p| p.get("linked")).and_then(Value::as_bool).unwrap_or(true);
    let x = stored.and_then(|p| num(p.get("x"))).unwrap_or(1.0);
    let y = stored.and_then(|p| num(p.get("y"))).unwrap_or(1.0);
    const PRESETS: [(&str, f64, &str); 4] = [("0.15", 0.15, "cameraMotionUi.distant"), ("0.45", 0.45, "cameraMotionUi.background"), ("1", 1.0, "cameraMotionUi.normal"), ("1.4", 1.4, "cameraMotionUi.foreground")];
    let preset = PRESETS.iter().find(|(_, value, _)| linked && (*value - x).abs() < 1e-9).map(|(id, _, _)| Arc::<str>::from(*id));
    let mut options: Vec<SelectOption> = PRESETS.iter().map(|(id, _, key)| SelectOption { value: Arc::from(*id), label: Label::key(key), disabled: false }).collect();
    if preset.is_none() {
        options.insert(0, SelectOption { value: Arc::from("custom"), label: Label::key("cameraMotionUi.custom"), disabled: true });
    }
    let mut rows = Vec::new();
    if enabled {
        let mut reference = Button { action: Action::Panel(PanelAction::ParallaxReference), icon: Some("center"), label: msg("cameraMotionUi.setReferenceFromCurrentFrame"), text: false, outline: false, tip: Some(msg("cameraMotionUi.setReferenceFromCurrentFrame")), disabled: locked, pressed: None };
        reference.disabled = locked;
        rows.push(Row::Grid { ratio: Ratio::ThreeTwo, rows: vec![
            Row::Select(SelectRow { choice: Choice::ParallaxPreset, label: msg("cameraMotionUi.parallaxPreset"), description: msg("cameraMotionUi.parallaxPreset"), value: Some(preset.unwrap_or_else(|| Arc::from("custom"))), placeholder: None, options, disabled: locked, span: false, bare: true }),
            Row::Actions(ActionsRow { label: None, items: vec![reference] }),
        ] });
        let axis = |key: PropertyKey, label: &'static str, value: f64| {
            let mut row = number(key, plain(label), value * 100.0, "%").range(0.0, 400.0).described(msg("cameraMotionUi.parallaxMovement"));
            row.disabled = locked;
            Row::Number(row)
        };
        rows.push(grid(vec![axis(PropertyKey::ParallaxX, "X", x), axis(PropertyKey::ParallaxY, "Y", y)]));
        rows.push(grid(vec![Row::Switch(SwitchRow { toggle: Toggle::ParallaxLinked, label: msg("cameraMotionUi.linkAxes"), checked: linked, disabled: locked, tip: None, span: true })]));
    }
    let mut section = section("parallax", Some(msg("cameraMotionUi.parallax2")), rows).titled(enabled);
    section.switch = Some(SwitchRow { toggle: Toggle::ParallaxEnabled, label: msg("cameraMotionUi.enableParallax"), checked: enabled, disabled: locked, tip: None, span: false });
    section
}

/// The kinds of camera move, in the gallery's order (`CAMERA_MOTION_TYPES`).
pub const MOTION_KINDS: [&str; 6] = ["follow", "shake", "handheld", "wobble", "impact", "pulse"];

fn motion_glyph(kind: &str) -> &'static str {
    match kind {
        "follow" => "person",
        "shake" => "activity",
        "handheld" => "camera",
        "wobble" => "rotate",
        "impact" => "center",
        _ => "zoom-in",
    }
}

fn motion_name(kind: &str) -> &'static str {
    match kind {
        "follow" => "cameraMotionUi.presetFollow",
        "shake" => "cameraMotionUi.presetShake",
        "handheld" => "cameraMotionUi.presetHandheld",
        "wobble" => "cameraMotionUi.presetWobble",
        "impact" => "cameraMotionUi.presetImpact",
        _ => "cameraMotionUi.presetPulse",
    }
}

fn motion_description(kind: &str) -> &'static str {
    match kind {
        "follow" => "cameraMotionUi.keepsTheSelectedFiguresInFrame",
        "shake" => "cameraMotionUi.aSuddenJitteryRattle",
        "handheld" => "cameraMotionUi.aGentleLivingDrift",
        "wobble" => "cameraMotionUi.aSteadyRhythmicSway",
        "impact" => "cameraMotionUi.oneHardHitThatSettles",
        _ => "cameraMotionUi.aQuickPunchInAndOut",
    }
}

/// The camera's moves as the document stores them (`_styk.cameraMotion.clips`).
pub fn motion_clips(records: &Value) -> Vec<Value> {
    records.path(&["_styk", "cameraMotion", "clips"]).and_then(Value::elements).map(|clips| clips.iter().collect()).unwrap_or_default()
}

/// Which move is chosen: the one named, else the first.
pub fn chosen_motion(clips: &[Value], chosen: Option<&str>) -> Option<usize> {
    if clips.is_empty() {
        return None;
    }
    Some(chosen.and_then(|id| clips.iter().position(|clip| clip.get("id").and_then(Value::as_str) == Some(id))).unwrap_or(0))
}

/// Camera › Motion (`cameraMotionView`): the gallery when there is no move yet; otherwise the moves (each chosen by a
/// press, turned on and off by its eye), the chosen one's card (duplicate, delete, its Timing and Amount) and Bake to
/// keys.
fn motion_sections(records: &Value, chosen: Option<&str>) -> Vec<Section> {
    let clips = motion_clips(records);
    let locked = records.path(&["_styk", "layers", "byId", "camera", "locked"]).and_then(Value::as_bool).unwrap_or(false);
    let gallery = || {
        MOTION_KINDS.iter().enumerate().map(|(at, kind)| Row::Item {
            row: ListRow { glyph: motion_glyph(kind), label: msg(motion_name(kind)), swatch: None, actions: Vec::new() },
            caption: Some(Label::key(motion_description(kind))),
            pick: PanelAction::MotionAdd(at as u8),
            selected: false,
        }).collect::<Vec<Row>>()
    };
    if clips.is_empty() {
        let mut rows = vec![Row::Meta(msg("cameraMotionUi.addAMoveToTheCameraItPlays"))];
        if !locked {
            rows.extend(gallery());
        }
        return vec![section("motion", None, rows)];
    }
    let at = chosen_motion(&clips, chosen).unwrap_or(0);
    let panel = |action: PanelAction, icon: &'static str, label: &'static str| Button { action: Action::Panel(action), icon: Some(icon), label: msg(label), text: false, outline: false, tip: None, disabled: locked, pressed: None };
    let list: Vec<Row> = clips.iter().enumerate().map(|(index, clip)| {
        let kind = clip.get("type").and_then(Value::as_str).unwrap_or("shake");
        let on = clip.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let start = num(clip.get("start")).unwrap_or(0.0);
        let length = num(clip.get("duration")).unwrap_or(1.0);
        let mut eye = panel(PanelAction::MotionToggle(index as u32), if on { "eye" } else { "eye-off" }, if on { "cameraMotionUi.disableMove" } else { "cameraMotionUi.enableMove" });
        eye.label = Msg::new(if on { "cameraMotionUi.disableMove" } else { "cameraMotionUi.enableMove" }).with("name", Msg::new(motion_name(kind)));
        eye.pressed = Some(on);
        Row::Item {
            row: ListRow { glyph: motion_glyph(kind), label: msg(motion_name(kind)), swatch: None, actions: vec![eye] },
            caption: Some(Label::plain(format!("{}–{}", start + 1.0, start + length))),
            pick: PanelAction::MotionSelect(index as u32),
            selected: index == at,
        }
    }).collect();
    let mut moves = section("moves", Some(msg("cameraMotionUi.cameraMoves")), list);
    moves.actions = vec![{
        let mut add = panel(PanelAction::MotionAdd(1), "plus", "cameraMotionUi.add");
        add.text = true;
        add
    }];
    let clip = &clips[at];
    let kind = clip.get("type").and_then(Value::as_str).unwrap_or("shake");
    let start = num(clip.get("start")).unwrap_or(0.0);
    let length = num(clip.get("duration")).unwrap_or(1.0);
    let strength = clip.path(&["params", "strength"]).and_then(Value::as_f64).unwrap_or(1.0);
    let field = |key: PropertyKey, label: &'static str, value: f64, unit: &'static str, max: f64| {
        let mut row = number(key, msg(label), value, unit).range(if key == PropertyKey::MotionAmount { 0.0 } else { 1.0 }, max);
        row.disabled = locked;
        Row::Number(row)
    };
    let mut card = section("motion-card", Some(msg(motion_name(kind))), vec![
        Row::Meta(msg(motion_description(kind))),
        grid(vec![
            field(PropertyKey::MotionStart, "cameraMotionUi.start", start + 1.0, "", 10_000_001.0 - length),
            field(PropertyKey::MotionLength, "cameraMotionUi.length", length, "f", 10_000_000.0 - start),
        ]),
        grid(vec![field(PropertyKey::MotionAmount, "cameraMotionUi.amount", strength * 100.0, "%", 100.0)]),
    ]);
    card.actions = vec![panel(PanelAction::MotionDuplicate, "duplicate", "cameraMotionUi.duplicate"), panel(PanelAction::MotionDelete, "trash", "common.delete")];
    let enabled = clips.iter().any(|clip| clip.get("enabled").and_then(Value::as_bool).unwrap_or(true));
    let mut bake = panel(PanelAction::MotionBake, "diamond", "cameraMotionUi.bakeToKeys");
    bake.text = true;
    bake.outline = true;
    bake.disabled = locked || !enabled;
    bake.tip = Some(msg("cameraMotionUi.turnEveryMoveIntoOrdinaryCameraKeys"));
    vec![moves, card, section("motion-bake", None, vec![Row::Actions(ActionsRow { label: None, items: vec![bake] })])]
}

/// A figure's Layer select: Mixed across layers, locked layers disabled, the label left out when the name says it is a layer.
fn layer_select(document: &Document, records: &Value, span: bool) -> Row {
    let selection = facts::selection(document);
    let mut ids: Vec<Arc<str>> = selection.uids.iter().map(|uid| facts::layer_of(records, *uid)).collect();
    ids.sort();
    ids.dedup();
    let current = (ids.len() == 1).then(|| ids[0].clone());
    let layers = facts::layers(records);
    let name = current.as_ref().and_then(|id| layers.iter().find(|layer| &layer.id == id)).map(|layer| layer.name.clone()).unwrap_or_default();
    let bare = name.get(..5).is_some_and(|start| start.eq_ignore_ascii_case("layer")) && name[5..].chars().next().is_none_or(|c| !c.is_alphanumeric() && c != '_');
    Row::Select(SelectRow {
        choice: Choice::FigureLayer,
        label: msg("inspectorView.layer"),
        description: msg("inspectorView.figureLayer"),
        value: current,
        placeholder: Some(msg("inspectorView.mixed")),
        options: layers.into_iter().map(|layer| SelectOption { value: layer.id, label: Label::Plain(layer.name), disabled: layer.locked }).collect(),
        disabled: false,
        span,
        bare,
    })
}

/// `usesSegmentColors`: the figure keeps its own segment colours under a pose's colour override.
fn uses_segment_colors(version: f64, figure: &Figure, object: &Value) -> bool {
    version >= 5.0 || figure.segment_colors || object.path(&["_styk", "colorMode"]).and_then(Value::as_str) == Some("segments")
}

/// `displayedColor`: the colour a figure shows for `rgb` under its pose's colour override.
fn displayed_color(version: f64, figure: &Figure, object: &Value, rgb: [u8; 3]) -> [u8; 3] {
    let raw = num(object.get("color_override_raw")).unwrap_or(0.0);
    let raw_bits = raw as i64 as u32;
    let segment_colors = uses_segment_colors(version, figure, object);
    let override_rgb = [raw_bits as u8, (raw_bits >> 8) as u8, (raw_bits >> 16) as u8];
    if !segment_colors {
        return if (raw as i64 as i32) < 0 { [0, 0, 0] } else { override_rgb };
    }
    let strength = raw_bits >> 24;
    match strength {
        0 => rgb,
        255 => override_rgb,
        k => {
            let mix = |base: u8, over: u8| ((f64::from(base) * 256.0 + f64::from(k) * (f64::from(over) - f64::from(base))) / 256.0).floor() as u8;
            [mix(rgb[0], override_rgb[0]), mix(rgb[1], override_rgb[1]), mix(rgb[2], override_rgb[2])]
        }
    }
}

/// The figure's displayed colours, most used first (`figurePalette`, without the spatial mesh's, which a spatial figure
/// never shows here): one entry per colour with how many segments and fills use it.
fn palette(version: f64, figure: &Figure, object: &Value) -> Vec<([u8; 3], usize, usize)> {
    let mut entries: Vec<([u8; 3], usize, usize)> = Vec::new();
    let mut add = |rgb: [u8; 3], segment: bool| {
        let at = entries.iter().position(|entry| entry.0 == rgb).unwrap_or_else(|| {
            entries.push((rgb, 0, 0));
            entries.len() - 1
        });
        if segment { entries[at].1 += 1 } else { entries[at].2 += 1 }
    };
    for segment in &figure.segments {
        let mut seen: Vec<[u8; 3]> = Vec::new();
        for stop in displayed_segment_paint(version, figure, object, segment).stops {
            let shown = stop.rgb();
            if !seen.contains(&shown) {
                seen.push(shown);
                add(shown, true);
            }
        }
    }
    for polygon in &figure.polyfills {
        add(displayed_color(version, figure, object, polygon.rgb), false);
    }
    entries.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| facts::hex(a.0).cmp(&facts::hex(b.0))));
    entries
}

/// `segmentPaint(segment)`: the segment's own paint with its colour and opacity as the first stop and a two-tone's
/// secondary as the last; without one, solid, or linear to the secondary.
fn segment_paint(segment: &Segment) -> Paint2 {
    let first = Stop::new(0.0, segment.rgb, segment.alpha);
    let secondary = segment.secondary.map(|(rgb, a)| Stop::new(1.0, rgb, 1.0 - f64::from(a) / 255.0));
    if let Some(paint) = &segment.paint {
        let kind = match paint.kind {
            PaintKind::Solid => PaintType::Solid,
            PaintKind::Linear => PaintType::Linear,
            PaintKind::Radial => PaintType::Radial,
            PaintKind::Angular => PaintType::Angular,
            PaintKind::Diamond => PaintType::Diamond,
        };
        let mut stops: Vec<Stop> = paint.stops.iter().map(|stop| Stop::new(stop.offset, stop.rgb, stop.opacity)).collect();
        if let Some(stop) = stops.first_mut() {
            stop.color = first.color;
            stop.opacity = first.opacity;
        }
        if let (Some(secondary), Some(last), false) = (secondary, stops.last_mut(), kind == PaintType::Solid) {
            last.color = secondary.color;
            last.opacity = secondary.opacity;
        }
        return Paint2 { kind, angle: paint.angle, stops };
    }
    match secondary {
        Some(secondary) => Paint2 { kind: PaintType::Linear, angle: 0.0, stops: vec![first, secondary] },
        None => Paint2 { kind: PaintType::Solid, angle: 0.0, stops: vec![first] },
    }
}

/// `displayedSegmentPaint`: the segment's paint under its pose's colour override; a full override shows the first
/// stop alone (the secondary end is suppressed, alpha included).
pub(crate) fn displayed_segment_paint(version: f64, figure: &Figure, object: &Value, segment: &Segment) -> Paint2 {
    let mut paint = segment_paint(segment);
    let raw = num(object.get("color_override_raw")).unwrap_or(0.0);
    if uses_segment_colors(version, figure, object) && (raw as i64 as u32) >> 24 == 255 {
        paint.kind = PaintType::Solid;
        paint.stops.truncate(1);
    }
    for stop in &mut paint.stops {
        stop.color = displayed_color(version, figure, object, stop.rgb()).map(f64::from);
    }
    paint
}

/// One figure, text or image: Transform, Appearance and Arrange are open; Connection and Colours are titled.
fn figure_context(document: &Document, records: &Value, frame: &Value, figure: &Figure, object: &Value, inputs: &Inputs<'_>) -> Inspector {
    let kind = facts::figure_kind(figure);
    let version = num(records.get("version")).unwrap_or(0.0);
    let objects = facts::frame_objects(frame);
    let slot = num(object.get("object_slot"));
    let children = objects.iter().any(|part| slot.is_some() && part.path(&["join", "target_object_slot"]).and_then(Value::as_f64) == slot);
    let parent = object.get("join").filter(|join| join.is_object()).and_then(|join| num(join.get("target_object_slot"))).and_then(|slot| objects.get(slot as usize).cloned());
    let palette = if facts::selection(document).joint < 0 { palette(version, figure, object) } else { Vec::new() };
    let own = palette.first().map_or([0, 0, 0], |entry| entry.0);
    let (glyph, kind_id) = match kind {
        FigureKind::Text => ("text", Kind::Text),
        FigureKind::Image => ("image", Kind::Image),
        FigureKind::Figure => ("person", Kind::Figure),
    };
    let name = if figure.name.is_empty() { Label::key("inspectorView.figure") } else { Label::plain(figure.name.as_str()) };
    let transparency = num(object.get("field28")).unwrap_or(0.0);
    let uid = num(object.get("unique_id")).map(|uid| uid as u32);
    let channel_of = |property: &str, factor: f64| uid.filter(|_| figure.movieclip.is_none()).and_then(|uid| channel(document, &figure_target(uid), property, factor));
    let scale = channel_of("scale", 100.0).unwrap_or_else(|| num(object.get("scale")).unwrap_or(1.0) * 100.0);
    let opacity = channel_of("opacity", 100.0).unwrap_or_else(|| pct_of_transparency(transparency));
    let transform = section("transform", Some(msg("inspectorView.transform")), vec![grid(vec![
        Row::Number(number(PropertyKey::RootX, plain("X"), num(object.get("root_x")).unwrap_or(0.0), "px")),
        Row::Number(number(PropertyKey::RootY, plain("Y"), num(object.get("root_y")).unwrap_or(0.0), "px")),
        Row::Number(number(PropertyKey::Rotation, msg("inspectorView.angle"), facts::rotation(figure, object), "°")),
        Row::Number(number(PropertyKey::Scale, msg("inspectorView.scale"), scale, "%").range(0.01, f64::INFINITY)),
    ])]);
    let join_label = if parent.is_some() { "inspectorView.unjoin" } else { "inspectorView.join" };
    // `figureJoinAction`: one figure selected (a branch is a joint, another context).
    let mut join = button(CommandId::JoinFigure, None, join_label).text().disabled(facts::selection(document).uids.len() != 1);
    join.tip = Some(msg(if parent.is_some() { "inspectorView.unjoinFigure" } else { "inspectorView.joinToFigure" }));
    let z = channel_of("zIndex", 1.0).unwrap_or_else(|| num(object.get("_stykZIndex")).unwrap_or(0.0));
    let mut sections: Vec<Section> = Vec::new();
    sections.extend(range_section(inputs.view));
    if kind == FigureKind::Text || figure.texts.iter().any(|text| !text.glyphs.is_empty()) {
        sections.push(section("text", Some(msg("inspectorView.text")), vec![Row::Actions(ActionsRow { label: None, items: vec![button(CommandId::EditText, Some("text"), "inspectorView.editText").outline().tip("inspectorView.editText2")] })]));
    }
    sections.push(transform);
    sections.push(
        section("appearance", Some(msg("inspectorView.appearance")), vec![grid(vec![
            Row::Color(ColorRow { paint_picker: false, disabled: false,
                target: ColorTarget::Figure,
                label: msg("inspectorView.colour"),
                description: Some(msg("inspectorView.recolorAllSegments")),
                paint: Paint::Solid(own),
                caption: (palette.len() > 1).then(|| Label::key("inspectorView.mixed")),
                mixed: false,
                span: false,
            }),
            Row::Number(number(PropertyKey::FigureOpacity, msg("inspectorView.opacity"), opacity, "%").range(0.0, 100.0)),
        ])])
        .actions(vec![button(CommandId::ResetColor, Some("reset"), "inspectorView.resetColors")]),
    );
    let arrange = section("arrange", Some(msg("inspectorView.arrange")), vec![Row::Grid { ratio: Ratio::ThreeTwo, rows: vec![
        layer_select(document, records, false),
        Row::Stepper(StepperRow {
            field: number(PropertyKey::FigureZOrder, msg("inspectorView.order"), z, "").range(-1_000_000.0, 1_000_000.0).described(msg("inspectorView.zIndex")),
            down: button(CommandId::LayerDown, Some(STEP_DOWN), "inspectorView.sendBackward"),
            up: button(CommandId::LayerUp, Some(STEP_UP), "inspectorView.bringForward"),
        }),
    ] }])
    .actions(vec![join]);
    sections.push(if kind == FigureKind::Text { arrange.titled(false) } else { arrange });
    if parent.is_some() || children {
        let joined = match &parent {
            Some(parent) => {
                let parent_name = parent.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned)
                    .or_else(|| facts::figure_of(document, parent).map(|figure| figure.name.clone()).filter(|name| !name.is_empty()));
                let handle = object.path(&["join", "target_handle_id"]).map(styk_doc::json::to_string).unwrap_or_default();
                match parent_name {
                    Some(name) => Label::plain(format!("{name} · {handle}")),
                    None => Label::Msg(Msg::new("inspectorView.figure")),
                }
            }
            None => Label::key("inspectorView.none"),
        };
        sections.push(
            section("connection", Some(msg("inspectorView.connection")), vec![
                Row::Value { label: msg("inspectorView.joinedTo"), text: joined },
                Row::Actions(ActionsRow { label: None, items: vec![button(CommandId::CombineFigures, Some("combine"), "inspectorView.combineConnected").outline().tip("inspectorView.mergeTheConnectedFiguresIntoOne")] }),
            ])
            .titled(parent.is_some()),
        );
    }
    if facts::selection(document).joint < 0 {
        sections.push(colours(document, &palette, figure, object, version, inputs.panel, inputs.shown));
    }
    Inspector {
        kind: kind_id,
        target: Target { kind_label: Label::key("inspectorView.figure"), name, glyph: Some(glyph), rename: Some(figure_rename()), selection: "figure" },
        scope: scope_line(inputs.view),
        library: false,
        quick: Some(kind_id.id()),
        sections,
    }
}

const PALETTE_PAGE: usize = 32;
const FILLS_PAGE: usize = 12;

/// A drawable's four order steps (`orderActions`): send to back, backward, forward, to front.
fn order_actions(kind: super::order::DrawKind, index: u32, label: &'static str) -> Row {
    let step = |direction, icon, label| Button { action: Action::Panel(PanelAction::Order { kind, index, direction }), ..button(CommandId::Undo, Some(icon), label) };
    Row::Actions(ActionsRow {
        label: Some(msg(label)),
        items: vec![
            step(OrderDirection::Back, "send-to-back", "inspectorView.sendToBack"),
            step(OrderDirection::Down, STEP_DOWN, "inspectorView.sendBackward"),
            step(OrderDirection::Up, STEP_UP, "inspectorView.bringForward"),
            step(OrderDirection::Front, "bring-to-front", "inspectorView.bringToFront"),
        ],
    })
}

fn page(pager: Pager, step: i32, icon: &'static str, label: &'static str) -> Button {
    Button { action: Action::Panel(PanelAction::Page(pager, step)), icon: Some(icon), label: msg(label), text: false, outline: false, tip: None, disabled: false, pressed: None }
}

fn page_text(start: usize, size: usize, total: usize) -> Arc<str> {
    format!("{}–{} / {}", start + 1, (start + size).min(total), total).into()
}

/// The figure's colours and fills (titled): the palette 32 per page, the fills 12 per page.
fn colours(document: &Document, palette: &[([u8; 3], usize, usize)], figure: &Figure, object: &Value, version: f64, panel: &PanelState, shown: &super::Shown) -> Section {
    // A swatch's picker captures the facts lane's row of its colour: until that is ready the swatch is pending.
    let ready: Vec<&str> = shown.subject.as_ref().map(|subject| subject.palette.iter().map(|(color, _)| color.as_str()).collect()).unwrap_or_default();
    let uid = num(object.get("unique_id")).map(|uid| uid as u32);
    let drawables = super::order::drawables(figure, object);
    let mut rows = Vec::new();
    let palette_start = (panel.palette_page * PALETTE_PAGE).min(palette.len().div_ceil(PALETTE_PAGE).saturating_sub(1) * PALETTE_PAGE);
    if !palette.is_empty() {
        let items = palette[palette_start..(palette_start + PALETTE_PAGE).min(palette.len())]
            .iter()
            .enumerate()
            .map(|(offset, (rgb, segments, fills))| {
                let color = facts::hex(*rgb).to_uppercase();
                let key = if *fills > 0 { "inspectorView.replaceColorSegmentsAndFills" } else { "inspectorView.replaceColorSegments" };
                Swatch { target: ColorTarget::Palette((palette_start + offset) as u32), rgb: *rgb, description: Msg::new(key).with("color", color).with("segments", Msg::count("counts.segments", *segments as f64)).with("fills", Msg::count("counts.fills", *fills as f64)), disabled: !ready.contains(&facts::hex(*rgb).as_str()) }
            })
            .collect();
        rows.push(Row::Swatches { label: msg("inspectorView.figureColorPalette"), items });
    }
    if palette.len() > PALETTE_PAGE {
        rows.push(Row::Pager {
            label: msg("inspectorView.colourPages"),
            text: page_text(palette_start, PALETTE_PAGE, palette.len()),
            previous: page(Pager::Palette, -1, "chevron-left", "inspectorView.previousColors").disabled(palette_start == 0),
            next: page(Pager::Palette, 1, "chevron-right", "inspectorView.nextColors").disabled(palette_start + PALETTE_PAGE >= palette.len()),
        });
    }
    let polygons = &figure.polyfills;
    rows.push(Row::Value {
        label: msg("inspectorView.fills"),
        text: if polygons.is_empty() { Label::key("inspectorView.noFills") } else { Label::Msg(Msg::count("counts.fills", polygons.len() as f64)) },
    });
    let start = (panel.fills_page * FILLS_PAGE).min(polygons.len().saturating_sub(1) / FILLS_PAGE * FILLS_PAGE);
    for (index, polygon) in polygons.iter().enumerate().skip(start).take(FILLS_PAGE) {
        // `fillGroup`: its row (colour, delete), its opacity and order, and the four order steps.
        let name = Msg::new("inspectorView.polygon").with("value", index + 1);
        let at = index as u32;
        let target = uid.map(|uid| [("kind", Value::str("polygon")), ("uid", Value::Num(f64::from(uid))), ("polygonId", Value::Num(f64::from(polygon.id))), ("figureTypeId", Value::Num(f64::from(figure.id)))]);
        let opacity = target.as_ref().and_then(|target| channel(document, target, "opacity", 100.0)).unwrap_or(polygon.alpha * 100.0);
        let position = super::order::position(&drawables, super::order::DrawKind::Polygon, index).unwrap_or(1) as f64;
        let mut delete = Button { action: Action::Panel(PanelAction::DeletePolygon(at)), ..button(CommandId::Undo, Some("trash"), "inspectorView.deletePolygon") };
        delete.label = Msg::new("inspectorView.deletePolygon").with("value", index + 1);
        let chip = Swatch { target: ColorTarget::Polygon(at), rgb: displayed_color(version, figure, object, polygon.rgb), description: Msg::new("inspectorView.color").with("name", name.clone()), disabled: false };
        rows.push(Row::Group {
            label: name.clone(),
            head: ListRow { glyph: "polygon", label: name, swatch: Some(chip), actions: vec![delete] },
            rows: vec![
                grid(vec![
                    Row::Number(number(PropertyKey::PolygonOpacity(at), msg("inspectorView.opacity"), opacity, "%").range(0.0, 100.0)),
                    Row::Number(number(PropertyKey::PolygonZOrder(at), msg("inspectorView.order"), position, "").range(1.0, drawables.len() as f64)),
                ]),
                order_actions(super::order::DrawKind::Polygon, at, "inspectorView.fillOrder"),
            ],
        });
    }
    if polygons.len() > FILLS_PAGE {
        rows.push(Row::Pager {
            label: msg("inspectorView.fillPages"),
            text: page_text(start, FILLS_PAGE, polygons.len()),
            previous: page(Pager::Fills, -1, "chevron-left", "inspectorView.previousPolygons").disabled(start == 0),
            next: page(Pager::Fills, 1, "chevron-right", "inspectorView.nextPolygons").disabled(start + FILLS_PAGE >= polygons.len()),
        });
    }
    section("colours", Some(msg("inspectorView.colours")), rows).titled(false)
}

/// Several figures: Selection (group bounds), Align, Appearance and Arrange.
fn figures(document: &Document, records: &Value, frame: &Value, inputs: &Inputs<'_>, count: usize) -> Inspector {
    let objects = facts::selected_objects(document, frame);
    let object = facts::selected_object(document, frame).unwrap_or(Value::Null);
    let version = num(records.get("version")).unwrap_or(0.0);
    let mut opacities: Vec<u64> = objects.iter().map(|item| num(item.get("field28")).unwrap_or(0.0).to_bits()).collect();
    opacities.sort_unstable();
    opacities.dedup();
    let mut colours: Vec<[u8; 3]> = objects
        .iter()
        .filter_map(|item| instance_figure(document, item, inputs.shown).map(|figure| palette(version, &figure, item)))
        .flat_map(|entries| entries.into_iter().map(|entry| entry.0))
        .collect();
    colours.sort_unstable();
    colours.dedup();
    let joined = objects.iter().any(|item| item.get("join").is_some_and(Value::is_object));
    // The bounds are a fact made on the worker: until they are ready the rows wait, empty.
    let pending = inputs.shown.bounds.is_none();
    let [min_x, min_y, max_x, max_y] = inputs.shown.bounds.unwrap_or([0.0; 4]);
    let align = [
        (CommandId::AlignLeft, "align-left", "inspectorView.alignLeft"),
        (CommandId::AlignCenterX, "align-horizontal-center", "inspectorView.alignCenter"),
        (CommandId::AlignRight, "align-right", "inspectorView.alignRight"),
        (CommandId::AlignTop, "align-top", "inspectorView.alignTop"),
        (CommandId::AlignCenterY, "align-vertical-center", "inspectorView.alignMiddle"),
        (CommandId::AlignBottom, "align-bottom", "inspectorView.alignBottom"),
    ];
    let mut opacity = number(PropertyKey::FigureOpacity, msg("inspectorView.opacity"), pct_of_transparency(num(object.get("field28")).unwrap_or(0.0)), "%").range(0.0, 100.0);
    opacity.mixed = opacities.len() > 1;
    let mut sections = Vec::new();
    sections.extend(range_section(inputs.view));
    sections.push(
        section("selection", Some(msg("inspectorView.selection")), vec![grid(vec![
            Row::Number(number(PropertyKey::GroupX, plain("X"), min_x, "px").pending(pending)),
            Row::Number(number(PropertyKey::GroupY, plain("Y"), min_y, "px").pending(pending)),
            Row::Number(number(PropertyKey::GroupWidth, plain("W"), max_x - min_x, "px").range(0.01, f64::INFINITY).described(msg("inspectorView.widthPx")).pending(pending)),
            Row::Number(number(PropertyKey::GroupHeight, plain("H"), max_y - min_y, "px").range(0.01, f64::INFINITY).described(msg("inspectorView.heightPx")).pending(pending)),
        ])])
        .actions(vec![button(CommandId::Rotate, None, "inspectorView.rotate15").text().tip("inspectorView.rotateTheSelection15"), button(CommandId::Center, None, "inspectorView.center").text().tip("inspectorView.centerSelection")]),
    );
    sections.push(section("align", Some(msg("inspectorView.align")), vec![Row::Actions(ActionsRow {
        label: Some(msg("inspectorView.align")),
        items: align.iter().map(|(command, icon, label)| button(*command, Some(icon), label)).collect(),
    })]));
    sections.push(
        section("appearance", Some(msg("inspectorView.appearance")), vec![grid(vec![
            Row::Color(ColorRow { paint_picker: false, disabled: false,
                target: ColorTarget::Figure,
                label: msg("inspectorView.colour"),
                description: Some(msg("inspectorView.figureColor")),
                paint: Paint::Solid(if colours.len() == 1 { colours[0] } else { [0x2b, 0x2b, 0x2b] }),
                caption: None,
                mixed: colours.len() > 1,
                span: false,
            }),
            Row::Number(opacity),
        ])])
        .actions(vec![button(CommandId::ResetColor, Some("reset"), "inspectorView.resetColors")]),
    );
    sections.push(section("arrange", Some(msg("inspectorView.arrange")), vec![Row::Grid { ratio: Ratio::ThreeTwo, rows: vec![
        layer_select(document, records, false),
        Row::Actions(ActionsRow {
            label: Some(msg("inspectorView.oneStep")),
            items: vec![button(CommandId::LayerDown, Some(STEP_DOWN), "inspectorView.sendBackward"), button(CommandId::LayerUp, Some(STEP_UP), "inspectorView.bringForward")],
        }),
    ] }]));
    if joined {
        sections.push(section("connection", Some(msg("inspectorView.connection")), vec![Row::Actions(ActionsRow { label: None, items: vec![button(CommandId::CombineFigures, Some("combine"), "inspectorView.combineConnected").outline()] })]).titled(false));
    }
    Inspector {
        kind: Kind::Figures,
        target: target("inspectorView.figures", Label::Msg(Msg::count("inspectorView.selectedFigures", count as f64)), None, "figures"),
        scope: scope_line(inputs.view),
        library: false,
        quick: Some("figures"),
        sections,
    }
}

/// The shape a segment's primitive draws (`shape` of `jointDescriptor`).
fn shape(prim: Prim) -> &'static str {
    match prim {
        Prim::Line => "line",
        Prim::Circle => "circle",
        Prim::Image => "image",
        Prim::CircleFill => "circleFill",
        Prim::CircleClear => "circleClear",
        Prim::Text => "text",
        Prim::SquareLine => "squareLine",
    }
}

/// A joint in Animate: Joint (angle, length, bend, Static), IK, Style, Second colour and its figure's Layer.
fn joint_context(document: &Document, records: &Value, figure: &Figure, object: &Value, segment: &Segment, inputs: &Inputs<'_>) -> Inspector {
    let joint = facts::selection(document).joint as usize;
    let version = num(records.get("version")).unwrap_or(0.0);
    let connector = segment.rig.as_ref().is_some_and(|rig| rig.connector.is_some());
    let part = connector.then_some(inputs.panel.connector_part);
    let slider = part == Some(ConnectorPart::Slider);
    let style = object.path(&["_stykStyle", "segments", &segment.id.to_string()]).cloned();
    let uid = num(object.get("unique_id")).map(|uid| uid as u32);
    let segment_channel = |property: &str| {
        let target = [("kind", Value::str("segment")), ("uid", Value::Num(f64::from(uid?))), ("handleId", Value::Num(f64::from(segment.id)))];
        channel(document, &target, property, 1.0)
    };
    let override_of = |name: &str| segment_channel(name).or_else(|| style.as_ref().and_then(|style| num(style.get(name))));
    let two_tone = matches!(segment.prim, Prim::Circle | Prim::CircleFill | Prim::CircleClear);
    let secondary = two_tone && segment.secondary.is_some();
    let fixed = matches!(segment.prim, Prim::Image | Prim::Text);
    let lock = segment.rig.as_ref().is_some_and(|rig| rig.lock.is_some());
    let facts::JointValues { angle, length: position, bend } = facts::joint_values(object, segment, joint);
    let title = segment.name.as_deref().filter(|name| !name.is_empty()).map_or_else(|| Label::Msg(Msg::new("builderSurfaceUi.jointNumber").with("id", f64::from(segment.id))), Label::plain);
    let static_switch = SwitchRow { toggle: Toggle::StaticJoint, label: msg("inspectorView.static"), checked: segment.is_static, disabled: false, tip: Some(msg("inspectorView.doesNotTurnWithItsParent")), span: false };
    let shown = displayed_segment_paint(version, figure, object, segment);
    let solid = shown.is_solid();
    let gradient_kind = shown.kind.id();
    let paint = if solid { Paint::Solid(shown.stops[0].rgb()) } else { Paint::Gradient(shown) };
    let colour = ColorRow { paint_picker: true, disabled: false,
        target: ColorTarget::Segment,
        label: msg("inspectorView.colour"),
        description: Some(msg("inspectorView.segmentColor")),
        paint,
        caption: (!solid).then(|| Label::Msg(Msg::new("inspectorView.valueValue1Gradient").with("value", Msg::owned(format!("colorPicker.{gradient_kind}"))).with("value1", ""))),
        mixed: false,
        span: false,
    };
    let width = number(PropertyKey::Thickness, msg("inspectorView.width"), override_of("thickness").unwrap_or(segment.thickness), "px").range(0.0, f64::INFINITY);
    let opacity_value = override_of("opacity").map_or(segment.alpha * 100.0, |opacity| opacity * 100.0);
    let alpha = number(PropertyKey::SegmentOpacity, msg(if secondary { "inspectorView.primaryOpacity" } else { "inspectorView.opacity" }), opacity_value, "%")
        .range(0.0, 100.0)
        .described(msg("inspectorView.primaryColorOpacity"))
        .pending(inputs.shown.awaiting && !inputs.shown.subject.as_ref().is_some_and(|subject| facts::same_appearance(&subject.object, object, Some(segment.id)))
            && override_of("opacity").is_none() && style.as_ref().is_some_and(|style| style.get("paint").is_some()));
    let shapes = [
        ("line", "inspectorView.roundLine"),
        ("squareLine", "inspectorView.squareLine"),
        ("circle", "inspectorView.whiteCircle"),
        ("circleFill", "inspectorView.filledCircle"),
        ("circleClear", "inspectorView.clearCircle"),
    ];
    let mut options: Vec<SelectOption> = shapes.iter().map(|(value, label)| SelectOption { value: Arc::from(*value), label: Label::key(label), disabled: false }).collect();
    if fixed {
        let label = if segment.prim == Prim::Image { "builderOutliner.image" } else { "inspectorView.text" };
        options.push(SelectOption { value: Arc::from(shape(segment.prim)), label: Label::key(label), disabled: false });
    }
    let shape_select = Row::Select(SelectRow {
        choice: Choice::SegmentShape,
        label: msg("inspectorView.shape"),
        description: msg("inspectorView.segmentShape"),
        value: Some(Arc::from(shape(segment.prim))),
        placeholder: None,
        options,
        disabled: fixed,
        span: true,
        bare: false,
    });
    let drawables = super::order::drawables(figure, object);
    let order = super::order::position(&drawables, super::order::DrawKind::Segment, joint).unwrap_or(1) as f64;
    let mut joint_rows = Vec::new();
    if !connector {
        let mut angle_row = number(PropertyKey::JointAngle, msg("inspectorView.angle"), angle, "°");
        angle_row.disabled = lock;
        joint_rows.push(Row::Number(angle_row));
        joint_rows.push(Row::Number(number(PropertyKey::JointLength, msg("inspectorView.length"), position, "px").range(0.0, f64::INFINITY)));
    }
    joint_rows.push(Row::Number(number(PropertyKey::JointBend, msg("inspectorView.bend"), bend, "°")));
    if !connector {
        joint_rows.push(Row::Switch(static_switch.clone()));
    }
    let mut sections = Vec::new();
    sections.extend(range_section(inputs.view));
    if let Some(part) = part {
        sections.push(
            section("connector", Some(Msg::new("inspectorView.connector").with("segment_id", f64::from(segment.id))), vec![Row::Segmented(SegmentedRow {
                segments: Segments::ConnectorPart,
                description: msg("inspectorView.connectorProperties"),
                value: if part == ConnectorPart::Slider { "slider" } else { "segment" },
                options: vec![("segment", msg("inspectorView.segment")), ("slider", msg("inspectorView.slider"))],
            })])
            .titled(true),
        );
    }
    if slider {
        let mut position_row = number(PropertyKey::JointLength, msg("inspectorView.position"), (position * 10000.0).round() / 100.0, "%").range(0.0, 100.0).described(msg("inspectorView.slidePosition"));
        position_row.precision = 2;
        position_row.disabled = true;
        sections.push(section("slider", Some(msg("inspectorView.slider")), vec![grid(vec![Row::Number(position_row), Row::Switch(static_switch)])]));
    } else {
        sections.push(section("joint", Some(msg("inspectorView.joint")), vec![grid(joint_rows)]));
        if ik_allowed(segment) {
            sections.push(ik_section(figure, object, segment));
        }
        let order_row = number(PropertyKey::SegmentZOrder, msg("inspectorView.order"), order, "").range(1.0, drawables.len() as f64).described(msg("inspectorView.drawOrder"));
        sections.push(section("style", Some(msg("inspectorView.style")), vec![grid(vec![Row::Number(width), Row::Color(colour), Row::Number(alpha), Row::Number(order_row), shape_select])]));
    }
    if two_tone && !slider {
        let mut rows = Vec::new();
        if let Some((rgb, a)) = segment.secondary {
            rows.push(grid(vec![
                Row::Color(ColorRow { paint_picker: false, disabled: false, target: ColorTarget::SegmentGradient, label: msg("inspectorView.colour"), description: Some(msg("inspectorView.secondaryColor")), paint: Paint::Solid(displayed_color(version, figure, object, rgb)), caption: None, mixed: false, span: false }),
                Row::Number(
                    number(PropertyKey::SegmentGradientOpacity, msg("inspectorView.secondaryOpacity"), override_of("gradientOpacity").map_or(pct_of_transparency(f64::from(a)), |opacity| opacity * 100.0), "%")
                        .range(0.0, 100.0)
                        .described(msg("inspectorView.secondaryColorOpacity")),
                ),
            ]));
        }
        let mut second = section("second-colour", Some(msg("inspectorView.secondColour")), rows).titled(secondary);
        second.switch = Some(SwitchRow { toggle: Toggle::SecondaryColor, label: msg("inspectorView.secondaryColor"), checked: secondary, disabled: false, tip: None, span: false });
        sections.push(second);
    }
    sections.push(section("figure", Some(msg("inspectorView.figure")), vec![grid(vec![layer_select(document, records, true)])]));
    // Build: the part's rig, last (`rigSections`), open while the part has one; a connector's Slider has none. Its rows are
    // Build's facts (`builder::rig::Panel`), which the slot stands for.
    if inputs.building && !slider {
        let title = segment.rig.as_ref().map_or("rigControls.rig", |rig| if rig.weighted.is_some() { "rigControls.weightedJoint" } else if rig.path.is_some() { "rigControls.angleDrivenPath" } else { "rigControls.rig" });
        sections.push(section("rig", Some(msg(title)), vec![Row::Slot(Slot::Rig)]).titled(segment.rig.is_some()));
    }
    Inspector {
        kind: Kind::Joint,
        target: Target { kind_label: Label::key("inspectorView.joint"), name: title, glyph: Some(if part.is_some() { "link" } else { "nodes" }), rename: None, selection: "joint" },
        scope: scope_line(inputs.view),
        library: false,
        quick: Some("joint"),
        sections,
    }
}

/// `rigIKAllowed`: a joint the rig derives (a connector, an angle lock or path, a weighted joint, a spatial skin) takes no IK.
fn ik_allowed(segment: &Segment) -> bool {
    segment.rig.as_ref().is_none_or(|rig| rig.connector.is_none() && rig.lock.is_none() && rig.path.is_none() && rig.weighted.is_none() && rig.spatial.is_none())
}

/// The joints an IK chain from `handle` can reach: its own and its parents' up to the root or a derived joint (`ikChain`),
/// at most 256.
fn ik_reach(figure: &Figure, handle: u32) -> u32 {
    let mut reach = 0;
    let mut at = Some(handle);
    let mut seen = Vec::new();
    while let Some(id) = at {
        let Some(segment) = figure.segments.iter().find(|segment| segment.id == id) else { break };
        if seen.contains(&id) || reach >= 256 || !ik_allowed(segment) {
            break;
        }
        seen.push(id);
        reach += 1;
        at = (segment.parent != id).then_some(segment.parent);
    }
    reach.max(1)
}

/// The joint's IK section (`ikSection` of `ik-view.mjs`): Use IK, and while it is on, Pinned and Stretch, the chain's
/// length, its bend direction and the target's rotation. Read from the pose's controller table (`_stykIK`).
fn ik_section(figure: &Figure, object: &Value, segment: &Segment) -> Section {
    let controller = object.path(&["_stykIK", &segment.id.to_string()]);
    let flag = |name: &str| controller.and_then(|c| c.get(name)).and_then(Value::as_bool).unwrap_or(false);
    let enabled = flag("enabled");
    let reach = ik_reach(figure, segment.id);
    let chain = controller.and_then(|c| num(c.get("chainLength"))).map_or(reach.min(2), |n| n.max(1.0) as u32);
    let bend = controller.and_then(|c| num(c.get("bendDirection"))).unwrap_or(0.0);
    let rotation = controller.and_then(|c| c.path(&["target", "rotation"])).and_then(Value::as_f64).unwrap_or(0.0);
    let toggle = |toggle: Toggle, label: &'static str, checked: bool, tip: &'static str| Row::Switch(SwitchRow { toggle, label: msg(label), checked, disabled: false, tip: Some(msg(tip)), span: false });
    let mut rows = vec![grid(vec![toggle(Toggle::IkEnabled, "ikView.useIk", enabled, "ikView.dragTheJointToMoveItsWholeChain")])];
    if enabled {
        let step = |length: u32, icon: &'static str, label: &'static str, disabled: bool| Button { action: Action::Panel(PanelAction::IkChain(length)), icon: Some(icon), label: msg(label), text: false, outline: false, tip: None, disabled, pressed: None };
        rows.push(grid(vec![toggle(Toggle::IkPinned, "ikView.pinned", flag("pinned"), "ikView.keepTheJointWhereItIsWhenThe"), toggle(Toggle::IkStretch, "ikView.stretch", flag("allowStretch"), "ikView.allowStretch")]));
        rows.push(Row::Stepper(StepperRow {
            field: number(PropertyKey::IkChain, msg("ikView.chain"), f64::from(chain), "").range(1.0, f64::from(reach)).described(msg("ikView.ikChainLength")),
            down: step(chain.saturating_sub(1).max(1), STEP_DOWN, "ikView.shorterChain", chain <= 1),
            up: step((chain + 1).min(reach), STEP_UP, "ikView.longerChain", chain >= reach),
        }));
        rows.push(Row::Segmented(SegmentedRow {
            segments: Segments::IkBend,
            description: msg("ikView.ikBendDirection"),
            value: if bend < 0.0 { "-1" } else if bend > 0.0 { "1" } else { "0" },
            options: vec![("-1", msg("ikView.left")), ("0", msg("ikView.both")), ("1", msg("ikView.right"))],
        }));
        rows.push(grid(vec![Row::Number(number(PropertyKey::IkRotation, msg("ikView.rotation"), (degrees(rotation) * 100.0).round() / 100.0, "°").described(msg("ikView.ikTargetRotation")))]));
    }
    section("ik", Some(msg("ikView.ik")), rows).titled(true)
}

/// A movieclip instance's sections (`movieclipSections`): Playback (how it plays, its first frame and speed, the frame on
/// show), Transform, Extend and Bake and export.
fn movieclip_sections(figure: &Figure, object: &Value, records: &Value, panel: &super::PanelState, tick: f64) -> Vec<Section> {
    let settings = object.get("_stykMovieclip");
    let mode = settings.and_then(|p| p.get("mode")).and_then(Value::as_str).unwrap_or("loop");
    let single = mode == "single";
    let offset = settings.and_then(|p| num(p.get("offset"))).unwrap_or(0.0);
    let speed = settings.and_then(|p| num(p.get("speed"))).unwrap_or(1.0);
    let duration = figure.movieclip.as_ref().map_or(1.0, |clip| clip.duration);
    let fps = figure.movieclip.as_ref().map_or(24.0, |clip| clip.document.fps).max(1.0);
    let modes = [("loop", "movieclipUi.loop"), ("hold", "movieclipUi.playOnceHold"), ("once", "movieclipUi.playOnceHide"), ("single", "movieclipUi.singleFrame")];
    let plays = Row::Select(SelectRow {
        choice: Choice::MovieclipMode,
        label: msg("movieclipUi.plays"),
        description: msg("movieclipUi.movieclipPlayback"),
        value: Some(Arc::from(mode)),
        placeholder: None,
        options: modes.iter().map(|(value, key)| SelectOption { value: Arc::from(*value), label: Label::key(key), disabled: false }).collect(),
        disabled: false,
        span: true,
        bare: false,
    });
    let mut speed_row = number(PropertyKey::MovieclipSpeed, msg("movieclipUi.speed"), speed, "×").range(0.001, 100.0).described(msg("movieclipUi.movieclipSpeed"));
    speed_row.disabled = single;
    let playback = section("playback", Some(msg("movieclipUi.playback")), vec![
        grid(vec![plays]),
        grid(vec![
            Row::Number(number(PropertyKey::MovieclipOffset, msg(if single { "movieclipUi.hold" } else { "movieclipUi.start" }), offset + 1.0, "").range(1.0, 10_000_001.0).described(msg(if single { "movieclipUi.movieclipHoldFrame" } else { "movieclipUi.movieclipStartFrame" }))),
            Row::Number(speed_row),
        ]),
        // The frame of the clip on show (`_movieclipSample`) and the scene's, then the clip's length.
        Row::Value { label: msg("movieclipUi.frame"), text: Label::plain(format!("{} / {duration}", object.get("_movieclipSample").and_then(Value::as_f64).map_or("—".to_string(), |sample| (sample.floor() + 1.0).min(duration).to_string()))) },
        Row::Meta(Msg::new("movieclipUi.scene2").with("scene", tick.floor() + 1.0)),
        Row::Meta(Msg::new("movieclipUi.durationSummary").with("frames", Msg::new("counts.frames").with("count", duration)).with("seconds", (duration / fps * 1000.0).round() / 1000.0).with("fps", fps)),
    ]);
    let angle = item_f64(object.get("angles"), 0).unwrap_or(0.0) - figure.segments.first().map_or(0.0, |segment| segment.angle);
    let transform = section("transform", Some(msg("movieclipUi.transform")), vec![grid(vec![
        Row::Number(number(PropertyKey::RootX, plain("X"), num(object.get("root_x")).unwrap_or(0.0), "px")),
        Row::Number(number(PropertyKey::RootY, plain("Y"), num(object.get("root_y")).unwrap_or(0.0), "px")),
        Row::Number(number(PropertyKey::Rotation, msg("movieclipUi.angle"), degrees(angle), "°")),
        Row::Number(number(PropertyKey::Scale, msg("movieclipUi.scale"), num(object.get("scale")).unwrap_or(1.0) * 100.0, "%").range(0.01, f64::INFINITY)),
        Row::Number(number(PropertyKey::FigureOpacity, msg("movieclipUi.opacity"), (1.0 - num(object.get("field28")).unwrap_or(0.0) / 255.0) * 100.0, "%").range(0.0, 100.0)),
        Row::Number(number(PropertyKey::FigureZOrder, msg("movieclipUi.zIndex"), num(object.get("_stykZIndex")).unwrap_or(0.0), "").range(-1_000_000.0, 1_000_000.0)),
    ])]);
    let _ = records;
    let outline = |command: CommandId, icon: Option<&'static str>, label: &'static str, tip: &'static str| button(command, icon, label).outline().tip(tip);
    // Extend: how many of the next keyframes, Add (off when none follows), how many follow, and the last Extend's message.
    let (later, message) = &panel.movieclip;
    let next = panel.next_keys.unwrap_or(1);
    let mut add = outline(CommandId::MovieclipExtend, Some("plus"), "movieclipUi.add", "movieclipUi.addThisClipToTheNextKeyframes");
    add.disabled = *later == 0;
    let step = |count: u32, icon: &'static str, label: &'static str, disabled: bool| Button { action: Action::Panel(PanelAction::MovieclipNextKeys(count)), icon: Some(icon), label: msg(label), text: false, outline: false, tip: None, disabled, pressed: None };
    let mut extend_rows = vec![
        Row::Stepper(StepperRow {
            field: number(PropertyKey::MovieclipNextKeys, msg("movieclipUi.nextKeys"), f64::from(next), "").range(1.0, 1_000_000.0).described(msg("movieclipUi.nextKeyframes")),
            down: step(next.saturating_sub(1).max(1), STEP_DOWN, "movieclipUi.nextKeys", next <= 1),
            up: step((next + 1).min(1_000_000), STEP_UP, "movieclipUi.nextKeys", next >= 1_000_000),
        }),
        Row::Actions(ActionsRow { label: None, items: vec![add] }),
        Row::Meta(Msg::new("movieclipUi.remainingKeys").with("count", f64::from(*later))),
    ];
    match message {
        Some(message) => extend_rows.push(Row::Meta(message.clone())),
        None if *later == 0 => extend_rows.push(Row::Meta(msg("movieclipUi.noLaterKeyframes"))),
        None => {}
    }
    let extend = section("extend", Some(msg("movieclipUi.extend")), extend_rows).titled(false);
    let scene = tick.floor() + 1.0;
    let mut break_apart = outline(CommandId::MovieclipBreak, None, "movieclipUi.breakApartFrame", "movieclipUi.replaceOnlySceneFrame");
    break_apart.tip = Some(Msg::new("movieclipUi.replaceOnlySceneFrame").with("scene", scene));
    let bake = section("bake", Some(msg("movieclipUi.bakeAndExport")), vec![Row::Actions(ActionsRow { label: None, items: vec![
        break_apart,
        outline(CommandId::MovieclipBake, None, "movieclipUi.bakeAnimation", "movieclipUi.bakeTheClipIntoTheScene"),
        outline(CommandId::MovieclipExport, None, "movieclipUi.exportMovieclip", "movieclipUi.exportTheClipStykmov"),
    ] })]).titled(false);
    vec![playback, transform, extend, bake]
}

/// A movieclip instance: its target and the movieclip chunk's sections.
fn movieclip(figure: &Figure, object: &Value, records: &Value, panel: &super::PanelState, tick: f64) -> Inspector {
    let name = if figure.name.is_empty() { Label::key("inspectorView.figure") } else { Label::plain(figure.name.as_str()) };
    Inspector {
        kind: Kind::Movieclip,
        // Renaming renames the movieclip itself (`movieclipTarget`): every instance shows the new name.
        target: Target { kind_label: Label::key("inspectorView.figure"), name, glyph: Some("frame"), rename: Some(Rename { target: RenameTarget::Movieclip, description: msg("movieclipUi.movieclipName"), tip: msg("movieclipUi.doubleClickToRenameTheMovieclip"), max_chars: Some(120) }), selection: "figure" },
        scope: None,
        library: false,
        quick: Some("movieclip"),
        sections: movieclip_sections(figure, object, records, panel, tick),
    }
}

/// A figure with a spatial origin: the spatial chunk's sections and its Placement.
fn spatial_rig(figure: &Figure, object: &Value) -> Inspector {
    let name = if figure.name.is_empty() { Label::key("inspectorView.figure") } else { Label::plain(figure.name.as_str()) };
    Inspector {
        kind: Kind::SpatialRig,
        target: Target { kind_label: Label::key("inspectorView.figure"), name, glyph: Some("person"), rename: Some(figure_rename()), selection: "figure" },
        scope: None,
        library: false,
        quick: Some("figure"),
        sections: vec![
            section("spatial", None, vec![Row::Slot(Slot::Spatial)]),
            section("placement", Some(msg("inspectorView.placement")), vec![grid(vec![
                Row::Number(number(PropertyKey::RootX, plain("X"), num(object.get("root_x")).unwrap_or(0.0), "px")),
                Row::Number(number(PropertyKey::RootY, plain("Y"), num(object.get("root_y")).unwrap_or(0.0), "px")),
                Row::Number(number(PropertyKey::Scale, msg("inspectorView.scale"), num(object.get("scale")).unwrap_or(1.0) * 100.0, "%").range(0.01, f64::INFINITY)),
            ])])
            .titled(true),
        ],
    }
}

/// A Draw tool: the panel's title names the tool; its options are the Draw chunk's.
fn drawing(tool: &'static str) -> Inspector {
    Inspector {
        kind: Kind::Drawing,
        target: Target { kind_label: Label::key("inspectorView.drawing"), name: Label::Msg(Msg::new("inspectorView.drawing")), glyph: Some(if tool.is_empty() { "brush" } else { tool }), rename: None, selection: "drawing" },
        scope: None,
        library: false,
        quick: None,
        sections: vec![section("drawing", None, vec![Row::Slot(Slot::DrawTools)])],
    }
}

/// What a colour row's picker opens with (`installColorPickers`' resolver in `src/app.mjs`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picked {
    pub paint: Paint2,
    pub gradients: bool,
    pub alpha: bool,
    /// The palette colour a swatch replaces (`entry.color`); its row (`targets`) is the facts lane's.
    pub from: Option<String>,
}

/// Every colour target the model shows, with the colour it shows.
fn color_targets(model: &Inspector) -> Vec<(ColorTarget, [u8; 3])> {
    fn walk(rows: &[Row], out: &mut Vec<(ColorTarget, [u8; 3])>) {
        for row in rows {
            match row {
                Row::Color(color) => out.push((color.target, match &color.paint {
                    Paint::Solid(rgb) => *rgb,
                    Paint::Gradient(paint) => paint.stops.first().map_or([0; 3], Stop::rgb),
                })),
                Row::Swatches { items, .. } => out.extend(items.iter().map(|item| (item.target, item.rgb))),
                Row::Group { head, rows, .. } => {
                    out.extend(head.swatch.iter().map(|swatch| (swatch.target, swatch.rgb)));
                    walk(rows, out);
                }
                Row::Grid { rows, .. } => walk(rows, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for section in &model.sections {
        walk(&section.rows, &mut out);
    }
    out
}

/// The paint each colour row's picker starts from, made with the model (once per build, never when a row is pressed):
/// the background's paint (its own colour override first), the figure's colour and opacity, the segment's displayed
/// paint, a two-tone's secondary colour, a fill's colour and opacity, a palette colour. A row starts from the colour
/// it shows, as today's picker starts from the field's value.
fn pickers(document: &Document, frame: &Value, model: &Inspector, lane: &super::Shown, object: Option<Value>) -> Vec<(ColorTarget, Picked)> {
    let mut targets = color_targets(model);
    // The background's picker also opens from outside the scene's row (today's breadcrumb, `crumb-background`).
    if !targets.iter().any(|(target, _)| *target == ColorTarget::Background) {
        targets.push((ColorTarget::Background, [0; 3]));
    }
    let records = facts::records(document);
    let version = num(records.get("version")).unwrap_or(0.0);
    let solid = |rgb: [u8; 3], opacity: f64, alpha: bool| Picked { paint: Paint2::solid(rgb, opacity), gradients: false, alpha, from: None };
    let selected = object.and_then(|object| Some((instance_figure(document, &object, lane)?, object)));
    let joint = facts::selection(document).joint;
    let mut out = Vec::new();
    for (target, shown) in targets {
        let picked = match (target, &selected) {
            (ColorTarget::Background, _) => {
                let background_id = num(frame.get("background_id"));
                let background = records.get("backgrounds").and_then(Value::elements).and_then(|items| items.iter().find(|item| num(item.get("background_id")) == background_id));
                let paint = match num(frame.get("_stykBackgroundColor")) {
                    Some(color) => {
                        let mut solid = styk_doc::Obj::new();
                        solid.set("kind", Value::Num(2.0));
                        solid.set("color", Value::Num(color));
                        Paint2::of_background(Some(&Value::object(solid)))
                    }
                    None => Paint2::of_background(background.as_ref()),
                };
                paint.ok().map(|paint| Picked { paint, gradients: true, alpha: true, from: None })
            }
            (_, None) => None,
            (ColorTarget::Figure, Some((_, object))) => Some(solid(shown, 1.0 - num(object.get("field28")).unwrap_or(0.0) / 255.0, true)),
            (ColorTarget::Segment, Some((figure, object))) => usize::try_from(joint).ok().and_then(|joint| figure.segments.get(joint)).map(|segment| Picked { paint: displayed_segment_paint(version, figure, object, segment), gradients: true, alpha: true, from: None }),
            // The secondary colour is a plain colour field: today's default picker, opaque, without gradients.
            (ColorTarget::SegmentGradient, Some((figure, object))) => usize::try_from(joint).ok().and_then(|joint| figure.segments.get(joint)).and_then(|segment| segment.secondary).map(|(rgb, _)| solid(displayed_color(version, figure, object, rgb), 1.0, false)),
            (ColorTarget::Polygon(index), Some((figure, object))) => figure.polyfills.get(index as usize).map(|polygon| solid(displayed_color(version, figure, object, polygon.rgb), polygon.alpha, true)),
            (ColorTarget::Palette(_), Some(_)) => Some(Picked { from: Some(facts::hex(shown)), ..solid(shown, 1.0, false) }),
            // An effect's paint is the VFX panel's, not the selection's.
            (ColorTarget::VfxPaint, _) => None,
        };
        out.extend(picked.map(|picked| (target, picked)));
    }
    out
}

/// The model while the frame on show and the document's views are being made on a worker: the last model with every
/// value read from the frame cleared and every control disabled, so nothing stale is shown as current or edited.
pub(crate) fn pending(model: &Inspector) -> Inspector {
    fn disable(rows: &mut [Row]) {
        for row in rows {
            match row {
                Row::Grid { rows: inner, .. } => disable(inner),
                Row::Group { head, rows: inner, .. } => {
                    if let Some(swatch) = head.swatch.as_mut() {
                        swatch.disabled = true;
                    }
                    head.actions.iter_mut().for_each(|action| action.disabled = true);
                    disable(inner);
                }
                Row::Swatches { items, .. } => items.iter_mut().for_each(|item| item.disabled = true),
                Row::Number(number) => number.pending = true,
                Row::Stepper(stepper) => {
                    stepper.field.pending = true;
                    stepper.down.disabled = true;
                    stepper.up.disabled = true;
                }
                Row::Select(select) => select.disabled = true,
                Row::Switch(switch) => switch.disabled = true,
                Row::Color(color) => color.disabled = true,
                Row::Text(text) => text.disabled = true,
                Row::Actions(actions) => actions.items.iter_mut().for_each(|item| item.disabled = true),
                Row::Pager { previous, next, .. } => {
                    previous.disabled = true;
                    next.disabled = true;
                }
                Row::Segmented(_) | Row::Value { .. } | Row::Meta(_) | Row::Caption(_) | Row::Slot(_) | Row::Item { .. } => {}
            }
        }
    }
    let mut model = model.clone();
    for section in &mut model.sections {
        section.actions.iter_mut().for_each(|action| action.disabled = true);
        if let Some(switch) = section.switch.as_mut() {
            switch.disabled = true;
        }
        disable(&mut section.rows);
    }
    model
}

/// Only instance-derived appearance waits for resolution. Pose, layer and project values
/// come directly from the authoritative record and keep their value and enabled state.
pub(crate) fn pending_derived(model: &Inspector) -> Inspector {
    fn rows(items: &mut [Row]) {
        for row in items {
            match row {
                Row::Grid { rows: inner, .. } => rows(inner),
                Row::Group { head, rows: inner, .. } => {
                    if let Some(swatch) = &mut head.swatch { swatch.disabled = true; }
                    rows(inner);
                }
                Row::Swatches { items, .. } => items.iter_mut().for_each(|item| item.disabled = true),
                Row::Color(color) if color.target != ColorTarget::Background => color.disabled = true,
                _ => {}
            }
        }
    }
    let mut model = model.clone();
    for section in &mut model.sections { rows(&mut section.rows); }
    model
}
