//! Properties' menus: a select's options and the target's More menu, opened in the shell's one menu system under what
//! opened them. Choosing is the core's (`Event::Choose`, a registry command); the rows are the model's options and the
//! core's menu entries.

use super::{VALUE, field, well};
use crate::State;
use crate::ui::{SMALL, c, ic, label, msg};
use rune::{El, Tx, el, row, text};
use std::sync::Arc;
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::Event;
use trial_shell::core::inspector::model::{Choice, Row, SelectRow};
use trial_shell::core::menus::{self, AppMenu};
use trial_shell::look::Palette;

/// Which menu is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    More,
    Select(Choice),
}

/// Opens a select's options or the target's More menu in the shell's one menu system, under what opened it.
pub fn toggle(s: &mut State, tx: &mut Tx, open: Open) {
    use crate::shell::popup::{OpenMenu as _, PopupItem, PopupMenu, run};
    field::end(s);
    s.properties_ui.menu = Some(open);
    match open {
        Open::More => {
            let core = s.session.core();
            let entries = menus::application(AppMenu::Edit, &core.menu_facts(), core.presentation());
            let mut commands = Vec::new();
            let menu = PopupMenu::from_entries(&entries, &mut commands);
            tx.open_menu(menu, "target-more", move |s: &mut State, picked, _tx| {
                close(s);
                if let Some(id) = run(&commands, picked) {
                    s.run(id);
                }
            });
        }
        Open::Select(choice) => {
            let Some(model) = s.inspector() else { return };
            let Some(select) = model.sections.iter().find_map(|section| find(&section.rows, choice)) else { return };
            let values: Vec<Arc<str>> = select.options.iter().map(|option| option.value.clone()).collect();
            let menu = PopupMenu::new().items(select.options.iter().enumerate().map(|(index, option)| PopupItem::new(index.to_string(), label(s, &option.label)).enabled(!option.disabled).checked(select.value.as_ref() == Some(&option.value))));
            tx.open_menu(menu, key_of(choice), move |s: &mut State, picked, _tx| {
                close(s);
                if let Some(value) = picked.and_then(|index| index.parse::<usize>().ok()).and_then(|index| values.get(index)) {
                    s.send(Command::Inspector(Event::Choose(choice, value.clone())));
                }
            });
        }
    }
}

fn close(s: &mut State) {
    s.properties_ui.menu = None;
}

fn key_of(choice: Choice) -> &'static str {
    match choice {
        Choice::FigureLayer => "select-figure-layer",
        Choice::SegmentShape => "select-segment-shape",
        Choice::ParallaxPreset => "select-parallax-preset",
        Choice::MovieclipMode => "select-movieclip-mode",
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
        one = one.help(msg(s, &select.description)).focusable(true).on_press_tx(move |s: &mut State, tx: &mut Tx| toggle(s, tx, Open::Select(choice))).on_key(move |s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx| {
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

/// The menus are the shell's (`shell::popup`): nothing of Properties' own is drawn over the window.
pub fn overlay(_s: &State, _p: &Palette) -> Vec<El> {
    Vec::new()
}

/// The open menu's keys are the overlay host's (the shell hands them on).
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut Tx) -> bool {
    false
}

