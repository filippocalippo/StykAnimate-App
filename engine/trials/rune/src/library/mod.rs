//! The Library panel, drawn from the core's model (`styk_core::library::Model`): the source switch, the search with
//! the Show choice and the options, where you are (the breadcrumb, the count, New folder), the cards as one virtualised
//! grid with the engine's thumbnails, the empty states, and the foot with the status line and Add selection; the New
//! folder, Move and Remove dialogs over the window. Every card, name, picture and state is the model's. Thumbnails are
//! rendered by the engine off this thread; the view only uploads the pictures it shows, keyed by picture.

use crate::State;
use crate::properties::{FIELD, VALUE, well};
use crate::ui::{LABEL, SMALL, c, ic, icon_button, label, msg, segmented};
use rune::{Color, Cursor, Drag, El, GrowthSpec, Phase, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::layout::Rect;
use trial_shell::core::library::model::{Card, Dialog, Kind, Matte, Picture, Thumbnail};
use trial_shell::core::library::{Destination, EmptyAction, Event, Filter, Source};
use trial_shell::look::Palette;

/// Space above the grid inside the panel's body: the head (source, tools, location).
const HEAD: f32 = 128.0;
/// The foot (status and Add selection).
const FOOT: f32 = 52.0;
const SIDE: f32 = 16.0;

fn send(s: &mut State, event: Event) {
    s.send(Command::Library(event));
}

fn matte(matte: Matte, p: &Palette) -> Color {
    match matte {
        Matte::Light => Color::WHITE,
        Matte::Neutral => c(p.surface_sunken),
        Matte::Dark => c(p.surface_inverse),
    }
}

/// The toolkit's copy of an engine picture, uploaded once per picture.
fn pixels(s: &State, picture: &Arc<Picture>) -> rune::Pixels {
    let mut cache = s.library_ui.pictures.borrow_mut();
    // Bounded: the core keeps at most 160 posters, plus a playing frame and the ghost.
    if cache.len() > 256 {
        cache.clear();
    }
    cache
        .entry(picture.id)
        .or_insert_with(|| {
            let pixels = rune::Pixels::new();
            pixels.set(picture.width, picture.height, picture.rgba.to_vec());
            pixels
        })
        .clone()
}

fn card_view(s: &State, card: &Card, width: f32, height: f32, p: &Palette) -> El {
    let id = card.id;
    let mut picture = el().w(width).h(width * 0.75).radius(10.0).clip_rounded(10.0).center();
    match (&card.playing, &card.thumbnail) {
        (Some(playing), _) => {
            picture = picture.fill(matte(playing.matte, p)).pixels(&pixels(s, &playing.frame))
                .child(el().absolute(0.0, width * 0.75 - 3.0).h(3.0).w(width * playing.progress).fill(c(p.accent)));
        }
        (None, Thumbnail::Ready { picture: poster, matte: tone }) => picture = picture.fill(matte(*tone, p)).pixels(&pixels(s, poster)),
        (None, Thumbnail::Folder) => picture = picture.fill(c(p.tint_library_soft)).child(ic("folder", 28.0, c(p.tint_library_ink))),
        (None, Thumbnail::Loading) => picture = picture.fill(c(p.surface_sunken)),
        (None, Thumbnail::Unavailable) => picture = picture.fill(c(p.surface_sunken)).child(ic("person", 24.0, c(p.text_3))),
    }
    if let Some(badge) = card.badge {
        let glyph = match badge {
            trial_shell::core::library::model::Badge::Clip => "play",
            trial_shell::core::library::model::Badge::Set => "duplicate",
        };
        picture = picture.child(el().absolute(6.0, 6.0).size(20.0, 20.0).radius(6.0).fill(Color { a: 0.55, ..Color::BLACK }).center().child(ic(glyph, 12.0, Color::WHITE)));
    }
    let mut info = row().w(width).h(height - width * 0.75).gap(4.0).items_center();
    let renaming = card.renaming && s.library_ui.renaming.is_some();
    if renaming {
        let edit = s.library_ui.renaming.clone().unwrap_or_default();
        info = info.child(
            text_input(&edit, VALUE).key(format!("library-rename-{}", id.0)).single_line().grow(1.0).min_w(0.0).px(4.0).radius(6.0).fill(c(p.surface)).border(1.5, c(p.accent_line)).color(c(p.text_1)).caret(c(p.accent), c(p.text_selection))
                .on_edit(|s: &mut State| -> &mut TextEdit { let local = &mut s.library_ui; local.renaming.get_or_insert_with(TextEdit::default) })
                .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| match event.key {
                    rune::Key::Enter => {
                        rename_flush(s);
                        s.library_ui.renaming = None;
                        send(s, Event::RenameCommit);
                        tx.blur();
                        true
                    }
                    rune::Key::Escape => {
                        s.library_ui.renaming = None;
                        send(s, Event::RenameCancel);
                        tx.blur();
                        true
                    }
                    _ => false,
                }),
        );
    } else {
        info = info.child(text(label(s, &card.name)).font(LABEL).color(c(p.text_1)).truncate()).child(el().grow(1.0));
        info = info.child(
            el().key(format!("library-more-{}", id.0)).size(22.0, 22.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic("more", 14.0, c(p.text_3))).help(msg(s, &card.more))
                .on_press(move |s: &mut State| { let anchor = pressed(s, 22.0); send(s, Event::More { item: id, anchor }) }),
        );
    }
    let mut one = col().key(format!("library-card-{}", id.0)).w(width).h(height).gap(0.0).radius(12.0).help(msg(s, &card.tooltip)).child(picture).child(info);
    if card.selected {
        one = one.border(2.0, c(p.accent));
    }
    if card.drop_target {
        one = one.fill(c(p.accent_soft));
    }
    if card.dragging {
        one = one.opacity(0.4);
    }
    // A press selects; a drag carries the item (onto a folder, a crumb or the stage) following the pointer with no
    // spring; a double press opens a folder or adds the asset at the scene's centre.
    one.on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| send(s, Event::Hover(inside.then_some(id))))
        .on_double_press(move |s: &mut State| send(s, Event::Activate(id)))
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let at = window_point(s, id, drag);
            match drag.phase {
                Phase::Down => {
                    send(s, Event::Select(id));
                    send(s, Event::Press { item: id, at });
                }
                Phase::Move => {
                    let over = destination(s, at);
                    send(s, Event::Drag { at, over });
                }
                Phase::Up if drag.cancelled() => send(s, Event::CancelDrag),
                Phase::Up => {
                    let over = destination(s, at);
                    send(s, Event::Release { at, over });
                }
            }
        })
}

fn rename_flush(s: &mut State) {
    if let Some(edit) = &s.library_ui.renaming {
        let words = edit.text.clone();
        send(s, Event::RenameInput(words));
    }
}

/// Where the pointer of a card's drag is, in window points: the card's place in the grid, the grid's place in the window.
fn window_point(s: &State, id: trial_shell::core::library::ItemId, drag: &Drag) -> [f64; 2] {
    let model = s.session.core().library().model();
    let at = model.cards.iter().position(|card| card.id == id).and_then(|index| model.grid.rects.get(index)).copied().unwrap_or_default();
    let (origin, offset) = (s.library_ui.origin.get(), s.library_ui.scroll.get());
    [origin[0] as f64 + at.x + f64::from(drag.start_x + drag.dx), origin[1] as f64 + at.y - f64::from(offset) + f64::from(drag.start_y + drag.dy)]
}

/// What a dragged item is over: a folder card, or the stage.
fn destination(s: &State, at: [f64; 2]) -> Destination {
    let model = s.session.core().library().model();
    let (origin, offset) = (s.library_ui.origin.get(), s.library_ui.scroll.get());
    let local = [at[0] - origin[0] as f64, at[1] - origin[1] as f64 + f64::from(offset)];
    for (card, rect) in model.cards.iter().zip(&model.grid.rects) {
        if card.kind == Kind::Folder && local[0] >= rect.x && local[0] < rect.x + rect.w && local[1] >= rect.y && local[1] < rect.y + rect.h {
            return Destination::Folder(card.id);
        }
    }
    let dock = s.session.core().dock();
    let stage = dock.layout().groups().iter().find(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "stage")).and_then(|group| dock.solution().groups.get(&group.id).copied());
    match stage {
        Some(rect) if at[0] >= rect.x && at[0] < rect.x + rect.w && at[1] >= rect.y && at[1] < rect.y + rect.h => Destination::Stage,
        _ => Destination::None,
    }
}

fn head(s: &State, p: &Palette) -> El {
    let model = s.session.core().library().model();
    let labels = [msg(s, &Msg::new("userLibrary.myLibrary")), msg(s, &Msg::new("userLibrary.communityLibrary"))];
    let chosen = usize::from(model.source == Source::Community);
    let community = model.community;
    let width = ((crate::properties::width(s) - 2.0 * SIDE - 6.0) / 2.0).floor();
    let switch = segmented("library-source", &labels, chosen, width, 30.0, None, p, move |s, index| {
        if index == 0 || community {
            send(s, Event::Source(if index == 0 { Source::Mine } else { Source::Community }));
        }
    });
    let typing = s.library_ui.search.is_some();
    let mut search = well("library-search".to_string(), typing, false, p).h(32.0).child(ic("search", 14.0, c(p.text_3)));
    if typing {
        let edit = s.library_ui.search.clone().unwrap_or_default();
        search = search.child(
            text_input(&edit, VALUE).key("library-search-input").single_line().grow(1.0).min_w(0.0).color(c(p.text_1)).caret(c(p.accent), c(p.text_selection))
                .on_edit(|s: &mut State| -> &mut TextEdit { s.library_ui.search.get_or_insert_with(TextEdit::default) })
                .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| {
                    if matches!(event.key, rune::Key::Escape | rune::Key::Enter) {
                        if matches!(event.key, rune::Key::Escape) {
                            s.library_ui.search = None;
                            send(s, Event::Search(String::new()));
                        }
                        tx.blur();
                        return true;
                    }
                    false
                }),
        );
    } else {
        let words = model.search.clone();
        let shown = if words.is_empty() { msg(s, &Msg::new("common.search")) } else { words.clone() };
        search = search.cursor(Cursor::Text).child(text(shown).font(VALUE).color(if words.is_empty() { c(p.text_placeholder) } else { c(p.text_1) })).on_press(move |s: &mut State| {
            let mut edit = TextEdit::new(words.clone());
            let end = edit.text.len();
            edit.set_caret(end);
            edit.focused = true;
            s.library_ui.search = Some(edit);
        });
    }
    let shown = msg(s, &Msg::new(match model.filter {
        Filter::All => "userLibrary.all",
        Filter::Figures => "userLibrary.figures",
        Filter::Movieclips => "userLibrary.movieclips",
    }));
    let filter = row().key("library-filter").h(32.0).px(10.0).gap(4.0).items_center().radius(10.0).fill(c(p.surface_sunken)).hover(c(p.surface_hover))
        .child(text(shown).font(LABEL).color(c(p.text_2))).child(ic("chevron-down", 12.0, c(p.text_3)))
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            use crate::shell::popup::{OpenMenu as _, PopupMenu};
            let current = match s.session.core().library().model().filter {
                Filter::All => "all",
                Filter::Figures => "figures",
                Filter::Movieclips => "movieclips",
            };
            let options = [("all", "userLibrary.all"), ("figures", "userLibrary.figures"), ("movieclips", "userLibrary.movieclips")].map(|(id, key)| (id, msg(s, &Msg::new(key))));
            tx.open_menu(PopupMenu::picker(options, current), "library-filter", |s: &mut State, picked, _tx| {
                let filter = match picked {
                    Some("all") => Filter::All,
                    Some("figures") => Filter::Figures,
                    Some("movieclips") => Filter::Movieclips,
                    _ => return,
                };
                send(s, Event::Filter(filter));
            });
        });
    let options = icon_button("library-options", "more", 32.0, 16.0, p).help(msg(s, &Msg::new("userLibrary.libraryOptions"))).on_press(|s: &mut State| { let anchor = pressed(s, 32.0); send(s, Event::Options { anchor }) });
    let mut crumbs = row().grow(1.0).min_w(0.0).gap(2.0).items_center();
    for (index, crumb) in model.crumbs.iter().enumerate() {
        if index > 0 {
            crumbs = crumbs.child(ic("chevron-right", 12.0, c(p.text_3)));
        }
        let folder = crumb.folder.clone();
        let mut part = row().key(format!("library-crumb-{index}")).h(24.0).px(4.0).radius(6.0).items_center().help(label(s, &crumb.title))
            .child(text(label(s, &crumb.label)).font(SMALL).color(if crumb.current { c(p.text_1) } else { c(p.text_3) }).truncate());
        if crumb.drop_target {
            part = part.fill(c(p.accent_soft));
        }
        if !crumb.current {
            part = part.hover(c(p.surface_hover)).on_press(move |s: &mut State| send(s, Event::OpenFolder(folder.clone())));
        }
        crumbs = crumbs.child(part);
    }
    let location = row().w_full().h(28.0).gap(6.0).items_center().child(crumbs).child(text(msg(s, &model.count)).font(SMALL).color(c(p.text_3)))
        .child(icon_button("library-new-folder", "folder-plus", 26.0, 14.0, p).help(msg(s, &Msg::new("userLibrary.newFolder"))).on_press(|s: &mut State| s.run(CommandId::LibraryNewFolder)));
    col().key("library-head").w_full().h(HEAD).px(SIDE).pt(10.0).gap(8.0)
        .child(switch)
        .child(row().w_full().gap(6.0).items_center().child(search).child(filter).child(options))
        .child(location)
}

fn grid(s: &State, p: &Palette) -> El {
    let model = s.session.core().library().model();
    if let Some(empty) = &model.empty {
        let mut block = col().key("library-empty").w_full().grow(1.0).px(SIDE).pt(32.0).gap(8.0).items_center()
            .child(el().size(44.0, 44.0).radius(12.0).fill(c(p.tint_library_soft)).center().child(ic("library", 22.0, c(p.tint_library_ink))))
            .child(text(label(s, &empty.title)).font(crate::properties::SECTION).color(c(p.text_1)));
        if let Some(words) = &empty.text {
            block = block.child(text(label(s, words)).font(SMALL).color(c(p.text_3)).wrap());
        }
        for action in &empty.actions {
            let action = *action;
            block = block.child(row().h(30.0).px(12.0).radius(15.0).border(1.0, c(p.line_2)).center().hover(c(p.surface_hover)).child(text(label(s, &action.label())).font(LABEL).color(c(p.text_1))).on_press(move |s: &mut State| {
                if action == EmptyAction::ClearSearch {
                    s.library_ui.search = None;
                }
                send(s, Event::EmptyAction(action));
            }));
        }
        return block;
    }
    let columns = model.grid.columns.max(1);
    let rows = model.cards.len().div_ceil(columns);
    let (width, height) = (model.grid.card_width as f32, model.grid.card_height as f32);
    let offset = s.library_ui.scroll.clone();
    // One virtual row per line of cards: only the lines in the window have elements, text and pictures.
    let lines = col().key("library-lines").w_full().growth(GrowthSpec::default()).virtual_rows(
        rows,
        height + 12.0,
        move |s: &State, index: usize| {
            let model = s.session.core().library().model();
            model.cards.get(index * columns).map(|card| format!("library-line-{}", card.id.0)).unwrap_or_else(|| format!("library-line-at-{index}")).into()
        },
        move |s: &State, index: usize| {
            let p = trial_shell::look::palette();
            let model = s.session.core().library().model();
            let cards = model.cards.iter().skip(index * columns).take(columns).map(|card| card_view(s, card, width, height, p));
            row().w_full().px(SIDE).pb(12.0).gap(10.0).children(cards)
        },
    );
    el().key("library-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec { stick_bottom: false }).on_scroll_offset(move |at| offset.set(at.offset[1])).child(lines)
}

fn foot(s: &State, p: &Palette) -> El {
    let model = s.session.core().library().model();
    let mut line = row().key("library-foot").w_full().h(FOOT).px(SIDE).gap(8.0).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1));
    match &model.status {
        Some(status) => line = line.child(text(label(s, &status.text)).font(SMALL).color(if status.error { c(p.danger_text) } else { c(p.text_3) }).truncate()),
        None => line = line.child(el()),
    }
    line = line.child(el().grow(1.0));
    let add = &model.add;
    let ink = if add.enabled { c(p.text_1) } else { c(p.text_disabled) };
    let mut button = row().key("library-add").h(32.0).px(12.0).gap(6.0).radius(16.0).border(1.0, c(p.line_2)).items_center().help(msg(s, &add.tooltip)).child(ic("plus", 14.0, ink)).child(text(msg(s, &add.label)).font(LABEL).color(ink));
    if add.enabled {
        button = button.hover(c(p.surface_hover)).on_press(|s: &mut State| s.run(CommandId::AddToLibrary));
    }
    line.child(button)
}

pub fn body(s: &State, body: El, p: &Palette) -> El {
    body.child(col().key("library-panel").absolute(0.0, 0.0).w_full().h_full().child(head(s, p)).child(grid(s, p)).child(foot(s, p)))
}

fn dialog(s: &State, dialog: &Dialog, p: &Palette) -> El {
    let (title, busy, error) = match dialog {
        Dialog::NewFolder { busy, error, .. } => (msg(s, &Msg::new("userLibrary.newFolder")), *busy, error.clone()),
        Dialog::Move { title, busy, error, .. } => (msg(s, title), *busy, error.clone()),
        Dialog::Remove { title, busy, error, .. } => (msg(s, title), *busy, error.clone()),
    };
    let mut card = col().key("library-dialog").w(340.0).padding(18.0).gap(12.0).radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_2)).shadow(12.0, 40.0, Color { a: 0.45, ..Color::BLACK })
        .child(text(title).font(crate::properties::SECTION).color(c(p.text_1)));
    let submit = match dialog {
        Dialog::NewFolder { place, name, .. } => {
            let typing = s.library_ui.dialog_name.is_some();
            let mut field = well("library-dialog-name".to_string(), typing, false, p);
            if typing {
                let edit = s.library_ui.dialog_name.clone().unwrap_or_default();
                field = field.child(text_input(&edit, VALUE).key("library-dialog-name-input").single_line().grow(1.0).min_w(0.0).color(c(p.text_1)).caret(c(p.accent), c(p.text_selection))
                    .on_edit(|s: &mut State| -> &mut TextEdit { s.library_ui.dialog_name.get_or_insert_with(TextEdit::default) })
                    .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| {
                        if matches!(event.key, rune::Key::Enter) {
                            if let Some(edit) = &s.library_ui.dialog_name { let words = edit.text.clone(); send(s, Event::DialogInput(words)); }
                            send(s, Event::DialogSubmit);
                            tx.blur();
                            return true;
                        }
                        false
                    }));
            } else {
                let words = name.clone();
                field = field.child(text(words.clone()).font(VALUE).color(c(p.text_1))).on_press(move |s: &mut State| {
                    let mut edit = TextEdit::new(words.clone());
                    let end = edit.text.len();
                    edit.set_selection(0, end);
                    edit.focused = true;
                    s.library_ui.dialog_name = Some(edit);
                });
            }
            card = card.child(text(msg(s, place)).font(SMALL).color(c(p.text_3))).child(row().w_full().child(field));
            Msg::new("userLibrary.createFolder")
        }
        Dialog::Move { location, rows, empty, .. } => {
            card = card.child(text(msg(s, location)).font(SMALL).color(c(p.text_3)));
            let mut list = col().w_full().gap(2.0);
            for (index, one) in rows.iter().enumerate() {
                let folder = one.folder.clone();
                list = list.child(row().key(format!("library-move-{index}")).w_full().h(FIELD - 4.0).px(8.0).gap(8.0).items_center().radius(8.0).hover(c(p.surface_hover))
                    .child(ic(if one.parent { "chevron-left" } else { "folder" }, 15.0, c(p.text_2)))
                    .child(text(label(s, &one.label)).font(LABEL).color(c(p.text_1)).truncate())
                    .on_press(move |s: &mut State| send(s, Event::DialogBrowse(folder.clone()))));
            }
            if *empty {
                list = list.child(text(msg(s, &Msg::new("userLibrary.noFoldersHere"))).font(SMALL).color(c(p.text_3)));
            }
            card = card.child(el().w_full().h(200.0).scroll(ScrollSpec { stick_bottom: false }).child(list));
            Msg::new("userLibrary.moveHere")
        }
        Dialog::Remove { text: words, button, .. } => {
            card = card.child(text(msg(s, words)).font(SMALL).color(c(p.text_2)).wrap());
            match button {
                trial_shell::core::i18n::Label::Msg(button) => button.clone(),
                trial_shell::core::i18n::Label::Plain(words) => Msg::owned(words.to_string()),
            }
        }
    };
    if let Some(error) = error {
        card = card.child(text(label(s, &error)).font(SMALL).color(c(p.danger_text)).wrap());
    }
    let danger = matches!(dialog, Dialog::Remove { .. });
    let mut confirm = row().key("library-dialog-submit").h(32.0).px(14.0).radius(16.0).center().fill(if danger { c(p.danger_strong) } else { c(p.primary) }).child(text(msg(s, &submit)).font(LABEL).color(if danger { c(p.on_danger) } else { c(p.on_primary) }));
    if !busy {
        confirm = confirm.on_press(|s: &mut State| {
            if let Some(edit) = s.library_ui.dialog_name.take() { send(s, Event::DialogInput(edit.text.clone())); }
            send(s, Event::DialogSubmit);
        });
    }
    card = card.child(row().w_full().gap(8.0).justify_end()
        .child(row().key("library-dialog-cancel").h(32.0).px(14.0).radius(16.0).center().hover(c(p.surface_hover)).child(text(msg(s, &Msg::new("userLibrary.cancel"))).font(LABEL).color(c(p.text_1))).on_press(|s: &mut State| {
            s.library_ui.dialog_name = None;
            send(s, Event::DialogCancel);
        }))
        .child(confirm));
    // The dialog sits over a dimmed window, centred.
    el().key("library-dialog-layer").absolute(0.0, 0.0).w_full().h_full().fill(Color { a: 0.35, ..Color::BLACK }).center().child(card.modal(false, |s: &mut State| send(s, Event::DialogCancel)))
}

pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    let model = s.session.core().library().model();
    let mut out = Vec::new();
    if let Some(ghost) = &model.ghost {
        // The ghost follows the pointer on the frame of the move: no spring.
        let mut card = row().key("library-ghost").absolute(ghost.at[0] + 14.0, ghost.at[1] + 14.0).instant_changes().h(36.0).pr(12.0).pl(4.0).gap(8.0).items_center().radius(18.0).fill(c(p.surface_inverse));
        if let Some(picture) = &ghost.picture {
            card = card.child(el().size(28.0, 28.0).radius(14.0).fill(matte(ghost.matte, p)).pixels(&pixels(s, picture)));
        }
        out.push(card.child(text(msg(s, &ghost.hint)).font(LABEL).color(c(p.text_inverse))));
    }
    if let Some(open) = &model.dialog {
        out.push(dialog(s, open, p));
    }
    out
}

/// What this part keeps for itself between frames: typed words (search, rename, a dialog's name), the Show menu, the
/// grid's scroll offset and window place (the core asks for thumbnails from them), and the uploaded pictures.
#[derive(Default)]
pub struct Local {
    pub search: Option<TextEdit>,
    sent_search: String,
    pub renaming: Option<TextEdit>,
    pub dialog_name: Option<TextEdit>,

    pub scroll: Rc<Cell<f32>>,
    pub origin: Cell<[f32; 2]>,
    viewport: [f64; 5],
    pub pictures: RefCell<HashMap<u64, rune::Pixels>>,
}

/// This part's turn: the grid's place and scroll reach the core (it loads the thumbnails near the visible part), typed
/// words reach it, and a rename the core began gets its field.
pub fn poll(s: &mut State, _tx: &mut rune::Tx) -> bool {
    let mut touched = false;
    let dock = s.session.core().dock();
    let place = dock.layout().groups().iter().find(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "library")).and_then(|group| dock.solution().groups.get(&group.id).copied());
    if let Some(rect) = place {
        let top = rect.y as f32 + crate::dock::HEADER + HEAD;
        s.library_ui.origin.set([rect.x as f32, top]);
        let height = (rect.h as f32 - crate::dock::HEADER - HEAD - FOOT).max(0.0);
        let viewport = [rect.x + f64::from(SIDE), f64::from(top), rect.w - 2.0 * f64::from(SIDE), f64::from(s.library_ui.scroll.get()), f64::from(height)];
        if viewport != s.library_ui.viewport {
            s.library_ui.viewport = viewport;
            send(s, Event::Viewport { left: viewport[0], top: viewport[1], width: viewport[2], offset: viewport[3], height: viewport[4] });
            touched = true;
        }
    }
    if let Some(edit) = &s.library_ui.search {
        if edit.text != s.library_ui.sent_search {
            let words = edit.text.clone();
            s.library_ui.sent_search = words.clone();
            send(s, Event::Search(words));
            touched = true;
        }
    }
    let rename = s.session.core().library().model().rename.clone();
    match (&rename, &s.library_ui.renaming) {
        (Some(rename), None) => {
            let mut edit = TextEdit::new(rename.text.clone());
            let end = edit.text.len();
            edit.set_selection(0, end);
            edit.focused = true;
            s.library_ui.renaming = Some(edit);
            touched = true;
        }
        (None, Some(_)) => {
            s.library_ui.renaming = None;
            touched = true;
        }
        (Some(rename), Some(edit)) if edit.text != rename.text => {
            rename_flush(s);
            touched = true;
        }
        _ => {}
    }
    touched
}

/// A key nobody above took. True when this part used it.
pub fn key(s: &mut State, event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    if matches!(event.key, rune::Key::Escape) && s.session.core().library().model().ghost.is_some() {
        send(s, Event::CancelDrag);
        return true;
    }
    false
}

/// The element just pressed, as a square of `size` around the pointer: where the core places the menu it opens.
fn pressed(s: &State, size: f64) -> Rect {
    let [x, y] = s.shell.pointer;
    Rect { x: f64::from(x) - size / 2.0, y: f64::from(y) - size / 2.0, w: size, h: size }
}
