//! The `stage` section: the stage's view of the project in front.

use super::Sources;
use crate::app::incoming::stage::MODIFIERS;
use styk_core::i18n::Msg;
use styk_core::layout::Workspace;
use crate::wire::Writer;

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let stage = host.stage();
    let document = host.core.documents.active().map_or(0, |document| document.id().get());
    let zoom = stage.as_ref().and_then(|stage| stage.view()).map_or(0.0, |view| view.zoom);
    let canvas = stage.as_ref().and_then(|stage| stage.canvas()).unwrap_or([0, 0]);
    let posing = host.core.dock().workspace() == Workspace::Animate && !host.core.timeline().playing();
    let selected = host.core.documents.active().filter(|_| posing).and_then(|document| document.selection().ok())
        .and_then(|selection| selection.uid.map(|uid| (uid, selection.joint as i32)));
    // No geometry evaluation here: project only the active figure's prepared handles for the visible frame.
    let marks = selected.zip(stage.as_ref()).map_or_else(Vec::new, |((uid, _), stage)| stage.marks_for(uid));
    let dock = host.core.touch().dock();
    let offered = if document != 0 && host.core.touch_active() { dock.offered() } else { &[] };
    let p = host.core.presentation();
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
        .list("handles", marks.len(), |i, rec| {
            let mark = marks[i];
            let [r, g, b] = mark.color;
            rec.f64("x", f64::from(mark.at[0])).f64("y", f64::from(mark.at[1]))
                .f64("radius", f64::from(mark.radius)).i32("color", i32::from_be_bytes([0, r, g, b]))
                .bool("selected", selected == Some((mark.uid, mark.joint)))
                .bool("root", mark.joint == -1).bool("fixed", mark.fixed).bool("ik", mark.ik).bool("connector", mark.connector)
                .u64("uid", u64::from(mark.uid)).i32("joint", mark.joint);
        })
        .list("modifiers", offered.len(), |i, rec| {
            let modifier = offered[i];
            let id = MODIFIERS.iter().position(|m| *m == modifier).expect("the whole modifier registry");
            rec.u8("id", id as u8).str("label", &p.text(&Msg::new(modifier.label())))
                .str("hint", &p.text(&Msg::new(modifier.hint()))).str("icon", modifier.icon())
                .bool("active", dock.latched(modifier) || dock.held(modifier));
        })
        .done();
}
