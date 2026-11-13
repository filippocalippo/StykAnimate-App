//! Presentation metadata kept beside the typed effect vocabulary. No toolkit or localization dependency.
//! Generated from the interface's descriptors by `cargo xtask vfx generate` (`cargo xtask check` fails when stale); ranges, types and defaults stay in Spec.
use super::Kind;
use styk_doc::Value;
pub fn catalogue() -> &'static Value {
    static DATA: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        styk_doc::json::parse(include_bytes!("ui.json"))
            .expect("committed VFX UI metadata is valid")
    })
}
pub fn effect(kind: Kind) -> &'static Value {
    catalogue()
        .get("effects")
        .and_then(|e| e.get(kind.name()))
        .expect("every effect has UI metadata")
}
pub fn parameter(kind: Kind, name: &str) -> Option<&'static Value> {
    effect(kind).get("params").and_then(|p| p.get(name))
}
