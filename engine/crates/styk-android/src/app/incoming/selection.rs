//! The `selection` part's messages: editing a Properties row and opening or closing a section.
//! A row is found by its section and its place in the section's walk (`facts::selection::walk`), the order the facts
//! list rows in; what it does is the panel's own event for that row (the desktop's view sends the same).

use std::sync::Arc;

use styk_core::commands::Command;
use styk_core::inspector::model::Row;
use styk_core::inspector::{Event, FieldEvent, TextEvent};

use super::{unknown, Turn};
use crate::app::facts::selection::nth;
use crate::wire::Read;

fn inspector(turn: &mut Turn, event: Event) {
    turn.host.send(Command::Inspector(event));
}

/// A number as the panel's field takes it typed.
fn typed(number: f64) -> String { number.to_string() }

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let model = turn.host.core.inspector().model().cloned();
    let section_rows = |id: &str| model.as_ref().and_then(|model| model.sections.iter().find(|section| section.id == id).cloned());
    match message {
        "CameraMonitor" => turn.state.camera.set_width(read.u32("width")?),
        "EditProperty" => {
            let id = read.str("section")?;
            let index = read.u32("row")? as usize;
            let phase = read.u8("phase")?;
            let number = read.f64("number")?;
            let text = read.str("text")?.to_string();
            let on = read.bool("on")?;
            let Some(section) = section_rows(id) else {
                turn.host.notify_failure(format!("the Properties panel has no section {id}"));
                return Ok(());
            };
            let Some(row) = nth(&section.rows, index).cloned() else {
                turn.host.notify_failure(format!("the section {id} has no row {index}"));
                return Ok(());
            };
            match row {
                Row::Number(styk_core::inspector::model::NumberRow { key, .. }) | Row::Stepper(styk_core::inspector::model::StepperRow { field: styk_core::inspector::model::NumberRow { key, .. }, .. }) => {
                    let field = |event| Command::Inspector(Event::Field(key, event));
                    match phase {
                        0 => turn.host.send(field(FieldEvent::Focus)),
                        1 if number.is_finite() => turn.host.send(field(FieldEvent::Input(typed(number)))),
                        2 => {
                            if number.is_finite() { turn.host.send(field(FieldEvent::Input(typed(number)))); }
                            turn.host.send(field(FieldEvent::Enter));
                        }
                        3 => turn.host.send(field(FieldEvent::Escape)),
                        _ => {}
                    }
                }
                Row::Switch(switch) => inspector(turn, Event::Toggle(switch.toggle, on)),
                Row::Select(select) if phase == 2 => {
                    if select.options.iter().any(|option| *option.value == *text && !option.disabled) { inspector(turn, Event::Choose(select.choice, Arc::from(text.as_str()))); }
                }
                Row::Segmented(segmented) if phase == 2 => {
                    if let Some((value, _)) = segmented.options.iter().find(|(value, _)| *value == text) { inspector(turn, Event::Segment(segmented.segments, value)); }
                }
                Row::Text(row) => {
                    let event = match phase {
                        0 => Some(TextEvent::Focus),
                        1 => Some(TextEvent::Input(text.clone())),
                        2 => {
                            inspector(turn, Event::Text(row.key, TextEvent::Input(text.clone())));
                            Some(TextEvent::Enter)
                        }
                        3 => Some(TextEvent::Escape),
                        _ => None,
                    };
                    if let Some(event) = event { inspector(turn, Event::Text(row.key, event)); }
                }
                Row::Color(color) if !color.disabled => inspector(turn, Event::Color(color.target)),
                _ => {}
            }
        }
        "ToggleSection" => {
            let id = read.str("section")?;
            match section_rows(id) {
                Some(section) => turn.host.send(Command::Inspector(Event::Section { id: section.id, open: !section.open })),
                None => turn.host.notify_failure(format!("the Properties panel has no section {id}")),
            }
        }
        "PaintControl" => {
            use styk_core::color_picker::{model::Body, palette::View, Event as Paint, PaletteEvent};
            use styk_core::inspector::paint::PaintType;
            let id = read.str("id")?.parse::<u64>().ok();
            let action = read.u8("action")?;
            let value = read.str("value")?;
            let Some(picker) = turn.host.core.color_picker().filter(|picker| Some(picker.overlay) == id) else { return Ok(()) };
            let gradient = picker.gradient.as_ref();
            let event = match action {
                0 => Paint::Close,
                1 if value.len() <= 9 => Paint::Hex(value.to_owned()),
                2 if picker.alpha.is_some() => {
                    let Ok(alpha) = value.parse::<f64>() else { return Ok(()) };
                    if !alpha.is_finite() { return Ok(()); }
                    turn.host.send(Command::ColorPicker(Paint::Alpha(alpha.clamp(0., 100.))));
                    Paint::AlphaCommit
                }
                3 if picker.tabs.is_some() => Paint::Mode { gradient: value == "gradient" },
                4 if gradient.is_some() => {
                    let Some(kind) = PaintType::from_id(value).filter(|kind| *kind != PaintType::Solid) else { return Ok(()) };
                    Paint::Kind(kind)
                }
                5 if gradient.is_some() => Paint::Angle(value.to_owned()),
                6 if gradient.is_some() => {
                    let Ok(index) = value.parse::<usize>() else { return Ok(()) };
                    if !gradient.is_some_and(|g| index < g.stops.len()) { return Ok(()); }
                    Paint::SelectStop(index)
                }
                7 if gradient.is_some_and(|g| g.can_add) => Paint::AddStop,
                8 if gradient.is_some_and(|g| g.can_remove) => Paint::RemoveStop,
                9 if gradient.is_some() => Paint::Reverse,
                10 if gradient.is_some() => Paint::Position(value.to_owned()),
                11 => Paint::Palette(PaletteEvent::View(View::Project)),
                12 => Paint::Palette(PaletteEvent::View(View::Recent)),
                13 if picker.palette.add.as_ref().is_some_and(|add| add.enabled) => Paint::Palette(PaletteEvent::Add),
                14 => {
                    let Body::Grid(grid) = &picker.palette.body else { return Ok(()) };
                    let Some(swatch) = value.parse::<usize>().ok().and_then(|i| grid.swatches.get(i)) else { return Ok(()) };
                    Paint::Palette(PaletteEvent::Use(swatch.color.clone()))
                }
                // A delayed second tap mustn't toggle the tool back. Draw routes native pen input
                // directly to its drawing surface, not the scene's picker.
                15 if matches!(value, "0" | "1")
                    && picker.eyedropper.as_ref().is_some_and(|tool| !tool.sampling && tool.armed != (value == "1"))
                    && (value == "0" || turn.host.core.dock().workspace() != styk_core::layout::Workspace::Draw) =>
                    Paint::Eyedropper,
                _ => return Ok(()),
            };
            turn.host.send(Command::ColorPicker(event));
        }
        other => return Err(unknown("selection", other)),
    }
    Ok(())
}
