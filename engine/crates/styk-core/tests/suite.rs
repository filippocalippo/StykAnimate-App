//! Every integration test of styk-core as one binary: one link instead of one per file. Each file below is a module, so
//! `cargo test -p styk-core --test suite <file>::` runs one file's tests. A file that needs the process to itself (its own
//! allocator, an allocation measurement) stays a binary of its own in Cargo.toml.
mod audio_bounds;
mod audio_goldens;
mod audio_nonblocking;
mod audio_transport;
mod color_picker;
mod command_owners;
mod command_queue_order;
mod command_routing;
mod commands;
mod developer;
mod documents;
mod documents_jobs;
mod draw_workspace;
mod frame_workers;
mod inspector;
mod inspector_paint;
mod inspector_review;
mod inspector_sections;
mod layer_move_checkpoint;
mod menus;
mod overlay_owner;
mod pen_parity;
mod pen_save;
mod presentation;
mod recovery;
mod recovery_views;
mod shell_tabs;
mod stage;
mod stage_drags;
mod stage_painter;
mod stage_surface;
mod text_figure_saves;
mod text_fixtures;
mod text_job;
mod timeline_core;
mod timeline_finish;
mod timeline_port;
mod vfx_panel;
mod vfx_presets;
mod video_jobs;
mod visible_loop;

/// A test file that is neither a module above nor a `[[test]]` of the manifest would never run.
#[test]
fn every_test_file_is_built() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let suite = include_str!("suite.rs");
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    for entry in std::fs::read_dir(dir.join("tests")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let built = stem == "suite" || suite.contains(&format!("\nmod {stem};")) || manifest.contains(&format!("path = \"tests/{stem}.rs\""));
        assert!(built, "tests/{stem}.rs is not built: add `mod {stem};` to tests/suite.rs");
    }
}
