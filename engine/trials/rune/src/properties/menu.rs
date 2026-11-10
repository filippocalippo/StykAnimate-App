//! Properties' menus: a select's options and the target's More menu. Each is a popover drawn over the window, anchored
//! under what opened it; a press outside or Escape closes it. Choosing is the core's (`Event::Choose`, a registry
//! command); the rows are the model's options and the core's menu entries.

use super::{FIELD, RADIUS, VALUE, field, well};
use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, label, msg};
use rune::{Align, El, Side, Tx, col, el, row, text};
use std::sync::Arc;
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::Event;
use trial_shell::core::inspector::model::{Choice, Row, SelectRow};
use trial_shell::core::menus::{self, AppMenu};
use trial_shell::core::overlay::menu::{Entry, RowAction};
use trial_shell::look::Palette;

/// Which menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    More,
    Select(Choice),
}

pub fn toggle(s: &mut State, open: Open) {
    field::end(s);
    let local = &mut s.properties_ui;
    local.menu = if local.menu == Some(open) { None } else { Some(open) };
    local.more = if local.menu == Some(Open::More) {
        let core = s.session.core();
        menus::application(AppMenu::Edit, &core.menu_facts(), core.presentation())
    } else {
        Vec::new()
    };
}

fn close(s: &mut State) {
    s.properties_ui.menu = None;
    s.properties_ui.more.clear();
}

fn key_of(choice: Choice) -> &'static str {
    match choice {
        Choice::FigureLayer => "select-figure-layer",
        Choice::SegmentShape => "select-segment-shape",
    }
}

/// A select (`.ui-select`): its label, the chosen option's words and a chevron; pressing it opens its options.
pub fn select(s: &State, select: &SelectRow, _key: &str, p: &Palette) -> El {
    let choice = select.choice;
    let shown = select.value.as_ref().and_then(|value| select.options.iter().find(|option| option.value == *value)).map(|option| label(s, &option.label));
    let placeholder = shown.is_none();
    let words = shown.or_else(|| select.placeholder.as_ref().map(|placeholder| msg(s, placeholder))).unwrap_or_else(|| "—".to_string());
    let open = s.properties_ui.menu == Some(Open::Select(choice));
    let mut one = well(key_of(choice).to_string(), open, select.disabled, p);
    if !select.bare {
        one = one.child(text(msg(s, &select.label)).font(SMALL).color(c(p.text_3)));
    }
    one = one
        .child(text(words).font(VALUE).color(if placeholder { c(p.text_3) } else { c(p.text_1) }).truncate())
        .child(el().grow(1.0))
        .child(ic("chevron-down", 14.0, c(p.text_3)));
    if !select.disabled {
        one = one.help(msg(s, &select.description)).focusable(true).on_press(move |s: &mut State| toggle(s, Open::Select(choice))).on_key(move |s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx| {
            let step = match event.key {
                rune::Key::Up => -1,
                rune::Key::Down => 1,
                _ => return false,
            };
            s.send(Command::Inspector(Event::ChooseStep(choice, step)));
            true
        });
    }
    row().w_full().child(one)
}

fn find(rows: &[Row], choice: Choice) -> Option<&SelectRow> {
    rows.iter().find_map(|row| match row {
        Row::Select(select) if select.choice == choice => Some(select),
        Row::Grid { rows, .. } | Row::Group { rows, .. } => find(rows, choice),
        _ => None,
    })
}

fn popover(key: &str, anchor: &str, width: f32, p: &Palette) -> El {
    col().key(key.to_string())
        .anchored(anchor.to_string(), Side::Bottom, Align::Start, 4.0)
        .w(width)
        .padding(4.0)
        .gap(1.0)
        .radius(16.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_2))
        .shadow(8.0, 24.0, rune::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.35 })
        .modal(true, close)
}

fn option_row(key: String, words: String, checked: bool, disabled: bool, icon: Option<&str>, danger: bool, p: &Palette) -> El {
    let ink = if disabled { c(p.text_disabled) } else if danger { c(p.danger_text) } else { c(p.text_1) };
    let mut one = row().key(key).w_full().h(FIELD - 4.0).px(10.0).gap(8.0).items_center().radius(8.0);
    if let Some(name) = icon {
        one = one.child(ic(name, 16.0, if disabled { c(p.text_disabled) } else { c(p.text_2) }));
    }
    one = one.child(text(words).font(LABEL).color(ink).truncate()).child(el().grow(1.0));
    if checked {
        one = one.child(ic("check", 14.0, c(p.accent)));
    }
    if !disabled {
        one = one.hover(c(p.surface_hover));
    }
    one
}

pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    match s.properties_ui.menu {
        Some(Open::Select(choice)) => {
            let Some(model) = s.inspector() else { return Vec::new() };
            let Some(select) = model.sections.iter().find_map(|section| find(&section.rows, choice)) else { return Vec::new() };
            let width = (super::width(s) - 2.0 * super::SIDE).max(160.0);
            let rows = select.options.iter().enumerate().map(|(index, option)| {
                let value: Arc<str> = option.value.clone();
                let checked = select.value.as_ref() == Some(&option.value);
                let mut one = option_row(format!("option-{index}"), label(s, &option.label), checked, option.disabled, None, false, p);
                if !option.disabled {
                    one = one.on_press(move |s: &mut State| {
                        close(s);
                        s.send(Command::Inspector(Event::Choose(choice, value.clone())));
                    });
                }
                one
            });
            vec![popover("select-menu", key_of(choice), width, p).children(rows)]
        }
        Some(Open::More) => {
            let rows = s.properties_ui.more.iter().enumerate().filter_map(|(index, entry)| match entry {
                Entry::Separator => Some(el().w_full().h(1.0).my(4.0).fill(c(p.line_1))),
                Entry::Label(words) => Some(row().w_full().h(24.0).px(10.0).items_center().child(text(words.clone()).font(SMALL).color(c(p.text_3)))),
                Entry::Item(item) if item.hidden => None,
                Entry::Item(item) => {
                    let mut one = option_row(format!("more-{index}"), item.label.clone(), item.checked == Some(true), item.disabled, item.icon.as_deref(), item.danger, p);
                    if let (RowAction::Command(id), false) = (&item.action, item.disabled) {
                        let id = *id;
                        one = one.on_press(move |s: &mut State| {
                            close(s);
                            s.run(id);
                        });
                    }
                    Some(one)
                }
            });
            vec![popover("more-menu", "target-more", 220.0, p).anchored("target-more", Side::Bottom, Align::End, 4.0).children(rows)]
        }
        None => Vec::new(),
    }
}

/// Escape closes an open menu.
pub fn key(s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx) -> bool {
    if s.properties_ui.menu.is_some() && matches!(event.key, rune::Key::Escape) {
        close(s);
        return true;
    }
    false
}

#[allow(dead_code)]
const _: f32 = RADIUS;
