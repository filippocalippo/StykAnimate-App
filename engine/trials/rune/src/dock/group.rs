//! One group of panels (its header and its body), a folded group's strip, and a divider.

use super::{icon_of, menu, title};
use crate::State;
use crate::ui::{BODY, LABEL, c, ic};
use crate::{properties, stage, timeline};
use rune::{Color, Cursor, Drag, El, Key, KeyEvent, Phase, PointerButton, Tx, el, row, text};
use trial_shell::core::dock::Event as DockEvent;
use trial_shell::core::layout::{Axis, Divider, FloatId, Rect, TabGroup, tab_cells, tab_widths};
use trial_shell::look::{self, Palette};

/// The header every group has, in points (the model's own measure).
pub const HEADER: f32 = 40.0;

/// A group at `rect` (in its parent's coordinates); `origin` is its top-left in the window, `host` the float it is
/// drawn in, `flyout` whether it is open from its strip (it then carries the pin).
pub fn view(s: &State, group: &TabGroup, rect: Rect, origin: (f64, f64), host: Option<FloatId>, flyout: bool, p: &Palette) -> El {
    let id = group.id;
    let active = group.tabs.get(group.active).map(|tab| tab.kind.as_str()).unwrap_or("");
    let (w, h) = (rect.w as f32, rect.h as f32);
    let own_header = group.tabs.len() == 1 && matches!(active, "stage" | "timeline");
    // The pin expands a group the person collapsed; a group the window's width folds has nothing to expand to.
    let pin = flyout && group.collapsed;
    let mut panel = el().key(format!("group-{id}")).absolute(rect.x as f32, rect.y as f32).size(w, h).radius(look::RADIUS).fill(c(p.surface)).clip_rounded(look::RADIUS);
    // Every panel but the stage is drawn from a raster of itself on the frames where nothing in it changed (a
    // picture arriving, a pan, playback between two frames of the animation): Rune paints none of its elements then.
    // The stage's picture is the compositor's and changes on those very frames; the timeline holds the live playhead
    // (a raster with a live value inside is never reused), so its own parts are cached instead (`timeline::sheet`).
    // Properties shows the selection's values at the frame on show: while playing they change on every frame, and a
    // raster made again on every frame costs more than drawing the panel.
    let changing = active == "properties" && s.session.core().timeline().playing();
    if active != "stage" && active != "timeline" && !changing {
        panel = panel.cache();
    }

    // The header: dragging its empty part moves the whole group (or the float it is in); a right click opens the panel
    // menu. The stage and the timeline draw their own header when they are alone in their group.
    let header_drag = move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
        let [x, y] = drag.window_point().map(f64::from);
        super::shift(s, tx);
        // What the pointer steers follows it on its frame; the drop settles on the default springs.
        if drag.phase != Phase::Up {
            tx.instant();
        }
        match (drag.phase, host) {
            (Phase::Down, Some(float)) => s.dock(DockEvent::FloatPressed { float, grip: trial_shell::core::dock::Grip::Move, x, y }),
            (Phase::Down, None) => s.dock(DockEvent::HeaderPressed { group: id, tab: None, x, y }),
            (Phase::Move, _) => s.dock(DockEvent::PointerMoved { x, y }),
            (Phase::Up, _) if drag.cancelled() => s.dock(DockEvent::Escape),
            (Phase::Up, _) => s.dock(DockEvent::PointerReleased),
        }
    };
    let mut header = el()
        .key(format!("header-{id}"))
        .absolute(0.0, 0.0)
        .size(w, HEADER)
        .focusable(true)
        .on_drag(header_drag)
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| menu::panel_menu(s, tx, id, None, (press.x, press.y)));
    if own_header {
        header = header.child(match active {
            "stage" => stage::header(s, p),
            _ => timeline::header(s, p),
        });
        if pin {
            header = header.child(el().absolute(w - 42.0, 5.0).child(small_button(format!("pin-{id}"), "pin", p).fill(c(p.surface)).on_press(move |s: &mut State| s.dock(DockEvent::Pin(id)))));
        }
    } else {
        header = header.child(tabs(s, group, origin, w, p));
        // At the right: dock back (a float), the pin (a flyout), and the panel menu.
        let mut tools = row().absolute(w - 12.0 - 30.0 * (1.0 + f32::from(host.is_some()) + f32::from(pin)), 5.0).h(30.0).gap(0.0).items_center();
        if let Some(float) = host {
            tools = tools.child(small_button(format!("dock-back-{id}"), "dock", p).on_press(move |s: &mut State| s.dock(DockEvent::DockBack(float))));
        }
        if pin {
            tools = tools.child(small_button(format!("pin-{id}"), "pin", p).on_press(move |s: &mut State| s.dock(DockEvent::Pin(id))));
        }
        tools = tools.child(small_button(format!("menu-{id}"), "more", p).on_press_tx(move |s: &mut State, tx: &mut Tx| menu::panel_menu(s, tx, id, Some(format!("menu-{id}")), (0.0, 0.0))));
        header = header.child(tools);
    }
    // The header is drawn over the body: a zoomed artboard never covers it. (A clip of its own would move the stage's
    // picture into an offscreen layer of another format; the group's rounded clip bounds it.)
    let body = el().key(format!("body-{id}")).absolute(0.0, HEADER).size(w, (h - HEADER).max(0.0)).focusable(true);
    let body_origin = [origin.0 as f32, origin.1 as f32 + HEADER];
    panel = panel.child(match active {
        "stage" => stage::body(s, body, body_origin, p),
        "properties" => properties::body(s, body, p),
        "vfx" => crate::vfx::body(s, body, p),
        "library" => crate::library::body(s, body, p),
        "structure" => crate::build::structure(s, body, p),
        "timeline" => timeline::body(s, body, [w, (h - HEADER).max(0.0)], p),
        kind if kind.starts_with("dev.") => crate::devtools::panel(s, kind, body, p),
        other => body.center().child(text(title(s, other)).font(BODY).color(c(p.text_3))),
    });
    panel.child(header)
}

fn small_button(key: String, glyph: &str, p: &Palette) -> El {
    el().key(key).size(30.0, 30.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic(glyph, 15.0, c(p.text_2)))
}

/// The tab track: a pill on the well with the shown tab's thumb, in the cells the model inserts dragged tabs by.
fn tabs(s: &State, group: &TabGroup, origin: (f64, f64), w: f32, p: &Palette) -> El {
    let id = group.id;
    let header = Rect { x: origin.0, y: origin.1, w: f64::from(w), h: f64::from(HEADER) };
    let cells = tab_cells(header, &tab_widths(s.session.core().dock().tab_widths(id), group.tabs.len()));
    let Some(last) = cells.last() else { return el() };
    let dragged = s.session.core().dock().drag().map(|drag| drag.source);
    let left = (cells[0].x - origin.0) as f32;
    let track_w = (last.x + last.w - cells[0].x) as f32 + 6.0;
    let mut track = el().absolute(left - 3.0, (cells[0].y - origin.1) as f32 - 3.0).size(track_w, cells[0].h as f32 + 6.0).radius(18.0).fill(c(p.surface_well));
    for (index, (panel, cell)) in group.tabs.iter().zip(&cells).enumerate() {
        let on = index == group.active;
        let words = title(s, &panel.kind);
        let mut tab = row()
            .key(format!("tab-{id}-{index}"))
            .absolute((cell.x - cells[0].x) as f32 + 3.0, 3.0)
            .size(cell.w as f32, cell.h as f32)
            .pl(12.0)
            .pr(if group.tabs.len() > 1 { 4.0 } else { 12.0 })
            .gap(2.0)
            .items_center()
            .radius(cell.h as f32 / 2.0)
            .focusable(true)
            .pointer_buttons([PointerButton::Middle])
            .fill(if on { c(p.control_mode_thumb) } else { Color::TRANSPARENT })
            .hover(if on { c(p.control_mode_thumb) } else { c(p.control_soft_hover) })
            .child(el().grow(1.0).child(text(words).font(LABEL).color(if on { c(p.on_control_mode_thumb) } else { c(p.text_2) }).truncate()));
        if dragged.as_ref() == Some(panel) {
            tab = tab.opacity(0.4);
        }
        // The x sits in the tab's right padding: shown on the tab in front.
        if group.tabs.len() > 1 {
            let closing = panel.clone();
            let x = el().key(format!("tab-close-{id}-{index}")).size(18.0, 18.0).radius(9.0).center();
            tab = tab.child(if on { x.hover(c(p.control_soft_hover)).on_press(move |s: &mut State| s.dock(DockEvent::Close(closing.clone()))).child(ic("close", 11.0, c(p.text_3))) } else { x });
        }
        let panel = panel.clone();
        tab = tab
            .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                // The middle button closes, on its release.
                if tx.button() == PointerButton::Middle {
                    if drag.phase == Phase::Up && !drag.cancelled() {
                        s.dock(DockEvent::Close(panel.clone()));
                    }
                    return;
                }
                let [x, y] = drag.window_point().map(f64::from);
                super::shift(s, tx);
                if drag.phase != Phase::Up {
                    tx.instant();
                }
                match drag.phase {
                    Phase::Down => s.dock(DockEvent::HeaderPressed { group: id, tab: Some(index), x, y }),
                    Phase::Move => s.dock(DockEvent::PointerMoved { x, y }),
                    Phase::Up if drag.cancelled() => s.dock(DockEvent::Escape),
                    Phase::Up => {
                        s.dock(DockEvent::PointerReleased);
                        // A press that never became a drag is a click: the model swallows it after a drag.
                        s.dock(DockEvent::TabSelected { group: id, index });
                        s.dock_ui.focused = Some(panel.clone());
                    }
                }
            })
            .on_key(move |s: &mut State, event: &KeyEvent, _tx: &mut Tx| match event.key {
                Key::Left if index > 0 => {
                    s.dock(DockEvent::TabSelected { group: id, index: index - 1 });
                    true
                }
                Key::Right => {
                    s.dock(DockEvent::TabSelected { group: id, index: index + 1 });
                    true
                }
                _ => false,
            });
        track = track.child(tab);
    }
    track
}

/// A folded group: a column of its panels' icons at the window's edge. An icon opens the panel as a flyout; dragging
/// it moves the panel like a tab.
pub fn strip(s: &State, group: &TabGroup, rect: Rect, p: &Palette) -> El {
    let id = group.id;
    let open = s.session.core().dock().open() == Some(id);
    // A strip at the left or right edge is a column; at the top or bottom, a row.
    let across = rect.w > rect.h;
    let line = if across { rune::row().px(6.0).justify_center() } else { rune::col().py(6.0) };
    let mut column = line.key(format!("strip-{id}")).absolute(rect.x as f32, rect.y as f32).size(rect.w as f32, rect.h as f32).gap(2.0).items_center().radius(look::RADIUS).fill(c(p.surface));
    for (index, panel) in group.tabs.iter().enumerate() {
        let on = open && index == group.active;
        column = column.child(
            el().key(format!("strip-{id}-{index}"))
                .size(32.0, 32.0)
                .radius(8.0)
                .center()
                .focusable(true)
                .help(title(s, &panel.kind))
                .fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT })
                .hover(c(p.surface_hover))
                .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                    let [x, y] = drag.window_point().map(f64::from);
                    super::shift(s, tx);
                    if drag.phase != Phase::Up {
                        tx.instant();
                    }
                    match drag.phase {
                        Phase::Down => s.dock(DockEvent::HeaderPressed { group: id, tab: Some(index), x, y }),
                        Phase::Move => s.dock(DockEvent::PointerMoved { x, y }),
                        Phase::Up if drag.cancelled() => s.dock(DockEvent::Escape),
                        Phase::Up => {
                            s.dock(DockEvent::PointerReleased);
                            if drag.dx.hypot(drag.dy) < 4.0 {
                                s.dock(DockEvent::Open { group: id, tab: index });
                            }
                        }
                    }
                })
                .child(ic(icon_of(&panel.kind), 17.0, if on { c(p.accent_text) } else { c(p.text_2) })),
        );
    }
    column
}

/// A divider between two groups. It drags; a double click resets it (the model counts the presses); focused, the
/// arrows move it 12 points (Shift 40), Home or Enter reset it and End makes the first side as large as it goes.
pub fn divider(s: &State, divider: &Divider, offset: (f64, f64), p: &Palette) -> El {
    let (split, index) = (divider.split, divider.index);
    let horizontal = divider.axis == Axis::Horizontal;
    let rect = divider.rect;
    let held = s.session.core().dock().resizing() == Some((split, index));
    el().key(format!("divider-{split}-{index}"))
        .absolute((rect.x + offset.0) as f32, (rect.y + offset.1) as f32)
        .size(rect.w as f32, rect.h as f32)
        .cursor(if horizontal { Cursor::ResizeColumn } else { Cursor::ResizeRow })
        .center()
        .focusable(true)
        .child(el().size(if horizontal { 2.0 } else { 36.0 }, if horizontal { 36.0 } else { 2.0 }).radius(1.0).fill(if held { c(p.accent) } else { Color::TRANSPARENT }).hover(c(p.accent)))
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            // A divider and the panels it resizes follow the pointer on its frame, the release too.
            tx.instant();
            match drag.phase {
                Phase::Down => s.dock(DockEvent::DividerPressed { split, index }),
                Phase::Move => s.dock(DockEvent::DividerMoved(f64::from(if horizontal { drag.dx } else { drag.dy }))),
                Phase::Up if drag.cancelled() => s.dock(DockEvent::Escape),
                Phase::Up => s.dock(DockEvent::DividerReleased),
            }
        })
        .on_key(move |s: &mut State, event: &KeyEvent, tx: &mut Tx| {
            tx.instant();
            let shift = event.mods.shift;
            match (&event.key, horizontal) {
                (Key::Left, true) | (Key::Up, false) => s.dock(DockEvent::DividerStep { split, index, direction: -1, shift }),
                (Key::Right, true) | (Key::Down, false) => s.dock(DockEvent::DividerStep { split, index, direction: 1, shift }),
                (Key::Home | Key::Enter, _) => s.dock(DockEvent::DividerReset { split, index }),
                (Key::End, _) => s.dock(DockEvent::DividerLargest { split, index }),
                (Key::Escape, _) => s.dock(DockEvent::Escape),
                _ => return false,
            }
            true
        })
}
