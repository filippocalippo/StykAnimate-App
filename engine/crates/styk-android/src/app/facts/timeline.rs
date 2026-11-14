//! The `timeline` section: the window of rows and frames the screen asked for, never the whole sheet.

use styk_core::timeline::RowKind;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let window = sources.state.window;
    let p = host.core.presentation();
    let model = host.core.timeline().model();
    let selected: Vec<&str> = model.selected_layers.iter().map(String::as_str).collect();
    let rows: Vec<_> = model.layers.iter().filter(|layer| layer.index >= window.first_row as usize && layer.index < window.first_row as usize + window.rows as usize).collect();
    let (from, to) = (window.first_frame, window.first_frame.saturating_add(window.frames));
    writer
        .root("Timeline")
        .u64("document", model.identity.map_or(0, |identity| identity.document.get()))
        .u32("rows", model.row_count as u32)
        .u32("first_row", window.first_row)
        .u32("first_frame", window.first_frame)
        .u32("frames", window.frames)
        .u32("total", model.total)
        .str("active_layer", &model.active_layer)
        .list("window", rows.len(), |i, rec| {
            let layer = rows[i];
            let cells: Vec<_> = layer.exposures.iter().filter(|exposure| exposure.end > from && exposure.tick < to).collect();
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
                .bool("selected", selected.contains(&layer.id.as_str()))
                .i32("color", layer.color.map_or(-1, |color| color as i32))
                .u64("version", layer.version)
                .list("cells", cells.len(), |j, cell| {
                    let exposure = cells[j];
                    cell.u32("tick", exposure.tick).u32("end", exposure.end).bool("empty", exposure.empty).bool("tween", exposure.tween);
                });
        })
        .done();
}
