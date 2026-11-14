//! What a caller relies on beyond the recorded results (`fixtures.rs`): the archive chooser's model, cancellation, and
//! the private corpus of real files when it is at hand.

use std::cell::Cell;
use std::path::{Path, PathBuf};

use styk_sticknodes::{ArchiveEntry, Imported, Options, PlaceholderText, Refusal};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inputs").join(format!("{name}.bin"))).unwrap()
}

fn import(bytes: &[u8], filename: &str, entry: Option<usize>, cancelled: &dyn Fn() -> bool) -> Result<Imported, Refusal> {
    styk_sticknodes::import(bytes, filename, Options { entry, text: &mut PlaceholderText, cancelled, progress: &mut |_, _| {} })
}

#[test]
fn an_archive_lists_its_stick_nodes_files_and_imports_the_one_chosen() {
    // figures/ (a directory), figures/rig.nodes, clips/walk.NODEMC, readme.txt, Synthetic Project.stknds, legacy.stknds
    let archive = fixture("archive-listing");
    let Ok(Imported::Archive { filename, entries }) = import(&archive, "assets.zip", None, &|| false) else { panic!("an archive lists its entries") };
    assert_eq!(filename, "assets.zip");
    let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["figures/rig.nodes", "clips/walk.NODEMC", "Synthetic Project.stknds", "legacy.stknds"], "directories and other files are left out");
    assert_eq!(entries[0], ArchiveEntry { index: 0, name: "figures/rig.nodes".into(), bytes: 110 });
    let kinds: Vec<&str> = (0..entries.len())
        .map(|index| match import(&archive, "assets.zip", Some(index), &|| false) {
            Ok(Imported::Document { kind, filename, .. }) => {
                assert_eq!(filename, entries[index].name, "an entry imports under its own name");
                kind
            }
            other => panic!("entry {index}: {other:?}"),
        })
        .collect();
    assert_eq!(kinds, ["stkz", "stykmov", "styk", "styk"]);
    let Err(Refusal::Message { key, .. }) = import(&archive, "assets.zip", Some(4), &|| false) else { panic!("an entry that is not there") };
    assert_eq!(key, "errors.adapter.chooseAValidZipAsset");
    // A ZIP is recognised by its first bytes, whatever its name.
    assert!(matches!(import(&archive, "assets.bin", None, &|| false), Ok(Imported::Archive { .. })));
}

#[test]
fn a_cancelled_import_stops_with_its_own_refusal() {
    let project = fixture("synthetic-project");
    assert!(matches!(import(&project, "synthetic.stknds", None, &|| true), Err(Refusal::Cancelled)));
    // Cancelled part-way: the importer asks again between steps and stops at the next one.
    let asked = Cell::new(0);
    let late = || {
        asked.set(asked.get() + 1);
        asked.get() > 3
    };
    assert!(matches!(import(&project, "synthetic.stknds", None, &late), Err(Refusal::Cancelled)));
    assert!(import(&project, "synthetic.stknds", None, &|| false).is_ok());
}

/// The private corpus of real Stick Nodes files the JavaScript importer was audited on (docs/sticknodes-import.md: 626
/// files in the separate `sticknodes-project-lab` workspace) is not in the repository. Point `STYK_STICKNODES_CORPUS` at
/// a folder of `.nodes`, `.nodemc` and `.stknds` files (searched recursively) to check that each one imports.
#[test]
fn the_private_corpus_imports_when_it_is_at_hand() {
    let Some(folder) = std::env::var_os("STYK_STICKNODES_CORPUS").map(PathBuf::from) else {
        eprintln!("skipped: the private corpus (sticknodes-project-lab) is not here; set STYK_STICKNODES_CORPUS to its folder");
        return;
    };
    let mut files = Vec::new();
    let mut pending = vec![folder.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| styk_sticknodes::handles(n) && !n.to_ascii_lowercase().ends_with(".zip")) {
                files.push(path);
            }
        }
    }
    assert!(!files.is_empty(), "no Stick Nodes files under {}", folder.display());
    let failures: Vec<String> = files
        .iter()
        .filter_map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            import(&std::fs::read(path).unwrap(), &name, None, &|| false).err().map(|refusal| format!("{}: {refusal}", path.display()))
        })
        .collect();
    println!("{} of {} corpus files imported", files.len() - failures.len(), files.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
