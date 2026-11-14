//! The `movieclips` section: the movieclip dialog and the scope path.

use styk_core::movieclips::{Contents, Mode};

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let p = host.core.presentation();
    let path: Vec<String> = host.core.movieclip_path().iter().map(|name| p.label(name)).collect();
    let dialog = host.core.movieclips().dialog();
    writer
        .root("Movieclips")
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
        .done();
}
