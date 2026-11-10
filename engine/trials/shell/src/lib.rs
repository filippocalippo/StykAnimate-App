//! What the three interface trials share, so they differ only in the toolkit.
//!
//! - [`Session`]: the real application (core, engine, a document) behind a handful of calls.
//! - [`View`]: what the shell shows this frame, as plain data read from the core's view models.
//! - [`look`]: the design's colours and measures.
//!
//! Nothing here names a toolkit.

use std::path::PathBuf;
use std::sync::Arc;
use styk_core::commands::{Command, CommandId};
use styk_core::inspector::model::{Paint, Row};
use styk_core::services::input::Modifiers;
use styk_core::stage::input::{Button, Pointer, PointerPhase};
use styk_core::stage::{Event as StageEvent, Wheel, WheelDelta};
use styk_core::timeline::{Event as TimelineEvent, Payload};
use styk_host::{Host, Options};

pub use styk_core::stage::input::{Button as MouseButton, PointerPhase as Phase};
pub use styk_core::stage::{Cursor, Gpu, Place, Surface};
pub use styk_design::icons;

pub mod look;

/// The application core, for a front end that draws its view models directly.
pub use styk_core as core;
/// The host the application runs on, for the front end that drives it.
pub use styk_host;

/// The keys held with a pointer or wheel event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl Keys {
    fn modifiers(self) -> Modifiers {
        let mut set = Modifiers::NONE;
        for (flag, on) in [(Modifiers::SHIFT, self.shift), (Modifiers::CTRL, self.ctrl), (Modifiers::ALT, self.alt)] {
            if on {
                set = set.with(flag);
            }
        }
        set
    }
}

/// One layer row of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerRow {
    pub id: String,
    pub name: String,
    pub depth: usize,
    pub hidden: bool,
    pub locked: bool,
    pub active: bool,
    /// Each exposure: first tick, end tick (exclusive), and whether it is empty.
    pub spans: Vec<(u32, u32, bool)>,
}

/// The timeline as the shell shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub tick: f64,
    pub total: u32,
    pub fps: f64,
    pub playing: bool,
    pub layers: Vec<LayerRow>,
}

impl Timeline {
    /// `00:00:00`: minutes, seconds and frames of the playhead.
    pub fn timecode(&self) -> String {
        let fps = self.fps.max(1.0);
        let frame = self.tick.floor().max(0.0) as u64;
        let per = fps.round().max(1.0) as u64;
        let seconds = frame / per;
        format!("{:02}:{:02}:{:02}", seconds / 60, seconds % 60, frame % per)
    }
}

/// One value of the Properties panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub label: String,
    pub value: String,
    /// A colour chip beside the value.
    pub swatch: Option<[u8; 3]>,
}

/// One card of the Properties panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: String,
    pub fields: Vec<Field>,
}

/// The Properties panel as the shell shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    pub kind: String,
    pub name: String,
    pub sections: Vec<Section>,
}

/// Everything the shell shows this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// The project's name, as its tab shows it.
    pub project: String,
    pub dirty: bool,
    /// The canvas size in pixels.
    pub canvas: [u32; 2],
    /// The stage zoom, as a percentage.
    pub zoom: Option<f64>,
    /// Where the canvas lies on the stage, in the stage's logical pixels: left, top, width, height.
    pub artboard: Option<[f32; 4]>,
    pub timeline: Timeline,
    pub properties: Properties,
    /// The last message for the person, if any.
    pub notice: Option<String>,
}

/// The running application the trials draw.
pub struct Session {
    host: Host,
    notice: Option<String>,
    sized: [f64; 2],
    first: Option<f64>,
    play: bool,
    shown: Option<std::time::Instant>,
}

impl Session {
    /// Starts the application and opens `file` (a project or a Pivot file). Nothing of the person's is touched: no
    /// settings, no recovery, no library.
    pub fn start(launch: &Launch) -> Result<Session, String> {
        // My library only in a folder named by `STYK_LIBRARY_DIR` (a scratch folder for agents and tests), never the person's.
        let library = std::env::var_os("STYK_LIBRARY_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        let mut host = Host::start(Options { library, ..Options::default() })?;
        host.open(launch.file.clone());
        Ok(Session { host, notice: None, sized: [0.0, 0.0], first: launch.frame, play: launch.play, shown: None })
    }

    /// Whether the stage has been showing for long enough that a picture of the window is complete.
    pub fn settled(&self) -> bool {
        self.shown.is_some_and(|since| since.elapsed().as_secs_f64() > 2.5)
    }

    /// One turn of the application's loop. Call once per drawn frame and whenever [`Session::woken`] says so.
    pub fn frame(&mut self) {
        self.host.frame();
        if self.shown.is_none() && self.host.stage().is_some() {
            self.shown = Some(std::time::Instant::now());
            self.fit();
            if let Some(tick) = self.first.take() {
                self.seek(tick);
            }
        }
        if self.play && self.settled() {
            self.play = false;
            self.toggle_play();
        }
        if let Some(stage) = self.host.stage() {
            if stage.moving() {
                self.host.send(Command::Stage(StageEvent::Tick));
            }
        }
        if let Some(notice) = self.host.take_notices().pop() {
            self.notice = Some(self.host.core.presentation().text(&notice.message));
        }
        if let Some(failure) = self.host.take_failures().pop() {
            self.notice = Some(failure);
        }
    }

    /// Whether a worker finished something since the last call: the front end draws another frame. When nothing
    /// has, `waker` is kept and woken (from a worker thread) as soon as something does, so the front end can sleep.
    pub fn woken(&mut self, waker: &std::task::Waker) -> bool {
        let progress = self.host.progress();
        if progress.poll(waker) {
            self.host.send(Command::Stage(StageEvent::Progress));
            true
        } else {
            false
        }
    }

    /// Whether the picture on show answers the newest demand, and whether the timeline still waits for its worker.
    pub fn stage_ready(&self) -> bool {
        self.host.stage().is_some_and(|stage| stage.ready())
    }

    /// The frame the picture on show was painted for.
    pub fn shown_tick(&self) -> Option<f64> {
        self.host.stage().and_then(|stage| stage.shown_tick())
    }

    pub fn timeline_pending(&self) -> bool {
        self.host.core.timeline().model().pending
    }

    /// The messages for the person since the last call, for a measurement that counts refusals.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Whether something still moves on its own (playback, an easing view): the front end keeps drawing.
    pub fn animating(&self) -> bool {
        self.host.core.timeline().playing() || self.host.stage().is_some_and(|stage| stage.moving())
    }

    /// The application core: its view models are read here.
    pub fn core(&self) -> &styk_core::app::Core {
        &self.host.core
    }

    /// Runs one command.
    pub fn send(&mut self, command: Command) {
        self.host.send(command);
    }

    /// The application clock, in milliseconds.
    pub fn now(&self) -> u64 {
        self.host.now()
    }

    /// The stage of the open document, once it has one.
    pub fn stage(&self) -> Option<Arc<Surface>> {
        self.host.stage()
    }

    /// A mouse button or move over the stage; `point` is in the stage's own logical pixels.
    pub fn pointer(&mut self, phase: PointerPhase, button: Button, point: [f64; 2], keys: Keys) {
        self.host.send(Command::Stage(StageEvent::Pointer(Pointer { id: 0, phase, point, button, modifiers: keys.modifiers() })));
    }

    /// The wheel over the stage, in lines (a mouse) or pixels (a trackpad).
    pub fn wheel(&mut self, lines: Option<[f64; 2]>, pixels: Option<[f64; 2]>, point: [f64; 2], keys: Keys) {
        let delta = match (lines, pixels) {
            (Some(lines), _) => WheelDelta::Lines(lines),
            (None, Some(pixels)) => WheelDelta::Pixels(pixels),
            (None, None) => return,
        };
        self.host.send(Command::Stage(StageEvent::Wheel(Wheel { delta, point, modifiers: keys.modifiers() })));
    }

    /// Space went down or up over the stage (Space and drag pans).
    pub fn space(&mut self, held: bool) {
        self.host.send(Command::Stage(StageEvent::Space(held)));
    }

    /// The window lost focus.
    pub fn blur(&mut self) {
        self.host.send(Command::Stage(StageEvent::Blur));
    }

    /// Fit the canvas in the stage.
    pub fn fit(&mut self) {
        self.host.send(Command::Stage(StageEvent::FitCanvas));
    }

    /// Zoom by `factor` about the stage's centre.
    pub fn zoom(&mut self, factor: f64, centre: [f64; 2]) {
        self.host.send(Command::Stage(StageEvent::Zoom { factor, at: centre }));
    }

    /// Show this frame of the animation.
    pub fn seek(&mut self, tick: f64) {
        let now = self.host.now();
        self.host.send(Command::Timeline(TimelineEvent::Action { id: CommandId::TimelineSeek, payload: Payload::Number(tick.max(0.0)), now }));
    }

    /// A scrub over the timeline: the core keeps only the newest target while one is on its way. `phase` is 0 to
    /// begin, 1 to move and 2 to end.
    pub fn scrub(&mut self, phase: u8, tick: f64) {
        let now = self.host.now();
        let geometry = &self.host.core.timeline().model().geometry;
        let x = geometry.label_width - geometry.scroll_x + (tick.max(0.0) + 0.5) * geometry.tick_width;
        let phase = match phase {
            0 => styk_core::timeline::Phase::Begin,
            1 => styk_core::timeline::Phase::Move,
            _ => styk_core::timeline::Phase::End,
        };
        self.host.send(Command::Timeline(TimelineEvent::Action { id: CommandId::TimelineScrub, payload: Payload::Scrub { phase, x }, now }));
    }

    /// Asks the stage itself for a frame, past the timeline and the document: what playback does.
    pub fn show_frame(&mut self, tick: f64) {
        self.host.send(Command::Stage(StageEvent::Frame(tick)));
    }

    /// Play or pause.
    pub fn toggle_play(&mut self) {
        self.host.send(Command::Run(CommandId::Play));
    }

    /// One frame back or on.
    pub fn step(&mut self, forward: bool) {
        self.host.send(Command::Run(if forward { CommandId::NextFrame } else { CommandId::PreviousFrame }));
    }

    /// How large the timeline's area is, so the core lists the rows that fit.
    pub fn timeline_size(&mut self, width: f64, height: f64) {
        if self.sized != [width, height] {
            self.sized = [width, height];
            self.host.send(Command::Timeline(TimelineEvent::Viewport { width, height }));
        }
    }

    /// What the shell shows now.
    pub fn view(&self) -> View {
        let core = &self.host.core;
        let text = core.presentation();
        let document = core.documents.active();
        let stage = self.host.stage();
        let model = core.timeline().model();
        let timeline = Timeline {
            tick: model.tick,
            total: model.total,
            fps: model.fps,
            playing: core.timeline().playing(),
            layers: model
                .layers
                .iter()
                .map(|layer| LayerRow {
                    id: layer.id.clone(),
                    name: text.label(&layer.name),
                    depth: layer.depth,
                    hidden: layer.hidden,
                    locked: layer.locked,
                    active: layer.id == model.active_layer,
                    spans: layer.exposures.iter().map(|exposure| (exposure.tick, exposure.end, exposure.empty)).collect(),
                })
                .collect(),
        };
        let properties = match core.inspector().model() {
            Some(inspector) => Properties {
                kind: text.label(&inspector.target.kind_label),
                name: text.label(&inspector.target.name),
                sections: inspector
                    .sections
                    .iter()
                    .map(|section| {
                        let mut fields = Vec::new();
                        flatten(&section.rows, text, &mut fields);
                        Section { title: section.title.as_ref().map(|title| text.label(title)).unwrap_or_default(), fields }
                    })
                    .filter(|section| !section.fields.is_empty())
                    .collect(),
            },
            None => Properties::default(),
        };
        View {
            project: document.map(|document| document.project_name().to_string()).unwrap_or_default(),
            dirty: document.is_some_and(|document| document.dirty()),
            canvas: match (stage.as_ref().and_then(|stage| stage.artboard()), stage.as_ref().and_then(|stage| stage.view())) {
                (Some([_, _, w, h]), Some(view)) if view.zoom > 0.0 => [(w / view.zoom).round() as u32, (h / view.zoom).round() as u32],
                _ => [0, 0],
            },
            zoom: stage.as_ref().and_then(|stage| stage.view()).map(|view| view.zoom * 100.0),
            artboard: stage.as_ref().and_then(|stage| stage.artboard()).map(|[x, y, w, h]| [x as f32, y as f32, w as f32, h as f32]),
            timeline,
            properties,
            notice: self.notice.clone(),
        }
    }
}

fn flatten(rows: &[Row], text: &styk_core::i18n::Presentation, out: &mut Vec<Field>) {
    for row in rows {
        match row {
            Row::Grid { rows, .. } | Row::Group { rows, .. } => flatten(rows, text, out),
            Row::Number(number) => out.push(Field { label: text.label(&number.label), value: number_text(number.value, number.display_precision, number.unit, number.mixed), swatch: None }),
            Row::Stepper(stepper) => out.push(Field { label: text.label(&stepper.field.label), value: number_text(stepper.field.value, stepper.field.display_precision, stepper.field.unit, stepper.field.mixed), swatch: None }),
            Row::Select(select) => out.push(Field { label: text.text(&select.label), value: select.value.as_deref().unwrap_or("—").to_string(), swatch: None }),
            Row::Switch(switch) => out.push(Field { label: text.text(&switch.label), value: if switch.checked { "On".into() } else { "Off".into() }, swatch: None }),
            Row::Text(field) => out.push(Field { label: text.text(&field.label), value: field.value.to_string(), swatch: None }),
            Row::Color(color) => {
                let (swatch, hex) = match &color.paint {
                    Paint::Solid([r, g, b]) => (Some([*r, *g, *b]), format!("{r:02X}{g:02X}{b:02X}")),
                    Paint::Gradient(_) => (None, "Gradient".to_string()),
                };
                out.push(Field { label: text.text(&color.label), value: color.caption.as_ref().map(|caption| text.label(caption)).unwrap_or(hex), swatch });
            }
            Row::Value { label, text: value } => out.push(Field { label: text.text(label), value: text.label(value), swatch: None }),
            _ => {}
        }
    }
}

fn number_text(value: f64, precision: u32, unit: &str, mixed: bool) -> String {
    if mixed {
        return "Mixed".to_string();
    }
    let number = format!("{value:.*}", precision as usize);
    if unit.is_empty() { number } else if unit == "%" || unit == "°" { format!("{number}{unit}") } else { format!("{number} {unit}") }
}

/// An icon of the design system as a whole SVG drawn in white, for toolkits that tint an image.
pub fn icon_white(name: &str) -> Option<String> {
    Some(String::from_utf8_lossy(icons::lookup(name)?).replace("#000", "#fff"))
}

/// An icon of the design system as the elements inside its 24-unit view box, drawn in `currentColor`, for toolkits
/// that colour an icon themselves.
pub fn icon_body(name: &str) -> Option<String> {
    let svg = String::from_utf8_lossy(icons::lookup(name)?).replace("#000", "currentColor");
    let start = svg.find('>')? + 1;
    let end = svg.rfind("</svg>")?;
    Some(format!("<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{}</g>", &svg[start..end]))
}

/// How a trial was started.
#[derive(Clone, Debug)]
pub struct Launch {
    /// The project to open.
    pub file: PathBuf,
    /// `--screenshot <png>`: write the window's picture there once the stage shows, then exit.
    pub screenshot: Option<PathBuf>,
    /// `--frame <n>`: show this frame first (counted from 1).
    pub frame: Option<f64>,
    /// `STYK_BACKGROUND_WINDOW=1`: the window opens off-screen, without focus or a taskbar entry.
    pub background: bool,
    /// `--play` or `STYK_PLAY=1`: start playing once the stage shows (for measurements).
    pub play: bool,
}

impl Launch {
    /// For a toolkit that reads the command line itself: `STYK_FILE` and `STYK_FRAME` in the environment.
    pub fn from_env() -> Launch {
        let mut launch = Launch::default_launch();
        if let Some(file) = std::env::var_os("STYK_FILE") {
            launch.file = PathBuf::from(file);
        }
        // A file dropped on the program arrives as its first argument.
        if let Some(first) = std::env::args().nth(1).filter(|first| !first.starts_with("--")) {
            launch.file = PathBuf::from(first);
        }
        launch.frame = std::env::var("STYK_FRAME").ok().and_then(|text| text.parse::<f64>().ok()).map(|frame| (frame - 1.0).max(0.0));
        launch
    }

    fn default_launch() -> Launch {
        Launch {
            file: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../samples/Goku_Broly_Movie_by_Killer1.piv"),
            screenshot: None,
            frame: None,
            background: std::env::var_os("STYK_BACKGROUND_WINDOW").is_some(),
            play: std::env::var_os("STYK_PLAY").is_some(),
        }
    }

    /// `<trial> [file] [--screenshot <png>] [--frame <n>]`.
    pub fn from_args() -> Launch {
        let mut launch = Launch::default_launch();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--screenshot" => launch.screenshot = args.next().map(PathBuf::from),
                "--play" => launch.play = true,
                "--frame" => launch.frame = args.next().and_then(|text| text.parse::<f64>().ok()).map(|frame| (frame - 1.0).max(0.0)),
                _ => launch.file = PathBuf::from(arg),
            }
        }
        launch
    }
}

/// Writes straight-alpha RGBA pixels as a PNG.
pub fn save_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    writer.write_image_data(rgba).map_err(|error| error.to_string())
}

impl Session {
    /// The application core, for a front end that also runs a core owner's host side (the docking store's loads and
    /// writes). Views still change the core only through commands.
    pub fn core_mut(&mut self) -> &mut styk_core::app::Core {
        &mut self.host.core
    }
}

/// The application as a person runs it, for the front end that is built out (the shell's part).
impl Session {
    /// Starts the application with the person's data folder of `STYK_USER_DATA_DIR` attached (settings, recovery, the
    /// project list; nothing when it is not set) and opens `file` when there is one. With no file the window starts on
    /// Home.
    pub fn start_app(file: Option<PathBuf>, frame: Option<f64>) -> Result<Session, String> {
        let mut host = Host::start(Options::from_env())?;
        if let Some(file) = file {
            host.open(file);
        }
        Ok(Session { host, notice: None, sized: [0.0, 0.0], first: frame, play: std::env::var_os("STYK_PLAY").is_some(), shown: None })
    }

    /// The host: the band, the pickers and pages the core asks for, the project list.
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// The host, to send it the band's events and answer its pickers.
    pub fn host_mut(&mut self) -> &mut Host {
        &mut self.host
    }
}

impl Launch {
    /// The project the program was started with: a file named on the command line (a file association, a drop on
    /// the program) or `STYK_FILE`. `None` starts on Home.
    pub fn file_from_env() -> Option<PathBuf> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        // A flag's value (`--script steps.json`) is not a file to open.
        let named = args.iter().enumerate().find(|(index, arg)| !arg.starts_with("--") && (*index == 0 || !args[index - 1].starts_with("--")) && looks_like_file(arg)).map(|(_, arg)| PathBuf::from(arg));
        named.or_else(|| std::env::var_os("STYK_FILE").map(PathBuf::from))
    }

    /// `STYK_FRAME`: the frame to show first (counted from 1).
    pub fn frame_from_env() -> Option<f64> {
        std::env::var("STYK_FRAME").ok().and_then(|text| text.parse::<f64>().ok()).map(|frame| (frame - 1.0).max(0.0))
    }
}

/// Rune reads its own flags and their values (`--snap out.png --at 6`): only an argument with a project's extension is
/// a file to open.
fn looks_like_file(arg: &str) -> bool {
    let lower = arg.to_ascii_lowercase();
    ["styk", "stykmov", "stkz", "piv", "stk", "json", "nodes", "nodemc", "stknds", "zip"].iter().any(|ext| lower.ends_with(&format!(".{ext}")))
}
