//! The new shell on Slint.
//!
//! The interface is `ui/shell.slint`: markup, compiled at build time. This file fills its properties from
//! `trial_shell::View` and answers its callbacks. The stage is a texture on Slint's own wgpu device: before each
//! frame Slint draws, the core records its picture into it.

// No console window beside the program. Headless runs still print when started from a terminal that redirects output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use slint::wgpu_30::wgpu;
use slint::{ComponentHandle, GraphicsAPI, Image, ModelRc, RenderingState, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::task::Waker;
use trial_shell::look::{self, Rgba};
use trial_shell::{Gpu, Keys, Launch, MouseButton, Phase, Place, Session, View};

slint::include_modules!();

/// The stage's texture and the device it lives on.
#[derive(Default)]
struct Target {
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    texture: Option<wgpu::Texture>,
    size: [u32; 2],
}

fn color(c: Rgba) -> slint::Color {
    slint::Color::from_argb_u8((c.a * 255.0).round() as u8, c.r, c.g, c.b)
}

fn icon(name: &str) -> Image {
    trial_shell::icon_white(name).and_then(|svg| Image::load_from_svg_data(svg.as_bytes()).ok()).unwrap_or_default()
}

fn dress(app: &Shell) {
    let p = look::palette();
    let l = app.global::<Look>();
    l.set_field(color(p.surface_field));
    l.set_surface(color(p.surface));
    l.set_raised(color(p.surface_raised));
    l.set_well(color(p.surface_well));
    l.set_hover(color(p.surface_hover));
    l.set_selected(color(p.surface_selected));
    l.set_selected_hover(color(p.surface_selected_hover));
    l.set_stage(color(p.surface_stage));
    l.set_inverse(color(p.surface_inverse));
    l.set_text_1(color(p.text_1));
    l.set_text_2(color(p.text_2));
    l.set_text_3(color(p.text_3));
    l.set_text_disabled(color(p.text_disabled));
    l.set_text_inverse(color(p.text_inverse));
    l.set_line(color(p.line_1));
    l.set_accent(color(p.accent));
    l.set_accent_strong(color(p.accent_strong));
    l.set_on_accent(color(p.text_on_accent));
    l.set_primary(color(p.primary));
    l.set_primary_hover(color(p.primary_hover));
    l.set_on_primary(color(p.on_primary));
    l.set_control_soft(color(p.control_soft));
    l.set_thumb(color(p.control_mode_thumb));
    l.set_on_thumb(color(p.on_control_mode_thumb));
    l.set_dot_animate(color(p.mode_animate));
    l.set_dot_draw(color(p.mode_draw));
    l.set_dot_build(color(p.mode_build));
    l.set_dot_neutral(color(p.neutral_dot));
    l.set_dot_warning(color(p.warning_dot));
    l.set_row_alt(color(p.sheet_row_alt));
    l.set_span(color(p.sheet_span));
    l.set_span_blank(color(p.sheet_cell_blank));
    l.set_playhead(color(p.sheet_playhead));
    l.set_playhead_tab(color(p.sheet_playhead_tab));
    l.set_playhead_ink(color(p.sheet_playhead_ink));
    l.set_divider(color(p.sheet_cell_divider));
    let i = app.global::<Icons>();
    i.set_home(icon("home"));
    i.set_plus(icon("plus"));
    i.set_close(icon("close"));
    i.set_undo(icon("undo"));
    i.set_redo(icon("redo"));
    i.set_save(icon("save"));
    i.set_export(icon("export"));
    i.set_layers(icon("layers"));
    i.set_cursor(icon("cursor"));
    i.set_nodes(icon("nodes"));
    i.set_hand(icon("hand"));
    i.set_zoom_out(icon("chevron-down"));
    i.set_zoom_in(icon("chevron-up"));
    i.set_fit(icon("maximize"));
    i.set_joints(icon("joints"));
    i.set_previous(icon("previous"));
    i.set_next(icon("next"));
    i.set_play(icon("play"));
    i.set_pause(icon("pause"));
    i.set_eye(icon("eye"));
    i.set_eye_off(icon("eye-off"));
}

/// Brings the window's properties in line with what the application shows.
fn show(app: &Shell, view: &View, before: &View) {
    if view.project != before.project || view.dirty != before.dirty {
        app.set_project(if view.project.is_empty() { "Opening…".into() } else { SharedString::from(&view.project) });
        app.set_dirty(view.dirty);
    }
    if view.canvas != before.canvas {
        app.set_scene(if view.canvas[0] > 0 { format!("Scene  {} × {}", view.canvas[0], view.canvas[1]).into() } else { "Scene".into() });
    }
    if view.zoom != before.zoom {
        app.set_zoom(view.zoom.map(|zoom| format!("{zoom:.0}%")).unwrap_or_else(|| "—".to_string()).into());
    }
    if view.artboard != before.artboard {
        app.set_has_artboard(view.artboard.is_some());
        if let Some([x, y, w, h]) = view.artboard {
            app.set_board_x(x);
            app.set_board_y(y);
            app.set_board_w(w);
            app.set_board_h(h);
        }
    }
    if view.properties != before.properties {
        app.set_target_name(if view.properties.name.is_empty() { "Nothing selected".into() } else { SharedString::from(&view.properties.name) });
        app.set_target_kind(SharedString::from(&view.properties.kind));
        let sections: Vec<Section> = view
            .properties
            .sections
            .iter()
            .map(|section| Section {
                title: SharedString::from(&section.title),
                fields: ModelRc::new(VecModel::from(
                    section
                        .fields
                        .iter()
                        .map(|field| Field {
                            label: SharedString::from(&field.label),
                            value: SharedString::from(&field.value),
                            has_swatch: field.swatch.is_some(),
                            swatch: field.swatch.map(|[r, g, b]| slint::Color::from_rgb_u8(r, g, b)).unwrap_or_default(),
                        })
                        .collect::<Vec<_>>(),
                )),
            })
            .collect();
        app.set_sections(ModelRc::new(VecModel::from(sections)));
    }
    let (t, b) = (&view.timeline, &before.timeline);
    if t.layers != b.layers {
        let layers: Vec<Layer> = t
            .layers
            .iter()
            .map(|layer| Layer {
                name: SharedString::from(&layer.name),
                depth: layer.depth as i32,
                hidden: layer.hidden,
                locked: layer.locked,
                active: layer.active,
                spans: ModelRc::new(VecModel::from(layer.spans.iter().map(|(start, end, empty)| Span { start: *start as i32, end: *end as i32, empty: *empty }).collect::<Vec<_>>())),
            })
            .collect();
        app.set_layers(ModelRc::new(VecModel::from(layers)));
    }
    if t.tick != b.tick || t.total != b.total || t.fps != b.fps || t.playing != b.playing {
        app.set_tick(t.tick.floor() as i32);
        app.set_total(t.total as i32);
        app.set_timecode(t.timecode().into());
        app.set_fps(format!("{:.0} fps", t.fps).into());
        app.set_playing(t.playing);
    }
    if view.notice != before.notice {
        app.set_notice(view.notice.clone().unwrap_or_default().into());
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let launch = Launch::from_args();
    let background = launch.background;
    slint::BackendSelector::new()
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
        .with_winit_window_attributes_hook(move |attributes| {
            if !background {
                return attributes;
            }
            use slint::winit_030::winit;
            let attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(-16000, -16000)).with_active(false);
            #[cfg(windows)]
            let attributes = winit::platform::windows::WindowAttributesExtWindows::with_skip_taskbar(attributes, true);
            attributes
        })
        .select()?;
    let app = Shell::new()?;
    dress(&app);
    let session = Rc::new(RefCell::new(Session::start(&launch)?));
    let target = Rc::new(RefCell::new(Target::default()));
    let held = Rc::new(RefCell::new(None::<MouseButton>));

    app.on_stage_pointer({
        let (session, held) = (session.clone(), held.clone());
        move |kind, button, x, y, shift, ctrl, alt| {
            let keys = Keys { shift, ctrl, alt };
            let button = match button {
                1 => MouseButton::Middle,
                2 => MouseButton::Right,
                _ => MouseButton::Left,
            };
            let point = [f64::from(x), f64::from(y)];
            let mut held = held.borrow_mut();
            match kind {
                0 if held.is_none() => {
                    *held = Some(button);
                    session.borrow_mut().pointer(Phase::Down, button, point, keys);
                }
                2 if *held == Some(button) => {
                    *held = None;
                    session.borrow_mut().pointer(Phase::Up, button, point, keys);
                }
                1 => {
                    if let Some(button) = *held {
                        session.borrow_mut().pointer(Phase::Move, button, point, keys);
                    }
                }
                _ => {}
            }
        }
    });
    app.on_stage_wheel({
        let session = session.clone();
        move |dx, dy, x, y, shift, ctrl, alt| session.borrow_mut().wheel(None, Some([f64::from(dx), f64::from(dy)]), [f64::from(x), f64::from(y)], Keys { shift, ctrl, alt })
    });
    app.on_zoom_by({
        let (session, weak) = (session.clone(), app.as_weak());
        move |factor| {
            let Some(app) = weak.upgrade() else { return };
            session.borrow_mut().zoom(f64::from(factor), [f64::from(app.get_stage_width()) / 2.0, f64::from(app.get_stage_height()) / 2.0]);
        }
    });
    app.on_fit({
        let session = session.clone();
        move || session.borrow_mut().fit()
    });
    app.on_play({
        let session = session.clone();
        move || session.borrow_mut().toggle_play()
    });
    app.on_step({
        let session = session.clone();
        move |forward| session.borrow_mut().step(forward)
    });
    app.on_seek({
        let (session, weak) = (session.clone(), app.as_weak());
        move |tick| {
            let Some(app) = weak.upgrade() else { return };
            let tick = tick.clamp(0, (app.get_total() - 1).max(0));
            if tick != app.get_tick() {
                session.borrow_mut().seek(f64::from(tick));
            }
        }
    });

    // The stage's picture: recorded into the texture before Slint draws the frame that shows it.
    app.window().set_rendering_notifier({
        let (session, target, weak) = (session.clone(), target.clone(), app.as_weak());
        move |state, api| match (state, api) {
            (RenderingState::RenderingSetup, GraphicsAPI::WGPU30 { device, queue, .. }) => target.borrow_mut().gpu = Some((device.clone(), queue.clone())),
            (RenderingState::BeforeRendering, _) => {
                let (Some(app), target) = (weak.upgrade(), target.borrow()) else { return };
                let (Some((device, queue)), Some(texture), Some(surface)) = (&target.gpu, &target.texture, session.borrow().stage()) else { return };
                let size = [f64::from(app.get_stage_width()), f64::from(app.get_stage_height())];
                surface.prepare(Place { origin: [0.0, 0.0], size, dpr: f64::from(app.window().scale_factor()) }, Gpu { id: 1, device, queue, format: texture.format() });
                let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("styk.stage") });
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("styk.stage"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store } })],
                        ..Default::default()
                    });
                    surface.present(&mut pass);
                }
                queue.submit([encoder.finish()]);
            }
            (RenderingState::RenderingTeardown, _) => *target.borrow_mut() = Target::default(),
            _ => {}
        }
    })?;

    // The application's loop, on the interface thread: it never waits.
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, std::time::Duration::from_millis(8), {
        let (session, target, weak) = (session.clone(), target.clone(), app.as_weak());
        let mut before = View::default();
        let mut snapped = false;
        move || {
            let Some(app) = weak.upgrade() else { return };
            let mut session = session.borrow_mut();
            let woken = session.woken(Waker::noop());
            session.frame();
            session.timeline_size(f64::from(app.get_stage_width()) + 320.0, 220.0);
            // The texture follows the stage's size, in device pixels.
            {
                let mut target = target.borrow_mut();
                let scale = app.window().scale_factor();
                let size = [(app.get_stage_width() * scale).round().max(1.0) as u32, (app.get_stage_height() * scale).round().max(1.0) as u32];
                if let Some((device, _)) = &target.gpu {
                    if target.texture.is_none() || target.size != size {
                        let texture = device.create_texture(&wgpu::TextureDescriptor {
                            label: Some("styk.stage"),
                            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        });
                        if let Ok(image) = Image::try_from(texture.clone()) {
                            app.set_stage_picture(image);
                        }
                        target.texture = Some(texture);
                        target.size = size;
                    }
                }
            }
            let view = session.view();
            let changed = view != before;
            if changed {
                show(&app, &view, &before);
                before = view;
            }
            if woken || changed || session.animating() {
                app.window().request_redraw();
            }
            // Drawing reads the session (the rendering notifier): nothing below may hold it.
            let settled = session.settled();
            drop(session);
            if let Some(path) = &launch.screenshot {
                app.window().request_redraw();
                if settled && !snapped {
                    snapped = true;
                    match app.window().take_snapshot() {
                        Ok(pixels) => match trial_shell::save_png(path, pixels.width(), pixels.height(), pixels.as_bytes()) {
                            Ok(()) => println!("wrote {}", path.display()),
                            Err(error) => eprintln!("{error}"),
                        },
                        Err(error) => eprintln!("no snapshot: {error}"),
                    }
                    let _ = slint::quit_event_loop();
                }
            }
        }
    });

    app.run()?;
    Ok(())
}
