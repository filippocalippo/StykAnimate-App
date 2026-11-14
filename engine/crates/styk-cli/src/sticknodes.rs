//! `styk sticknodes <file> [--entry N] [--out <document.json>]`: a Stick Nodes file as the app imports it (styk-sticknodes),
//! for checking a file someone reports. Prints what it imports as, its warnings, and the document (to stdout, or to
//! `--out`); an archive lists its entries, and `--entry N` imports one. Texts become placeholders: this tool has no font,
//! so a project with text gives a document that differs from the app's in its text figures only.

use std::time::Instant;

use styk_sticknodes::{Imported, Options, PlaceholderText};

pub(crate) fn run(path: &str, args: &[String]) -> i32 {
    let option = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let entry = match option("--entry").map(|n| n.parse::<usize>()) {
        Some(Ok(n)) => Some(n),
        Some(Err(_)) => {
            eprintln!("--entry takes the index of an archive entry");
            return 2;
        }
        None => None,
    };
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{path}: {error}");
            return 2;
        }
    };
    let filename = std::path::Path::new(path).file_name().map_or(path.to_string(), |n| n.to_string_lossy().to_string());
    let started = Instant::now();
    let mut texts = 0usize;
    let mut text = PlaceholderText;
    let result = styk_sticknodes::import(&bytes, &filename, Options { entry, text: &mut text, cancelled: &|| false, progress: &mut |_, _| {} });
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    match result {
        Err(refusal) => {
            match &refusal {
                styk_sticknodes::Refusal::Decode(error) => eprintln!("refused: {} at byte {} {}: {}", error.code, error.offset, error.path, error.message),
                other => eprintln!("refused ({}): {}", other.name(), other.message()),
            }
            1
        }
        Ok(Imported::Archive { entries, .. }) => {
            eprintln!("{filename}: an archive of {} Stick Nodes files ({elapsed:.1} ms); import one with --entry N", entries.len());
            for e in entries {
                println!("{}\t{}\t{} bytes", e.index, e.name, e.bytes);
            }
            0
        }
        Ok(Imported::Document { kind, document, warnings, .. }) => {
            if let Some(list) = document.get("figure_types").and_then(|f| f.elements()) {
                texts = list.iter().filter(|f| f.path(&["_styk", "placeholderText"]).is_some()).count();
            }
            let json = styk_doc::json::to_string(&document);
            eprintln!("{filename}: imports as {kind} in {elapsed:.1} ms, {} bytes of document JSON", json.len());
            for w in warnings.elements().into_iter().flat_map(|w| w.iter()) {
                eprintln!("  {}: {}", w.get("code").and_then(|c| c.as_str()).unwrap_or(""), w.get("message").and_then(|m| m.as_str()).unwrap_or(""));
            }
            if texts > 0 {
                eprintln!("  ({texts} text figures are placeholders: this tool has no font)");
            }
            match option("--out") {
                Some(out) => {
                    if let Err(error) = std::fs::write(out, json) {
                        eprintln!("{out}: {error}");
                        return 2;
                    }
                }
                None => println!("{json}"),
            }
            0
        }
    }
}
