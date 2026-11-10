//! The new shell on egui.
//!
//! The whole interface is laid out and painted each frame from `trial_shell::View`; the stage is the core's own
//! picture, recorded into egui's render pass on egui's wgpu device (no copy, no second device).

// No console window beside the program. Headless runs still print when started from a terminal that redirects output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use eframe::egui_wgpu::{self, wgpu};
use std::sync::Arc;
use std::task::{Wake, Waker};
use trial_shell::look::{self, Palette, Rgba};
use trial_shell::{Gpu, Keys, Launch, MouseButton, Phase, Place, Session, Surface, View};

fn main() -> eframe::Result {
    let launch = Launch::from_args();
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1440.0, 900.0]).with_min_inner_size([960.0, 600.0]).with_title("StykAnimate · egui trial");
    if launch.background {
        viewport = viewport.with_position([-16000.0, -16000.0]).with_taskbar(false).with_active(false);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        "StykAnimate egui trial",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            fonts(&cc.egui_ctx);
            let format = cc.wgpu_render_state.as_ref().map(|state| state.target_format).ok_or("the trial needs the wgpu renderer")?;
            let session = Session::start(&launch)?;
            let waker = Waker::from(Arc::new(Repaint(cc.egui_ctx.clone())));
            Ok(Box::new(App { session, waker, format, tool: 1, workspace: 0, panel: 0, scroll: [0.0, 0.0], drag: None, scrubbing: false, space: false, screenshot: launch.screenshot.clone(), asked: false, done: Arc::default() }))
        }),
    )
}

/// A worker's wake: one more frame.
struct Repaint(egui::Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
}

fn fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("inter".into(), Arc::new(egui::FontData::from_static(look::fonts::INTER)));
    fonts.font_data.insert("inter-tight".into(), Arc::new(egui::FontData::from_static(look::fonts::INTER_TIGHT)));
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "inter".into());
    fonts.families.insert(egui::FontFamily::Name("tight".into()), vec!["inter-tight".into(), "inter".into()]);
    ctx.set_fonts(fonts);
}

fn color(c: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r, c.g, c.b, (c.a * 255.0).round() as u8)
}

fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

fn tight(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("tight".into()))
}

/// An icon of the design system, drawn in `tint`.
fn icon(ui: &egui::Ui, name: &str, centre: Pos2, size: f32, tint: Color32) {
    let Some(white) = trial_shell::icon_white(name) else { return };
    let rect = Rect::from_center_size(centre, vec2(size, size));
    egui::Image::from_bytes(format!("bytes://styk-{name}.svg"), white.into_bytes()).tint(tint).fit_to_exact_size(rect.size()).paint_at(ui, rect);
}

struct App {
    session: Session,
    waker: Waker,
    format: wgpu::TextureFormat,
    tool: usize,
    workspace: usize,
    panel: usize,
    /// The timeline's scroll, in pixels.
    scroll: [f32; 2],
    /// The button held since a press on the stage.
    drag: Option<MouseButton>,
    scrubbing: bool,
    space: bool,
    /// Where `--screenshot` writes the window, and whether the picture was asked for.
    screenshot: Option<std::path::PathBuf>,
    asked: bool,
    done: Arc<std::sync::atomic::AtomicBool>,
}

/// The stage's picture inside egui's pass.
struct StagePaint {
    surface: Arc<Surface>,
    format: wgpu::TextureFormat,
    rect: Rect,
}

impl egui_wgpu::CallbackTrait for StagePaint {
    fn prepare(&self, device: &wgpu::Device, queue: &wgpu::Queue, screen: &egui_wgpu::ScreenDescriptor, _encoder: &mut wgpu::CommandEncoder, _resources: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        let place = Place { origin: [f64::from(self.rect.min.x), f64::from(self.rect.min.y)], size: [f64::from(self.rect.width()), f64::from(self.rect.height())], dpr: f64::from(screen.pixels_per_point) };
        self.surface.prepare(place, Gpu { id: 1, device, queue, format: self.format });
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _resources: &egui_wgpu::CallbackResources) {
        // egui set the viewport and the scissor to the callback's rectangle: the picture fills it.
        self.surface.present(pass);
    }
}

/// A panel's background.
fn panel(ui: &egui::Ui, rect: Rect, p: &Palette) {
    ui.painter().rect_filled(rect, look::RADIUS, color(p.surface));
    ui.painter().rect_stroke(rect, look::RADIUS, Stroke::new(1.0, color(p.line_1)), StrokeKind::Inside);
}

/// A button that is an icon: hover and press backgrounds, `on` for the chosen one.
fn icon_button(ui: &mut egui::Ui, id: &str, rect: Rect, name: &str, on: bool, p: &Palette) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let fill = if on { color(p.accent) } else if response.is_pointer_button_down_on() { color(p.surface_pressed) } else if response.hovered() { color(p.surface_hover) } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, look::CONTROL_RADIUS, fill);
    icon(ui, name, rect.center(), 18.0, if on { color(p.text_on_accent) } else if response.hovered() { color(p.text_1) } else { color(p.text_2) });
    response.clicked()
}

/// A row of choices where one is on.
fn segmented(ui: &mut egui::Ui, id: &str, rect: Rect, labels: &[&str], chosen: &mut usize, p: &Palette, dots: Option<[Rgba; 3]>) {
    ui.painter().rect_filled(rect, rect.height() / 2.0, color(p.control_soft));
    let width = rect.width() / labels.len() as f32;
    for (index, label) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.min.x + width * index as f32, rect.min.y), vec2(width, rect.height())).shrink(3.0);
        let response = ui.interact(cell, ui.scope_id().with((id, index)), Sense::click());
        if response.clicked() {
            *chosen = index;
        }
        let on = *chosen == index;
        if on {
            ui.painter().rect_filled(cell, cell.height() / 2.0, color(p.control_mode_thumb));
        } else if response.hovered() {
            ui.painter().rect_filled(cell, cell.height() / 2.0, color(p.control_soft_hover));
        }
        let ink = if on { color(p.on_control_mode_thumb) } else { color(p.text_2) };
        let mut centre = cell.center();
        if let Some(dots) = dots {
            ui.painter().circle_filled(pos2(cell.min.x + 14.0, centre.y), 3.5, color(dots[index]));
            centre.x += 7.0;
        }
        ui.painter().text(centre, Align2::CENTER_CENTER, label, tight(13.0), ink);
    }
}

impl App {
    fn band(&mut self, ui: &mut egui::Ui, rect: Rect, view: &View, p: &Palette) {
        let y = rect.center().y;
        let mut x = rect.min.x + 14.0;
        ui.painter().circle_filled(pos2(x + 10.0, y), 11.0, color(p.accent));
        ui.painter().text(pos2(x + 10.0, y), Align2::CENTER_CENTER, "S", tight(13.0), color(p.text_on_accent));
        x += 34.0;
        icon_button(ui, "home", Rect::from_center_size(pos2(x + 16.0, y), vec2(32.0, 32.0)), "home", false, p);
        x += 44.0;
        // The project's tab.
        let name = if view.project.is_empty() { "Opening…" } else { view.project.as_str() };
        let galley = ui.painter().layout_no_wrap(name.to_string(), tight(13.0), color(p.text_1));
        let tab = Rect::from_min_size(pos2(x, y - 16.0), vec2((galley.size().x + 64.0).min(280.0), 32.0));
        ui.painter().rect_filled(tab, look::CONTROL_RADIUS, color(p.surface_raised));
        ui.painter().rect_stroke(tab, look::CONTROL_RADIUS, Stroke::new(1.0, color(p.line_1)), StrokeKind::Inside);
        ui.painter().circle_filled(pos2(tab.min.x + 14.0, y), 4.0, if view.dirty { color(p.warning_dot) } else { color(p.mode_animate) });
        ui.painter().with_clip_rect(tab.shrink2(vec2(26.0, 0.0))).galley(pos2(tab.min.x + 26.0, y - galley.size().y / 2.0), galley, color(p.text_1));
        icon(ui, "close", pos2(tab.max.x - 16.0, y), 14.0, color(p.text_3));
        icon_button(ui, "new", Rect::from_center_size(pos2(tab.max.x + 24.0, y), vec2(32.0, 32.0)), "plus", false, p);

        // Right to left: Export, save, redo, undo, the workspaces.
        let export = Rect::from_min_size(pos2(rect.max.x - 14.0 - 104.0, y - 17.0), vec2(104.0, 34.0));
        let response = ui.interact(export, ui.scope_id().with("export"), Sense::click());
        ui.painter().rect_filled(export, 17.0, if response.hovered() { color(p.primary_hover) } else { color(p.primary) });
        icon(ui, "export", pos2(export.min.x + 26.0, y), 16.0, color(p.on_primary));
        ui.painter().text(pos2(export.min.x + 62.0, y), Align2::CENTER_CENTER, "Export", tight(13.5), color(p.on_primary));
        let mut right = export.min.x - 12.0;
        for (id, name) in [("save", "save"), ("redo", "redo"), ("undo", "undo")] {
            right -= 34.0;
            icon_button(ui, id, Rect::from_min_size(pos2(right, y - 16.0), vec2(32.0, 32.0)), name, false, p);
        }
        let switch = Rect::from_min_size(pos2(right - 16.0 - 270.0, y - 17.0), vec2(270.0, 34.0));
        segmented(ui, "workspace", switch, &look::WORKSPACES, &mut self.workspace, p, Some([p.mode_animate, p.mode_draw, p.mode_build]));
    }

    fn stage(&mut self, ui: &mut egui::Ui, rect: Rect, view: &View, p: &Palette) {
        ui.painter().rect_filled(rect, look::RADIUS, color(p.surface_stage));
        let clip = ui.painter().with_clip_rect(rect);
        let response = ui.interact(rect, ui.scope_id().with("stage"), Sense::click_and_drag());
        if let Some(surface) = self.session.stage() {
            // The artboard's backing, where the core says the canvas lies; then the picture over it.
            if let Some([x, y, w, h]) = surface.artboard() {
                let board = Rect::from_min_size(pos2(rect.min.x + x as f32, rect.min.y + y as f32), vec2(w as f32, h as f32));
                clip.rect_filled(board.expand(1.0).translate(vec2(0.0, 6.0)), 2.0, Color32::from_black_alpha(70));
                clip.rect_filled(board, 0.0, Color32::WHITE);
            }
            clip.add(egui_wgpu::Callback::new_paint_callback(rect, StagePaint { surface, format: self.format, rect }));
        } else {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Opening the project…", body(13.0), color(p.text_3));
        }
        self.stage_input(ui, rect, &response);

        // The scene chip, top left.
        let chip = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(150.0, 30.0));
        ui.painter().rect_filled(chip, 15.0, color(p.surface_raised));
        icon(ui, "layers", pos2(chip.min.x + 18.0, chip.center().y), 15.0, color(p.text_2));
        let size = if view.canvas[0] > 0 { format!("{} × {}", view.canvas[0], view.canvas[1]) } else { "—".into() };
        ui.painter().text(pos2(chip.min.x + 34.0, chip.center().y), Align2::LEFT_CENTER, format!("Scene  {size}"), body(12.0), color(p.text_2));

        // The floating tool rail, left.
        let rail = Rect::from_min_size(pos2(rect.min.x + 12.0, rect.center().y - (look::TOOL + 6.0) * 2.0), vec2(look::TOOL + 12.0, (look::TOOL + 6.0) * 4.0 + 6.0));
        ui.painter().rect_filled(rail.translate(vec2(0.0, 4.0)), 18.0, Color32::from_black_alpha(60));
        ui.painter().rect_filled(rail, 18.0, color(p.surface_raised));
        ui.painter().rect_stroke(rail, 18.0, Stroke::new(1.0, color(p.line_1)), StrokeKind::Inside);
        for (index, (name, _label)) in look::TOOLS.iter().enumerate() {
            let cell = Rect::from_min_size(pos2(rail.min.x + 6.0, rail.min.y + 6.0 + (look::TOOL + 6.0) * index as f32), vec2(look::TOOL, look::TOOL));
            if icon_button(ui, &format!("tool{index}"), cell, name, self.tool == index, p) {
                self.tool = index;
            }
        }

        // The view pill, bottom centre: zoom out, the zoom, zoom in, fit.
        let pill = Rect::from_center_size(pos2(rect.center().x, rect.max.y - 30.0), vec2(196.0, 36.0));
        ui.painter().rect_filled(pill.translate(vec2(0.0, 4.0)), 18.0, Color32::from_black_alpha(60));
        ui.painter().rect_filled(pill, 18.0, color(p.surface_raised));
        ui.painter().rect_stroke(pill, 18.0, Stroke::new(1.0, color(p.line_1)), StrokeKind::Inside);
        let centre = [f64::from(rect.width()) / 2.0, f64::from(rect.height()) / 2.0];
        let cell = |index: f32| Rect::from_center_size(pos2(pill.min.x + 24.0 + index, pill.center().y), vec2(30.0, 30.0));
        if icon_button(ui, "zoom-out", cell(0.0), "chevron-down", false, p) {
            self.session.zoom(1.0 / 1.25, centre);
        }
        ui.painter().text(pos2(pill.min.x + 80.0, pill.center().y), Align2::CENTER_CENTER, view.zoom.map(|zoom| format!("{zoom:.0}%")).unwrap_or_else(|| "—".into()), tight(13.0), color(p.text_1));
        if icon_button(ui, "zoom-in", cell(112.0), "chevron-up", false, p) {
            self.session.zoom(1.25, centre);
        }
        if icon_button(ui, "fit", cell(148.0), "maximize", false, p) {
            self.session.fit();
        }
    }

    fn stage_input(&mut self, ui: &egui::Ui, rect: Rect, response: &egui::Response) {
        let over = response.hovered() || self.drag.is_some();
        let local = |pos: Pos2| [f64::from(pos.x - rect.min.x), f64::from(pos.y - rect.min.y)];
        let events = ui.input(|input| input.events.clone());
        let keys = ui.input(|input| Keys { shift: input.modifiers.shift, ctrl: input.modifiers.command, alt: input.modifiers.alt });
        for event in events {
            match event {
                egui::Event::PointerButton { pos, button, pressed, .. } => {
                    let button = match button {
                        egui::PointerButton::Primary => MouseButton::Left,
                        egui::PointerButton::Middle => MouseButton::Middle,
                        egui::PointerButton::Secondary => MouseButton::Right,
                        _ => continue,
                    };
                    if pressed && self.drag.is_none() && rect.contains(pos) && response.contains_pointer() {
                        self.drag = Some(button);
                        self.session.pointer(Phase::Down, button, local(pos), keys);
                    } else if !pressed && self.drag == Some(button) {
                        self.drag = None;
                        self.session.pointer(Phase::Up, button, local(pos), keys);
                    }
                }
                egui::Event::PointerMoved(pos) => {
                    if let Some(button) = self.drag {
                        self.session.pointer(Phase::Move, button, local(pos), keys);
                    }
                }
                egui::Event::MouseWheel { unit, delta, .. } if over && self.drag.is_none() => {
                    if let Some(pos) = ui.input(|input| input.pointer.hover_pos()).filter(|pos| rect.contains(*pos)) {
                        let amount = [f64::from(delta.x), f64::from(delta.y)];
                        match unit {
                            egui::MouseWheelUnit::Point => self.session.wheel(None, Some(amount), local(pos), keys),
                            _ => self.session.wheel(Some(amount), None, local(pos), keys),
                        }
                    }
                }
                egui::Event::Key { key: egui::Key::Space, pressed, repeat: false, .. } if over || self.space => {
                    if pressed != self.space {
                        self.space = pressed;
                        self.session.space(pressed);
                    }
                }
                egui::Event::WindowFocused(false) => {
                    self.drag = None;
                    self.space = false;
                    self.session.blur();
                }
                _ => {}
            }
        }
    }

    fn properties(&mut self, ui: &mut egui::Ui, rect: Rect, view: &View, p: &Palette) {
        panel(ui, rect, p);
        let tabs = Rect::from_min_size(rect.min + vec2(12.0, 12.0), vec2(rect.width() - 24.0, 34.0));
        segmented(ui, "panel", tabs, &look::PANELS, &mut self.panel, p, None);
        let inner = Rect::from_min_max(pos2(rect.min.x, tabs.max.y + 8.0), rect.max).shrink2(vec2(12.0, 4.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        child.set_clip_rect(inner);
        if self.panel != 0 {
            child.painter().text(inner.center(), Align2::CENTER_CENTER, format!("{} comes with the build-out", look::PANELS[self.panel]), body(12.5), color(p.text_3));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
            let width = ui.available_width();
            let (head, _) = ui.allocate_exact_size(vec2(width, 44.0), Sense::hover());
            icon(ui, "joints", pos2(head.min.x + 12.0, head.center().y), 16.0, color(p.text_2));
            let name = if view.properties.name.is_empty() { "Nothing selected" } else { view.properties.name.as_str() };
            ui.painter().text(pos2(head.min.x + 30.0, head.center().y - 1.0), Align2::LEFT_CENTER, name, tight(16.0), color(p.text_1));
            ui.painter().text(pos2(head.max.x, head.center().y), Align2::RIGHT_CENTER, &view.properties.kind, body(11.5), color(p.text_3));
            for section in &view.properties.sections {
                let rows = section.fields.len().div_ceil(2);
                let height = 40.0 + rows as f32 * 50.0;
                let (card, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                ui.painter().rect_filled(card, 12.0, color(p.surface_raised));
                ui.painter().text(card.min + vec2(14.0, 20.0), Align2::LEFT_CENTER, &section.title, tight(13.0), color(p.text_1));
                let half = (card.width() - 28.0 - 8.0) / 2.0;
                for (index, field) in section.fields.iter().enumerate() {
                    let cell = Rect::from_min_size(pos2(card.min.x + 14.0 + (half + 8.0) * (index % 2) as f32, card.min.y + 38.0 + 50.0 * (index / 2) as f32), vec2(half, 42.0));
                    let response = ui.interact(cell, ui.scope_id().with((&section.title, index)), Sense::click());
                    ui.painter().rect_filled(cell, look::CONTROL_RADIUS, if response.hovered() { color(p.surface_hover) } else { color(p.surface_well) });
                    ui.painter().with_clip_rect(cell).text(cell.min + vec2(10.0, 12.0), Align2::LEFT_CENTER, &field.label, body(10.5), color(p.text_3));
                    let mut x = cell.min.x + 10.0;
                    if let Some([r, g, b]) = field.swatch {
                        ui.painter().rect_filled(Rect::from_min_size(pos2(x, cell.min.y + 21.0), vec2(14.0, 14.0)), 4.0, Color32::from_rgb(r, g, b));
                        x += 20.0;
                    }
                    ui.painter().with_clip_rect(cell).text(pos2(x, cell.min.y + 28.0), Align2::LEFT_CENTER, &field.value, tight(13.0), color(p.text_1));
                }
                ui.add_space(8.0);
            }
            if view.properties.sections.is_empty() {
                let (empty, _) = ui.allocate_exact_size(vec2(width, 120.0), Sense::hover());
                ui.painter().text(empty.center(), Align2::CENTER_CENTER, "Select something on the stage", body(12.5), color(p.text_3));
            }
        });
    }

    fn timeline(&mut self, ui: &mut egui::Ui, rect: Rect, view: &View, p: &Palette) {
        panel(ui, rect, p);
        let t = &view.timeline;
        // The transport.
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), look::TRANSPORT));
        let y = bar.center().y;
        let mut x = bar.min.x + 12.0;
        if icon_button(ui, "previous", Rect::from_min_size(pos2(x, y - 16.0), vec2(32.0, 32.0)), "previous", false, p) {
            self.session.step(false);
        }
        x += 36.0;
        let play = Rect::from_min_size(pos2(x, y - 17.0), vec2(34.0, 34.0));
        let response = ui.interact(play, ui.scope_id().with("play"), Sense::click());
        ui.painter().circle_filled(play.center(), 17.0, if response.hovered() { color(p.surface_selected_hover) } else { color(p.surface_selected) });
        icon(ui, if t.playing { "pause" } else { "play" }, play.center(), 16.0, color(p.text_1));
        if response.clicked() {
            self.session.toggle_play();
        }
        x += 40.0;
        if icon_button(ui, "next", Rect::from_min_size(pos2(x, y - 16.0), vec2(32.0, 32.0)), "next", false, p) {
            self.session.step(true);
        }
        x += 46.0;
        ui.painter().text(pos2(x, y), Align2::LEFT_CENTER, t.timecode(), tight(15.0), color(p.text_1));
        ui.painter().text(pos2(x + 84.0, y), Align2::LEFT_CENTER, format!("{:.0} fps", t.fps), body(12.0), color(p.text_3));
        ui.painter().text(pos2(bar.max.x - 16.0, y), Align2::RIGHT_CENTER, format!("Frame {} of {}", t.tick.floor() as i64 + 1, t.total.max(1)), body(12.0), color(p.text_2));
        ui.painter().hline(rect.x_range(), bar.max.y, Stroke::new(1.0, color(p.line_1)));

        // The layer names, the ruler and the frames.
        let names = Rect::from_min_max(pos2(rect.min.x, bar.max.y), pos2(rect.min.x + look::NAMES, rect.max.y));
        let ruler = Rect::from_min_max(pos2(names.max.x, bar.max.y), pos2(rect.max.x, bar.max.y + look::RULER));
        let grid = Rect::from_min_max(pos2(names.max.x, ruler.max.y), rect.max);
        self.session.timeline_size(f64::from(grid.width() + look::NAMES), f64::from(grid.height() + look::RULER));
        let content = [t.total.max(1) as f32 * look::FRAME + 80.0, t.layers.len() as f32 * look::ROW];
        let area = ui.interact(Rect::from_min_max(names.min, rect.max), ui.scope_id().with("timeline"), Sense::click_and_drag());
        if area.hovered() {
            let wheel = ui.input(|input| input.smooth_scroll_delta);
            let shift = ui.input(|input| input.modifiers.shift);
            if shift { self.scroll[0] -= wheel.y + wheel.x } else { self.scroll[0] -= wheel.x; self.scroll[1] -= wheel.y }
        }
        self.scroll[0] = self.scroll[0].clamp(0.0, (content[0] - grid.width()).max(0.0));
        self.scroll[1] = self.scroll[1].clamp(0.0, (content[1] - grid.height()).max(0.0));
        let frame_x = |tick: f32| grid.min.x + tick * look::FRAME - self.scroll[0];

        // Scrubbing: a press on the ruler or the frames moves the playhead, and it follows the drag.
        if let Some(pos) = area.interact_pointer_pos() {
            if area.drag_started() || area.clicked() {
                self.scrubbing = pos.x >= grid.min.x;
            }
            if self.scrubbing {
                let tick = ((pos.x - grid.min.x + self.scroll[0]) / look::FRAME).floor().clamp(0.0, t.total.saturating_sub(1) as f32);
                if (tick as f64 - t.tick.floor()).abs() > 0.5 {
                    self.session.seek(f64::from(tick));
                }
            }
        }
        if area.drag_stopped() {
            self.scrubbing = false;
        }

        let painter = ui.painter().with_clip_rect(Rect::from_min_max(names.min, rect.max).shrink(1.0));
        let frames = painter.with_clip_rect(Rect::from_min_max(ruler.min, rect.max).shrink(1.0));
        let first = (self.scroll[0] / look::FRAME).floor() as u32;
        let last = first + (grid.width() / look::FRAME).ceil() as u32 + 1;
        for tick in first..=last.min(t.total) {
            let x = frame_x(tick as f32);
            if (tick + 1) % 5 == 0 || tick == 0 {
                frames.text(pos2(x + look::FRAME / 2.0, ruler.center().y), Align2::CENTER_CENTER, tick + 1, body(10.5), color(p.text_3));
                frames.vline(x + look::FRAME, grid.y_range(), Stroke::new(1.0, color(p.sheet_cell_divider)));
            }
        }
        frames.hline(ruler.x_range(), ruler.max.y, Stroke::new(1.0, color(p.line_1)));
        let top = (self.scroll[1] / look::ROW).floor() as usize;
        for (index, layer) in t.layers.iter().enumerate().skip(top) {
            let y = grid.min.y + index as f32 * look::ROW - self.scroll[1];
            if y > rect.max.y {
                break;
            }
            let row = Rect::from_min_size(pos2(rect.min.x, y), vec2(rect.width(), look::ROW));
            let lanes = painter.with_clip_rect(Rect::from_min_max(pos2(rect.min.x, grid.min.y), rect.max).shrink(1.0));
            if layer.active {
                lanes.rect_filled(row, 0.0, color(p.surface_selected));
            } else if index % 2 == 1 {
                lanes.rect_filled(row, 0.0, color(p.sheet_row_alt));
            }
            let ink = if layer.hidden { color(p.text_disabled) } else if layer.active { color(p.text_1) } else { color(p.text_2) };
            let left = row.min.x + 14.0 + layer.depth as f32 * 14.0;
            lanes.circle_filled(pos2(left + 4.0, row.center().y), 3.5, if layer.active { color(p.accent) } else { color(p.neutral_dot) });
            lanes.with_clip_rect(Rect::from_min_max(row.min, pos2(names.max.x - 54.0, row.max.y))).text(pos2(left + 16.0, row.center().y), Align2::LEFT_CENTER, &layer.name, body(12.5), ink);
            icon(ui, if layer.hidden { "eye-off" } else { "eye" }, pos2(names.max.x - 40.0, row.center().y), 14.0, color(p.text_3));
            if layer.locked {
                icon(ui, "lock", pos2(names.max.x - 18.0, row.center().y), 14.0, color(p.text_3));
            }
            let cells = frames.with_clip_rect(Rect::from_min_max(grid.min, rect.max).shrink(1.0));
            for (start, end, empty) in &layer.spans {
                if *end < first || *start > last {
                    continue;
                }
                let span = Rect::from_min_max(pos2(frame_x(*start as f32) + 1.0, y + 5.0), pos2(frame_x(*end as f32) - 1.0, y + look::ROW - 5.0));
                cells.rect_filled(span, 5.0, if *empty { color(p.sheet_cell_blank) } else { color(p.sheet_span) });
                if !*empty {
                    cells.circle_filled(pos2(span.min.x + 6.0, span.center().y), 2.5, color(p.sheet_playhead));
                }
            }
        }
        painter.vline(names.max.x, names.y_range(), Stroke::new(1.0, color(p.line_1)));
        painter.text(pos2(names.min.x + 14.0, ruler.center().y), Align2::LEFT_CENTER, format!("Layers · {}", t.layers.len()), body(11.5), color(p.text_3));

        // The playhead.
        let x = frame_x(t.tick.floor() as f32) + look::FRAME / 2.0;
        let tab = Rect::from_center_size(pos2(x, ruler.center().y), vec2(30.0, 18.0));
        frames.vline(x, ruler.center().y..=rect.max.y, Stroke::new(1.5, color(p.sheet_playhead)));
        frames.rect_filled(tab, 6.0, color(p.sheet_playhead_tab));
        frames.text(tab.center(), Align2::CENTER_CENTER, t.tick.floor() as i64 + 1, tight(11.0), color(p.sheet_playhead_ink));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let woken = self.session.woken(&self.waker);
        self.session.frame();
        let view = self.session.view();
        let p = look::palette();
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, color(p.surface_field));

        let gap = look::GAP;
        let band = Rect::from_min_size(full.min, vec2(full.width(), look::BAND));
        let body_rect = Rect::from_min_max(pos2(full.min.x + gap, band.max.y), full.max - vec2(gap, gap));
        let timeline = Rect::from_min_max(pos2(body_rect.min.x, body_rect.max.y - look::TIMELINE), body_rect.max);
        let properties = Rect::from_min_max(pos2(body_rect.max.x - look::PROPERTIES, body_rect.min.y), pos2(body_rect.max.x, timeline.min.y - gap));
        let stage = Rect::from_min_max(body_rect.min, pos2(properties.min.x - gap, timeline.min.y - gap));

        self.band(ui, band, &view, p);
        self.stage(ui, stage, &view, p);
        self.properties(ui, properties, &view, p);
        self.timeline(ui, timeline, &view, p);

        if let Some(notice) = &view.notice {
            let toast = Rect::from_center_size(pos2(stage.center().x, stage.min.y + 34.0), vec2(420.0, 34.0));
            ui.painter().rect_filled(toast, 17.0, color(p.surface_inverse));
            ui.painter().with_clip_rect(toast.shrink2(vec2(14.0, 0.0))).text(toast.center(), Align2::CENTER_CENTER, notice, body(12.5), color(p.text_inverse));
        }
        if let Some(path) = self.screenshot.clone() {
            if self.session.settled() && !self.asked {
                self.asked = true;
                let done = self.done.clone();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image: Arc<egui::ColorImage>| {
                    let rgba: Vec<u8> = image.pixels.iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
                    match trial_shell::save_png(&path, image.size[0] as u32, image.size[1] as u32, &rgba) {
                        Ok(()) => println!("wrote {}", path.display()),
                        Err(error) => eprintln!("{error}"),
                    }
                    done.store(true, std::sync::atomic::Ordering::Release);
                })));
            }
            if self.done.load(std::sync::atomic::Ordering::Acquire) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ui.ctx().request_repaint();
        }
        if woken || self.session.animating() || self.drag.is_some() {
            ui.ctx().request_repaint();
        }
    }
}
