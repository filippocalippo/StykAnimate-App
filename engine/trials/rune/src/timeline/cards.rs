//! Simple mode (`sheet-filmstrip.mjs`, `features/timeline.css` "The Simple timeline"): the frame bar (the frame on
//! show, how long it holds, its inbetweens, Duplicate and Delete) beside the strip of frame cards, each with its
//! picture's place, its number and a duration bar whose length is its hold; the bar's end drags the hold.

use super::{Gesture, edit, words};
use crate::State;
use crate::ui::{BODY, LABEL, SMALL, TITLE, c, ic};
use rune::{Color, Drag, El, Phase as DragPhase, Tx, WheelEvent, el, memo, row, text};
use crate::shell::popup::{OpenMenu as _, PopupItem, PopupMenu};
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::timeline::{Card, Edit, Event, Modifiers, Payload};
use trial_shell::look::Palette;

/// The frame bar's width and a card's (`--filmstrip-card`).
const BAR: f32 = 372.0;
const CARD: f32 = 112.0;

#[allow(clippy::too_many_arguments)]
fn card(s: &State, card: &Card, current: bool, selected: bool, hovered: bool, longest: u32, hold: Option<u32>, picture: Option<rune::Pixels>, p: &Palette) -> El {
    let frames = hold.unwrap_or(card.end - card.tick);
    let inbetweens = frames.saturating_sub(1);
    let thumb_w = CARD - 12.0;
    let thumb_h = thumb_w * 3.0 / 5.0;
    let outline = if current || selected { (2.0, c(p.accent_line)) } else if hovered { (1.0, c(p.line_3)) } else { (1.0, c(p.line_2)) };
    let count = if inbetweens == 1 { crate::ui::msg(s, &Msg::new("filmstrip.countOne")) } else { crate::ui::msg(s, &Msg::new("filmstrip.count").with("count", f64::from(inbetweens))) };
    let number = if current || hovered || hold.is_some() { format!("{} \u{b7} {count}", card.index + 1) } else { (card.index + 1).to_string() };
    let fill = (f32::from(u16::try_from(frames.min(65535)).unwrap_or(u16::MAX)) / longest.max(1) as f32).clamp(0.0, 1.0);
    let bar_w = (CARD - 20.0) * fill;
    let bar_w = bar_w.max(6.0);
    let index = card.index;
    let unit = (CARD - 20.0) / longest.max(1) as f32;
    el().key(format!("card-{}", card.index))
        .size(CARD, 140.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], c(p.line_1))
        .child(
            el().absolute(6.0, 8.0)
                .size(thumb_w, thumb_h)
                .radius(8.0)
                .fill(c(p.artboard_placeholder))
                // The frame's picture, made by the core off the interface thread; the place stays until it lands.
                .clip_rounded(8.0)
                .children(picture.map(|picture| el().absolute(0.0, 0.0).size(thumb_w, thumb_h).pixels(&picture)))
                .border(outline.0, outline.1)
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    s.timeline_ui.focused = true;
                    let mods = tx.mods();
                    s.timeline(CommandId::TimelineSelectCard, Payload::Card { index, modifiers: Modifiers { extend: mods.shift, toggle: mods.cmd } });
                })
                .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| card_menu(s, index, press, tx)),
        )
        .child(
            el().absolute(0.0, 8.0 + thumb_h + 4.0)
                .size(CARD, 16.0)
                .center()
                .child(text(number).font(rune::TextStyle::new(11.0, if current { 600.0 } else { 450.0 }).features("'tnum' 1")).color(if current { c(p.accent_text) } else { c(p.text_3) }).truncate()),
        )
        .child(
            el().key(format!("hold-{}", card.index))
                .instant_changes()
                .absolute(10.0, 8.0 + thumb_h + 20.0)
                .size(CARD - 20.0, 25.0)
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                    let base = frames;
                    match drag.phase {
                        DragPhase::Down => s.timeline_ui.gesture = Gesture::Hold { index, frames: base },
                        DragPhase::Move => {
                            let next = (f64::from(base) + f64::from(drag.dx / unit.max(0.5)).round()).max(1.0) as u32;
                            s.timeline_ui.gesture = Gesture::Hold { index, frames: next };
                        }
                        DragPhase::Up => {
                            if let Gesture::Hold { index, frames } = std::mem::take(&mut s.timeline_ui.gesture) {
                                if frames != base {
                                    edit(s, Edit::Hold { index, frames });
                                }
                            }
                        }
                    }
                })
                .child(el().absolute(0.0, 11.0).size(bar_w.min(CARD - 20.0), 3.0).radius(1.5).fill(if current { c(p.accent_line) } else { c(p.hold) }))
                .children((current || hovered || hold.is_some()).then(|| el().absolute(bar_w.min(CARD - 20.0) - 1.5, 8.0).size(3.0, 9.0).radius(1.5).fill(c(p.accent_line)))),
        )
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            s.timeline_ui.card_hover = if inside { Some(index) } else { s.timeline_ui.card_hover.filter(|at| *at != index) };
        })
}

fn card_menu(s: &mut State, index: usize, press: rune::PointerPress, tx: &mut Tx) {
    let heading = crate::ui::msg(s, &Msg::new("filmstrip.card").with("frame", (index + 1) as f64));
    let can_paste = s.session.core().timeline().model().can_paste;
    let menu = PopupMenu::new()
        .item(PopupItem::new("-", heading).enabled(false))
        .item(PopupItem::new("duplicate", words(s, "common.duplicate")))
        .item(PopupItem::new("copy", words(s, "sheetFilmstrip.copyFrames")))
        .item(PopupItem::new("cut", words(s, "sheetFilmstrip.cutFrames")))
        .item(PopupItem::new("paste", words(s, "sheetFilmstrip.pasteFrames")).enabled(can_paste))
        .item(PopupItem::new("extend", words(s, "commands.extendKeyframe")))
        .separator()
        .item(PopupItem::new("delete", words(s, "common.delete")).danger());
    tx.open_menu(menu, press, move |s: &mut State, picked, _tx| match picked {
        Some("duplicate") => edit(s, Edit::DuplicateCard { index }),
        Some("copy") => edit(s, Edit::Copy),
        Some("cut") => edit(s, Edit::Cut),
        Some("paste") => edit(s, Edit::Paste),
        Some("extend") => s.run(CommandId::ExtendKeyframe),
        Some("delete") => edit(s, Edit::DeleteCard { index }),
        _ => {}
    });
}

pub fn body(s: &State, body: El, size: [f32; 2], p: &Palette) -> El {
    let model = s.session.core().timeline().model();
    let g = &model.geometry;
    let [w, h] = size;
    let tick = model.tick.floor().max(0.0) as u32;
    let current = model.current_card.as_ref().map(|card| card.index);
    let hover = s.timeline_ui.card_hover;
    let held = if let Gesture::Hold { index, frames } = s.timeline_ui.gesture { Some((index, frames)) } else { None };
    let longest = model.longest_card;

    // ---- The frame bar ----
    let at = current.unwrap_or(0);
    let shown = model.current_card.clone();
    let frames = shown.as_ref().map_or(1, |card| card.end.saturating_sub(card.tick).max(1));
    let seconds = f64::from(frames) / model.fps.max(1.0);
    let title = crate::ui::msg(s, &Msg::new("filmstrip.frameOf").with("frame", (at + 1) as f64).with("total", model.card_count as f64));
    let holds = crate::ui::msg(s, &Msg::new("filmstrip.holds").with("seconds", (seconds * 100.0).round() / 100.0));
    let total = super::timecode(f64::from(model.total), model.fps);
    let step = |key: &str, glyph: &str, by: i64| {
        el().key(key.to_string()).size(28.0, 28.0).radius(6.0).center().hover(c(p.surface_hover)).child(ic(glyph, 14.0, c(p.text_2))).on_press(move |s: &mut State| {
            let model = s.session.core().timeline().model();
            let tick = model.tick.floor().max(0.0) as u32;
            if let Some(card) = model.cards.iter().find(|card| card.tick <= tick && tick < card.end.max(card.tick + 1)) {
                let frames = (i64::from(card.end - card.tick) + by).max(1) as u32;
                let index = card.index;
                edit(s, Edit::Hold { index, frames });
            }
        })
    };
    let framebar = el()
        .key("framebar")
        .absolute(0.0, 0.0)
        .size(BAR, h)
        .border_sides([0.0, 1.0, 0.0, 0.0], c(p.line_1))
        .child(
            col_of(vec![
                row().gap(8.0).items_center().child(text(title).font(TITLE).color(c(p.text_1))).child(text(holds).font(SMALL).color(c(p.text_3))).child(el().grow(1.0)).child(text(total).font(SMALL.features("'tnum' 1")).color(c(p.text_3))),
                row()
                    .gap(8.0)
                    .items_center()
                    .child(text(words(s, "filmstrip.inbetweens")).font(BODY).color(c(p.text_3)).grow(1.0))
                    .child(
                        row()
                            .h(30.0)
                            .radius(8.0)
                            .fill(c(p.surface_sunken))
                            .items_center()
                            .child(step("hold-less", "minus", -1))
                            .child(el().w(36.0).center().child(text(frames.saturating_sub(1).to_string()).font(LABEL.features("'tnum' 1")).color(c(p.text_1))))
                            .child(step("hold-more", "plus", 1)),
                    )
                    .child(el().w(12.0))
                    .child(
                        row()
                            .gap(4.0)
                            .items_center()
                            .child(
                                row().key("card-duplicate").h(30.0).px(8.0).gap(6.0).radius(8.0).items_center().hover(c(p.surface_hover)).child(ic("duplicate", 15.0, c(p.text_2))).child(text(words(s, "common.duplicate")).font(LABEL).color(c(p.text_2))).on_press(move |s: &mut State| edit(s, Edit::DuplicateCard { index: at })),
                            )
                            .child(el().key("card-delete").size(30.0, 30.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic("trash", 15.0, c(p.text_2))).on_press(move |s: &mut State| edit(s, Edit::DeleteCard { index: at }))),
                    ),
                // Easing (Mixed when the chosen cards differ) and the frame clipboard (`sheet-filmstrip.mjs`).
                row()
                    .gap(8.0)
                    .items_center()
                    .child(text(words(s, "filmstrip.easing")).font(BODY).color(c(p.text_3)).grow(1.0))
                    .child(
                        row().key("card-easing").h(30.0).w(120.0).px(10.0).gap(6.0).radius(8.0).items_center().fill(c(p.surface_sunken)).hover(c(p.surface_hover))
                            .child(text(model.easing.map_or_else(|| words(s, "filmstrip.mixed"), |easing| words(s, easing.mode.label()))).font(LABEL).color(c(p.text_1)).grow(1.0).truncate())
                            .child(ic("chevron-down", 12.0, c(p.text_3)))
                            .on_press_tx(|s: &mut State, tx: &mut Tx| {
                                let now = s.session.core().timeline().model().easing.map(|easing| easing.mode);
                                let menu = PopupMenu::new().items(trial_shell::core::timeline::easing::Mode::ALL.iter().map(|mode| PopupItem::new(mode.id(), words(s, mode.label())).checked(now == Some(*mode))));
                                tx.open_menu(menu, "card-easing", |s: &mut State, picked, _tx| {
                                    let mode = trial_shell::core::timeline::easing::Mode::ALL.into_iter().find(|mode| Some(mode.id()) == picked);
                                    if let Some(mode) = mode {
                                        edit(s, Edit::Easing(trial_shell::core::timeline::easing::Easing::mode(mode)));
                                    }
                                });
                            }),
                    )
                    .child(el().w(12.0))
                    .child(row().key("card-copy").h(30.0).px(8.0).gap(6.0).radius(8.0).items_center().hover(c(p.surface_hover)).child(ic("duplicate", 15.0, c(p.text_2))).child(text(words(s, "filmstrip.copy")).font(LABEL).color(c(p.text_2))).on_press(|s: &mut State| edit(s, Edit::Copy)))
                    .child(row().key("card-paste").h(30.0).px(8.0).gap(6.0).radius(8.0).items_center().hover(c(p.surface_hover)).opacity(if model.can_paste { 1.0 } else { 0.45 }).child(ic("clipboard", 15.0, c(p.text_2))).child(text(words(s, "filmstrip.paste")).font(LABEL).color(c(p.text_2))).on_press(|s: &mut State| if s.session.core().timeline().model().can_paste { edit(s, Edit::Paste) })),
            ])
            .absolute(0.0, 0.0)
            .size(BAR, h)
            .pl(14.0)
            .pr(12.0)
            .pt(10.0),
        );

    // ---- The strip ----
    let strip_w = (w - BAR).max(0.0);
    let scroll = g.card_scroll as f32;
    let selected = &model.selected;
    let cards = model.cards.iter().map(|one| {
        let is_current = current == Some(one.index);
        let is_selected = selected.contains(one.tick as usize);
        let hovered = hover == Some(one.index);
        let hold = held.filter(|(index, _)| *index == one.index).map(|(_, frames)| frames);
        let x = one.index as f32 * CARD;
        let thumbnail = model.thumbnails.cards.get(one.index - model.first_card).cloned().flatten();
        let picture_id = thumbnail.as_ref().map(|t| t.id);
        let built = memo(format!("card-{}", one.index), (one.tick, one.end, is_current, is_selected, hovered, hold, longest, model.fps.to_bits(), picture_id), || {
            card(s, one, is_current, is_selected, hovered, longest, hold, thumbnail.as_ref().map(|t| super::picture(s, t)), p)
        });
        el().absolute(x, 0.0).size(CARD, h).child(built)
    });
    // While playing the cards stay still: a short line moves along the duration bars to where playback is. It is placed
    // at this frame and moves along the current card's bar by its live offset (`Follow`); the next card runs the view.
    let mut card_step = 0.0;
    let playhead = model.current_card.as_ref().map(|card| {
        let thumb_h = (CARD - 12.0) * 3.0 / 5.0;
        let frames = (card.end - card.tick).max(1) as f32;
        let along = tick.saturating_sub(card.tick) as f32 / frames;
        let bar = ((CARD - 20.0) * (card.end - card.tick) as f32 / longest.max(1) as f32).max(6.0).min(CARD - 20.0);
        card_step = f64::from(bar / frames);
        el().key("card-playhead").absolute(card.index as f32 * CARD + 10.0 + bar * along - 1.0, 8.0 + thumb_h + 20.0 + 6.0).size(2.0, 13.0).radius(1.0).fill(c(p.accent_line)).live_offset(&s.timeline_ui.follow.card)
    });
    super::placed(s, card_step);
    let strip = el()
        .key("strip")
        .absolute(BAR, 0.0)
        .size(strip_w, h)
        .clip_rounded(0.0)
        .child(el().key("strip-scroll").absolute(-scroll, 0.0).size(model.card_count as f32 * CARD, h).children(cards).children(playhead))
        .on_wheel(|s: &mut State, wheel: WheelEvent, _tx: &mut Tx| {
            let g = &s.session.core().timeline().model().geometry;
            let by = if wheel.dx.abs() > wheel.dy.abs() { wheel.dx } else { wheel.dy };
            let x = g.card_scroll - f64::from(by);
            s.send(Command::Timeline(Event::Scroll { x, y: 0.0 }));
            true
        });
    // The strip's own scrollbar, thin under the cards.
    let content = model.card_count as f32 * CARD;
    let bar = (content > strip_w && strip_w > 0.0).then(|| {
        let track = strip_w;
        let thumb = (track * strip_w / content).max(32.0).min(track);
        let at = scroll / (content - strip_w).max(1.0) * (track - thumb);
        let room = content - strip_w;
        el().key("strip-bar").absolute(BAR, h - 10.0).size(track, 10.0).child(el().absolute(at, 3.0).size(thumb, 5.0).radius(2.5).fill(c(p.scrollbar_thumb)).hover(c(p.scrollbar_thumb_hover))).on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            if drag.phase == DragPhase::Down {
                drag.data = if drag.start_x >= at && drag.start_x <= at + thumb { drag.start_x - at } else { thumb / 2.0 };
            }
            let thumb_at = (drag.start_x + drag.dx - drag.data).clamp(0.0, (track - thumb).max(0.0));
            let x = f64::from(thumb_at / (track - thumb).max(1.0) * room);
            s.send(Command::Timeline(Event::Scroll { x, y: 0.0 }));
        })
    });
    let _ = Color::TRANSPARENT;
    body.fill(c(p.surface)).child(framebar).child(strip).children(bar).on_hover_change(|s: &mut State, inside: bool, _tx: &mut Tx| {
        if inside {
            s.timeline_ui.focused = true;
        }
    })
}

fn col_of(children: Vec<El>) -> El {
    rune::col().gap(10.0).children(children)
}
