//! The `selection` section: what is selected and the Properties panel's sections, their rows flattened.

use std::sync::Arc;

use styk_core::inspector::model::{Inspector, Row};
use styk_host::Host;

use super::Sources;
use crate::wire::Writer;

/// A Properties row as one line: its kind, its label, and what it shows.
pub(crate) struct Line {
    pub kind: u8,
    pub depth: u8,
    pub label: String,
    pub text: String,
    pub number: f64,
    pub on: bool,
    pub enabled: bool,
}

/// A section's rows in the order the panel shows them, a grid's and a group's rows following it one level deeper: the
/// order `EditProperty` counts rows in.
pub(crate) fn flatten(host: &Host, rows: &[Row], depth: u8, out: &mut Vec<Line>) {
    let p = host.core.presentation();
    for row in rows {
        let line = |kind: u8, label: String, text: String| Line { kind, depth, label, text, number: f64::NAN, on: false, enabled: true };
        match row {
            Row::Grid { rows, .. } => {
                out.push(line(17, String::new(), String::new()));
                flatten(host, rows, depth.saturating_add(1), out);
            }
            Row::Number(number) => out.push(Line { number: number.value, text: p.number(number.value), ..line(1, p.label(&number.label), String::new()) }),
            Row::Stepper(stepper) => out.push(Line { number: stepper.field.value, text: p.number(stepper.field.value), ..line(2, p.label(&stepper.field.label), String::new()) }),
            Row::Select(select) => out.push(Line { enabled: !select.disabled, ..line(3, p.text(&select.label), select.value.as_deref().unwrap_or("").to_string()) }),
            Row::Switch(switch) => out.push(Line { on: switch.checked, enabled: !switch.disabled, ..line(4, p.text(&switch.label), String::new()) }),
            Row::Text(text) => out.push(Line { enabled: !text.disabled, ..line(5, p.text(&text.label), text.value.to_string()) }),
            Row::Color(color) => out.push(line(6, p.text(&color.label), color.caption.as_ref().map(|caption| p.label(caption)).unwrap_or_default())),
            Row::Actions(actions) => out.push(line(7, actions.label.as_ref().map(|label| p.text(label)).unwrap_or_default(), actions.items.iter().map(|button| p.text(&button.label)).collect::<Vec<_>>().join(", "))),
            Row::Segmented(segmented) => out.push(line(8, p.text(&segmented.description), segmented.value.to_string())),
            Row::Value { label, text } => out.push(line(9, p.text(label), p.label(text))),
            Row::Meta(text) => out.push(line(10, String::new(), p.text(text))),
            Row::Item { row, caption, selected, .. } => out.push(Line { on: *selected, ..line(11, p.text(&row.label), caption.as_ref().map(|caption| p.label(caption)).unwrap_or_default()) }),
            Row::Caption(labels) => out.push(line(12, String::new(), labels.iter().map(|label| p.label(label)).collect::<Vec<_>>().join(" · "))),
            Row::Swatches { label, .. } => out.push(line(13, p.text(label), String::new())),
            Row::Pager { label, text, .. } => out.push(line(14, p.text(label), text.to_string())),
            Row::Group { label, rows, .. } => {
                out.push(line(15, p.text(label), String::new()));
                flatten(host, rows, depth.saturating_add(1), out);
            }
            Row::Slot(_) => out.push(line(16, String::new(), String::new())),
        }
    }
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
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
    let sections: Vec<(String, String, bool, Vec<Line>)> = inspector
        .map(|model| {
            model
                .sections
                .iter()
                .map(|section| {
                    let mut lines = Vec::new();
                    flatten(host, &section.rows, 0, &mut lines);
                    (section.id.to_string(), section.title.as_ref().map(|title| p.label(title)).unwrap_or_default(), section.open, lines)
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
            let (id, title, open, lines) = &sections[i];
            rec.str("id", id).str("title", title).bool("open", *open).list("rows", lines.len(), |j, row| {
                let line = &lines[j];
                row.u8("kind", line.kind).u8("depth", line.depth).str("label", &line.label).str("text", &line.text).f64("number", line.number).bool("on", line.on).bool("enabled", line.enabled);
            });
        })
        .done();
}
