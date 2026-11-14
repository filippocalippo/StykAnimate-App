//! The `properties` section: the movieclip dialog and the scope path, the Properties header's rename and scope line, and the
//! Background dialog.

use styk_core::inspector::background::Fill;
use styk_core::inspector::model::Action;
use styk_core::movieclips::{Contents, Mode};

use super::Sources;
use crate::wire::Writer;

fn rgb(color: [u8; 3]) -> u32 { (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2]) }

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let p = host.core.presentation();
    let path: Vec<String> = host.core.movieclip_path().iter().map(|name| p.label(name)).collect();
    let dialog = host.core.movieclips().dialog();
    let inspector = host.core.inspector().model();
    let rename = inspector.and_then(|model| model.target.rename.as_ref());
    let scope = inspector.and_then(|model| model.scope.as_ref());
    let background = host.core.inspector().background();
    writer
        .root("Properties")
        .list("path", path.len(), |i, rec| {
            rec.str("name", &path[i]);
        })
        .list("dialog", usize::from(dialog.is_some()), |_, rec| {
            let Some(dialog) = dialog else { return };
            rec.u8("mode", match dialog.mode { Mode::Empty => 0, Mode::Selection => 1, Mode::Range => 2 })
                .str("title", &p.text(&dialog.title))
                .str("name", &dialog.name)
                .u32("start", dialog.start)
                .u32("end", dialog.end)
                .u32("frames", dialog.frames)
                .u8("contents", u8::from(dialog.contents == Contents::All))
                .bool("selected_available", dialog.selected_available)
                .bool("replace", dialog.replace)
                .str("error", &dialog.error.as_ref().map(|error| p.text(error)).unwrap_or_default())
                .bool("can_create", dialog.can_create);
        })
        .bool("rename", rename.is_some())
        .u32("rename_limit", rename.and_then(|rename| rename.max_chars).map_or(0, |limit| limit.min(u32::MAX as usize) as u32))
        .str("scope", &scope.map(|scope| p.text(&scope.label)).unwrap_or_default())
        .str("scope_stop", scope.map_or("", |scope| match scope.stop.action { Action::Command(id) => id.id(), Action::Panel(_) => "" }))
        .list("background", usize::from(background.is_some()), |_, rec| {
            let Some(dialog) = background else { return };
            rec.str("query", &dialog.query)
                .list("choices", dialog.choices.len(), |j, choice| {
                    let item = &dialog.choices[j];
                    choice.u32("id", item.id).str("name", &p.label(&item.name)).bool("chosen", item.selected);
                })
                .u32("chosen", dialog.selected)
                .str("name", &dialog.name)
                .bool("can_rename", dialog.can_rename)
                .u8("fill", match dialog.fill { Fill::Image => 1, Fill::Solid => 2, Fill::Linear => 3, Fill::Radial => 4 })
                .bool("can_apply", dialog.can_apply)
                .f64("angle", dialog.paint.angle)
                .list("stops", dialog.paint.stops.len(), |j, stop| {
                    let at = &dialog.paint.stops[j];
                    stop.f64("offset", at.offset).u32("color", rgb(at.rgb())).f64("opacity", at.opacity);
                })
                .str("error", &dialog.error.as_ref().map(|error| p.text(error)).unwrap_or_default());
        })
        .done();
}
