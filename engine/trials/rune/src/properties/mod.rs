//! The Properties panel, drawn from the inspector's view model (`styk_core::inspector::model`): its target, its
//! sections and every kind of row. Buttons, switches, choices and section toggles are the core's commands.

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, SMALL, TITLE, c, ic, icon_button, label, msg, rgb, segmented};
use rune::{Color, El, ScrollSpec, col, el, row, text};
use trial_shell::core::commands::Command;
use trial_shell::core::inspector::Event;
use trial_shell::core::inspector::model::{Action, Button, NumberRow, Paint, Ratio, Row, Section, Tint};
use trial_shell::look::{Palette, Rgba};

fn act(s: &mut State, action: Action) {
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

/// A value in its well: the label, the value, the unit.
fn well(key: String, p: &Palette) -> El {
    row().key(key).grow(1.0).min_w(0.0).h(40.0).px(10.0).gap(6.0).items_center().radius(9.0).fill(c(p.surface_well)).hover(c(p.surface_hover))
}

fn number(s: &State, number: &NumberRow, key: String, p: &Palette) -> El {
    let value = if number.mixed { "Mixed".to_string() } else { format!("{:.*}", number.display_precision as usize, number.value) };
    let ink = if number.disabled { c(p.text_disabled) } else { c(p.text_1) };
    well(key, p)
        .child(text(label(s, &number.label)).font(SMALL).color(c(p.text_3)))
        .child(text(value).font(LABEL).color(ink))
        .child(text(number.unit).font(SMALL).color(c(p.text_3)))
}

/// A button of the panel: a tile (icon over words), or words in a line when the model says so.
fn button(s: &State, button: &Button, key: String, tile: bool, p: &Palette) -> El {
    let action = button.action;
    let on = button.pressed == Some(true);
    let ink = if button.disabled { c(p.text_disabled) } else if on { c(p.accent_text) } else { c(p.text_1) };
    let words = msg(s, &button.label);
    let mut one = if tile { col().grow(1.0).min_w(0.0).h(48.0).gap(3.0).center() } else { row().h(30.0).px(10.0).gap(6.0).items_center() };
    one = one.key(key).radius(10.0).fill(if on { c(p.surface_selected) } else { c(p.surface_raised) });
    if button.outline {
        one = one.border(1.0, c(p.line_2));
    }
    if !button.disabled {
        one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| act(s, action));
    }
    if let Some(name) = button.icon {
        one = one.child(ic(name, 16.0, ink));
    }
    if tile || button.text || button.icon.is_none() {
        one = one.child(text(words).font(if tile { SMALL } else { LABEL }).color(ink).truncate());
    }
    one
}

fn rows(s: &State, rows: &[Row], path: &str, p: &Palette) -> Vec<El> {
    rows.iter().enumerate().map(|(index, one)| row_view(s, one, &format!("{path}-{index}"), p)).collect()
}

fn row_view(s: &State, one: &Row, key: &str, p: &Palette) -> El {
    match one {
        Row::Grid { ratio, rows: cells } => {
            // Two to a line, as today's panel lays its fields out; the first is the wider one in a 3:2 grid.
            let lines = cells.chunks(2).enumerate().map(|(line, pair)| {
                let children = pair.iter().enumerate().map(|(index, cell)| {
                    let grown = if *ratio == Ratio::ThreeTwo && index == 0 { 1.5 } else { 1.0 };
                    el().grow(grown).min_w(0.0).child(row_view(s, cell, &format!("{key}-{line}-{index}"), p))
                });
                row().w_full().gap(8.0).children(children)
            });
            col().key(key.to_string()).w_full().gap(8.0).children(lines)
        }
        Row::Number(field) => row().w_full().child(number(s, field, key.to_string(), p)),
        Row::Stepper(stepper) => {
            let (down, up) = (stepper.down.action, stepper.up.action);
            row().key(key.to_string()).w_full().gap(4.0).items_center()
                .child(number(s, &stepper.field, format!("{key}-field"), p))
                .child(icon_button(format!("{key}-down"), "step-down", 28.0, 14.0, p).on_press(move |s: &mut State| act(s, down)))
                .child(icon_button(format!("{key}-up"), "step-up", 28.0, 14.0, p).on_press(move |s: &mut State| act(s, up)))
        }
        Row::Select(select) => {
            let shown = select.value.as_ref().and_then(|value| select.options.iter().find(|option| option.value == *value)).map(|option| label(s, &option.label));
            let words = shown.or_else(|| select.placeholder.as_ref().map(|placeholder| msg(s, placeholder))).unwrap_or_else(|| "—".to_string());
            let mut one = well(key.to_string(), p);
            if !select.bare {
                one = one.child(text(msg(s, &select.label)).font(SMALL).color(c(p.text_3)));
            }
            row().w_full().child(one.child(text(words).font(LABEL).color(c(p.text_1)).truncate()).child(el().grow(1.0)).child(ic("chevron-down", 13.0, c(p.text_3))))
        }
        Row::Switch(switch) => {
            let (toggle, checked) = (switch.toggle, switch.checked);
            let knob = el().absolute(if checked { 16.0 } else { 2.0 }, 2.0).size(16.0, 16.0).radius(8.0).fill(if checked { c(p.switch_knob_on) } else { c(p.switch_knob_off) });
            let track = el().size(34.0, 20.0).radius(10.0).fill(if checked { c(p.accent) } else { c(p.control_soft) }).child(knob);
            let mut one = row().key(key.to_string()).w_full().h(36.0).px(2.0).gap(8.0).items_center()
                .child(text(msg(s, &switch.label)).font(BODY).color(if switch.disabled { c(p.text_disabled) } else { c(p.text_1) }))
                .child(el().grow(1.0))
                .child(track);
            if !switch.disabled {
                one = one.on_press(move |s: &mut State| s.send(Command::Inspector(Event::Toggle(toggle, !checked))));
            }
            one
        }
        Row::Text(field) => row().w_full().child(
            well(key.to_string(), p).child(text(msg(s, &field.label)).font(SMALL).color(c(p.text_3))).child(text(field.value.to_string()).font(LABEL).color(c(p.text_1)).truncate()),
        ),
        Row::Color(color) => {
            let (swatch, hex) = match &color.paint {
                Paint::Solid(solid) => (Some(rgb(*solid)), format!("{:02X}{:02X}{:02X}", solid[0], solid[1], solid[2])),
                Paint::Gradient(_) => (None, "Gradient".to_string()),
            };
            let words = color.caption.as_ref().map(|caption| label(s, caption)).unwrap_or(hex);
            let chip = el().size(16.0, 16.0).radius(4.0).fill(swatch.unwrap_or(c(p.accent))).border(1.0, c(p.swatch_ring));
            row().w_full().child(well(key.to_string(), p).child(chip).child(text(words).font(LABEL).color(c(p.text_1)).truncate()))
        }
        Row::Actions(actions) => {
            let tile = actions.items.iter().all(|item| !item.text) && actions.items.len() > 2;
            let items = actions.items.iter().enumerate().map(|(index, item)| button(s, item, format!("{key}-{index}"), tile, p));
            let mut line = row().key(key.to_string()).w_full().gap(6.0).items_center();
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
            row().w_full().child(segmented(key, &labels, chosen, (272.0 / labels.len().max(1) as f32).floor(), 32.0, None, p, move |s, index| {
                s.send(Command::Inspector(Event::Segment(segments, values[index])));
            }))
        }
        Row::Value { label: words, text: value } => row().key(key.to_string()).w_full().h(28.0).px(2.0).items_center()
            .child(text(msg(s, words)).font(BODY).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(text(label(s, value)).font(LABEL).color(c(p.text_1)).truncate()),
        Row::Meta(words) => row().key(key.to_string()).w_full().px(2.0).child(text(msg(s, words)).font(SMALL).color(c(p.text_3)).wrap()),
        Row::Caption(parts) => {
            let words = parts.iter().map(|part| label(s, part)).collect::<Vec<_>>().join(" · ");
            row().key(key.to_string()).w_full().px(2.0).child(text(words).font(SMALL).color(c(p.text_3)).truncate())
        }
        Row::Swatches { label: words, items } => {
            let chips = items.iter().enumerate().map(|(index, swatch)| {
                let target = swatch.target;
                el().key(format!("{key}-{index}")).size(22.0, 22.0).radius(6.0).fill(rgb(swatch.rgb)).border(1.0, c(p.swatch_ring)).on_press(move |s: &mut State| s.send(Command::Inspector(Event::Color(target))))
            });
            col().key(key.to_string()).w_full().gap(6.0).child(text(msg(s, words)).font(SMALL).color(c(p.text_3))).child(row().w_full().flex_wrap().gaps(6.0, 6.0).children(chips))
        }
        Row::Pager { label: words, text: page, previous, next } => row().key(key.to_string()).w_full().h(30.0).gap(6.0).items_center()
            .child(text(msg(s, words)).font(SMALL).color(c(p.text_3)))
            .child(el().grow(1.0))
            .child(button(s, previous, format!("{key}-previous"), false, p))
            .child(text(page.to_string()).font(LABEL).color(c(p.text_2)))
            .child(button(s, next, format!("{key}-next"), false, p)),
        Row::Group { head, rows: inner, .. } => {
            let mut line = row().w_full().h(32.0).gap(8.0).items_center().child(ic(head.glyph, 15.0, c(p.text_2))).child(text(msg(s, &head.label)).font(LABEL).color(c(p.text_1)).truncate()).child(el().grow(1.0));
            if let Some(swatch) = &head.swatch {
                line = line.child(el().size(16.0, 16.0).radius(4.0).fill(rgb(swatch.rgb)).border(1.0, c(p.swatch_ring)));
            }
            line = line.children(head.actions.iter().enumerate().map(|(index, item)| button(s, item, format!("{key}-head-{index}"), false, p)));
            col().key(key.to_string()).w_full().gap(8.0).padding(8.0).radius(10.0).fill(c(p.surface_sunken)).child(line).children(rows(s, inner, key, p))
        }
        // A part of the panel with a view of its own (the camera monitor, inverse kinematics, drawing sets): its place.
        Row::Slot(slot) => el().key(key.to_string()).w_full().h(44.0).radius(10.0).fill(c(p.surface_sunken)).center().child(text(format!("{slot:?} · not built yet")).font(SMALL).color(c(p.text_3))),
    }
}

fn section(s: &State, section: &Section, p: &Palette) -> El {
    let (id, open) = (section.id, section.open);
    let mut card = col().key(format!("section-{id}")).w_full().gap(10.0);
    if let Some(title) = &section.title {
        let mut head = row().key(format!("section-{id}-head")).w_full().h(30.0).gap(8.0).items_center().on_press(move |s: &mut State| s.send(Command::Inspector(Event::Section { id, open: !open })));
        if let Some((name, kind)) = section.badge {
            let (soft, ink) = tint(kind, p);
            head = head.child(el().size(22.0, 22.0).radius(7.0).fill(c(soft)).center().child(ic(name, 14.0, c(ink))));
        }
        head = head.child(text(label(s, title)).font(TITLE).color(c(p.text_1))).child(el().grow(1.0));
        head = head.children(section.actions.iter().enumerate().map(|(index, item)| button(s, item, format!("section-{id}-action-{index}"), false, p)));
        head = head.child(ic(if open { "chevron-down" } else { "chevron-right" }, 14.0, c(p.text_3)));
        card = card.child(head);
    }
    if open || section.title.is_none() {
        if let Some(switch) = &section.switch {
            card = card.child(row_view(s, &Row::Switch(switch.clone()), &format!("section-{id}-switch"), p));
        }
        card = card.children(rows(s, &section.rows, &format!("section-{id}"), p));
    }
    card
}

pub fn body(s: &State, body: El, p: &Palette) -> El {
    let Some(inspector) = s.inspector() else {
        return body.center().child(text("Nothing to show yet").font(BODY).color(c(p.text_3)));
    };
    let name = label(s, &inspector.target.name);
    let mut list = col().key("properties-list").w_full().px(16.0).pb(16.0).gap(14.0).child(
        row().key("target").w_full().h(40.0).gap(8.0).items_center()
            .child(ic(inspector.target.glyph.unwrap_or("person"), 16.0, c(p.text_2)))
            .child(text(name).font(HEAD).color(c(p.text_1)).truncate())
            .child(el().grow(1.0))
            .child(icon_button("target-more", "more", 28.0, 16.0, p)),
    );
    for (index, one) in inspector.sections.iter().enumerate() {
        if index > 0 && one.title.is_some() {
            list = list.child(el().w_full().h(1.0).fill(c(p.line_1)));
        }
        list = list.child(section(s, one, p));
    }
    let mut panel = body.child(el().key("properties-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(list));
    if inspector.library {
        panel = panel.child(
            row().key("add-to-library").absolute(0.0, 0.0).w_full().h_full().items_end().child(
                row().w_full().h(44.0).px(20.0).gap(8.0).items_center().fill(c(p.surface)).child(ic("plus", 15.0, c(p.text_2))).child(text("Add to library").font(LABEL).color(c(p.text_1))).child(el().grow(1.0)).child(text("").color(Color::TRANSPARENT)),
            ),
        );
    }
    panel
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(_s: &mut State, _tx: &mut rune::Tx) -> bool {
    false
}

/// A key nobody above took. True when this part used it.
pub fn key(_s: &mut State, _event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    false
}
