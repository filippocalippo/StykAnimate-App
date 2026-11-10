//! StykAnimate's interface on Rune.
//!
//! The interface is a tree of keyed elements built straight from the core's view models: the docking layout's solved
//! rectangles place the panels, the timeline's model fills the sheet, the inspector's model fills Properties. Input
//! becomes core commands. The stage is an effect slot: Rune's compositor hook hands the open render pass at the slot's
//! place in painter order, and the core records its picture there, on Rune's wgpu device.
//!
//! Rune reads the command line itself (`--snap out.png --at 4`, `--tree`, `--script`): the project comes from
//! `STYK_FILE` or a file dropped on the program, the first frame from `STYK_FRAME`.

// No console window beside the program. Headless runs still print when started from a terminal that redirects output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backing;
mod marks;
mod band;
mod devtools;
mod dock;
mod library;
mod properties;
mod shell;
mod stage;
mod timeline;
mod ui;
mod vfx;

use rune::{App, AppSpec, Compositor, Cx, El, Frame, Key, KeyEvent, Tx, el, text};
use std::sync::Arc;
use std::task::{Wake, Waker};
use std::time::Instant;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::dock::Event as DockEvent;
use trial_shell::core::inspector::model::Inspector;
use trial_shell::core::layout::Solution;
use trial_shell::core::timeline::{Event as TimelineEvent, Model as TimelineModel, Payload};
use trial_shell::look;
use trial_shell::{Gpu, Launch, Place, Session};
use ui::c;

/// The effect slot the stage's picture is drawn in.
const STAGE: u32 = 1;

/// What the view was last built from: when none of it changed, the view does not run again.
#[derive(Default, PartialEq)]
struct Seen {
    timeline: TimelineModel,
    inspector: Option<usize>,
    solution: Solution,
    groups: Vec<(u32, usize, usize)>,
    artboard: Option<[f64; 4]>,
    zoom: Option<f64>,
    project: String,
    dirty: bool,
    dragging: bool,
}

pub struct State {
    pub session: Session,
    seen: Seen,
    waker: Waker,
    /// The window's size in points, as the docking model was last told it.
    pub window: [f32; 2],
    /// The window's size in points, as the last frame was drawn.
    drawn: [f32; 2],
    /// What each part of the interface keeps for itself (a hover, an open popup, a field being typed in). Anything a
    /// feature depends on belongs to the core, not here.
    pub band: band::Local,
    pub dock_ui: dock::Local,
    pub stage_ui: stage::Local,
    pub timeline_ui: timeline::Local,
    pub properties_ui: properties::Local,
    pub vfx_ui: vfx::Local,
    pub library_ui: library::Local,
    pub shell: shell::Local,
    pub devtools: devtools::Local,
    /// The last message for the person, and when it arrived.
    pub notice: Option<(String, Instant)>,
    /// Headless (`--snap`, `--script`): each frame waits a little, so the workers' real time passes.
    headless: bool,
}

impl State {
    pub fn send(&mut self, command: Command) {
        self.session.send(command);
    }

    pub fn run(&mut self, id: CommandId) {
        self.session.send(Command::Run(id));
    }

    pub fn timeline(&mut self, id: CommandId, payload: Payload) {
        let now = self.session.now();
        self.session.send(Command::Timeline(TimelineEvent::Action { id, payload, now }));
    }

    pub fn dock(&mut self, event: DockEvent) {
        self.session.send(Command::Dock(event));
    }

    pub fn inspector(&self) -> Option<Arc<Inspector>> {
        self.session.core().inspector().model().cloned()
    }

    fn look(&self) -> Seen {
        let core = self.session.core();
        let dock = core.dock();
        let stage = self.session.stage();
        let document = core.documents.active();
        Seen {
            timeline: core.timeline().model().clone(),
            inspector: core.inspector().model().map(|model| Arc::as_ptr(model) as usize),
            solution: dock.solution().clone(),
            groups: dock.layout().groups().iter().map(|group| (group.id, group.tabs.len(), group.active)).collect(),
            artboard: stage.as_ref().and_then(|stage| stage.artboard()),
            zoom: stage.as_ref().and_then(|stage| stage.view()).map(|view| view.zoom),
            project: document.map(|document| document.project_name().to_string()).unwrap_or_default(),
            dirty: document.is_some_and(|document| document.dirty()),
            dragging: dock.dragging(),
        }
    }
}

struct Wake0(rune::Waker);

impl Wake for Wake0 {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

fn init() -> State {
    let launch = Launch::from_env();
    let session = Session::start(&launch).expect("the application starts");
    let headless = std::env::args().any(|arg| matches!(arg.as_str(), "--snap" | "--script" | "--tree" | "--trace"));
    State { session, seen: Seen::default(), waker: Waker::noop().clone(), window: [0.0, 0.0], drawn: [0.0, 0.0], band: Default::default(), dock_ui: Default::default(), stage_ui: Default::default(), timeline_ui: Default::default(), properties_ui: Default::default(), vfx_ui: Default::default(), library_ui: Default::default(), shell: Default::default(), devtools: Default::default(), notice: None, headless }
}

fn setup(s: &mut State, waker: rune::Waker) {
    s.waker = Waker::from(Arc::new(Wake0(waker)));
}

fn poll(s: &mut State, _seconds: f64, tx: &mut Tx) -> bool {
    if s.headless {
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    let waker = s.waker.clone();
    let woken = s.session.woken(&waker);
    // The docking model and the timeline are told their sizes here, from what was drawn: no layout callback stands
    // between a resize and the core.
    if s.drawn == [0.0, 0.0] {
        tx.wake_after(std::time::Duration::from_millis(30));
    } else if s.window != s.drawn {
        s.window = s.drawn;
        s.dock(DockEvent::Resized { width: f64::from(s.drawn[0]), height: f64::from(s.drawn[1]), scale: 1.0 });
    }
    if let Some([width, height]) = timeline::size(s) {
        let geometry = &s.session.core().timeline().model().geometry;
        if (geometry.width - width).abs() > 0.5 || (geometry.height - height).abs() > 0.5 {
            s.send(Command::Timeline(TimelineEvent::Viewport { width, height }));
        }
    }
    s.session.frame();
    // Each part's own turn: timers, results of its own workers, sizes it reports to the core.
    let mut touched = false;
    touched |= band::poll(s, tx);
    touched |= dock::poll(s, tx);
    touched |= stage::poll(s, tx);
    touched |= timeline::poll(s, tx);
    touched |= properties::poll(s, tx);
    touched |= vfx::poll(s, tx);
    touched |= library::poll(s, tx);
    touched |= shell::poll(s, tx);
    touched |= devtools::poll(s, tx);
    if let Some(words) = s.session.take_notice() {
        s.notice = Some((words, Instant::now()));
        tx.wake_after(std::time::Duration::from_millis(2600));
    }
    let expired = s.notice.as_ref().is_some_and(|(_, since)| since.elapsed().as_millis() >= 2500);
    if expired {
        s.notice = None;
    }
    let seen = s.look();
    let changed = seen != s.seen;
    if changed {
        s.seen = seen;
    }
    woken || changed || expired || touched || s.headless
}

/// The keys the application takes when no field has them.
fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    // A part that has something open (a popup, a dialog, a field) hears the key first, the shell before the panels.
    if shell::key(s, event, tx) || devtools::key(s, event, tx) || dock::key(s, event, tx) || stage::key(s, event, tx) || timeline::key(s, event, tx) || properties::key(s, event, tx) || vfx::key(s, event, tx) || library::key(s, event, tx) || band::key(s, event, tx) {
        return true;
    }
    let mods = event.mods;
    match &event.key {
        Key::Text(key) if key == " " => s.run(CommandId::Play),
        Key::Left => s.timeline(CommandId::PreviousFrame, Payload::GlobalNavigation),
        Key::Right => s.timeline(CommandId::NextFrame, Payload::GlobalNavigation),
        Key::Home => s.timeline(CommandId::FirstFrame, Payload::GlobalNavigation),
        Key::End => s.timeline(CommandId::LastFrame, Payload::GlobalNavigation),
        Key::Command('z') if mods.shift => s.run(CommandId::Redo),
        Key::Command('z') => s.run(CommandId::Undo),
        Key::Command('y') => s.run(CommandId::Redo),
        Key::Command('s') => s.run(CommandId::Save),
        Key::Escape => s.dock(DockEvent::Escape),
        _ => return false,
    }
    true
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = look::palette();
    let _ = cx;
    let mut root = el().key("root").w_full().h_full().fill(c(p.surface_field));
    root = root.child(band::view(s, p));
    root = root.children(dock::view(s, p));
    // Over the docked window: the developer tools' overlay, then whatever the shell has open (Home, a menu, a dialog).
    root = root.children(devtools::overlay(s, p));
    root = root.children(shell::overlay(s, p));
    if let Some((words, _)) = &s.notice {
        root = root.child(
            el().key("notice-row").absolute(0.0, 64.0).w_full().center().child(el().key("notice").h(34.0).px(16.0).radius(17.0).center().fill(c(p.surface_inverse)).child(text(words.clone()).font(ui::BODY).color(c(p.text_inverse)))),
        );
    }
    root
}

/// Draws Rune's frame, with the stage's picture recorded at its slot.
#[derive(Default)]
struct Stage {
    backing: Option<backing::Backing>,
    marks: Option<marks::Marks>,
    animating: bool,
    device: Option<rune::compose::DeviceKey>,
    gpu: u64,
}

impl Compositor<State> for Stage {
    fn animating(&self) -> bool {
        self.animating
    }

    fn render(&mut self, f: &mut Frame<'_, State>) {
        let key = f.device_key();
        if self.device != Some(key) {
            self.device = Some(key);
            self.gpu += 1;
            self.backing = None;
            self.marks = None;
        }
        let (device, queue, format, size) = (f.device, f.queue, f.format, f.size);
        let rt = &mut *f.rt;
        let scale = rt.env.scale;
        rt.state.drawn = [size.0 as f32 / scale, size.1 as f32 / scale];
        let place = rt.presented("stage-picture").map(|(rect, _)| rect).filter(|rect| rect[2] >= 1.0 && rect[3] >= 1.0);
        let surface = rt.state.session.stage();
        if let (Some(surface), Some([x, y, w, h])) = (&surface, place) {
            surface.prepare(Place { origin: [f64::from(x), f64::from(y)], size: [f64::from(w), f64::from(h)], dpr: f64::from(scale) }, Gpu { id: self.gpu, device, queue, format });
        }
        self.animating = rt.state.session.animating();
        if self.backing.as_ref().is_none_or(|backing| backing.format() != format) {
            self.backing = Some(backing::Backing::new(device, format));
        }
        if self.marks.as_ref().is_none_or(|marks| marks.format() != format) {
            self.marks = Some(marks::Marks::new(device, format));
        }
        // The handles of the picture on show, read once after `prepare` took the newest picture: drawn right over it.
        if let (Some(marks), Some(surface), Some([_, _, w, h])) = (self.marks.as_mut(), &surface, place) {
            marks.upload(device, queue, &surface.marks(), scale, [w * scale, h * scale]);
        }
        let marks = self.marks.as_ref();
        let backing = self.backing.as_ref();
        let clear = rt.clear_color();
        f.ui.prepare(device, queue, &mut rt.text.atlas, &rt.instances, size);
        f.ui.draw_with(f.encoder, f.target, clear, &mut |pass, site| {
            if site.mark != STAGE {
                return;
            }
            let (Some(surface), Some([x, y, w, h])) = (&surface, place) else { return };
            let left = (x * scale - site.origin[0]).max(0.0);
            let top = (y * scale - site.origin[1]).max(0.0);
            let width = (w * scale).min(site.size[0] as f32 - left);
            let height = (h * scale).min(site.size[1] as f32 - top);
            if width >= 1.0 && height >= 1.0 {
                // The canvas's backing, read now and drawn in this pass: it can never be a frame behind the picture.
                if let (Some(backing), Some([bx, by, bw, bh])) = (backing, surface.artboard()) {
                    let (l, t) = ((left + bx as f32 * scale).max(left), (top + by as f32 * scale).max(top));
                    let r = (left + (bx + bw) as f32 * scale).min(left + width);
                    let b = (top + (by + bh) as f32 * scale).min(top + height);
                    backing.draw(pass, [l, t, r - l, b - t]);
                }
                pass.set_viewport(left, top, width, height, 0.0, 1.0);
                surface.present(pass);
                if let Some(marks) = marks {
                    marks.draw(pass);
                }
            }
        });
    }
}

fn main() {
    let spec = AppSpec::<State> { min_size: Some((1100.0, 700.0)), setup: Some(setup), poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("StykAnimate", (1440.0, 900.0), init, view) };
    let mut app = App::new(spec).compositor(Stage::default());
    // A run that must stay off the desktop of the person at the computer: off-screen and without focus.
    if std::env::var_os("STYK_BACKGROUND_WINDOW").is_some() {
        app = app.window_options(rune::WindowOptions { position: Some((-16000, -16000)), ..Default::default() }).open_inactive();
    }
    app.run();
}
