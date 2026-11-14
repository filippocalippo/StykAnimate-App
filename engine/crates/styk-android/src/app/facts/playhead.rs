//! The `playhead` section: the frame on show and playback.

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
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
