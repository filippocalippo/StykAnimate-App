//! The stage: its header (the scene, the view's switches, the zoom), the picture, and the floating tool rail.

use crate::ui::{BODY, LABEL, c, chip, ic, icon_button};
use crate::{STAGE, State};
use rune::{Color, Drag, El, Phase as DragPhase, Tx, WheelEvent, col, effect, el, row, text};
use trial_shell::look::Palette;
use trial_shell::{Keys, MouseButton, Phase};

fn keys(mods: rune::Mods) -> Keys {
    Keys { shift: mods.shift, ctrl: mods.cmd || mods.ctrl, alt: mods.alt }
}

pub fn header(s: &State, p: &Palette) -> El {
    let stage = s.session.stage();
    let view = stage.as_ref().and_then(|stage| stage.view());
    let size = match (stage.as_ref().and_then(|stage| stage.artboard()), view) {
        (Some([_, _, w, h]), Some(view)) if view.zoom > 0.0 => format!("{:.0} × {:.0}", w / view.zoom, h / view.zoom),
        _ => String::new(),
    };
    let zoom = view.map(|view| format!("{:.0}%", view.zoom * 100.0)).unwrap_or_else(|| "—".to_string());
    row().w_full().h_full().px(12.0).gap(6.0).items_center()
        .child(ic("scene", 15.0, c(p.text_2)))
        .child(text("Scene").font(LABEL).color(c(p.text_1)))
        .child(text(size).font(BODY).color(c(p.text_3)))
        .child(el().size(18.0, 12.0).radius(3.0).fill(Color::WHITE))
        .child(el().grow(1.0))
        .child(chip("joints", "joints", "Joints", s.stage_ui.joints, p).on_press(|s: &mut State| s.stage_ui.joints = !s.stage_ui.joints))
        .child(chip("paths", "motion-path", "Paths", s.stage_ui.paths, p).on_press(|s: &mut State| s.stage_ui.paths = !s.stage_ui.paths))
        .child(chip("grid", "grid", "Grid", s.stage_ui.grid, p).on_press(|s: &mut State| s.stage_ui.grid = !s.stage_ui.grid))
        .child(chip("effects", "fx", "Effects", s.stage_ui.effects, p).on_press(|s: &mut State| s.stage_ui.effects = !s.stage_ui.effects))
        .child(el().w(4.0))
        .child(icon_button("zoom-out", "zoom-out", 28.0, 15.0, p).on_press(|s: &mut State| zoom_by(s, 1.0 / 1.25)))
        .child(el().w(44.0).center().child(text(zoom).font(LABEL).color(c(p.text_1))))
        .child(icon_button("zoom-in", "zoom-in", 28.0, 15.0, p).on_press(|s: &mut State| zoom_by(s, 1.25)))
        .child(icon_button("fit", "maximize", 28.0, 15.0, p).on_press(|s: &mut State| s.session.fit()))
}

fn zoom_by(s: &mut State, factor: f64) {
    let centre = match s.session.stage().and_then(|stage| stage.viewport()) {
        Some(viewport) => [viewport.size[0] / 2.0, viewport.size[1] / 2.0],
        None => [400.0, 300.0],
    };
    s.session.zoom(factor, centre);
}

/// `origin` is the body's top-left in the window: the tool rail's rectangle comes from the docking model in window
/// points.
pub fn body(s: &State, body: El, origin: [f32; 2], p: &Palette) -> El {
    let stage = s.session.stage();
    let mut area = body
        .fill(c(p.surface_stage))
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
    match stage.as_ref().and_then(|stage| stage.artboard()) {
        Some([x, y, w, h]) => {
            area = area.child(el().key("artboard").absolute(x as f32, y as f32).size(w as f32, h as f32).fill(Color::WHITE));
        }
        None => {
            area = area.child(col().absolute(0.0, 0.0).w_full().h_full().center().child(text("Opening the project…").font(BODY).color(c(p.text_3))));
        }
    }
    // The picture, at its place in painter order: over the artboard, under the floating controls.
    area = area.child(effect(STAGE).key("stage-picture").absolute(0.0, 0.0).w_full().h_full());

    // The tool rail, where the docking model puts it.
    if let Some(rail) = s.session.core().dock().tool_rail() {
        let tools = [("plus", "Add"), ("cursor", "Select"), ("nodes", "Edit nodes"), ("hand", "Pan")];
        let buttons = tools.iter().enumerate().map(|(index, (name, _))| {
            let on = s.stage_ui.tool == index;
            el().key(format!("tool-{index}"))
                .size(40.0, 40.0)
                .radius(12.0)
                .center()
                .fill(if on { c(p.accent) } else { Color::TRANSPARENT })
                .hover(if on { c(p.accent_strong) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| s.stage_ui.tool = index)
                .child(ic(name, 19.0, if on { c(p.text_on_accent) } else { c(p.text_2) }))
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
    area
}

/// What the stage keeps for itself between frames.
pub struct Local {
    /// The tool the rail shows as chosen.
    pub tool: usize,
    /// The header's switches (looks only, until their settings are wired).
    pub joints: bool,
    pub paths: bool,
    pub grid: bool,
    pub effects: bool,
}

impl Default for Local {
    fn default() -> Local {
        Local { tool: 1, joints: true, paths: false, grid: false, effects: true }
    }
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
    false
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}
