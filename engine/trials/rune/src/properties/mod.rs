//! The Properties panel, drawn from the inspector's view model (`styk_core::inspector::model`): the target and its
//! More menu, the quick actions, the sections with their badges, every kind of row, and the "Add to library" footer.
//! Typing, scrubbing, stepping, choosing and the colour picker are the core's events (`field`, `menu`, `picker`).
//!
//! Each section is built again only when its model changed (`memo` keyed by a version the panel keeps), so a scrub of
//! one field rebuilds the section it is in and nothing else.

mod field;
mod menu;
mod picker;

use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, icon_button, label, msg, rgb, segmented};
use rune::memo::memo_with_hash;
use rune::{Align, Color, Cursor, Drag, El, Phase, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, row, text, text_input};
use std::cell::RefCell;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::inspector::model::{Action, Button, ColorRow, NumberRow, Paint, Place, Ratio, Row, Section, TextRow, Tint};
use trial_shell::core::inspector::quick;
use trial_shell::core::inspector::{Event, FieldEvent, Scrub};
use trial_shell::look::{Palette, Rgba};

pub use field::Target;

/// Field values: regular weight, never bold (`--type-value`).
pub const VALUE: TextStyle = TextStyle::new(13.0, 450.0);
/// Section titles (`--type-section`).
pub const SECTION: TextStyle = TextStyle::new(13.0, 650.0);
/// The target's name (`--type-heading`).
pub const NAME: TextStyle = TextStyle::new(16.0, 650.0);
/// A quick tile's word (11/13, semibold).
pub const TILE: TextStyle = TextStyle::new(11.0, 600.0);
/// A field's height (`--control-lg`), its corner (`--radius-md`) and the panel's side padding.
pub const FIELD: f32 = 36.0;
pub const RADIUS: f32 = 10.0;
pub const SIDE: f32 = 16.0;

fn act(s: &mut State, action: Action) {
    field::end(s);
    match action {
        Action::Command(id) => s.run(id),
        Action::Panel(action) => s.send(Command::Inspector(Event::Act(action))),
    }
}

fn tint(tint: Tint, p: &Palette) -> (Rgba, Rgba) {
    match tint {
        Tint::Select => (p.tint_select_soft, p.tint_select_ink),
        Tint::Draw => (p.tint_draw_soft, p.tint_draw_ink),
        Tint::Time => (p.tint_time_soft, p.tint_time_ink),
        Tint::Library => (p.tint_library_soft, p.tint_library_ink),
        Tint::Camera => (p.tint_camera_soft, p.tint_camera_ink),
        Tint::Effects => (p.tint_fx_soft, p.tint_fx_ink),
    }
}

/// A field's well (`.ui-field`): sunken, a ring on hover, the accent ring while it has focus.
pub fn well(key: String, focused: bool, disabled: bool, p: &Palette) -> El {
    let mut one = row().key(key).grow(1.0).min_w(0.0).h(FIELD).pl(10.0).pr(8.0).gap(8.0).items_center().radius(RADIUS);
    if focused {
        one = one.fill(c(p.surface)).border(1.5, c(p.accent_line));
    } else {
        one = one.fill(c(p.surface_sunken));
        if !disabled {
            one = one.hover(c(p.surface_hover));
        }
    }
    if disabled {
        one = one.opacity(0.5);
    }
    one
}

/// The words a number field shows at rest: the value at its rest precision, empty while mixed or pending.
pub fn number_words(number: &NumberRow) -> String {
    if number.mixed || number.pending {
        return String::new();
    }
    let text = format!("{:.*}", number.display_precision as usize, number.value);
    if text == "-0" { "0".to_string() } else { text }
}

fn number(s: &State, number: &NumberRow, key: String, p: &Palette) -> El {
    let property = number.key;
    let typing = s.properties_ui.typing.as_ref().filter(|typing| typing.target == Target::Number(property));
    // While the core's field model holds this field (a scrub, a step), it says what the field shows.
    let shown = s.session.core().inspector().field().filter(|field| field.key == property);
    let live = !number.disabled && !number.pending;
    let scrubbing = s.properties_ui.scrubbing == Some(property);
    let mut handle = text(label(s, &number.label)).font(SMALL).color(if scrubbing { c(p.accent_text) } else { c(p.text_3) });
    if live {
        // Dragging the label sideways scrubs the value: one gesture, one undo entry; the stage follows each move.
        handle = handle.key(format!("{key}-scrub")).cursor(Cursor::ResizeColumn).on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            let keys = trial_shell::core::number::StepKeys { shift: tx.mods().shift, alt: tx.mods().alt };
            match drag.phase {
                Phase::Down => {
                    field::end(s);
                    s.properties_ui.scrubbing = Some(property);
                    drag.data = 0.0;
                    s.send(Command::Inspector(Event::Field(property, FieldEvent::Scrub(Scrub::Begin))));
                }
                Phase::Move => {
                    let dx = f64::from(drag.dx - drag.data);
                    drag.data = drag.dx;
                    if dx != 0.0 {
                        s.send(Command::Inspector(Event::Field(property, FieldEvent::Scrub(Scrub::Delta { dx, keys }))));
                    }
                }
                Phase::Up => {
                    s.properties_ui.scrubbing = None;
                    let end = if drag.cancelled() { Scrub::Cancel } else { Scrub::End };
                    s.send(Command::Inspector(Event::Field(property, FieldEvent::Scrub(end))));
                }
            }
        });
    }
    // A value being scrubbed follows the pointer on the frame of the input: no spring.
    let mut one = well(key.clone(), typing.is_some() || scrubbing, !live, p).instant_changes().child(handle);
    let invalid = shown.as_ref().is_some_and(|field| field.invalid.is_some());
    if typing.is_some() {
        let input = text_input(&s.properties_ui.typing.as_ref().map(|typing| typing.edit.clone()).unwrap_or_default(), VALUE)
            .key(format!("{key}-input"))
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(c(p.text_1))
            .caret(c(p.accent), c(p.text_selection))
            .on_edit(field::edit)
            .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| field::key(s, event, tx))
            .on_key_up(|s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx| field::key_up(s, event));
        one = one.child(input).child(text(number.unit).font(VALUE).color(c(p.text_2)));
        if invalid {
            one = one.border(1.5, c(p.danger_text));
        }
    } else {
        let words = match &shown {
            Some(field) => field.text.clone(),
            None => number_words(number),
        };
        let placeholder = number.mixed && shown.is_none();
        let value = if placeholder { text(msg(s, &trial_shell::core::i18n::Msg::new("inspector.mixed"))).font(VALUE).color(c(p.text_3)) } else { text(words.clone()).font(VALUE).color(c(p.text_1)) };
        let mut area = row().key(format!("{key}-value")).grow(1.0).min_w(0.0).h_full().items_center().child(value);
        if !placeholder && !words.is_empty() && !number.unit.is_empty() {
            let glued = matches!(number.unit, "°" | "%");
            area = area.child(text(if glued { number.unit.to_string() } else { format!(" {}", number.unit) }).font(VALUE).color(c(p.text_2)));
        }
        if live {
            area = area.cursor(Cursor::Text).on_press(move |s: &mut State| {
                let words = s.inspector().and_then(|model| model.number(property).map(number_words)).unwrap_or_default();
                field::begin(s, Target::Number(property), words);
            });
        }
        one = one.child(area);
    }
    one
}

/// A button of the panel: words in a line, or an icon button whose words are its tooltip.
fn button(s: &State, button: &Button, key: String, p: &Palette) -> El {
    let action = button.action;
    let on = button.pressed == Some(true);
    let ink = if button.disabled { c(p.text_disabled) } else if on { c(p.accent_text) } else { c(p.text_2) };
    let words = msg(s, &button.label);
    let shows_words = button.text || button.icon.is_none();
    let mut one = row().key(key).h(28.0).gap(6.0).center().radius(8.0);
    one = if shows_words { one.px(8.0) } else { one.w(28.0) };
    if on {
        one = one.fill(c(p.accent_soft));
    }
    if button.outline {
        one = one.border(1.0, c(p.line_2));
    }
    if !button.disabled {
        one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| act(s, action));
    }
    if !shows_words {
        one = one.help(words.clone());
    }
    if let Some(name) = button.icon {
        one = one.child(ic(name, 16.0, ink));
    }
    if shows_words {
        one = one.child(text(words).font(LABEL).color(if button.disabled { c(p.text_disabled) } else { c(p.text_1) }).truncate());
    }
    one
}

fn rows(s: &State, rows: &[Row], path: &str, p: &Palette) -> Vec<El> {
    rows.iter().enumerate().map(|(index, one)| row_view(s, one, &format!("{path}-{index}"), p)).collect()
}

fn swatch_chip(color: &Paint, size: f32, p: &Palette) -> El {
    let chip = el().size(size, size).radius(4.0).border(1.0, c(p.swatch_ring));
    match color {
        Paint::Solid(solid) => chip.fill(rgb(*solid)),
        Paint::Gradient(spec) => {
            let stops: Vec<(f32, Color)> = spec.stops.iter().take(8).map(|stop| (stop.offset as f32, rgb(stop.rgb()))).collect();
            chip.linear_gradient((spec.angle as f32).to_radians(), stops)
        }
    }
}

fn color_row(s: &State, color: &ColorRow, key: &str, p: &Palette) -> El {
    let target = color.target;
    let hex = match &color.paint {
        Paint::Solid(solid) => format!("{:02X}{:02X}{:02X}", solid[0], solid[1], solid[2]),
        Paint::Gradient(_) => String::new(),
    };
    let words = color.caption.as_ref().map(|caption| label(s, caption)).unwrap_or(hex);
    let open = s.session.core().inspector().picker().is_some_and(|request| request.target == target);
    let mut one = well(key.to_string(), open, color.disabled, p);
    if !color.span && color.paint_picker {
        one = one.center();
    }
    one = one.child(swatch_chip(&color.paint, if color.span { 20.0 } else { 16.0 }, p)).child(text(words).font(VALUE).color(c(p.text_1)).truncate());
    if !color.disabled {
        let anchor = key.to_string();
        one = one.on_press(move |s: &mut State| {
            field::end(s);
            s.properties_ui.picker_anchor = Some(anchor.clone());
            s.send(Command::Inspector(Event::Color(target)));
        });
    }
    one
}

fn text_row(s: &State, field_row: &TextRow, key: &str, p: &Palette) -> El {
    let text_key = field_row.key;
    let typing = field::typing_text(s, &Row::Text(field_row.clone()));
    let mut one = well(key.to_string(), typing, field_row.disabled, p).child(text(msg(s, &field_row.label)).font(SMALL).color(c(p.text_3)));
    if typing {
        let input = text_input(&s.properties_ui.typing.as_ref().map(|typing| typing.edit.clone()).unwrap_or_default(), VALUE)
            .key(format!("{key}-input"))
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .color(c(p.text_1))
            .caret(c(p.accent), c(p.text_selection))
            .on_edit(field::edit)
            .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| field::key(s, event, tx));
        one = one.child(input);
    } else {
        let mut area = row().grow(1.0).min_w(0.0).h_full().items_center().child(text(field_row.value.to_string()).font(VALUE).color(c(p.text_1)).truncate());
        if !field_row.disabled {
            let words = field_row.value.to_string();
            area = area.cursor(Cursor::Text).on_press(move |s: &mut State| field::begin(s, Target::Text(text_key), words.clone()));
        }
        one = one.child(area);
    }
    one
}

fn row_view(s: &State, one: &Row, key: &str, p: &Palette) -> El {
    match one {
        Row::Grid { ratio, rows: cells } => {
            // Two to a line, as today's panel lays its fields out; the first is the wider one in a 3:2 grid.
            let lines = cells.chunks(2).enumerate().map(|(line, pair)| {
                let children = pair.iter().enumerate().map(|(index, cell)| {
                    let grown = if *ratio == Ratio::ThreeTwo && index == 0 { 1.5 } else { 1.0 };
                    row().grow(grown).min_w(0.0).child(row_view(s, cell, &format!("{key}-{line}-{index}"), p))
                });
                row().w_full().gap(8.0).children(children)
            });
            col().key(key.to_string()).w_full().gap(8.0).children(lines)
        }
        Row::Number(field) => row().w_full().child(number(s, field, key.to_string(), p)),
        Row::Stepper(stepper) => {
            let (down, up) = (stepper.down.action, stepper.up.action);
            let step = |name: &str, side: &str, action: Action, disabled: bool| {
                let mut one = el().key(format!("{key}-{side}")).size(24.0, 24.0).radius(6.0).center().child(ic(name, 14.0, if disabled { c(p.text_disabled) } else { c(p.text_2) }));
                if !disabled {
                    one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| act(s, action));
                }
                one
            };
            let field = &stepper.field;
            let words = s.session.core().inspector().field().filter(|shown| shown.key == field.key).map(|shown| shown.text).unwrap_or_else(|| number_words(field));
            let property = field.key;
            let live = !field.disabled && !field.pending;
            let typing = s.properties_ui.typing.as_ref().is_some_and(|typing| typing.target == Target::Number(property));
            let middle = if typing {
                text_input(&s.properties_ui.typing.as_ref().map(|typing| typing.edit.clone()).unwrap_or_default(), VALUE)
                    .key(format!("{key}-input"))
                    .single_line()
                    .w(40.0)
                    .color(c(p.text_1))
                    .caret(c(p.accent), c(p.text_selection))
                    .on_edit(field::edit)
                    .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| field::key(s, event, tx))
                    .on_key_up(|s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx| field::key_up(s, event))
            } else {
                let mut value = row().min_w(28.0).h_full().center().child(text(words).font(VALUE).color(c(p.text_1)));
                if live {
                    value = value.cursor(Cursor::Text).on_press(move |s: &mut State| {
                        let words = s.inspector().and_then(|model| model.number(property).map(number_words)).unwrap_or_default();
                        field::begin(s, Target::Number(property), words);
                    });
                }
                value
            };
            let mut line = row().key(key.to_string()).grow(1.0).min_w(0.0).h(FIELD).px(2.0).items_center().radius(RADIUS).fill(c(p.surface_sunken))
                .child(row().pl(6.0).pr(2.0).child(text(label(s, &field.label)).font(SMALL).color(c(p.text_3))))
                .child(el().grow(1.0))
                .child(step("step-down", "down", down, stepper.down.disabled || !live))
                .child(middle)
                .child(step("step-up", "up", up, stepper.up.disabled || !live));
            if !live {
                line = line.opacity(0.5);
            }
            row().w_full().child(line)
        }
        Row::Select(select) => menu::select(s, select, key, p),
        Row::Switch(switch) => {
            let (toggle, checked) = (switch.toggle, switch.checked);
            let mut one = row().key(key.to_string()).w_full().h(FIELD).pl(10.0).pr(8.0).gap(8.0).items_center().radius(RADIUS).fill(c(p.surface_sunken))
                .child(text(msg(s, &switch.label)).font(SMALL).color(c(p.text_3)).truncate())
                .child(el().grow(1.0))
                .child(switch_view(checked, p));
            if switch.disabled {
                one = one.opacity(0.5);
            } else {
                one = one.on_press(move |s: &mut State| {
                    field::end(s);
                    s.send(Command::Inspector(Event::Toggle(toggle, !checked)));
                });
            }
            one
        }
        Row::Text(field) => row().w_full().child(text_row(s, field, key, p)),
        Row::Color(color) => row().w_full().child(color_row(s, color, key, p)),
        Row::Actions(actions) => {
            let items = actions.items.iter().enumerate().map(|(index, item)| button(s, item, format!("{key}-{index}"), p));
            let mut line = row().key(key.to_string()).w_full().gap(4.0).items_center();
            if let Some(words) = &actions.label {
                line = line.child(text(msg(s, words)).font(SMALL).color(c(p.text_3))).child(el().grow(1.0));
            }
            line.children(items)
        }
        Row::Segmented(control) => {
            let (segments, options) = (control.segments, control.options.clone());
            let labels: Vec<String> = options.iter().map(|(_, words)| msg(s, words)).collect();
            let chosen = options.iter().position(|(value, _)| *value == control.value).unwrap_or(0);
            let values: Vec<&'static str> = options.iter().map(|(value, _)| *value).collect();
            let width = (crate::properties::width(s) - 2.0 * SIDE - 6.0) / labels.len().max(1) as f32;
            row().w_full().child(segmented(key, &labels, chosen, width.floor(), 32.0, None, p, move |s, index| {
                field::end(s);
                s.send(Command::Inspector(Event::Segment(segments, values[index])));
            }))
        }
        Row::Value { label: words, text: value } => row().key(key.to_string()).w_full().h(28.0).items_center()
            .child(text(msg(s, words)).font(SMALL).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(text(label(s, value)).font(VALUE).color(c(p.text_1)).truncate()),
        Row::Meta(words) => row().key(key.to_string()).w_full().child(text(msg(s, words)).font(SMALL).color(c(p.text_3)).wrap()),
        Row::Caption(parts) => {
            let words = parts.iter().map(|part| label(s, part)).collect::<Vec<_>>().join(" · ");
            row().key(key.to_string()).w_full().center().child(text(words).font(SMALL).color(c(p.text_3)).truncate())
        }
        Row::Swatches { label: words, items } => {
            let chips = items.iter().enumerate().map(|(index, swatch)| {
                let target = swatch.target;
                let anchor = format!("{key}-{index}");
                let mut chip = el().key(anchor.clone()).size(24.0, 24.0).radius(6.0).fill(rgb(swatch.rgb)).border(1.0, c(p.swatch_ring)).help(msg(s, &swatch.description));
                if !swatch.disabled {
                    chip = chip.on_press(move |s: &mut State| {
                        field::end(s);
                        s.properties_ui.picker_anchor = Some(anchor.clone());
                        s.send(Command::Inspector(Event::Color(target)));
                    });
                }
                chip
            });
            col().key(key.to_string()).w_full().gap(6.0).child(text(msg(s, words)).font(SMALL).color(c(p.text_3))).child(row().w_full().flex_wrap().gaps(6.0, 6.0).children(chips))
        }
        Row::Pager { label: words, text: page, previous, next } => row().key(key.to_string()).w_full().h(28.0).gap(4.0).items_center()
            .child(text(msg(s, words)).font(SMALL).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(button(s, previous, format!("{key}-previous"), p))
            .child(text(page.to_string()).font(SMALL).color(c(p.text_2)))
            .child(button(s, next, format!("{key}-next"), p)),
        Row::Group { head, rows: inner, .. } => {
            let mut line = row().w_full().h(32.0).px(6.0).gap(8.0).items_center().radius(8.0).child(ic(head.glyph, 16.0, c(p.text_2))).child(text(msg(s, &head.label)).font(LABEL).color(c(p.text_1)).truncate()).child(el().grow(1.0));
            if let Some(swatch) = &head.swatch {
                let target = swatch.target;
                let anchor = format!("{key}-chip");
                let mut chip = el().key(anchor.clone()).size(18.0, 18.0).radius(4.0).fill(rgb(swatch.rgb)).border(1.0, c(p.swatch_ring)).help(msg(s, &swatch.description));
                if !swatch.disabled {
                    chip = chip.on_press(move |s: &mut State| {
                        field::end(s);
                        s.properties_ui.picker_anchor = Some(anchor.clone());
                        s.send(Command::Inspector(Event::Color(target)));
                    });
                }
                line = line.child(chip);
            }
            line = line.children(head.actions.iter().enumerate().map(|(index, item)| button(s, item, format!("{key}-head-{index}"), p)));
            col().key(key.to_string()).w_full().gap(8.0).child(line).children(rows(s, inner, key, p))
        }
        Row::Slot(slot) => crate::properties::slot(s, *slot, key, p),
        // One entry of a list to pick from (a camera move, a kind of move to add): its glyph, its name over a quiet
        // caption, its own buttons at the end; pressed, it picks.
        Row::Item { row: item, caption, pick, selected } => {
            let pick = *pick;
            let mut words = col().grow(1.0).min_w(0.0).gap(1.0).child(text(msg(s, &item.label)).font(LABEL).color(c(p.text_1)).truncate());
            if let Some(caption) = caption {
                words = words.child(text(label(s, caption)).font(SMALL).color(c(p.text_3)).truncate());
            }
            let tall = caption.is_some();
            let mut line = row().key(key.to_string()).w_full().h(if tall { 44.0 } else { 32.0 }).px(8.0).gap(10.0).items_center().radius(RADIUS)
                .fill(if *selected { c(p.surface_selected) } else { Color::TRANSPARENT })
                .hover(if *selected { c(p.surface_selected_hover) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| act(s, Action::Panel(pick)))
                .child(el().size(28.0, 28.0).radius(8.0).fill(c(p.surface_sunken)).center().child(ic(item.glyph, 16.0, c(if *selected { p.accent_text } else { p.text_2 }))))
                .child(words);
            line = line.children(item.actions.iter().enumerate().map(|(index, one)| button(s, one, format!("{key}-item-{index}"), p)));
            line
        }
    }
}

/// A switch (`.ui-switch`): its track and knob, which lands on the frame of the press.
pub fn switch_view(checked: bool, p: &Palette) -> El {
    let knob = el().absolute(if checked { 16.0 } else { 2.0 }, 2.0).size(16.0, 16.0).radius(8.0).fill(if checked { c(p.switch_knob_on) } else { c(p.switch_knob_off) });
    el().size(34.0, 20.0).radius(10.0).fill(if checked { c(p.accent) } else { c(p.control_soft) }).child(knob)
}

/// A part of the panel with a view of its own (the camera monitor, IK, drawing sets, ...) that is not built yet: it
/// takes no room, rather than showing a placeholder.
fn slot(s: &State, slot: trial_shell::core::inspector::model::Slot, key: &str, p: &Palette) -> El {
    use trial_shell::core::inspector::model::Slot;
    match slot {
        Slot::CameraMonitor => {
            // The frame as the scene camera frames it, the canvas's shape, over the sunken well until the first picture.
            let width = (width(s) - 2.0 * SIDE).max(80.0);
            // Today's monitor is a 16:10 well with the camera's picture fitted inside it.
            let height = width * 10.0 / 16.0;
            let mut well = el().key(key.to_string()).w_full().h(height).radius(10.0).clip_rounded(10.0).fill(c(p.surface_sunken)).border(1.0, c(p.line_1));
            if s.properties_ui.monitor.is_some() {
                well = well.pixels_fit(&s.properties_ui.monitor_pixels, rune::SurfaceFit::Fit);
            }
            well
        }
        // The Draw workspace's tool panel is Draw's own view.
        Slot::DrawTools => crate::draw::properties(s, p),
        _ => el().key(key.to_string()),
    }
}

/// Whether a section of the model holds this slot.
fn holds(rows: &[Row], slot: trial_shell::core::inspector::model::Slot) -> bool {
    rows.iter().any(|row| match row {
        Row::Slot(one) => *one == slot,
        Row::Grid { rows, .. } | Row::Group { rows, .. } => holds(rows, slot),
        _ => false,
    })
}

/// The camera monitor follows the frame on show while the camera's Preview shows, and its worker is let go otherwise.
fn monitor(s: &mut State) -> bool {
    use trial_shell::core::inspector::model::Slot;
    let shown = s.inspector().is_some_and(|model| model.sections.iter().any(|section| section.open && holds(&section.rows, Slot::CameraMonitor)));
    if !shown {
        s.session.host_mut().camera_monitor(None);
        return std::mem::take(&mut s.properties_ui.monitor).is_some();
    }
    let pixels = ((width(s) - 2.0 * SIDE).max(80.0) * 2.0) as u32;
    s.session.host_mut().camera_monitor(Some(pixels));
    let Some(picture) = s.session.host().camera_picture() else { return false };
    let stamp = (picture.revision, picture.tick, picture.width);
    if s.properties_ui.monitor == Some(stamp) {
        return false;
    }
    s.properties_ui.monitor = Some(stamp);
    s.properties_ui.monitor_pixels.set(picture.width, picture.height, picture.rgba.to_vec());
    true
}

fn section_view(s: &State, section: &Section, first: bool, p: &Palette) -> El {
    let (id, open) = (section.id, section.open);
    let titled = section.place == Place::Titled;
    let mut card = col().key(format!("section-{id}")).w_full().gap(8.0).py(if titled && !open { 6.0 } else { 16.0 });
    if !first {
        card = card.border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1));
    }
    if let Some(title) = &section.title {
        let mut head = row().key(format!("section-{id}-head")).w_full().h(if titled { 36.0 } else { 28.0 }).gap(8.0).items_center();
        let mut toggle = row().grow(1.0).min_w(0.0).h_full().gap(8.0).items_center();
        if let Some((name, kind)) = section.badge {
            let (soft, ink) = tint(kind, p);
            toggle = toggle.child(el().size(22.0, 22.0).radius(6.0).fill(c(soft)).center().child(ic(name, 14.0, c(ink))));
        }
        toggle = toggle.child(text(label(s, title)).font(SECTION).color(c(p.text_1)).truncate()).child(el().grow(1.0));
        if titled {
            toggle = toggle.child(ic(if open { "chevron-down" } else { "chevron-right" }, 16.0, c(p.text_3)));
            toggle = toggle.mx(-8.0).px(8.0).radius(RADIUS).hover(c(p.surface_hover)).on_press(move |s: &mut State| s.send(Command::Inspector(Event::Section { id, open: !open })));
        }
        head = head.child(toggle);
        if let Some(switch) = &section.switch {
            let (toggle, checked) = (switch.toggle, switch.checked);
            let mut track = el().key(format!("section-{id}-switch")).child(switch_view(checked, p));
            if !switch.disabled {
                track = track.on_press(move |s: &mut State| s.send(Command::Inspector(Event::Toggle(toggle, !checked))));
            }
            head = head.child(track);
        }
        head = head.children(section.actions.iter().enumerate().map(|(index, item)| button(s, item, format!("section-{id}-action-{index}"), p)));
        card = card.child(head);
    }
    if open || section.title.is_none() {
        card = card.children(rows(s, &section.rows, &format!("section-{id}"), p));
    }
    card
}

/// The quick actions under the target: tiles of a glyph over a short word, groups apart by a little space.
fn quick_row(s: &State, context: &str, p: &Palette) -> El {
    let items = quick::actions(context);
    let mut line = row().key("quick").w_full().gap(4.0).pt(4.0);
    let mut group = None;
    for (index, item) in items.iter().enumerate() {
        if group.is_some_and(|group| group != item.group) {
            line = line.child(el().w(4.0));
        }
        group = Some(item.group);
        let (command, shift, danger) = (item.command, item.shift, item.danger);
        let word = msg(s, &item.word);
        let weight = word.chars().count().max(4) as f32;
        let tile = col().key(format!("quick-{index}")).grow(weight).min_w(0.0).h(52.0).px(4.0).gap(3.0).center().radius(RADIUS).fill(c(p.surface_sunken))
            .hover(if danger { c(p.danger_soft) } else { c(p.surface_hover) })
            .help(msg(s, &item.label))
            .child(ic(item.icon, 18.0, c(p.text_2)))
            .child(text(word).font(TILE).color(c(p.text_1)).truncate())
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                field::end(s);
                let id: CommandId = match shift {
                    Some(shift) if tx.mods().shift => shift,
                    _ => command,
                };
                s.run(id);
            });
        line = line.child(tile);
    }
    line
}

/// The panel's width, as the docking model solved it.
pub fn width(s: &State) -> f32 {
    let dock = s.session.core().dock();
    dock.layout()
        .groups()
        .iter()
        .find(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "properties"))
        .and_then(|group| dock.solution().groups.get(&group.id))
        .map(|rect| rect.w as f32)
        .unwrap_or(trial_shell::look::PROPERTIES)
}

fn header(s: &State, inspector: &trial_shell::core::inspector::model::Inspector, p: &Palette) -> El {
    let renaming = s.properties_ui.typing.as_ref().is_some_and(|typing| typing.target == Target::Rename);
    let mut line = row().key("target").w_full().h(44.0).gap(8.0).items_center();
    if let Some(glyph) = inspector.target.glyph {
        line = line.child(ic(glyph, 16.0, c(p.text_2)));
    }
    if renaming {
        let input = text_input(&s.properties_ui.typing.as_ref().map(|typing| typing.edit.clone()).unwrap_or_default(), NAME)
            .key("target-input")
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .h(32.0)
            .px(6.0)
            .radius(8.0)
            .fill(c(p.surface))
            .border(1.5, c(p.accent_line))
            .color(c(p.text_1))
            .caret(c(p.accent), c(p.text_selection))
            .on_edit(field::edit)
            .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| field::key(s, event, tx));
        line = line.child(input);
    } else {
        let mut name = text(label(s, &inspector.target.name)).key("target-name").font(NAME).color(c(p.text_1)).truncate();
        if inspector.target.rename.is_some() {
            name = name.on_double_press(|s: &mut State| {
                let words = s.inspector().map(|model| label(s, &model.target.name)).unwrap_or_default();
                field::begin(s, Target::Rename, words);
            });
        }
        line = line.child(row().grow(1.0).min_w(0.0).child(name));
    }
    let open = s.properties_ui.menu == Some(menu::Open::More);
    let mut more = icon_button("target-more", "more", 28.0, 16.0, p).on_press_tx(|s: &mut State, tx: &mut Tx| menu::toggle(s, tx, menu::Open::More));
    if open {
        more = more.fill(c(p.surface_selected));
    }
    line.child(more)
}

pub fn body(s: &State, body: El, p: &Palette) -> El {
    let Some(inspector) = s.inspector() else {
        return body;
    };
    let local = &s.properties_ui;
    let local_version = local.version();
    let mut list = col().key("properties-list").w_full().px(SIDE).pb(if inspector.library { 60.0 } else { 16.0 });
    list = list.child(header(s, &inspector, p));
    if let Some(scope) = &inspector.scope {
        list = list.child(row().key("scope").w_full().h(28.0).gap(8.0).items_center().child(text(msg(s, &scope.label)).font(SMALL).color(c(p.accent_text)).truncate()).child(el().grow(1.0)).child(button(s, &scope.stop, "scope-stop".to_string(), p)));
    }
    if let Some(context) = inspector.quick {
        list = list.child(quick_row(s, context, p)).child(el().h(12.0));
    }
    let versions = local.versions(&inspector.sections);
    let mut first = inspector.quick.is_some() == false;
    for (index, (one, version)) in inspector.sections.iter().zip(versions).enumerate() {
        // Draw's tool panel is drawn from Draw's own state, whose version is not the inspector's.
        let draw = if one.id == "drawing" { crate::draw::version(s).rotate_left(29) } else { 0 };
        let built = memo_with_hash(format!("section-{}", one.id), version ^ local_version.rotate_left(17) ^ index as u64 ^ draw, || section_view(s, one, first, p));
        list = list.child(built);
        first = false;
    }
    let mut panel = body.child(el().key("properties-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(list));
    if inspector.library {
        panel = panel.child(
            col().key("add-to-library-bar").absolute(0.0, 0.0).w_full().h_full().justify_end().child(
                row().key("add-to-library").w_full().h(48.0).px(SIDE).gap(8.0).items_center().fill(c(p.surface)).border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1))
                    .child(ic("plus", 16.0, c(p.text_2)))
                    .child(text(msg(s, &trial_shell::core::i18n::Msg::new("userLibrary.addToLibrary"))).font(LABEL).color(c(p.text_1)))
                    .hover(c(p.surface_hover))
                    .on_press(|s: &mut State| {
                        field::end(s);
                        s.run(CommandId::AddToLibrary);
                    }),
            ),
        );
    }
    panel
}

/// Whatever Properties shows over the window: an open select or More menu, the colour picker.
pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    let mut out = Vec::new();
    out.extend(menu::overlay(s, p));
    out.extend(picker::overlay(s, p));
    out
}

/// What this part keeps for itself between frames: the field being typed in (the toolkit's editor), the label being
/// scrubbed, an open menu, the colour row the picker hangs from, and the versions that spare unchanged sections a
/// rebuild.
#[derive(Default)]
pub struct Local {
    pub typing: Option<field::Typing>,
    pub spare: TextEdit,
    pub scrubbing: Option<trial_shell::core::inspector::property::PropertyKey>,
    pub menu: Option<menu::Open>,
    pub picker_anchor: Option<String>,
    pub picker: picker::Local,
    /// The camera monitor's picture on show (its revision, frame and width) and its pixels.
    pub monitor: Option<(u64, u32, u32)>,
    pub monitor_pixels: rune::Pixels,
    sections: RefCell<Vec<(Section, u64)>>,
    next: std::cell::Cell<u64>,
}

impl Local {
    /// A version per section, bumped only when its model changed.
    fn versions(&self, sections: &[Section]) -> Vec<u64> {
        let mut seen = self.sections.borrow_mut();
        let mut out = Vec::with_capacity(sections.len());
        let mut next_seen = Vec::with_capacity(sections.len());
        for section in sections {
            let version = match seen.iter().position(|(old, _)| old.id == section.id) {
                Some(at) if seen[at].0 == *section => seen[at].1,
                _ => {
                    self.next.set(self.next.get() + 1);
                    self.next.get()
                }
            };
            next_seen.push((section.clone(), version));
            out.push(version);
        }
        *seen = next_seen;
        out
    }

    /// What of this part's own state every section reads (typing, scrubbing, the open picker), as one number.
    fn version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Some(typing) = &self.typing {
            format!("{:?}", typing.target).hash(&mut hasher);
            typing.edit.hash(&mut hasher);
        }
        format!("{:?}{:?}{:?}", self.scrubbing, self.menu, self.monitor).hash(&mut hasher);
        hasher.finish()
    }
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(s: &mut State, _tx: &mut rune::Tx) -> bool {
    let mut touched = field::poll(s);
    touched |= picker::poll(s);
    touched |= monitor(s);
    // A field whose row went away (another selection, an undo) is left.
    if let Some(Target::Number(key)) = s.properties_ui.typing.as_ref().map(|typing| typing.target) {
        if s.inspector().is_some_and(|model| model.number(key).is_none()) {
            s.properties_ui.typing = None;
            touched = true;
        }
    }
    touched
}

/// A key nobody above took. True when this part used it.
pub fn key(s: &mut State, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    if menu::key(s, event, tx) {
        return true;
    }
    // F2 renames the target, as today's header does.
    if matches!(event.key, rune::Key::Function(2)) && s.inspector().is_some_and(|model| model.target.rename.is_some()) {
        let words = s.inspector().map(|model| label(s, &model.target.name)).unwrap_or_default();
        field::begin(s, Target::Rename, words);
        return true;
    }
    false
}

#[allow(dead_code)]
fn anchor_side() -> (Side, Align) {
    (Side::Bottom, Align::Start)
}
