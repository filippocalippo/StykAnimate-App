//! The command palette (Ctrl+P): every registry command that may run from it, found by its words and keywords, with
//! its shortcut; and the Keyboard shortcuts page (Shift+/), every command's keys by category. Both read the one
//! registry (`CommandId::info`); running a row is `Command::Run`, as a menu row or a button does.

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, SMALL, c, ic, msg};
use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::shortcuts::{Platform, Scope, format_binding};
use trial_shell::look::Palette;

#[derive(Default)]
pub struct Local {
    pub query: TextEdit,
    pub selected: usize,
}

const SHOWN: usize = 12;

pub fn open(s: &mut State) {
    s.shell.palette = Local { query: super::focused_edit(), selected: 0 };
    s.shell.page = super::Page::Palette;
}

fn label(s: &State, id: CommandId) -> String {
    msg(s, &Msg::new(id.info().label))
}

fn hint(id: CommandId) -> String {
    id.info().visible_bindings(Platform::Control, true, &[Scope::Global]).first().map(|binding| format_binding(binding, Platform::Control)).unwrap_or_default()
}

/// The commands that match the query, in the registry's order: every word in the label or a keyword.
fn matches(s: &State) -> Vec<CommandId> {
    let query = s.shell.palette.query.text.to_lowercase();
    CommandId::ALL
        .iter()
        .copied()
        .filter(|id| id.info().palette)
        .filter(|id| {
            let words = format!("{} {}", label(s, *id), id.info().keywords.join(" ")).to_lowercase();
            query.split_whitespace().all(|word| words.contains(word))
        })
        .collect()
}

fn run(s: &mut State, id: CommandId) {
    s.shell.page = super::Page::None;
    s.send(Command::Run(id));
}

pub fn key(s: &mut State, event: &KeyEvent, _tx: &mut Tx) -> bool {
    let found = matches(s);
    match event.key {
        Key::Escape => s.shell.page = super::Page::None,
        Key::Down => s.shell.palette.selected = (s.shell.palette.selected + 1).min(found.len().saturating_sub(1)),
        Key::Up => s.shell.palette.selected = s.shell.palette.selected.saturating_sub(1),
        Key::Enter => {
            if let Some(id) = found.get(s.shell.palette.selected).copied() {
                run(s, id);
            }
        }
        _ => return false,
    }
    true
}

pub fn view(s: &State, p: &Palette) -> El {
    let found = matches(s);
    let selected = s.shell.palette.selected.min(found.len().saturating_sub(1));
    let first = selected.saturating_sub(SHOWN - 1);
    let mut list = col().gap(2.0);
    for (index, id) in found.iter().copied().enumerate().skip(first).take(SHOWN) {
        let on = index == selected;
        let mut line = row().key(format!("palette-row-{index}")).h(36.0).px(10.0).gap(10.0).items_center().radius(9.0)
            .fill(if on { c(p.surface_hover) } else { Color::TRANSPARENT }).hover(c(p.surface_hover))
            .on_press(move |s: &mut State| run(s, id));
        line = line.child(el().size(18.0, 18.0).center().children(id.info().icon.map(|glyph| ic(glyph, 15.0, c(p.text_2)))));
        line = line.child(text(label(s, id)).font(LABEL).color(c(p.text_1)).grow(1.0).truncate());
        let keys = hint(id);
        if !keys.is_empty() {
            line = line.child(text(keys).font(SMALL).color(c(p.text_3)));
        }
        list = list.child(line);
    }
    if found.is_empty() {
        list = list.child(row().h(44.0).px(12.0).items_center().child(text(msg(s, &Msg::new("overlays.palette.empty"))).font(BODY).color(c(p.text_3))));
    }
    let field = row().h(44.0).px(12.0).gap(10.0).items_center().radius(12.0).fill(c(p.surface)).border(1.0, c(p.line_control))
        .child(ic("search", 16.0, c(p.text_3)))
        .child(text_input(&s.shell.palette.query, rune::TextStyle::new(14.0, 450.0)).single_line().placeholder(msg(s, &Msg::new("overlays.palette.placeholder")), c(p.text_placeholder)).on_edit(|s: &mut State| {
            s.shell.palette.selected = 0;
            &mut s.shell.palette.query
        }).grow(1.0));
    el().key("palette-backdrop").absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_backdrop)).on_press(|s: &mut State| s.shell.page = super::Page::None)
        .child(
            col().key("palette").absolute((s.window[0] - 560.0) / 2.0, 96.0).w(560.0).padding(10.0).gap(8.0).radius(18.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(12.0, 40.0, Color::BLACK.alpha(0.35))
                .on_press(|_: &mut State| {})
                .child(field)
                .child(list),
        )
}

/// The Keyboard shortcuts page: every command with keys, by category.
pub fn shortcuts(s: &State, p: &Palette) -> El {
    let mut categories: Vec<(&'static str, Vec<CommandId>)> = Vec::new();
    for id in CommandId::ALL.iter().copied() {
        if hint(id).is_empty() {
            continue;
        }
        let category = id.info().category;
        match categories.iter_mut().find(|(name, _)| *name == category) {
            Some((_, ids)) => ids.push(id),
            None => categories.push((category, vec![id])),
        }
    }
    let mut body = col().gap(18.0);
    for (category, ids) in categories {
        let mut group = col().gap(2.0).child(text(category_name(s, category)).font(SMALL).color(c(p.text_3)));
        for id in ids {
            group = group.child(
                row().h(32.0).px(8.0).gap(10.0).items_center().radius(8.0).hover(c(p.surface_hover))
                    .child(text(label(s, id)).font(LABEL).color(c(p.text_1)).grow(1.0).truncate())
                    .child(row().h(22.0).px(8.0).items_center().radius(6.0).fill(c(p.kbd_bg)).border(1.0, c(p.kbd_line)).child(text(hint(id)).font(SMALL).color(c(p.text_2)))),
            );
        }
        body = body.child(group);
    }
    let card = col().key("shortcuts").w(640.0).h(s.window[1] - 160.0).padding(24.0).gap(16.0).radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(12.0, 40.0, Color::BLACK.alpha(0.35))
        .on_press(|_: &mut State| {})
        .child(row().items_center().child(text(msg(s, &Msg::new("shortcuts.title"))).font(HEAD).color(c(p.text_1)).grow(1.0)).child(close_x(p)))
        .child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).child(body));
    el().key("shortcuts-backdrop").absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_backdrop)).center().on_press(|s: &mut State| s.shell.page = super::Page::None).child(card)
}

fn category_name(s: &State, category: &str) -> String {
    let key = format!("hotkeyCaptions.category.{category}");
    if trial_shell::core::i18n::has(&key) { msg(s, &Msg::owned(key)) } else { category.to_string() }
}

pub fn close_x(p: &Palette) -> El {
    el().key("page-close").size(30.0, 30.0).center().radius(15.0).hover(c(p.surface_hover)).on_press(|s: &mut State| s.shell.page = super::Page::None).child(ic("close", 15.0, c(p.text_2)))
}
