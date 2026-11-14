//! The `stage` section: the stage's view of the project in front.

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let stage = host.stage();
    let document = host.core.documents.active().map_or(0, |document| document.id().get());
    let zoom = stage.as_ref().and_then(|stage| stage.view()).map_or(0.0, |view| view.zoom);
    let canvas = stage.as_ref().and_then(|stage| stage.canvas()).unwrap_or([0, 0]);
    writer
        .root("Stage")
        .u64("document", document)
        .f64("zoom", zoom)
        .u32("canvas_width", canvas[0])
        .u32("canvas_height", canvas[1])
        .bool("ready", stage.as_ref().is_some_and(|stage| stage.ready()))
        .u8("workspace", match host.core.dock().workspace() {
            styk_core::layout::Workspace::Animate => 0,
            styk_core::layout::Workspace::Draw => 1,
            styk_core::layout::Workspace::Rig => 2,
        })
        .done();
}
