//! The `properties` part's messages: the movieclip dialog, a Properties row's buttons, a section's switch, renaming the
//! target, the Background dialog. A row is found as the `selection` part's messages find it (`facts::selection::walk`).

use styk_core::commands::Command;
use styk_core::inspector::background::Event as Background;
use styk_core::inspector::model::{Action, Button, Row};
use styk_core::inspector::{Event, RenameEvent};
use styk_core::movieclips::{Contents, Event as Movieclip};

use super::{unknown, Turn};
use crate::app::facts::selection::nth;
use crate::wire::Read;

fn inspector(turn: &mut Turn, event: Event) {
    turn.host.send(Command::Inspector(event));
}

fn movieclip(turn: &mut Turn, event: Movieclip) {
    turn.host.send(Command::Movieclip(event));
}

/// A button's press: its registry command, or the panel's own action.
fn press(turn: &mut Turn, button: &Button) {
    if button.disabled { return; }
    match button.action {
        Action::Command(id) => turn.host.send(Command::Run(id)),
        Action::Panel(action) => inspector(turn, Event::Act(action)),
    }
}

pub fn handle(turn: &mut Turn, message: &str, read: &mut Read) -> Result<(), String> {
    let model = turn.host.core.inspector().model().cloned();
    let section_rows = |id: &str| model.as_ref().and_then(|model| model.sections.iter().find(|section| section.id == id).cloned());
    match message {
        "MovieclipName" => { let name = read.str("name")?.to_string(); movieclip(turn, Movieclip::Name(name)); }
        "MovieclipStart" => { let frame = read.f64("frame")?; movieclip(turn, Movieclip::Start(frame)); }
        "MovieclipEnd" => { let frame = read.f64("frame")?; movieclip(turn, Movieclip::End(frame)); }
        "MovieclipContents" => { let all = read.u8("contents")? == 1; movieclip(turn, Movieclip::Contents(if all { Contents::All } else { Contents::Selected })); }
        "MovieclipReplace" => { let on = read.bool("on")?; movieclip(turn, Movieclip::Replace(on)); }
        "MovieclipCreate" => movieclip(turn, Movieclip::Create),
        "MovieclipDialogCancel" => movieclip(turn, Movieclip::Cancel),
        "PressButton" => {
            let id = read.str("section")?;
            let index = read.u32("row")?;
            let button = read.u32("button")? as usize;
            let Some(section) = section_rows(id) else {
                turn.host.notify_failure(format!("the Properties panel has no section {id}"));
                return Ok(());
            };
            if index == u32::MAX {
                if let Some(action) = section.actions.get(button) { press(turn, action); }
                return Ok(());
            }
            match nth(&section.rows, index as usize).cloned() {
                Some(Row::Actions(actions)) => if let Some(action) = actions.items.get(button) { press(turn, action) },
                Some(Row::Stepper(stepper)) => press(turn, if button == 0 { &stepper.down } else { &stepper.up }),
                Some(Row::Pager { previous, next, .. }) => press(turn, if button == 0 { &previous } else { &next }),
                Some(Row::Item { row, pick, .. }) => match button {
                    0 => inspector(turn, Event::Act(pick)),
                    n => if let Some(action) = row.actions.get(n - 1) { press(turn, action) },
                },
                Some(Row::Swatches { items, .. }) => if let Some(swatch) = items.get(button).filter(|swatch| !swatch.disabled) { inspector(turn, Event::Color(swatch.target)) },
                Some(Row::Group { head, .. }) => {
                    let swatches = usize::from(head.swatch.is_some());
                    if button < swatches {
                        if let Some(swatch) = head.swatch.as_ref().filter(|swatch| !swatch.disabled) { inspector(turn, Event::Color(swatch.target)); }
                    } else if let Some(action) = head.actions.get(button - swatches) {
                        press(turn, action);
                    }
                }
                Some(Row::Color(color)) if !color.disabled => inspector(turn, Event::Color(color.target)),
                _ => turn.host.notify_failure(format!("the section {id} has no button {button} on row {index}")),
            }
        }
        "SwitchSection" => {
            let id = read.str("section")?;
            let on = read.bool("on")?;
            if let Some(switch) = section_rows(id).and_then(|section| section.switch) { inspector(turn, Event::Toggle(switch.toggle, on)); }
        }
        "RenameTarget" => {
            let phase = read.u8("phase")?;
            let text = read.str("text")?.to_string();
            let event = match phase {
                0 => RenameEvent::Begin,
                1 => RenameEvent::Input(text),
                2 => {
                    if !text.is_empty() {
                        inspector(turn, Event::Rename(RenameEvent::Begin));
                        inspector(turn, Event::Rename(RenameEvent::Input(text)));
                    }
                    RenameEvent::Commit
                }
                _ => RenameEvent::Cancel,
            };
            inspector(turn, Event::Rename(event));
        }
        "BackgroundSearch" => { let text = read.str("text")?.to_string(); inspector(turn, Event::Background(Background::Search(text))); }
        "BackgroundChoose" => { let id = read.u32("id")?; inspector(turn, Event::Background(Background::Choose(id))); }
        "BackgroundName" => { let text = read.str("text")?.to_string(); inspector(turn, Event::Background(Background::Name(text))); }
        "BackgroundRename" => inspector(turn, Event::Background(Background::Rename)),
        "BackgroundUse" => inspector(turn, Event::Background(Background::Use)),
        "BackgroundApply" => inspector(turn, Event::Background(Background::Apply)),
        "BackgroundClose" => inspector(turn, Event::Background(Background::Close)),
        "DrawControl" => {
            use styk_core::drawing::{brush::PRESETS, studio::{Event as Draw, Tool}};
            let current = read.u8("tool")? as usize;
            let action = read.u8("action")?;
            let index = read.u32("index")?;
            let value = read.f64("value")?;
            if !value.is_finite() || turn.host.core.dock().workspace() != styk_core::layout::Workspace::Draw { return Ok(()); }
            let studio = turn.host.core.draw().studio();
            if action != 0 && Tool::RAIL.get(current) != Some(&studio.tool()) { return Ok(()); }
            let event = match action {
                0 => Tool::RAIL.get(index as usize).copied().map(Draw::Tool),
                1 => studio.quick_bar().sliders.get(index as usize).map(|s| Draw::SliderAt(s.slider, value.clamp(0., 1.))),
                2 => studio.quick_bar().choices.get(index as usize).map(|choice| choice.event.clone()),
                3 if studio.tool() == Tool::Brush => PRESETS.get(index as usize).map(|preset| Draw::Preset(preset.id)),
                4 if index <= 0xffffff => Some(Draw::Color(channels(index))),
                5 if index <= 0xffffff => Some(Draw::SecondColor(channels(index))),
                6 => Some(Draw::SwapColors),
                7 => Some(Draw::MirrorX(value != 0.)),
                8 => Some(Draw::MirrorY(value != 0.)),
                9 => Some(Draw::FillShape(value != 0.)),
                10 => Some(Draw::SampleAll(value != 0.)),
                11 => Some(Draw::NewLayer),
                _ => None,
            };
            if let Some(event) = event { turn.host.send(Command::Draw(event)); }
        }
        "PixelFilter" => {
            use styk_core::drawing::{pixels::{Action, Adjustment}, studio::{Event as Draw, Tool}};
            let raw = read.str("token")?.parse::<u64>().ok();
            let kind = read.u8("kind")?;
            let first = read.f64("first")?;
            let second = read.f64("second")?;
            let third = read.f64("third")?;
            if ![first, second, third].iter().all(|v| v.is_finite()) || raw.is_none()
                || turn.host.core.dock().workspace() != styk_core::layout::Workspace::Draw
                || !matches!(turn.host.core.draw().studio().tool(), Tool::Select | Tool::Transform) { return Ok(()); }
            let filter = match kind {
                0 => Adjustment::Blur { radius: first.clamp(1., 64.) },
                1 => Adjustment::Hsl { hue: first.clamp(-180., 180.), saturation: second.clamp(-100., 100.), lightness: third.clamp(-100., 100.) },
                2 => Adjustment::Brightness { brightness: first.clamp(-100., 100.), contrast: second.clamp(-100., 100.) },
                3 => Adjustment::Invert,
                _ => return Ok(()),
            };
            turn.host.send(Command::Draw(Draw::Pixels { token: raw, action: Action::Filter(filter) }));
        }
        "PixelEdit" => {
            use styk_core::drawing::{pixels::{Action, Combine}, studio::{Event as Draw, Tool}};
            let raw = read.str("token")?.parse::<u64>().ok();
            let code = read.u8("action")?;
            let value = read.f64("value")?;
            if !value.is_finite() || (code != 0 && raw.is_none())
                || turn.host.core.dock().workspace() != styk_core::layout::Workspace::Draw
                || !matches!(turn.host.core.draw().studio().tool(), Tool::Select | Tool::Transform) { return Ok(()); }
            let action = match code {
                0 => Action::All,
                1 => Action::Deselect,
                2 => Action::Invert,
                3 => Action::Fill,
                4 => Action::Delete,
                5 => Action::X(value),
                6 => Action::Y(value),
                7 => Action::Angle(value),
                8 => Action::Scale(value),
                9 => Action::FlipX,
                10 => Action::FlipY,
                11 => Action::Reset,
                12 => Action::Apply,
                13 => Action::Nearest(value != 0.),
                15 => Action::Copy,
                16 => Action::Cut,
                17 => Action::Paste,
                14 => Action::Combine(match value {
                    0. => Combine::Replace, 1. => Combine::Add, 2. => Combine::Subtract, 3. => Combine::Intersect,
                    _ => return Ok(()),
                }),
                _ => return Ok(()),
            };
            turn.host.send(Command::Draw(Draw::Pixels { token: if code == 0 { None } else { raw }, action }));
        }
        "AssetWindow" => {
            let first = read.u32("first")?;
            let rows = read.u32("count")?.min(48);
            // The desktop starts the first listing when its dock shows the Library. Mobile uses a sheet,
            // not a dock, so ask the same private store explicitly once when that sheet opens.
            let opening = turn.state.library.rows == 0 && rows > 0;
            turn.state.library = crate::app::state::Rows { first_row: first, rows };
            turn.host.core.set_library_page(first as usize, rows as usize);
            if opening && !turn.host.core.library().model().available {
                turn.host.send(Command::Library(styk_core::library::Event::OpenFolder(std::sync::Arc::from(""))));
            }
        }
        "AssetAction" => {
            use styk_core::library::{model::Dialog, Event as Asset, Filter};
            let action = read.u8("action")?;
            let index = read.u32("index")? as usize;
            let value = read.str("value")?;
            let model = turn.host.core.library().model();
            let event = match action {
                0 => Some(Asset::Search(value.chars().take(256).collect())),
                1 => Filter::ALL.get(index).copied().map(Asset::Filter),
                2 => model.crumbs.get(index).map(|c| Asset::OpenFolder(c.folder.clone())),
                3 | 4 | 11 => {
                    let Some(id) = value.parse::<u64>().ok() else { return Ok(()) };
                    let Some(card) = model.cards.iter().find(|card| card.id.0 == id) else { return Ok(()) };
                    match action {
                        3 => Some(Asset::Select(card.id)),
                        4 => Some(Asset::Activate(card.id)),
                        11 if card.selected && turn.state.library.rows > 0 => Some(Asset::RestoreFromBin(card.id)),
                        _ => None,
                    }
                }
                5 if model.rename.is_some() => {
                    turn.host.send(Command::Library(Asset::RenameInput(value.chars().take(120).collect())));
                    Some(Asset::RenameCommit)
                }
                6 => Some(Asset::RenameCancel),
                7 => Some(Asset::DialogInput(value.chars().take(120).collect())),
                8 => match &model.dialog {
                    Some(Dialog::Move { rows, .. }) => rows.get(index).map(|row| Asset::DialogBrowse(row.folder.clone())),
                    _ => None,
                },
                9 => Some(Asset::DialogSubmit),
                10 => Some(Asset::DialogCancel),
                _ => None,
            };
            if let Some(event) = event {
                if matches!(event, Asset::Search(_) | Asset::Filter(_) | Asset::OpenFolder(_)) { turn.state.library.first_row = 0; }
                turn.host.send(Command::Library(event));
            }
        }
        "BackgroundPaint" => {
            use styk_core::inspector::paint::{PaintSpec, PaintType, Stop};
            let kind = read.u8("kind")?;
            let first = read.u32("first")?;
            let last = read.u32("last")?;
            let angle = read.f64("angle")?;
            if !angle.is_finite() || first > 0xffffff || last > 0xffffff { return Ok(()); }
            let paint = match kind {
                2 => PaintSpec::solid(channels(first), 1.),
                3 | 4 => PaintSpec {
                    kind: if kind == 3 { PaintType::Linear } else { PaintType::Radial },
                    angle: angle.rem_euclid(360.),
                    stops: vec![Stop::new(0., channels(first), 1.), Stop::new(1., channels(last), 1.)],
                },
                _ => return Ok(()),
            };
            inspector(turn, Event::Background(Background::Paint(paint)));
        }
        other => return Err(unknown("properties", other)),
    }
    Ok(())
}

fn channels(rgb: u32) -> [u8; 3] {
    let [_, r, g, b] = rgb.to_be_bytes();
    [r, g, b]
}
