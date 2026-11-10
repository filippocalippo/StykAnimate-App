//! The VFX panel's popovers: the effect catalogue (effects and presets, search, categories, tiles with the engine's
//! previews), a row's or a preset's menu, the key filter, the preset name and delete dialogs, and the selects the view
//! opens itself (Apply to, Show, a choice, the easing). Each hangs from what opened it; a press outside or Escape closes
//! it. Every item, label and state is the model's.

use super::typing::{self, Target};
use super::{Local2, VALUE, run_action, send, well};
use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, label, msg};
use rune::{Align, Color, El, Side, col, el, row, text};
use trial_shell::core::i18n::Msg;
use trial_shell::core::vfx::Event;
use trial_shell::core::vfx::model::{self as m, CatalogueItem, Control, EffectRow, Field, PopupBody};
use trial_shell::look::Palette;

fn card(key: &str, anchor: &str, width: f32, p: &Palette) -> El {
    col().key(key.to_string())
        .anchored(anchor.to_string(), Side::Bottom, Align::Start, 4.0)
        .w(width)
        .padding(6.0)
        .gap(2.0)
        .radius(16.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_2))
        .shadow(8.0, 24.0, Color { a: 0.35, ..Color::BLACK })
}

fn option(key: String, words: String, checked: bool, disabled: bool, p: &Palette) -> El {
    let mut one = row().key(key).w_full().h(30.0).px(10.0).gap(8.0).items_center().radius(8.0)
        .child(text(words).font(LABEL).color(if disabled { c(p.text_disabled) } else { c(p.text_1) }).truncate())
        .child(el().grow(1.0));
    if checked {
        one = one.child(ic("check", 14.0, c(p.accent)));
    }
    if !disabled {
        one = one.hover(c(p.surface_hover));
    }
    one
}

fn close_local(s: &mut State) {
    s.vfx_ui.menu = None;
}

fn find_field<'a>(rows: &'a [EffectRow], binding: &m::Binding) -> Option<&'a Field> {
    rows.iter().find_map(|row| row.fields.iter().find(|field| field.binding == *binding).or_else(|| find_field(&row.members, binding)))
}

fn local_menu(s: &State, open: &Local2, p: &Palette) -> Option<El> {
    let model = s.session.core().vfx().model();
    let (anchor, width, rows): (String, f32, Vec<El>) = match open {
        Local2::Scope => ("vfx-scope".into(), 220.0, model.scopes.iter().enumerate().map(|(index, choice)| {
            let value = choice.value;
            let mut one = option(format!("vfx-scope-{index}"), label(s, &choice.label), choice.value == model.scope, choice.disabled, p);
            if !choice.disabled {
                one = one.on_press(move |s: &mut State| {
                    close_local(s);
                    send(s, Event::Scope(value));
                });
            }
            one
        }).collect()),
        Local2::Filter => ("vfx-filter".into(), 180.0, model.filters.iter().enumerate().map(|(index, choice)| {
            let value = choice.value;
            let mut one = option(format!("vfx-filter-{index}"), label(s, &choice.label), choice.value == model.filter, choice.disabled, p);
            if !choice.disabled {
                one = one.on_press(move |s: &mut State| {
                    close_local(s);
                    send(s, Event::Filter(value));
                });
            }
            one
        }).collect()),
        Local2::Easing => {
            let keys = model.keys.as_ref()?;
            let property = keys.selected.as_ref()?.property.clone();
            ("vfx-easing".into(), 160.0, keys.easings.iter().enumerate().map(|(index, choice)| {
                let (easing, clip, property) = (choice.value, keys.clip.clone(), property.clone());
                let mut one = option(format!("vfx-easing-{index}"), label(s, &choice.label), Some(choice.value) == keys.easing, choice.disabled, p);
                if !choice.disabled {
                    one = one.on_press(move |s: &mut State| {
                        close_local(s);
                        send(s, Event::Easing { clip: clip.clone(), property: property.clone(), easing });
                    });
                }
                one
            }).collect())
        }
        Local2::Choice(binding) => {
            let field = find_field(&model.rows, binding)?;
            let Control::Choice { value, options } = &field.control else { return None };
            let anchor = s.vfx_ui.anchor.clone().unwrap_or_else(|| "vfx-stack".into());
            (anchor, 220.0, options.iter().enumerate().map(|(index, choice)| {
                let (binding, picked) = (binding.clone(), choice.value);
                let mut one = option(format!("vfx-choice-{index}"), label(s, &choice.label), choice.value == *value, choice.disabled, p);
                if !choice.disabled {
                    one = one.on_press(move |s: &mut State| {
                        close_local(s);
                        send(s, Event::Choose { binding: binding.clone(), value: picked });
                    });
                }
                one
            }).collect())
        }
    };
    Some(card("vfx-menu", &anchor, width, p).children(rows).modal(true, close_local))
}

/// A catalogue item as a tile: the engine's preview (or the effect's glyph on its tint), the name and one line.
pub fn catalogue_tile(s: &State, item: &CatalogueItem, key: &str, width: Option<f32>, p: &Palette) -> El {
    let (soft, ink) = super::glyph::tint(&item.tile_category, p);
    let mut picture = el().w_full().h(64.0).radius(8.0).fill(c(soft)).center();
    match &item.preview {
        Some(preview) => {
            let pixels = {
                let mut previews = s.vfx_ui.previews.borrow_mut();
                // Bounded: one entry per tile shown; the catalogue's own size bounds it.
                if previews.len() > 256 {
                    previews.clear();
                }
                let entry = previews.entry(key.to_string()).or_insert_with(|| (u64::MAX, rune::Pixels::new()));
                if entry.0 != preview.generation {
                    entry.1.set(preview.width, preview.height, preview.rgba.to_vec());
                    entry.0 = preview.generation;
                }
                entry.1.clone()
            };
            picture = picture.pixels(&pixels);
        }
        None => picture = picture.child(super::glyph::glyph(item.icon, 24.0, c(ink))),
    }
    let mut tile = col().key(key.to_string()).gap(4.0).padding(6.0).radius(10.0).fill(c(p.surface_sunken))
        .child(picture)
        .child(text(label(s, &item.name)).font(LABEL).color(if item.disabled { c(p.text_disabled) } else { c(p.text_1) }).truncate())
        .child(text(label(s, item.suggestion_meta.as_ref().unwrap_or(&item.description))).font(SMALL).color(c(p.text_3)).truncate());
    tile = match width {
        Some(width) => tile.w(width),
        None => tile.grow(1.0).min_w(0.0),
    };
    if let Some(reason) = &item.reason {
        tile = tile.help(msg(s, reason));
    }
    if !item.disabled {
        let add = item.actions.first().cloned();
        let id = item.id.clone();
        tile = tile.hover(c(p.surface_hover)).on_press(move |s: &mut State| match &add {
            Some(action) => run_action(s, action),
            None => send(s, Event::Action { id: trial_shell::core::commands::CommandId::VfxAdd, payload: trial_shell::core::vfx::Payload::Catalogue(id.clone()) }),
        });
    }
    tile
}

fn search_field(s: &State, target: Target, key: &str, query: &str, placeholder: &'static str, p: &Palette) -> El {
    let typing = typing::is(s, &target);
    let mut field = well(key.to_string(), typing, false, p).child(ic("search", 14.0, c(p.text_3)));
    if typing {
        field = field.child(super::input(s, &format!("{key}-input")));
    } else {
        let words = query.to_string();
        let shown = if words.is_empty() { msg(s, &Msg::new(placeholder)) } else { words.clone() };
        field = field.child(text(shown).font(VALUE).color(if words.is_empty() { c(p.text_placeholder) } else { c(p.text_1) })).on_press(move |s: &mut State| typing::begin(s, target.clone(), words.clone()));
    }
    row().w_full().child(field)
}

fn core_popup(s: &State, popup: &m::Popup, p: &Palette) -> El {
    let anchor = s.vfx_ui.anchor.clone().unwrap_or_else(|| "vfx-list-head".to_string());
    let close = |s: &mut State| send(s, Event::ClosePopup);
    match &popup.body {
        PopupBody::Catalogue { mode, query, category, categories, items, .. } => {
            let modes = [(m::CatalogueMode::Effects, "vfxInspector.effects"), (m::CatalogueMode::Presets, "vfxInspector.presets")];
            let mut tabs = row().w_full().gap(4.0).pb(4.0);
            for (value, key) in modes {
                let on = *mode == value;
                tabs = tabs.child(row().h(28.0).px(10.0).radius(14.0).center().fill(if on { c(p.surface_selected) } else { Color::TRANSPARENT }).hover(c(p.surface_hover)).child(text(msg(s, &Msg::new(key))).font(LABEL).color(if on { c(p.text_1) } else { c(p.text_2) })).on_press(move |s: &mut State| send(s, Event::CatalogueMode(value))));
            }
            let mut chips = row().w_full().flex_wrap().gaps(4.0, 4.0);
            let all = category.is_none();
            chips = chips.child(row().h(24.0).px(8.0).radius(12.0).center().fill(if all { c(p.accent_soft) } else { c(p.surface_sunken) }).child(text(msg(s, &Msg::new("vfxKeyChannelMenu.all"))).font(SMALL).color(if all { c(p.accent_text) } else { c(p.text_2) })).on_press(|s: &mut State| send(s, Event::CatalogueCategory(None))));
            for choice in categories {
                let (on, value) = (category.as_ref() == Some(&choice.value), choice.value.clone());
                chips = chips.child(row().h(24.0).px(8.0).radius(12.0).center().fill(if on { c(p.accent_soft) } else { c(p.surface_sunken) }).child(text(label(s, &choice.label)).font(SMALL).color(if on { c(p.accent_text) } else { c(p.text_2) })).on_press(move |s: &mut State| send(s, Event::CatalogueCategory(Some(value.clone())))));
            }
            let width = 300.0;
            let tile = (width - 12.0 - 8.0) / 2.0;
            let mut grid = col().w_full().gap(8.0);
            let tiles: Vec<El> = items.iter().enumerate().map(|(index, item)| catalogue_tile(s, item, &format!("vfx-catalogue-{index}"), Some(tile), p)).collect();
            for pair in tiles.chunks(2) {
                grid = grid.child(row().w_full().gap(8.0).children(pair.to_vec()));
            }
            let list = el().key("vfx-catalogue-scroll").w_full().h(360.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(grid);
            card("vfx-catalogue", &anchor, width, p).gap(8.0).padding(10.0)
                .child(tabs)
                .child(search_field(s, Target::Catalogue, "vfx-catalogue-search", query, "vfxInspector.searchEffects", p))
                .child(chips)
                .child(list)
                .modal(true, close)
        }
        PopupBody::Menu { title, actions } => {
            let mut menu = card("vfx-popup-menu", &anchor, 220.0, p).child(row().h(24.0).px(10.0).items_center().child(text(label(s, title)).font(SMALL).color(c(p.text_3)).truncate()));
            for (index, action) in actions.iter().enumerate() {
                if action.separator_before {
                    menu = menu.child(el().w_full().h(1.0).my(4.0).fill(c(p.line_1)));
                }
                let mut one = row().key(format!("vfx-menu-{index}")).w_full().h(30.0).px(10.0).gap(8.0).items_center().radius(8.0);
                let ink = if action.disabled { c(p.text_disabled) } else if action.danger { c(p.danger_text) } else { c(p.text_1) };
                if let Some(icon) = action.icon {
                    one = one.child(ic(icon, 15.0, ink));
                }
                one = one.child(text(msg(s, &action.label)).font(LABEL).color(ink).truncate());
                if !action.disabled {
                    let action = action.clone();
                    one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| {
                        send(s, Event::ClosePopup);
                        run_action(s, &action);
                    });
                }
                menu = menu.child(one);
            }
            menu.modal(true, close)
        }
        PopupBody::Channels { clip, channels, groups, query, searchable, .. } => {
            let mut menu = card("vfx-channels-menu", &anchor, 260.0, p).gap(4.0).padding(8.0);
            if *searchable {
                menu = menu.child(search_field(s, Target::Channels, "vfx-channels-search", query, "vfxClipInspector.searchChannels", p));
            }
            let all = clip.clone();
            menu = menu.child(row().w_full().gap(6.0)
                .child(row().h(26.0).px(8.0).radius(13.0).center().hover(c(p.surface_hover)).child(text(msg(s, &Msg::new("vfxKeyChannelMenu.all"))).font(SMALL).color(c(p.text_2))).on_press(move |s: &mut State| send(s, Event::Channels { clip: all.clone(), selection: trial_shell::core::vfx::ChannelSelection::All }))));
            for group in groups.iter().filter(|group| group.visible) {
                if group.show_heading {
                    menu = menu.child(row().h(24.0).px(6.0).gap(6.0).items_center().child(ic(group.icon, 13.0, c(p.text_3))).child(text(label(s, &group.label)).font(SMALL).color(c(p.text_3))));
                }
                for channel in channels.iter().filter(|channel| channel.visible && channel.group_id == group.id) {
                    let (clip, property) = (clip.clone(), channel.property.clone());
                    let mut one = row().w_full().h(28.0).px(8.0).gap(8.0).items_center().radius(8.0)
                        .child(el().size(14.0, 14.0).radius(4.0).border(1.5, c(p.line_3)).fill(if channel.selected { c(p.accent) } else { Color::TRANSPARENT }))
                        .child(text(label(s, &channel.label)).font(LABEL).color(if channel.enabled { c(p.text_1) } else { c(p.text_disabled) }).truncate());
                    if channel.animated {
                        one = one.child(el().grow(1.0)).child(super::glyph::glyph("diamond-filled", 11.0, c(p.accent)));
                    }
                    if channel.enabled {
                        one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| send(s, Event::Channels { clip: clip.clone(), selection: trial_shell::core::vfx::ChannelSelection::Toggle(property.clone()) }));
                    }
                    menu = menu.child(one);
                }
            }
            menu.modal(true, close)
        }
        PopupBody::PresetName { title, draft, confirm } => {
            let typing = typing::is(s, &Target::PresetName);
            let mut field = well("vfx-preset-name".to_string(), typing, false, p);
            if typing {
                field = field.child(super::input(s, "vfx-preset-name-input"));
            } else {
                let words = draft.text.clone();
                field = field.child(text(words.clone()).font(VALUE).color(c(p.text_1))).on_press(move |s: &mut State| typing::begin(s, Target::PresetName, words.clone()));
            }
            let mut dialog = card("vfx-preset-dialog", &anchor, 280.0, p).gap(10.0).padding(14.0).child(text(msg(s, title)).font(LABEL).color(c(p.text_1))).child(row().w_full().child(field));
            if let Some(invalid) = &draft.invalid {
                dialog = dialog.child(text(msg(s, invalid)).font(SMALL).color(c(p.danger_text)).wrap());
            }
            dialog.child(buttons(s, confirm, p)).modal(true, close)
        }
        PopupBody::Confirm { title, description, confirm } => card("vfx-confirm", &anchor, 280.0, p).gap(10.0).padding(14.0)
            .child(text(msg(s, title)).font(LABEL).color(c(p.text_1)))
            .child(text(msg(s, description)).font(SMALL).color(c(p.text_2)).wrap())
            .child(buttons(s, confirm, p))
            .modal(true, close),
        PopupBody::Paint { paint, .. } => {
            let mut card = card("vfx-paint", &anchor, 240.0, p).gap(8.0).padding(12.0).child(text(label(s, &paint.caption)).font(LABEL).color(c(p.text_1)));
            let stops: Vec<(f32, Color)> = paint.stops.iter().take(8).map(|stop| (stop.offset as f32, crate::ui::rgb(stop.color))).collect();
            if stops.len() > 1 {
                card = card.child(el().w_full().h(20.0).radius(6.0).linear_gradient(std::f32::consts::FRAC_PI_2, stops));
            }
            card.modal(true, close)
        }
    }
}

fn buttons(s: &State, confirm: &m::Action, p: &Palette) -> El {
    let action = confirm.clone();
    row().w_full().gap(6.0).justify_end()
        .child(row().h(30.0).px(12.0).radius(15.0).center().hover(c(p.surface_hover)).child(text(msg(s, &Msg::new("common.cancel"))).font(LABEL).color(c(p.text_1))).on_press(|s: &mut State| send(s, Event::ClosePopup)))
        .child(row().h(30.0).px(12.0).radius(15.0).center().fill(if confirm.danger { c(p.danger_strong) } else { c(p.primary) }).child(text(msg(s, &confirm.label)).font(LABEL).color(if confirm.danger { c(p.on_danger) } else { c(p.on_primary) })).on_press(move |s: &mut State| {
            typing::end(s);
            run_action(s, &action);
        }))
}

pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    let mut out = Vec::new();
    if let Some(open) = &s.vfx_ui.menu {
        out.extend(local_menu(s, open, p));
    }
    if let Some(popup) = &s.session.core().vfx().model().popup {
        out.push(core_popup(s, popup, p));
    }
    out
}
