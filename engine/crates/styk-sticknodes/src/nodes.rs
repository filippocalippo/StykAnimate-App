//! The figure reader (`parseNodes` of the former JavaScript `decoder/decoder.mjs`): the version-conditioned `.nodes` record
//! layout, read big- or little-endian, from a standalone file or embedded in a project.
//!
//! Format research based on sticknodes-rs (MIT), copyright 2025 vinceTheProgrammer; see the crate's notices. No Stick
//! Nodes application code is included. Messages are the JavaScript's, in its words (this reader speaks Italian).

use std::collections::{HashMap, HashSet};

use crate::color::Color;
use crate::error::{Result, fail};

/// `LIMITS` of `decoder.mjs`.
pub(crate) const MAX_NODES: usize = 10_000;
const MAX_DEPTH: usize = 1024;
const MAX_POLYFILLS: i32 = 10_000;
const MAX_CONNECTIONS: i32 = 10_000;
/// The largest payload the reader accepts (`LIMITS.outputBytes`).
const MAX_PAYLOAD: usize = 512 * 1024 * 1024;

/// Definition profiles read with the existing layout and verified against library files (`CORPUS_NODE_PROFILES`).
pub(crate) fn corpus_profile(version: i32, build: i32) -> bool {
    matches!((version, build), (432, 119) | (433, 120) | (434, 121))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Root,
    RoundedSegment,
    Segment,
    Circle,
    Triangle,
    FilledCircle,
    Ellipse,
    Trapezoid,
    Polygon,
}

impl Kind {
    fn from_type(t: i32) -> Option<Kind> {
        Some(match t {
            -1 => Kind::Root,
            0 => Kind::RoundedSegment,
            1 => Kind::Segment,
            2 => Kind::Circle,
            3 => Kind::Triangle,
            4 => Kind::FilledCircle,
            5 => Kind::Ellipse,
            6 => Kind::Trapezoid,
            7 => Kind::Polygon,
            _ => return None,
        })
    }

    /// `NODE_TYPES` names.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Root => "root",
            Kind::RoundedSegment => "rounded-segment",
            Kind::Segment => "segment",
            Kind::Circle => "circle",
            Kind::Triangle => "triangle",
            Kind::FilledCircle => "filled-circle",
            Kind::Ellipse => "ellipse",
            Kind::Trapezoid => "trapezoid",
            Kind::Polygon => "polygon",
        }
    }
}

/// A connector's own record (`node.connector`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connector {
    pub local_x: f64,
    pub local_y: f64,
    pub percent: f64,
    pub value: f64,
    pub method: i32,
    pub reversed: bool,
}

/// One node as the reader and the adapter use it. Fields a version does not store are `None`, as the JavaScript leaves
/// them `undefined`. A posed node (`ProjectDocument.posedFigure`) carries its instance's pose in the same fields.
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub id: i32,
    pub parent: Option<i32>,
    pub kind: Option<Kind>,
    pub connector: Option<Connector>,
    pub is_static: bool,
    pub is_floaty: Option<bool>,
    pub is_smart_stretch: Option<bool>,
    pub use_segment_color: bool,
    pub use_circle_outline: Option<bool>,
    pub circle_is_hollow: Option<bool>,
    pub use_gradient: Option<bool>,
    pub reverse_gradient: Option<bool>,
    pub gradient_mode: Option<f64>,
    pub use_segment_scale: bool,
    pub scale: f64,
    pub length: f64,
    pub thickness: f64,
    pub segment_curve_radius: Option<f64>,
    pub curve_circulization: Option<bool>,
    pub segment_curve_polyfill_precision: Option<f64>,
    pub half_arc: Option<bool>,
    pub right_triangle_direction: Option<f64>,
    pub triangle_upside_down: Option<bool>,
    pub trapezoid_thickness_start: Option<f64>,
    pub trapezoid_thickness_end: Option<f64>,
    pub trapezoid_top_thickness_ratio: Option<f64>,
    pub trapezoid_is_rounded_start: Option<bool>,
    pub trapezoid_is_rounded_end: Option<bool>,
    pub num_polygon_vertices: Option<f64>,
    pub local_angle: f64,
    pub color: Color,
    pub gradient_color: Option<Color>,
    pub circle_outline_color: Option<Color>,
    pub is_angle_locked: Option<bool>,
    pub angle_lock_is_main_node: Option<bool>,
    pub angle_lock_offset_minuend: Option<f64>,
    pub angle_lock_offset_subtrahend: Option<f64>,
    pub angle_lock_offset: Option<f64>,
    pub angle_lock_relative_start: Option<f64>,
    pub angle_lock_stickfigure_start: Option<f64>,
    pub angle_lock_relative_multiplier: Option<f64>,
    pub is_drag_locked: Option<bool>,
    /// A pose's polyfill colour (`use_polyfill_color`, `polyfill_color` of the pose record).
    pub use_polyfill_color: Option<bool>,
    pub polyfill_color: Option<Color>,
    pub(crate) child_count: usize,
    pub(crate) child_connector_flags: Vec<i32>,
    pub(crate) depth: usize,
    pub(crate) start: usize,
}

impl Node {
    pub fn is_root(&self) -> bool {
        self.kind == Some(Kind::Root)
    }
}

#[derive(Clone, Debug)]
pub struct Polyfill {
    pub anchor: i32,
    pub color: Color,
    pub use_polyfill_color: bool,
    pub attached: Vec<i32>,
    pub(crate) start: usize,
}

/// A diagnostic the reader reports without stopping (`fig.diagnostics`).
#[derive(Clone, Debug)]
pub(crate) struct Diagnostic {
    pub error: bool,
    pub code: &'static str,
    pub message: String,
    pub offset: Option<usize>,
    /// For `UNVERIFIED_LAYOUT`: the format and the profile it guessed.
    pub guess: Option<(&'static str, String)>,
}

/// `unverifiedLayoutIssue(format, version, build)`.
pub(crate) fn unverified_layout(format: &'static str, version: i32, build: i32) -> Diagnostic {
    Diagnostic {
        error: false,
        code: "UNVERIFIED_LAYOUT",
        message: format!(
            "Untested {format} layout {version}/{build}: the existing version-based layout rules were used. Review the imported result; structural validity does not establish visual or behavioral accuracy."
        ),
        offset: None,
        guess: Some((format, format!("{version}-{build}"))),
    }
}

/// A parsed figure (`parseNodes`'s result, the parts the importer reads).
#[derive(Clone, Debug)]
pub struct Figure {
    pub version: i32,
    pub build: i32,
    pub scale: f64,
    pub color: Color,
    /// In file order (parents before their children).
    pub nodes: Vec<Node>,
    pub polyfills: Vec<Polyfill>,
    /// `(source, target)`.
    pub connections: Vec<(i32, i32)>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) end: usize,
    /// `features` includes one of `smart-stretch`, `floaty`, `angle-lock`, `drag-lock`, `connectors`.
    pub(crate) constrained: bool,
}

impl Figure {
    pub(crate) fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(|d| d.error)
    }
}

/// The figure reader's cursor (`Reader` of `decoder.mjs`).
struct Reader<'a> {
    b: &'a [u8],
    o: usize,
    le: bool,
    diagnostics: Vec<Diagnostic>,
}

impl Reader<'_> {
    fn need(&self, n: usize, path: &dyn Fn() -> String) -> Result<()> {
        if self.o + n > self.b.len() {
            return fail("TRUNCATED", format!("Servono {n} byte; ne restano {}.", self.b.len() as i64 - self.o as i64), self.o, path());
        }
        Ok(())
    }

    fn bytes<const N: usize>(&mut self, path: &dyn Fn() -> String) -> Result<[u8; N]> {
        self.need(N, path)?;
        let mut word = [0u8; N];
        word.copy_from_slice(&self.b[self.o..self.o + N]);
        if self.le {
            word.reverse();
        }
        self.o += N;
        Ok(word)
    }

    fn i8(&mut self, path: &dyn Fn() -> String) -> Result<i32> {
        Ok(self.bytes::<1>(path)?[0] as i8 as i32)
    }

    fn u8(&mut self, path: &dyn Fn() -> String) -> Result<i32> {
        Ok(self.bytes::<1>(path)?[0] as i32)
    }

    fn i16(&mut self, path: &dyn Fn() -> String) -> Result<i32> {
        Ok(i16::from_be_bytes(self.bytes(path)?) as i32)
    }

    fn i32(&mut self, path: &dyn Fn() -> String) -> Result<i32> {
        Ok(i32::from_be_bytes(self.bytes(path)?))
    }

    fn f32(&mut self, path: &dyn Fn() -> String) -> Result<f64> {
        let start = self.o;
        let value = f32::from_be_bytes(self.bytes(path)?);
        if !value.is_finite() {
            let path = path();
            return fail("NON_FINITE", format!("Float non finito in {path}."), start, path);
        }
        Ok(value as f64)
    }

    /// A one-byte flag: any value but 0 is true; values above 1 are noted, not refused.
    fn flag(&mut self, path: &dyn Fn() -> String) -> Result<bool> {
        let start = self.o;
        self.need(1, path)?;
        let raw = self.b[self.o];
        self.o += 1;
        if raw > 1 {
            self.diagnostics.push(Diagnostic {
                error: false,
                code: "NON_CANONICAL_BOOL",
                message: format!("Flag non canonico ({raw}); interpretato come vero."),
                offset: Some(start),
                guess: None,
            });
        }
        Ok(raw != 0)
    }

    fn color(&mut self, path: &dyn Fn() -> String) -> Result<Color> {
        self.need(4, path)?;
        let color = Color::abgr(&self.b[self.o..self.o + 4]);
        self.o += 4;
        Ok(color)
    }

    fn count(&mut self, path: &dyn Fn() -> String, max: i32) -> Result<usize> {
        let value = self.i32(path)?;
        if value < 0 || value > max {
            return fail("COUNT_LIMIT", format!("Conteggio {value} fuori intervallo 0\u{2013}{max}."), self.o - 4, path());
        }
        Ok(value as usize)
    }
}

/// How a caller reads a figure.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Options {
    pub offset: usize,
    pub little_endian: bool,
    /// Inside a project: no legacy byte-order check, and bytes after it belong to the project.
    pub embedded: bool,
}

/// `parseNodes(bytes, options)`.
pub(crate) fn parse(bytes: &[u8], options: Options) -> Result<Figure> {
    if bytes.len() > MAX_PAYLOAD {
        return fail("SIZE_LIMIT", "Payload troppo grande.", 0, "");
    }
    let mut r = Reader { b: bytes, o: options.offset, le: options.little_endian, diagnostics: Vec::new() };
    let start = r.o;
    let version = r.i32(&|| "header.version".into())?;
    if version < 1 {
        return fail("INVALID_VERSION", format!("Figure format version must be positive; got {version}."), start, "header.version");
    }
    if !options.embedded && !r.le && version < 160 {
        return fail("LEGACY_ENDIAN", "Versione legacy: attesa decompressione e lettura little-endian.", start, "");
    }
    let build = if version >= 403 { r.i32(&|| "header.build".into())? } else { 0 };
    let corpus = corpus_profile(version, build);
    if build < 0 {
        return fail("INVALID_BUILD", format!("Figure build must be nonnegative; got {build}."), start + 4, "header.build");
    }
    if !(version <= 431 && build <= 117) && !corpus {
        r.diagnostics.push(unverified_layout("nodes", version, build));
    }
    let scale = r.f32(&|| "header.scale".into())?;
    let color = r.color(&|| "header.color".into())?;
    let layout = Layout { version, build };

    let mut nodes: Vec<Node> = Vec::new();
    let root = read_node(&mut r, layout, &mut nodes, None, false, 0)?;
    nodes.push(root);
    // (index of a node in `nodes`, next child to read)
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    while let Some(&(at, next)) = stack.last() {
        let parent = &nodes[at];
        if next >= parent.child_count {
            stack.pop();
            continue;
        }
        let flag = parent.child_connector_flags.get(next).copied().unwrap_or(0);
        let (parent_id, depth) = (parent.id, parent.depth);
        stack.last_mut().unwrap().1 += 1;
        let child = read_node(&mut r, layout, &mut nodes, Some(parent_id), flag != 0, depth + 1)?;
        nodes.push(child);
        stack.push((nodes.len() - 1, 0));
    }
    let mut ids = HashSet::with_capacity(nodes.len());
    for node in &nodes {
        if !ids.insert(node.id) {
            return fail("DUPLICATE_ID", format!("Indice duplicato: {}.", node.id), node.start, "");
        }
    }
    let mut polyfills = Vec::new();
    // Pre-1.6 compressed files do not have these later-version footers.
    if version >= 230 {
        let count = r.count(&|| "polyfills.count".into(), MAX_POLYFILLS)?;
        for i in 0..count {
            let start = r.o;
            let anchor = r.i32(&|| format!("polyfills[{i}].anchorId"))?;
            let color = r.color(&|| format!("polyfills[{i}].color"))?;
            let use_polyfill_color = r.flag(&|| format!("polyfills[{i}].use_polyfill_color"))?;
            let size = r.count(&|| format!("polyfills[{i}].attached_count"), MAX_NODES as i32)?;
            let mut attached = Vec::new();
            for j in 0..size {
                attached.push(r.i32(&|| format!("polyfills[{i}].attachedIds[{j}]"))?);
            }
            polyfills.push(Polyfill { anchor, color, use_polyfill_color, attached, start });
        }
    }
    let mut connections = Vec::new();
    if layout.modern(38) {
        let count = r.count(&|| "connections.count".into(), MAX_CONNECTIONS)?;
        for i in 0..count {
            let source = r.i32(&|| format!("connections[{i}].sourceId"))?;
            let target = r.i32(&|| format!("connections[{i}].targetId"))?;
            connections.push((source, target));
        }
    }
    let mut diagnostics = std::mem::take(&mut r.diagnostics);
    // A connection source must be a connector and have one unambiguous target.
    let by_id: HashMap<i32, usize> = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    let mut connection_map: HashMap<i32, i32> = HashMap::new();
    for &(source, target) in &connections {
        let connector = by_id.get(&source).is_some_and(|&i| nodes[i].connector.is_some());
        if !connector || connection_map.contains_key(&source) {
            diagnostics.push(error_diagnostic("INVALID_CONNECTOR_SOURCE", format!("Invalid or repeated connector source {source}."), None));
        }
        connection_map.insert(source, target);
    }
    check_cycles(&nodes, &by_id, &connection_map, r.o)?;
    for polyfill in &polyfills {
        for id in std::iter::once(polyfill.anchor).chain(polyfill.attached.iter().copied()) {
            if !ids.contains(&id) {
                diagnostics.push(error_diagnostic("DANGLING_POLYFILL", format!("Polyfill riferito al nodo assente {id}."), Some(polyfill.start)));
            }
        }
    }
    for &(source, target) in &connections {
        for id in [source, target] {
            if !ids.contains(&id) {
                diagnostics.push(error_diagnostic("DANGLING_CONNECTION", format!("Connettore riferito al nodo assente {id}."), None));
            }
        }
    }
    let constrained = nodes.iter().any(|n| {
        n.is_smart_stretch == Some(true) || n.is_floaty == Some(true) || n.is_angle_locked == Some(true) || n.is_drag_locked == Some(true) || n.connector.is_some()
    });
    Ok(Figure { version, build, scale, color, nodes, polyfills, connections, diagnostics, end: r.o, constrained })
}

fn error_diagnostic(code: &'static str, message: String, offset: Option<usize>) -> Diagnostic {
    Diagnostic { error: true, code, message, offset, guess: None }
}

/// Connector and parent dependencies must not form a cycle (the JavaScript's depth-first walk, in its order).
fn check_cycles(nodes: &[Node], by_id: &HashMap<i32, usize>, connections: &HashMap<i32, i32>, at: usize) -> Result<()> {
    let mut completed: HashSet<i32> = HashSet::new();
    let mut visiting: HashSet<i32> = HashSet::new();
    for first in nodes {
        let mut work = vec![(first.id, false)];
        while let Some((id, leave)) = work.pop() {
            if leave {
                visiting.remove(&id);
                completed.insert(id);
                continue;
            }
            if completed.contains(&id) {
                continue;
            }
            if visiting.contains(&id) {
                return fail("CYCLIC_CONNECTORS", "Connector and parent dependencies form a cycle.", at, "");
            }
            let Some(&index) = by_id.get(&id) else { continue };
            visiting.insert(id);
            work.push((id, true));
            for dependency in [nodes[index].parent, connections.get(&id).copied()].into_iter().flatten() {
                if !completed.contains(&dependency) {
                    work.push((dependency, false));
                }
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Layout {
    version: i32,
    build: i32,
}

impl Layout {
    fn modern(&self, build: i32) -> bool {
        self.version >= 403 && self.build >= build
    }
}

fn read_node(r: &mut Reader, l: Layout, nodes: &mut [Node], parent: Option<i32>, connector: bool, depth: usize) -> Result<Node> {
    if nodes.len() >= MAX_NODES {
        return fail("NODE_LIMIT", "Limite nodi raggiunto.", r.o, "");
    }
    if depth > MAX_DEPTH {
        return fail("DEPTH_LIMIT", "Gerarchia troppo profonda.", r.o, "");
    }
    let sequence = nodes.len();
    let start = r.o;
    let p = |name: &str| format!("nodes[{sequence}].{name}");
    let (version, build) = (l.version, l.build);
    let mut n = Node { parent, depth, start, ..Node::default() };
    if connector {
        let c = |name: &str| format!("nodes[{sequence}].connector.{name}");
        let local_x = r.f32(&|| c("local_x"))?;
        let local_y = r.f32(&|| c("local_y"))?;
        let percent = r.f32(&|| c("percent"))?;
        if build >= 44 {
            r.f32(&|| c("percent_default"))?;
        }
        let value = r.f32(&|| c("value"))?;
        let method = r.i32(&|| c("method"))?;
        let reversed = r.flag(&|| c("reversed"))?;
        if build >= 65 {
            r.f32(&|| c("smart_stretch_ancestral_value"))?;
        }
        n.connector = Some(Connector { local_x, local_y, percent, value, method, reversed });
    }
    let t = r.i8(&|| p("node_type"))?;
    let Some(kind) = Kind::from_type(t) else {
        return fail("UNKNOWN_NODE_TYPE", format!("Tipo nodo sconosciuto: {t}."), r.o - 1, p("node_type"));
    };
    n.kind = Some(kind);
    n.id = r.i32(&|| p("draw_order_index"))?;
    if n.id < 0 || n.id > 1_000_000 {
        return fail("BAD_NODE_ID", "Indice nodo non valido.", r.o - 4, p("draw_order_index"));
    }
    if sequence == 0 && t != -1 {
        return fail("ROOT_EXPECTED", "Il primo record non è un nodo radice.", start, p("node_type"));
    }
    if sequence > 0 && t == -1 {
        return fail("MULTIPLE_ROOTS", "Radice aggiuntiva nella gerarchia.", start, "");
    }
    macro_rules! flag {
        ($name:literal) => {
            r.flag(&|| p($name))?
        };
    }
    macro_rules! f32 {
        ($name:literal) => {
            r.f32(&|| p($name))?
        };
    }
    macro_rules! int {
        ($kind:ident, $name:literal) => {
            r.$kind(&|| p($name))? as f64
        };
    }
    n.is_static = flag!("is_static");
    flag!("is_stretchy");
    if l.modern(48) {
        n.is_floaty = Some(flag!("is_floaty"));
    }
    if version >= 248 {
        n.is_smart_stretch = Some(flag!("is_smart_stretch"));
    }
    if version >= 252 {
        flag!("do_not_apply_smart_stretch");
    }
    if l.modern(50) {
        flag!("smart_stretch_reset_impulse");
    }
    n.use_segment_color = flag!("use_segment_color");
    if version >= 256 {
        n.use_circle_outline = Some(flag!("use_circle_outline"));
    }
    if l.modern(21) {
        n.circle_is_hollow = Some(flag!("circle_is_hollow"));
    }
    if version >= 176 {
        n.use_gradient = Some(flag!("use_gradient"));
        n.reverse_gradient = Some(flag!("reverse_gradient"));
    }
    if l.modern(20) {
        n.gradient_mode = Some(int!(i16, "gradient_mode"));
    }
    n.use_segment_scale = flag!("use_segment_scale");
    f32!("local_x");
    f32!("local_y");
    n.scale = f32!("scale");
    f32!("default_length");
    n.length = f32!("length");
    int!(i32, "default_thickness");
    n.thickness = int!(i32, "thickness");
    if version >= 320 {
        n.segment_curve_radius = Some(int!(i32, "segment_curve_radius_and_default_curve_radius"));
    }
    if l.modern(20) {
        n.curve_circulization = Some(flag!("curve_circulization"));
    }
    if l.modern(21) {
        n.segment_curve_polyfill_precision = Some(int!(i16, "segment_curve_polyfill_precision"));
    }
    if version >= 256 {
        n.half_arc = Some(flag!("half_arc"));
        n.right_triangle_direction = Some(int!(i16, "right_triangle_direction"));
    }
    if version >= 300 {
        n.triangle_upside_down = Some(flag!("triangle_upside_down"));
    }
    if l.modern(36) {
        if build < 64 {
            n.trapezoid_thickness_start = Some(int!(i32, "trapezoid_thickness_start"));
            n.trapezoid_thickness_end = Some(int!(i32, "trapezoid_thickness_end"));
        } else {
            n.trapezoid_thickness_start = Some(f32!("trapezoid_thickness_start"));
            n.trapezoid_thickness_end = Some(f32!("trapezoid_thickness_end"));
        }
    }
    if l.modern(36) && build == 36 {
        int!(i32, "reserved_build36_a");
        int!(i32, "reserved_build36_b");
        flag!("use_trapezoid_thickness_start");
        flag!("use_trapezoid_thickness_end");
    }
    if version >= 256 && build != 36 {
        n.trapezoid_top_thickness_ratio = Some(f32!("trapezoid_top_thickness_ratio"));
    }
    if l.modern(36) {
        n.trapezoid_is_rounded_start = Some(flag!("trapezoid_is_rounded_start"));
        n.trapezoid_is_rounded_end = Some(flag!("trapezoid_is_rounded_end"));
    }
    if version >= 256 {
        n.num_polygon_vertices = Some(int!(i16, "num_polygon_vertices"));
    }
    if version >= 248 {
        f32!("default_local_angle");
    }
    n.local_angle = f32!("local_angle");
    if version >= 248 {
        f32!("default_angle");
    }
    n.color = r.color(&|| p("color"))?;
    if version >= 176 {
        n.gradient_color = Some(r.color(&|| p("gradient_color"))?);
    }
    if version >= 256 {
        n.circle_outline_color = Some(r.color(&|| p("circle_outline_color"))?);
    }
    if l.modern(39) {
        n.is_angle_locked = Some(flag!("is_angle_locked"));
    }
    if l.modern(39) && build <= 50 {
        f32!("reserved_angle_lock_39_50");
    }
    if l.modern(51) {
        n.angle_lock_is_main_node = Some(flag!("angle_lock_is_main_node"));
    }
    if l.modern(51) && build <= 56 {
        n.angle_lock_offset_minuend = Some(f32!("angle_lock_offset_minuend"));
        n.angle_lock_offset_subtrahend = Some(f32!("angle_lock_offset_subtrahend"));
    }
    if l.modern(57) {
        n.angle_lock_offset = Some(f32!("angle_lock_offset"));
    }
    if l.modern(63) {
        n.angle_lock_relative_start = Some(f32!("angle_lock_relative_start"));
    }
    if l.modern(67) {
        n.angle_lock_stickfigure_start = Some(f32!("angle_lock_stickfigure_start"));
    }
    if l.modern(63) {
        n.angle_lock_relative_multiplier = Some(int!(i8, "angle_lock_relative_multiplier"));
    }
    if l.modern(39) {
        n.is_drag_locked = Some(if build <= 40 { r.i16(&|| p("is_drag_locked"))? != 0 } else { flag!("is_drag_locked") });
    }
    if l.modern(41) && build <= 45 {
        int!(i16, "reserved_drag_lock_41_45");
    }
    if l.modern(46) {
        f32!("drag_lock_angle");
    }
    if l.modern(41) {
        f32!("smart_stretch_multiplier");
    }
    if l.modern(41) && build <= 45 {
        int!(u8, "reserved_smart_stretch_41_45");
    }
    n.child_count = r.count(&|| p("child_count"), MAX_NODES as i32)?;
    if l.modern(38) {
        for j in 0..n.child_count {
            let flag = r.i32(&|| format!("nodes[{sequence}].child_connector_flags[{j}]"))?;
            n.child_connector_flags.push(flag);
        }
    }
    Ok(n)
}
