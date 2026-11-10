//! Every export of the tools, for a bug report: the capture as a trace Perfetto opens, the log as text, the state and
//! the element tree as JSON. The person picks the file; the bytes are written on a worker thread.

use super::logs::Level;
use super::on::words;
use crate::State;
use crate::ui::msg;
use rune::{FileDialogOptions, Tx};
use std::io::Write;
use std::path::PathBuf;
use trial_shell::core::i18n::Msg;

fn ask(s: &mut State, tx: &mut Tx, title: &'static str, name: &str, kind: (&str, &str), write: impl FnOnce(PathBuf) -> Result<(), String> + Send + 'static) {
    let options = FileDialogOptions { title: words(s, title), file_name: Some(name.to_string()), ..Default::default() }.filter(kind.0, &[kind.1]);
    tx.save_file(options, move |s: &mut State, result, _tx| match result {
        Ok(Some(path)) => {
            let shown = path.display().to_string();
            let now = s.devtools.now_ms();
            s.devtools.logs.push(Level::Info, "export", msg(s, &Msg::new("dev.exported").with("path", shown.clone())), now);
            std::thread::Builder::new()
                .name("devtools-export".into())
                .spawn(move || {
                    if let Err(error) = write(path) {
                        eprintln!("devtools: {shown}: {error}");
                    }
                })
                .ok();
        }
        Ok(None) => {}
        Err(error) => {
            let now = s.devtools.now_ms();
            s.devtools.logs.push(Level::Error, "export", error.to_string(), now);
        }
    });
}

fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{secs}")
}

/// The last capture, as a Chrome trace that Perfetto (ui.perfetto.dev) opens.
pub fn trace(s: &mut State, tx: &mut Tx) {
    let Some(capture) = s.devtools.profiler.capture.clone() else { return };
    ask(s, tx, "dev.export", &format!("stykanimate-trace-{}.json", stamp()), ("Trace", "json"), move |path| {
        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut out = std::io::BufWriter::new(file);
        capture.perfetto(&mut out)?;
        out.flush().map_err(|e| e.to_string())
    });
}

pub fn log(s: &mut State, tx: &mut Tx) {
    let text = s.devtools.logs.text();
    ask(s, tx, "dev.export.log", &format!("stykanimate-log-{}.txt", stamp()), ("Log", "txt"), move |path| std::fs::write(path, text).map_err(|e| e.to_string()));
}

pub fn state(s: &mut State, tx: &mut Tx) {
    let value = super::state::snapshot(s);
    let bytes = serde_json::to_vec_pretty(&value).unwrap_or_default();
    ask(s, tx, "dev.export.state", &format!("stykanimate-state-{}.json", stamp()), ("State", "json"), move |path| std::fs::write(path, bytes).map_err(|e| e.to_string()));
}

/// The element tree is read after the next frame (the runtime has it then); the person picks the file first.
pub fn tree(s: &mut State, tx: &mut Tx) {
    let options = FileDialogOptions { title: words(s, "dev.export.tree"), file_name: Some(format!("stykanimate-elements-{}.json", stamp())), ..Default::default() }.filter("Elements", &["json"]);
    tx.save_file(options, |s: &mut State, result, _tx| {
        if let Ok(Some(path)) = result {
            s.devtools.dump_tree = Some(path);
        }
    });
}

/// Writes the elements as the runtime presented them, on a worker.
pub fn element_tree(elements: &[rune::ElementInfo], path: PathBuf) {
    let rows: Vec<serde_json::Value> = elements
        .iter()
        .map(|e| serde_json::json!({"key": e.key, "path": e.path, "role": e.role, "rect": e.rect, "text": e.text, "label": e.label, "focused": e.focused, "opacity": e.opacity}))
        .collect();
    let bytes = serde_json::to_vec_pretty(&rows).unwrap_or_default();
    std::thread::Builder::new()
        .name("devtools-export".into())
        .spawn(move || {
            let _ = std::fs::write(path, bytes);
        })
        .ok();
}
