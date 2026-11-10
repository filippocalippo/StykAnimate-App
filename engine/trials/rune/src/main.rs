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
mod build;
mod devtools;
mod dock;
mod draw;
mod library;
mod properties;
mod shell;
mod stage;
mod timeline;
mod ui;
mod vfx;

use rune::{App, AppSpec, Compositor, Cx, El, Frame, Key, KeyEvent, Tx, el};
use std::sync::Arc;
use std::task::{Wake, Waker};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::dock::Event as DockEvent;
use trial_shell::core::inspector::model::Inspector;
use trial_shell::core::layout::Solution;
use trial_shell::core::timeline::{Event as TimelineEvent, Model as TimelineModel, Payload};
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
    /// The band, the menus, the message slot and the dialogs the shell draws.
    shell: (Option<trial_shell::core::shell::band::Layout>, Vec<trial_shell::core::shell::TabView>, bool, Option<trial_shell::core::shell::Hover>),
    overlays: (Vec<(u64, Option<usize>, Option<usize>)>, Option<u64>, bool, bool, Option<trial_shell::core::focus::FocusId>),
    library: u64,
    settings: Vec<trial_shell::core::engine::Value>,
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
    pub draw_ui: draw::Local,
    pub build_ui: build::Local,
    /// Headless (`--snap`, `--script`): each frame waits a little, so the workers' real time passes.
    headless: bool,
}

impl State {
    /// Says something to the person through the core's message slot, as every part of the interface does.
    pub fn say(&mut self, words: String) {
        use trial_shell::core::commands::{Notice, Severity};
        let notice = Notice { message: trial_shell::core::i18n::Msg::owned(words), severity: Severity::Warning };
        drop(self.session.core_mut().show_notice(notice));
    }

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
            shell: { let shell = self.session.host().shell(); (Some(shell.layout().clone()), shell.tabs().to_vec(), shell.home(), shell.hover()) },
            overlays: (
                core.overlays().menus().iter().map(|menu| (menu.id(), menu.hovered(), menu.current())).collect(),
                core.overlays().messages().current().map(|message| message.id),
                core.recovery().closing().is_some(),
                core.recovery_chooser().is_some(),
                core.focus().focused(),
            ),
            library: self.session.host().library().map_or(0, |lane| lane.latest().serial),
            settings: trial_shell::core::settings::SettingId::ALL.iter().map(|id| core.settings().value(*id)).collect(),
        }
    }

    /// An event of the band, for the core's shell.
    pub fn shell_event(&mut self, event: trial_shell::core::shell::Event) {
        self.session.host_mut().shell_event(event);
    }
}

struct Wake0(rune::Waker);

impl Wake for Wake0 {
    fn wake(self: Arc<Self>) {
        (self.0)();
    }
}

fn init() -> State {
    // The developer tools' trace clock, before any instrumented worker starts (nothing without the feature).
    devtools::initialize();
    // The file it was started with (a file association, a drop on the program, `STYK_FILE`), else Home.
    let file = Launch::file_from_env();
    let mut session = Session::start_app(file.clone(), Launch::frame_from_env()).expect("the application starts");
    if file.is_none() {
        session.host_mut().shell_event(trial_shell::core::shell::Event::Home);
    }
    let headless = std::env::args().any(|arg| matches!(arg.as_str(), "--snap" | "--script" | "--tree" | "--trace"));
    State { session, seen: Seen::default(), waker: Waker::noop().clone(), window: [0.0, 0.0], drawn: [0.0, 0.0], band: Default::default(), dock_ui: Default::default(), stage_ui: Default::default(), timeline_ui: Default::default(), properties_ui: Default::default(), vfx_ui: Default::default(), library_ui: Default::default(), shell: Default::default(), devtools: Default::default(), draw_ui: Default::default(), build_ui: Default::default(), headless }
}

fn setup(s: &mut State, waker: rune::Waker) {
    s.shell.home.images = Some(rune::ImageCache::new(waker.clone()));
    s.waker = Waker::from(Arc::new(Wake0(waker)));
}

fn poll(s: &mut State, _seconds: f64, tx: &mut Tx) -> bool {
    if s.headless {
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    // After the headless pause: the turn measured is the interface thread's own work.
    devtools::begin(s);
    let waker = s.waker.clone();
    let woken = s.session.woken(&waker);
    // The docking model and the timeline are told their sizes here, from what was drawn: no layout callback stands
    // between a resize and the core.
    if s.drawn == [0.0, 0.0] {
        tx.wake_after(std::time::Duration::from_millis(30));
    } else {
        // The interface's own size: the window's, divided by the UI scale the person chose (Settings › Appearance).
        let k = shell::ui_scale(s);
        let logical = [s.drawn[0] / k, s.drawn[1] / k];
        if s.window != logical {
            // The person is steering the window's size: what follows it lands on the frame, with no spring.
            tx.instant();
            s.window = logical;
            s.dock(DockEvent::Resized { width: f64::from(logical[0]), height: f64::from(logical[1]), scale: 1.0 });
        }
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
    touched |= draw::poll(s, tx);
    touched |= build::poll(s, tx);
    let seen = s.look();
    let changed = seen != s.seen;
    if changed {
        s.seen = seen;
    }
    woken || changed || touched || s.headless
}

/// The keys the application takes when no field has them.
fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    // A part that has something open (a popup, a dialog, a field) hears the key first, the shell before the panels.
    if shell::key(s, event, tx) || devtools::key(s, event, tx) || build::key(s, event, tx) || dock::key(s, event, tx) || draw::key(s, event, tx) || stage::key(s, event, tx) || timeline::key(s, event, tx) || properties::key(s, event, tx) || vfx::key(s, event, tx) || library::key(s, event, tx) || band::key(s, event, tx) {
        return true;
    }
    // Escape steps back out of a dock gesture before it reaches the registry.
    if event.key == Key::Escape && s.session.core().dock().dragging() {
        s.dock(DockEvent::Escape);
        return true;
    }
    // Every other key is the shortcut registry's, with the panel under the pointer holding focus.
    shell::shortcut(s, event, false)
}

/// A key came up: held shortcuts end (Space to play or pan), the Ctrl+Tab board commits.
fn on_key_up(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    shell::key_up(s, event)
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    // The theme follows the setting; "system" is the dark the app has today on a dark desktop.
    let p = shell::palette(s);
    cx.help_look(shell::tooltip_look(p));
    let k = shell::ui_scale(s);
    let mut root = if k == 1.0 { el().key("root").w_full().h_full() } else { el().key("root").w(s.window[0]).h(s.window[1]).origin(0.0, 0.0).scale(k) };
    root = root.fill(c(p.surface_field));
    root = root.child(band::view(s, p));
    root = root.children(dock::view(s, p));
    // Over the docked window: the developer tools' overlay, then whatever the shell has open (Home, a menu, a dialog).
    // What the panels show over the window: a menu, the colour picker.
    root = root.children(properties::overlay(s, p));
    root = root.children(vfx::overlay(s, p));
    root = root.children(timeline::overlay(s, p));
    root = root.children(library::overlay(s, p));
    root = root.children(build::overlay(s, p));
    root = root.children(devtools::overlay(s, p));
    root = root.children(shell::overlay(s, p));
    root.on_pointer_move(|s: &mut State, at: rune::PointerPress| {
        let k = shell::ui_scale(s);
        s.shell.pointer = [at.x / k, at.y / k];
    })
        .on_key_up(on_key_up)
        .on_drop_files(|s: &mut State, files: &[std::path::PathBuf], _tx: &mut Tx| shell::dropped(s, files))
}

/// Draws Rune's frame, with the stage's picture recorded at its slot.
#[derive(Default)]
struct Stage {
    backing: Option<backing::Backing>,
    marks: Option<marks::Marks>,
    ink: Option<draw::Ink>,
    quads: Option<marks::Quads>,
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
            self.ink = None;
            self.quads = None;
        }
        let (device, queue, format, size) = (f.device, f.queue, f.format, f.size);
        let rt = &mut *f.rt;
        let scale = rt.env.scale;
        rt.state.drawn = [size.0 as f32 / scale, size.1 as f32 / scale];
        shell::timing::frame(&mut rt.state);
        // A part's menu anchored to an element opens beside it as drawn.
        if let Some(key) = shell::popup::wanted(&rt.state) {
            let rect = rt.presented(&key).map(|(rect, _)| rect);
            shell::popup::drawn(&mut rt.state, key, rect);
        }
        let place = rt.presented("stage-picture").map(|(rect, _)| rect).filter(|rect| rect[2] >= 1.0 && rect[3] >= 1.0);
        let surface = rt.state.session.stage();
        if let (Some(surface), Some([x, y, w, h])) = (&surface, place) {
            surface.prepare(Place { origin: [f64::from(x), f64::from(y)], size: [f64::from(w), f64::from(h)], dpr: f64::from(scale) }, Gpu { id: self.gpu, device, queue, format });
        }
        self.animating = rt.state.session.animating() || draw::animating(&rt.state);
        if self.ink.as_ref().is_none_or(|ink| ink.format() != format) {
            self.ink = Some(draw::Ink::new(device, format));
        }
        // The stroke's ink, placed with the view now, drawn over the picture in the same pass.
        if let (Some(ink), Some([_, _, w, h])) = (self.ink.as_mut(), place) {
            ink.upload(device, queue, &rt.state, scale, [w * scale, h * scale]);
        }
        if self.backing.as_ref().is_none_or(|backing| backing.format() != format) {
            self.backing = Some(backing::Backing::new(device, format));
        }
        if self.marks.as_ref().is_none_or(|marks| marks.format() != format) {
            self.marks = Some(marks::Marks::new(device, format));
            self.quads = Some(marks::Quads::new(device, format));
        }
        // What is drawn over the picture, placed from the picture `prepare` just took: the grid, guides, camera outline,
        // VFX handles and marquee.
        let overlay = rt.state.session.core().stage_overlay();
        // The handles of the picture on show, read once after `prepare` took the newest picture: drawn right over it.
        if let (Some(marks), Some(surface), Some([_, _, w, h])) = (self.marks.as_mut(), &surface, place) {
            // Draw hides the rig's handles; the VFX panel's handles are the panel's (it shows them when it has some).
            let shown = if draw::active(&rt.state) { Vec::new() } else { surface.marks() };
            marks.upload(device, queue, &shown, &overlay.discs, scale, [w * scale, h * scale]);
        }
        // The grid, the guides and the marquee, placed from the picture on show as the handles are.
        if let (Some(quads), Some([_, _, w, h])) = (self.quads.as_mut(), place) {
            let (under, over) = (&overlay.under, &overlay.over);
            quads.upload(device, queue, under, over, scale, [w * scale, h * scale]);
        }
        let marks = self.marks.as_ref();
        let quads = self.quads.as_ref();
        let ink = self.ink.as_ref();
        let backing = self.backing.as_ref();
        let clear = rt.clear_color();
        let span = devtools::render_span(&rt.state);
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
                    backing.upload(queue, [left + bx as f32 * scale, top + by as f32 * scale], scale);
                    backing.draw(pass, [l, t, r - l, b - t]);
                }
                pass.set_viewport(left, top, width, height, 0.0, 1.0);
                surface.present(pass);
                // The wet ink is the picture's own (the committed stroke joins it), so it lies under the aids.
                if let Some(ink) = ink { ink.draw(pass); }
                if let Some(quads) = quads { quads.draw_under(pass); }
                if let Some(marks) = marks { marks.draw(pass); }
                if let Some(quads) = quads { quads.draw_over(pass); }
            }
        });
        drop(span);
        devtools::rendered(f.rt);
    }
}

/// The window as a person runs it reopens itself while the close question is open.
static HANDLE: std::sync::OnceLock<rune::AppHandle<State>> = std::sync::OnceLock::new();

/// The window's close button, Alt+F4 or the system asked to close: every project is answered for first. Rune hides the
/// window before it asks; while the question is open the window shows again at once, and it closes when the core says so.
fn on_close(s: &mut State, tx: &mut Tx) {
    shell::window::remember(s);
    if shell::close_requested(s) {
        tx.quit();
    } else if let Some(handle) = HANDLE.get() {
        handle.open();
    }
}

fn main() {
    shell::timing::start();
    let background = std::env::var_os("STYK_BACKGROUND_WINDOW").is_some();
    let headless = std::env::args().any(|arg| matches!(arg.as_str(), "--snap" | "--script" | "--tree" | "--trace"));
    // One program per profile: a later start hands its arguments to the running one and ends. Only for a person's own
    // run (a data folder named, on the desktop).
    if !background && !headless && let Some(dir) = std::env::var_os("STYK_USER_DATA_DIR") {
        let id = format!("app.stykanimate.native.{:x}", shell::window::profile_id(&dir));
        if !rune::single_instance(&id) {
            return;
        }
    }
    let remembered = shell::window::remembered().filter(|_| !background && !headless);
    let size = remembered.map_or((1440.0, 900.0), |window| window.size);
    let spec = AppSpec::<State> { min_size: Some((1100.0, 700.0)), setup: Some(setup), poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("StykAnimate", size, init, view) };
    // Frameless: the band is the title bar, Rune draws the caption buttons over its trailing edge and keeps the
    // system's resize edges, snapping and window menu.
    let mut app = App::new(spec).compositor(Stage::default()).titlebar(rune::Titlebar::new(band::HEIGHT)).keep_running().on_close(on_close);
    // A run that must stay off the desktop of the person at the computer: off-screen and without focus.
    if background {
        app = app.window_options(rune::WindowOptions { position: Some((-16000, -16000)), ..Default::default() }).open_inactive();
    } else if let Some(window) = remembered {
        // Where it was when it last closed, and maximized again if it was.
        if let Some(position) = window.position {
            app = app.window_options(rune::WindowOptions { position: Some(position), ..Default::default() });
        }
        app = app.maximized(window.maximized);
    }
    let _ = HANDLE.set(app.handle());
    app.run();
}
