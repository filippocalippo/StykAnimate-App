//! The task runner (`cargo xtask <task>`; the alias lives in the repository's `.cargo/config.toml`).
//!
//! | Task | What it does |
//! | --- | --- |
//! | `design generate` | Writes `styk-design`'s tokens, icon files and icon table from `src/styles/tokens.css` and `src/icons.mjs` (needs Node). |
//! | `design check` | Fails if any of those files is stale, missing or stray. |
//! | `locales generate` | Writes styk-core's language-neutral catalogue from `src/locales/*.mjs` (needs Node). |
//! | `locales check` | Fails if that catalogue differs from `src/locales`. |
//! | `vfx generate` | Writes styk-eval's effect presentation metadata (`vfx/ui.json`) from `src/vfx-*.mjs` (needs Node). |
//! | `vfx check` | Fails if that file differs from `src/vfx-*.mjs`. |
//! | `android generate` | Writes the Kotlin side of what crosses into the Android library (`android/styk/.../generated/`, one file per part) from `styk-android/src/schema/`. |
//! | `android check` | Fails if one of those files is stale, missing or left over. |
//! | `check` | All four checks. |
//!
//! It depends on `std` alone, so it builds in seconds.

mod android;
mod android_icons;
mod android_preferences;
mod css;
mod design;
mod expr;
mod locales;
mod tokens;
mod vfx;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask <design generate | design check | locales generate | locales check | vfx generate | vfx check | android generate | android check | check>";

fn root() -> PathBuf {
    // engine/crates/xtask -> the repository root.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().expect("the repository root exists");
    // Windows canonicalizes to a `\\?\` path that Node cannot run a script from.
    match root.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        Some(plain) => PathBuf::from(plain),
        None => root,
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let root = root();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["design", "generate"] => design::generate(&root),
        ["design", "check"] => design::check(&root),
        ["locales", "generate"] => locales::generate(&root),
        ["locales", "check"] => locales::check(&root),
        ["vfx", "generate"] => vfx::generate(&root),
        ["vfx", "check"] => vfx::check(&root),
        ["android", "generate"] => android::generate(&root),
        ["android", "check"] => android::check(&root),
        ["check"] => design::check(&root).and_then(|()| locales::check(&root)).and_then(|()| vfx::check(&root)).and_then(|()| android::check(&root)),
        _ => Err(USAGE.to_string()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
