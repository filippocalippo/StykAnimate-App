//! A float: panels over the window in a frame of their own, moved by their header and resized by their edges and
//! corners. The model keeps the frame (`Dock::floats`), its groups' rectangles in the float's own coordinates, the
//! painter order and the frame's limits; this draws them and reports the grip pressed.

use super::group;
use crate::State;
use crate::ui::c;
use rune::{Color, Cursor, Drag, El, Phase, Tx, el};
use trial_shell::core::dock::{Event as DockEvent, Grip};
use trial_shell::core::layout::{FloatId, Rect};
use trial_shell::look::{self, Palette};

/// How far into the frame its edges take a press, and its corners.
const EDGE: f32 = 6.0;
const CORNER: f32 = 14.0;

pub fn view(s: &State, float: FloatId, frame: Rect, p: &Palette) -> El {
    let dock = s.session.core().dock();
    let solution = dock.solution();
    let (w, h) = (frame.w as f32, frame.h as f32);
    let mut out = el()
        .key(format!("float-{float}"))
        .absolute(frame.x as f32, frame.y as f32)
        .size(w, h)
        .radius(look::RADIUS + 4.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_2))
        .shadow(10.0, 32.0, Color::BLACK.alpha(0.5));
    for group in dock.layout().groups() {
        if dock.host_of(group.id).map(|(id, _)| id) != Some(float) {
            continue;
        }
        if let Some(rect) = solution.groups.get(&group.id) {
            out = out.child(group::view(s, group, *rect, (frame.x + rect.x, frame.y + rect.y), Some(float), false, p));
        }
    }
    for divider in dock.dividers() {
        if dock.host_of(divider.split).map(|(id, _)| id) == Some(float) {
            out = out.child(group::divider(s, divider, (0.0, 0.0), p));
        }
    }
    // The grips, over the frame's edge: the corners last so they win where they overlap the edges.
    let grips = [
        (Grip::Left, 0.0, CORNER, EDGE, h - 2.0 * CORNER, Cursor::ResizeColumn),
        (Grip::Right, w - EDGE, CORNER, EDGE, h - 2.0 * CORNER, Cursor::ResizeColumn),
        (Grip::Top, CORNER, 0.0, w - 2.0 * CORNER, EDGE, Cursor::ResizeRow),
        (Grip::Bottom, CORNER, h - EDGE, w - 2.0 * CORNER, EDGE, Cursor::ResizeRow),
        (Grip::TopLeft, 0.0, 0.0, CORNER, CORNER, Cursor::Move),
        (Grip::TopRight, w - CORNER, 0.0, CORNER, CORNER, Cursor::Move),
        (Grip::BottomLeft, 0.0, h - CORNER, CORNER, CORNER, Cursor::Move),
        (Grip::BottomRight, w - CORNER, h - CORNER, CORNER, CORNER, Cursor::Move),
    ];
    for (grip, x, y, gw, gh, cursor) in grips {
        out = out.child(
            el().key(format!("float-{float}-grip-{grip:?}"))
                .absolute(x, y)
                .size(gw.max(0.0), gh.max(0.0))
                .cursor(cursor)
                .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                    // A float being moved or resized follows the pointer on its frame.
                    tx.instant();
                    let [px, py] = drag.window_point().map(f64::from);
                    match drag.phase {
                        Phase::Down => s.dock(DockEvent::FloatPressed { float, grip, x: px, y: py }),
                        Phase::Move => s.dock(DockEvent::PointerMoved { x: px, y: py }),
                        Phase::Up if drag.cancelled() => s.dock(DockEvent::Escape),
                        Phase::Up => s.dock(DockEvent::PointerReleased),
                    }
                }),
        );
    }
    out
}
