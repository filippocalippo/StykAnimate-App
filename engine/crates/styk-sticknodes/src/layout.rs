//! Version-conditioned project record layouts (the former JavaScript `decoder/project-layout.mjs`), established by static
//! analysis of the Android loader; no application code is distributed.
//!
//! The settings, style, text and camera records are kept as the JavaScript keeps them, as ordered fields, because the
//! importer copies them into the document's metadata as they are.

use styk_doc::Value;

use crate::binary::BinaryReader;
use crate::color::Color;
use crate::error::Result;
use crate::out;

/// `KNOWN_PROJECT_LAYOUT`.
pub(crate) const KNOWN_MIN_VERSION: i32 = 110;
pub(crate) const KNOWN_MAX_VERSION: i32 = 431;
pub(crate) const KNOWN_MAX_BUILD: i32 = 117;

/// One field's value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Field {
    Int(i32),
    Num(f64),
    Bool(bool),
    Color(Color),
    Text(String),
    List(Vec<Field>),
    Record(Record),
}

impl Field {
    fn value(&self) -> Value {
        match self {
            Field::Int(v) => Value::Num(*v as f64),
            Field::Num(v) => Value::Num(*v),
            Field::Bool(v) => Value::Bool(*v),
            Field::Color(c) => c.value(),
            Field::Text(t) => Value::str(t),
            Field::List(items) => Value::array(items.iter().map(Field::value).collect()),
            Field::Record(r) => r.compact(),
        }
    }

    /// JavaScript truthiness.
    fn truthy(&self) -> bool {
        match self {
            Field::Int(v) => *v != 0,
            Field::Num(v) => *v != 0.0 && !v.is_nan(),
            Field::Bool(v) => *v,
            Field::Text(t) => !t.is_empty(),
            Field::Color(_) | Field::List(_) | Field::Record(_) => true,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Field::Int(v) => Some(*v as f64),
            Field::Num(v) => Some(*v),
            _ => None,
        }
    }
}

/// A record as `recordReader` fills it: fields in the order they were set, and where each read one started.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Record {
    fields: Vec<(&'static str, Field)>,
    starts: Vec<(&'static str, usize)>,
}

impl Record {
    pub fn get(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|(key, _)| *key == name).map(|(_, field)| field)
    }

    /// The field as a number (`undefined` when absent or not a number).
    pub fn num(&self, name: &str) -> Option<f64> {
        self.get(name).and_then(Field::number)
    }

    pub fn truthy(&self, name: &str) -> bool {
        self.get(name).is_some_and(Field::truthy)
    }

    pub fn color(&self, name: &str) -> Option<Color> {
        match self.get(name) {
            Some(Field::Color(c)) => Some(*c),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name) {
            Some(Field::Text(t)) => Some(t),
            _ => None,
        }
    }

    pub fn record(&self, name: &str) -> Option<&Record> {
        match self.get(name) {
            Some(Field::Record(r)) => Some(r),
            _ => None,
        }
    }

    pub fn list(&self, name: &str) -> &[Field] {
        match self.get(name) {
            Some(Field::List(items)) => items,
            _ => &[],
        }
    }

    /// Where the field was read (`fieldRanges[name].start`).
    pub fn start(&self, name: &str) -> Option<usize> {
        self.starts.iter().find(|(key, _)| *key == name).map(|(_, at)| *at)
    }

    pub fn set(&mut self, name: &'static str, field: Field) {
        match self.fields.iter_mut().find(|(key, _)| *key == name) {
            Some(slot) => slot.1 = field,
            None => self.fields.push((name, field)),
        }
    }

    /// `compact(record)` of the adapter: the fields as an object, without the decoder's byte ranges.
    pub fn compact(&self) -> Value {
        let entries: Vec<(&'static str, Value)> = self.fields.iter().map(|(key, field)| (*key, field.value())).collect();
        out::obj(&entries)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Type {
    Flag,
    U8,
    I8,
    I16,
    I32,
    F32,
    Color,
    Text,
}

impl Type {
    fn width(self) -> usize {
        match self {
            Type::Flag | Type::U8 | Type::I8 => 1,
            Type::I16 => 2,
            Type::I32 | Type::F32 | Type::Color => 4,
            Type::Text => 0,
        }
    }
}

fn read(r: &mut BinaryReader, ty: Type, name: &str) -> Result<Field> {
    Ok(match ty {
        Type::Flag => Field::Bool(r.flag()?),
        Type::U8 => Field::Int(r.u8()?),
        Type::I8 => Field::Int(r.i8()?),
        Type::I16 => Field::Int(r.i16()?),
        Type::I32 => Field::Int(r.i32()?),
        Type::F32 => Field::Num(r.f32()?),
        Type::Color => Field::Color(r.color()?),
        Type::Text => Field::Text(r.string(name)?),
    })
}

/// `recordReader(r, target)`: `field(name, type, present, fallback)` reads a field when the version stores it, and
/// otherwise sets the fallback (or nothing).
pub(crate) struct Fields<'r, 'a> {
    pub r: &'r mut BinaryReader<'a>,
    pub record: Record,
}

impl<'r, 'a> Fields<'r, 'a> {
    pub fn new(r: &'r mut BinaryReader<'a>) -> Fields<'r, 'a> {
        Fields { r, record: Record::default() }
    }

    pub fn read(&mut self, name: &'static str, ty: Type) -> Result<()> {
        let start = self.r.offset;
        let value = read(self.r, ty, name)?;
        self.record.set(name, value);
        self.record.starts.push((name, start));
        Ok(())
    }

    pub fn when(&mut self, name: &'static str, ty: Type, present: bool, fallback: Option<Field>) -> Result<()> {
        if present {
            return self.read(name, ty);
        }
        if let Some(fallback) = fallback {
            self.record.set(name, fallback);
        }
        Ok(())
    }

    pub fn f32(&mut self, name: &'static str) -> Result<()> {
        self.read(name, Type::F32)
    }
}

use Field::{Bool as B, Num as N};

/// `readStyle(r, v, b)`.
pub(crate) fn read_style(r: &mut BinaryReader, v: i32, b: i32) -> Result<Record> {
    let mut a = Fields::new(r);
    a.when("opacity", Type::F32, v >= 220, Some(N(1.0)))?;
    a.when("blur", Type::F32, v >= 220, Some(N(0.0)))?;
    if b >= 16 {
        a.read("motionBlur", Type::Flag)?;
        a.read("omnidirectionalBlur", Type::Flag)?;
        a.read("motionBlurAngle", Type::I32)?;
    } else if v >= 220 {
        a.read("legacyHorizontalBlur", Type::Flag)?;
        a.read("legacyVerticalBlur", Type::Flag)?;
    }
    a.when("saturation", Type::F32, v >= 220, Some(N(1.0)))?;
    a.when("pixelation", Type::I32, b >= 16, Some(N(0.0)))?;
    a.when("tintColor", Type::Color, v >= 220, None)?;
    a.when("tintAmount", Type::F32, v >= 220, Some(N(0.0)))?;
    a.when("hueShift", Type::F32, v >= 303, Some(N(0.0)))?;
    a.when("invert", Type::Flag, v >= 220, Some(B(false)))?;
    a.when("glow", Type::F32, v >= 230, Some(N(0.0)))?;
    a.when("glowColor", Type::Color, v >= 230, None)?;
    a.when("glowIntensity", Type::F32, v >= 242, Some(N(1.0)))?;
    a.when("outlineColor", Type::Color, b >= 32, None)?;
    a.when("outlineAlpha", Type::F32, b >= 32, Some(N(0.0)))?;
    a.when("outlineThickness", Type::F32, b >= 32, Some(N(0.0)))?;
    a.when("dropShadowColor", Type::Color, v >= 330, None)?;
    a.when("dropShadowAlpha", Type::F32, v >= 330, Some(N(0.0)))?;
    a.when("dropShadowDistance", Type::I32, v >= 330, Some(N(0.0)))?;
    a.when("dropShadowAngle", Type::I32, v >= 330, Some(N(0.0)))?;
    a.when("dropShadowBlur", Type::F32, v >= 330, Some(N(0.0)))?;
    Ok(a.record)
}

const CORNERS: [[&str; 2]; 4] = [["distortTlX", "distortTlY"], ["distortTrX", "distortTrY"], ["distortBlX", "distortBlY"], ["distortBrX", "distortBrY"]];
const SMART_STRETCH: [&str; 9] = [
    "smartStretchParameter0",
    "smartStretchParameter1",
    "smartStretchParameter2",
    "smartStretchParameter3",
    "smartStretchParameter4",
    "smartStretchParameter5",
    "smartStretchParameter6",
    "smartStretchParameter7",
    "smartStretchParameter8",
];
const PARAMETERS: [&str; 9] = ["parameter0", "parameter1", "parameter2", "parameter3", "parameter4", "parameter5", "parameter6", "parameter7", "parameter8"];

/// The corner distortion fields of a sprite instance, in the order the adapter lists them.
pub(crate) fn corners() -> &'static [[&'static str; 2]; 4] {
    &CORNERS
}

/// `readInstanceHeader(r, v, b, type)`: the instance's fields, its style under `style`, and where the header started.
pub(crate) fn read_instance_header(r: &mut BinaryReader, v: i32, b: i32, ty: i32) -> Result<Record> {
    let mut a = Fields::new(r);
    a.read("id", Type::I32)?;
    if ty == 0 {
        a.f32("scale")?;
    }
    let style = read_style(a.r, v, b)?;
    a.record.set("style", Field::Record(style));
    match ty {
        0 => {
            a.f32("x")?;
            a.f32("y")?;
            a.read("color", Type::Color)?;
            a.when("isLocked", Type::Flag, v >= 126, Some(B(false)))?;
            a.when("persistent", Type::Flag, v >= 180, Some(B(false)))?;
            a.when("visibleInOnionSkin", Type::Flag, b >= 15, Some(B(true)))?;
            a.when("tweenColors", Type::Flag, v >= 230, Some(B(false)))?;
            a.when("tweenMode", if b >= 78 { Type::I8 } else { Type::Flag }, v >= 230, Some(N(0.0)))?;
            a.when("scaleJoinedFigures", Type::Flag, v >= 244, Some(B(false)))?;
            a.when("pushJoinedFigures", Type::Flag, v >= 400, Some(B(false)))?;
            a.when("setStateOfJoins", Type::Flag, v >= 400, Some(B(false)))?;
            a.when("joinsState", Type::I32, v >= 400, Some(N(0.0)))?;
            a.when("useParentFilters", Type::Flag, v >= 310, Some(B(false)))?;
            a.when("lockedNodeId", Type::I32, v >= 248, Some(N(-1.0)))?;
            a.when("lockedNodeX", Type::F32, v >= 248, Some(N(0.0)))?;
            a.when("lockedNodeY", Type::F32, v >= 248, Some(N(0.0)))?;
        }
        1 => {
            a.when("useParentFilters", Type::Flag, v >= 310, Some(B(false)))?;
            a.f32("scale")?;
            a.f32("x")?;
            a.f32("y")?;
            a.read("currentFrameIndex", Type::I32)?;
            a.read("startFrameIndex", Type::I32)?;
            a.read("flipX", Type::I32)?;
            a.read("flipY", Type::I32)?;
            a.read("playMode", Type::I32)?;
            a.f32("volumeScale")?;
            a.read("playDuringDelay", Type::Flag)?;
            a.read("isLocked", Type::Flag)?;
            a.read("persistent", Type::Flag)?;
            a.when("tweenMode", Type::I8, b >= 78, Some(N(0.0)))?;
            a.when("visibleInOnionSkin", Type::Flag, b >= 15, Some(B(true)))?;
            a.f32("rotation")?;
            a.f32("secondaryRotation")?;
        }
        _ => {
            a.read("useParentFilters", Type::Flag)?;
            a.when("legacySpriteByte0", Type::U8, b < 2, None)?;
            a.when("legacySpriteByte1", Type::U8, b < 2, None)?;
            a.f32("scaleXYRatio")?;
            a.f32("scaleX")?;
            a.f32("scaleY")?;
            for [x, y] in CORNERS {
                a.when(x, Type::F32, b >= 110, Some(N(0.0)))?;
                a.when(y, Type::F32, b >= 110, Some(N(0.0)))?;
            }
            a.f32("pivotX")?;
            a.f32("pivotY")?;
            a.f32("x")?;
            a.f32("y")?;
            a.f32("rotation")?;
            a.read("flipX", Type::Flag)?;
            a.read("flipY", Type::Flag)?;
            a.read("persistent", Type::Flag)?;
            a.when("tweenMode", Type::I8, b >= 78, Some(N(0.0)))?;
            a.when("visibleInOnionSkin", Type::Flag, b >= 15, Some(B(true)))?;
            a.read("lockState", Type::I32)?;
            a.read("smartStretchState", Type::I32)?;
            // Native sprite records append nine parameters only when smart stretch is on.
            if a.record.num("smartStretchState") != Some(0.0) {
                for name in SMART_STRETCH {
                    a.f32(name)?;
                }
            }
            if ty == 3 {
                a.read("groupFrame", Type::I32)?;
            }
        }
    }
    Ok(a.record)
}

/// `readProjectHeader(r, v, b)`: the settings record (with `fontUsage`), and the legacy background if there is one.
pub(crate) struct ProjectHeader {
    pub settings: Record,
    pub legacy_background: Option<LegacyBackground>,
}

pub(crate) struct LegacyBackground {
    pub legacy_fit: Option<bool>,
    pub scale_x: Option<f64>,
    pub scale_y: Option<f64>,
    pub width: usize,
    pub height: usize,
    pub pixels: (usize, usize),
}

pub(crate) fn read_project_header(r: &mut BinaryReader, v: i32, b: i32) -> Result<ProjectHeader> {
    let mut a = Fields::new(r);
    a.when("editorFlagD", Type::Flag, b >= 16, Some(B(false)))?;
    if v >= 220 {
        a.when("editorFlagE", Type::Flag, v >= 244, Some(B(false)))?;
        a.read("projectCredit", Type::Text)?;
        a.read("editorColor", Type::Color)?;
    }
    a.read("fps", Type::I32)?;
    a.when("tweenCount", Type::I32, v >= 176, Some(N(2.0)))?;
    a.when("editorFlagB", Type::Flag, v >= 127, Some(B(false)))?;
    a.when("editorFlagZ", Type::Flag, v >= 113, Some(B(false)))?;
    a.read("editorFlagA", Type::Flag)?;
    a.when("editorFlagC", Type::Flag, v >= 220, Some(B(false)))?;
    a.read("autoTween", Type::Flag)?;
    a.when("timelineFlagC", Type::Flag, v >= 127, Some(B(false)))?;
    a.when("legacyFlag", Type::Flag, (140..200).contains(&v), Some(B(false)))?;
    a.read("selectedFrame", Type::I32)?;
    a.when("nextTextId", Type::I32, v >= 176, Some(N(0.0)))?;
    a.when("nextInstanceId", Type::I32, v >= 300, Some(N(0.0)))?;
    a.when("nextLibraryId", Type::I32, v >= 300, Some(N(0.0)))?;
    let fonts = if v >= 400 { a.r.count("fonts", 10_000)? } else { 0 };
    let mut usage = Vec::new();
    for _ in 0..fonts {
        usage.push(B(a.r.flag()?));
    }
    a.record.set("fontUsage", Field::List(usage));
    let r = a.r;
    let lists = if v >= 400 { 3 } else if v >= 300 { 2 } else { 0 };
    for _ in 0..lists {
        let n = r.count("library order", 20_000)?;
        r.skip_i32s(n)?;
    }
    if v >= 300 {
        let outer = r.count("metadata.outer", 20_000)?;
        for _ in 0..outer {
            r.i32()?;
            let inner = r.count("metadata.inner", 20_000)?;
            for _ in 0..inner {
                r.i32()?;
                let pairs = r.count("metadata.pairs", 20_000)?;
                r.skip_i32s(pairs * 2)?;
            }
        }
    }
    let settings = std::mem::take(&mut a.record);
    let mut legacy_background = None;
    if (140..400).contains(&v) && r.flag()? {
        let (mut legacy_fit, mut scale_x, mut scale_y) = (None, None, None);
        if v < 170 {
            legacy_fit = Some(r.flag()?);
        } else {
            scale_x = Some(r.f32()?);
            scale_y = Some(r.f32()?);
        }
        let width = r.count("legacyBackground.width", 32768)?;
        let height = r.count("legacyBackground.height", 32768)?;
        if width * height > 64_000_000 {
            return r.fail("PIXEL_LIMIT", "Legacy background too large.", "", r.offset);
        }
        let pixels = r.skip(width * height * 3, "")?;
        legacy_background = Some(LegacyBackground { legacy_fit, scale_x, scale_y, width, height, pixels });
    }
    Ok(ProjectHeader { settings, legacy_background })
}

/// `readMainSettings(r, v, b)`.
pub(crate) fn read_main_settings(r: &mut BinaryReader, v: i32) -> Result<Record> {
    let mut a = Fields::new(r);
    a.read("isTweened", Type::Flag)?;
    a.when("useImageBackground", Type::Flag, v >= 140, Some(B(true)))?;
    a.when("useGradient", Type::Flag, v >= 200, Some(B(false)))?;
    a.when("expandedGradient", Type::Flag, v >= 200, Some(B(false)))?;
    a.when("stopSounds", Type::Flag, v >= 160, Some(B(false)))?;
    a.when("isDelayed", Type::Flag, v >= 200, Some(B(false)))?;
    a.when("delaySeconds", Type::F32, v >= 200, Some(N(0.0)))?;
    a.when("slowMotion", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("slowMotionTweenFrames", Type::I32, v >= 310, Some(N(0.0)))?;
    a.when("repeating", Type::Flag, v >= 330, Some(B(false)))?;
    a.when("repeatBackFrames", Type::I32, v >= 330, Some(N(0.0)))?;
    a.when("repeatLoops", Type::I32, v >= 330, Some(N(0.0)))?;
    a.when("tweenWhenRepeating", Type::Flag, v >= 330, Some(B(false)))?;
    a.when("cameraDuringDelay", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("easeIn", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("easeOut", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("interpolation", Type::I16, v >= 310, Some(N(0.0)))?;
    a.read("backgroundColor", Type::Color)?;
    a.when("backgroundGradientColor", Type::Color, v >= 200, None)?;
    a.when("soundIndex", Type::I32, v >= 160, Some(N(-1.0)))?;
    a.when("soundVolume", Type::F32, v >= 160, Some(N(1.0)))?;
    a.when("soundPan", Type::F32, v >= 310, Some(N(0.0)))?;
    a.when("soundPitch", Type::F32, v >= 310, Some(N(1.0)))?;
    Ok(a.record)
}

/// `readProjectText(r, v, b, index)`.
pub(crate) fn read_project_text(r: &mut BinaryReader, v: i32, index: usize) -> Result<Record> {
    let mut a = Fields::new(r);
    a.when("id", Type::I32, v >= 176, Some(N(index as f64)))?;
    a.when("fontIndex", Type::I32, v >= 244, Some(N(0.0)))?;
    a.f32("x")?;
    a.f32("y")?;
    a.f32("scale")?;
    a.read("text", Type::Text)?;
    a.read("color", Type::Color)?;
    a.read("align", Type::I32)?;
    a.when("rotation", Type::F32, v >= 237, Some(N(0.0)))?;
    a.when("opacity", Type::F32, v >= 237, Some(N(1.0)))?;
    a.when("aboveBars", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("isLocked", Type::Flag, v >= 310, Some(B(false)))?;
    a.when("hasShadow", Type::Flag, v >= 242, Some(B(false)))?;
    a.when("shadowColor", Type::Color, v >= 242, None)?;
    Ok(a.record)
}

/// `readCamera(r, v, b)`.
pub(crate) fn read_camera(r: &mut BinaryReader, v: i32) -> Result<Record> {
    let mut a = Fields::new(r);
    a.when("zoom", Type::F32, v >= 170, Some(N(1.0)))?;
    a.when("x", Type::F32, v >= 170, Some(N(0.0)))?;
    a.when("y", Type::F32, v >= 170, Some(N(0.0)))?;
    a.when("rotation", Type::F32, v >= 230, Some(N(0.0)))?;
    if v >= 310 {
        a.read("wobbleXY", Type::Flag)?;
        a.read("wobbleRotation", Type::Flag)?;
        a.read("wobbleScale", Type::Flag)?;
        a.read("wobbleXYIntensity", Type::I32)?;
        a.f32("wobbleRotationIntensity")?;
        a.f32("wobbleSpeed")?;
    } else if v >= 230 {
        a.read("legacyWobble", Type::Flag)?;
        a.f32("legacyWobbleIntensity")?;
        a.f32("wobbleSpeed")?;
    }
    a.when("widescreen", Type::Flag, v >= 220, Some(B(false)))?;
    a.when("legacyFlag", Type::Flag, (220..244).contains(&v), Some(B(false)))?;
    let mut bindings = Vec::new();
    if v >= 237 {
        let n = a.r.count("camera.bindings", 20_000)?;
        for _ in 0..n {
            let mut x = Fields::new(a.r);
            x.read("instanceId", Type::I32)?;
            x.read("nodeId", Type::I32)?;
            x.when("kind", Type::I32, v >= 300, Some(N(0.0)))?;
            for name in PARAMETERS {
                x.f32(name)?;
            }
            x.read("enabled", Type::Flag)?;
            bindings.push(Field::Record(x.record));
        }
    }
    a.record.set("bindings", Field::List(bindings));
    let mut secondary = Vec::new();
    if v >= 310 {
        let n = a.r.count("camera.secondaryBindings", 20_000)?;
        for _ in 0..n {
            let mut x = Fields::new(a.r);
            x.read("instanceId", Type::I32)?;
            for name in &PARAMETERS[..8] {
                x.f32(name)?;
            }
            secondary.push(Field::Record(x.record));
        }
    }
    a.record.set("secondaryBindings", Field::List(secondary));
    Ok(a.record)
}

/// `readProjectTrailer(r, v, b)`: read and checked; the importer keeps none of it.
pub(crate) fn read_project_trailer(r: &mut BinaryReader, v: i32, b: i32) -> Result<()> {
    if v >= 237 {
        let n = r.count("tweenLinks", 100_000)?;
        for _ in 0..n {
            r.i32()?;
            r.i32()?;
            r.flag()?;
            r.flag()?;
            if v >= 256 {
                r.i16()?;
            }
        }
    }
    if v >= 251 {
        r.i32()?;
        for _ in 0..5 {
            r.f32()?;
        }
        r.i32()?;
        for present in [v >= 300, v >= 300, true, true, v >= 300, v >= 310, v >= 310, true, b >= 84, b >= 84, b >= 84, b >= 84] {
            if present {
                r.flag()?;
            }
        }
        if b >= 79 {
            r.i8()?;
        }
        if b >= 84 {
            for _ in 0..7 {
                r.color()?;
            }
        }
    }
    if v >= 319 {
        let n = r.count("editorPairs", 100_000)?;
        r.skip_i32s(n * 2)?;
    }
    Ok(())
}

/// One field of a node's pose record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PoseField {
    IsStretchy,
    IsFloaty,
    IsSmartStretch,
    UseSegmentColor,
    UseCircleOutline,
    CircleIsHollow,
    UseGradient,
    ReverseGradient,
    GradientMode,
    UseSegmentScale,
    Scale,
    Length,
    Thickness,
    LocalAngle,
    DefaultLocalAngle,
    DefaultAngle,
    Color,
    GradientColor,
    CircleOutlineColor,
    UsePolyfillColor,
    PolyfillColor,
    RightTriangleDirection,
    SegmentCurveRadius,
    CurveCirculization,
    SegmentCurvePolyfillPrecision,
    TrapezoidTopThicknessRatio,
    TrapezoidThicknessStart,
    TrapezoidThicknessEnd,
    UseTrapezoidThicknessStart,
    UseTrapezoidThicknessEnd,
    TrapezoidIsRoundedStart,
    TrapezoidIsRoundedEnd,
    IsAngleLocked,
    LegacyAngleLockOffset,
    AngleLockIsMainNode,
    AngleLockOffsetMinuend,
    AngleLockOffsetSubtrahend,
    LegacyAngleLocked,
    LegacyAngleMain,
    AngleLockOffset,
    LegacyAngleRelativeStart,
    LegacyAngleRelativeMultiplier,
    IsDragLocked,
    LegacyDragLockMode,
    DragLockAngle,
    ConnectorLocalX,
    ConnectorLocalY,
    ConnectorValue,
    ConnectorPercent,
    ConnectorSmartStretchAncestralValue,
}

impl PoseField {
    /// The field's name in the JavaScript, for messages.
    pub fn name(self) -> &'static str {
        use PoseField::*;
        match self {
            IsStretchy => "is_stretchy",
            IsFloaty => "is_floaty",
            IsSmartStretch => "is_smart_stretch",
            UseSegmentColor => "use_segment_color",
            UseCircleOutline => "use_circle_outline",
            CircleIsHollow => "circle_is_hollow",
            UseGradient => "use_gradient",
            ReverseGradient => "reverse_gradient",
            GradientMode => "gradient_mode",
            UseSegmentScale => "use_segment_scale",
            Scale => "scale",
            Length => "length",
            Thickness => "thickness",
            LocalAngle => "local_angle",
            DefaultLocalAngle => "default_local_angle",
            DefaultAngle => "default_angle",
            Color => "color",
            GradientColor => "gradient_color",
            CircleOutlineColor => "circle_outline_color",
            UsePolyfillColor => "use_polyfill_color",
            PolyfillColor => "polyfill_color",
            RightTriangleDirection => "right_triangle_direction",
            SegmentCurveRadius => "segment_curve_radius_and_default_curve_radius",
            CurveCirculization => "curve_circulization",
            SegmentCurvePolyfillPrecision => "segment_curve_polyfill_precision",
            TrapezoidTopThicknessRatio => "trapezoid_top_thickness_ratio",
            TrapezoidThicknessStart => "trapezoid_thickness_start",
            TrapezoidThicknessEnd => "trapezoid_thickness_end",
            UseTrapezoidThicknessStart => "use_trapezoid_thickness_start",
            UseTrapezoidThicknessEnd => "use_trapezoid_thickness_end",
            TrapezoidIsRoundedStart => "trapezoid_is_rounded_start",
            TrapezoidIsRoundedEnd => "trapezoid_is_rounded_end",
            IsAngleLocked => "is_angle_locked",
            LegacyAngleLockOffset => "legacy_angle_lock_offset",
            AngleLockIsMainNode => "angle_lock_is_main_node",
            AngleLockOffsetMinuend => "angle_lock_offset_minuend",
            AngleLockOffsetSubtrahend => "angle_lock_offset_subtrahend",
            LegacyAngleLocked => "legacy_angle_locked",
            LegacyAngleMain => "legacy_angle_main",
            AngleLockOffset => "angle_lock_offset",
            LegacyAngleRelativeStart => "legacy_angle_relative_start",
            LegacyAngleRelativeMultiplier => "legacy_angle_relative_multiplier",
            IsDragLocked => "is_drag_locked",
            LegacyDragLockMode => "legacy_drag_lock_mode",
            DragLockAngle => "drag_lock_angle",
            ConnectorLocalX => "connector_local_x",
            ConnectorLocalY => "connector_local_y",
            ConnectorValue => "connector_value",
            ConnectorPercent => "connector_percent",
            ConnectorSmartStretchAncestralValue => "connector_smart_stretch_ancestral_value",
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PoseLayout {
    /// `(field, type, offset in the record)`.
    pub fields: Vec<(PoseField, Type, usize)>,
    pub size: usize,
}

/// `compilePoseLayout(v, b, connector)`.
pub(crate) fn pose_layout(v: i32, b: i32, connector: bool) -> PoseLayout {
    use PoseField::*;
    let mut fields = Vec::new();
    let mut size = 0;
    let mut a = |field: PoseField, ty: Type, when: bool| {
        if when {
            fields.push((field, ty, size));
            size += ty.width();
        }
    };
    a(IsStretchy, Type::Flag, true);
    a(IsFloaty, Type::Flag, b >= 48);
    a(IsSmartStretch, Type::Flag, v >= 248 && b < 22);
    a(UseSegmentColor, Type::Flag, true);
    a(UseCircleOutline, Type::Flag, v >= 256);
    a(CircleIsHollow, Type::Flag, b >= 21);
    a(UseGradient, Type::Flag, v >= 176);
    a(ReverseGradient, Type::Flag, v >= 176);
    a(GradientMode, Type::I16, b >= 20);
    a(UseSegmentScale, Type::Flag, true);
    a(Scale, Type::F32, true);
    a(Length, Type::F32, true);
    a(Thickness, Type::I32, true);
    a(LocalAngle, Type::F32, true);
    a(DefaultLocalAngle, Type::F32, v >= 259);
    a(DefaultAngle, Type::F32, v >= 259);
    a(Color, Type::Color, true);
    a(GradientColor, Type::Color, v >= 176);
    a(CircleOutlineColor, Type::Color, v >= 256);
    a(UsePolyfillColor, Type::Flag, v >= 230);
    a(PolyfillColor, Type::Color, v >= 230);
    a(RightTriangleDirection, Type::I16, v >= 259);
    a(SegmentCurveRadius, Type::I32, v >= 320);
    a(CurveCirculization, Type::Flag, b >= 20);
    a(SegmentCurvePolyfillPrecision, Type::I16, b >= 21);
    if v >= 320 {
        if b < 36 {
            a(TrapezoidTopThicknessRatio, Type::F32, true);
        } else {
            let ty = if b < 64 { Type::I32 } else { Type::F32 };
            a(TrapezoidThicknessStart, ty, true);
            a(TrapezoidThicknessEnd, ty, true);
            if b == 36 {
                a(UseTrapezoidThicknessStart, Type::Flag, true);
                a(UseTrapezoidThicknessEnd, Type::Flag, true);
            } else {
                a(TrapezoidIsRoundedStart, Type::Flag, true);
                a(TrapezoidIsRoundedEnd, Type::Flag, true);
                a(TrapezoidTopThicknessRatio, Type::F32, true);
            }
        }
    }
    if b >= 41 {
        if b <= 50 {
            a(IsAngleLocked, Type::Flag, true);
            a(LegacyAngleLockOffset, Type::F32, true);
        } else if b <= 56 {
            a(IsAngleLocked, Type::Flag, true);
            a(AngleLockIsMainNode, Type::Flag, true);
            a(AngleLockOffsetMinuend, Type::F32, true);
            a(AngleLockOffsetSubtrahend, Type::F32, true);
        } else if b <= 66 {
            a(LegacyAngleLocked, Type::Flag, true);
            a(LegacyAngleMain, Type::Flag, true);
            a(AngleLockOffset, Type::F32, true);
            a(LegacyAngleRelativeStart, Type::F32, b >= 63);
            a(LegacyAngleRelativeMultiplier, Type::I8, b >= 63);
        } else {
            a(AngleLockOffset, Type::F32, true);
        }
        a(IsDragLocked, Type::Flag, true);
        if b <= 45 {
            a(LegacyDragLockMode, Type::I16, true);
        } else {
            a(DragLockAngle, Type::F32, true);
        }
    }
    if connector && b >= 43 {
        a(ConnectorLocalX, Type::F32, true);
        a(ConnectorLocalY, Type::F32, true);
        a(ConnectorValue, Type::F32, true);
        a(ConnectorPercent, Type::F32, true);
    }
    if connector && b >= 65 {
        a(ConnectorSmartStretchAncestralValue, Type::F32, true);
    }
    PoseLayout { fields, size }
}

/// `skipPoseRecords(r, meta, layouts, true)`: checks every flag and float of an instance's poses, and skips them.
pub(crate) fn skip_pose_records(r: &mut BinaryReader, nodes: usize, connectors: &[usize], normal: &PoseLayout, connector: &PoseLayout) -> Result<(usize, usize)> {
    let start = r.offset;
    let total = nodes * normal.size + connectors.len() * (connector.size - normal.size);
    r.need(total, "node poses")?;
    let (bytes, mut pos, mut ci) = (r.bytes, start, 0);
    for i in 0..nodes {
        let is_connector = connectors.get(ci) == Some(&i);
        if is_connector {
            ci += 1;
        }
        let layout = if is_connector { connector } else { normal };
        for &(field, ty, offset) in &layout.fields {
            let at = pos + offset;
            match ty {
                Type::Flag if bytes[at] > 1 => {
                    return r.fail("INVALID_POSE_FLAG", format!("Node {i}: {} is not a boolean.", field.name()), "pose", at);
                }
                Type::F32 if !f32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]).is_finite() => {
                    return r.fail("NON_FINITE_POSE", format!("Node {i}: {} is not finite.", field.name()), "pose", at);
                }
                _ => {}
            }
        }
        pos += layout.size;
    }
    r.skip(total, "node poses")
}

/// A pose field's value, read from bytes already checked.
#[derive(Clone, Copy, Debug)]
pub(crate) enum PoseValue {
    Bool(bool),
    Num(f64),
    Color(Color),
}

pub(crate) fn pose_value(bytes: &[u8], ty: Type) -> PoseValue {
    match ty {
        Type::Flag => PoseValue::Bool(bytes[0] == 1),
        Type::U8 => PoseValue::Num(bytes[0] as f64),
        Type::I8 => PoseValue::Num(bytes[0] as i8 as f64),
        Type::I16 => PoseValue::Num(i16::from_be_bytes([bytes[0], bytes[1]]) as f64),
        Type::I32 => PoseValue::Num(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64),
        Type::F32 => PoseValue::Num(f32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64),
        Type::Color => PoseValue::Color(Color::abgr(bytes)),
        Type::Text => unreachable!("pose records hold no text"),
    }
}
