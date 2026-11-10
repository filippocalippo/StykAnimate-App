//! The Draw workspace: its tool rail, its quick bar in the stage header, its panel in Properties, and the stroke's ink,
//! drawn in the stage's own render pass over the picture on show.
//!
//! Everything is the core's (`styk_core::drawing`): the tools, tips and colours are `studio`'s, a slider or a button
//! sends `Command::Draw`, the ink is `live`'s in document units. This only places and paints them. The pen source (the
//! window's `WM_POINTER` subclass) is attached here once the window exists; its samples reach the core through the
//! queue the stage drains on each wake.

use crate::State;
use crate::ui::{BODY, LABEL, SMALL, TITLE, c, ic, msg, rgb};
use rune::{Color, Drag, El, Phase as DragPhase, Tx, WheelEvent, col, el, row, text};
use trial_shell::core::commands::Command;
use trial_shell::core::drawing::brush::{FIRM_CURVE, Key, LINEAR_CURVE, PRESETS, SOFT_CURVE};
use trial_shell::core::drawing::studio::{Event, QuickBar, SelectShape, ShapeKind, Slider, SliderView, Tool};
use trial_shell::core::i18n::Msg;
use trial_shell::look::Palette;

/// What Draw keeps for itself: the pen source while it is attached, and a rail button's open variant list.
#[derive(Default)]
pub struct Local {
    #[cfg(windows)]
    source: Option<styk_platform::input::windows::pointer::WindowsInput>,
    tried: bool,
    variants: Option<Tool>,
    /// The studio's version and the readout's visibility the view was last built from.
    seen: (u64, bool),
}

/// Changes whenever Draw's state does: a view that memoises Draw's panel keys it with this.
pub fn version(s: &State) -> u64 {
    s.session.core().draw().studio().version()
}

/// Draw is the workspace.
pub fn active(s: &State) -> bool {
    s.session.core().dock().workspace() == trial_shell::core::layout::Workspace::Draw
}

fn draw(s: &mut State, event: Event) {
    s.send(Command::Draw(event));
}

/// Something of Draw moves on its own: a stroke is down or its ink is still on the stage.
pub fn animating(s: &State) -> bool {
    let draw = s.session.core().draw();
    draw.busy() || draw.ink().is_some_and(|ink| !ink.strokes.is_empty())
}

/// This part's turn: the pen source is attached once the window exists, and the readout's timer runs.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    #[cfg(windows)]
    if !s.draw_ui.tried && s.window != [0.0, 0.0] {
        s.draw_ui.tried = true;
        let headless = std::env::args().any(|arg| matches!(arg.as_str(), "--snap" | "--script" | "--tree" | "--trace"));
        if !headless && let Some(hwnd) = styk_platform::input::windows::pointer::WindowsInput::thread_window() {
            let queue = trial_shell::core::services::input::InputQueue::new();
            let progress = s.session.host().progress();
            queue.set_waker(std::sync::Arc::new(move || progress.notify()));
            if let Ok(source) = styk_platform::input::windows::pointer::WindowsInput::attach_hwnd(hwnd, queue.clone()) {
                s.draw_ui.source = Some(source);
                s.session.host_mut().core.set_pen_queue(queue);
            }
        }
    }
    let now = s.session.now();
    let studio = s.session.core().draw().studio();
    let seen = (studio.version(), studio.hud(now).is_some());
    if let Some(until) = studio.hud_until().filter(|until| *until > now) {
        tx.wake_after(std::time::Duration::from_millis(until - now + 1));
    }
    if seen != s.draw_ui.seen {
        s.draw_ui.seen = seen;
        return true;
    }
    false
}

/// Draw's keys that the stage's own would take otherwise (V and H are Transform and Pan here), and Escape for an open
/// variant list.
pub fn key(s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx) -> bool {
    use rune::Key as K;
    if !active(s) {
        return false;
    }
    if event.key == K::Escape && s.draw_ui.variants.take().is_some() {
        return true;
    }
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    match &event.key {
        K::Text(t) if t.eq_ignore_ascii_case("v") => draw(s, Event::Tool(Tool::Transform)),
        K::Text(t) if t.eq_ignore_ascii_case("h") => draw(s, Event::Tool(Tool::Pan)),
        _ => return false,
    }
    true
}

// ---- The tool rail ----

fn rail_button(s: &State, key: String, icon: &str, on: bool, tick: bool, title: &Msg, p: &Palette) -> El {
    let mut button = el().key(key)
        .size(40.0, 40.0)
        .radius(12.0)
        .center()
        .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
        .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
        .help(msg(s, title))
        .child(ic(icon, 19.0, if on { c(p.text_on_accent) } else { c(p.text_2) }));
    if tick {
        button = button.child(el().absolute(31.0, 31.0).size(4.0, 4.0).fill(if on { c(p.text_on_accent) } else { c(p.text_3) }));
    }
    button
}

/// The Draw rail (`RAIL_TOOLS.draw`): +, Brush, Eraser, Fill, Select pixels, Shapes, Transform, Pan, at the place the
/// docking model gives the rail.
pub fn rail(s: &State, at: [f32; 2], size: [f32; 2], p: &Palette) -> Vec<El> {
    let width = size[0];
    // The docking model sizes the rail for Animate's four tools: Draw's eight sit centred on the same place, inside the stage.
    let height = 6.0 + 14.0 + 6.0 + 8.0 * 46.0 - 6.0 + 6.0 + 2.0;
    let at = [at[0], (at[1] + size[1] / 2.0 - height / 2.0).max(8.0)];
    let studio = s.session.core().draw().studio();
    let tool = studio.tool();
    let mut rail = col().key("draw-rail")
        .absolute(at[0], at[1])
        .w(width)
        .padding(6.0)
        .gap(6.0)
        .items_center()
        .radius(18.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_1))
        .shadow(4.0, 14.0, Color::BLACK.alpha(0.35))
        .child(el().size(40.0, 14.0).center().child(ic("grip", 14.0, c(p.text_3))))
        .child(rail_button(s, "draw-new-layer".into(), "plus", false, false, &Msg::new("drawingView.newDrawingLayer"), p).on_press(|s: &mut State| draw(s, Event::NewLayer)));
    for each in Tool::RAIL {
        let icon = match each {
            Tool::Select => match studio.select_shape() {
                SelectShape::Lasso => "lasso",
                SelectShape::Rectangle => "sel-rect",
                SelectShape::Ellipse => "sel-ellipse",
                SelectShape::Wand => "wand",
            },
            Tool::Shape => match studio.shape_kind() {
                ShapeKind::Line => "line",
                ShapeKind::Rectangle => "shape-rect",
                ShapeKind::Ellipse => "shape-ellipse",
            },
            other => other.icon(),
        };
        let button = rail_button(s, format!("draw-tool-{:?}", each).to_lowercase(), icon, tool == each, each.has_variants(), &each.title(), p)
            .on_press(move |s: &mut State| {
                s.draw_ui.variants = None;
                draw(s, Event::Tool(each));
            });
        let button = if each.has_variants() {
            button.on_secondary_press(move |s: &mut State, _at: rune::PointerPress, _tx: &mut Tx| s.draw_ui.variants = Some(each))
        } else {
            button
        };
        rail = rail.child(button);
    }
    let mut out = vec![rail];
    if let Some(open) = s.draw_ui.variants {
        // The variant list (`menu.draw-rail-variants`) beside the rail, at its button.
        let index = Tool::RAIL.iter().position(|t| *t == open).unwrap_or(0) as f32 + 1.0;
        let rows: Vec<(&str, Msg, bool, Event)> = match open {
            Tool::Select => [(SelectShape::Lasso, "lasso", "drawingView.lasso"), (SelectShape::Rectangle, "sel-rect", "drawingView.rectangle"), (SelectShape::Ellipse, "sel-ellipse", "drawingView.ellipse"), (SelectShape::Wand, "wand", "drawingView.wand")]
                .into_iter()
                .map(|(shape, icon, key)| (icon, Msg::new(key), studio.select_shape() == shape, Event::Select(shape)))
                .collect(),
            _ => [(ShapeKind::Line, "line", "drawingView.line"), (ShapeKind::Rectangle, "shape-rect", "drawingView.rectangle"), (ShapeKind::Ellipse, "shape-ellipse", "drawingView.ellipse")]
                .into_iter()
                .map(|(kind, icon, key)| (icon, Msg::new(key), studio.shape_kind() == kind, Event::Shape(kind)))
                .collect(),
        };
        let mut menu = col().key("draw-variants").absolute(at[0] + width + 8.0, at[1] + 20.0 + index * 46.0 - 6.0).w(176.0).padding(6.0).radius(12.0)
            .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35));
        for (i, (icon, words, on, event)) in rows.into_iter().enumerate() {
            menu = menu.child(
                row().key(format!("draw-variant-{i}")).h(30.0).px(8.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
                    .child(el().size(14.0, 14.0).center().child(if on { ic("check", 14.0, c(p.accent_text)) } else { el() }))
                    .child(ic(icon, 15.0, c(p.text_2)))
                    .child(text(msg(s, &words)).font(BODY).color(c(p.text_1)))
                    .on_press(move |s: &mut State| {
                        s.draw_ui.variants = None;
                        draw(s, event.clone());
                    }),
            );
        }
        out.push(menu);
    }
    out
}

// ---- Sliders and the quick bar ----

/// A scrub field (`.draw-slider`): a quiet well whose value fills from the left up to a line at the value. A press or a
/// drag sets it where the pointer is, the wheel steps it.
fn slider(s: &State, view: &SliderView, width: f32, key: &str, p: &Palette) -> El {
    let which = view.slider;
    let fill = (view.fraction.clamp(0.0, 1.0) as f32 * width).max(0.0);
    row().key(format!("{key}-{:?}", which).to_lowercase())
        .w(width)
        .h(28.0)
        .radius(8.0)
        .fill(c(p.surface_sunken))
        .clip_rounded(8.0)
        .instant_changes()
        .hover(c(p.surface_sunken))
        .child(el().absolute(0.0, 0.0).w(fill).h(28.0).fill(c(p.accent_soft)).border_sides([0.0, 2.0, 0.0, 0.0], c(p.accent)))
        .child(row().w_full().h_full().px(10.0).gap(8.0).items_center()
            .child(text(msg(s, &view.label)).font(SMALL).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(text(view.text.clone()).font(SMALL).color(c(p.text_1))))
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            if matches!(drag.phase, DragPhase::Up) && drag.cancelled() {
                return;
            }
            let fraction = f64::from(drag.x / drag.w.max(1.0));
            draw(s, Event::SliderAt(which, fraction));
        })
        .on_wheel(move |s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            let steps = if wheel.dy > 0.0 { 1.0 } else if wheel.dy < 0.0 { -1.0 } else { 0.0 };
            if steps != 0.0 {
                draw(s, Event::Step(which, steps));
            }
            true
        })
}

fn divider(p: &Palette) -> El {
    el().w(1.0).h(20.0).mx(2.0).fill(c(p.line_1))
}

fn soft_button(key: String, words: String, pressed: bool, p: &Palette) -> El {
    row().key(key).h(28.0).px(10.0).gap(6.0).items_center().radius(8.0)
        .fill(if pressed { c(p.accent_soft) } else { c(p.surface_sunken) })
        .hover(if pressed { c(p.accent_soft_hover) } else { c(p.surface_hover) })
        .child(text(words).font(LABEL).color(if pressed { c(p.accent_text_strong) } else { c(p.text_1) }))
}

/// The colour pair (`.draw-color-pair`): the main colour over the second; X swaps them.
fn color_pair(s: &State, colors: ([u8; 3], [u8; 3]), p: &Palette) -> El {
    el().key("draw-colors").size(34.0, 28.0)
        .child(el().absolute(12.0, 9.0).size(18.0, 18.0).radius(4.0).fill(rgb(colors.1)).border(1.0, c(p.line_2)).help(msg(s, &Msg::new("drawingView.secondColor"))))
        .child(el().absolute(2.0, 1.0).size(18.0, 18.0).radius(4.0).fill(rgb(colors.0)).border(2.0, c(p.surface)).help(msg(s, &Msg::new("drawingView.color"))))
        .on_press(|s: &mut State| draw(s, Event::SwapColors))
}

/// The quick bar (`quickBarMarkup`) in the stage header: the tool chip, its controls and the colours.
pub fn header(s: &State, p: &Palette) -> El {
    let bar: QuickBar = s.session.core().draw().studio().quick_bar();
    let mut line = row().key("draw-quickbar").w_full().h_full().px(12.0).gap(6.0).items_center().instant_changes()
        .child(row().key("draw-quick-tool").gap(6.0).pl(4.0).pr(8.0).items_center()
            .child(ic(bar.tool.icon(), 16.0, c(p.tint_draw_ink)))
            .child(text(msg(s, &bar.tool.name())).font(LABEL).color(c(p.text_1))))
        .child(divider(p));
    if let Some(preset) = &bar.preset {
        let open = bar.presets_open;
        line = line.child(soft_button("draw-quick-preset".into(), msg(s, preset), open, p).child(ic("chevron-down", 12.0, c(p.text_3))).on_press(move |s: &mut State| draw(s, Event::PresetsOpen(!open))));
    }
    for view in &bar.sliders {
        line = line.child(slider(s, view, 112.0, "draw-quick", p));
    }
    for (i, choice) in bar.choices.iter().enumerate() {
        let event = choice.event.clone();
        line = line.child(soft_button(format!("draw-quick-choice-{i}"), msg(s, &choice.label), choice.pressed, p).on_press(move |s: &mut State| draw(s, event.clone())));
    }
    if let Some(on) = bar.mirror {
        line = line.child(
            el().key("draw-quick-mirror").size(28.0, 28.0).radius(8.0).center()
                .fill(if on { c(p.accent_soft) } else { Color::TRANSPARENT })
                .hover(c(p.surface_hover))
                .help(msg(s, &Msg::new("drawingView.mirrorPaintingShiftM")))
                .child(ic("flip", 15.0, if on { c(p.accent_text_strong) } else { c(p.text_2) }))
                .on_press(move |s: &mut State| draw(s, Event::MirrorX(!on))),
        );
    }
    if let Some(colors) = bar.colors {
        line = line.child(divider(p)).child(color_pair(s, colors, p));
        for (i, swatch) in bar.swatches.iter().copied().enumerate() {
            line = line.child(el().key(format!("draw-quick-swatch-{i}")).size(18.0, 18.0).radius(4.0).fill(rgb(swatch)).border(1.0, c(p.line_2))
                .help(format!("#{:02X}{:02X}{:02X}", swatch[0], swatch[1], swatch[2]))
                .on_press(move |s: &mut State| draw(s, Event::Color(swatch))));
        }
    }
    line
}

/// The preset grid under the quick bar, when it is open (`.draw-quick-presets`).
pub fn presets_overlay(s: &State, p: &Palette) -> Option<El> {
    let studio = s.session.core().draw().studio();
    if !(studio.presets_open() && studio.tool() == Tool::Brush) {
        return None;
    }
    Some(col().key("draw-quick-presets").absolute(12.0, 4.0).w(332.0).padding(8.0).radius(12.0)
        .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35))
        .child(preset_grid(s, 4, p)))
}

fn preset_grid(s: &State, columns: usize, p: &Palette) -> El {
    let current = s.session.core().draw().studio().preset().map(|preset| preset.id);
    let mut grid = col().key("draw-presets").w_full().gap(4.0);
    for chunk in PRESETS.chunks(columns) {
        let mut line = row().w_full().gap(4.0);
        for preset in chunk {
            let id = preset.id;
            let on = current == Some(id);
            let name = msg(s, &Msg::owned(format!("drawingPresets.{id}")));
            line = line.child(
                col().key(format!("draw-preset-{id}")).grow(1.0).h(44.0).radius(8.0).center().gap(2.0)
                    .fill(if on { c(p.accent_soft) } else { c(p.surface_sunken) })
                    .hover(if on { c(p.accent_soft_hover) } else { c(p.surface_hover) })
                    .border(if on { 1.5 } else { 0.0 }, c(p.accent_line))
                    .help(preset.description.to_string())
                    .child(preset_stroke(preset.id, if on { c(p.accent_text_strong) } else { c(p.text_1) }))
                    .child(text(name).font(SMALL).color(if on { c(p.accent_text_strong) } else { c(p.text_1) }).truncate())
                    .on_press(move |s: &mut State| draw(s, Event::Preset(id))),
            );
        }
        for _ in chunk.len()..columns {
            line = line.child(el().grow(1.0));
        }
        grid = grid.child(line);
    }
    grid
}

/// A small mark of the preset's character: its relative width (the tile's thumbnail, until the engine paints them).
fn preset_stroke(id: &str, color: Color) -> El {
    let tip = trial_shell::core::drawing::brush::preset(id).map(|preset| (preset.tip)()).unwrap_or_default();
    let thick = (tip.size / 8.0).clamp(1.0, 6.0) as f32;
    el().w(40.0).h(thick).radius(thick / 2.0).fill(color.alpha(tip.opacity.clamp(0.25, 1.0) as f32))
}

// ---- Properties ----

fn section(key: &str, title: Option<String>, p: &Palette) -> El {
    let mut card = col().key(key.to_string()).w_full().gap(8.0).py(16.0).border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1));
    if let Some(title) = title {
        card = card.child(row().w_full().h(28.0).gap(8.0).items_center()
            .child(el().size(22.0, 22.0).radius(6.0).fill(c(p.tint_draw_soft)).center().child(el().size(7.0, 7.0).radius(3.5).fill(c(p.tint_draw_ink))))
            .child(text(title).font(TITLE).color(c(p.text_1))));
    }
    card
}

/// The tool's panel in Properties (`drawingInspector`): its heading, the hint, and the tool's sections.
pub fn properties(s: &State, p: &Palette) -> El {
    let studio = s.session.core().draw().studio();
    let tool = studio.tool();
    let mut panel = col().key("draw-panel").w_full().instant_changes()
        .child(row().key("draw-panel-head").w_full().h(36.0).gap(8.0).items_center()
            .child(el().size(26.0, 26.0).radius(7.0).fill(c(p.tint_draw_soft)).center().child(ic(tool.icon(), 15.0, c(p.tint_draw_ink))))
            .child(text(msg(s, &tool.name())).font(TITLE).color(c(p.text_1))))
        .child(text(msg(s, &Msg::new("drawingView.colorSizeAndOpacityAreInTheBar"))).font(SMALL).color(c(p.text_3)).wrap());
    match tool {
        Tool::Brush | Tool::Eraser => {
            if tool == Tool::Brush {
                panel = panel.child(section("draw-section-presets", Some(msg(s, &Msg::new("drawingView.preset"))), p).child(preset_grid(s, 3, p)));
            }
            let bar = studio.quick_bar();
            let mut sliders = section("draw-section-tip", Some(msg(s, &tool.name())), p);
            for key in [Key::Size, Key::Opacity, Key::Flow, Key::Hardness, Key::Stabilization, Key::Spacing] {
                let view = bar.sliders.iter().find(|v| v.slider == Slider::Tip(key)).cloned().unwrap_or_else(|| {
                    let range = key.range();
                    let value = studio.tip().get(key);
                    SliderView { slider: Slider::Tip(key), label: Msg::new(range.label), text: range.text(value), fraction: range.fraction(value) }
                });
                sliders = sliders.child(slider(s, &view, 284.0, "draw-panel", p));
            }
            panel = panel.child(sliders);
            // The pen pressure curve: today's three presets (the curve editor's handles are not built).
            let curve = studio.curve();
            let mut curves = row().w_full().gap(4.0);
            for (name, preset) in [("drawingPressureCurve.linear", LINEAR_CURVE), ("drawingPressureCurve.soft", SOFT_CURVE), ("drawingPressureCurve.firm", FIRM_CURVE)] {
                let on = curve == preset;
                curves = curves.child(soft_button(format!("draw-curve-{name}"), msg(s, &Msg::new(name)), on, p).grow(1.0).on_press(move |s: &mut State| draw(s, Event::Curve(preset))));
            }
            panel = panel.child(section("draw-section-pressure", Some(msg(s, &Msg::new("drawingView.penPressure"))), p).child(curves));
            let (_, mirror_y) = studio.mirror();
            panel = panel.child(section("draw-section-mirror", None, p).child(
                soft_button("draw-mirror-y".into(), msg(s, &Msg::new("drawingView.mirrorVertically")), mirror_y, p).on_press(move |s: &mut State| draw(s, Event::MirrorY(!mirror_y))),
            ));
            panel = panel.child(text(msg(s, &Msg::new("drawingView.brushGestureHints"))).font(SMALL).color(c(p.text_3)).wrap());
        }
        Tool::Fill => {
            let bar = studio.quick_bar();
            let mut card = section("draw-section-fill", Some(msg(s, &tool.name())), p);
            for view in &bar.sliders {
                card = card.child(slider(s, view, 284.0, "draw-panel", p));
            }
            let on = studio.sample_all();
            card = card.child(soft_button("draw-sample-all".into(), msg(s, &Msg::new("drawingView.sampleAllLayers")), on, p).on_press(move |s: &mut State| draw(s, Event::SampleAll(!on))));
            panel = panel.child(card);
        }
        Tool::Select | Tool::Shape => {
            let bar = studio.quick_bar();
            let mut choices = row().w_full().gap(4.0);
            for (i, choice) in bar.choices.iter().enumerate() {
                let event = choice.event.clone();
                choices = choices.child(soft_button(format!("draw-panel-choice-{i}"), msg(s, &choice.label), choice.pressed, p).on_press(move |s: &mut State| draw(s, event.clone())));
            }
            panel = panel.child(section("draw-section-choice", Some(msg(s, &tool.name())), p).child(choices));
        }
        Tool::Transform | Tool::Pan => {}
    }
    panel
}

/// The value readout over the canvas (`.draw-hud`), while it shows.
pub fn hud(s: &State, width: f32, p: &Palette) -> Option<El> {
    let (label, value) = s.session.core().draw().studio().hud(s.session.now())?;
    Some(row().key("draw-hud").absolute(width / 2.0 - 70.0, 16.0).w(140.0).h(30.0).radius(15.0).center().gap(6.0)
        .fill(c(p.surface_inverse).alpha(0.9))
        .child(text(msg(s, &label)).font(BODY).color(c(p.text_inverse_2)))
        .child(text(value).font(LABEL).color(c(p.text_inverse))))
}

// ---- The ink pass ----

/// One segment of ink as the shader reads it: from `a` to `b` in device pixels of the stage's viewport, their radii, the
/// edge's softness, whether the disc at `a` is the segment's own (a stroke's first point), and the premultiplied colour.
#[repr(C)]
#[derive(Clone, Copy)]
struct Segment {
    a: [f32; 2],
    b: [f32; 2],
    ra: f32,
    rb: f32,
    soft: f32,
    first: f32,
    color: [f32; 4],
}

const SHADER: &str = "
struct View { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> view: View;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) a: vec2<f32>,
    @location(2) b: vec2<f32>,
    @location(3) radii: vec2<f32>,
    @location(4) soft: f32,
    @location(5) first: f32,
    @location(6) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32, @location(0) a: vec2<f32>, @location(1) b: vec2<f32>, @location(2) ra: f32,
           @location(3) rb: f32, @location(4) soft: f32, @location(5) first: f32, @location(6) color: vec4<f32>) -> Out {
    var d = b - a;
    let len = length(d);
    if (len < 0.001) { d = vec2<f32>(1.0, 0.0); } else { d = d / len; }
    let n = vec2<f32>(-d.y, d.x);
    let r = max(ra, rb) + 1.5;
    let along = f32(index & 1u);
    let side = f32((index >> 1u) & 1u) * 2.0 - 1.0;
    let at = mix(a - d * r, b + d * r, along) + n * r * side;
    var out: Out;
    out.position = vec4<f32>(at.x / view.size.x * 2.0 - 1.0, 1.0 - at.y / view.size.y * 2.0, 0.0, 1.0);
    out.at = at;
    out.a = a;
    out.b = b;
    out.radii = vec2<f32>(ra, rb);
    out.soft = soft;
    out.first = first;
    out.color = color;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    let pa = in.at - in.a;
    let ba = in.b - in.a;
    let span = max(dot(ba, ba), 0.000001);
    let h = clamp(dot(pa, ba) / span, 0.0, 1.0);
    let r = mix(in.radii.x, in.radii.y, h);
    let d = length(pa - ba * h);
    // The disc at `a` belongs to the segment before: drawn once, a translucent stroke is not darker at its joints.
    if (in.first < 0.5 && length(pa) < in.radii.x) { discard; }
    let edge = max(r * in.soft, 0.75);
    let cover = clamp((r - d) / edge + 0.5, 0.0, 1.0);
    if (cover <= 0.0) { discard; }
    return in.color * cover;
}
";

const STRIDE: u64 = std::mem::size_of::<Segment>() as u64;

/// The ink of the strokes in progress, drawn in the stage's pass over the picture and under the handles.
pub struct Ink {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    instances: Option<(wgpu::Buffer, u64)>,
    count: u32,
    scratch: Vec<Segment>,
}

impl Ink {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Ink {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("styk.ink"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("styk.ink"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("styk.ink"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let attributes = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32, 3 => Float32, 4 => Float32, 5 => Float32, 6 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("styk.ink"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: STRIDE, step_mode: wgpu::VertexStepMode::Instance, attributes: &attributes })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.ink.view"), size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("styk.ink"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        Ink { format, pipeline, uniform, bind, instances: None, count: 0, scratch: Vec::new() }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// Uploads the ink of the strokes on show, placed with the stage's view now: `scale` is the window's density, `size`
    /// the stage's viewport in device pixels. Call before the pass.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, s: &State, scale: f32, size: [f32; 2]) {
        self.count = 0;
        let Some(ink) = s.session.core().draw().ink().filter(|ink| !ink.strokes.is_empty()) else { return };
        let Some(stage) = s.session.stage() else { return };
        let (Some(view), Some(canvas)) = (stage.view(), stage.canvas()) else { return };
        let m = view.matrix(canvas, None);
        let zoom = (m[0] * m[0] + m[1] * m[1]).sqrt() as f32 * scale;
        let place = |x: f64, y: f64| [((m[0] * x + m[2] * y + m[4]) as f32) * scale, ((m[1] * x + m[3] * y + m[5]) as f32) * scale];
        let tips = s.session.core().draw().studio();
        self.scratch.clear();
        for stroke in &ink.strokes {
            let tip = tips.tip_for(stroke.erase);
            let soft = (1.0 - tip.hardness as f32).clamp(0.0, 1.0);
            let (rgb, opacity) = if stroke.erase { ([255u8, 255, 255], 1.0) } else { (stroke.color, stroke.opacity) };
            for path in &stroke.paths {
                let mut last: Option<([f32; 2], f32)> = None;
                for point in path {
                    let at = place(point.x, point.y);
                    let radius = (point.radius as f32 * zoom).max(0.5);
                    let alpha = if stroke.erase { 1.0 } else { opacity.min(point.alpha.max(0.0)) };
                    let color = [f32::from(rgb[0]) / 255.0 * alpha, f32::from(rgb[1]) / 255.0 * alpha, f32::from(rgb[2]) / 255.0 * alpha, alpha];
                    let (a, ra, first) = match last {
                        Some((a, ra)) => (a, ra, 0.0),
                        None => (at, radius, 1.0),
                    };
                    self.scratch.push(Segment { a, b: at, ra, rb: radius, soft, first, color });
                    last = Some((at, radius));
                }
            }
        }
        if self.scratch.is_empty() {
            return;
        }
        let bytes = self.scratch.len() as u64 * STRIDE;
        if self.instances.as_ref().is_none_or(|(_, capacity)| *capacity < bytes) {
            let capacity = bytes.next_power_of_two().max(STRIDE * 1024);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("styk.ink.segments"), size: capacity, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.instances = Some((buffer, capacity));
        }
        // SAFETY: `Segment` is plain `repr(C)` f32 data with no padding.
        let raw = unsafe { std::slice::from_raw_parts(self.scratch.as_ptr().cast::<u8>(), bytes as usize) };
        if let Some((buffer, _)) = &self.instances {
            queue.write_buffer(buffer, 0, raw);
        }
        let view = [size[0], size[1], 0.0, 0.0];
        // SAFETY: four f32 values.
        queue.write_buffer(&self.uniform, 0, unsafe { std::slice::from_raw_parts(view.as_ptr().cast::<u8>(), 16) });
        self.count = self.scratch.len() as u32;
    }

    /// Draws the uploaded ink into the pass, whose viewport is the stage's.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        let (Some((buffer, _)), true) = (&self.instances, self.count > 0) else { return };
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}
