//! The `editor` section: Undo and Redo, the label beside the fingers, the frame box.

use styk_core::i18n::{Label, Msg};
use styk_core::shell::History;
use styk_core::tools::DragReadout;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let p = host.core.presentation();
    let history = History::of(&host.core.documents);
    let readout = host.core.readout();
    let (gesture, kind, at) = match readout {
        Some(readout) => {
            let (key, code) = match readout.kind {
                DragReadout::Rotate => ("native.phone.gesture.rotate", 1),
                DragReadout::Stretch => ("native.phone.gesture.stretch", 2),
                DragReadout::Bend => ("native.phone.gesture.bend", 3),
                DragReadout::Move => ("native.phone.gesture.move", 4),
                DragReadout::Transform => ("native.phone.gesture.transform", 5),
            };
            // Whole degrees and pixels, in the language's number format, as the label is read at a glance.
            let message = Msg::new(key).with("value", p.number(readout.value.map_or(0.0, f64::round)));
            (p.label(&Label::Msg(message)), code, readout.at)
        }
        None => (String::new(), 0, [0.0; 2]),
    };
    let model = host.core.timeline().model();
    let card = model.current_card.as_ref();
    writer
        .root("Editor")
        .bool("undo", history.undo)
        .bool("redo", history.redo)
        .str("gesture", &gesture)
        .u8("gesture_kind", kind)
        .f32("gesture_x", at[0] as f32)
        .f32("gesture_y", at[1] as f32)
        .u32("frame", card.map_or(0, |card| card.index as u32))
        .u32("frames", model.card_count as u32)
        .u32("frame_tick", card.map_or(0, |card| card.tick))
        .u32("frame_end", card.map_or(0, |card| card.end))
        .done();
}
