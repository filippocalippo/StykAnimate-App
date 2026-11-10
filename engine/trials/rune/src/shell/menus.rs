//! The menus the core's overlay host holds open: the mark's StykAnimate menu and its submenus, a tab's menu, Home's
//! project menus. Their rows, focus, hover delay and keys are the core's; this places each menu with the core's own
//! placement (`overlay::menu::Menu::place`) and reports where its rows are drawn, so a submenu opens beside its row.
//! Nothing moves: a menu is there on the frame it opens, as the reference pictures show it (no fade, no slide).

use crate::State;
use crate::ui::{BODY, LABEL, c, ic};
use rune::{Color, El, Tx, col, el, row, text};
use trial_shell::core::commands::Command;
use trial_shell::core::focus::FocusId;
use trial_shell::core::overlay::host::{Event as OverlayEvent, OpenMenu, row_id};
use trial_shell::core::overlay::menu::{Entry, Menu};
use trial_shell::core::overlay::placement::Size;
use trial_shell::core::shell::ids;
use trial_shell::look::Palette;

const ROW: f64 = 32.0;
const SEPARATOR: f64 = 9.0;
const HEADING: f64 = 28.0;
const PAD: f64 = 6.0;

/// One placed menu: where it is, and where each of its items is (by item index).
pub struct Placed {
    pub id: u64,
    pub rect: [f64; 4],
    pub rows: Vec<(usize, [f64; 4])>,
}

fn width_of(menu: &OpenMenu) -> f64 {
    let mut widest: f64 = 0.0;
    let mut index = 0;
    for entry in menu.entries() {
        if let Entry::Item(item) = entry {
            let hint = menu.hint(index).text.chars().count() as f64 * 6.6;
            let words = item.label.chars().count() as f64 * 7.3;
            widest = widest.max(words + if hint > 0.0 { hint + 28.0 } else { 0.0 } + if item.submenu.is_some() { 20.0 } else { 0.0 });
            index += 1;
        }
    }
    (widest + 70.0).clamp(200.0, 420.0)
}

/// Every open menu, placed in a window of `viewport`. A submenu is placed from its parent's row as drawn.
pub fn place(s: &State) -> Vec<Placed> {
    let core = s.session.core();
    let viewport = Size { width: f64::from(s.window[0].max(1.0)), height: f64::from(s.window[1].max(1.0)) };
    let mut placed: Vec<Placed> = Vec::new();
    for menu in core.overlays().menus() {
        let width = width_of(menu);
        let height = menu.entries().iter().map(|entry| match entry {
            Entry::Separator => SEPARATOR,
            Entry::Label(_) => HEADING,
            Entry::Item(_) => ROW,
        }).sum::<f64>() + PAD * 2.0;
        // A submenu's anchor is its parent's row as this file drew it, not what the host remembered.
        let anchor = match (menu.parent(), menu.from_row()) {
            (Some(parent), Some(row)) => placed.iter().find(|p| p.id == parent).and_then(|p| p.rows.iter().find(|(index, _)| *index == row)).map(|(_, [x, y, w, h])| trial_shell::core::overlay::menu::Anchor::Submenu(trial_shell::core::overlay::placement::Rect { x: *x, y: *y, width: *w, height: *h })).unwrap_or(menu.anchor()),
            _ => menu.anchor(),
        };
        let at = Menu::place(anchor, Size { width, height }, viewport, f64::from(crate::band::HEIGHT) - 8.0, menu.rtl());
        let (x, mut y) = (at.rect.x, at.rect.y + PAD);
        let mut rows = Vec::new();
        let mut index = 0;
        for entry in menu.entries() {
            match entry {
                Entry::Separator => y += SEPARATOR,
                Entry::Label(_) => y += HEADING,
                Entry::Item(_) => {
                    rows.push((index, [x + PAD, y, width - PAD * 2.0, ROW]));
                    index += 1;
                    y += ROW;
                }
            }
        }
        placed.push(Placed { id: menu.id(), rect: [x, at.rect.y, width, height.min(at.max_height.unwrap_or(height))], rows });
    }
    placed
}

/// What the overlay host places menus from: the mark and every drawn row.
pub fn bounds(s: &State) -> Vec<(FocusId, [f64; 4])> {
    let mut out = Vec::new();
    for item in &s.session.host().shell().layout().items {
        if item.item == trial_shell::core::shell::band::Item::Mark {
            let f = item.frame;
            out.push((ids::MARK, [f64::from(f.x), f64::from(f.y), f64::from(f.width), f64::from(f.height)]));
        }
    }
    for menu in place(s) {
        for (index, rect) in menu.rows {
            out.push((row_id(menu.id, index), rect));
        }
    }
    out
}

fn send(s: &mut State, event: OverlayEvent) {
    let now = s.session.now();
    s.send(Command::Overlay { event, now });
}

pub fn view(s: &State, p: &Palette) -> Vec<El> {
    let core = s.session.core();
    let menus = core.overlays().menus();
    if menus.is_empty() {
        return Vec::new();
    }
    let focused = core.focus().focused();
    let keyed = core.focus().focus_visible();
    let mut out = Vec::new();
    // A press anywhere outside the menus closes them, as a click outside a menu does today; the press goes no further.
    out.push(el().key("menu-outside").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| {
        let press = s.session.core().overlays().press_sequence();
        send(s, OverlayEvent::Pointer { pressed: true, inside: false, anchor: None, press });
        send(s, OverlayEvent::Pointer { pressed: false, inside: false, anchor: None, press });
    }));
    for (menu, at) in menus.iter().zip(place(s)) {
        let id = menu.id();
        let mut list = col().key(format!("menu-{id}")).absolute(at.rect[0] as f32, at.rect[1] as f32).w(at.rect[2] as f32).py(PAD as f32).radius(14.0)
            .fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(10.0, 32.0, Color::BLACK.alpha(0.32));
        let mut index = 0;
        for entry in menu.entries() {
            match entry {
                Entry::Separator => list = list.child(el().h(SEPARATOR as f32).w_full().center().child(el().h(1.0).w_full().mx(10.0).fill(c(p.line_1)))),
                Entry::Label(words) => list = list.child(row().h(HEADING as f32).px(14.0).items_center().child(text(words.clone()).font(BODY).color(c(p.text_3)))),
                Entry::Item(item) => {
                    let row_index = index;
                    index += 1;
                    // The pointer lights the row it is over; the keys light the current row (a pointer-opened menu shows none until a key).
                    let on = menu.hovered() == Some(row_index) || (keyed && (focused == Some(row_id(id, row_index)) || menu.current() == Some(row_index)));
                    let ink = if item.disabled { c(p.text_disabled) } else if item.danger { c(p.danger_text) } else { c(p.text_1) };
                    let mut one = row().key(format!("menu-{id}-row-{row_index}")).h(ROW as f32).mx(PAD as f32).px(10.0).gap(10.0).items_center().radius(8.0)
                        .fill(if on && !item.disabled { c(p.surface_hover) } else { Color::TRANSPARENT })
                        .on_hover_change(move |s: &mut State, over: bool, _tx: &mut Tx| {
                            if over {
                                send(s, OverlayEvent::Hover { menu: id, index: row_index });
                            } else {
                                send(s, OverlayEvent::Leave { menu: Some(id), row: Some(row_index) });
                            }
                        })
                        .on_press(move |s: &mut State| send(s, OverlayEvent::Press { menu: id, index: row_index }));
                    let glyph = match (&item.checked, &item.icon) {
                        (Some(true), _) => Some("check".to_string()),
                        (Some(false), _) => None,
                        (None, icon) => icon.clone(),
                    };
                    one = one.child(el().size(16.0, 16.0).center().children(glyph.map(|glyph| ic(&glyph, 15.0, if item.disabled { c(p.text_disabled) } else { c(p.text_2) }))));
                    one = one.child(text(item.label.clone()).font(LABEL).color(ink).grow(1.0).truncate());
                    let hint = &menu.hint(row_index).text;
                    if !hint.is_empty() {
                        one = one.child(text(hint.clone()).font(BODY).color(c(p.text_3)));
                    }
                    if item.submenu.is_some() {
                        one = one.child(ic("chevron-right", 13.0, c(p.text_2)));
                    }
                    list = list.child(one);
                }
            }
        }
        out.push(list);
    }
    out
}
