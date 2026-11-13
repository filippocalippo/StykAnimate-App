//! `cargo xtask vfx generate | check`: styk-eval's effect presentation metadata (`engine/crates/styk-eval/src/vfx/ui.json`,
//! read by `styk_eval::vfx::ui`) from the interface's effect descriptors (`src/vfx-registry.mjs`, `src/vfx-presets.mjs`,
//! `src/vfx-localization.mjs`).
//!
//! `styk_eval::vfx::ui::effect` expects an entry for every effect the registry knows, so an effect added to the interface
//! without regenerating the file is found here, not by a person opening its panel. Like the catalogue, `check` passes with
//! nothing to compare once the JavaScript is gone.

use std::path::Path;
use std::process::Command;

const FILE: &str = "engine/crates/styk-eval/src/vfx/ui.json";

fn expected(root: &Path) -> Result<String, String> {
    let script = root.join("engine/crates/xtask/vfx-ui.mjs");
    let output = Command::new("node").arg(&script).arg(root).output().map_err(|e| format!("could not run node ({e}): the metadata comes from src/vfx-*.mjs, which Node evaluates"))?;
    if !output.status.success() {
        return Err(format!("vfx-ui.mjs failed: {}", String::from_utf8_lossy(&output.stderr)));
    }
    String::from_utf8(output.stdout).map_err(|_| "vfx-ui.mjs printed invalid UTF-8".to_string())
}

fn javascript_present(root: &Path) -> bool {
    root.join("src/vfx-registry.mjs").exists()
}

pub fn generate(root: &Path) -> Result<(), String> {
    let content = expected(root)?;
    let path = root.join(FILE);
    let changed = std::fs::read_to_string(&path).ok().as_deref() != Some(content.as_str());
    if changed {
        std::fs::write(&path, &content).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    println!("vfx: {FILE} {}", if changed { "written" } else { "unchanged" });
    Ok(())
}

pub fn check(root: &Path) -> Result<(), String> {
    if !javascript_present(root) {
        println!("vfx: src/vfx-registry.mjs is gone; the committed {FILE} is the source");
        return Ok(());
    }
    let content = expected(root)?;
    match std::fs::read_to_string(root.join(FILE)) {
        Ok(found) if found == content => {
            println!("vfx: {FILE} equals src/vfx-*.mjs");
            Ok(())
        }
        Ok(_) => Err(format!("vfx: {FILE} differs from src/vfx-*.mjs (run `cargo xtask vfx generate`)")),
        Err(_) => Err(format!("vfx: {FILE} is missing (run `cargo xtask vfx generate`)")),
    }
}
