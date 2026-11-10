//! The docked window, drawn from the core's docking model (`styk_core::dock`).
//!
//! The model owns where every panel is: it solves the groups', headers' and dividers' rectangles for the window, and
//! this file only places elements on them and reports what the person did (a tab pressed, a header dragged, a divider
//! moved). Nothing here decides a layout.

use crate::ui::{LABEL, c, msg, segmented};
use crate::{State, properties, stage, timeline};
use rune::{Color, Cursor, Drag, El, Phase, Tx, el, row, text};
use trial_shell::core::dock::{Dock, Event as DockEvent};
use trial_shell::core::i18n::Msg;
use trial_shell::core::layout::{Axis, Rect, TabGroup};
use trial_shell::look::{self, Palette};

/// The header every group has, in points (the model's own measure).
pub const HEADER: f32 = 40.0;

fn title(s: &State, kind: &str) -> String {
    match Dock::title_key(kind) {
        Some(key) => msg(s, &Msg::new(key)),
        None => kind.to_string(),
    }
}

pub fn view(s: &State, p: &Palette) -> Vec<El> {
    let dock = s.session.core().dock();
    let solution = dock.solution();
    let mut out = Vec::new();
    for group in dock.layout().groups() {
        let Some(rect) = solution.groups.get(&group.id) else { continue };
        out.push(group_view(s, group, *rect, p));
    }
    // The dividers: thin handles between the groups.
    for divider in &solution.dividers {
        let (split, index) = (divider.split, divider.index);
        let horizontal = divider.axis == Axis::Horizontal;
        let rect = divider.rect;
        out.push(
            el().key(format!("divider-{split}-{index}"))
                .absolute(rect.x as f32, rect.y as f32)
                .size(rect.w as f32, rect.h as f32)
                .cursor(if horizontal { Cursor::ResizeColumn } else { Cursor::ResizeRow })
                .center()
                .child(el().size(if horizontal { 2.0 } else { 36.0 }, if horizontal { 36.0 } else { 2.0 }).radius(1.0).fill(Color::TRANSPARENT).hover(c(p.accent)))
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| match drag.phase {
                    Phase::Down => s.dock(DockEvent::DividerPressed { split, index }),
                    Phase::Move => s.dock(DockEvent::DividerMoved(f64::from(if horizontal { drag.dx } else { drag.dy }))),
                    Phase::Up => s.dock(DockEvent::DividerReleased),
                }),
        );
    }
    // A panel on its way to another place: where it would land.
    if let Some(drag) = dock.drag() {
        if let Some(preview) = drag.preview {
            out.push(
                el().key("drop-preview")
                    .absolute(preview.x as f32, preview.y as f32)
                    .size(preview.w as f32, preview.h as f32)
                    .radius(look::RADIUS)
                    .fill(c(p.accent_soft))
                    .border(2.0, c(p.accent)),
            );
        }
        let words = drag.label.as_ref().map(|label| msg(s, label)).unwrap_or_else(|| title(s, &drag.source.kind));
        out.push(
            el().key("drag-ghost")
                .absolute(drag.pointer.0 as f32 + 14.0, drag.pointer.1 as f32 + 14.0)
                .h(30.0)
                .px(12.0)
                .radius(15.0)
                .center()
                .fill(c(p.surface_inverse))
                .child(text(words).font(LABEL).color(c(p.text_inverse))),
        );
    }
    out
}

fn group_view(s: &State, group: &TabGroup, rect: Rect, p: &Palette) -> El {
    let id = group.id;
    let active = group.tabs.get(group.active).map(|tab| tab.kind.as_str()).unwrap_or("");
    let (w, h) = (rect.w as f32, rect.h as f32);
    let mut panel = el().key(format!("group-{id}")).absolute(rect.x as f32, rect.y as f32).size(w, h).radius(look::RADIUS).fill(c(p.surface)).clip_rounded(look::RADIUS);

    // The header: its own content for the stage and the timeline, tabs for the others. Dragging it moves the panel.
    let header = match active {
        "stage" => stage::header(s, p),
        "timeline" => timeline::header(s, p),
        _ => {
            let labels: Vec<String> = group.tabs.iter().map(|tab| title(s, &tab.kind)).collect();
            let cell = ((w - 24.0 - 6.0) / labels.len().max(1) as f32).min(110.0);
            row().w_full().h_full().px(12.0).items_center().child(segmented(&format!("tabs-{id}"), &labels, group.active, cell, 30.0, None, p, move |s, index| {
                s.dock(DockEvent::TabSelected { group: id, index });
            }))
        }
    };
    let (origin_x, origin_y) = (rect.x, rect.y);
    panel = panel.child(
        el().key(format!("header-{id}"))
            .absolute(0.0, 0.0)
            .size(w, HEADER)
            .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                let x = origin_x + f64::from(drag.start_x + drag.dx);
                let y = origin_y + f64::from(drag.start_y + drag.dy);
                match drag.phase {
                    Phase::Down => s.dock(DockEvent::HeaderPressed { group: id, tab: None, x, y }),
                    Phase::Move => s.dock(DockEvent::PointerMoved { x, y }),
                    Phase::Up => s.dock(DockEvent::PointerReleased),
                }
            })
            .child(header),
    );

    let body = el().key(format!("body-{id}")).absolute(0.0, HEADER).size(w, (h - HEADER).max(0.0));
    panel.child(match active {
        "stage" => stage::body(s, body, [rect.x as f32, rect.y as f32 + HEADER], p),
        "properties" => properties::body(s, body, p),
        "vfx" => crate::vfx::body(s, body, p),
        "library" => crate::library::body(s, body, p),
        "timeline" => timeline::body(s, body, [w, (h - HEADER).max(0.0)], p),
        other => body.center().child(text(format!("{} is not built yet", title(s, other))).font(crate::ui::BODY).color(c(p.text_3))),
    })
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
