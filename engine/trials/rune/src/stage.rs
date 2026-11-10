//! The stage: its header (the scene, the view's switches, the zoom), the picture, and the floating tool rail.
//!
//! Everything here is the core's: the switches are the stage's (`Event::Switch`), the zoom and the tools are the
//! registry's commands, and the picture, the canvas backing and the joint handles are drawn by the compositor from
//! the picture on show. Nothing inside the stage moves on its own (the body is `instant_changes`).

use crate::ui::{BODY, LABEL, c, ic, icon_button, msg};
use crate::{STAGE, State};
use rune::{Color, Cursor as Pointer, Drag, El, Phase as DragPhase, Tx, WheelEvent, col, effect, el, row, text};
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
            .child(el().key("grid-more").size(18.0, 28.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic("chevron-down", 12.0, c(p.text_3)))),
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
        .child(ic("scene", 15.0, c(p.text_2)))
        .child(text(msg(s, &Msg::new("app.scene"))).font(LABEL).color(c(p.text_1)))
        .child(text(size).font(BODY).color(c(p.text_3)))
        .child(el().size(18.0, 12.0).radius(3.0).fill(Color::WHITE))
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

/// The zoom menu (today's `showZoomMenu`): its rows run the registry's commands.
fn zoom_menu(s: &State, width: f32, p: &Palette) -> El {
    let rows: [(&str, &str, String, &str, CommandId); 7] = [
        ("zoom-in", "plus", msg(s, &Msg::new("app.zoomIn")), "+", CommandId::ZoomIn),
        ("zoom-out", "minus", msg(s, &Msg::new("app.zoomOut")), "−", CommandId::ZoomOut),
        ("zoom-reset", "frame", msg(s, &Msg::new("app.fitCanvas")), "Shift 1", CommandId::ZoomReset),
        ("zoom-25", "zoom", "25%".to_string(), "", CommandId::Zoom25),
        ("zoom-50", "zoom", "50%".to_string(), "", CommandId::Zoom50),
        ("zoom-100", "zoom", "100%".to_string(), "", CommandId::Zoom100),
        ("zoom-200", "zoom", "200%".to_string(), "", CommandId::Zoom200),
    ];
    let mut menu = col().key("zoom-menu-list").absolute(width - 206.0, 4.0).w(196.0).padding(6.0).radius(12.0)
        .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(4.0, 14.0, Color::BLACK.alpha(0.35));
    for (index, (key, icon, words, hint, id)) in rows.into_iter().enumerate() {
        if index == 3 {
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
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let phase = match drag.phase {
                DragPhase::Down => {
                    s.stage_ui.zoom_menu = false;
                    Phase::Down
                }
                DragPhase::Move => Phase::Move,
                DragPhase::Up if drag.cancelled() => Phase::Cancel,
                DragPhase::Up => Phase::Up,
            };
            s.session.pointer(phase, MouseButton::Left, [f64::from(drag.x), f64::from(drag.y)], Keys::default());
        })
        .on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            s.session.wheel(None, Some([f64::from(wheel.dx), f64::from(wheel.dy)]), [f64::from(wheel.x), f64::from(wheel.y)], keys(wheel.mods));
            true
        });
    if stage.as_ref().and_then(|stage| stage.artboard()).is_none() {
        area = area.child(col().absolute(0.0, 0.0).w_full().h_full().center().child(text("Opening the project…").font(BODY).color(c(p.text_3))));
    }
    // Build's construction surface under the picture, its preview over it (`build.rs`).
    let size = stage.as_ref().and_then(|stage| stage.viewport()).map_or([0.0, 0.0], |viewport| [viewport.size[0] as f32, viewport.size[1] as f32]);
    area = area.children(crate::build::surface(s, size[0], size[1], p));
    // The picture, its backing and its handles, at their place in painter order: under the floating controls.
    area = area.child(effect(STAGE).key("stage-picture").absolute(0.0, 0.0).w_full().h_full());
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
        let buttons = buttons.into_iter().map(|(key, name, which, tick)| {
            let on = which == Some(tool);
            let mut button = el().key(key)
                .size(40.0, 40.0)
                .radius(12.0)
                .center()
                .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
                .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| match which {
                    None => s.run(CommandId::AddFigure),
                    Some(Tool::Select) => s.run(CommandId::ToolSelect),
                    Some(Tool::Hand) => s.run(CommandId::ToolHand),
                    Some(tool) => s.send(Command::Stage(Event::Tool(tool))),
                })
                .child(ic(name, 19.0, if on { c(p.text_on_accent) } else { c(p.text_2) }));
            if tick {
                // The corner tick of a tool with a list (today's `.rail-tick`).
                button = button.child(el().absolute(31.0, 31.0).size(4.0, 4.0).fill(if on { c(p.text_on_accent) } else { c(p.text_3) }));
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
    if s.stage_ui.zoom_menu {
        let width = s.session.stage().and_then(|stage| stage.viewport()).map_or(800.0, |viewport| viewport.size[0] as f32);
        area = area.child(zoom_menu(s, width, p));
    }
    area
}

/// What the stage keeps for itself between frames: only what is the view's own (an open menu).
#[derive(Default)]
pub struct Local {
    pub zoom_menu: bool,
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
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
        Key::Escape if s.stage_ui.zoom_menu => {
            s.stage_ui.zoom_menu = false;
            return true;
        }
        _ => return false,
    };
    s.run(id);
    true
}
