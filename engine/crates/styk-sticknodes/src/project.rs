//! Projects and movie clips (the former JavaScript `decoder/project.mjs`): the version-aware `.stknds` and `.nodemc` readers,
//! the standalone `.nodes` path (`openDocument`), and the posed figure an instance stands for.

use std::collections::HashMap;

use crate::binary::BinaryReader;
use crate::container;
use crate::error::{Refusal, Result, decode, fail};
use crate::inflate::{self, Format};
use crate::layout::{self, Field, LegacyBackground, PoseField, PoseLayout, PoseValue, Record};
use crate::nodes::{self, Connector, Diagnostic, Figure, Node};

/// `PROJECT_LIMITS`.
pub(crate) const MAX_INPUT: usize = 256 * 1024 * 1024;
pub(crate) const MAX_OUTPUT: usize = 512 * 1024 * 1024;
const MAX_ASSETS: i64 = 20_000;
const MAX_FRAMES: usize = 100_000;
const MAX_INSTANCES: i64 = 20_000;
const MAX_TOTAL_INSTANCES: usize = 1_000_000;
const MAX_TOTAL_POSES: usize = 5_000_000;
const MAX_PIXELS: usize = 64_000_000;
/// The standalone figure path's budgets (`openDocument`).
pub(crate) const MAX_FIGURE_INPUT: usize = 32 * 1024 * 1024;
const MAX_FIGURE_OUTPUT: usize = 64 * 1024 * 1024;

/// Which reader a file goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceFormat {
    Nodes,
    Nodemc,
    Stknds,
}

impl SourceFormat {
    pub fn name(self) -> &'static str {
        match self {
            SourceFormat::Nodes => "nodes",
            SourceFormat::Nodemc => "nodemc",
            SourceFormat::Stknds => "stknds",
        }
    }
}

/// A figure of the library: where its definition is and what the importer needs of it.
#[derive(Clone, Debug)]
pub(crate) struct FigureMeta {
    pub name: String,
    pub figure: Figure,
    /// Its node ids, sorted, for join checks.
    pub sorted_ids: Vec<i32>,
    /// Indices (in file order) of its connector nodes.
    pub connectors: Vec<usize>,
}

#[derive(Clone, Debug)]
pub(crate) enum SpriteKind {
    Image { channels: usize, width: usize, height: usize, pixels: (usize, usize) },
    Group { members: Vec<usize> },
}

#[derive(Clone, Debug)]
pub(crate) struct Sprite {
    pub name: String,
    pub kind: SpriteKind,
}

#[derive(Clone, Debug)]
pub(crate) struct Instance {
    pub ty: i32,
    pub asset: usize,
    pub fields: Record,
    pub header_start: usize,
    pub poses_start: usize,
}

impl Instance {
    pub fn id(&self) -> f64 {
        self.fields.num("id").unwrap_or(0.0)
    }

    pub fn num(&self, name: &str) -> f64 {
        self.fields.num(name).unwrap_or(0.0)
    }

    pub fn style(&self) -> Option<&Record> {
        self.fields.record("style")
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Join {
    pub child: i32,
    pub parent_id: i32,
    pub parent_index: usize,
    pub node_id: i32,
    pub relative_rotation: Option<f64>,
}

#[derive(Clone, Debug)]
pub(crate) struct Frame {
    /// A main frame's settings record; `None` for a clip frame (whose settings are its sound's volume, pan and pitch).
    pub settings: Option<Record>,
    pub instances: Vec<Instance>,
    pub joins: Vec<Join>,
    pub texts: Vec<Record>,
    pub camera: Option<Record>,
}

#[derive(Clone, Debug)]
pub(crate) struct Clip {
    pub name: String,
    pub fps: i32,
    pub tween_count: i32,
    pub auto_tween: bool,
    pub frames: Vec<Frame>,
}

/// An opened file (`ProjectDocument`), whatever its format.
pub(crate) struct Document {
    pub format: SourceFormat,
    pub version: i32,
    pub build: i32,
    pub name: String,
    pub payload: Vec<u8>,
    pub sha256: String,
    pub settings: Record,
    pub legacy_background: Option<LegacyBackground>,
    pub figures: Vec<FigureMeta>,
    pub sounds: Vec<String>,
    pub sprites: Vec<Sprite>,
    pub movieclips: Vec<Clip>,
    pub frames: Vec<Frame>,
    pub issues: Vec<Diagnostic>,
    pub normal: PoseLayout,
    pub connector: PoseLayout,
}

impl Document {
    pub fn profile(&self) -> String {
        format!("{}-{}", self.version, self.build)
    }

    /// `posedFigure(instance)`: the instance's figure with its stored pose in every node.
    pub fn posed_figure(&self, instance: &Instance) -> Figure {
        let base = &self.figures[instance.asset].figure;
        let mut at = instance.poses_start;
        let poses: Vec<Vec<(PoseField, PoseValue)>> = base
            .nodes
            .iter()
            .map(|node| {
                let layout = if node.connector.is_some() { &self.connector } else { &self.normal };
                let pose = layout.fields.iter().map(|&(field, ty, offset)| (field, layout::pose_value(&self.payload[at + offset..], ty))).collect();
                at += layout.size;
                pose
            })
            .collect();
        let root_angle = poses.first().and_then(|p| p.iter().find(|(f, _)| *f == PoseField::LocalAngle)).map_or(0.0, |(_, v)| number(*v));
        let by_id: HashMap<i32, &Node> = base.nodes.iter().map(|n| (n.id, n)).collect();
        let root_id = base.nodes[0].id;
        let nodes: Vec<Node> = base
            .nodes
            .iter()
            .zip(&poses)
            .map(|(n, pose)| {
                let mut out = n.clone();
                for &(field, value) in pose {
                    apply_pose(&mut out, field, value);
                }
                // Static proxy limbs retain authored dimensions and appearance; their endpoints still follow their ancestors.
                if n.is_static {
                    restore_static(&mut out, n);
                    let mut anchor = n.parent.and_then(|id| by_id.get(&id).copied());
                    while let Some(a) = anchor.filter(|a| a.is_static && a.connector.is_none()) {
                        anchor = a.parent.and_then(|id| by_id.get(&id).copied());
                    }
                    if anchor.is_some_and(|a| a.is_smart_stretch == Some(true))
                        && let Some((_, value)) = pose.iter().find(|(f, _)| *f == PoseField::Length)
                    {
                        out.length = number(*value);
                    }
                }
                if self.build <= 53 && n.parent == Some(root_id) {
                    out.local_angle -= root_angle;
                }
                out
            })
            .collect();
        let posed: HashMap<i32, &Node> = nodes.iter().map(|n| (n.id, n)).collect();
        let polyfills = base
            .polyfills
            .iter()
            .map(|p| {
                let pose = posed.get(&p.anchor);
                let mut out = p.clone();
                out.color = pose.and_then(|n| n.polyfill_color).unwrap_or(p.color);
                out.use_polyfill_color = pose.and_then(|n| n.use_polyfill_color).unwrap_or(p.use_polyfill_color);
                out
            })
            .collect();
        Figure {
            nodes,
            polyfills,
            scale: instance.num("scale"),
            color: instance.fields.color("color").unwrap_or(base.color),
            ..base.clone()
        }
    }
}

fn number(value: PoseValue) -> f64 {
    match value {
        PoseValue::Num(n) => n,
        PoseValue::Bool(b) => b as u8 as f64,
        PoseValue::Color(_) => f64::NAN,
    }
}

/// The pose record's fields over the definition's (`{...node, ...pose}`), with `connector_*` into the connector.
fn apply_pose(n: &mut Node, field: PoseField, value: PoseValue) {
    use PoseField::*;
    let (b, x, c) = match value {
        PoseValue::Bool(b) => (Some(b), b as u8 as f64, None),
        PoseValue::Num(x) => (None, x, None),
        PoseValue::Color(c) => (None, f64::NAN, Some(c)),
    };
    let flag = b.unwrap_or(false);
    match field {
        IsFloaty => n.is_floaty = Some(flag),
        IsSmartStretch => n.is_smart_stretch = Some(flag),
        UseSegmentColor => n.use_segment_color = flag,
        UseCircleOutline => n.use_circle_outline = Some(flag),
        CircleIsHollow => n.circle_is_hollow = Some(flag),
        UseGradient => n.use_gradient = Some(flag),
        ReverseGradient => n.reverse_gradient = Some(flag),
        GradientMode => n.gradient_mode = Some(x),
        UseSegmentScale => n.use_segment_scale = flag,
        Scale => n.scale = x,
        Length => n.length = x,
        Thickness => n.thickness = x,
        LocalAngle => n.local_angle = x,
        Color => n.color = c.unwrap(),
        GradientColor => n.gradient_color = c,
        CircleOutlineColor => n.circle_outline_color = c,
        UsePolyfillColor => n.use_polyfill_color = Some(flag),
        PolyfillColor => n.polyfill_color = c,
        RightTriangleDirection => n.right_triangle_direction = Some(x),
        SegmentCurveRadius => n.segment_curve_radius = Some(x),
        CurveCirculization => n.curve_circulization = Some(flag),
        SegmentCurvePolyfillPrecision => n.segment_curve_polyfill_precision = Some(x),
        TrapezoidTopThicknessRatio => n.trapezoid_top_thickness_ratio = Some(x),
        TrapezoidThicknessStart => n.trapezoid_thickness_start = Some(x),
        TrapezoidThicknessEnd => n.trapezoid_thickness_end = Some(x),
        TrapezoidIsRoundedStart => n.trapezoid_is_rounded_start = Some(flag),
        TrapezoidIsRoundedEnd => n.trapezoid_is_rounded_end = Some(flag),
        IsAngleLocked => n.is_angle_locked = Some(flag),
        AngleLockIsMainNode => n.angle_lock_is_main_node = Some(flag),
        AngleLockOffsetMinuend => n.angle_lock_offset_minuend = Some(x),
        AngleLockOffsetSubtrahend => n.angle_lock_offset_subtrahend = Some(x),
        AngleLockOffset => n.angle_lock_offset = Some(x),
        IsDragLocked => n.is_drag_locked = Some(flag),
        ConnectorLocalX | ConnectorLocalY | ConnectorValue | ConnectorPercent => {
            if let Some(connector) = n.connector.as_mut() {
                set_connector(connector, field, x);
            }
        }
        // Read and kept by the JavaScript, used by nothing the importer writes.
        IsStretchy
        | DefaultLocalAngle
        | DefaultAngle
        | UseTrapezoidThicknessStart
        | UseTrapezoidThicknessEnd
        | LegacyAngleLockOffset
        | LegacyAngleLocked
        | LegacyAngleMain
        | LegacyAngleRelativeStart
        | LegacyAngleRelativeMultiplier
        | LegacyDragLockMode
        | DragLockAngle
        | ConnectorSmartStretchAncestralValue => {}
    }
}

fn set_connector(c: &mut Connector, field: PoseField, x: f64) {
    match field {
        PoseField::ConnectorLocalX => c.local_x = x,
        PoseField::ConnectorLocalY => c.local_y = x,
        PoseField::ConnectorValue => c.value = x,
        _ => c.percent = x,
    }
}

/// A static node keeps its definition's dimensions and appearance where the definition has them.
fn restore_static(out: &mut Node, n: &Node) {
    out.length = n.length;
    out.thickness = n.thickness;
    out.scale = n.scale;
    out.use_segment_scale = n.use_segment_scale;
    out.use_segment_color = n.use_segment_color;
    out.color = n.color;
    macro_rules! keep {
        ($($field:ident),*) => {$(if n.$field.is_some() { out.$field = n.$field; })*};
    }
    keep!(
        use_gradient,
        gradient_color,
        gradient_mode,
        use_circle_outline,
        circle_outline_color,
        circle_is_hollow,
        trapezoid_thickness_start,
        trapezoid_thickness_end,
        trapezoid_top_thickness_ratio,
        trapezoid_is_rounded_start,
        trapezoid_is_rounded_end,
        curve_circulization,
        segment_curve_polyfill_precision
    );
}

/// What a caller can interrupt and be told about.
pub(crate) struct Run<'a> {
    pub cancelled: &'a dyn Fn() -> bool,
    pub progress: &'a mut dyn FnMut(&str, f64),
}

impl Run<'_> {
    pub fn check(&self) -> Result<()> {
        if (self.cancelled)() { Err(Refusal::Cancelled) } else { Ok(()) }
    }
}

/// `openDocument(bytes, {filename})`: a standalone figure, a movie clip or a project, by the file name.
pub(crate) fn open_document(bytes: &[u8], filename: &str, run: &mut Run) -> Result<Document> {
    if !ends_with_ignore_case(filename, ".nodes") {
        return open_project(bytes, filename, run);
    }
    run.check()?;
    if bytes.len() > MAX_FIGURE_INPUT {
        return fail("INPUT_LIMIT", "Figure exceeds the input budget.", 0, "");
    }
    let report = container::decode_figure(bytes, MAX_FIGURE_OUTPUT)?;
    run.check()?;
    if report.payload.len() > MAX_FIGURE_OUTPUT {
        return fail("OUTPUT_LIMIT", "Figure exceeds the output budget.", 0, "");
    }
    let figure = match report.figure {
        Ok(figure) => figure,
        Err(error) => return Err(error),
    };
    if let Some(issue) = figure.diagnostics.iter().find(|d| d.error) {
        return Err(decode(issue.code, issue.message.clone(), issue.offset.unwrap_or(0), ""));
    }
    if figure.end != report.payload.len() {
        return fail("TRAILING_FIGURE_BYTES", "Standalone figure has unexplained trailing bytes.", figure.end, "");
    }
    let name = filename[..filename.len() - ".nodes".len()].to_string();
    let meta = figure_meta(name.clone(), figure.clone());
    let mut settings = Record::default();
    settings.set("fps", Field::Int(0));
    settings.set("tweenCount", Field::Int(0));
    (run.progress)("Figure indexed", 1.0);
    Ok(Document {
        format: SourceFormat::Nodes,
        version: figure.version,
        build: figure.build,
        name,
        payload: report.payload,
        sha256: report.sha256,
        settings,
        legacy_background: None,
        figures: vec![meta],
        sounds: Vec::new(),
        sprites: Vec::new(),
        movieclips: Vec::new(),
        frames: Vec::new(),
        issues: figure.diagnostics.clone(),
        normal: layout::pose_layout(figure.version, figure.build, false),
        connector: layout::pose_layout(figure.version, figure.build, true),
    })
}

pub(crate) fn ends_with_ignore_case(name: &str, suffix: &str) -> bool {
    name.len() >= suffix.len() && name.is_char_boundary(name.len() - suffix.len()) && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

fn figure_meta(name: String, figure: Figure) -> FigureMeta {
    let mut sorted_ids: Vec<i32> = figure.nodes.iter().map(|n| n.id).collect();
    sorted_ids.sort_unstable();
    let connectors = figure.nodes.iter().enumerate().filter(|(_, n)| n.connector.is_some()).map(|(i, _)| i).collect();
    FigureMeta { name, figure, sorted_ids, connectors }
}

/// `openProject(bytes, {filename})`: unwraps the container and reads a project or, for `.nodemc`, a movie clip.
fn open_project(bytes: &[u8], filename: &str, run: &mut Run) -> Result<Document> {
    run.check()?;
    if bytes.len() > MAX_INPUT {
        return fail("INPUT_LIMIT", format!("Input exceeds the {MAX_INPUT}-byte limit."), 0, "");
    }
    (run.progress)("Decompressing container", 0.02);
    let gunzip = |data: &[u8]| inflate::inflate(data, Format::Gzip, MAX_OUTPUT).map_err(|message| decode("DECOMPRESSION_FAILED", message, 0, ""));
    let payload = if bytes.len() >= 12 && bytes[..9] == [1, 2, 3, 4, 5, 6, 7, 8, 9] {
        if bytes[9] != 31 || bytes[10] != 139 {
            return fail("BAD_CONTAINER", "The 9-byte project prefix must be followed by gzip.", 9, "");
        }
        gunzip(&bytes[9..])?
    } else if bytes.len() >= 2 && bytes[0] == 31 && bytes[1] == 139 {
        gunzip(bytes)?
    } else {
        bytes.to_vec()
    };
    run.check()?;
    if payload.len() > MAX_OUTPUT {
        return fail("OUTPUT_LIMIT", format!("Payload exceeds the {MAX_OUTPUT}-byte limit."), 0, "");
    }
    let mut document = if ends_with_ignore_case(filename, ".nodemc") { parse_movieclip(payload, run)? } else { parse_project(payload, run)? };
    document.sha256 = container::sha256_hex(bytes);
    (run.progress)("Project indexed", 1.0);
    Ok(document)
}

/// The running totals every frame of a file counts against.
#[derive(Default)]
struct Totals {
    instances: usize,
    poses: usize,
    frames: usize,
}

fn read_figures(r: &mut BinaryReader, count: usize, run: &mut Run, phase: &str, base: f64) -> Result<Vec<FigureMeta>> {
    let mut figures = Vec::new();
    for index in 0..count {
        let name = r.string("figure.name")?;
        let data_start = r.offset;
        let figure = nodes::parse(r.bytes, nodes::Options { offset: r.offset, little_endian: false, embedded: true })?;
        r.offset = figure.end;
        if figure.has_errors() {
            return r.fail("INVALID_FIGURE_REFERENCES", format!("Figure {index} has invalid references."), "figures", data_start);
        }
        figures.push(figure_meta(name, figure));
        if index % 32 == 0 {
            (run.progress)(&format!("{phase} {} / {count}", index + 1), base + 0.3 * index as f64 / count.max(1) as f64);
            run.check()?;
        }
    }
    Ok(figures)
}

/// The pixels of an image sprite, after its type byte and name.
fn read_image(r: &mut BinaryReader, build: i32, pixel_limit: &str, length_message: &str) -> Result<SpriteKind> {
    let alpha = r.flag()?;
    r.flag()?;
    for _ in 0..4 {
        r.f32()?;
    }
    if build >= 9 {
        r.flag()?;
    }
    let width = r.count("sprite.width", 32768)?;
    let height = r.count("sprite.height", 32768)?;
    if width * height > MAX_PIXELS {
        return r.fail("PIXEL_LIMIT", pixel_limit, "", r.offset);
    }
    let channels = if alpha { 4 } else { 3 };
    let n = r.count("sprite.pixelBytes", MAX_OUTPUT as i64)?;
    if n != width * height * channels {
        return r.fail("BAD_IMAGE_LENGTH", length_message, "", r.offset);
    }
    let pixels = r.skip(n, "sprite.pixels")?;
    Ok(SpriteKind::Image { channels, width, height, pixels })
}

fn read_i32s(r: &mut BinaryReader, n: usize) -> Result<Vec<i32>> {
    let mut values = Vec::with_capacity(n.min((r.bytes.len() - r.offset) / 4));
    for _ in 0..n {
        values.push(r.i32()?);
    }
    Ok(values)
}

/// `parseProjectPayload(payload)`.
fn parse_project(payload: Vec<u8>, run: &mut Run) -> Result<Document> {
    run.check()?;
    if payload.len() > MAX_OUTPUT {
        return fail("OUTPUT_LIMIT", "Payload exceeds 512 MiB.", 0, "");
    }
    let mut r = BinaryReader::new(&payload, 0);
    let version = r.i32()?;
    let build = if version >= 401 { r.i32()? } else { 1 };
    if version < 1 || build < 0 {
        return r.fail(
            "INVALID_PROJECT_PROFILE",
            format!("Project version must be positive and build nonnegative; got {version}/{build}."),
            "header",
            0,
        );
    }
    let guessed = !(layout::KNOWN_MIN_VERSION..=layout::KNOWN_MAX_VERSION).contains(&version) || build > layout::KNOWN_MAX_BUILD;
    if guessed {
        (run.progress)(&format!("Trying untested project layout {version}/{build}"), 0.03);
    }
    let name = r.string("project.name")?;
    let header = layout::read_project_header(&mut r, version, build)?;
    let mut issues = Vec::new();
    if guessed {
        issues.push(nodes::unverified_layout("stknds", version, build));
    }
    let normal = layout::pose_layout(version, build, false);
    let connector = layout::pose_layout(version, build, true);
    let count = r.count("figureLibrary", MAX_ASSETS)?;
    let figures = read_figures(&mut r, count, run, "Indexing figure", 0.05)?;
    let count = if version >= 160 { r.count("soundLibrary", MAX_ASSETS)? } else { 0 };
    let mut sounds = Vec::new();
    for _ in 0..count {
        sounds.push(r.string("sound.name")?);
    }
    let count = if version >= 400 { r.count("spriteLibrary", MAX_ASSETS)? } else { 0 };
    let mut sprites = Vec::new();
    let mut starts = Vec::new();
    for _ in 0..count {
        let start = r.offset;
        let ty = r.u8()?;
        let name = r.string("sprite.name")?;
        let kind = match ty {
            1 => {
                let n = r.count("spriteGroup.members", MAX_ASSETS)?;
                let members = read_i32s(&mut r, n)?;
                SpriteKind::Group { members: members.into_iter().map(|m| m as i64 as usize).collect() }
            }
            0 => read_image(&mut r, build, "Sprite exceeds pixel limit.", "Image byte count does not match dimensions/channels.")?,
            _ => return r.fail("UNSUPPORTED_SPRITE_TYPE", format!("Unknown sprite type {ty}."), "sprites", start),
        };
        sprites.push(Sprite { name, kind });
        starts.push(start);
    }
    for (index, sprite) in sprites.iter().enumerate() {
        if let SpriteKind::Group { members } = &sprite.kind {
            for &id in members {
                if !matches!(sprites.get(id).map(|s| &s.kind), Some(SpriteKind::Image { .. })) {
                    let id = id as i64 as i32;
                    return r.fail("BAD_SPRITE_GROUP_REFERENCE", format!("Group {index} references non-image {id}."), "sprites", starts[index]);
                }
            }
        }
    }
    let clip_count = if version >= 300 { r.count("movieclipLibrary", MAX_ASSETS)? } else { 0 };
    let mut totals = Totals::default();
    let mut context = Context { version, build, figures: &figures, sounds: sounds.len(), sprites: &sprites, clips: clip_count, normal: &normal, connector: &connector };
    let mut movieclips = Vec::new();
    for index in 0..clip_count {
        let name = r.string("movieclip.name")?;
        let frame_count = r.count("movieclip.frames", MAX_FRAMES as i64)?;
        let fps = r.count("movieclip.fps", 1000)? as i32;
        let tween_count = r.count("movieclip.tween", 10_000)? as i32;
        let auto_tween = r.flag()?;
        r.flag()?;
        r.i32()?;
        let mut frames = Vec::new();
        for _ in 0..frame_count {
            frames.push(read_clip_frame(&mut r, &mut context, &mut totals)?);
        }
        r.i32()?;
        movieclips.push(Clip { name, fps, tween_count, auto_tween, frames });
        (run.progress)(&format!("Parsing movie clip {} / {clip_count}", index + 1), 0.36 + 0.48 * (index + 1) as f64 / clip_count.max(1) as f64);
        run.check()?;
    }
    let count = r.count("mainTimeline.frames", MAX_FRAMES as i64)?;
    let mut frames = Vec::new();
    for index in 0..count {
        frames.push(read_main_frame(&mut r, &mut context, &mut totals)?);
        if index % 128 == 127 {
            run.check()?;
        }
    }
    layout::read_project_trailer(&mut r, version, build)?;
    if r.offset != payload.len() {
        let rest = payload.len() - r.offset;
        return r.fail(
            "TRAILING_PROJECT_BYTES",
            format!("{rest} bytes remain after the version-conditioned trailer. Refusing a potentially misaligned parse."),
            "trailer",
            r.offset,
        );
    }
    let document = Document {
        format: SourceFormat::Stknds,
        version,
        build,
        name,
        sha256: String::new(),
        settings: header.settings,
        legacy_background: header.legacy_background,
        figures,
        sounds,
        sprites,
        movieclips,
        frames,
        issues,
        normal,
        connector,
        payload,
    };
    validate_semantics(&document)?;
    Ok(document)
}

/// `parseMovieClipPayload(payload)`: the standalone clip envelope, whose asset tables precede one clip timeline.
fn parse_movieclip(payload: Vec<u8>, run: &mut Run) -> Result<Document> {
    run.check()?;
    if payload.len() > MAX_OUTPUT {
        return fail("OUTPUT_LIMIT", "Movie clip payload exceeds 512 MiB.", 0, "");
    }
    let mut r = BinaryReader::new(&payload, 0);
    let version = r.i32()?;
    let build = if version >= 402 { r.i32()? } else { 1 };
    if version < 1 || build < 0 {
        return r.fail(
            "INVALID_MOVIECLIP_PROFILE",
            format!("Movie-clip version must be positive and build nonnegative; got {version}/{build}."),
            "header",
            0,
        );
    }
    let guessed = !((300..=431).contains(&version) && build <= 117 || nodes::corpus_profile(version, build));
    if guessed {
        (run.progress)(&format!("Trying untested movie-clip layout {version}/{build}"), 0.03);
    }
    let name = r.string("movieclip.name")?;
    let frame_count = r.count("movieclip.frames", MAX_FRAMES as i64)?;
    let figure_count = r.count("figureLibrary", MAX_ASSETS)?;
    let sprite_count = if version >= 400 { r.count("spriteLibrary", MAX_ASSETS)? } else { 0 };
    let sound_count = r.count("soundLibrary", MAX_ASSETS)?;
    let thumbnails = r.count("thumbnails.count", MAX_FRAMES as i64)? as u64;
    let width = r.count("thumbnails.width", 32768)? as u64;
    let height = r.count("thumbnails.height", 32768)? as u64;
    let thumbnail_bytes = thumbnails * width * height * 4;
    if thumbnail_bytes > (1u64 << 53) - 1 || thumbnail_bytes > MAX_OUTPUT as u64 {
        return r.fail("THUMBNAIL_LIMIT", "Movie-clip thumbnails exceed the byte budget.", "", r.offset);
    }
    r.skip(thumbnail_bytes as usize, "thumbnails.RGBA")?;
    let mut a = layout::Fields::new(&mut r);
    a.read("fps", layout::Type::I32)?;
    a.read("tweenCount", layout::Type::I32)?;
    a.read("autoTween", layout::Type::Flag)?;
    a.read("clipFlag", layout::Type::Flag)?;
    a.read("nextInstanceId", layout::Type::I32)?;
    let settings = a.record;
    let mut issues = Vec::new();
    if guessed {
        issues.push(nodes::unverified_layout("nodemc", version, build));
    }
    let normal = layout::pose_layout(version, build, false);
    let connector = layout::pose_layout(version, build, true);
    let figures = read_figures(&mut r, figure_count, run, "Indexing movie-clip figure", 0.1)?;
    let mut sprites = Vec::new();
    let mut ids: HashMap<i32, usize> = HashMap::new();
    let mut sources: Vec<Option<Vec<i32>>> = Vec::new();
    for index in 0..sprite_count {
        let ty = r.u8()?;
        if ty != 0 && ty != 1 {
            return r.fail("UNSUPPORTED_SPRITE_TYPE", format!("Unknown sprite type {ty}."), "", r.offset);
        }
        let name = r.string("sprite.name")?;
        let library_id = r.i32()?;
        if ids.contains_key(&library_id) {
            return r.fail("DUPLICATE_SPRITE_ID", "Duplicate movie-clip sprite library ID.", "", r.offset);
        }
        ids.insert(library_id, index);
        if ty == 1 {
            let n = r.count("spriteGroup.members", MAX_ASSETS)?;
            sources.push(Some(read_i32s(&mut r, n)?));
            sprites.push(Sprite { name, kind: SpriteKind::Group { members: Vec::new() } });
        } else {
            let kind = read_image(&mut r, build, "Sprite exceeds pixel budget.", "Sprite pixel count differs from its dimensions.")?;
            sources.push(None);
            sprites.push(Sprite { name, kind });
        }
    }
    for index in 0..sprites.len() {
        let Some(source) = &sources[index] else { continue };
        let mut members = Vec::with_capacity(source.len());
        for &id in source {
            match ids.get(&id) {
                Some(&member) if matches!(sprites[member].kind, SpriteKind::Image { .. }) => members.push(member),
                _ => return r.fail("BAD_SPRITE_GROUP_REFERENCE", format!("Missing image {id} in sprite group."), "", r.offset),
            }
        }
        sprites[index].kind = SpriteKind::Group { members };
    }
    let mut sounds = Vec::new();
    for _ in 0..sound_count {
        sounds.push(r.string("sound.name")?);
    }
    let mut totals = Totals::default();
    let mut context = Context { version, build, figures: &figures, sounds: sounds.len(), sprites: &sprites, clips: 0, normal: &normal, connector: &connector };
    let mut frames = Vec::new();
    for index in 0..frame_count {
        frames.push(read_clip_frame(&mut r, &mut context, &mut totals)?);
        if index % 32 == 31 {
            run.check()?;
        }
    }
    if r.offset != payload.len() {
        let rest = payload.len() - r.offset;
        return r.fail("TRAILING_MOVIECLIP_BYTES", format!("{rest} unexplained bytes after the movie clip."), "", r.offset);
    }
    let clip = Clip {
        name: name.clone(),
        fps: settings.num("fps").unwrap_or(0.0) as i32,
        tween_count: settings.num("tweenCount").unwrap_or(0.0) as i32,
        auto_tween: settings.truthy("autoTween"),
        frames,
    };
    let document = Document {
        format: SourceFormat::Nodemc,
        version,
        build,
        name,
        sha256: String::new(),
        settings,
        legacy_background: None,
        figures,
        sounds,
        sprites,
        movieclips: vec![clip],
        frames: Vec::new(),
        issues,
        normal,
        connector,
        payload,
    };
    validate_semantics(&document)?;
    Ok(document)
}

/// What frame readers check references against.
struct Context<'a> {
    version: i32,
    build: i32,
    figures: &'a [FigureMeta],
    sounds: usize,
    sprites: &'a [Sprite],
    /// Movie clips an instance of a main frame may refer to (`expectedMovieclips`).
    clips: usize,
    normal: &'a PoseLayout,
    connector: &'a PoseLayout,
}

fn count_frame(r: &BinaryReader, totals: &mut Totals) -> Result<()> {
    totals.frames += 1;
    if totals.frames > MAX_FRAMES {
        return r.fail("FRAME_LIMIT", "Too many frames in the whole project.", "", r.offset);
    }
    Ok(())
}

fn read_clip_frame(r: &mut BinaryReader, c: &mut Context, totals: &mut Totals) -> Result<Frame> {
    count_frame(r, totals)?;
    r.f32()?;
    if c.version >= 310 {
        r.f32()?;
        r.f32()?;
    }
    let sound = r.i32()?;
    if sound < -1 || sound as i64 >= c.sounds as i64 {
        return r.fail("BAD_SOUND_REFERENCE", format!("Sound index {sound} is absent."), "", r.offset);
    }
    let n = r.count("clipFrame.instances", MAX_INSTANCES)?;
    let mut instances = Vec::new();
    for _ in 0..n {
        instances.push(read_instance(r, c, totals, true)?);
    }
    let joins = read_joins(r, c, &instances, true)?;
    Ok(Frame { settings: None, instances, joins, texts: Vec::new(), camera: None })
}

fn read_main_frame(r: &mut BinaryReader, c: &mut Context, totals: &mut Totals) -> Result<Frame> {
    count_frame(r, totals)?;
    let settings = layout::read_main_settings(r, c.version)?;
    let n = r.count("mainFrame.instances", MAX_INSTANCES)?;
    let mut instances = Vec::new();
    for _ in 0..n {
        instances.push(read_instance(r, c, totals, false)?);
    }
    let joins = read_joins(r, c, &instances, c.version >= 174)?;
    let texts_count = if c.version >= 150 { r.count("mainFrame.texts", 10_000)? } else { 0 };
    let mut texts = Vec::new();
    for index in 0..texts_count {
        texts.push(layout::read_project_text(r, c.version, index)?);
    }
    let camera = layout::read_camera(r, c.version)?;
    let sound = settings.num("soundIndex").unwrap_or(-1.0);
    if sound < -1.0 || sound >= c.sounds as f64 {
        return r.fail("BAD_SOUND_REFERENCE", format!("Sound {sound} is absent."), "", r.offset);
    }
    Ok(Frame { settings: Some(settings), instances, joins, texts, camera: Some(camera) })
}

fn read_instance(r: &mut BinaryReader, c: &Context, totals: &mut Totals, clip: bool) -> Result<Instance> {
    let start = r.offset;
    let ty = if c.version >= if clip { 400 } else { 300 } { r.i32()? } else { 0 };
    let asset = r.i32()?;
    if !(0..=3).contains(&ty) || clip && ty == 1 {
        let place = if clip { "movie clip" } else { "main" };
        return r.fail("UNSUPPORTED_INSTANCE_TYPE", format!("Unsupported instance type {ty} in {place} frame."), "instance", start);
    }
    let exists = asset >= 0
        && match ty {
            0 => (asset as usize) < c.figures.len(),
            1 => (asset as usize) < c.clips,
            _ => (asset as usize) < c.sprites.len(),
        };
    if !exists {
        return r.fail("BAD_ASSET_REFERENCE", format!("Type {ty} asset {asset} does not exist."), "instance", start);
    }
    let asset = asset as usize;
    let kind_differs = match ty {
        2 => !matches!(c.sprites[asset].kind, SpriteKind::Image { .. }),
        3 => !matches!(c.sprites[asset].kind, SpriteKind::Group { .. }),
        _ => false,
    };
    if kind_differs {
        return r.fail("BAD_SPRITE_REFERENCE", "Sprite instance type differs from its asset.", "instance", start);
    }
    let header_start = r.offset;
    let fields = layout::read_instance_header(r, c.version, c.build, ty)?;
    totals.instances += 1;
    if totals.instances > MAX_TOTAL_INSTANCES {
        return r.fail("INSTANCE_LIMIT", "Too many instances.", "", r.offset);
    }
    let mut poses_start = r.offset;
    if ty == 0 {
        let meta = &c.figures[asset];
        poses_start = layout::skip_pose_records(r, meta.figure.nodes.len(), &meta.connectors, c.normal, c.connector)?.0;
        totals.poses += meta.figure.nodes.len();
        if totals.poses > MAX_TOTAL_POSES {
            return r.fail("POSE_LIMIT", "Too many node poses.", "", r.offset);
        }
    }
    Ok(Instance { ty, asset, fields, header_start, poses_start })
}

fn read_joins(r: &mut BinaryReader, c: &Context, instances: &[Instance], present: bool) -> Result<Vec<Join>> {
    let n = if present { r.count("joins", MAX_INSTANCES)? } else { 0 };
    let mut by_id: HashMap<i64, usize> = HashMap::new();
    for (k, instance) in instances.iter().enumerate() {
        let id = instance.id() as i64;
        if id < 0 {
            return r.fail("INVALID_INSTANCE_ID", format!("Negative instance ID {id}."), "instance.id", instance.header_start);
        }
        if by_id.insert(id, k).is_some() {
            return r.fail("DUPLICATE_INSTANCE_ID", format!("Instance ID {id} appears twice in one frame."), "instance.id", instance.header_start);
        }
    }
    let mut joins = Vec::new();
    let mut children = std::collections::HashSet::new();
    for _ in 0..n {
        let start = r.offset;
        let child = r.i32()?;
        let parent_id = r.i32()?;
        let node_id = r.i32()?;
        let relative_rotation = if c.build >= 53 { Some(r.f32()?) } else { None };
        let parent_index = by_id.get(&(parent_id as i64)).copied();
        let (true, Some(parent_index)) = (child >= 0 && (child as usize) < instances.len(), parent_index) else {
            return r.fail("BAD_JOIN_INSTANCE", "Join has an absent child index or parent ID.", "join", start);
        };
        if !children.insert(child) {
            return r.fail("DUPLICATE_JOIN_CHILD", "An instance cannot have multiple join parents.", "join", start);
        }
        let parent = &instances[parent_index];
        if parent.ty == 0 && c.figures[parent.asset].sorted_ids.binary_search(&node_id).is_err() {
            return r.fail("BAD_JOIN_NODE", format!("Join target node {node_id} is absent."), "join", start);
        }
        joins.push(Join { child, parent_id, parent_index, node_id, relative_rotation });
    }
    // A cyclic parent chain is not a valid rig.
    let mut parents: Vec<(usize, usize)> = Vec::new();
    let mut parent_of: HashMap<usize, usize> = HashMap::new();
    for join in &joins {
        if parent_of.insert(join.child as usize, join.parent_index).is_none() {
            parents.push((join.child as usize, join.parent_index));
        }
    }
    let mut finished = std::collections::HashSet::new();
    for &(k, _) in &parents {
        let mut visited = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut x = k;
        while let Some(&parent) = parent_of.get(&x) {
            if finished.contains(&x) {
                break;
            }
            if !seen.insert(x) {
                return r.fail("CYCLIC_JOINS", "Cycle in instance joins.", "", r.offset);
            }
            visited.push(x);
            x = parent;
        }
        finished.extend(visited);
    }
    Ok(joins)
}

/// `validateProjectSemantics(doc)`: frame rates and the cursors into clips and sprite groups.
fn validate_semantics(doc: &Document) -> Result<()> {
    let fps = |value: Option<f64>, at: usize, path: &str| -> Result<()> {
        match value {
            Some(v) if v.fract() == 0.0 && (1.0..=1000.0).contains(&v) => Ok(()),
            v => {
                let shown = v.map_or("undefined".to_string(), crate::adapter::js_number);
                fail("INVALID_FPS", format!("{path} must be in 1..1000; got {shown}."), at, path)
            }
        }
    };
    fps(doc.settings.num("fps"), doc.settings.start("fps").unwrap_or(0), "project.fps")?;
    for (index, clip) in doc.movieclips.iter().enumerate() {
        fps(Some(clip.fps as f64), 0, &format!("movieclips[{index}].fps"))?;
    }
    for frames in std::iter::once(&doc.frames).chain(doc.movieclips.iter().map(|c| &c.frames)) {
        for frame in frames {
            for inst in &frame.instances {
                if inst.ty == 1 {
                    let count = doc.movieclips[inst.asset].frames.len();
                    for key in ["currentFrameIndex", "startFrameIndex"] {
                        let value = inst.num(key);
                        if value < 0.0 || value >= count.max(1) as f64 {
                            let at = inst.fields.start(key).unwrap_or(0);
                            let value = value as i64;
                            return fail("BAD_CLIP_CURSOR", format!("{key} {value} is outside the {count}-frame movie clip."), at, key);
                        }
                    }
                } else if inst.ty == 3 {
                    let SpriteKind::Group { members } = &doc.sprites[inst.asset].kind else { continue };
                    let count = members.len();
                    let value = inst.num("groupFrame");
                    if value < 0.0 || value >= count.max(1) as f64 {
                        let at = inst.fields.start("groupFrame").unwrap_or(0);
                        let value = value as i64;
                        return fail("BAD_SPRITE_CURSOR", format!("Sprite group frame {value} is outside its {count} images."), at, "groupFrame");
                    }
                }
            }
        }
    }
    Ok(())
}

/// The pixels of an image sprite, or of the legacy background.
pub(crate) fn pixels(doc: &Document, range: (usize, usize)) -> &[u8] {
    &doc.payload[range.0..range.1]
}
