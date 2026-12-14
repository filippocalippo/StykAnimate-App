//! The `timeline` section: the window of rows and frames the screen asked for, never the whole sheet.

use styk_core::settings::TimelineMode;
use styk_core::timeline::{easing::Mode, Exposure, RowKind};

use super::Sources;
use crate::wire::Writer;

// The last key before the window can still hold into it. Seek both cuts instead of
// rescanning every key in the document on each playback turn.
fn visible(cells: &[Exposure], from: u32, to: u32) -> &[Exposure] {
    if to <= from {
        return &[];
    }
    let start = cells.partition_point(|cell| cell.end <= from);
    let end = cells.partition_point(|cell| cell.tick < to);
    &cells[start..end.max(start)]
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let window = sources.state.window;
    let p = host.core.presentation();
    let timeline = host.core.timeline();
    let model = timeline.model();
    let playback = styk_core::timeline::transport::normalize(model.transport.range, model.total);
    let rows: Vec<_> = timeline.rows_in(window.first_row as usize, window.rows as usize).collect();
    let (from, to) = (window.first_frame, window.first_frame.saturating_add(window.frames));
    writer
        .root("Timeline")
        .u64("document", model.identity.map_or(0, |identity| identity.document.get()))
        .u64("lineage", model.identity.map_or(0, |identity| identity.lineage))
        .u64("revision", model.identity.map_or(0, |identity| identity.revision))
        .bool("ready", timeline.projection_current())
        .bool("advanced", model.mode == TimelineMode::Advanced)
        .u32("rows", model.row_count as u32)
        .u32("first_row", window.first_row)
        .u32("first_frame", window.first_frame)
        .u32("frames", window.frames)
        .u32("total", model.total)
        .str("active_layer", &model.active_layer)
        .i32("selection_start", model.selected.first().map_or(-1, |tick| tick as i32))
        .i32("selection_end", model.selected.last().map_or(-1, |tick| tick as i32))
        .u32("playback_start", playback.0)
        .u32("playback_end", playback.1)
        .list("window", rows.len(), |i, rec| {
            let (layer, collapsed) = rows[i];
            let cells = visible(&layer.exposures, from, to);
            let kind = match layer.kind {
                RowKind::Layer => 0,
                RowKind::Folder => 1,
                RowKind::Scene => 2,
                RowKind::Camera => 3,
            };
            rec.str("id", &layer.id)
                .str("name", &p.label(&layer.name))
                .u8("kind", kind)
                .u8("depth", layer.depth.min(255) as u8)
                .bool("locked", layer.locked)
                .bool("hidden", layer.hidden)
                .bool("drawing", layer.drawing)
                .bool("collapsed", collapsed)
                .bool("selected", model.selected_layers.contains(&layer.id))
                .i32("color", layer.color.map_or(-1, |color| color as i32))
                .u64("version", layer.version)
                .list("cells", cells.len(), |j, cell| {
                    let exposure = &cells[j];
                    let easing = Mode::ALL.iter().position(|mode| *mode == exposure.easing.mode).unwrap_or(4);
                    cell.u32("tick", exposure.tick).u32("end", exposure.end).bool("empty", exposure.empty).bool("tween", exposure.tween).u8("easing", easing as u8);
                });
        })
        .done();
}

#[cfg(test)]
mod tests {
    use super::*;
    use styk_core::timeline::easing::Easing;

    #[test]
    fn windows_are_half_open_even_for_long_holds_and_late_keys() {
        let keys: Vec<_> = (0..100_000)
            .map(|i| Exposure { tick: i * 10, end: i * 10 + 10, empty: false, tween: false, easing: Easing::default() })
            .collect();
        assert_eq!(visible(&keys, 899_995, 900_010), &keys[89_999..90_001]);
        assert_eq!(visible(&keys, 900_000, 900_001), &keys[90_000..90_001]);
        assert!(visible(&keys, 0, 0).is_empty());
        assert!(visible(&keys, 1_000_000, u32::MAX).is_empty());
    }
}
