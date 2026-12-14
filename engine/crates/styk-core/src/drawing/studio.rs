//! The Draw workspace's own state (`src/drawing-controller.mjs` `settings`, the per-tool tips, the colours): the tool and
//! its variants, a tip per painting tool, the colour pair, mirror painting, the pressure curve and the fill options, with
//! the registry's drawing commands and the view models the stage header (the quick bar) and Properties draw.
//!
//! Pixels are not here: the stroke in progress is [`super::live`]'s, the cel's tiles the drawing worker's, the history
//! the document session's.

use super::brush::{self, Key, LINEAR_CURVE, Tip};
use crate::commands::CommandId;
use crate::i18n::Msg;

/// The Draw rail's tools (today's `RAIL_TOOLS.draw` after the +).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tool {
    #[default]
    Brush,
    Eraser,
    Fill,
    Select,
    Shape,
    Transform,
    Pan,
}

/// `selectShape`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectShape {
    #[default]
    Lasso,
    Rectangle,
    Ellipse,
    Wand,
}

/// `shapeKind`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeKind {
    #[default]
    Line,
    Rectangle,
    Ellipse,
}

impl Tool {
    pub const RAIL: [Tool; 7] = [Tool::Brush, Tool::Eraser, Tool::Fill, Tool::Select, Tool::Shape, Tool::Transform, Tool::Pan];

    pub fn icon(self) -> &'static str {
        match self {
            Tool::Brush => "brush",
            Tool::Eraser => "eraser",
            Tool::Fill => "paint-bucket",
            Tool::Select => "lasso",
            Tool::Shape => "shapes",
            Tool::Transform => "transform",
            Tool::Pan => "hand",
        }
    }

    /// The tool's name (`DRAWING_TOOLS`).
    pub fn name(self) -> Msg {
        Msg::new(match self {
            Tool::Brush => "drawingView.brush",
            Tool::Eraser => "drawingView.eraser",
            Tool::Fill => "drawingView.fill",
            Tool::Select => "drawingView.select",
            Tool::Shape => "drawingView.shape",
            Tool::Transform => "drawingView.transform",
            Tool::Pan => "drawingView.hand",
        })
    }

    /// The rail button's title with its key (`Paint · B`).
    pub fn title(self) -> Msg {
        match self {
            Tool::Brush => Msg::new("drawingView.paintB"),
            Tool::Eraser => Msg::new("drawingView.eraseE"),
            Tool::Fill => Msg::new("drawingView.fillG"),
            Tool::Select => Msg::new("drawingView.selectPixelsL"),
            Tool::Shape => Msg::new("drawingView.lineRectangleAndEllipseU"),
            Tool::Transform => Msg::new("drawingView.transform"),
            Tool::Pan => Msg::new("drawingView.hand"),
        }
    }

    /// The tool takes presses on the canvas: a stroke (Brush, Eraser), a fill, a shape's drag.
    pub fn paints(self) -> bool {
        matches!(self, Tool::Brush | Tool::Eraser | Tool::Fill | Tool::Shape)
    }

    /// The rail button has a variant list (the corner tick).
    pub fn has_variants(self) -> bool {
        matches!(self, Tool::Select | Tool::Shape)
    }
}

/// A value a slider of the quick bar or of Properties sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slider {
    Tip(Key),
    Tolerance,
    Gap,
    Expansion,
}

/// What a view tells the Draw workspace.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Tool(Tool),
    Select(SelectShape),
    Shape(ShapeKind),
    /// A slider pressed or dragged to `fraction` of its track (sizes on a log scale).
    SliderAt(Slider, f64),
    /// A slider set to a value (a typed value, an arrow key), in stored units.
    Set(Slider, f64),
    /// A step of a slider (an arrow key, the wheel): `steps` of 1 (Shift: 10) along its shown value, sizes ×1.1.
    Step(Slider, f64),
    Preset(&'static str),
    Color([u8; 3]),
    SecondColor([u8; 3]),
    SwapColors,
    MirrorX(bool),
    MirrorY(bool),
    Curve([f64; 4]),
    /// The preset grid under the quick bar.
    PresetsOpen(bool),
    SampleAll(bool),
    FillShape(bool),
    /// The rail's +: a new drawing layer, made active (a document edit: the core runs it, not this state).
    NewLayer,
    /// Pixel operations require the actual cel and are handled on Draw, never as brush settings.
    Pixels { token: Option<u64>, action: super::pixels::Action },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Studio {
    version: u64,
    tool: Tool,
    select: SelectShape,
    shape: ShapeKind,
    brush: Tip,
    eraser: Tip,
    color: [u8; 3],
    second: [u8; 3],
    mirror_x: bool,
    mirror_y: bool,
    curve: [f64; 4],
    tolerance: f64,
    gap: f64,
    expansion: f64,
    sample_all: bool,
    fill_shape: bool,
    presets_open: bool,
    /// Pixels per unit of a cel the first stroke creates ("New drawings", default 2×).
    new_ppu: f64,
    /// The value readout over the canvas: what changed, and until when (application milliseconds).
    hud: Option<(Slider, u64)>,
    /// The swatches of the colour rail: the recent colours, newest first.
    recent: Vec<[u8; 3]>,
}

/// How long the canvas readout shows (`HUD` 900 ms).
pub const HUD_MS: u64 = 900;
/// Recent colours kept (`RECENT_LIMIT`).
pub const RECENT: usize = 12;

impl Default for Studio {
    fn default() -> Studio {
        Studio {
            version: 0,
            tool: Tool::Brush,
            select: SelectShape::Lasso,
            shape: ShapeKind::Line,
            brush: (brush::PRESETS[0].tip)(),
            // The eraser starts hard at 24 px with no preset.
            eraser: Tip { size: 24.0, hardness: 1.0, ..Tip::default() },
            color: [0x1d, 0x1d, 0x1f],
            second: [0xff, 0xff, 0xff],
            mirror_x: false,
            mirror_y: false,
            curve: LINEAR_CURVE,
            tolerance: 32.0,
            gap: 0.0,
            expansion: 1.0,
            sample_all: false,
            fill_shape: false,
            presets_open: false,
            new_ppu: 2.0,
            hud: None,
            recent: Vec::new(),
        }
    }
}

/// One slider as the views draw it (`.draw-slider`).
#[derive(Clone, Debug, PartialEq)]
pub struct SliderView {
    pub slider: Slider,
    pub label: Msg,
    pub text: String,
    /// Where the fill ends along the track, 0 to 1.
    pub fraction: f64,
}

/// A choice button (`.draw-quick-choice`).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: Msg,
    pub pressed: bool,
    pub event: Event,
}

/// The quick bar in the stage header (`quickBarMarkup`).
#[derive(Clone, Debug, PartialEq)]
pub struct QuickBar {
    pub tool: Tool,
    /// The preset button (Brush): the preset's name, or Custom.
    pub preset: Option<Msg>,
    pub presets_open: bool,
    pub sliders: Vec<SliderView>,
    pub choices: Vec<Choice>,
    /// The mirror toggle (Brush and Eraser) and whether it is on.
    pub mirror: Option<bool>,
    /// The colour pair (painting tools): main over second.
    pub colors: Option<([u8; 3], [u8; 3])>,
    /// The rail of swatches beside the pair.
    pub swatches: Vec<[u8; 3]>,
}

impl Studio {
    /// Changes whenever anything here changes: a view model's cache key holds it.
    pub fn version(&self) -> u64 {
        self.version
    }
    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }
    pub fn tool(&self) -> Tool {
        self.tool
    }
    pub fn select_shape(&self) -> SelectShape {
        self.select
    }
    pub fn shape_kind(&self) -> ShapeKind {
        self.shape
    }
    pub fn color(&self) -> [u8; 3] {
        self.color
    }
    pub fn second(&self) -> [u8; 3] {
        self.second
    }
    pub fn mirror(&self) -> (bool, bool) {
        (self.mirror_x, self.mirror_y)
    }
    pub fn curve(&self) -> [f64; 4] {
        self.curve
    }
    pub fn new_ppu(&self) -> f64 {
        self.new_ppu
    }
    /// The fill's tolerance, gap closing and expansion.
    pub fn fill_options(&self) -> (f64, f64, f64) {
        (self.tolerance, self.gap, self.expansion)
    }
    pub fn sample_all(&self) -> bool {
        self.sample_all
    }
    pub fn fill_shape(&self) -> bool {
        self.fill_shape
    }
    pub fn presets_open(&self) -> bool {
        self.presets_open
    }

    /// The tip the painting tool uses: the eraser's for the eraser, the brush's otherwise.
    pub fn tip(&self) -> &Tip {
        if self.tool == Tool::Eraser { &self.eraser } else { &self.brush }
    }
    fn tip_mut(&mut self) -> &mut Tip {
        if self.tool == Tool::Eraser { &mut self.eraser } else { &mut self.brush }
    }
    /// The tip of `erase` strokes or of brush strokes, whatever the tool.
    pub fn tip_for(&self, erase: bool) -> &Tip {
        if erase { &self.eraser } else { &self.brush }
    }

    /// The preset the brush's tip is, if any.
    pub fn preset(&self) -> Option<&'static brush::Preset> {
        brush::PRESETS.iter().find(|preset| self.brush.matches(preset))
    }

    fn value(&self, slider: Slider) -> f64 {
        match slider {
            Slider::Tip(key) => self.tip().get(key),
            Slider::Tolerance => self.tolerance,
            Slider::Gap => self.gap,
            Slider::Expansion => self.expansion,
        }
    }

    /// The slider's range: the tip's, else the fill options' (`tolerance` 0–255, `gap` 0–8 px, `expansion` 0–16 px).
    pub fn range(slider: Slider) -> brush::Range {
        let plain = |min, max, unit, label| brush::Range { min, max, scale: 1.0, unit, log: false, decimals: 0, label };
        match slider {
            Slider::Tip(key) => key.range(),
            Slider::Tolerance => plain(0.0, 255.0, "", "drawingSliders.tolerance"),
            Slider::Gap => plain(0.0, 8.0, "px", "drawingSliders.closeGaps"),
            Slider::Expansion => plain(0.0, 16.0, "px", "drawingSliders.expand"),
        }
    }

    fn set(&mut self, slider: Slider, value: f64, now: u64) -> bool {
        let changed = match slider {
            Slider::Tip(key) => self.tip_mut().set(key, value),
            other => {
                let range = Studio::range(other);
                let value = range.round(value);
                let slot = match other {
                    Slider::Tolerance => &mut self.tolerance,
                    Slider::Gap => &mut self.gap,
                    _ => &mut self.expansion,
                };
                let changed = *slot != value && value.is_finite();
                if changed {
                    *slot = value;
                }
                changed
            }
        };
        if changed {
            if matches!(slider, Slider::Tip(Key::Size | Key::Opacity | Key::Flow | Key::Hardness | Key::Stabilization)) {
                self.hud = Some((slider, now + HUD_MS));
            }
            self.bump();
        }
        changed
    }

    /// Handles a view's event at application time `now` (milliseconds). True when anything changed.
    pub fn handle(&mut self, event: Event, now: u64) -> bool {
        let changed = match event {
            Event::Tool(tool) => std::mem::replace(&mut self.tool, tool) != tool,
            Event::Select(shape) => {
                let changed = self.select != shape || self.tool != Tool::Select;
                self.select = shape;
                self.tool = Tool::Select;
                changed
            }
            Event::Shape(kind) => {
                let changed = self.shape != kind || self.tool != Tool::Shape;
                self.shape = kind;
                self.tool = Tool::Shape;
                changed
            }
            Event::SliderAt(slider, fraction) => {
                let range = Studio::range(slider);
                return self.set(slider, range.at(fraction), now);
            }
            Event::Set(slider, value) => return self.set(slider, value, now),
            Event::Step(slider, steps) => {
                let range = Studio::range(slider);
                let shown = self.value(slider) * range.scale;
                let next = if range.log { shown * 1.1f64.powf(steps) } else { shown + steps };
                return self.set(slider, range.round(next) / range.scale, now);
            }
            Event::Preset(id) => match brush::preset(id) {
                Some(preset) => {
                    let alpha_lock = self.brush.alpha_lock;
                    let tip = Tip { alpha_lock, ..(preset.tip)() };
                    let changed = self.brush != tip || self.tool != Tool::Brush || self.presets_open;
                    self.brush = tip;
                    self.tool = Tool::Brush;
                    self.presets_open = false;
                    changed
                }
                None => false,
            },
            Event::Color(color) => std::mem::replace(&mut self.color, color) != color,
            Event::SecondColor(color) => std::mem::replace(&mut self.second, color) != color,
            Event::SwapColors => {
                std::mem::swap(&mut self.color, &mut self.second);
                self.color != self.second
            }
            Event::MirrorX(on) => std::mem::replace(&mut self.mirror_x, on) != on,
            Event::MirrorY(on) => std::mem::replace(&mut self.mirror_y, on) != on,
            Event::Curve(curve) => {
                let curve = curve.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 });
                std::mem::replace(&mut self.curve, curve) != curve
            }
            Event::PresetsOpen(open) => std::mem::replace(&mut self.presets_open, open) != open,
            Event::SampleAll(on) => std::mem::replace(&mut self.sample_all, on) != on,
            Event::FillShape(on) => std::mem::replace(&mut self.fill_shape, on) != on,
            Event::NewLayer | Event::Pixels { .. } => false,
        };
        if changed {
            self.bump();
        }
        changed
    }

    /// Whether [`Studio::run`] takes `id`.
    pub fn handles(id: CommandId) -> bool {
        super::pixels::Action::from_command(id).is_some() || Studio::default().run(id, 0).is_some()
    }

    /// The registry's drawing commands that change only this state (the tools, `[` `]`, Shift `[` `]`, 1–0, Shift+M, X).
    /// `None` for a command that is not one of them.
    pub fn run(&mut self, id: CommandId, now: u64) -> Option<bool> {
        let opacity = |percent: f64| Event::Set(Slider::Tip(Key::Opacity), percent / 100.0);
        let event = match id {
            CommandId::DrawingBrush => Event::Tool(Tool::Brush),
            CommandId::DrawingEraser => Event::Tool(Tool::Eraser),
            CommandId::DrawingFill => Event::Tool(Tool::Fill),
            CommandId::DrawingLasso => Event::Tool(Tool::Select),
            CommandId::DrawingShape => Event::Tool(Tool::Shape),
            CommandId::DrawingSmaller => Event::Set(Slider::Tip(Key::Size), self.tip().size * 0.8),
            CommandId::DrawingLarger => Event::Set(Slider::Tip(Key::Size), self.tip().size * 1.25),
            CommandId::DrawingSofter => Event::Set(Slider::Tip(Key::Hardness), self.tip().hardness - 0.1),
            CommandId::DrawingHarder => Event::Set(Slider::Tip(Key::Hardness), self.tip().hardness + 0.1),
            CommandId::DrawingOpacity10 => opacity(10.0),
            CommandId::DrawingOpacity20 => opacity(20.0),
            CommandId::DrawingOpacity30 => opacity(30.0),
            CommandId::DrawingOpacity40 => opacity(40.0),
            CommandId::DrawingOpacity50 => opacity(50.0),
            CommandId::DrawingOpacity60 => opacity(60.0),
            CommandId::DrawingOpacity70 => opacity(70.0),
            CommandId::DrawingOpacity80 => opacity(80.0),
            CommandId::DrawingOpacity90 => opacity(90.0),
            CommandId::DrawingOpacity100 => opacity(100.0),
            CommandId::DrawingMirror => Event::MirrorX(!self.mirror_x),
            CommandId::DrawingSwapColors => Event::SwapColors,
            _ => return None,
        };
        Some(self.handle(event, now))
    }

    /// The colour that painted joins the recent colours (after the stroke, as today: erasing records nothing).
    pub fn painted(&mut self) {
        let color = self.color;
        self.recent.retain(|c| *c != color);
        self.recent.insert(0, color);
        self.recent.truncate(RECENT);
        self.bump();
    }

    /// The canvas readout at `now`: `Size 24 px`, while it shows.
    pub fn hud(&self, now: u64) -> Option<(Msg, String)> {
        let (slider, until) = self.hud?;
        (now < until).then(|| (Msg::new(Studio::range(slider).label), Studio::range(slider).text(self.value(slider))))
    }

    /// When the readout goes, for the view's timer.
    pub fn hud_until(&self) -> Option<u64> {
        self.hud.map(|(_, until)| until)
    }

    fn slider(&self, slider: Slider) -> SliderView {
        let range = Studio::range(slider);
        let value = self.value(slider);
        SliderView { slider, label: Msg::new(range.label), text: range.text(value), fraction: range.fraction(value) }
    }

    /// The quick bar of the tool (`quickBarMarkup`).
    pub fn quick_bar(&self) -> QuickBar {
        let tip = |key| Slider::Tip(key);
        let (sliders, choices, mirror, colors) = match self.tool {
            Tool::Brush | Tool::Eraser => (
                [tip(Key::Size), tip(Key::Opacity), tip(Key::Flow), tip(Key::Stabilization)].map(|s| self.slider(s)).to_vec(),
                Vec::new(),
                Some(self.mirror_x),
                (self.tool == Tool::Brush).then_some((self.color, self.second)),
            ),
            Tool::Fill => ([Slider::Tolerance, Slider::Gap, Slider::Expansion].map(|s| self.slider(s)).to_vec(), Vec::new(), None, Some((self.color, self.second))),
            Tool::Select => (
                Vec::new(),
                [(SelectShape::Lasso, "drawingView.lasso"), (SelectShape::Rectangle, "drawingView.rectangle"), (SelectShape::Ellipse, "drawingView.ellipse"), (SelectShape::Wand, "drawingView.wand")]
                    .into_iter()
                    .map(|(shape, key)| Choice { label: Msg::new(key), pressed: self.select == shape, event: Event::Select(shape) })
                    .collect(),
                None,
                None,
            ),
            Tool::Shape => (
                [tip(Key::Size), tip(Key::Opacity)].map(|s| self.slider(s)).to_vec(),
                [(ShapeKind::Line, "drawingView.line"), (ShapeKind::Rectangle, "drawingView.rectangle"), (ShapeKind::Ellipse, "drawingView.ellipse")]
                    .into_iter()
                    .map(|(kind, key)| Choice { label: Msg::new(key), pressed: self.shape == kind, event: Event::Shape(kind) })
                    .collect(),
                None,
                Some((self.color, self.second)),
            ),
            Tool::Transform | Tool::Pan => (Vec::new(), Vec::new(), None, None),
        };
        let preset = (self.tool == Tool::Brush).then(|| match self.preset() {
            Some(preset) => Msg::new(match preset.id {
                "ink" => "drawingPresets.ink",
                "brushpen" => "drawingPresets.brushpen",
                "pencil" => "drawingPresets.pencil",
                "liner" => "drawingPresets.liner",
                "calligraphy" => "drawingPresets.calligraphy",
                "marker" => "drawingPresets.marker",
                "soft" => "drawingPresets.soft",
                "airbrush" => "drawingPresets.airbrush",
                "charcoal" => "drawingPresets.charcoal",
                "chalk" => "drawingPresets.chalk",
                "drybrush" => "drawingPresets.drybrush",
                "sponge" => "drawingPresets.sponge",
                "blender" => "drawingPresets.blender",
                _ => "drawingPresets.oil",
            }),
            None => Msg::new("drawingView.custom"),
        });
        let swatches = if colors.is_some() { self.recent.iter().take(8).copied().collect() } else { Vec::new() };
        QuickBar { tool: self.tool, preset, presets_open: self.presets_open && self.tool == Tool::Brush, sliders, choices, mirror, colors, swatches }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_brush_and_the_eraser_keep_their_own_tips() {
        let mut studio = Studio::default();
        assert!(studio.handle(Event::Set(Slider::Tip(Key::Size), 30.0), 0));
        assert!(studio.handle(Event::Tool(Tool::Eraser), 0));
        assert_eq!(studio.tip().size, 24.0, "the eraser starts at 24 px");
        studio.handle(Event::Set(Slider::Tip(Key::Size), 50.0), 0);
        studio.handle(Event::Tool(Tool::Brush), 0);
        assert_eq!(studio.tip().size, 30.0);
        assert_eq!(studio.tip_for(true).size, 50.0);
    }

    #[test]
    fn the_registrys_drawing_keys_change_the_tip_as_todays() {
        let mut studio = Studio::default();
        let size = studio.tip().size;
        assert_eq!(studio.run(CommandId::DrawingLarger, 0), Some(true));
        assert!((studio.tip().size - size * 1.25).abs() < 1e-9);
        studio.run(CommandId::DrawingOpacity30, 0);
        assert!((studio.tip().opacity - 0.3).abs() < 1e-9);
        studio.run(CommandId::DrawingSofter, 0);
        assert!((studio.tip().hardness - 0.9).abs() < 1e-9);
        studio.run(CommandId::DrawingMirror, 0);
        assert_eq!(studio.mirror(), (true, false));
        let (a, b) = (studio.color(), studio.second());
        studio.run(CommandId::DrawingSwapColors, 0);
        assert_eq!((studio.color(), studio.second()), (b, a));
        assert_eq!(studio.run(CommandId::Undo, 0), None);
        studio.run(CommandId::DrawingEraser, 0);
        assert_eq!(studio.tool(), Tool::Eraser);
    }

    #[test]
    fn editing_a_value_clears_the_preset_and_choosing_one_restores_it() {
        let mut studio = Studio::default();
        assert_eq!(studio.preset().map(|p| p.id), Some("ink"));
        studio.handle(Event::Set(Slider::Tip(Key::Flow), 0.5), 0);
        assert!(studio.preset().is_none());
        assert_eq!(studio.quick_bar().preset, Some(Msg::new("drawingView.custom")));
        studio.handle(Event::Preset("marker"), 0);
        assert_eq!(studio.preset().map(|p| p.id), Some("marker"));
        assert_eq!(studio.quick_bar().preset, Some(Msg::new("drawingPresets.marker")));
    }

    #[test]
    fn the_quick_bar_shows_each_tools_controls() {
        let mut studio = Studio::default();
        let bar = studio.quick_bar();
        assert_eq!(bar.sliders.iter().map(|s| s.slider).collect::<Vec<_>>(), vec![Slider::Tip(Key::Size), Slider::Tip(Key::Opacity), Slider::Tip(Key::Flow), Slider::Tip(Key::Stabilization)]);
        assert_eq!(bar.sliders[0].text, "8.0 px");
        assert_eq!(bar.mirror, Some(false));
        studio.handle(Event::Tool(Tool::Select), 0);
        let bar = studio.quick_bar();
        assert_eq!(bar.choices.len(), 4);
        assert!(bar.choices[0].pressed && bar.sliders.is_empty());
        studio.handle(Event::Shape(ShapeKind::Ellipse), 0);
        assert_eq!(studio.tool(), Tool::Shape);
        assert!(studio.quick_bar().choices[2].pressed);
        studio.handle(Event::Tool(Tool::Fill), 0);
        assert_eq!(studio.quick_bar().sliders[0].text, "32");
    }

    #[test]
    fn a_size_change_shows_the_readout_for_900_ms() {
        let mut studio = Studio::default();
        studio.handle(Event::Step(Slider::Tip(Key::Size), 1.0), 1000);
        let (label, text) = studio.hud(1500).expect("the readout shows");
        assert_eq!(label, Msg::new("drawingSliders.size"));
        assert_eq!(text, "8.8 px");
        assert!(studio.hud(1900).is_none());
    }

    #[test]
    fn painted_colours_join_the_recent_rail_once() {
        let mut studio = Studio::default();
        studio.painted();
        studio.handle(Event::Color([255, 0, 0]), 0);
        studio.painted();
        studio.painted();
        assert_eq!(studio.quick_bar().swatches, vec![[255, 0, 0], [0x1d, 0x1d, 0x1f]]);
    }
}
