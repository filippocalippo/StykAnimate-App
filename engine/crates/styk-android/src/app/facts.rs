//! Facts out (docs/ANDROID.md, "Commands in, facts out"): the core's models encoded by [`crate::schema`], one buffer per
//! section, published as one immutable [`Snapshot`].
//!
//! The core's thread encodes every section after each of its turns into a buffer it keeps, and compares it with what it
//! published last: a section whose bytes did not change keeps its buffer and its revision, so a reader keeps reading the
//! memory it already has and nothing crosses for it. A section that changed gets a new buffer (the only allocation) and the
//! snapshot a new serial. Readers take the current snapshot with one `try_lock` and never wait: while the core's thread
//! swaps it (a pointer exchange) a reader keeps the one it holds. Long lists cross as the window a screen asked for
//! (the timeline's rows and frames), never whole.

use std::sync::{Arc, Mutex};

use styk_core::inspector::model::{Inspector, Row};
use styk_host::Host;

use crate::schema::SECTIONS;
use crate::wire::Writer;

/// One section as published: its revision (it changes when its bytes do) and its bytes.
#[derive(Clone)]
pub struct Section {
    pub revision: u64,
    pub bytes: Arc<Vec<u8>>,
}

/// Every section at one moment.
pub struct Snapshot {
    pub serial: u64,
    pub sections: Vec<Section>,
}

/// Where the current snapshot is kept for readers.
pub struct Published {
    current: Mutex<Arc<Snapshot>>,
}

impl Published {
    pub fn new() -> Arc<Published> {
        let empty = Arc::new(Vec::new());
        Arc::new(Published { current: Mutex::new(Arc::new(Snapshot { serial: 0, sections: SECTIONS.iter().map(|_| Section { revision: 0, bytes: empty.clone() }).collect() })) })
    }

    /// The current snapshot, or `None` while the core's thread is exchanging it (the reader keeps its own): never waits.
    pub fn try_current(&self) -> Option<Arc<Snapshot>> {
        self.current.try_lock().ok().map(|current| current.clone())
    }

    fn publish(&self, snapshot: Snapshot) {
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Arc::new(snapshot);
    }
}

/// The window of the timeline the screen shows, as `TimelineWindow` set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub first_row: u32,
    pub rows: u32,
    pub first_frame: u32,
    pub frames: u32,
}

impl Default for Window {
    fn default() -> Window {
        Window { first_row: 0, rows: 32, first_frame: 0, frames: 120 }
    }
}

/// What the encoders read besides the host: the dialogs waiting for an answer.
pub struct Extra<'a> {
    pub window: Window,
    pub dialogs: &'a [(u64, styk_core::commands::DialogRequest)],
}

/// The core's thread's side: a scratch buffer and the last published section of each.
pub struct Encoders {
    scratch: Vec<Writer>,
    last: Vec<Section>,
    serial: u64,
    published: Arc<Published>,
}

impl Encoders {
    pub fn new(published: Arc<Published>) -> Encoders {
        let empty = Arc::new(Vec::new());
        Encoders { scratch: SECTIONS.iter().map(|_| Writer::default()).collect(), last: SECTIONS.iter().map(|_| Section { revision: 0, bytes: empty.clone() }).collect(), serial: 0, published }
    }

    /// Encodes every section and publishes a new snapshot when one changed. True when it did.
    pub fn publish(&mut self, host: &Host, extra: &Extra) -> bool {
        let mut changed = false;
        for (index, writer) in self.scratch.iter_mut().enumerate() {
            writer.clear();
            encode(index, writer, host, extra);
            if writer.bytes() != self.last[index].bytes.as_slice() {
                self.last[index] = Section { revision: self.last[index].revision + 1, bytes: Arc::new(writer.bytes().to_vec()) };
                changed = true;
            }
        }
        if changed {
            self.serial += 1;
            self.published.publish(Snapshot { serial: self.serial, sections: self.last.clone() });
        }
        changed
    }
}

fn encode(index: usize, writer: &mut Writer, host: &Host, extra: &Extra) {
    match SECTIONS[index].name {
        "registry" => registry(writer, host),
        "documents" => documents(writer, host),
        "playhead" => playhead(writer, host),
        "selection" => selection(writer, host),
        "timeline" => timeline(writer, host, extra.window),
        "messages" => messages(writer, host),
        "dialogs" => dialogs(writer, extra.dialogs),
        other => unreachable!("no encoder for section {other}"),
    }
}

fn registry(writer: &mut Writer, host: &Host) {
    use styk_core::commands::Disabled;
    let states = host.core.command_states();
    writer.root("Registry").list("commands", states.len(), |i, rec| {
        let state = &states[i];
        let info = state.id.info();
        let reason = match state.availability.disabled {
            None => 0,
            Some(Disabled::NotAvailable) => 1,
            Some(Disabled::Mode(_)) => 2,
            Some(Disabled::Requirement(_)) => 3,
        };
        rec.str("id", state.id.id())
            .str("label", &state.label)
            .str("category", info.category)
            .str("icon", info.icon.unwrap_or(""))
            .bool("enabled", state.availability.disabled.is_none())
            .u8("reason", reason)
            .bool("hidden", state.availability.hidden)
            .bool("toggle", info.toggle)
            .bool("checked", state.checked == Some(true))
            .bool("danger", info.danger);
    }).done();
}

fn documents(writer: &mut Writer, host: &Host) {
    let documents = &host.core.documents;
    let tabs = documents.tabs();
    let active = documents.active().map_or(0, |document| document.id().get());
    writer.root("Documents").u64("active", active).bool("opening", host.opening()).list("projects", tabs.len(), |i, rec| {
        let document = &tabs[i];
        let file = document.target().map(|target| target.path().display().to_string()).unwrap_or_default();
        rec.u64("id", document.id().get())
            .str("name", document.name())
            .str("title", &document.title())
            .bool("unsaved", document.dirty())
            .bool("saving", false)
            .str("file", &file);
    }).done();
}

fn playhead(writer: &mut Writer, host: &Host) {
    let timeline = host.core.timeline();
    let model = timeline.model();
    let stage = host.stage();
    let shown_tick = stage.as_ref().and_then(|stage| stage.shown_tick()).unwrap_or(-1.0);
    let shown_revision = stage.as_ref().and_then(|stage| stage.shown_revision()).unwrap_or(0);
    writer
        .root("Playhead")
        .u64("document", model.identity.map_or(0, |identity| identity.document.get()))
        .f64("tick", model.tick)
        .u32("total", model.total)
        .f64("fps", model.fps)
        .bool("playing", timeline.playing())
        .bool("looping", model.transport.looping)
        .bool("pending", model.pending)
        .f64("shown_tick", shown_tick)
        .u64("shown_revision", shown_revision)
        .bool("stage_ready", stage.as_ref().is_some_and(|stage| stage.ready()))
        .done();
}

/// A Properties row as one line: its kind, its label, and what it shows.
struct Line {
    kind: u8,
    depth: u8,
    label: String,
    text: String,
    number: f64,
    on: bool,
    enabled: bool,
}

fn flatten(host: &Host, rows: &[Row], depth: u8, out: &mut Vec<Line>) {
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

fn selection(writer: &mut Writer, host: &Host) {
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

fn timeline(writer: &mut Writer, host: &Host, window: Window) {
    use styk_core::timeline::RowKind;
    let p = host.core.presentation();
    let model = host.core.timeline().model();
    let selected: Vec<&str> = model.selected_layers.iter().map(String::as_str).collect();
    // The rows the core has in its model that fall in the window; the core's own window is kept at least as large
    // (`Timeline::Viewport`, sent when the window changes), so a screen's window is always within it.
    let rows: Vec<_> = model.layers.iter().filter(|layer| layer.index >= window.first_row as usize && layer.index < (window.first_row + window.rows) as usize).collect();
    let (from, to) = (window.first_frame, window.first_frame.saturating_add(window.frames));
    writer
        .root("Timeline")
        .u64("document", model.identity.map_or(0, |identity| identity.document.get()))
        .u32("rows", model.row_count as u32)
        .u32("first_row", window.first_row)
        .u32("first_frame", window.first_frame)
        .u32("frames", window.frames)
        .u32("total", model.total)
        .str("active_layer", &model.active_layer)
        .list("window", rows.len(), |i, rec| {
            let layer = rows[i];
            let cells: Vec<_> = layer.exposures.iter().filter(|exposure| exposure.end > from && exposure.tick < to).collect();
            let kind = match layer.kind {
                RowKind::Layer => 0,
                RowKind::Folder => 1,
                RowKind::Scene => 2,
                RowKind::Camera => 3,
            };
            rec.str("id", &layer.id)
                .str("name", &p.label(&layer.name))
                .u8("kind", kind)
                .u8("depth", layer.depth.min(255) as u8)
                .bool("locked", layer.locked)
                .bool("hidden", layer.hidden)
                .bool("drawing", layer.drawing)
                .bool("selected", selected.contains(&layer.id.as_str()))
                .i32("color", layer.color.map_or(-1, |color| color as i32))
                .u64("version", layer.version)
                .list("cells", cells.len(), |j, cell| {
                    let exposure = cells[j];
                    cell.u32("tick", exposure.tick).u32("end", exposure.end).bool("empty", exposure.empty).bool("tween", exposure.tween);
                });
        })
        .done();
}

fn messages(writer: &mut Writer, host: &Host) {
    use styk_core::overlay::messages::Tone;
    let messages = host.core.overlays().messages();
    let shown: Vec<_> = messages.current().into_iter().chain(messages.waiting()).collect();
    writer.root("Messages").list("messages", shown.len(), |i, rec| {
        let message = shown[i];
        let tone = match message.tone {
            Tone::Info => 0,
            Tone::Success => 1,
            Tone::Warning => 2,
            Tone::Error => 3,
        };
        rec.u64("id", message.id).str("title", &message.title).str("text", &message.text).u8("tone", tone).bool("dismissible", message.dismissible).bool("task", message.task);
    }).done();
}

fn dialogs(writer: &mut Writer, dialogs: &[(u64, styk_core::commands::DialogRequest)]) {
    use styk_core::commands::DialogRequest;
    writer.root("Dialogs").list("dialogs", dialogs.len(), |i, rec| {
        let (id, request) = &dialogs[i];
        let (save, title, name, extensions) = match request {
            DialogRequest::Open { title, filters } => (false, title.as_str(), "", filters.iter().flat_map(|filter| filter.extensions.iter().cloned()).collect::<Vec<_>>().join(",")),
            DialogRequest::Save { title, name, filter } => (true, title.as_str(), name.as_str(), filter.extensions.join(",")),
        };
        rec.u64("id", *id).bool("save", save).str("title", title).str("name", name).str("extensions", &extensions);
    }).done();
}

