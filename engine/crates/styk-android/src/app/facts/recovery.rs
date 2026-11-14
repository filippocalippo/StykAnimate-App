//! The `recovery` section: the recovery offer and its copies, in the words of the core's recovery views
//! (`styk_core::recovery::model`), in the person's time zone.

use styk_core::i18n::Label;
use styk_core::recovery::model;

use super::Sources;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let documents = &host.core.documents;
    let zone = host.core.recovery().utc_offset();
    let p = host.core.presentation();
    let view = documents.recovery_view().filter(|view| view.visible && !view.copies.is_empty());
    let fallback = documents.active().map_or(Label::key("app.untitled"), |document| Label::plain(document.name()));
    let offer = view.and_then(|view| model::offer(&view.copies, &fallback, zone));
    let chooser = view.map(|view| model::chooser(&view.copies, view.selected.as_ref(), view.busy, view.error.as_deref(), zone));
    let rows = chooser.as_ref().map_or(&[][..], |chooser| chooser.rows.as_slice());
    let copies = view.map_or(&[][..], |view| view.copies.as_slice());
    writer
        .root("Recovery")
        .str("title", &offer.as_ref().map(|offer| p.label(&offer.title)).unwrap_or_default())
        .str("text", &offer.as_ref().map(|offer| p.label(&offer.text)).unwrap_or_default())
        .bool("busy", chooser.as_ref().is_some_and(|chooser| chooser.busy))
        .str("error", &chooser.as_ref().and_then(|chooser| chooser.error.as_ref()).map(|error| p.label(error)).unwrap_or_default())
        .list("copies", rows.len(), |i, rec| {
            let row = &rows[i];
            let read_only = copies.iter().find(|copy| copy.slot == row.slot).is_some_and(|copy| copy.read_only);
            rec.str("slot", row.slot.id()).str("name", &p.label(&row.name)).str("time", &row.time).u64("size", row.size as u64).bool("discardable", !read_only);
        })
        .done();
}
