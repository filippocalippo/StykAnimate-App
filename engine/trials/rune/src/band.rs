//! The top band: the mark, Home, the project's tab, the workspace switch, undo, redo, save and Export.

use crate::State;
use crate::ui::{LABEL, TITLE, c, ic, icon_button, segmented};
use rune::{El, el, row, text};
use trial_shell::core::commands::CommandId;
use trial_shell::core::dock::Event as DockEvent;
use trial_shell::core::layout::Workspace;
use trial_shell::look::Palette;

pub const HEIGHT: f32 = 52.0;

pub fn view(s: &State, p: &Palette) -> El {
    let core = s.session.core();
    let document = core.documents.active();
    let name = document.map(|document| document.project_name().to_string()).unwrap_or_else(|| "Opening…".to_string());
    let dirty = document.is_some_and(|document| document.dirty());
    let workspace = match core.dock().workspace() {
        Workspace::Animate => 0,
        Workspace::Draw => 1,
        Workspace::Rig => 2,
    };
    let mark = row().key("mark").h(32.0).px(6.0).gap(2.0).items_center().radius(8.0).hover(c(p.surface_hover))
        .child(ic("person", 20.0, c(p.accent)))
        .child(ic("chevron-down", 12.0, c(p.text_3)));
    let tab = row().key("tab")
        .h(34.0).max_w(260.0).px(10.0).gap(8.0).items_center()
        .radius(10.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1))
        .child(el().size(22.0, 14.0).radius(3.0).fill(c(p.text_1)).center().child(ic("timeline", 10.0, c(p.surface))))
        .child(text(name).font(TITLE).color(c(p.text_1)).truncate())
        .child(if dirty { el().size(7.0, 7.0).radius(3.5).fill(c(p.warning_dot)) } else { ic("close", 13.0, c(p.text_3)) });
    let export = row().key("export")
        .h(36.0).px(16.0).gap(8.0).items_center().radius(18.0)
        .fill(c(p.primary)).hover(c(p.primary_hover))
        .on_press(|s: &mut State| s.run(CommandId::Export))
        .child(ic("export", 16.0, c(p.on_primary)))
        .child(text("Export").font(TITLE).color(c(p.on_primary)));
    let labels = ["Animate".to_string(), "Draw".to_string(), "Build".to_string()];
    row().key("band").absolute(0.0, 0.0).w_full().h(HEIGHT).px(12.0).gap(8.0).items_center()
        .child(mark)
        .child(icon_button("home", "home", 32.0, 18.0, p))
        .child(tab)
        .child(icon_button("new-tab", "plus", 32.0, 16.0, p))
        .child(el().grow(1.0))
        .child(segmented("workspace", &labels, workspace, 84.0, 36.0, Some(&[p.mode_animate, p.mode_draw, p.mode_build]), p, |s, index| {
            s.dock(DockEvent::Workspace([Workspace::Animate, Workspace::Draw, Workspace::Rig][index]));
        }))
        .child(el().w(4.0))
        .child(icon_button("undo", "undo", 32.0, 17.0, p).on_press(|s: &mut State| s.run(CommandId::Undo)))
        .child(icon_button("redo", "redo", 32.0, 17.0, p).on_press(|s: &mut State| s.run(CommandId::Redo)))
        .child(icon_button("save", "save", 32.0, 17.0, p).on_press(|s: &mut State| s.run(CommandId::Save)))
        .child(el().w(2.0))
        .child(export)
        .child(text("").font(LABEL))
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
    false
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}
