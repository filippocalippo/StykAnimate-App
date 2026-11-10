//! The colour and paint picker (`src/color-picker.mjs`), drawn from the core's popover model
//! (`styk_core::color_picker::model::Model`): the header with the eyedropper and close, the Solid │ Gradient tabs, the
//! gradient editor (type, angle, reverse, rotate, the ramp and its stops), the saturation-brightness square, the hue
//! and opacity sliders, the hex and opacity fields, the palette strip, and the error line. Every value and every
//! commit is the core's: a drag previews in the popover and commits on release, a typed field commits on Enter.

use super::{FIELD, VALUE};
use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, icon_button, label, msg, rgb, segmented};
use rune::{Align, Color, Cursor, Drag, El, Phase, Side, TextEdit, Tx, col, el, row, text, text_input};
use trial_shell::core::color_picker::model::{Body, Model};
use trial_shell::core::color_picker::palette::View;
use trial_shell::core::color_picker::{Drag as PickDrag, Event as PickEvent, PaletteEvent};
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::paint::PaintType;
use trial_shell::look::Palette;

const WIDTH: f32 = 252.0;
const INNER: f32 = WIDTH - 24.0;

/// Which of the picker's own text fields is being typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    Hex,
    Opacity,
    Angle,
    Position,
}

/// The picker's text fields, while one is typed in.
#[derive(Default)]
pub struct Local {
    pub typed: Option<(Typed, TextEdit)>,
    spare: TextEdit,
}

fn send(s: &mut State, event: PickEvent) {
    s.send(Command::ColorPicker(event));
}

fn commit_typed(s: &mut State) {
    if let Some((which, edit)) = s.properties_ui.picker.typed.take() {
        let words = edit.text.clone();
        send(s, match which {
            Typed::Hex => PickEvent::Hex(words),
            Typed::Opacity => PickEvent::Opacity(words),
            Typed::Angle => PickEvent::Angle(words),
            Typed::Position => PickEvent::Position(words),
        });
    }
}

fn edit(s: &mut State) -> &mut TextEdit {
    let local = &mut s.properties_ui.picker;
    match local.typed.as_mut() {
        Some((_, edit)) => edit,
        None => &mut local.spare,
    }
}

/// A small field of the picker: the model's words at rest; pressing it types in it (Enter commits, Escape leaves).
fn small_field(s: &State, which: Typed, words: String, suffix: &str, width: Option<f32>, p: &Palette) -> El {
    let typing = s.properties_ui.picker.typed.as_ref().filter(|(typed, _)| *typed == which);
    let mut one = row().key(format!("picker-{which:?}")).h(32.0).px(8.0).gap(4.0).items_center().radius(8.0);
    one = match width {
        Some(width) => one.w(width),
        None => one.grow(1.0).min_w(0.0),
    };
    if let Some((_, edit)) = typing {
        one = one.fill(c(p.surface)).border(1.5, c(p.accent_line)).child(
            text_input(edit, VALUE)
                .key(format!("picker-{which:?}-input"))
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(c(p.text_1))
                .caret(c(p.accent), c(p.text_selection))
                .on_edit(edit_access)
                .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| match event.key {
                    rune::Key::Enter | rune::Key::Tab => {
                        commit_typed(s);
                        tx.blur();
                        true
                    }
                    rune::Key::Escape => {
                        s.properties_ui.picker.typed = None;
                        tx.blur();
                        true
                    }
                    _ => false,
                }),
        );
    } else {
        one = one.fill(c(p.surface_sunken)).hover(c(p.surface_hover)).cursor(Cursor::Text).child(text(words.clone()).font(VALUE).color(c(p.text_1)).truncate()).on_press(move |s: &mut State| {
            commit_typed(s);
            let mut edit = TextEdit::new(words.clone());
            let end = edit.text.len();
            edit.set_selection(0, end);
            edit.focused = true;
            s.properties_ui.picker.typed = Some((which, edit));
        });
    }
    if !suffix.is_empty() {
        one = one.child(text(suffix.to_string()).font(SMALL).color(c(p.text_3)));
    }
    one
}

fn edit_access(s: &mut State) -> &mut TextEdit {
    edit(s)
}

/// A horizontal slider: its track painted by `paint`, a thumb at `value` (0 to 1); dragging previews, the release
/// commits.
fn slider(key: &str, value: f64, paint: El, on_move: fn(&mut State, f64), on_commit: fn(&mut State), p: &Palette) -> El {
    let thumb = el().absolute((value as f32).clamp(0.0, 1.0) * (INNER - 14.0), 0.0).size(14.0, 14.0).radius(7.0).fill(c(p.slider_thumb)).border(2.0, Color::WHITE);
    el().key(key.to_string()).w(INNER).h(14.0).cursor(Cursor::Pointer).instant_changes()
        .child(paint.absolute(0.0, 2.0).size(INNER, 10.0).radius(5.0))
        .child(thumb)
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let at = f64::from(((drag.x - 7.0) / (drag.w - 14.0).max(1.0)).clamp(0.0, 1.0));
            match drag.phase {
                Phase::Down | Phase::Move => on_move(s, at),
                Phase::Up => on_commit(s),
            }
        })
}

fn checker(p: &Palette) -> El {
    // The transparency checkerboard under the opacity slider, as two flat tones (no motion, no texture).
    el().fill(c(p.checker_a)).border(1.0, c(p.checker_b))
}

fn square(model: &Model, _p: &Palette) -> El {
    let sv = model.sv;
    let hue = rgb(sv.hue_color);
    let (x, y) = (sv.saturation as f32 * INNER, (1.0 - sv.value as f32) * 150.0);
    el().key("picker-sv").instant_changes().w(INNER).h(150.0).radius(8.0).clip_rounded(8.0).fill(hue).cursor(Cursor::Crosshair)
        .child(el().absolute(0.0, 0.0).size(INNER, 150.0).linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, Color::WHITE), (1.0, Color { a: 0.0, ..Color::WHITE })]))
        .child(el().absolute(0.0, 0.0).size(INNER, 150.0).linear_gradient(std::f32::consts::PI, [(0.0, Color { a: 0.0, ..Color::BLACK }), (1.0, Color::BLACK)]))
        .child(el().absolute(x - 7.0, y - 7.0).size(14.0, 14.0).radius(7.0).border(2.0, Color::WHITE).shadow(0.0, 2.0, Color { a: 0.5, ..Color::BLACK }))
        .on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let (x, y) = (f64::from(drag.x / drag.w.max(1.0)), f64::from(drag.y / drag.h.max(1.0)));
            let event = match drag.phase {
                Phase::Down => PickDrag::Begin { x, y },
                Phase::Move => PickDrag::Move { x, y },
                Phase::Up if drag.cancelled() => PickDrag::Cancel,
                Phase::Up => PickDrag::End,
            };
            send(s, PickEvent::Sv(event));
        })
}

fn gradient(s: &State, model: &Model, p: &Palette) -> Option<El> {
    let gradient = model.gradient.as_ref()?;
    let kinds: Vec<String> = PaintType::GRADIENTS.iter().map(|kind| msg(s, &trial_shell::core::i18n::Msg::owned(format!("colorPicker.{}", kind.id())))).collect();
    let chosen = PaintType::GRADIENTS.iter().position(|kind| *kind == gradient.kind).unwrap_or(0);
    let kind = segmented("picker-kind", &kinds, chosen, ((INNER - 6.0) / 4.0).floor(), 28.0, None, p, |s, index| send(s, PickEvent::Kind(PaintType::GRADIENTS[index])));
    let tools = row().w(INNER).gap(4.0).items_center()
        .child(small_field(s, Typed::Angle, format!("{}", gradient.angle.round()), "°", Some(72.0), p))
        .child(el().grow(1.0))
        .child(icon_button("picker-reverse", "swap", 28.0, 15.0, p).on_press(|s: &mut State| send(s, PickEvent::Reverse)))
        .child(icon_button("picker-rotate", "rotate", 28.0, 15.0, p).on_press(|s: &mut State| send(s, PickEvent::Rotate)));
    let stops: Vec<(f32, Color)> = gradient.preview.stops.iter().take(8).map(|stop| (stop.offset as f32, rgb(stop.rgb()))).collect();
    let mut ramp = el().key("picker-ramp").instant_changes().w(INNER).h(28.0).child(el().absolute(0.0, 6.0).size(INNER, 16.0).radius(4.0).linear_gradient(std::f32::consts::FRAC_PI_2, stops).border(1.0, c(p.swatch_ring)));
    ramp = ramp.on_drag(|s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
        if drag.phase == Phase::Up && !drag.cancelled() && drag.dx.abs() < 4.0 {
            send(s, PickEvent::RampClick(f64::from(drag.x / drag.w.max(1.0))));
        }
    });
    for (index, stop) in gradient.stops.iter().enumerate() {
        let x = stop.offset as f32 * (INNER - 14.0);
        ramp = ramp.child(
            el().key(format!("picker-stop-{index}")).absolute(x, 4.0).size(14.0, 20.0).radius(4.0).fill(rgb(stop.color)).border(if stop.selected { 2.0 } else { 1.0 }, if stop.selected { c(p.accent) } else { Color::WHITE })
                .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
                    let fraction = f64::from(((x + drag.dx) / (INNER - 14.0)).clamp(0.0, 1.0));
                    let event = match drag.phase {
                        Phase::Down => {
                            send(s, PickEvent::SelectStop(index));
                            PickDrag::Begin { x: fraction, y: 0.0 }
                        }
                        Phase::Move => PickDrag::Move { x: fraction, y: 0.0 },
                        Phase::Up if drag.cancelled() => PickDrag::Cancel,
                        Phase::Up => PickDrag::End,
                    };
                    send(s, PickEvent::StopDrag { index, drag: event });
                }),
        );
    }
    let mut add = icon_button("picker-add-stop", "plus", 28.0, 15.0, p);
    if gradient.can_add {
        add = add.on_press(|s: &mut State| send(s, PickEvent::AddStop));
    } else {
        add = add.opacity(0.4);
    }
    let mut remove = icon_button("picker-remove-stop", "minus", 28.0, 15.0, p);
    if gradient.can_remove {
        remove = remove.on_press(|s: &mut State| send(s, PickEvent::RemoveStop));
    } else {
        remove = remove.opacity(0.4);
    }
    let toolbar = row().w(INNER).gap(4.0).items_center().child(text(msg(s, &trial_shell::core::i18n::Msg::new("colorPicker.stops"))).font(SMALL).color(c(p.text_3))).child(el().grow(1.0)).child(small_field(s, Typed::Position, gradient.position.to_string(), "%", Some(64.0), p)).child(remove).child(add);
    Some(col().w(INNER).gap(8.0).child(kind).child(tools).child(ramp).child(toolbar))
}

fn palette_strip(s: &State, model: &Model, p: &Palette) -> El {
    let strip = &model.palette;
    let mut tabs = row().w(INNER).gap(4.0).items_center();
    for tab in &strip.views {
        let view = tab.view;
        let words = msg(s, &trial_shell::core::i18n::Msg::new(match view {
            View::Project => "colorPicker.project",
            View::Recent => "colorPicker.recent",
            View::Mine => "colorPicker.mine",
        }));
        tabs = tabs.child(
            row().key(format!("picker-view-{view:?}")).h(26.0).px(8.0).radius(13.0).center().fill(if tab.pressed { c(p.surface_selected) } else { Color::TRANSPARENT }).hover(c(p.surface_hover))
                .child(text(words).font(SMALL).color(if tab.pressed { c(p.text_1) } else { c(p.text_2) }))
                .on_press(move |s: &mut State| send(s, PickEvent::Palette(PaletteEvent::View(view)))),
        );
    }
    tabs = tabs.child(
        row().key("picker-mine").h(26.0).px(8.0).gap(4.0).radius(13.0).center().fill(if strip.mine_pressed { c(p.surface_selected) } else { Color::TRANSPARENT }).hover(c(p.surface_hover))
            .child(text(label(s, &strip.mine)).font(SMALL).color(if strip.mine_pressed { c(p.text_1) } else { c(p.text_2) }))
            .child(ic("chevron-down", 12.0, c(p.text_3)))
            .on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Menu))),
    );
    tabs = tabs.child(el().grow(1.0));
    if let Some(add) = &strip.add {
        let mut plus = icon_button("picker-add-color", "plus", 26.0, 14.0, p).help(msg(s, &add.tip));
        if add.enabled {
            plus = plus.on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Add)));
        } else {
            plus = plus.opacity(0.4);
        }
        tabs = tabs.child(plus);
    }
    let body = match &strip.body {
        Body::Grid(grid) => {
            let swatches = grid.swatches.iter().enumerate().map(|(index, swatch)| {
                let color = swatch.color.clone();
                let mut chip = el().key(format!("picker-swatch-{index}")).size(19.0, 19.0).radius(5.0).fill(rgb(swatch.rgb)).border(if swatch.pressed { 2.0 } else { 1.0 }, if swatch.pressed { c(p.accent) } else { c(p.swatch_ring) }).help(label(s, &swatch.tip));
                let use_color = color.clone();
                chip = chip.on_press(move |s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Use(use_color.clone()))));
                if grid.editable {
                    chip = chip.on_secondary_press(move |s: &mut State, _press: rune::PointerPress, _tx: &mut Tx| send(s, PickEvent::Palette(PaletteEvent::Remove(color.clone()))));
                }
                chip
            });
            row().w(INNER).flex_wrap().gaps(4.0, 4.0).children(swatches)
        }
        Body::Empty(words) => row().w(INNER).h(28.0).items_center().child(text(msg(s, words)).font(SMALL).color(c(p.text_3)).wrap()),
        Body::Menu(menu) => {
            let mut list = col().w(INNER).gap(1.0);
            for row_model in &menu.rows {
                let id = row_model.id.clone();
                let chips = row_model.chips.iter().map(|chip| el().size(10.0, 10.0).radius(3.0).fill(rgb(*chip)));
                list = list.child(
                    row().h(30.0).px(8.0).gap(6.0).items_center().radius(8.0).hover(c(p.surface_hover)).fill(if row_model.checked { c(p.surface_selected) } else { Color::TRANSPARENT })
                        .child(text(row_model.name.to_string()).font(LABEL).color(c(p.text_1)).truncate())
                        .child(el().grow(1.0))
                        .children(chips)
                        .on_press(move |s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Pick(id.clone())))),
                );
            }
            if let Some(empty) = &menu.empty {
                list = list.child(text(msg(s, empty)).font(SMALL).color(c(p.text_3)).wrap());
            }
            for action in &menu.actions {
                if action.rule_before {
                    list = list.child(el().w_full().h(1.0).my(4.0).fill(c(p.line_1)));
                }
                let item = action.action;
                let mut one = row().h(30.0).px(8.0).items_center().radius(8.0).child(text(msg(s, &action.label)).font(LABEL).color(if action.disabled { c(p.text_disabled) } else { c(p.text_1) }));
                if !action.disabled {
                    one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Item(item))));
                }
                list = list.child(one);
            }
            list
        }
        Body::Form(form) => col().w(INNER).gap(6.0)
            .child(text(msg(s, &form.title)).font(LABEL).color(c(p.text_1)))
            .child(row().h(32.0).px(8.0).items_center().radius(8.0).fill(c(p.surface_sunken)).child(text(form.value.to_string()).font(VALUE).color(c(p.text_1))))
            .child(row().w_full().gap(6.0).justify_end()
                .child(row().h(28.0).px(10.0).radius(14.0).center().hover(c(p.surface_hover)).child(text(msg(s, &trial_shell::core::i18n::Msg::new("common.cancel"))).font(LABEL).color(c(p.text_1))).on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Cancel))))
                .child(row().h(28.0).px(10.0).radius(14.0).center().fill(c(p.primary)).child(text(msg(s, &form.submit)).font(LABEL).color(c(p.on_primary))).on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Submit))))),
        Body::Delete(confirm) => col().w(INNER).gap(6.0)
            .child(text(msg(s, &confirm.text)).font(SMALL).color(c(p.text_2)).wrap())
            .child(row().w_full().gap(6.0).justify_end()
                .child(row().h(28.0).px(10.0).radius(14.0).center().hover(c(p.surface_hover)).child(text(msg(s, &trial_shell::core::i18n::Msg::new("common.cancel"))).font(LABEL).color(c(p.text_1))).on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::Cancel))))
                .child(row().h(28.0).px(10.0).radius(14.0).center().fill(c(p.danger_strong)).child(text(msg(s, &trial_shell::core::i18n::Msg::new("common.delete"))).font(LABEL).color(c(p.on_danger))).on_press(|s: &mut State| send(s, PickEvent::Palette(PaletteEvent::ConfirmDelete))))),
    };
    col().key("picker-palette").w(INNER).gap(8.0).child(tabs).child(body)
}

fn view(s: &State, model: &Model, anchor: &str, p: &Palette) -> El {
    let mut head = row().w(INNER).h(28.0).gap(4.0).items_center().child(text(msg(s, &model.title)).font(LABEL).color(c(p.text_1))).child(el().grow(1.0));
    if let Some(dropper) = model.eyedropper {
        let mut button = icon_button("picker-eyedropper", "eyedropper", 28.0, 15.0, p).on_press(|s: &mut State| send(s, PickEvent::Eyedropper));
        if dropper.armed {
            button = button.fill(c(p.accent_soft));
        }
        head = head.child(button);
    }
    head = head.child(icon_button("picker-close", "close", 28.0, 15.0, p).on_press(|s: &mut State| close(s)));
    let mut card = col().key("color-picker").anchored(anchor.to_string(), Side::Left, Align::Start, 8.0).w(WIDTH).padding(12.0).gap(10.0).radius(16.0).fill(c(p.surface_raised)).border(1.0, c(p.line_2))
        .shadow(8.0, 28.0, Color { a: 0.4, ..Color::BLACK })
        .child(head);
    // While the eyedropper is armed, a press on the stage is its sample (the core takes it), not a press outside.
    if !model.eyedropper.is_some_and(|dropper| dropper.armed) {
        card = card.modal(true, close);
    }
    if let Some(tabs) = model.tabs {
        let words = ["colorPicker.nbspSolid", "colorPicker.nbspGradient"].map(|key| msg(s, &trial_shell::core::i18n::Msg::new(key)).replace("&nbsp;", ""));
        card = card.child(segmented("picker-mode", &words, usize::from(tabs.gradient), ((INNER - 6.0) / 2.0).floor(), 30.0, None, p, |s, index| send(s, PickEvent::Mode { gradient: index == 1 })));
    }
    card = card.children(gradient(s, model, p));
    card = card.child(square(model, p));
    let hues: [(f32, Color); 7] = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0].map(|hue| (hue / 360.0, rgb(trial_shell::core::color_picker::color::hue_color(f64::from(hue)))));
    card = card.child(slider("picker-hue", model.hue / 360.0, el().linear_gradient(std::f32::consts::FRAC_PI_2, hues), |s, at| send(s, PickEvent::Hue(at * 360.0)), |s| send(s, PickEvent::HueCommit), p));
    if let Some(alpha) = model.alpha {
        let ink = rgb(alpha.color);
        card = card.child(slider("picker-alpha", alpha.slider / 100.0, checker(p).linear_gradient(std::f32::consts::FRAC_PI_2, [(0.0, Color { a: 0.0, ..ink }), (1.0, ink)]), |s, at| send(s, PickEvent::Alpha(at * 100.0)), |s| send(s, PickEvent::AlphaCommit), p));
    }
    let mut fields = row().w(INNER).gap(6.0).items_center().child(text("#").font(VALUE).color(c(p.text_3))).child(small_field(s, Typed::Hex, model.hex.to_string(), "", None, p));
    if let Some(alpha) = model.alpha {
        fields = fields.child(small_field(s, Typed::Opacity, alpha.percent.to_string(), "%", Some(70.0), p));
    }
    card = card.child(fields).child(el().w(INNER).h(1.0).fill(c(p.line_1))).child(palette_strip(s, model, p));
    if let Some(error) = &model.error {
        card = card.child(text(msg(s, error)).font(SMALL).color(c(p.danger_text)).wrap().w(INNER));
    }
    card
}

fn close(s: &mut State) {
    commit_typed(s);
    send(s, PickEvent::Close);
}

pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    let Some(model) = s.session.core().color_picker() else { return Vec::new() };
    let anchor = s.properties_ui.picker_anchor.clone().unwrap_or_else(|| "properties-list".to_string());
    vec![view(s, &model, &anchor, p)]
}

/// A picker that closed takes its typed field with it.
pub fn poll(s: &mut State) -> bool {
    if s.session.core().color_picker().is_none() && s.properties_ui.picker.typed.is_some() {
        s.properties_ui.picker.typed = None;
        return true;
    }
    if let Some((_, edit)) = &s.properties_ui.picker.typed {
        // The toolkit took focus away: what was typed commits, as a field's change on blur.
        if !edit.focused {
            commit_typed(s);
            return true;
        }
    }
    false
}

#[allow(dead_code)]
const _: f32 = FIELD;
