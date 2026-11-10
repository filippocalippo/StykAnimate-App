//! The application's state, read when the panel is drawn: the open documents and their revisions, the timeline's
//! model, the frame cache's bytes and hits, the paint worker, memory in use, the threads, the arrangement and the
//! interface. Exported whole as JSON for a bug report.

use super::on::words;
use crate::State;
use crate::ui::{LABEL, SMALL, TITLE, c};
use rune::{El, ScrollSpec, Tx, col, row, text};
use serde_json::{Value, json};
use trial_shell::look::Palette;

/// Everything the panel shows, as one value: the panel draws it and the export writes it.
pub fn snapshot(s: &State) -> Value {
    let core = s.session.core();
    let documents: Vec<Value> = core
        .documents
        .tabs()
        .iter()
        .map(|d| json!({"id": format!("{:?}", d.id()), "name": d.project_name(), "kind": d.source_kind(), "revision": d.revision(), "dirty": d.dirty(), "scopes": d.scope_depth(), "active": core.documents.active().is_some_and(|a| a.id() == d.id())}))
        .collect();
    let model = core.timeline().model();
    let timeline = json!({"tick": model.tick, "total": model.total, "fps": model.fps, "layers shown": model.layers.len(), "playing": core.timeline().playing(), "waiting for its worker": model.pending});
    let measures = s.devtools.measures.as_ref();
    let frames = measures.and_then(|m| m.frames).map(|f| {
        let asked = f.cache_hits + f.prepared;
        json!({"frames": f.cached_frames, "MiB": format!("{:.2}", f.cached_bytes as f64 / 1048576.0), "hits": f.cache_hits, "prepared": f.prepared, "hit rate": if asked > 0 { format!("{:.0}%", 100.0 * f.cache_hits as f64 / asked as f64) } else { "—".into() }, "discarded": f.discarded, "queued": f.queued, "in flight": f.inflight})
    });
    let stage = s.session.stage();
    let paint = measures.map(|m| json!({"running": m.painter, "status": format!("{:?}", m.status), "last paint ms": m.paint_ms.map(|ms| format!("{ms:.2}")), "quality": m.quality, "samples": m.samples, "fault": stage.as_ref().and_then(|st| st.fault()).map(|f| format!("{f:?}")), "picture on show": stage.as_ref().and_then(|st| st.shown_tick())}));
    let threads: Vec<Value> = styk_trace::threads().iter().map(|t| json!(format!("{} ({})", t.name, t.id))).collect();
    let dock = core.dock();
    let arrangement = json!({"workspace": format!("{:?}", dock.workspace()), "groups": dock.layout().groups().len(), "floats": dock.floats().len(), "closed": dock.closed().iter().map(|p| p.kind.clone()).collect::<Vec<_>>(), "changed": dock.modified(), "saved layouts": dock.named().len()});
    let d = &s.devtools;
    json!({
        "Documents": documents,
        "Timeline": timeline,
        "Frame cache": frames,
        "Paint worker": paint,
        "Memory": {"private MiB": format!("{:.0}", d.private_bytes as f64 / 1048576.0), "trace rings KiB": styk_trace::ring_bytes() / 1024, "trace events dropped": styk_trace::dropped()},
        "Threads": {"live": styk_trace::live_threads(), "named": threads},
        "Arrangement": arrangement,
        "Interface": {"window": format!("{:.0} × {:.0}", s.window[0], s.window[1]), "view runs since the tools opened": d.views.get(), "log lines": d.logs.lines.len()},
    })
}

fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "—".into(),
        other => other.to_string(),
    }
}

pub fn view(s: &State, body: El, p: &Palette) -> El {
    // Read and drawn again when the overlay's numbers refresh (ten times a second), not on every run of the view.
    let version = (s.devtools.serial, s.window[0].to_bits(), crate::ui::look_key(s, p));
    body.child(rune::memo::memo("dev-state-list", version, || list(s, p)))
}

fn list(s: &State, p: &Palette) -> El {
    let snapshot = snapshot(s);
    let mut list = col().w_full().gap(12.0).padding(12.0);
    list = list.child(row().child(super::profiler::button("dev-state-export", "export", &words(s, "dev.export.state"), true, p).on_press_tx(|s: &mut State, tx: &mut Tx| super::export::state(s, tx))).child(rune::el().w(8.0)).child(super::profiler::button("dev-tree-export", "export", &words(s, "dev.export.tree"), true, p).on_press_tx(|s: &mut State, tx: &mut Tx| super::export::tree(s, tx))));
    if let Value::Object(sections) = &snapshot {
        for (title, section) in sections {
            let mut card = col().gap(4.0).child(text(title.clone()).font(TITLE).color(c(p.text_1)));
            match section {
                Value::Object(fields) => {
                    for (name, value) in fields {
                        card = card.child(row().gap(8.0).child(text(name.clone()).font(SMALL).color(c(p.text_3)).w(150.0)).child(text(value_text(value)).font(LABEL).color(c(p.text_1)).grow(1.0).wrap()));
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        card = card.child(text(match item {
                            Value::Object(fields) => fields.iter().map(|(k, v)| format!("{k} {}", value_text(v))).collect::<Vec<_>>().join("  "),
                            other => value_text(other),
                        }).font(SMALL).color(c(p.text_1)).wrap());
                    }
                }
                other => card = card.child(text(value_text(other)).font(SMALL).color(c(p.text_3))),
            }
            list = list.child(card);
        }
    }
    list.key("dev-state-scroll").absolute(0.0, 0.0).w_full().h_full().scroll(ScrollSpec { stick_bottom: false })
}
