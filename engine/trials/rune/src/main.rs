//! The new shell on Rune.
//!
//! The interface is a tree of keyed elements built from `trial_shell::View`; Rune animates between the trees (the
//! switches' thumbs, the playhead, the tool rail). The stage is an effect slot: Rune's compositor hook hands the open
//! render pass at the slot's place in painter order, and the core records its picture there, on Rune's wgpu device.
//!
//! Rune reads the command line itself (`--snap out.png --at 4`, `--tree`, `--script`): the project comes from
//! `STYK_FILE`, the first frame from `STYK_FRAME`.

// No console window beside the program. Headless runs still print when started from a terminal that redirects output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use rune::color::srgb_decode;
use rune::tok::motion;
use rune::{App, AppSpec, Color, Compositor, Cx, Drag, El, Frame, Icon, Phase as DragPhase, ScrollSpec, TextStyle, Tx, WheelEvent, col, effect, el, icon, row, text};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Wake, Waker};
use trial_shell::look::{self, Palette, Rgba};
use trial_shell::{Gpu, Keys, Launch, MouseButton, Phase, Place, Session, View};

/// The effect slot the stage's picture is drawn in.
const STAGE: u32 = 1;

struct State {
    session: Session,
    view: View,
    waker: Waker,
    tool: usize,
    workspace: usize,
    panel: usize,
    /// The timeline's horizontal scroll, in points.
    scroll: f32,
    /// Headless (`--snap`, `--script`): each frame waits a little, so the workers' real time passes.
    headless: bool,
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
    State { session, view: View::default(), waker: Waker::noop().clone(), tool: 1, workspace: 0, panel: 0, scroll: 0.0, headless }
}

fn setup(s: &mut State, waker: rune::Waker) {
    s.waker = Waker::from(Arc::new(Wake0(waker)));
}

fn poll(s: &mut State, _seconds: f64, _tx: &mut Tx) -> bool {
    if s.headless {
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let waker = s.waker.clone();
    let woken = s.session.woken(&waker);
    s.session.frame();
    let view = s.session.view();
    let changed = view != s.view;
    s.view = view;
    woken || changed || s.headless
}

fn c(color: Rgba) -> Color {
    Color { r: srgb_decode(f32::from(color.r) / 255.0), g: srgb_decode(f32::from(color.g) / 255.0), b: srgb_decode(f32::from(color.b) / 255.0), a: color.a }
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    c(Rgba::new(r, g, b, 1.0))
}

const BODY: TextStyle = TextStyle::new(12.5, 400.0);
const SMALL: TextStyle = TextStyle::new(11.0, 450.0);
const LABEL: TextStyle = TextStyle::new(13.0, 550.0);
const HEAD: TextStyle = TextStyle::new(16.0, 600.0);

/// An icon of the design system, kept for the life of the program as Rune's catalogue icons are.
fn glyph(name: &str) -> &'static Icon {
    static ICONS: OnceLock<Mutex<HashMap<String, &'static Icon>>> = OnceLock::new();
    let mut icons = ICONS.get_or_init(Default::default).lock().expect("the icon table");
    if let Some(icon) = icons.get(name) {
        return icon;
    }
    let body = trial_shell::icon_body(name).unwrap_or_default();
    let icon: &'static Icon = Box::leak(Box::new(Icon { name: Box::leak(name.to_string().into_boxed_str()), view: 24.0, body: Box::leak(body.into_boxed_str()) }));
    icons.insert(name.to_string(), icon);
    icon
}

/// A button that is an icon.
fn icon_button(key: &str, name: &str, on: bool, p: &Palette) -> El {
    el().key(key)
        .size(32.0, 32.0)
        .radius(look::CONTROL_RADIUS)
        .center()
        .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
        .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
        .press_scale(0.94)
        .motion(motion::SNAPPY)
        .child(icon(glyph(name), 18.0).color(if on { c(p.text_on_accent) } else { c(p.text_2) }))
}

/// A row of choices where one is on: the thumb slides to it on a spring.
fn segmented(key: &str, labels: &[&str], chosen: usize, width: f32, dots: Option<[Rgba; 3]>, p: &Palette, pick: fn(&mut State, usize)) -> El {
    let cell = (width - 6.0) / labels.len() as f32;
    let thumb = el().key(format!("{key}-thumb")).absolute(3.0 + cell * chosen as f32, 3.0).size(cell, 28.0).radius(14.0).fill(c(p.control_mode_thumb)).motion(motion::SNAPPY);
    let cells = labels.iter().enumerate().map(|(index, label)| {
        let ink = if index == chosen { c(p.on_control_mode_thumb) } else { c(p.text_2) };
        let mut cell_el = row().key(format!("{key}-{index}")).size(cell, 28.0).center().gap(7.0).radius(14.0).on_press(move |s: &mut State| pick(s, index));
        if let Some(dots) = dots {
            cell_el = cell_el.child(el().size(7.0, 7.0).radius(3.5).fill(c(dots[index])));
        }
        cell_el.child(text(*label).font(LABEL).color(ink))
    });
    el().key(key).size(width, 34.0).radius(17.0).fill(c(p.control_soft)).child(thumb).child(row().absolute(3.0, 3.0).children(cells))
}

fn band(s: &State, p: &Palette) -> El {
    let v = &s.view;
    let name = if v.project.is_empty() { "Opening…".to_string() } else { v.project.clone() };
    let mark = el().size(22.0, 22.0).radius(11.0).fill(c(p.accent)).center().child(text("S").font(LABEL).color(c(p.text_on_accent)));
    let tab = row().key("tab")
        .h(32.0).max_w(280.0).px(12.0).gap(8.0).items_center()
        .radius(look::CONTROL_RADIUS).fill(c(p.surface_raised)).border(1.0, c(p.line_1))
        .child(el().size(8.0, 8.0).radius(4.0).fill(if v.dirty { c(p.warning_dot) } else { c(p.mode_animate) }))
        .child(text(name).font(LABEL).color(c(p.text_1)).truncate())
        .child(icon(glyph("close"), 14.0).color(c(p.text_3)));
    let export = row().key("export")
        .h(34.0).px(16.0).gap(8.0).items_center().radius(17.0)
        .fill(c(p.primary)).hover(c(p.primary_hover)).press_scale(0.97).motion(motion::SNAPPY)
        .child(icon(glyph("export"), 16.0).color(c(p.on_primary)))
        .child(text("Export").font(LABEL).color(c(p.on_primary)));
    row().key("band").w_full().h(look::BAND).px(14.0).gap(10.0).items_center()
        .child(mark)
        .child(icon_button("home", "home", false, p))
        .child(tab)
        .child(icon_button("new", "plus", false, p))
        .child(el().grow(1.0))
        .child(segmented("workspace", &look::WORKSPACES, s.workspace, 270.0, Some([p.mode_animate, p.mode_draw, p.mode_build]), p, |s, index| s.workspace = index))
        .child(icon_button("undo", "undo", false, p))
        .child(icon_button("redo", "redo", false, p))
        .child(icon_button("save", "save", false, p))
        .child(export)
}

fn keys(mods: rune::Mods) -> Keys {
    Keys { shift: mods.shift, ctrl: mods.cmd || mods.ctrl, alt: mods.alt }
}

fn stage(s: &State, p: &Palette) -> El {
    let v = &s.view;
    let floating = |e: El| e.radius(18.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35));
    let mut area = el().key("stage").grow(1.0).h_full().min_w(0.0).fill(c(p.surface_stage)).clip_rounded(look::RADIUS)
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let phase = match drag.phase {
                DragPhase::Down => Phase::Down,
                DragPhase::Move => Phase::Move,
                DragPhase::Up => Phase::Up,
            };
            s.session.pointer(phase, MouseButton::Left, [f64::from(drag.x), f64::from(drag.y)], Keys::default());
        })
        .on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            s.session.wheel(None, Some([f64::from(wheel.dx), f64::from(wheel.dy)]), [f64::from(wheel.x), f64::from(wheel.y)], keys(wheel.mods));
            true
        });
    if let Some([x, y, w, h]) = v.artboard {
        area = area.child(el().key("artboard").absolute(x, y).size(w, h).fill(Color::WHITE).shadow(6.0, 18.0, Color::BLACK.alpha(0.3)));
    } else {
        area = area.child(col().absolute(0.0, 0.0).w_full().h_full().center().child(text("Opening the project…").font(BODY).color(c(p.text_3))));
    }
    // The picture, at its place in painter order: over the artboard, under the floating controls.
    area = area.child(effect(STAGE).key("stage-picture").absolute(0.0, 0.0).w_full().h_full());

    let size = if v.canvas[0] > 0 { format!("Scene  {} × {}", v.canvas[0], v.canvas[1]) } else { "Scene".to_string() };
    let chip = row().key("scene").absolute(12.0, 12.0).h(30.0).px(12.0).gap(8.0).items_center().radius(15.0).fill(c(p.surface_raised))
        .child(icon(glyph("layers"), 15.0).color(c(p.text_2)))
        .child(text(size).font(BODY).color(c(p.text_2)));
    let tools = look::TOOLS.iter().enumerate().map(|(index, (name, _))| {
        el().key(format!("tool-{index}")).size(look::TOOL, look::TOOL).radius(12.0).center()
            .fill(if s.tool == index { c(p.accent) } else { Color::TRANSPARENT })
            .hover(if s.tool == index { c(p.accent_strong) } else { c(p.surface_hover) })
            .press_scale(0.92).motion(motion::SNAPPY)
            .on_press(move |s: &mut State| s.tool = index)
            .child(icon(glyph(name), 19.0).color(if s.tool == index { c(p.text_on_accent) } else { c(p.text_2) }))
    });
    let rail = col().key("rail-side").absolute(0.0, 0.0).h_full().pl(12.0).justify_center().child(floating(col().key("rail").padding(6.0).gap(6.0).children(tools)));
    let zoom = v.zoom.map(|zoom| format!("{zoom:.0}%")).unwrap_or_else(|| "—".to_string());
    let pill = floating(row().key("view-pill").h(38.0).px(6.0).gap(4.0).items_center())
        .child(icon_button("zoom-out", "chevron-down", false, p).on_press(|s: &mut State| s.session.zoom(1.0 / 1.25, centre(s))))
        .child(el().w(56.0).center().child(text(zoom).font(LABEL).color(c(p.text_1))))
        .child(icon_button("zoom-in", "chevron-up", false, p).on_press(|s: &mut State| s.session.zoom(1.25, centre(s))))
        .child(icon_button("fit", "maximize", false, p).on_press(|s: &mut State| s.session.fit()));
    let bottom = col().key("pill-side").absolute(0.0, 0.0).w_full().h_full().justify_end().items_center().pb(12.0).child(pill);
    area.child(chip).child(rail).child(bottom)
}

/// The middle of the stage, about which the zoom buttons zoom.
fn centre(s: &State) -> [f64; 2] {
    match s.view.artboard {
        Some([x, y, w, h]) => [f64::from(x + w / 2.0), f64::from(y + h / 2.0)],
        None => [400.0, 300.0],
    }
}

fn properties(s: &State, p: &Palette) -> El {
    let v = &s.view;
    let tabs = segmented("panel", &look::PANELS, s.panel, look::PROPERTIES - 24.0, None, p, |s, index| s.panel = index);
    let mut body = col().key("properties-body").w_full().gap(8.0);
    if s.panel != 0 {
        body = body.child(el().w_full().h(160.0).center().child(text(format!("{} comes with the build-out", look::PANELS[s.panel])).font(BODY).color(c(p.text_3))));
    } else {
        let name = if v.properties.name.is_empty() { "Nothing selected".to_string() } else { v.properties.name.clone() };
        body = body.child(
            row().key("target").w_full().h(40.0).px(4.0).gap(8.0).items_center()
                .child(icon(glyph("joints"), 16.0).color(c(p.text_2)))
                .child(text(name).font(HEAD).color(c(p.text_1)).truncate())
                .child(el().grow(1.0))
                .child(text(v.properties.kind.clone()).font(SMALL).color(c(p.text_3))),
        );
        for section in &v.properties.sections {
            let half = (look::PROPERTIES - 24.0 - 28.0 - 8.0) / 2.0;
            let fields = section.fields.iter().enumerate().map(|(index, field)| {
                let mut value = row().gap(6.0).items_center();
                if let Some(swatch) = field.swatch {
                    value = value.child(el().size(14.0, 14.0).radius(4.0).fill(rgb(swatch)));
                }
                col().key(format!("{}-{index}", section.title)).size(half, 44.0).px(10.0).gap(2.0).radius(look::CONTROL_RADIUS).justify_center()
                    .fill(c(p.surface_well)).hover(c(p.surface_hover)).motion(motion::SNAPPY)
                    .child(text(field.label.clone()).font(SMALL).color(c(p.text_3)).truncate())
                    .child(value.child(text(field.value.clone()).font(LABEL).color(c(p.text_1)).truncate()))
            });
            body = body.child(
                col().key(format!("card-{}", section.title)).w_full().padding(14.0).gap(10.0).radius(12.0).fill(c(p.surface_raised))
                    .child(text(section.title.clone()).font(LABEL).color(c(p.text_1)))
                    .child(row().w_full().flex_wrap().gaps(8.0, 8.0).children(fields)),
            );
        }
        if v.properties.sections.is_empty() {
            body = body.child(el().w_full().h(120.0).center().child(text("Select something on the stage").font(BODY).color(c(p.text_3))));
        }
    }
    col().key("properties").w(look::PROPERTIES).h_full().padding(12.0).gap(10.0).radius(look::RADIUS).fill(c(p.surface)).border(1.0, c(p.line_1))
        .child(tabs)
        .child(el().key("properties-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(body))
}

fn timeline(s: &State, p: &Palette) -> El {
    let t = &s.view.timeline;
    let play = el().key("play").size(34.0, 34.0).radius(17.0).center().fill(c(p.surface_selected)).hover(c(p.surface_selected_hover)).press_scale(0.92).motion(motion::SNAPPY)
        .on_press(|s: &mut State| s.session.toggle_play())
        .child(icon(glyph(if t.playing { "pause" } else { "play" }), 16.0).color(c(p.text_1)));
    let transport = row().key("transport").w_full().h(look::TRANSPORT).px(12.0).gap(6.0).items_center()
        .child(icon_button("previous", "previous", false, p).on_press(|s: &mut State| s.session.step(false)))
        .child(play)
        .child(icon_button("next", "next", false, p).on_press(|s: &mut State| s.session.step(true)))
        .child(el().w(8.0))
        .child(text(t.timecode()).font(TextStyle::new(15.0, 600.0)).color(c(p.text_1)))
        .child(text(format!("{:.0} fps", t.fps)).font(BODY).color(c(p.text_3)))
        .child(el().grow(1.0))
        .child(text(format!("Frame {} of {}", t.tick.floor() as i64 + 1, t.total.max(1))).font(BODY).color(c(p.text_2)));

    let frame_x = |tick: f32| tick * look::FRAME - s.scroll;
    let first = (s.scroll / look::FRAME).floor().max(0.0) as u32;
    let last = (first + 140).min(t.total);
    let numbers = (first..=last).filter(|tick| (tick + 1) % 5 == 0 || *tick == 0).map(|tick| {
        el().absolute(frame_x(tick as f32) - 8.0, 0.0).size(look::FRAME + 16.0, look::RULER).center().child(text((tick + 1).to_string()).font(SMALL).color(c(p.text_3)))
    });
    let names = col().key("names").w(look::NAMES).h_full().border(0.0, c(p.line_1))
        .child(row().w_full().h(look::RULER).px(14.0).items_center().child(text(format!("Layers · {}", t.layers.len())).font(SMALL).color(c(p.text_3))))
        .children(t.layers.iter().enumerate().map(|(index, layer)| {
            let ink = if layer.hidden { c(p.text_disabled) } else if layer.active { c(p.text_1) } else { c(p.text_2) };
            row().key(format!("name-{}", layer.id)).w_full().h(look::ROW).pl(14.0 + layer.depth as f32 * 14.0).pr(12.0).gap(10.0).items_center()
                .fill(if layer.active { c(p.surface_selected) } else if index % 2 == 1 { c(p.sheet_row_alt) } else { Color::TRANSPARENT })
                .child(el().size(7.0, 7.0).radius(3.5).fill(if layer.active { c(p.accent) } else { c(p.neutral_dot) }))
                .child(text(layer.name.clone()).font(BODY).color(ink).truncate())
                .child(el().grow(1.0))
                .child(icon(glyph(if layer.hidden { "eye-off" } else { "eye" }), 14.0).color(c(p.text_3)))
        }));
    let lanes = t.layers.iter().enumerate().map(|(index, layer)| {
        let spans = layer.spans.iter().filter(|(start, end, _)| *end >= first && *start <= last).map(|(start, end, empty)| {
            el().absolute(frame_x(*start as f32) + 1.0, 5.0).size((*end - *start) as f32 * look::FRAME - 2.0, look::ROW - 10.0).radius(5.0).fill(if *empty { c(p.sheet_cell_blank) } else { c(p.sheet_span) })
        });
        el().key(format!("lane-{}", layer.id)).w_full().h(look::ROW)
            .fill(if layer.active { c(p.surface_selected) } else if index % 2 == 1 { c(p.sheet_row_alt) } else { Color::TRANSPARENT })
            .children(spans)
    });
    let x = frame_x(t.tick.floor() as f32) + look::FRAME / 2.0;
    let playhead = el().key("playhead").absolute(x - 15.0, 5.0).size(30.0, 400.0).motion(motion::SNAPPY)
        .child(el().absolute(14.25, 9.0).size(1.5, 400.0).fill(c(p.sheet_playhead)))
        .child(el().absolute(0.0, 0.0).size(30.0, 18.0).radius(6.0).fill(c(p.sheet_playhead_tab)).center().child(text((t.tick.floor() as i64 + 1).to_string()).font(SMALL).color(c(p.sheet_playhead_ink))));
    let frames = col().key("frames").grow(1.0).h_full().min_w(0.0).clip_rounded(0.0)
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let total = s.view.timeline.total.saturating_sub(1) as f32;
            let tick = ((drag.x + s.scroll) / look::FRAME).floor().clamp(0.0, total);
            if (f64::from(tick) - s.view.timeline.tick.floor()).abs() > 0.5 {
                s.session.seek(f64::from(tick));
            }
        })
        .on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            let content = s.view.timeline.total as f32 * look::FRAME;
            s.scroll = (s.scroll - wheel.dy - wheel.dx).clamp(0.0, (content - 400.0).max(0.0));
            true
        })
        .child(el().w_full().h(look::RULER).children(numbers))
        .children(lanes)
        .child(playhead);
    col().key("timeline").w_full().h(look::TIMELINE).radius(look::RADIUS).fill(c(p.surface)).border(1.0, c(p.line_1)).clip_rounded(look::RADIUS)
        .child(transport)
        .child(el().w_full().h(1.0).fill(c(p.line_1)))
        .child(row().w_full().grow(1.0).min_h(0.0).child(names).child(el().w(1.0).h_full().fill(c(p.line_1))).child(frames))
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let p = look::palette();
    let mut root = col().w_full().h_full().fill(c(p.surface_field))
        .child(band(s, p))
        .child(
            col().w_full().grow(1.0).min_h(0.0).px(look::GAP).pb(look::GAP).gap(look::GAP)
                .child(row().w_full().grow(1.0).min_h(0.0).gap(look::GAP).child(stage(s, p)).child(properties(s, p)))
                .child(timeline(s, p)),
        );
    if let Some(notice) = &s.view.notice {
        root = root.child(row().absolute(0.0, look::BAND + 20.0).w_full().center().child(el().key("notice").h(34.0).px(16.0).radius(17.0).center().fill(c(p.surface_inverse)).child(text(notice.clone()).font(BODY).color(c(p.text_inverse)))));
    }
    root
}

/// Draws Rune's frame, with the stage's picture recorded at its slot.
#[derive(Default)]
struct Stage {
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
        }
        let (device, queue, format, size) = (f.device, f.queue, f.format, f.size);
        let rt = &mut *f.rt;
        let scale = rt.env.scale;
        let place = rt.presented("stage-picture").map(|(rect, _)| rect).filter(|rect| rect[2] >= 1.0 && rect[3] >= 1.0);
        let surface = rt.state.session.stage();
        if let (Some(surface), Some([x, y, w, h])) = (&surface, place) {
            surface.prepare(Place { origin: [f64::from(x), f64::from(y)], size: [f64::from(w), f64::from(h)], dpr: f64::from(scale) }, Gpu { id: self.gpu, device, queue, format });
        }
        self.animating = rt.state.session.animating();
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
                pass.set_viewport(left, top, width, height, 0.0, 1.0);
                surface.present(pass);
            }
        });
    }
}

fn main() {
    let spec = AppSpec::<State> { min_size: Some((960.0, 600.0)), setup: Some(setup), poll: Some(poll), ..AppSpec::new("StykAnimate · Rune trial", (1440.0, 900.0), init, view) };
    let mut app = App::new(spec).compositor(Stage::default());
    // A run that must stay off the desktop of the person at the computer: off-screen and without focus.
    if std::env::var_os("STYK_BACKGROUND_WINDOW").is_some() {
        app = app.window_options(rune::WindowOptions { position: Some((-16000, -16000)), ..Default::default() }).open_inactive();
    }
    app.run();
}
