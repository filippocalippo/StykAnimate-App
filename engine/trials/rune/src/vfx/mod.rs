//! The VFX panel, drawn from the core's model (`styk_core::vfx::model::Panel`): the target, Apply to, the list head
//! with Show, Paste and Add, the effects of the selection and the scene with each open effect's settings under its row,
//! the key strip, and the empty states with their starting points. Every row, value, range, label and enabled state is
//! the model's; the view sends `styk_core::vfx::Event`s and decides nothing. The popovers are in `popup`.

mod glyph;
mod popup;
mod typing;

use crate::State;
use crate::properties::{FIELD, RADIUS, SECTION, VALUE, well};
use crate::ui::{LABEL, SMALL, c, ic, label, msg, rgb};
use rune::{Color, Cursor, Drag, El, Phase, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use std::cell::RefCell;
use std::collections::HashMap;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::i18n::Msg;
use trial_shell::core::inspector::{FieldEvent, Scrub};
use trial_shell::core::number::StepKeys;
use trial_shell::core::overlay::placement::Rect;
use trial_shell::core::vfx::model::{self as m, Binding, Control, EffectRow, Field, RowId};
use trial_shell::core::vfx::{Event, SliderEvent};
use trial_shell::look::Palette;

pub use typing::Target;

fn send(s: &mut State, event: Event) {
    s.send(Command::Vfx(event));
}

/// The draft text the core holds for a field being typed in.
pub fn draft(s: &State, binding: &Binding) -> Option<String> {
    fn find<'a>(rows: &'a [EffectRow], binding: &Binding) -> Option<&'a Field> {
        rows.iter().find_map(|row| {
            row.fields.iter().find(|field| field.binding == *binding)
                .or_else(|| row.timing.as_ref().and_then(|timing| [timing.start.as_ref(), timing.duration.as_ref()].into_iter().flatten().find(|field| field.binding == *binding)))
                .or_else(|| find(&row.members, binding))
        })
    }
    let field = find(&s.session.core().vfx().model().rows, binding)?;
    match &field.control {
        Control::Number(number) => Some(number.draft.as_ref().map(|draft| draft.text.clone()).unwrap_or_else(|| number_words(number))),
        _ => None,
    }
}

fn number_words(number: &m::Number) -> String {
    let text = format!("{:.*}", number.precision, number.value);
    if text.starts_with('-') && text.trim_start_matches(['-', '0', '.']).is_empty() { text[1..].to_string() } else { text }
}

/// An action of the model: runs its command, or opens the popover it names.
fn run_action(s: &mut State, action: &m::Action) {
    typing::end(s);
    match &action.popup {
        Some(kind) => {
            s.vfx_ui.anchor = Some(format!("vfx-action-{}", action.focus.id.0));
            send(s, Event::Open { kind: kind.clone(), anchor: Rect::default(), invoker: action.focus.id, keyboard: false });
        }
        None => send(s, Event::Action { id: action.command, payload: action.payload.clone() }),
    }
}

/// A quiet icon button for a model action (a row's eye, its ⋯, Paste).
fn action_icon(s: &State, action: &m::Action, side: f32, p: &Palette) -> El {
    let key = format!("vfx-action-{}", action.focus.id.0);
    let on = action.pressed == Some(true);
    let ink = if action.disabled { c(p.text_disabled) } else if on { c(p.accent_text) } else { c(p.text_2) };
    let mut one = el().key(key).size(side, side).radius(8.0).center().child(ic(action.icon.unwrap_or("more"), 15.0, ink)).help(msg(s, &action.label));
    if !action.disabled {
        let action = action.clone();
        one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| run_action(s, &action));
    }
    one
}

/// A model action as words (Add, Combine, Save as preset).
fn action_words(s: &State, action: &m::Action, outline: bool, p: &Palette) -> El {
    let key = format!("vfx-action-{}", action.focus.id.0);
    let ink = if action.disabled { c(p.text_disabled) } else if action.danger { c(p.danger_text) } else { c(p.text_1) };
    let mut one = row().key(key).h(28.0).px(10.0).gap(6.0).items_center().radius(14.0);
    if outline {
        one = one.border(1.0, c(p.line_2));
    }
    if let Some(icon) = action.icon {
        one = one.child(ic(icon, 14.0, ink));
    }
    one = one.child(text(msg(s, &action.label)).font(LABEL).color(ink));
    if !action.disabled {
        let action = action.clone();
        one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| run_action(s, &action));
    }
    one
}

fn select_line(s: &State, key: &str, words: String, popup: Local2, disabled: bool, p: &Palette) -> El {
    let mut one = well(key.to_string(), s.vfx_ui.menu == Some(popup.clone()), disabled, p).child(text(words).font(VALUE).color(c(p.text_1)).truncate()).child(el().grow(1.0)).child(ic("chevron-down", 14.0, c(p.text_3)));
    if !disabled {
        one = one.on_press(move |s: &mut State| {
            typing::end(s);
            s.vfx_ui.menu = if s.vfx_ui.menu.as_ref() == Some(&popup) { None } else { Some(popup.clone()) };
        });
    }
    one
}

fn head(s: &State, model: &m::Panel, p: &Palette) -> El {
    row().key("vfx-head").w_full().h(36.0).mt(12.0).px(16.0).gap(6.0).items_center()
        .child(ic(model.target_icon, 16.0, c(p.text_3)))
        .child(text(label(s, &model.target)).font(crate::properties::NAME).color(c(p.text_1)).truncate())
}

fn controls(s: &State, model: &m::Panel, p: &Palette) -> El {
    let chosen = model.scopes.iter().find(|option| option.value == model.scope).map(|option| label(s, &option.label)).unwrap_or_default();
    let line = select_line(s, "vfx-scope", chosen, Local2::Scope, model.pending || model.locked, p);
    row().w_full().pt(8.0).pb(12.0).px(16.0).gap(8.0).items_center()
        .child(text(msg(s, &Msg::new("vfxInspector.applyTo"))).font(SMALL).color(c(p.text_3)))
        .child(line)
}

fn list_head(s: &State, model: &m::Panel, p: &Palette) -> El {
    let shown = model.filters.iter().find(|option| option.value == model.filter).map(|option| label(s, &option.label)).unwrap_or_default();
    let open = s.vfx_ui.menu == Some(Local2::Filter);
    let mut filter = row().key("vfx-filter").h(28.0).px(8.0).gap(4.0).items_center().radius(8.0).hover(c(p.surface_hover))
        .child(text(shown).font(TextStyleSmallStrong::get()).color(c(p.text_3)))
        .child(ic("chevron-down", 12.0, c(p.text_3)));
    if open {
        filter = filter.fill(c(p.surface_selected));
    }
    if !model.pending {
        filter = filter.on_press(|s: &mut State| {
            typing::end(s);
            s.vfx_ui.menu = if s.vfx_ui.menu == Some(Local2::Filter) { None } else { Some(Local2::Filter) };
        });
    }
    let mut line = row().key("vfx-list-head").w_full().h(36.0).px(16.0).gap(4.0).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1))
        .child(text(msg(s, &Msg::new("vfxInspector.effects"))).font(SECTION).color(c(p.text_1)))
        .child(filter)
        .child(el().grow(1.0));
    for action in model.actions.iter().filter(|action| action.command != CommandId::VfxCatalogue) {
        line = line.child(action_icon(s, action, 28.0, p));
    }
    if let Some(add) = model.actions.iter().find(|action| action.command == CommandId::VfxCatalogue) {
        line = line.child(action_words(s, add, true, p));
    }
    line
}

fn search(s: &State, model: &m::Panel, p: &Palette) -> El {
    let typing = typing::is(s, &Target::Search);
    let mut field = well("vfx-search".to_string(), typing, false, p).child(ic("search", 14.0, c(p.text_3)));
    if typing {
        field = field.child(input(s, "vfx-search-input"));
    } else {
        let query = model.query.clone();
        let words = if query.is_empty() { msg(s, &Msg::new("vfxInspector.searchEffects")) } else { query.clone() };
        field = field.child(text(words).font(VALUE).color(if query.is_empty() { c(p.text_placeholder) } else { c(p.text_1) })).cursor(Cursor::Text).on_press(move |s: &mut State| typing::begin(s, Target::Search, query.clone()));
    }
    row().w_full().px(16.0).pb(8.0).child(field)
}

/// The text field of whatever is being typed in.
fn input(s: &State, key: &str) -> El {
    let p = trial_shell::look::palette();
    text_input(&s.vfx_ui.typing.as_ref().map(|typing| typing.edit.clone()).unwrap_or_default(), VALUE)
        .key(key.to_string())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(c(p.text_1))
        .caret(c(p.accent), c(p.text_selection))
        .on_edit(typing::edit)
        .on_input_key(|s: &mut State, event: &rune::KeyEvent, tx: &mut Tx| typing::key(s, event, tx))
        .on_key_up(|s: &mut State, event: &rune::KeyEvent, _tx: &mut Tx| typing::key_up(s, event))
}

fn number_field(s: &State, field: &Field, number: &m::Number, key: &str, p: &Palette) -> El {
    let binding = field.binding.clone();
    let target = Target::Field(binding.clone());
    let typing = typing::is(s, &target);
    let live = !field.disabled;
    let scrubbing = s.vfx_ui.scrubbing.as_ref() == Some(&binding);
    let mut handle = text(label(s, &field.label)).font(SMALL).color(if scrubbing { c(p.accent_text) } else { c(p.text_3) }).truncate();
    if live {
        let scrub = binding.clone();
        handle = handle.key(format!("{key}-scrub")).cursor(Cursor::ResizeColumn).on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            let keys = StepKeys { shift: tx.mods().shift, alt: tx.mods().alt };
            let event = match drag.phase {
                Phase::Down => {
                    typing::end(s);
                    s.vfx_ui.scrubbing = Some(scrub.clone());
                    drag.data = 0.0;
                    Scrub::Begin
                }
                Phase::Move => {
                    let dx = f64::from(drag.dx - drag.data);
                    drag.data = drag.dx;
                    Scrub::Delta { dx, keys }
                }
                Phase::Up => {
                    s.vfx_ui.scrubbing = None;
                    if drag.cancelled() { Scrub::Cancel } else { Scrub::End }
                }
            };
            send(s, Event::Field { binding: scrub.clone(), event: FieldEvent::Scrub(event) });
        });
    }
    let mut line = well(key.to_string(), typing || scrubbing, !live, p).instant_changes().child(handle);
    if typing {
        line = line.child(input(s, &format!("{key}-input")));
    } else {
        let words = number.draft.as_ref().map(|draft| draft.text.clone()).unwrap_or_else(|| number_words(number));
        let glued = matches!(number.unit, "°" | "%");
        let mut value = row().grow(1.0).min_w(0.0).h_full().items_center().child(text(words.clone()).font(VALUE).color(c(p.text_1)));
        if !number.unit.is_empty() {
            value = value.child(text(if glued { number.unit.to_string() } else { format!(" {}", number.unit) }).font(VALUE).color(c(p.text_2)));
        }
        if live {
            value = value.cursor(Cursor::Text).on_press(move |s: &mut State| typing::begin(s, target.clone(), words.clone()));
        }
        line = line.child(value);
    }
    if let Some(key_state) = &field.key {
        let (binding, on) = (binding.clone(), key_state.on_key);
        let mut diamond = el().key(format!("{key}-key")).size(22.0, 22.0).radius(6.0).center().child(glyph::glyph(if on { "diamond-filled" } else { "diamond" }, 12.0, if key_state.animated { c(p.accent) } else { c(p.text_3) }));
        if !key_state.disabled {
            diamond = diamond.hover(c(p.surface_hover)).on_press(move |s: &mut State| send(s, Event::Action { id: CommandId::VfxToggleKey, payload: trial_shell::core::vfx::Payload::Binding(binding.clone()) }));
        }
        line = line.child(diamond);
    }
    if !number.slider || field.disabled {
        return line;
    }
    // The slider under the field: dragging previews, the release commits one undo entry.
    let span = (number.max - number.min).max(f64::EPSILON);
    let at = ((number.value - number.min) / span).clamp(0.0, 1.0) as f32;
    let (min, max) = (number.min, number.max);
    let slide = binding.clone();
    let track = el().key(format!("{key}-slider")).instant_changes().w_full().h(14.0).cursor(Cursor::Pointer)
        .child(el().absolute(0.0, 5.0).w_full().h(4.0).radius(2.0).fill(c(p.slider_track)))
        .child(el().absolute(0.0, 5.0).h(4.0).w_frac(at).radius(2.0).fill(c(p.slider_fill)))
        .child(row().absolute(0.0, 0.0).w_full().h(14.0).child(el().w_frac(at)).child(el().ml(-7.0).size(14.0, 14.0).radius(7.0).fill(c(p.slider_thumb))))
        .on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
            let value = min + f64::from((drag.x / drag.w.max(1.0)).clamp(0.0, 1.0)) * (max - min);
            match drag.phase {
                Phase::Down => {
                    typing::end(s);
                    send(s, Event::Slider { binding: slide.clone(), event: SliderEvent::Begin });
                    send(s, Event::Slider { binding: slide.clone(), event: SliderEvent::Move { value } });
                }
                Phase::Move => send(s, Event::Slider { binding: slide.clone(), event: SliderEvent::Move { value } }),
                Phase::Up => send(s, Event::Slider { binding: slide.clone(), event: if drag.cancelled() { SliderEvent::Cancel } else { SliderEvent::End } }),
            }
        });
    col().w_full().gap(6.0).child(line).child(row().w_full().px(10.0).child(track))
}

fn field_view(s: &State, field: &Field, key: &str, p: &Palette) -> El {
    match &field.control {
        Control::Number(number) => number_field(s, field, number, key, p),
        Control::Toggle(on) => {
            let (binding, value) = (field.binding.clone(), !*on);
            let mut line = row().key(key.to_string()).w_full().h(FIELD).pl(10.0).pr(8.0).items_center().radius(RADIUS).fill(c(p.surface_sunken))
                .child(text(label(s, &field.label)).font(SMALL).color(c(p.text_3)))
                .child(el().grow(1.0))
                .child(crate::properties::switch_view(*on, p));
            if field.disabled {
                line = line.opacity(0.5);
            } else {
                line = line.on_press(move |s: &mut State| {
                    typing::end(s);
                    send(s, Event::Toggle { binding: binding.clone(), value });
                });
            }
            line
        }
        Control::Choice { value, options } => {
            let shown = options.iter().find(|option| option.value == *value).map(|option| label(s, &option.label)).unwrap_or_default();
            let mut line = well(key.to_string(), s.vfx_ui.menu == Some(Local2::Choice(field.binding.clone())), field.disabled, p)
                .child(text(label(s, &field.label)).font(SMALL).color(c(p.text_3)))
                .child(text(shown).font(VALUE).color(c(p.text_1)).truncate())
                .child(el().grow(1.0))
                .child(ic("chevron-down", 14.0, c(p.text_3)));
            if !field.disabled {
                let binding = field.binding.clone();
                let anchor = key.to_string();
                line = line.on_press(move |s: &mut State| {
                    typing::end(s);
                    s.vfx_ui.anchor = Some(anchor.clone());
                    let open = Local2::Choice(binding.clone());
                    s.vfx_ui.menu = if s.vfx_ui.menu.as_ref() == Some(&open) { None } else { Some(open) };
                });
            }
            line
        }
        Control::Paint(paint) => {
            let stops: Vec<(f32, Color)> = paint.stops.iter().take(8).map(|stop| (stop.offset as f32, rgb(stop.color))).collect();
            let chip = if stops.len() > 1 { el().size(16.0, 16.0).radius(4.0).linear_gradient(std::f32::consts::FRAC_PI_2, stops) } else { el().size(16.0, 16.0).radius(4.0).fill(stops.first().map(|stop| stop.1).unwrap_or(Color::WHITE)) };
            let mut line = well(key.to_string(), false, field.disabled, p)
                .child(text(label(s, &field.label)).font(SMALL).color(c(p.text_3)))
                .child(chip.border(1.0, c(p.swatch_ring)))
                .child(text(label(s, &paint.caption)).font(VALUE).color(c(p.text_1)).truncate());
            if let (Some(kind), false) = (field.popup.clone(), field.disabled) {
                let (invoker, anchor) = (field.focus.id, key.to_string());
                line = line.on_press(move |s: &mut State| {
                    typing::end(s);
                    s.vfx_ui.anchor = Some(anchor.clone());
                    // The core opens the shared colour picker on this paint: it sits beside the field, as Properties' does.
                    s.properties_ui.picker_anchor = Some(anchor.clone());
                    send(s, Event::Open { kind: kind.clone(), anchor: Rect::default(), invoker, keyboard: false });
                });
            }
            line
        }
    }
}

fn find_action(row: &EffectRow, command: CommandId) -> Option<&m::Action> {
    row.actions.iter().find(|action| action.command == command)
}

/// One effect: its row (tile, name, frame range, the eye, ⋯, the chevron) and, open, its settings.
fn entry(s: &State, row_model: &EffectRow, key: &str, member: bool, p: &Palette) -> El {
    let id = row_model.id.clone();
    let open = row_model.expanded;
    let dragging = s.session.core().vfx().model().row_drag.as_ref().is_some_and(|drag| drag.drop_target.as_ref() == Some(&id));
    let mut item = row().key(format!("{key}-item")).w_full().h(36.0).pl(if member { 24.0 } else { 16.0 }).pr(10.0).gap(8.0).items_center();
    if row_model.selected {
        item = item.fill(c(p.surface_selected));
    } else {
        item = item.hover(c(p.surface_hover));
    }
    if dragging {
        item = item.border(1.5, c(p.accent));
    }
    let tile = glyph::tile(row_model.icon, &row_model.category, 24.0, 14.0, 6.0, !row_model.enabled, p);
    item = item.child(tile);
    if let Some(draft) = &row_model.rename {
        let target = Target::Rename(id.clone());
        if typing::is(s, &target) {
            item = item.child(row().grow(1.0).min_w(0.0).h(28.0).px(6.0).radius(6.0).fill(c(p.surface)).border(1.5, c(p.accent_line)).items_center().child(input(s, &format!("{key}-rename"))));
        } else {
            let words = draft.text.clone();
            item = item.child(row().grow(1.0).min_w(0.0).h(28.0).px(6.0).radius(6.0).fill(c(p.surface)).border(1.5, c(p.accent_line)).items_center().child(text(words.clone()).font(LABEL).color(c(p.text_1))).on_press(move |s: &mut State| typing::begin(s, target.clone(), words.clone())));
        }
    } else {
        let mut name = col().grow(1.0).min_w(0.0).child(text(label(s, &row_model.name)).font(LABEL).color(if row_model.enabled { c(p.text_1) } else { c(p.text_3) }).truncate());
        if !member {
            name = name.child(text(label(s, &row_model.owner)).font(TextStyleMicro::get()).color(c(p.text_3)).truncate());
        }
        item = item.child(name);
    }
    if let Some(range) = &row_model.range {
        item = item.child(text(label(s, range)).font(SMALL).color(c(p.text_3)));
    }
    for command in [CommandId::VfxEnable, CommandId::VfxMenu] {
        if let Some(action) = find_action(row_model, command) {
            item = item.child(action_icon(s, action, 24.0, p));
        }
    }
    item = item.child(ic(if open { "chevron-down" } else { "chevron-right" }, 14.0, c(p.text_3)));
    let (select, reorder) = (id.clone(), row_model.can_reorder);
    item = item.on_drag(move |s: &mut State, drag: &mut Drag, _tx: &mut Tx| {
        let (x, y) = (f64::from(drag.start_x + drag.dx), f64::from(drag.start_y + drag.dy));
        match drag.phase {
            Phase::Down => {}
            Phase::Move if reorder && (drag.dx.abs() > 4.0 || drag.dy.abs() > 4.0) => {
                if s.vfx_ui.row_drag.is_none() {
                    s.vfx_ui.row_drag = Some(select.clone());
                    send(s, Event::RowDrag(trial_shell::core::vfx::RowDragEvent::Begin { row: select.clone(), x, y }));
                }
                // The row under the pointer: rows are 38 points apart in the list, closed.
                let rows = &s.session.core().vfx().model().rows;
                let at = rows.iter().position(|row| row.id == select).unwrap_or(0) as isize + (f64::from(drag.dy) / 38.0).round() as isize;
                let over = rows.get(at.clamp(0, rows.len() as isize - 1) as usize).map(|row| row.id.clone());
                send(s, Event::RowDrag(trial_shell::core::vfx::RowDragEvent::Move { x, y, over }));
            }
            Phase::Move => {}
            Phase::Up => {
                if s.vfx_ui.row_drag.take().is_some() {
                    send(s, Event::RowDrag(if drag.cancelled() { trial_shell::core::vfx::RowDragEvent::Cancel } else { trial_shell::core::vfx::RowDragEvent::End }));
                } else if !drag.cancelled() {
                    typing::end(s);
                    send(s, Event::Select(select.clone()));
                    let expanded = s.session.core().vfx().model().rows.iter().find(|row| row.id == select).is_some_and(|row| row.expanded);
                    if !expanded {
                        send(s, Event::Expand { row: select.clone(), open: true });
                    }
                }
            }
        }
    });
    let mut entry = col().key(key.to_string()).w_full().child(item);
    if !open {
        return entry;
    }
    let mut detail = col().w_full().px(16.0).py(10.0).gap(8.0).border_sides([1.0, 0.0, 1.0, 0.0], c(p.line_1));
    if let Some(aim) = &row_model.aim {
        detail = detail.child(row().w_full().h(30.0).gap(6.0).items_center().child(text(label(s, &aim.label)).font(SMALL).color(c(p.text_2)).truncate()).child(el().grow(1.0)));
    }
    let basic: Vec<&Field> = row_model.fields.iter().filter(|field| !field.advanced).collect();
    let advanced: Vec<&Field> = row_model.fields.iter().filter(|field| field.advanced).collect();
    for (index, field) in basic.iter().enumerate() {
        detail = detail.child(field_view(s, field, &format!("{key}-field-{index}"), p));
    }
    if !advanced.is_empty() {
        let (row_id, opened) = (id.clone(), row_model.advanced_open);
        detail = detail.child(
            row().key(format!("{key}-more")).w_full().h(28.0).gap(6.0).items_center().radius(8.0).hover(c(p.surface_hover))
                .child(ic(if opened { "chevron-down" } else { "chevron-right" }, 14.0, c(p.text_3)))
                .child(text(msg(s, &Msg::new("vfxClipInspector.more"))).font(LABEL).color(c(p.text_2)))
                .on_press(move |s: &mut State| send(s, Event::Advanced { row: row_id.clone(), open: !opened })),
        );
        if opened {
            for (index, field) in advanced.iter().enumerate() {
                detail = detail.child(field_view(s, field, &format!("{key}-advanced-{index}"), p));
            }
        }
    }
    for (index, member_row) in row_model.members.iter().enumerate() {
        detail = detail.child(entry_view(s, member_row, &format!("{key}-member-{index}"), true, p));
    }
    if let Some(combine) = find_action(row_model, CommandId::VfxCombine) {
        detail = detail.child(action_words(s, combine, false, p));
    }
    if let Some(timing) = &row_model.timing {
        let clip = match &id {
            RowId::Clip(clip) => Some(clip.clone()),
            _ => None,
        };
        let mut block = col().w_full().gap(8.0).pt(4.0).child(text(msg(s, &Msg::new("vfxClipInspector.timing"))).font(SECTION).color(c(p.text_1)));
        if let Some(clip) = clip {
            let whole = timing.whole_animation;
            block = block.child(
                row().w_full().h(FIELD).pl(10.0).pr(8.0).items_center().radius(RADIUS).fill(c(p.surface_sunken))
                    .child(text(msg(s, &Msg::new("vfxClipInspector.wholeAnimation"))).font(SMALL).color(c(p.text_3)))
                    .child(el().grow(1.0))
                    .child(crate::properties::switch_view(whole, p))
                    .on_press(move |s: &mut State| send(s, Event::Timing { clip: clip.clone(), whole_animation: !whole })),
            );
        }
        let pair: Vec<El> = [timing.start.as_ref(), timing.duration.as_ref()].into_iter().flatten().enumerate().map(|(index, field)| row().grow(1.0).min_w(0.0).child(field_view(s, field, &format!("{key}-timing-{index}"), p))).collect();
        if !pair.is_empty() {
            block = block.child(row().w_full().gap(8.0).children(pair));
        }
        detail = detail.child(block);
    }
    if let Some(save) = find_action(row_model, CommandId::VfxSavePreset) {
        detail = detail.child(row().w_full().pt(4.0).border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1)).child(action_words(s, save, false, p)));
    }
    entry = entry.child(detail);
    entry
}

fn entry_view(s: &State, row_model: &EffectRow, key: &str, member: bool, p: &Palette) -> El {
    entry(s, row_model, key, member, p)
}

fn empty(s: &State, model: &m::Panel, title: &Msg, p: &Palette) -> El {
    let mut block = col().key("vfx-empty").w_full().px(16.0).pt(24.0).gap(8.0).items_center()
        .child(el().size(40.0, 40.0).radius(12.0).fill(c(p.tint_fx_soft)).center().child(glyph::glyph("effects", 20.0, c(p.tint_fx_ink))))
        .child(text(msg(s, title)).font(SECTION).color(c(p.text_1)));
    if let Some(words) = &model.empty_text {
        block = block.child(text(msg(s, words)).font(SMALL).color(c(p.text_3)).wrap());
    }
    if !model.suggestions.is_empty() {
        let tiles: Vec<El> = model.suggestions.iter().enumerate().map(|(index, item)| popup::catalogue_tile(s, item, &format!("vfx-suggestion-{index}"), None, p)).collect();
        let mut grid = col().w_full().gap(8.0).pt(8.0);
        for pair in tiles.into_iter().collect::<Vec<_>>().chunks(2) {
            grid = grid.child(row().w_full().gap(8.0).children(pair.to_vec()));
        }
        block = block.child(grid);
    }
    let mut actions = row().gap(8.0).pt(4.0);
    for action in &model.empty_actions {
        actions = actions.child(action_words(s, action, true, p));
    }
    block.child(actions)
}

fn key_dock(s: &State, keys: &m::KeyNavigation, p: &Palette) -> El {
    let clip = keys.clip.clone();
    let seek = |side: &str, tick: Option<f64>, icon: &str| {
        let mut one = el().key(format!("vfx-keys-{side}")).size(28.0, 28.0).radius(8.0).center().child(ic(icon, 14.0, if tick.is_some() { c(p.text_2) } else { c(p.text_disabled) }));
        if let Some(tick) = tick {
            one = one.hover(c(p.surface_hover)).on_press(move |s: &mut State| send(s, Event::Action { id: CommandId::VfxSeek, payload: trial_shell::core::vfx::Payload::Seek(tick) }));
        }
        one
    };
    let mut line = row().key("vfx-keys").w_full().h(44.0).px(16.0).gap(6.0).items_center().border_sides([1.0, 0.0, 0.0, 0.0], c(p.line_1))
        .child(seek("previous", keys.previous, "chevron-left"))
        .child(text(label(s, &keys.label)).font(SMALL).color(c(p.text_2)).truncate())
        .child(seek("next", keys.next, "chevron-right"))
        .child(el().grow(1.0));
    if let Some(easing) = keys.easing {
        let shown = keys.easings.iter().find(|option| option.value == easing).map(|option| label(s, &option.label)).unwrap_or_default();
        line = line.child(row().w(120.0).child(select_line(s, "vfx-easing", shown, Local2::Easing, keys.disabled, p)));
    }
    let kind = keys.popup.clone();
    line.child(el().key("vfx-channels").size(28.0, 28.0).radius(8.0).center().hover(c(p.surface_hover)).child(ic("filter", 14.0, c(p.text_2))).on_press(move |s: &mut State| {
        s.vfx_ui.anchor = Some("vfx-channels".to_string());
        let _ = &clip;
        send(s, Event::Open { kind: kind.clone(), anchor: Rect::default(), invoker: trial_shell::core::focus::FocusId(0x4_0004), keyboard: false });
    }))
}

pub fn body(s: &State, body: El, p: &Palette) -> El {
    let model = s.session.core().vfx().model();
    let mut panel = col().key("vfx-panel").w_full().h_full().child(head(s, model, p));
    if !model.scopes.is_empty() {
        panel = panel.child(controls(s, model, p)).child(list_head(s, model, p));
    }
    let mut stack = col().key("vfx-stack").w_full().pb(16.0).gap(2.0);
    if model.filter == m::Filter::All && !model.scopes.is_empty() {
        stack = stack.child(search(s, model, p));
    }
    for (index, warning) in model.warnings.iter().enumerate() {
        stack = stack.child(row().key(format!("vfx-warning-{index}")).w_full().px(16.0).pb(8.0).child(row().w_full().padding(10.0).radius(8.0).fill(c(p.warning_soft)).child(text(msg(s, warning)).font(SMALL).color(c(p.warning_text)).wrap())));
    }
    match (&model.empty, model.rows.is_empty()) {
        (Some(title), true) => stack = stack.child(empty(s, model, title, p)),
        _ => {
            let pitch = 38.0;
            if model.rows_offset > 0 {
                stack = stack.child(el().h(model.rows_offset as f32 * pitch));
            }
            for row_model in &model.rows {
                let key = format!("vfx-row-{}", row_key(&row_model.id));
                stack = stack.child(memo_entry(s, row_model, &key, p));
            }
            let after = model.rows_total.saturating_sub(model.rows_offset + model.rows.len());
            if after > 0 {
                stack = stack.child(el().h(after as f32 * pitch));
            }
        }
    }
    let scroller = el().key("vfx-scroll").grow(1.0).min_h(0.0).w_full().scroll(ScrollSpec { stick_bottom: false }).child(stack);
    panel = panel.child(scroller);
    if let Some(keys) = &model.keys {
        panel = panel.child(key_dock(s, keys, p));
    }
    body.child(panel)
}

/// An effect row, built again only when its model or what the panel types in it changed.
fn memo_entry(s: &State, row_model: &EffectRow, key: &str, p: &Palette) -> El {
    use std::hash::{Hash, Hasher};
    let version = s.vfx_ui.version_of(key, row_model);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    version.hash(&mut hasher);
    if let Some(typing) = &s.vfx_ui.typing {
        format!("{:?}", typing.target).hash(&mut hasher);
        typing.edit.hash(&mut hasher);
    }
    format!("{:?}{:?}", s.vfx_ui.scrubbing, s.vfx_ui.menu).hash(&mut hasher);
    s.session.core().vfx().model().row_drag.as_ref().map(|drag| format!("{drag:?}")).hash(&mut hasher);
    rune::memo::memo_with_hash(key.to_string(), hasher.finish(), || entry(s, row_model, key, false, p))
}

fn row_key(id: &RowId) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut hasher);
    format!("{:x}", hasher.finish())
}

/// Whether two of the core's panel models draw the same: all but the frame they were made for (`identity`, not drawn)
/// and `pending`, which is set while the worker reads each new frame and cleared when its rows land: drawing it would
/// dim the panel's selects for a frame on every frame of playback (a flicker), and the rows that land run the view.
/// Nor `gizmos`: the stage's compositor draws the handles from the core's overlay on every frame. Every field is named,
/// so a field added to the model is compared until it is decided otherwise.
pub fn same_drawn(a: &m::Panel, b: &m::Panel) -> bool {
    let m::Panel { identity: _, visible, pending: _, target, target_icon, scope, scopes, filter, filters, query, total, locked, warnings, actions, rows, rows_offset, rows_total, empty, empty_text, empty_actions, viewport, row_drag, suggestions, keys, popup, presets, aim, gizmos: _ } = a;
    *visible == b.visible && *target == b.target && *target_icon == b.target_icon && *scope == b.scope && *scopes == b.scopes && *filter == b.filter && *filters == b.filters
        && *query == b.query && *total == b.total && *locked == b.locked && *warnings == b.warnings && *actions == b.actions && *rows == b.rows && *rows_offset == b.rows_offset
        && *rows_total == b.rows_total && *empty == b.empty && *empty_text == b.empty_text && *empty_actions == b.empty_actions && *viewport == b.viewport && *row_drag == b.row_drag
        && *suggestions == b.suggestions && *keys == b.keys && *popup == b.popup && *presets == b.presets && *aim == b.aim
}

/// Over the window: an open menu or select of the panel, the catalogue, the key filter, the preset dialogs.
pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    popup::overlay(s, p)
}

/// The panel's own menus (selects the core leaves to the view: Apply to, Show, a choice, the easing).
#[derive(Clone, Debug, PartialEq)]
pub enum Local2 {
    Scope,
    Filter,
    Easing,
    Choice(Binding),
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {
    pub typing: Option<typing::Typing>,
    pub spare: TextEdit,
    pub scrubbing: Option<Binding>,
    pub menu: Option<Local2>,
    pub anchor: Option<String>,
    pub row_drag: Option<RowId>,
    pub visible: Option<bool>,
    /// Catalogue previews uploaded to the toolkit, by item, with the generation they show; bounded by the catalogue.
    pub previews: RefCell<HashMap<String, (u64, rune::Pixels)>>,
    rows: RefCell<HashMap<String, (EffectRow, u64)>>,
    next: std::cell::Cell<u64>,
}

impl Local {
    fn version_of(&self, key: &str, row_model: &EffectRow) -> u64 {
        let mut rows = self.rows.borrow_mut();
        if let Some((seen, version)) = rows.get(key) {
            if seen == row_model {
                return *version;
            }
        }
        self.next.set(self.next.get() + 1);
        let version = self.next.get();
        // Bounded by the rows the core builds (its window): stale keys go once the map outgrows it.
        if rows.len() > 512 {
            rows.clear();
        }
        rows.insert(key.to_string(), (row_model.clone(), version));
        version
    }
}

/// This part's turn in the frame loop: the panel tells the core whether it shows, and typed words reach it.
pub fn poll(s: &mut State, _tx: &mut rune::Tx) -> bool {
    let dock = s.session.core().dock();
    let shown = dock.layout().groups().iter().any(|group| group.tabs.get(group.active).is_some_and(|tab| tab.kind == "vfx"));
    let mut touched = false;
    if s.vfx_ui.visible != Some(shown) {
        s.vfx_ui.visible = Some(shown);
        send(s, Event::Visible(shown));
        touched = true;
    }
    touched |= typing::poll(s);
    touched
}

/// A key nobody above took. True when this part used it.
pub fn key(s: &mut State, event: &rune::KeyEvent, _tx: &mut rune::Tx) -> bool {
    if matches!(event.key, rune::Key::Escape) {
        if s.vfx_ui.menu.take().is_some() {
            return true;
        }
        if s.session.core().vfx().model().popup.is_some() {
            send(s, Event::ClosePopup);
            return true;
        }
    }
    false
}

/// The small strong type (`--type-small-strong`) and the micro type (`--type-micro`).
struct TextStyleSmallStrong;
impl TextStyleSmallStrong {
    fn get() -> rune::TextStyle {
        rune::TextStyle::new(12.0, 600.0)
    }
}
struct TextStyleMicro;
impl TextStyleMicro {
    fn get() -> rune::TextStyle {
        rune::TextStyle::new(11.0, 500.0)
    }
}
