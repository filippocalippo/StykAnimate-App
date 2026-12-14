//! The `selection` section: what is selected and the Properties panel's sections, their rows flattened with their options
//! and buttons (the header's rename and scope line and the Background dialog are the `properties` section's).

use std::sync::Arc;

use styk_core::i18n::Presentation;
use styk_core::inspector::model::{Action, Button, Inspector, Paint, Row};
use styk_host::Host;

use super::Sources;
use crate::wire::Writer;

/// A button as the facts carry it.
pub(crate) struct Press {
    pub label: String,
    pub icon: &'static str,
    pub command: &'static str,
    pub enabled: bool,
    pub pressed: u8,
    pub color: i32,
    pub tip: String,
}

impl Press {
    fn of(p: &Presentation, button: &Button) -> Press {
        Press {
            label: p.text(&button.label),
            icon: button.icon.unwrap_or(""),
            command: match button.action { Action::Command(id) => id.id(), Action::Panel(_) => "" },
            enabled: !button.disabled,
            pressed: button.pressed.map_or(0, |on| if on { 2 } else { 1 }),
            color: -1,
            tip: button.tip.as_ref().map(|tip| p.text(tip)).unwrap_or_default(),
        }
    }
}

/// A Properties row as one line: its kind, its label, what it shows, its options and buttons.
pub(crate) struct Line {
    pub kind: u8,
    pub depth: u8,
    pub label: String,
    pub text: String,
    pub number: f64,
    pub on: bool,
    pub enabled: bool,
    pub unit: &'static str,
    pub min: f64,
    pub max: f64,
    pub precision: u8,
    pub mixed: bool,
    pub pending: bool,
    pub color: i32,
    pub options: Vec<(String, String, bool)>,
    pub buttons: Vec<Press>,
}

fn rgb(color: [u8; 3]) -> i32 { (i32::from(color[0]) << 16) | (i32::from(color[1]) << 8) | i32::from(color[2]) }

/// The rows of a section in the order the panel shows them, a grid's and a group's rows after it one level deeper: the
/// order `EditProperty` and `PressButton` count rows in.
pub(crate) fn walk<'a>(rows: &'a [Row], depth: u8, out: &mut Vec<(u8, &'a Row)>) {
    for row in rows {
        out.push((depth, row));
        if let Row::Grid { rows, .. } | Row::Group { rows, .. } = row {
            walk(rows, depth.saturating_add(1), out);
        }
    }
}

/// The row at `index` of a section's walk.
pub(crate) fn nth(rows: &[Row], index: usize) -> Option<&Row> {
    let mut out = Vec::new();
    walk(rows, 0, &mut out);
    out.get(index).map(|(_, row)| *row)
}

pub(crate) fn flatten(host: &Host, rows: &[Row]) -> Vec<Line> {
    let p = host.core.presentation();
    let mut walked = Vec::new();
    walk(rows, 0, &mut walked);
    walked.into_iter().map(|(depth, row)| {
        let line = |kind: u8, label: String, text: String| Line {
            kind, depth, label, text, number: f64::NAN, on: false, enabled: true, unit: "", min: f64::NAN, max: f64::NAN, precision: 0,
            mixed: false, pending: false, color: -1, options: Vec::new(), buttons: Vec::new(),
        };
        let number_line = |kind: u8, number: &styk_core::inspector::model::NumberRow| Line {
            number: number.value,
            text: if number.mixed || number.pending { String::new() } else { p.number(number.value) },
            enabled: !number.disabled && !number.pending,
            unit: number.unit,
            min: number.min,
            max: number.max,
            precision: number.precision.min(255) as u8,
            mixed: number.mixed,
            pending: number.pending,
            ..line(kind, p.label(&number.label), String::new())
        };
        match row {
            Row::Grid { .. } => line(17, String::new(), String::new()),
            Row::Number(number) => number_line(1, number),
            Row::Stepper(stepper) => Line { buttons: vec![Press::of(&p, &stepper.down), Press::of(&p, &stepper.up)], ..number_line(2, &stepper.field) },
            Row::Select(select) => Line {
                enabled: !select.disabled,
                options: select.options.iter().map(|option| (option.value.to_string(), p.label(&option.label), !option.disabled)).collect(),
                ..line(3, p.text(&select.label), select.value.as_deref().unwrap_or("").to_string())
            },
            Row::Switch(switch) => Line { on: switch.checked, enabled: !switch.disabled, ..line(4, p.text(&switch.label), String::new()) },
            Row::Text(text) => Line { enabled: !text.disabled, ..line(5, p.text(&text.label), text.value.to_string()) },
            Row::Color(color) => Line {
                enabled: !color.disabled,
                color: match &color.paint { Paint::Solid(value) => rgb(*value), Paint::Gradient(spec) => spec.stops.first().map_or(-1, |stop| rgb(stop.rgb())) },
                mixed: color.mixed,
                ..line(6, p.text(&color.label), color.caption.as_ref().map(|caption| p.label(caption)).unwrap_or_default())
            },
            Row::Actions(actions) => Line {
                buttons: actions.items.iter().map(|button| Press::of(&p, button)).collect(),
                ..line(7, actions.label.as_ref().map(|label| p.text(label)).unwrap_or_default(), actions.items.iter().map(|button| p.text(&button.label)).collect::<Vec<_>>().join(", "))
            },
            Row::Segmented(segmented) => Line {
                options: segmented.options.iter().map(|(value, label)| (value.to_string(), p.text(label), true)).collect(),
                ..line(8, p.text(&segmented.description), segmented.value.to_string())
            },
            Row::Value { label, text } => line(9, p.text(label), p.label(text)),
            Row::Meta(text) => line(10, String::new(), p.text(text)),
            Row::Item { row, caption, selected, .. } => Line {
                on: *selected,
                buttons: std::iter::once(Press { label: p.text(&row.label), icon: row.glyph, command: "", enabled: true, pressed: 0, color: -1, tip: String::new() })
                    .chain(row.actions.iter().map(|button| Press::of(&p, button))).collect(),
                ..line(11, p.text(&row.label), caption.as_ref().map(|caption| p.label(caption)).unwrap_or_default())
            },
            Row::Caption(labels) => line(12, String::new(), labels.iter().map(|label| p.label(label)).collect::<Vec<_>>().join(" · ")),
            Row::Swatches { label, items } => Line {
                buttons: items.iter().map(|swatch| Press { label: p.text(&swatch.description), icon: "", command: "", enabled: !swatch.disabled, pressed: 0, color: rgb(swatch.rgb), tip: String::new() }).collect(),
                ..line(13, p.text(label), String::new())
            },
            Row::Pager { label, text, previous, next } => Line { buttons: vec![Press::of(&p, previous), Press::of(&p, next)], ..line(14, p.text(label), text.to_string()) },
            Row::Group { label, head, .. } => Line {
                color: head.swatch.as_ref().map_or(-1, |swatch| rgb(swatch.rgb)),
                buttons: head.swatch.iter().map(|swatch| Press { label: p.text(&swatch.description), icon: "", command: "", enabled: !swatch.disabled, pressed: 0, color: rgb(swatch.rgb), tip: String::new() })
                    .chain(head.actions.iter().map(|button| Press::of(&p, button))).collect(),
                ..line(15, p.text(label), p.text(&head.label))
            },
            Row::Slot(_) => line(16, String::new(), String::new()),
        }
    }).collect()
}

fn write_buttons(rec: &mut crate::wire::Rec<'_>, name: &str, buttons: &[Press]) {
    rec.list(name, buttons.len(), |k, button| {
        let press = &buttons[k];
        button.str("label", &press.label).str("icon", press.icon).str("command", press.command).bool("enabled", press.enabled).u8("pressed", press.pressed).i32("color", press.color).str("tip", &press.tip);
    });
}

fn write_lines(rec: &mut crate::wire::Rec<'_>, name: &str, lines: &[Line]) {
    rec.list(name, lines.len(), |j, row| {
        let line = &lines[j];
        row.u8("kind", line.kind)
            .u8("depth", line.depth)
            .str("label", &line.label)
            .str("text", &line.text)
            .f64("number", line.number)
            .bool("on", line.on)
            .bool("enabled", line.enabled)
            .str("unit", line.unit)
            .f64("min", line.min)
            .f64("max", line.max)
            .u8("precision", line.precision)
            .bool("mixed", line.mixed)
            .bool("pending", line.pending)
            .i32("color", line.color)
            .list("options", line.options.len(), |k, option| {
                let (value, label, enabled) = &line.options[k];
                option.str("value", value).str("label", label).bool("enabled", *enabled);
            });
        write_buttons(row, "buttons", &line.buttons);
    });
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    use styk_core::color_picker::{model::Body, palette::View};
    let host = sources.host;
    let picker = host.core.color_picker();
    let p = host.core.presentation();
    let selection = host.core.documents.active().and_then(|document| document.selection().ok().cloned());
    let (figure, figures, joint) = match &selection {
        Some(selection) => (selection.uid.unwrap_or(u32::MAX), selection.uids.len().max(usize::from(selection.uid.is_some())) as u32, selection.joint as i32),
        None => (u32::MAX, 0, -1),
    };
    let inspector: Option<&Arc<Inspector>> = host.core.inspector().model();
    let (kind, kind_label, name) = match inspector {
        Some(model) => (model.target.selection.to_string(), p.label(&model.target.kind_label), p.label(&model.target.name)),
        None => (String::new(), String::new(), String::new()),
    };
    type SectionLines = (String, String, bool, Vec<Line>, Vec<Press>, Vec<Line>);
    let sections: Vec<SectionLines> = inspector
        .map(|model| {
            model
                .sections
                .iter()
                .map(|section| {
                    let switch = section.switch.as_ref().map(|switch| flatten(host, &[Row::Switch(switch.clone())])).unwrap_or_default();
                    (
                        section.id.to_string(),
                        section.title.as_ref().map(|title| p.label(title)).unwrap_or_default(),
                        section.open,
                        flatten(host, &section.rows),
                        section.actions.iter().map(|button| Press::of(&p, button)).collect(),
                        switch,
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    writer
        .root("Selection")
        .u32("figure", figure)
        .u32("figures", figures)
        .i32("joint", joint)
        .str("kind", &kind)
        .str("kind_label", &kind_label)
        .str("name", &name)
        .bool("pending", host.core.inspector().pending())
        .list("sections", sections.len(), |i, rec| {
            let (id, title, open, lines, actions, switch) = &sections[i];
            rec.str("id", id).str("title", title).bool("open", *open);
            write_lines(rec, "rows", lines);
            write_buttons(rec, "actions", actions);
            write_lines(rec, "switch", switch);
        })
        .list("picker", usize::from(picker.is_some()), |_, rec| {
            let Some(picker) = picker.as_ref() else { return };
            let gradient = picker.gradient.as_ref();
            let stops = gradient.map_or(&[][..], |g| g.stops.as_slice());
            let swatches = match &picker.palette.body {
                Body::Grid(grid) => &grid.swatches[..grid.swatches.len().min(64)],
                _ => &[],
            };
            rec.str("id", &picker.overlay.to_string())
                .str("title", &p.text(&picker.title))
                .str("hex", &picker.hex)
                .f64("alpha", picker.alpha.as_ref().map_or(-1., |a| a.slider))
                .bool("has_modes", picker.tabs.is_some())
                .str("kind", gradient.map_or("solid", |g| g.kind.id()))
                .f64("angle", gradient.map_or(0., |g| g.angle))
                .f64("position", gradient.map_or(0., |g| g.position as f64))
                .bool("can_add", gradient.is_some_and(|g| g.can_add))
                .bool("can_remove", gradient.is_some_and(|g| g.can_remove))
                .list("stops", stops.len(), |i, item| {
                    let stop = &stops[i];
                    item.i32("color", rgb(stop.color)).bool("selected", stop.selected).str("label", &p.text(&stop.label));
                })
                .list("swatches", swatches.len(), |i, item| {
                    let swatch = &swatches[i];
                    item.i32("color", rgb(swatch.rgb)).bool("selected", swatch.pressed).str("label", &p.text(&swatch.label));
                })
                .bool("can_save", picker.palette.add.as_ref().is_some_and(|add| add.enabled))
                .bool("recent", picker.palette.views.iter().any(|tab| tab.view == View::Recent && tab.pressed))
                .u8("eyedropper", picker.eyedropper.as_ref().map_or(0, |tool| {
                    if tool.sampling { 3 }
                    else if tool.armed { 2 }
                    else if host.core.dock().workspace() == styk_core::layout::Workspace::Draw { 0 }
                    else { 1 }
                }))
                .str("error", &picker.error.as_ref().map(|message| p.text(message)).unwrap_or_default());
        })
        .u64("camera_picture", sources.state.camera.picture.as_ref().map_or(0, |(serial, _)| *serial))
        .bool("camera_pending", sources.state.camera.pending)
        .done();
}
