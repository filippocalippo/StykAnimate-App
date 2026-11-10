//! The stage: its header (the scene, the view's switches, the zoom), the picture, and the floating tool rail.
//!
//! Everything here is the core's: the switches are the stage's (`Event::Switch`), the zoom and the tools are the
//! registry's commands, and the picture, the canvas backing and the joint handles are drawn by the compositor from
//! the picture on show. Nothing inside the stage moves on its own (the body is `instant_changes`).

use crate::ui::{BODY, LABEL, c, ic, icon_button, msg};
use crate::{STAGE, State};
use rune::{Color, Cursor as Pointer, Drag, El, MagnifyEvent, Phase as DragPhase, PointerButton, PointerEvent, Tx, WheelEvent, col, effect, el, row, text};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::stage::{Cursor, Event, Switch, Tool};
use trial_shell::look::Palette;
use trial_shell::{Keys, MouseButton, Phase};

fn keys(mods: rune::Mods) -> Keys {
    Keys { shift: mods.shift, ctrl: mods.cmd || mods.ctrl, alt: mods.alt }
}

/// A switch of the header (`.stage-toggle`): pressed while on.
fn switch(s: &State, key: &str, icon: &str, words: &str, which: Switch, p: &Palette) -> El {
    let on = s.session.stage().is_some_and(|stage| stage.switches().get(which));
    row().key(key)
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(14.0)
        .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
        .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
        .child(ic(icon, 15.0, if on { c(p.accent_text) } else { c(p.text_2) }))
        .child(text(words).font(LABEL).color(if on { c(p.text_1) } else { c(p.text_2) }))
        .on_press(move |s: &mut State| s.send(Command::Stage(Event::Switch(which, !on))))
}

fn animate_switches(s: &State, p: &Palette) -> Vec<El> {
    vec![
        el().grow(1.0),
        switch(s, "joints", "joints", &msg(s, &Msg::new("chrome.joints")), Switch::Joints, p),
        switch(s, "paths", "motion-path", &msg(s, &Msg::new("chrome.paths")), Switch::Paths, p),
        row().key("grid-split").items_center()
            .child(switch(s, "grid", "grid", &msg(s, &Msg::new("chrome.grid")), Switch::Grid, p))
            .child(el().key("grid-more").size(18.0, 28.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic("chevron-down", 12.0, c(p.text_3)))
                .on_press(|s: &mut State| { s.stage_ui.guides = !s.stage_ui.guides; s.stage_ui.zoom_menu = false; })),
        switch(s, "effects", "fx", &msg(s, &Msg::new("chrome.effects")), Switch::Effects, p),
    ]
}

pub fn header(s: &State, p: &Palette) -> El {
    if crate::draw::active(s) {
        return crate::draw::header(s, p);
    }
    let stage = s.session.stage();
    let view = stage.as_ref().and_then(|stage| stage.view());
    let size = stage.as_ref().and_then(|stage| stage.canvas()).map(|[w, h]| format!("{w} × {h}")).unwrap_or_default();
    let zoom = view.map(|view| format!("{:.0}%", view.zoom * 100.0)).unwrap_or_else(|| "—".to_string());
    let open = s.stage_ui.zoom_menu;
    row().w_full().h_full().px(12.0).gap(6.0).items_center()
        // The scene and its size, or the movieclip path while one is entered.
        .child(crumb(s, size, p))
        // Build's cluster (its hint or draft, the drag mode, its view aids) stands where Animate's switches are.
        .children(if crate::build::active(s) { crate::build::header(s, p) } else { animate_switches(s, p) })
        .child(el().w(4.0))
        .child(
            row().key("zoom-menu").h(28.0).px(8.0).gap(4.0).items_center().radius(8.0)
                .fill(if open { c(p.surface_hover) } else { Color::TRANSPARENT })
                .hover(c(p.surface_hover))
                .child(text(zoom).font(LABEL).color(c(p.text_1)))
                .child(ic("chevron-down", 12.0, c(p.text_3)))
                .on_press(|s: &mut State| s.stage_ui.zoom_menu = !s.stage_ui.zoom_menu),
        )
        .child(icon_button("fit", "fit", 28.0, 15.0, p).on_press(|s: &mut State| s.run(CommandId::ZoomReset)))
}


/// The header's location (today's crumb): "Scene 960 × 540" and the background's chip; inside a movieclip, the scope path
/// "Scene › name", whose Scene goes back to the scene (Done).
fn crumb(s: &State, size: String, p: &Palette) -> El {
    let scope = s.session.core().stage_scope();
    let mut crumb = row().key("crumb").h(28.0).px(6.0).gap(6.0).items_center().radius(8.0).hover(c(p.surface_hover))
        .child(ic("scene", 15.0, c(p.text_2)))
        .child(text(msg(s, &Msg::new("app.scene"))).font(LABEL).color(if scope.is_some() { c(p.text_2) } else { c(p.text_1) }));
    match scope {
        Some(name) => {
            crumb = crumb.on_press(|s: &mut State| s.run(CommandId::MovieclipDone));
            row().items_center().gap(6.0)
                .child(crumb)
                .child(text("›").font(BODY).color(c(p.text_3)))
                .child(ic("frame", 15.0, c(p.text_2)))
                .child(text(name).font(LABEL).color(c(p.text_1)))
        }
        None => row().items_center().gap(6.0)
            .child(crumb.on_press(|s: &mut State| s.run(CommandId::SceneSettings)).child(text(size).font(BODY).color(c(p.text_3))))
            .child(el().size(18.0, 12.0).radius(3.0).fill(Color::WHITE)),
    }
}

/// The Grid and guides popover (today's `CanvasGuides` panel, ST-029): the guides (each shown or not, at its place in canvas
/// pixels), Lock guides and Center guides, and the grid (shown or not, its cell size and opacity). Every row is a setting.
fn guides_menu(s: &State, width: f32, p: &Palette) -> El {
    use trial_shell::core::settings::SettingId as S;
    let settings = s.session.core().settings();
    let on = |id| settings.value(id).as_bool().unwrap_or(false);
    let number = |id, default: f64| settings.value(id).as_f64().unwrap_or(default);
    let canvas = s.session.stage().and_then(|stage| stage.canvas()).unwrap_or([960, 540]);
    let set = |id: S, value: trial_shell::core::engine::Value| move |s: &mut State| {
        let now = s.session.now();
        s.send(Command::Settings(trial_shell::core::settings::Event::Set { id, value: value.clone(), now }));
    };
    let toggle = |key: &'static str, words: String, id: S| {
        let current = on(id);
        row().key(key).h(30.0).px(8.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
            .child(text(words).font(BODY).color(c(p.text_1)))
            .child(el().grow(1.0))
            .child(el().size(28.0, 16.0).radius(8.0).fill(if current { c(p.accent) } else { c(p.surface_sunken) })
                .child(el().absolute(if current { 14.0 } else { 2.0 }, 2.0).size(12.0, 12.0).radius(6.0).fill(Color::WHITE)))
            .on_press(set(id, trial_shell::core::engine::Value::Bool(!current)))
    };
    let stepper = |key: &'static str, words: String, shown: String, id: S, value: f64, step: f64| {
        row().key(key).h(30.0).px(8.0).gap(6.0).items_center()
            .child(text(words).font(BODY).color(c(p.text_2)))
            .child(el().grow(1.0))
            .child(icon_button(format!("{key}-less"), "minus", 24.0, 13.0, p).on_press(set(id, trial_shell::core::engine::Value::Num(value - step))))
            .child(text(shown).font(LABEL).color(c(p.text_1)))
            .child(icon_button(format!("{key}-more"), "plus", 24.0, 13.0, p).on_press(set(id, trial_shell::core::engine::Value::Num(value + step))))
    };
    let heading = |words: String| row().h(26.0).px(8.0).items_center().child(text(words).font(LABEL).color(c(p.text_2)));
    let (x, y) = (number(S::CanvasGuideX, 0.5), number(S::CanvasGuideY, 0.75));
    let (spacing, opacity) = (number(S::CanvasGridSpacing, 40.0), number(S::CanvasGridOpacity, 0.18));
    col().key("guides-menu").absolute(width - 420.0, 4.0).w(280.0).padding(6.0).gap(2.0).radius(12.0)
        .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35))
        .child(heading(msg(s, &Msg::new("canvasGuides.guides"))))
        .child(toggle("guide-vertical", format!("{} · X {}", msg(s, &Msg::new("canvasGuides.vertical")), (x * f64::from(canvas[0])).round()), S::CanvasGuideVertical))
        .child(toggle("guide-horizontal", format!("{} · Y {}", msg(s, &Msg::new("canvasGuides.horizontal")), (y * f64::from(canvas[1])).round()), S::CanvasGuideHorizontal))
        .child(toggle("guide-lock", msg(s, &Msg::new("canvasGuides.lockGuides")), S::CanvasGuidesLocked))
        .child(row().key("guide-center").h(30.0).px(8.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
            .child(ic("center", 15.0, c(p.text_2)))
            .child(text(msg(s, &Msg::new("canvasGuides.centerGuides"))).font(BODY).color(c(p.text_1)))
            .on_press(|s: &mut State| {
                let now = s.session.now();
                for id in [S::CanvasGuideX, S::CanvasGuideY] {
                    s.send(Command::Settings(trial_shell::core::settings::Event::Set { id, value: trial_shell::core::engine::Value::Num(0.5), now }));
                }
            }))
        .child(el().h(1.0).w_full().fill(c(p.line_1)))
        .child(heading(msg(s, &Msg::new("canvasGuides.grid"))))
        .child(toggle("grid-show", msg(s, &Msg::new("canvasGuides.showGrid")), S::CanvasGrid))
        .child(stepper("grid-cell", msg(s, &Msg::new("canvasGuides.cellSize")), format!("{spacing:.0} px"), S::CanvasGridSpacing, spacing, 10.0))
        .child(stepper("grid-opacity", msg(s, &Msg::new("canvasGuides.opacity")), format!("{:.0}%", opacity * 100.0), S::CanvasGridOpacity, opacity, 0.05))
}
/// The zoom menu (today's `showZoomMenu`): its rows run the registry's commands.
fn zoom_menu(s: &State, width: f32, p: &Palette) -> El {
    let rows: [(&str, &str, String, &str, CommandId); 8] = [
        ("zoom-in", "plus", msg(s, &Msg::new("app.zoomIn")), "+", CommandId::ZoomIn),
        ("zoom-out", "minus", msg(s, &Msg::new("app.zoomOut")), "−", CommandId::ZoomOut),
        ("zoom-reset", "frame", msg(s, &Msg::new("app.fitCanvas")), "Shift 1", CommandId::ZoomReset),
        ("zoom-selection", "center", msg(s, &Msg::new("applicationMenu.fitSelection")), "Shift 2", CommandId::ZoomSelection),
        ("zoom-25", "zoom", "25%".to_string(), "", CommandId::Zoom25),
        ("zoom-50", "zoom", "50%".to_string(), "", CommandId::Zoom50),
        ("zoom-100", "zoom", "100%".to_string(), "", CommandId::Zoom100),
        ("zoom-200", "zoom", "200%".to_string(), "", CommandId::Zoom200),
    ];
    let mut menu = col().key("zoom-menu-list").absolute(width - 206.0, 4.0).w(196.0).padding(6.0).radius(12.0)
        .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35));
    for (index, (key, icon, words, hint, id)) in rows.into_iter().enumerate() {
        if index == 4 {
            menu = menu.child(el().h(1.0).w_full().fill(c(p.line_1)));
        }
        menu = menu.child(
            row().key(key).h(30.0).px(8.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
                .child(ic(icon, 15.0, c(p.text_2)))
                .child(text(words).font(BODY).color(c(p.text_1)))
                .child(el().grow(1.0))
                .child(text(hint).font(BODY).color(c(p.text_3)))
                .on_press(move |s: &mut State| {
                    s.stage_ui.zoom_menu = false;
                    s.run(id);
                }),
        );
    }
    menu
}

/// `origin` is the body's top-left in the window: the tool rail's rectangle comes from the docking model in window
/// points.
pub fn body(s: &State, body: El, origin: [f32; 2], p: &Palette) -> El {
    let stage = s.session.stage();
    let cursor = match stage.as_ref().map(|stage| stage.cursor()) {
        Some(Cursor::Grab) => Pointer::Grab,
        Some(Cursor::Grabbing) => Pointer::Grabbing,
        _ if s.session.core().painting() => Pointer::Crosshair,
        _ => Pointer::Default,
    };
    // The stage answers on the frame of the input: nothing inside it travels or fades on its own.
    let mut area = body
        .instant_changes()
        .fill(c(p.surface_stage))
        .cursor(cursor)
        // The middle button presses and drags the stage too: it pans, as Space and the Hand tool do (the core decides).
        .pointer_buttons([PointerButton::Middle])
        .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            let menu = s.stage_ui.zoom_menu;
            let phase = match drag.phase {
                DragPhase::Down => {
                    s.stage_ui.zoom_menu = false;
                    Phase::Down
                }
                DragPhase::Move => Phase::Move,
                DragPhase::Up if drag.cancelled() => Phase::Cancel,
                DragPhase::Up => Phase::Up,
            };
            let button = if tx.button() == PointerButton::Middle { MouseButton::Middle } else { MouseButton::Left };
            crate::perf::time("input.stage", || s.session.pointer(phase, button, [f64::from(drag.x), f64::from(drag.y)], keys(tx.mods())));
            // The second press of a double click (a movieclip under it is entered).
            if drag.phase == DragPhase::Down && drag.clicks == 2 && button == MouseButton::Left {
                s.send(Command::Stage(Event::DoubleClick { point: [f64::from(drag.x), f64::from(drag.y)] }));
            }
            // The picture, its handles, the canvas and Draw's ink follow in the compositor: the view runs only when
            // something it draws changed (the pointer's shape, the zoom, the selection's panels, Build's preview).
            if !menu && !s.changed() {
                tx.live_only();
            }
        })
        .on_wheel(|s: &mut State, wheel: WheelEvent, tx: &mut Tx| {
            crate::perf::time("input.stage", || s.session.wheel(None, Some([f64::from(wheel.dx), f64::from(wheel.dy)]), [f64::from(wheel.x), f64::from(wheel.y)], keys(wheel.mods)));
            // A pan moves only the picture: no view. A zoom changes the header's percentage, and runs it.
            if !s.changed() {
                tx.live_only();
            }
            true
        })
        // A trackpad pinch zooms about the fingers; a two-finger double tap toggles 100% and the fitted canvas.
        .on_magnify(|s: &mut State, magnify: MagnifyEvent, _tx: &mut Tx| {
            let factor = (1.0 + f64::from(magnify.delta)).max(0.05);
            s.session.zoom(factor, [f64::from(magnify.x), f64::from(magnify.y)]);
            true
        })
        .on_smart_magnify(|s: &mut State, _x: f32, _y: f32, _tx: &mut Tx| {
            let at_hundred = s.session.stage().and_then(|stage| stage.view()).is_some_and(|view| (view.zoom - 1.0).abs() < 0.01);
            s.run(if at_hundred { CommandId::ZoomReset } else { CommandId::Zoom100 });
            true
        })
        // The context menu (today's canvas menu): the core picks what is under the press, selects it and opens the menu.
        .on_secondary_press_local(|s: &mut State, at: PointerEvent, _tx: &mut Tx| {
            s.stage_ui.zoom_menu = false;
            s.send(Command::Stage(Event::ContextMenu { point: [f64::from(at.x), f64::from(at.y)], window: [f64::from(at.window_x), f64::from(at.window_y)] }));
        });
    if stage.as_ref().and_then(|stage| stage.artboard()).is_none() {
        area = area.child(col().absolute(0.0, 0.0).w_full().h_full().center().child(text("Opening the project…").font(BODY).color(c(p.text_3))));
    }
    // Build's construction surface under the picture, its preview over it (`build.rs`).
    let size = stage.as_ref().and_then(|stage| stage.viewport()).map_or([0.0, 0.0], |viewport| [viewport.size[0] as f32, viewport.size[1] as f32]);
    area = area.children(crate::build::surface(s, size[0], size[1], p));
    // The picture, its backing and its handles, at their place in painter order: under the floating controls.
    area = area.child(effect(STAGE).key("stage-picture").absolute(0.0, 0.0).w_full().h_full());
    // A point bound to `Local::redraw`, which draws a frame when only what the compositor draws over the picture changed.
    area = area.child(el().key("stage-redraw").absolute(0.0, 0.0).size(1.0, 1.0).fill(Color::TRANSPARENT).live_opacity(&s.stage_ui.redraw));
    area = area.children(crate::build::preview(s, size[0], size[1], p));

    // The tool rail, where the docking model puts it: Draw's tools in Draw, else the Animate tools of today's rail.
    if crate::draw::active(s) {
        if let Some(rail) = s.session.core().dock().tool_rail() {
            area = area.children(crate::draw::rail(s, [rail.x as f32 - origin[0], rail.y as f32 - origin[1]], [rail.w as f32, rail.h as f32], p));
        }
        let width = s.session.stage().and_then(|stage| stage.viewport()).map_or(800.0, |viewport| viewport.size[0] as f32);
        area = area.children(crate::draw::hud(s, width, p)).children(crate::draw::presets_overlay(s, p));
    // Build's rail while building.
    } else if let Some(rail) = s.session.core().dock().tool_rail().filter(|_| crate::build::active(s)) {
        area = area.child(crate::build::rail(s, rail, origin, p));
    } else if let Some(rail) = s.session.core().dock().tool_rail() {
        let tool = s.session.core().tool();
        let buttons: [(&str, &str, Option<Tool>, bool); 4] = [
            ("tool-add", "plus", None, true),
            ("tool-select", "cursor", Some(Tool::Select), false),
            ("tool-tweener", "tween", Some(Tool::Tweener), true),
            ("tool-hand", "hand", Some(Tool::Hand), false),
        ];
        let buttons = buttons.into_iter().enumerate().map(|(index, (key, name, which, tick))| {
            // Its rectangle in the window: under the rail's grip (6 + 14 + 6 points down), one 40-point button and a 6-point gap each.
            let at = [rail.x + 6.0, rail.y + 26.0 + 46.0 * index as f64, 40.0, 40.0];
            // A tool with a list opens it from its corner tick or a right press (today's `.rail-tick`, `contextmenu`).
            let list = move |s: &mut State| match which { None => s.send(Command::Stage(Event::AddMenu { at })), _ => s.send(Command::Stage(Event::TweenMenu { at })) };
            let on = which == Some(tool);
            let mut button = el().key(key)
                .size(40.0, 40.0)
                .radius(12.0)
                .center()
                .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
                .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| match which {
                    None => s.send(Command::Stage(Event::AddMenu { at })),
                    Some(Tool::Select) => s.run(CommandId::ToolSelect),
                    Some(Tool::Hand) => s.run(CommandId::ToolHand),
                    Some(tool) => s.send(Command::Stage(Event::Tool(tool))),
                })
                .child(ic(name, 19.0, if on { c(p.text_on_accent) } else { c(p.text_2) }));
            if tick {
                // The corner tick of a tool with a list (today's `.rail-tick`).
                button = button
                    .child(el().key(format!("{key}-tick")).absolute(26.0, 26.0).size(14.0, 14.0).on_press(move |s: &mut State| list(s))
                        .child(el().absolute(5.0, 5.0).size(4.0, 4.0).fill(if on { c(p.text_on_accent) } else { c(p.text_3) })))
                    .on_secondary_press(move |s: &mut State, _at: rune::PointerPress, _tx: &mut Tx| list(s));
            }
            button
        });
        area = area.child(
            col().key("tool-rail")
                .absolute(rail.x as f32 - origin[0], rail.y as f32 - origin[1])
                .size(rail.w as f32, rail.h as f32)
                .padding(6.0)
                .gap(6.0)
                .items_center()
                .radius(18.0)
                .fill(c(p.surface_raised))
                .border(1.0, c(p.line_1))
                .shadow(4.0, 14.0, Color::BLACK.alpha(0.35))
                .child(el().size(40.0, 14.0).center().child(ic("grip", 14.0, c(p.text_3))))
                .children(buttons),
        );
    }
    if s.stage_ui.guides {
        let width = s.session.stage().and_then(|stage| stage.viewport()).map_or(800.0, |viewport| viewport.size[0] as f32);
        area = area.child(guides_menu(s, width, p));
    }
    if s.stage_ui.zoom_menu {
        let width = s.session.stage().and_then(|stage| stage.viewport()).map_or(800.0, |viewport| viewport.size[0] as f32);
        area = area.child(zoom_menu(s, width, p));
    }
    area
}

/// What the stage keeps for itself between frames: only what is the view's own (an open menu).
pub struct Local {
    pub zoom_menu: bool,
    /// The Grid and guides popover (the Grid switch's chevron) is open.
    pub guides: bool,
    /// The overlay last drawn (`Core::stage_overlay`), to know when it changed.
    pub overlay: trial_shell::core::stage::overlay::Overlay,
    /// Bound in the stage: setting it draws a frame without running the view (the compositor draws the overlay).
    redraw: rune::Live<f32>,
}

impl Default for Local {
    fn default() -> Local {
        Local { zoom_menu: false, guides: false, overlay: Default::default(), redraw: rune::Live::new(0.0) }
    }
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(s: &mut State, _tx: &mut rune::Tx) -> bool {
    // What is drawn over the picture (a marquee being drawn, the grid): a change is a new frame, on the frame of the input.
    // The compositor draws it from the core on every frame, so a change needs a frame, not the view: a pointer's move,
    // playback or a picture arriving draw one anyway, and the live value below draws one when nothing else does (a VFX
    // handle moved by its worker).
    let overlay = s.session.core().stage_overlay();
    if overlay != s.stage_ui.overlay {
        s.stage_ui.overlay = overlay;
        let redraw = &s.stage_ui.redraw;
        redraw.set(if redraw.get() == 0.0 { 1.0 } else { 0.0 });
    }
    false
}

/// A key nobody above took: the rail's and the zoom's shortcuts of the registry (V, P, H, =, −, Shift 1).
pub fn key(s: &mut State, event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    use rune::Key;
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let id = match &event.key {
        Key::Text(text) => match text.as_str() {
            "v" | "V" => CommandId::ToolSelect,
            "p" | "P" => CommandId::ToolPose,
            "h" | "H" => CommandId::ToolHand,
            "=" | "+" => CommandId::ZoomIn,
            "-" => CommandId::ZoomOut,
            "!" => CommandId::ZoomReset,
            _ => return false,
        },
        Key::Escape if s.stage_ui.zoom_menu || s.stage_ui.guides => {
            s.stage_ui.guides = false;
            s.stage_ui.zoom_menu = false;
            return true;
        }
        _ => return false,
    };
    s.run(id);
    true
}
