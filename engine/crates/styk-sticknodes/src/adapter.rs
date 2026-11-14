//! A decoded Stick Nodes file as the StykAnimate document the app opens (`src/sticknodes/adapter.mjs`, with the image and
//! movie-clip definitions of `media-authoring.mjs` and `movieclips.mjs`). Definitions and clip timelines stay shared;
//! source fields the editor does not use are kept as metadata.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use styk_doc::{Blob, Value};
use styk_math::{cos, hypot, sin};

use crate::color::{Color, alpha, rgb, rgb_number, rgb_value};
use crate::error::{Refusal, Result};
use crate::geometry::{self, Pose, clamp, js_max, js_min};
use crate::layout::{self, Field, Record};
use crate::nodes::{Figure, Kind, Node};
use crate::out::{arr, num, nums, obj, obj_indexed, obj_some, text, with};
use crate::project::{Document, SourceFormat, Frame, Instance, Run, SpriteKind};
use crate::{TextFigures, png};

const RAD: f64 = std::f64::consts::PI / 180.0;
const PI: f64 = std::f64::consts::PI;

/// `Math.round`.
fn round(x: f64) -> f64 {
    styk_doc::paint::js_round(x)
}

/// A number as JavaScript prints it.
pub(crate) fn js_number(value: f64) -> String {
    let mut out = Vec::new();
    styk_doc::format_number(value, &mut out);
    String::from_utf8(out).unwrap_or_default()
}

/// What the adapter returns for one file.
pub(crate) struct Converted {
    pub kind: &'static str,
    pub document: Value,
    pub warnings: Value,
    pub document_bytes: usize,
}

/// A paint (`paintFor`): `{type, angle, stops}`.
#[derive(Clone, Debug, PartialEq)]
struct Paint {
    kind: &'static str,
    angle: f64,
    stops: Vec<([u8; 3], f64)>,
}

impl Paint {
    fn solid(&self) -> bool {
        self.kind == "solid"
    }

    fn value(&self) -> Value {
        let stops = self
            .stops
            .iter()
            .enumerate()
            .map(|(i, (color, opacity))| obj(&[("offset", num(i as f64)), ("color", rgb_value(*color)), ("opacity", num(*opacity))]))
            .collect();
        obj(&[("type", text(self.kind)), ("angle", num(self.angle)), ("stops", arr(stops))])
    }
}

/// `paintFor(n, figure)`.
fn paint_for(n: &Node, figure_color: Color, build: i32) -> Paint {
    let mut a = if n.use_segment_color { n.color } else { figure_color };
    let mut b = n.gradient_color.unwrap_or(a);
    if n.reverse_gradient == Some(true) {
        std::mem::swap(&mut a, &mut b);
    }
    let gradient = n.use_gradient == Some(true);
    let mut stops = vec![(rgb(Some(a)), alpha(Some(a)))];
    if gradient {
        stops.push((rgb(Some(b)), alpha(Some(b))));
    }
    let kind = n.kind.unwrap_or(Kind::Root);
    let mut mode = n.gradient_mode.unwrap_or(1.0);
    if (build < 82 && matches!(kind, Kind::Circle | Kind::Ellipse | Kind::Polygon | Kind::FilledCircle)) || (build <= 100 && matches!(kind, Kind::Polygon | Kind::FilledCircle)) {
        mode = 2.0;
    }
    if build <= 108 && kind == Kind::Triangle {
        mode = 1.0;
    }
    Paint {
        kind: if gradient { if mode == 2.0 { "radial" } else { "linear" } } else { "solid" },
        angle: if mode == 0.0 { 90.0 } else { 0.0 },
        stops,
    }
}

/// The active shape fields of a source limb (`shapeFor`); most need just their kind.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shape {
    kind: &'static str,
    half_arc: bool,
    triangle_upside_down: bool,
    right_triangle_direction: Option<f64>,
    outline: Option<([u8; 3], f64)>,
    circle_is_hollow: bool,
    num_polygon_vertices: Option<f64>,
    trapezoid_top_thickness_ratio: Option<f64>,
    trapezoid_thickness: Option<(f64, f64)>,
    trapezoid_is_rounded_start: bool,
    trapezoid_is_rounded_end: bool,
    connector: Option<(f64, f64)>,
    sagitta: Option<f64>,
    curve_circulization: bool,
}

impl Shape {
    fn value(&self) -> Value {
        let yes = |on: bool| on.then_some(Value::Bool(true));
        obj_some(&[
            ("kind", Some(text(self.kind))),
            ("half_arc", yes(self.half_arc)),
            ("triangle_upside_down", yes(self.triangle_upside_down)),
            ("right_triangle_direction", self.right_triangle_direction.map(num)),
            ("use_circle_outline", yes(self.outline.is_some())),
            ("outline", self.outline.map(|(c, _)| rgb_value(c))),
            ("outlineAlpha", self.outline.map(|(_, a)| num(a))),
            ("circle_is_hollow", yes(self.circle_is_hollow)),
            ("num_polygon_vertices", self.num_polygon_vertices.map(num)),
            ("trapezoid_top_thickness_ratio", self.trapezoid_top_thickness_ratio.map(num)),
            ("trapezoid_thickness_start", self.trapezoid_thickness.map(|t| num(t.0))),
            ("trapezoid_thickness_end", self.trapezoid_thickness.map(|t| num(t.1))),
            ("trapezoid_is_rounded_start", yes(self.trapezoid_is_rounded_start)),
            ("trapezoid_is_rounded_end", yes(self.trapezoid_is_rounded_end)),
            ("drawRatio", self.connector.map(|c| num(c.0))),
            ("drawLength", self.connector.map(|c| num(c.1))),
            ("connector", self.connector.map(|_| Value::Bool(true))),
            ("sagitta", self.sagitta.map(num)),
            ("curve_circulization", yes(self.curve_circulization)),
        ])
    }
}

fn shape_for(n: &Node, p: &Pose) -> Shape {
    let kind = n.kind.unwrap_or(Kind::Root);
    let mut shape = Shape { kind: kind.name(), ..Shape::default() };
    let curved = matches!(kind, Kind::Segment | Kind::RoundedSegment | Kind::Trapezoid);
    if matches!(kind, Kind::Circle | Kind::Ellipse) && n.half_arc == Some(true) {
        shape.half_arc = true;
        shape.triangle_upside_down = n.triangle_upside_down == Some(true);
    }
    if kind == Kind::Triangle {
        shape.triangle_upside_down = n.triangle_upside_down == Some(true);
        shape.right_triangle_direction = n.right_triangle_direction.filter(|d| *d != 0.0);
    }
    if kind == Kind::Circle && n.use_circle_outline == Some(true) {
        shape.outline = Some((rgb(n.circle_outline_color), alpha(n.circle_outline_color)));
        shape.circle_is_hollow = n.circle_is_hollow == Some(true);
    }
    if matches!(kind, Kind::Polygon | Kind::FilledCircle) {
        shape.num_polygon_vertices = Some(clamp(n.num_polygon_vertices.unwrap_or(5.0), 3.0, 256.0));
    }
    if kind == Kind::Trapezoid {
        let ratio = n.trapezoid_top_thickness_ratio.unwrap_or(0.5);
        if ratio != 0.5 {
            shape.trapezoid_top_thickness_ratio = Some(ratio);
        }
        if ratio < 0.0 {
            shape.trapezoid_thickness = Some((
                n.trapezoid_thickness_start.unwrap_or(p.thickness) * p.scale,
                n.trapezoid_thickness_end.unwrap_or(p.thickness / 2.0) * p.scale,
            ));
        }
        shape.trapezoid_is_rounded_start = n.trapezoid_is_rounded_start == Some(true);
        shape.trapezoid_is_rounded_end = n.trapezoid_is_rounded_end == Some(true);
    }
    let logical = hypot(p.end.x - p.start.x, p.end.y - p.start.y);
    if n.connector.is_some() {
        shape.connector = Some((if logical > 1e-8 { p.length / logical } else { 0.0 }, p.length));
    }
    if let Some(sagitta) = n.segment_curve_radius.filter(|s| curved && *s != 0.0) {
        shape.sagitta = Some(sagitta * p.scale);
        shape.curve_circulization = n.curve_circulization == Some(true);
    }
    shape
}

/// A converted segment: what an instance's pose is compared against.
struct Segment {
    id: usize,
    color: [u8; 3],
    thickness: f64,
    transparency: f64,
    paint: Option<Paint>,
    shape: Shape,
}

struct Polygon {
    color: [u8; 3],
    alpha: f64,
}

/// A figure definition of the library (`convertedFigure`).
struct Converted2 {
    value: Value,
    angles: Vec<f64>,
    /// Source node id to handle (0 for the root).
    handles: HashMap<i32, usize>,
    /// The ids of the non-root nodes, in file order.
    nodes: Vec<i32>,
    segments: Vec<Segment>,
    polygons: Vec<Polygon>,
}

fn converted_figure(source: &Figure, index: usize, name: &str) -> Converted2 {
    let unit = Figure { scale: 1.0, ..source.clone() };
    let poses = geometry::layout(&unit, false);
    let nodes: Vec<&Node> = source.nodes.iter().filter(|n| n.parent.is_some()).collect();
    let mut handles: HashMap<i32, usize> = HashMap::with_capacity(nodes.len() + 1);
    handles.insert(source.nodes[0].id, 0);
    for (i, n) in nodes.iter().enumerate() {
        handles.insert(n.id, i + 1);
    }
    let mut segment_values = Vec::with_capacity(nodes.len());
    let mut segments = Vec::with_capacity(nodes.len());
    let mut angles = Vec::with_capacity(nodes.len());
    for (i, n) in nodes.iter().enumerate() {
        let p = &poses[&n.id];
        let paint = paint_for(n, source.color, source.build);
        let shape = shape_for(n, p);
        let kind = n.kind.unwrap_or(Kind::Root);
        let line = matches!(kind, Kind::Segment | Kind::RoundedSegment);
        let primitive = if line { if kind == Kind::Segment { 6.0 } else { 0.0 } } else { 3.0 };
        let transparency = round((1.0 - paint.stops[0].1) * 255.0);
        let angle = -p.angle * RAD;
        angles.push(angle);
        let solid = paint.solid();
        segment_values.push(obj_some(&[
            ("segment_id", Some(num((i + 1) as f64))),
            ("parent_id", Some(num(handles[&n.parent.unwrap()] as f64))),
            ("length", Some(num(hypot(p.end.x - p.start.x, p.end.y - p.start.y)))),
            ("angle_rad", Some(num(angle))),
            ("thickness", Some(num(p.thickness))),
            ("bend_rad", Some(num(0.0))),
            ("primitive_code", Some(num(primitive))),
            ("aux_code", Some(num(if n.is_static { 1.0 } else { 0.0 }))),
            ("flags", Some(num(primitive + if n.is_static { 256.0 } else { 0.0 }))),
            ("segment_kind", Some(text(if primitive == 6.0 { "squareLine" } else if primitive == 0.0 { "line" } else { "circleFill" }))),
            ("segment_type", Some(text(if line { "line" } else { "circle" }))),
            ("color_rgb", Some(rgb_value(paint.stops[0].0))),
            ("transparency", Some(num(transparency))),
            ("paint", (!solid).then(|| paint.value())),
            (
                "secondary",
                Some(if solid {
                    Value::Null
                } else {
                    obj(&[("rgb", rgb_value(paint.stops[1].0)), ("a", num(round((1.0 - paint.stops[1].1) * 255.0)))])
                }),
            ),
            ("visible", Some(Value::Bool(primitive != 0.0 || p.thickness > 0.01))),
            ("z_order", Some(num(n.id as f64))),
            ("_sticknodes", Some(shape.value())),
        ]));
        segments.push(Segment { id: i + 1, color: paint.stops[0].0, thickness: p.thickness, transparency, paint: (!solid).then_some(paint), shape });
    }
    let mut polygons = Vec::new();
    let polyfills: Vec<Value> = source
        .polyfills
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let color = if p.use_polyfill_color { p.color } else { source.color };
            polygons.push(Polygon { color: rgb(Some(color)), alpha: alpha(Some(color)) });
            let ids: Vec<f64> = std::iter::once(p.anchor).chain(p.attached.iter().copied()).map(|id| handles.get(&id).map_or(f64::NAN, |&h| h as f64)).collect();
            obj(&[
                ("polyfill_id", num((i + 1) as f64)),
                ("segment_ids", nums(&ids)),
                ("color_rgb", rgb_value(rgb(Some(color)))),
                ("color_alpha", num(alpha(Some(color)))),
                ("z_order", num(p.anchor as f64 - 0.1)),
            ])
        })
        .collect();
    let node_ids: Vec<f64> = nodes.iter().map(|n| n.id as f64).collect();
    let value = obj(&[
        ("figure_type_id", num((index + 1) as f64)),
        ("name", text(name)),
        ("segments", arr(segment_values)),
        ("segment_count", num(nodes.len() as f64)),
        ("polyfills", arr(polyfills)),
        ("image_assets", arr(Vec::new())),
        ("text_assets", arr(Vec::new())),
        (
            "_styk",
            obj(&[
                ("colorMode", text("segments")),
                ("sticknodes", obj(&[("version", num(source.version as f64)), ("build", num(source.build as f64)), ("nodeIds", nums(&node_ids))])),
            ]),
        ),
    ]);
    Converted2 { value, angles, handles, nodes: nodes.iter().map(|n| n.id).collect(), segments, polygons }
}

/// `legacyName(value, fallback)`: a Windows-ANSI-safe name for Pivot definitions, without a file extension.
fn legacy_name(value: &str, fallback: &str) -> String {
    let source = if value.is_empty() { fallback } else { value };
    let stripped = strip_extension(source);
    let mut name = String::new();
    for unit in stripped.encode_utf16() {
        let allowed = matches!(unit, 0x20..=0x7e | 0xa0..=0xff)
            && unit != 0x7f
            || matches!(
                unit,
                0x20ac | 0x201a | 0x0192 | 0x201e | 0x2026 | 0x2020 | 0x2021 | 0x02c6 | 0x2030 | 0x0160 | 0x2039 | 0x0152 | 0x017d | 0x2018 | 0x2019 | 0x201c | 0x201d | 0x2022 | 0x2013 | 0x2014 | 0x02dc | 0x2122 | 0x0161 | 0x203a | 0x0153 | 0x017e | 0x0178
            );
        name.push(if allowed { char::from_u32(unit as u32).unwrap_or('_') } else { '_' });
    }
    // `trim()`: of what is left, only spaces and no-break spaces are white space.
    let trimmed = name.trim_matches(|c| c == ' ' || c == '\u{a0}');
    let sliced: String = trimmed.chars().take(180).collect();
    if sliced.is_empty() { fallback.to_string() } else { sliced }
}

/// `.replace(/\.[a-z\d]{2,5}$/i, '')`.
fn strip_extension(name: &str) -> &str {
    let bytes = name.as_bytes();
    let run = bytes.iter().rev().take_while(|b| b.is_ascii_alphanumeric()).count();
    for k in (2..=5).rev() {
        if run >= k && bytes.len() > k && bytes[bytes.len() - k - 1] == b'.' {
            return &name[..name.len() - k - 1];
        }
    }
    name
}

fn data_url(png: Vec<u8>) -> Value {
    Value::Blob(Arc::new(Blob { prefix: Arc::from("data:image/png;base64,"), bytes: Arc::from(png) }))
}

/// `createImageFigure({dataUrl, width, height, name, figureTypeId})`.
fn image_figure(png: Vec<u8>, width: usize, height: usize, name: &str, id: usize) -> Result<Value> {
    dimensions(width, height)?;
    let anchor_start = ((width / 2) as f64, (height / 2) as f64);
    let anchor_length = js_max(1.0, (width as f64 / 2.0).ceil());
    let asset = obj(&[
        ("kind", text("image")),
        ("asset_index", num(0.0)),
        ("table_index", num(0.0)),
        ("mime_type", text("image/png")),
        ("width", num(width as f64)),
        ("height", num(height as f64)),
        ("data_url", data_url(png)),
        ("anchor_start", obj(&[("x", num(anchor_start.0)), ("y", num(anchor_start.1))])),
        ("anchor_end", obj(&[("x", num(anchor_start.0 + anchor_length)), ("y", num(anchor_start.1))])),
        ("anchor_length", num(anchor_length)),
        ("anchor_angle_rad", num(0.0)),
    ]);
    let segment = obj(&[
        ("segment_id", num(1.0)),
        ("parent_id", num(0.0)),
        ("length", num(anchor_length)),
        ("angle_rad", num(0.0)),
        ("thickness", num(0.0)),
        ("bend_rad", num(0.0)),
        ("primitive_code", num(2.0)),
        ("aux_code", num(0.0)),
        ("flags", num(2.0)),
        ("segment_type", text("image")),
        ("segment_kind", text("image")),
        ("color_rgb", nums(&[0.0, 0.0, 0.0])),
        ("transparency", num(0.0)),
        ("extra_u16", num(0.0)),
        ("extra_u8_a", num(0.0)),
        ("extra_u8_b", num(0.0)),
        ("extra", nums(&[0.0, 0.0, 0.0])),
        ("visible", Value::Bool(true)),
        ("z_order", num(1.0)),
    ]);
    Ok(obj(&[
        ("figure_type_id", num(id as f64)),
        ("name", text(&legacy_name(name, "Sprite"))),
        ("segment_count", num(1.0)),
        ("segments", arr(vec![segment])),
        ("polyfills", arr(Vec::new())),
        ("image_assets", arr(vec![asset])),
        ("text_assets", arr(Vec::new())),
        ("_styk", obj(&[("sourceName", text(name))])),
    ]))
}

/// The picture limits of `createImageFigure` and `createImageBackground` (64 million pixels).
fn dimensions(width: usize, height: usize) -> Result<()> {
    if width == 0 || height == 0 || width * height > 64_000_000 {
        return Err(Refusal::Message {
            key: "errors.mediaAuthoring.imageDimensionsMustBePositiveAndContainAt".into(),
            params: vec![("value".into(), "64,000,000".into())],
            text: "Image dimensions must be positive and contain at most 64,000,000 pixels.".into(),
        });
    }
    Ok(())
}

/// `movieclipFigure(id, name, document, {duration, pivot: {x: 960, y: 540}})`, its document filled in later.
fn movieclip_figure(id: usize, name: &str, document: Value, duration: f64, import: Option<Value>) -> Value {
    let segment = obj(&[
        ("segment_id", num(1.0)),
        ("parent_id", num(0.0)),
        ("length", num(40.0)),
        ("angle_rad", num(0.0)),
        ("thickness", num(0.0)),
        ("bend_rad", num(0.0)),
        ("primitive_code", num(0.0)),
        ("aux_code", num(0.0)),
        ("flags", num(0.0)),
        ("segment_type", text("line")),
        ("segment_kind", text("line")),
        ("color_rgb", nums(&[0.0, 0.0, 0.0])),
        ("transparency", num(0.0)),
        ("visible", Value::Bool(false)),
        ("z_order", num(1.0)),
    ]);
    let movieclip = obj(&[
        ("version", num(1.0)),
        ("document", document),
        ("duration", num(duration)),
        ("sourceStart", num(0.0)),
        ("pivot", obj(&[("x", num(960.0)), ("y", num(540.0))])),
    ]);
    let styk = match import {
        Some(import) => obj(&[("movieclip", movieclip), ("sticknodesImport", import)]),
        None => obj(&[("movieclip", movieclip)]),
    };
    obj(&[
        ("figure_type_id", num(id as f64)),
        ("name", text(name)),
        ("segment_count", num(1.0)),
        ("segments", arr(vec![segment])),
        ("polyfills", arr(Vec::new())),
        ("image_assets", arr(Vec::new())),
        ("text_assets", arr(Vec::new())),
        ("_styk", styk),
    ])
}

fn default_camera() -> Value {
    obj(&[("is_default", Value::Bool(true)), ("x", num(0.0)), ("y", num(0.0)), ("scale", num(1.0)), ("angle_rad", num(0.0))])
}

/// An object of a frame (`nativeObject`), with the keys the adapter adds after it.
#[derive(Clone)]
struct Object {
    unique_id: f64,
    figure_type_id: f64,
    root_x: f64,
    root_y: f64,
    scale: f64,
    color_override_raw: f64,
    field28: f64,
    angles: Vec<f64>,
    len_flag: f64,
    lengths: Vec<f64>,
    join: Option<(usize, usize)>,
    style: Option<Value>,
    shapes: Option<Value>,
    image_text_flags: Option<f64>,
    movieclip: Option<Value>,
    sprite: Option<Value>,
    /// `_styk`: locked, and the source style, and an offset join kept as metadata.
    styk: Option<(bool, Value, Option<Value>)>,
}

impl Object {
    fn new(figure_type_id: f64, unique_id: f64, x: f64, y: f64, angles: Vec<f64>) -> Object {
        Object {
            unique_id,
            figure_type_id,
            root_x: x,
            root_y: y,
            scale: 1.0,
            color_override_raw: 0.0,
            field28: 0.0,
            angles,
            len_flag: 0.0,
            lengths: Vec::new(),
            join: None,
            style: None,
            shapes: None,
            image_text_flags: None,
            movieclip: None,
            sprite: None,
            styk: None,
        }
    }

    fn value(&self, slot: usize) -> Value {
        let join = match self.join {
            Some((slot, handle)) => obj(&[("target_object_slot", num(slot as f64)), ("target_handle_id", num(handle as f64))]),
            None => Value::Null,
        };
        let styk = self.styk.as_ref().map(|(locked, style, join)| {
            let mut sticknodes = vec![("style", style.clone())];
            if let Some(join) = join {
                sticknodes.push(("join", join.clone()));
            }
            let sticknodes = obj(&sticknodes);
            if *locked { obj(&[("locked", Value::Bool(true)), ("sticknodes", sticknodes)]) } else { obj(&[("sticknodes", sticknodes)]) }
        });
        obj_some(&[
            ("object_slot", Some(num(slot as f64))),
            ("unique_id", Some(num(self.unique_id))),
            ("figure_type_id", Some(num(self.figure_type_id))),
            ("root_x", Some(num(self.root_x))),
            ("root_y", Some(num(self.root_y))),
            ("scale", Some(num(self.scale))),
            ("color_override_raw", Some(num(self.color_override_raw))),
            ("field28", Some(num(self.field28))),
            ("angles", Some(nums(&self.angles))),
            ("len_flag", Some(num(self.len_flag))),
            ("lengths", Some(nums(&self.lengths))),
            ("bend_flag", Some(num(0.0))),
            ("bends", Some(nums(&[]))),
            ("join", Some(join)),
            ("_stykStyle", self.style.clone()),
            ("_sticknodesShapes", self.shapes.clone()),
            ("image_text_flags", self.image_text_flags.map(num)),
            ("_stykMovieclip", self.movieclip.clone()),
            ("_sticknodesSprite", self.sprite.clone()),
            ("_styk", styk),
        ])
    }
}

/// A converted frame before it becomes a document keyframe (`nativeFrame` and what the adapter sets on it).
struct Keyframe {
    duration: f64,
    background: f64,
    camera: Value,
    objects: Value,
    order: Value,
    unique_ids: Value,
    interpolation: &'static str,
    source: Option<Value>,
}

impl Keyframe {
    fn empty() -> Keyframe {
        Keyframe {
            duration: 1.0,
            background: 0.0,
            camera: default_camera(),
            objects: arr(Vec::new()),
            order: nums(&[]),
            unique_ids: nums(&[]),
            interpolation: "",
            source: None,
        }
    }

    fn value(&self) -> Value {
        let styk = (!self.interpolation.is_empty()).then(|| obj(&[("easing", obj(&[("interpolation", text(self.interpolation))]))]));
        obj_some(&[
            ("duration_raw", Some(num(self.duration))),
            ("background_id", Some(num(self.background))),
            ("background_id_b", Some(num(0.0))),
            ("background_mix", Some(num(0.0))),
            ("camera", Some(self.camera.clone())),
            ("objects", Some(self.objects.clone())),
            ("object_draw_order", Some(self.order.clone())),
            ("object_draw_order_unique_ids", Some(self.unique_ids.clone())),
            ("_styk", styk),
            ("_sticknodesFrame", self.source.clone()),
        ])
    }

    fn with_duration(&self, duration: f64, interpolation: &'static str) -> Keyframe {
        Keyframe {
            duration,
            background: self.background,
            camera: self.camera.clone(),
            objects: self.objects.clone(),
            order: self.order.clone(),
            unique_ids: self.unique_ids.clone(),
            interpolation,
            source: self.source.clone(),
        }
    }
}

/// `nativeDocument(name, fps, figures, frames)`.
fn native_document(name: &str, fps: f64, figures: Value, backgrounds: Value, keyframes: Value, sticknodes: Option<Value>) -> Value {
    let mut styk = vec![("format", text("StykAnimate")), ("format_version", num(1.0)), ("name", text(name))];
    if let Some(sticknodes) = sticknodes {
        styk.push(("sticknodes", sticknodes));
    }
    obj(&[
        ("version", num(5.0)),
        ("canvas_width", num(1920.0)),
        ("canvas_height", num(1080.0)),
        ("fps", num(fps)),
        ("auto_easing", Value::Bool(false)),
        ("auto_easing_disabled_raw", num(1.0)),
        ("auto_easing_source", text("file")),
        ("figure_types", figures),
        ("backgrounds", backgrounds),
        ("keyframes", keyframes),
        ("_styk", obj(&styk)),
    ])
}

/// How a timeline's settings read (`settings` of `tweenTicks`, `holdTicks`): a project's header, or a clip.
#[derive(Clone, Copy)]
struct Timing {
    auto_tween: bool,
    tween_count: f64,
    fps: f64,
}

fn tween_ticks(frame: &Frame, t: Timing) -> f64 {
    let s = frame.settings.as_ref();
    let tweened = s.and_then(|s| match s.get("isTweened") {
        Some(Field::Bool(b)) => Some(*b),
        _ => None,
    });
    if t.auto_tween && tweened.unwrap_or(true) {
        let frames = if s.is_some_and(|s| s.truthy("slowMotion")) { s.and_then(|s| s.num("slowMotionTweenFrames")).unwrap_or(f64::NAN) } else { t.tween_count };
        js_max(0.0, frames)
    } else {
        0.0
    }
}

fn hold_ticks(frame: &Frame, t: Timing) -> f64 {
    match &frame.settings {
        Some(s) if s.truthy("isDelayed") => js_max(1.0, (s.num("delaySeconds").unwrap_or(0.0) * t.fps - 1e-5).ceil()),
        _ => 1.0,
    }
}

fn durations(frames: &[Frame], t: Timing) -> Vec<f64> {
    frames
        .iter()
        .enumerate()
        .map(|(i, frame)| clamp(hold_ticks(frame, t) + if i + 1 < frames.len() { tween_ticks(frame, t) } else { 0.0 }, 1.0, 65535.0))
        .collect()
}

/// JavaScript's `String.prototype.trim()` white space.
fn js_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

/// `text.slice(0, n)` in UTF-16 units; half of a pair left at the end becomes U+FFFD, as the engine reads it.
fn slice_utf16(text: &str, n: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(n).collect();
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
}

struct Warnings(Vec<(&'static str, String)>);

impl Warnings {
    /// `warnings.set(code, message)`: a code keeps its first place and its latest message.
    fn warn(&mut self, code: &'static str, message: impl Into<String>) {
        let message = message.into();
        match self.0.iter_mut().find(|(c, _)| *c == code) {
            Some(slot) => slot.1 = message,
            None => self.0.push((code, message)),
        }
    }

    fn value(&self) -> Value {
        arr(self.0.iter().map(|(code, message)| obj(&[("code", text(code)), ("message", text(message))])).collect())
    }
}

struct Adapter<'d, 't> {
    doc: &'d Document,
    text: &'t mut dyn TextFigures,
    warnings: Warnings,
    figures: Vec<Converted2>,
    /// Every definition, in the order the document lists them, by figure type id.
    definitions: Vec<(usize, DefinitionKind)>,
    /// Picture figures by sprite index.
    sprite_figures: HashMap<usize, (usize, Value)>,
    /// Movie-clip figure type ids by clip index.
    clip_ids: Vec<usize>,
    clip_starts: Vec<Vec<f64>>,
    text_figures: HashMap<(String, i64), (usize, f64)>,
    text_values: Vec<Value>,
    next_type: usize,
    backgrounds: Vec<Value>,
    background_ids: HashMap<(u32, u32, bool), usize>,
    legacy_background: usize,
}

#[derive(Clone, Copy)]
enum DefinitionKind {
    Figure(usize),
    Sprite(usize),
    Clip(usize),
    Text(usize),
}

struct Timeline {
    keyframes: Vec<Keyframe>,
    used: HashSet<usize>,
}

impl<'d, 't> Adapter<'d, 't> {
    /// `background(frame)`: the legacy picture, or a colour background shared by equal frames.
    fn background(&mut self, frame: &Frame) -> f64 {
        let Some(f) = &frame.settings else { return 0.0 };
        if self.legacy_background != 0 && !matches!(f.get("useImageBackground"), Some(Field::Bool(false))) {
            return self.legacy_background as f64;
        }
        let argb = |c: Option<Color>| c.map_or(0xffff_ffff, |c| (c.a as u32) << 24 | (c.r as u32) << 16 | (c.g as u32) << 8 | c.b as u32);
        let (color_a, color_b) = (argb(f.color("backgroundColor")), argb(f.color("backgroundGradientColor")));
        let gradient = f.truthy("useGradient");
        let key = (color_a, color_b, gradient);
        if let Some(&id) = self.background_ids.get(&key) {
            return id as f64;
        }
        let id = self.backgrounds.len() + 1;
        self.backgrounds.push(obj(&[
            ("background_id", num(id as f64)),
            ("kind", num(if gradient { 3.0 } else { 2.0 })),
            ("color", num(color_a as f64)),
            ("color_a", num(color_a as f64)),
            ("color_b", num(color_b as f64)),
            ("x1", num(0.5)),
            ("y1", num(0.0)),
            ("x2", num(0.5)),
            ("y2", num(1.0)),
        ]));
        self.background_ids.insert(key, id);
        id as f64
    }

    /// `textFigure(t)`: one definition per text and font, the font's missing glyphs shown as `?`.
    fn text_figure(&mut self, t: &Record) -> Result<(usize, f64)> {
        let source = t.text("text").unwrap_or("");
        let font_index = t.num("fontIndex").unwrap_or(0.0) as i64;
        let key = (source.to_string(), font_index);
        if let Some(found) = self.text_figures.get(&key) {
            return Ok(*found);
        }
        let mut shown = String::with_capacity(source.len());
        for c in source.chars() {
            let keep = c == '\n' || c == '\r' || ((c as u32) <= 0xffff && self.text.has_glyph(c)?);
            shown.push(if keep { c } else { '?' });
        }
        let shown: String = shown.chars().take(16000).collect();
        if shown != source {
            self.warnings.warn("TEXT_GLYPHS", "Unavailable font glyphs use question-mark placeholders; the original text is preserved in asset metadata.");
        }
        let id = self.next_type;
        self.next_type += 1;
        let figure = self.text.figure(&shown, &slice_utf16(source, 50), id as u32)?;
        let styk = figure.get("_styk").cloned().unwrap_or_else(|| obj(&[]));
        let styk = with(&styk, "sticknodesText", obj(&[("text", text(source)), ("fontIndex", num(font_index as f64))]));
        let figure = with(&figure, "_styk", styk);
        let length = figure.path(&["segments"]).and_then(|s| s.item(0)).and_then(|s| s.get("length").and_then(Value::as_f64)).unwrap_or(f64::NAN);
        self.definitions.push((id, DefinitionKind::Text(self.text_values.len())));
        self.text_values.push(figure);
        self.text_figures.insert(key, (id, length));
        self.warnings.warn("TEXT_FONT", "Text remains editable with bundled Noto Sans outlines; the original Stick Nodes font metrics may differ.");
        Ok((id, length))
    }

    /// `framesFor(frames, settings, durations)`.
    fn frames_for(&mut self, frames: &[Frame], t: Timing, durs: &[f64], run: &mut Run) -> Result<Timeline> {
        let mut result: Vec<Keyframe> = Vec::new();
        let mut used = HashSet::new();
        let mut text_ids: HashMap<i64, f64> = HashMap::new();
        let mut tick = 0.0;
        let mut next_text_id = 1.0f64;
        for frame in frames {
            for instance in &frame.instances {
                next_text_id = js_max(next_text_id, instance.id() + 1.0);
            }
        }
        for (frame_index, frame) in frames.iter().enumerate() {
            run.check()?;
            let mut objects: Vec<Object> = Vec::new();
            let mut source_slots: HashMap<usize, usize> = HashMap::new();
            for (source_slot, instance) in frame.instances.iter().enumerate() {
                let Some(mut object) = self.instance_object(instance, tick)? else { continue };
                let style = instance.style().cloned().unwrap_or_default();
                object.field28 = round((1.0 - clamp(style.num("opacity").unwrap_or(1.0), 0.0, 1.0)) * 255.0);
                object.styk = Some((instance.fields.truthy("isLocked"), style.compact(), None));
                if style.truthy("blur") || style.truthy("glow") || style.truthy("motionBlur") || style.num("pixelation").is_some_and(|p| p > 1.0) || style.truthy("dropShadowAlpha") {
                    self.warnings.warn("EFFECTS", "Some Stick Nodes GPU effects differ; source effect settings remain recorded in import metadata.");
                }
                used.insert(object.figure_type_id as usize);
                source_slots.insert(source_slot, objects.len());
                objects.push(object);
            }
            for join in &frame.joins {
                let (Some(&child), Some(&parent)) = (source_slots.get(&(join.child as usize)), source_slots.get(&join.parent_index)) else { continue };
                let pi = &frame.instances[join.parent_index];
                let handle = if pi.ty == 0 { self.figures[pi.asset].handles.get(&join.node_id).copied() } else { Some(0) };
                let Some(handle) = handle else { continue };
                let (x, y) = if handle == 0 {
                    (pi.num("x"), 1080.0 - pi.num("y"))
                } else {
                    let posed = self.doc.posed_figure(pi);
                    let end = geometry::layout(&posed, true)[&join.node_id].end;
                    (pi.num("x") + end.x, 1080.0 - pi.num("y") + end.y)
                };
                let child_object = &mut objects[child];
                if hypot(child_object.root_x - x, child_object.root_y - y) < 0.1 {
                    child_object.join = Some((parent, handle));
                } else {
                    let compact = obj(&[
                        ("child", num(join.child as f64)),
                        ("parentId", num(join.parent_id as f64)),
                        ("parentIndex", num(join.parent_index as f64)),
                        ("nodeId", num(join.node_id as f64)),
                        ("relativeRotation", join.relative_rotation.map_or(Value::Null, num)),
                    ]);
                    if let Some(styk) = child_object.styk.as_mut() {
                        styk.2 = Some(compact);
                    }
                    self.warnings.warn("JOIN_OFFSETS", "Offset attachments keep their stored poses. Reattach them with StykAnimate joints to author new attachment motion.");
                }
            }
            for (text_index, t) in frame.texts.iter().enumerate() {
                if t.text("text").is_none_or(|s| s.trim_matches(js_space).is_empty()) {
                    continue;
                }
                let key = t.num("id").map_or(text_index as i64, |id| id as i64);
                let unique = *text_ids.entry(key).or_insert_with(|| {
                    let id = next_text_id;
                    next_text_id += 1.0;
                    id
                });
                let (figure_type_id, width) = self.text_figure(t)?;
                let mut o = Object::new(figure_type_id as f64, unique, t.num("x").unwrap_or(0.0), 1080.0 - t.num("y").unwrap_or(0.0), Vec::new());
                o.scale = js_max(0.0, t.num("scale").unwrap_or(f64::NAN));
                let angle = -t.num("rotation").unwrap_or(0.0) * RAD;
                o.angles = vec![angle];
                let c = t.color("color");
                let (r, g, b) = c.map_or((0, 0, 0), |c| (c.r as u32, c.g as u32, c.b as u32));
                o.color_override_raw = (0xff00_0000u32 | b << 16 | g << 8 | r) as f64;
                o.field28 = round((1.0 - clamp(t.num("opacity").unwrap_or(1.0), 0.0, 1.0)) * 255.0);
                let w = width * o.scale;
                let align = t.num("align").unwrap_or(f64::NAN);
                if align != 8.0 {
                    let shift = if align == 16.0 { w } else { w / 2.0 };
                    o.root_x -= shift * cos(angle);
                    o.root_y -= shift * sin(angle);
                }
                used.insert(figure_type_id);
                objects.push(o);
            }
            let n = durs[frame_index];
            let tweens = if frame_index + 1 < frames.len() { tween_ticks(frame, t) } else { 0.0 };
            let settings = frame.settings.as_ref();
            let ease_in = settings.is_some_and(|s| s.truthy("easeIn"));
            let ease_out = settings.is_some_and(|s| s.truthy("easeOut"));
            let interpolation = if tweens != 0.0 {
                if ease_in && ease_out {
                    "bezier"
                } else if ease_in {
                    "ease-in"
                } else if ease_out {
                    "ease-out"
                } else {
                    "linear"
                }
            } else {
                "constant"
            };
            let values: Vec<Value> = objects.iter().enumerate().map(|(slot, o)| o.value(slot)).collect();
            let mut out = Keyframe {
                duration: n,
                background: self.background(frame),
                camera: default_camera(),
                order: nums(&(0..objects.len()).map(|i| i as f64).collect::<Vec<_>>()),
                unique_ids: nums(&objects.iter().map(|o| o.unique_id).collect::<Vec<_>>()),
                objects: arr(values),
                interpolation,
                source: None,
            };
            if let Some(c) = &frame.camera {
                let zoom = c.num("zoom").unwrap_or(f64::NAN);
                let z = if zoom > 0.0 { zoom } else { 1.0 };
                let (x, y) = (c.num("x").unwrap_or(f64::NAN), c.num("y").unwrap_or(f64::NAN));
                out.camera = obj(&[
                    ("is_default", Value::Bool(false)),
                    ("x", num(x + 960.0 / z - 960.0)),
                    ("y", num(540.0 - y - 540.0 / z)),
                    ("scale", num(1.0 / z)),
                    ("angle_rad", num(-c.num("rotation").unwrap_or(0.0) * RAD)),
                ]);
                if c.truthy("wobbleXY") || c.truthy("wobbleRotation") || c.truthy("wobbleScale") || !c.list("bindings").is_empty() {
                    self.warnings.warn("CAMERA_DYNAMICS", "Camera position, zoom and rotation are imported; procedural wobble and tracking bindings are retained as metadata.");
                }
            }
            if let Some(s) = settings {
                let camera = frame.camera.as_ref().map_or(Value::Null, Record::compact);
                out.source = Some(obj(&[("settings", s.compact()), ("camera", camera)]));
                if s.truthy("repeating") {
                    self.warnings.warn("REPEATS", "Source repeat-loop settings are retained; native repeat-loop control flow is not expanded during import.");
                }
            }
            let hold = js_min(n, hold_ticks(frame, t));
            if tweens != 0.0 && hold > 1.0 {
                result.push(out.with_duration(hold - 1.0, "constant"));
                out.duration = n - hold + 1.0;
            }
            result.push(out);
            tick += n;
            if result.len() % 16 == 0 {
                (run.progress)("Converting stored animation frames", 0.65);
            }
        }
        // Pivot's final key has one tick: a terminal hold keeps the source duration without a copy per delayed frame.
        if let Some(last) = result.last_mut()
            && last.duration > 1.0
        {
            last.duration -= 1.0;
            let copy = last.with_duration(1.0, last.interpolation);
            result.push(copy);
        }
        Ok(Timeline { keyframes: result, used })
    }

    /// The object an instance of a frame becomes, without the fields every kind shares; `None` for an empty sprite group.
    fn instance_object(&mut self, instance: &Instance, tick: f64) -> Result<Option<Object>> {
        let (x, y) = (instance.num("x"), 1080.0 - instance.num("y"));
        let id = instance.id();
        Ok(Some(match instance.ty {
            0 => {
                let info = &self.figures[instance.asset];
                let posed = self.doc.posed_figure(instance);
                let unit = Figure { scale: 1.0, ..posed.clone() };
                let layout = geometry::layout(&unit, true);
                let by_id: HashMap<i32, &Node> = posed.nodes.iter().map(|n| (n.id, n)).collect();
                let scale = instance.num("scale");
                let mut object = Object::new((instance.asset + 1) as f64, id, x, y, Vec::new());
                object.scale = scale.abs();
                object.len_flag = 1.0;
                let mut styles: Vec<(String, Value)> = Vec::new();
                let mut shapes: Vec<(String, Value)> = Vec::new();
                let definition_build = self.doc.figures[instance.asset].figure.build;
                for (i, node_id) in info.nodes.iter().enumerate() {
                    let n = by_id[node_id];
                    let p = &layout[node_id];
                    let s = &info.segments[i];
                    let paint = paint_for(n, posed.color, definition_build);
                    object.lengths.push(hypot(p.end.x - p.start.x, p.end.y - p.start.y));
                    object.angles.push(-p.angle * RAD + if scale < 0.0 { PI } else { 0.0 });
                    let color = if n.use_segment_color { n.color } else { posed.color };
                    let mut style: Vec<(&'static str, Value)> = Vec::new();
                    if rgb(Some(color)) != s.color {
                        style.push(("color", num(rgb_number(Some(color)))));
                    }
                    if (p.thickness - s.thickness).abs() > 1e-7 {
                        style.push(("thickness", num(p.thickness)));
                    }
                    if (alpha(Some(color)) - (1.0 - s.transparency / 255.0)).abs() > 1e-7 {
                        style.push(("opacity", num(alpha(Some(color)))));
                    }
                    if (n.use_gradient == Some(true) || s.paint.is_some()) && Some(&paint) != s.paint.as_ref() {
                        style.push(("paint", paint.value()));
                    }
                    if !style.is_empty() {
                        styles.push((s.id.to_string(), obj(&style)));
                    }
                    let shape = shape_for(n, p);
                    if shape != s.shape {
                        shapes.push((s.id.to_string(), shape.value()));
                    }
                }
                let mut polygons: Vec<(String, Value)> = Vec::new();
                for (i, p) in posed.polyfills.iter().enumerate() {
                    let color = if p.use_polyfill_color { p.color } else { posed.color };
                    let b = &info.polygons[i];
                    if rgb(Some(color)) != b.color || alpha(Some(color)) != b.alpha {
                        polygons.push(((i + 1).to_string(), obj(&[("color", num(rgb_number(Some(color)))), ("opacity", num(alpha(Some(color))))])));
                    }
                }
                if !styles.is_empty() || !polygons.is_empty() {
                    let mut style = Vec::new();
                    if !styles.is_empty() {
                        style.push(("segments", obj_indexed(styles)));
                    }
                    if !polygons.is_empty() {
                        style.push(("polygons", obj_indexed(polygons)));
                    }
                    object.style = Some(obj(&style));
                }
                if !shapes.is_empty() {
                    object.shapes = Some(obj_indexed(shapes));
                }
                object
            }
            1 => {
                let figure = self.clip_ids[instance.asset];
                let flip_x = if instance.num("flipX") < 0.0 { -1.0 } else { 1.0 };
                let flip_y = if instance.num("flipY") < 0.0 { -1.0 } else { 1.0 };
                let mut object = Object::new(figure as f64, id, x, y, Vec::new());
                object.scale = instance.num("scale").abs();
                let rotation = instance.num("rotation") + instance.num("secondaryRotation");
                object.angles = vec![-rotation * RAD + if flip_x < 0.0 { PI } else { 0.0 }];
                object.image_text_flags = Some(if flip_x != flip_y { 1.0 } else { 0.0 });
                let cursor = instance.num("currentFrameIndex");
                let offset = self.clip_starts[instance.asset].get(cursor as usize).copied().unwrap_or(0.0);
                let mode = match instance.num("playMode") {
                    0.0 => "single",
                    1.0 => "hold",
                    _ => "loop",
                };
                object.movieclip = Some(obj(&[
                    ("start", num(tick)),
                    ("end", Value::Null),
                    ("offset", num(offset)),
                    ("speed", num(1.0)),
                    ("mode", text(mode)),
                ]));
                object
            }
            _ => {
                let mut index = instance.asset;
                if let SpriteKind::Group { members } = &self.doc.sprites[index].kind {
                    if members.is_empty() {
                        return Ok(None);
                    }
                    index = members[instance.num("groupFrame") as usize];
                }
                let figure = self.sprite_figures[&index].0;
                let mut object = Object::new(figure as f64, id, x, y, Vec::new());
                let (sx, sy) = (instance.fields.num("scaleX").unwrap_or(1.0), instance.fields.num("scaleY").unwrap_or(1.0));
                let sign = |v: f64| if v == 0.0 || v > 0.0 { 1.0 } else { -1.0 };
                let fx = if instance.fields.truthy("flipX") { -1.0 } else { 1.0 } * sign(sx);
                let fy = if instance.fields.truthy("flipY") { -1.0 } else { 1.0 } * sign(sy);
                object.scale = sx.abs();
                object.angles = vec![-instance.fields.num("rotation").unwrap_or(0.0) * RAD + if fy < 0.0 { PI } else { 0.0 }];
                object.image_text_flags = Some(if fx != fy { 1.0 } else { 0.0 });
                let corners: Vec<Value> = layout::corners().iter().map(|[cx, cy]| nums(&[instance.num(cx), instance.num(cy)])).collect();
                let distorted = layout::corners().iter().any(|[cx, cy]| instance.num(cx) != 0.0 || instance.num(cy) != 0.0);
                object.sprite = Some(obj(&[
                    ("source", obj(&[("distortion", arr(corners))])),
                    ("ratio", num(if sx != 0.0 { (sy / sx).abs() } else { 0.0 })),
                    ("pivotX", num(instance.fields.num("pivotX").unwrap_or(0.5))),
                    ("pivotY", num(instance.fields.num("pivotY").unwrap_or(0.5))),
                ]));
                if distorted {
                    self.warnings.warn("SPRITE_DISTORTION", "Sprite corner distortion is retained in import metadata; the imported sprite uses its affine transform.");
                }
                object
            }
        }))
    }

    /// The definitions of `used`, in the document's order (each clip document holds its own copies).
    fn definitions_used(&self, used: &HashSet<usize>, clips: &[Value]) -> Vec<Value> {
        self.definitions.iter().filter(|(id, _)| used.contains(id)).map(|&(_, kind)| self.definition(kind, clips)).collect()
    }

    fn definition(&self, kind: DefinitionKind, clips: &[Value]) -> Value {
        match kind {
            DefinitionKind::Figure(i) => self.figures[i].value.clone(),
            DefinitionKind::Sprite(i) => self.sprite_figures[&i].1.clone(),
            DefinitionKind::Clip(i) => clips[i].clone(),
            DefinitionKind::Text(i) => self.text_values[i].clone(),
        }
    }
}

/// `importStickNodes` after `openDocument`: the document of a decoded file.
pub(crate) fn convert(doc: &Document, filename: &str, text_figures: &mut dyn TextFigures, run: &mut Run) -> Result<Converted> {
    let mut warnings = Warnings(Vec::new());
    let mut guesses: Vec<(String, (&'static str, String))> = Vec::new();
    let remember = |issues: &[crate::nodes::Diagnostic], guesses: &mut Vec<(String, (&'static str, String))>| {
        for issue in issues {
            if let Some((format, profile)) = &issue.guess {
                let key = format!("{format}:{profile}");
                if !guesses.iter().any(|(k, _)| *k == key) {
                    guesses.push((key, (format, profile.clone())));
                }
            }
        }
    };
    remember(&doc.issues, &mut guesses);
    if doc.format != SourceFormat::Nodes {
        warnings.warn("SOURCE_TIMING", "Stored poses are imported with source FPS, delays and available tween settings; exact Stick Nodes solvers/effects are not reproduced.");
    }
    if !doc.sounds.is_empty() {
        warnings.warn("EXTERNAL_AUDIO", format!("{} sound references need their external audio files; names are retained in import metadata.", doc.sounds.len()));
    }
    let mut figures = Vec::with_capacity(doc.figures.len());
    let mut definitions = Vec::new();
    for (index, meta) in doc.figures.iter().enumerate() {
        run.check()?;
        figures.push(converted_figure(&meta.figure, index, &meta.name));
        definitions.push((index + 1, DefinitionKind::Figure(index)));
        remember(&meta.figure.diagnostics, &mut guesses);
        if meta.figure.constrained {
            warnings.warn("CONSTRAINTS", "Constrained source poses are preserved as editable StykAnimate joints; native constraint dynamics are not simulated.");
        }
        if index & 15 == 15 {
            (run.progress)("Converting figure library", 0.35 + 0.15 * index as f64 / doc.figures.len() as f64);
        }
    }
    if !guesses.is_empty() {
        let profiles: Vec<&str> = guesses.iter().map(|(k, _)| k.as_str()).collect();
        let more = if profiles.len() > 8 { format!(" and {} more", profiles.len() - 8) } else { String::new() };
        warnings.warn(
            "UNVERIFIED_LAYOUT",
            format!(
                "Best-effort import: untested layouts {}{more} were read using existing version-based rules. Review the result for missing or inaccurate features.",
                profiles[..profiles.len().min(8)].join(", ")
            ),
        );
    }
    let mut next_type = definitions.len() + 1;
    let mut sprite_figures = HashMap::new();
    for (index, sprite) in doc.sprites.iter().enumerate() {
        let SpriteKind::Image { channels, width, height, pixels } = sprite.kind else { continue };
        run.check()?;
        let png = png::encode(width, height, channels, crate::project::pixels(doc, pixels))?;
        let figure = image_figure(png, width, height, &sprite.name, next_type)?;
        sprite_figures.insert(index, (next_type, figure));
        definitions.push((next_type, DefinitionKind::Sprite(index)));
        next_type += 1;
    }
    let mut backgrounds = Vec::new();
    let mut legacy = 0;
    if let Some(source) = &doc.legacy_background {
        let png = png::encode(source.width, source.height, 3, crate::project::pixels(doc, source.pixels))?;
        dimensions(source.width, source.height)?;
        legacy = backgrounds.len() + 1;
        let sticknodes = obj_some(&[("scaleX", source.scale_x.map(num)), ("scaleY", source.scale_y.map(num)), ("legacyFit", source.legacy_fit.map(Value::Bool))]);
        backgrounds.push(obj(&[
            ("background_id", num(legacy as f64)),
            ("name", text("Background")),
            ("kind", num(1.0)),
            ("mime_type", text("image/png")),
            ("width", num(source.width as f64)),
            ("height", num(source.height as f64)),
            ("data_url", data_url(png)),
            ("_styk", obj(&[("sourceName", text("Background")), ("sticknodes", sticknodes)])),
        ]));
        warnings.warn("LEGACY_BACKGROUND_FIT", "The embedded legacy background is retained as a native image background; its original fit settings may differ.");
    }
    let clip_timings: Vec<Timing> = doc.movieclips.iter().map(|c| Timing { auto_tween: c.auto_tween, tween_count: c.tween_count as f64, fps: c.fps as f64 }).collect();
    let clip_durations: Vec<Vec<f64>> = doc.movieclips.iter().zip(&clip_timings).map(|(c, t)| durations(&c.frames, *t)).collect();
    let clip_starts: Vec<Vec<f64>> = clip_durations
        .iter()
        .map(|ds| {
            let mut tick = 0.0;
            ds.iter()
                .map(|n| {
                    let start = tick;
                    tick += n;
                    start
                })
                .collect()
        })
        .collect();
    let mut clip_ids = Vec::new();
    for index in 0..doc.movieclips.len() {
        clip_ids.push(next_type);
        definitions.push((next_type, DefinitionKind::Clip(index)));
        next_type += 1;
    }
    let mut adapter = Adapter {
        doc,
        text: text_figures,
        warnings,
        figures,
        definitions,
        sprite_figures,
        clip_ids,
        clip_starts,
        text_figures: HashMap::new(),
        text_values: Vec::new(),
        next_type,
        backgrounds,
        background_ids: HashMap::new(),
        legacy_background: legacy,
    };
    // Clip timelines first: they come before the main timeline's texts and colour backgrounds.
    let mut clip_timelines = Vec::new();
    for (index, clip) in doc.movieclips.iter().enumerate() {
        let timeline = adapter.frames_for(&clip.frames, clip_timings[index], &clip_durations[index], run)?;
        clip_timelines.push(timeline);
    }
    let settings = &doc.settings;
    let main = if doc.format == SourceFormat::Stknds {
        let timing = Timing { auto_tween: settings.truthy("autoTween"), tween_count: settings.num("tweenCount").unwrap_or(0.0), fps: settings.num("fps").unwrap_or(0.0) };
        let durs = durations(&doc.frames, timing);
        Some(adapter.frames_for(&doc.frames, timing, &durs, run)?)
    } else {
        None
    };
    // Every document shares the one list of backgrounds, as it stands at the end.
    let backgrounds = arr(adapter.backgrounds.clone());
    let profile = doc.profile();
    let mut sticknodes = vec![
        ("version", num(1.0)),
        ("format", text(doc.format.name())),
        ("profile", text(&profile)),
        ("filename", text(filename)),
        ("sourceSha256", text(&doc.sha256)),
        ("sourceSettings", settings.compact()),
        ("sounds", arr(doc.sounds.iter().map(|s| text(s)).collect())),
    ];
    if !guesses.is_empty() {
        let list = guesses.iter().map(|(_, (format, profile))| obj(&[("format", text(format)), ("profile", text(profile)), ("assumption", text("existing-version-branches"))])).collect();
        sticknodes.push(("layoutGuesses", arr(list)));
    }
    let warnings = adapter.warnings.value();
    sticknodes.push(("warnings", warnings.clone()));
    let sticknodes = obj(&sticknodes);
    let import = matches!(doc.format, SourceFormat::Nodes | SourceFormat::Nodemc).then(|| sticknodes.clone());
    // Movie-clip definitions: each clip's document holds the definitions its frames use (copies, which JSON cannot tell
    // from the originals) and the shared backgrounds.
    let mut clips: Vec<Value> = Vec::new();
    for (index, clip) in doc.movieclips.iter().enumerate() {
        let timeline = &clip_timelines[index];
        let keyframes = if timeline.keyframes.is_empty() { vec![Keyframe::empty().value()] } else { timeline.keyframes.iter().map(Keyframe::value).collect() };
        let figures = arr(adapter.definitions_used(&timeline.used, &clips));
        let local = native_document(&clip.name, clip.fps as f64, figures, backgrounds.clone(), arr(keyframes), None);
        let duration = js_max(1.0, clip_durations[index].iter().sum());
        let import = if index == 0 && doc.format == SourceFormat::Nodemc { import.clone() } else { None };
        clips.push(movieclip_figure(adapter.clip_ids[index], &clip.name, local, duration, import));
    }
    let (kind, document) = match doc.format {
        SourceFormat::Nodes => {
            let info = &adapter.figures[0];
            let source = &doc.figures[0].figure;
            let figure = with(&info.value, "_styk", with(info.value.get("_styk").unwrap(), "sticknodesImport", import.clone().unwrap()));
            let mut object = Object::new(1.0, 1.0, 960.0, 540.0, info.angles.clone());
            object.scale = source.scale.abs();
            if source.scale < 0.0 {
                object.angles = object.angles.iter().map(|a| a + PI).collect();
            }
            let frame = Keyframe {
                objects: arr(vec![object.value(0)]),
                order: nums(&[0.0]),
                unique_ids: nums(&[1.0]),
                ..Keyframe::empty()
            };
            ("stkz", native_document(&doc.name, 24.0, arr(vec![figure]), backgrounds, arr(vec![frame.value()]), Some(sticknodes)))
        }
        SourceFormat::Nodemc => {
            let mut object = Object::new(adapter.clip_ids[0] as f64, 1.0, 960.0, 540.0, vec![0.0]);
            object.movieclip = Some(obj(&[("start", num(0.0)), ("end", Value::Null), ("offset", num(0.0)), ("speed", num(1.0)), ("mode", text("loop"))]));
            let frame = Keyframe { objects: arr(vec![object.value(0)]), order: nums(&[0.0]), unique_ids: nums(&[1.0]), ..Keyframe::empty() };
            let fps = settings.num("fps").unwrap_or(f64::NAN);
            ("stykmov", native_document(&doc.name, fps, arr(vec![clips[0].clone()]), backgrounds, arr(vec![frame.value()]), Some(sticknodes)))
        }
        SourceFormat::Stknds => {
            let main = main.unwrap();
            let keyframes = if main.keyframes.is_empty() { vec![Keyframe::empty().value()] } else { main.keyframes.iter().map(Keyframe::value).collect() };
            let all: Vec<Value> = adapter.definitions.iter().map(|&(_, kind)| adapter.definition(kind, &clips)).collect();
            let fps = settings.num("fps").unwrap_or(f64::NAN);
            ("styk", native_document(&doc.name, fps, arr(all), backgrounds, arr(keyframes), Some(sticknodes)))
        }
    };
    run.check()?;
    Ok(Converted { kind, document, warnings, document_bytes: doc.payload.len() * 2 })
}
