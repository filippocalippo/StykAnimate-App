//! The `tools` section: All tools while it is open.

use styk_core::overlay::menu::{Entry, RowAction};
use styk_core::palette::{Found, Tile, Tools};

use super::Sources;
use crate::wire::{Rec, Writer};

fn tile(rec: &mut Rec<'_>, tile: &Tile) {
    rec.str("id", tile.id.id())
        .str("label", &tile.label)
        .str("icon", tile.icon.unwrap_or(""))
        .bool("enabled", tile.enabled)
        .str("reason", &tile.reason)
        .str("how", &tile.how)
        .u8("checked", match tile.checked { None => 0, Some(false) => 1, Some(true) => 2 })
        .bool("recent", tile.recent);
}

/// A menu's rows, its submenus' rows after them one level in: (depth, entry).
fn flatten(entries: &[Entry], depth: u8, out: &mut Vec<(u8, Entry)>) {
    for entry in entries {
        out.push((depth, entry.clone()));
        if let Entry::Item(item) = entry && let Some(children) = &item.submenu {
            flatten(children, depth + 1, out);
        }
    }
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let screen = &sources.state.screens.tools;
    let tools = if screen.shown { sources.host.core.tools(&screen.query) } else { Tools { groups: Vec::new(), results: Vec::new() } };
    // The menu a long press opened, built from the menus' facts now (the selection may change under it).
    let core = &sources.host.core;
    let entries = match screen.menu {
        1 => styk_core::menus::object(&core.menu_facts(), core.presentation()),
        2 => core.documents.tabs().iter().find(|document| document.id().get() == screen.menu_document).map(|document| styk_core::menus::tab(document.id(), &core.menu_facts(), core.presentation())).unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut menu = Vec::new();
    flatten(&entries, 0, &mut menu);
    writer
        .root("Tools")
        .bool("shown", screen.shown)
        .str("query", if screen.shown { &screen.query } else { "" })
        .list("groups", tools.groups.len(), |i, rec| {
            let group = &tools.groups[i];
            rec.str("id", group.id).str("title", &group.title).list("tools", group.tiles.len(), |j, item| tile(item, &group.tiles[j]));
        })
        .list("results", tools.results.len(), |i, rec| {
            let (kind, label, detail, setting, section, frame, ranges): (u8, &str, &str, &str, &str, u32, &[[usize; 2]]) = match &tools.results[i] {
                Found::Command(found) => (0, &found.label, "", "", "", 0, &found.ranges),
                Found::Setting { key, section, label, section_title, ranges } => (1, label, section_title, key, section, 0, ranges),
                Found::Frame { frame, label } => (2, label, "", "", "", *frame, &[]),
            };
            let (first, length) = ranges.first().map_or((0, 0), |range| (range[0] as u32, (range[1] - range[0]) as u32));
            rec.u8("kind", kind);
            match &tools.results[i] {
                Found::Command(found) => rec.list("tool", 1, |_, item| tile(item, found)),
                _ => rec.list("tool", 0, |_, _| {}),
            };
            rec.str("label", label).str("detail", detail).str("setting", setting).str("section", section).u32("frame", frame).u32("first", first).u32("length", length);
        })
        .u8("menu_kind", if menu.is_empty() { 0 } else { screen.menu })
        .list("menu", menu.len(), |i, rec| {
            let (depth, entry) = &menu[i];
            match entry {
                Entry::Separator => rec.u8("kind", 1).u8("depth", *depth).str("command", "").u64("document", 0).str("label", "").str("icon", "").bool("enabled", false).u8("checked", 0).bool("danger", false),
                Entry::Label(text) => rec.u8("kind", 2).u8("depth", *depth).str("command", "").u64("document", 0).str("label", text).str("icon", "").bool("enabled", false).u8("checked", 0).bool("danger", false),
                Entry::Item(item) => {
                    let (command, document) = match item.action {
                        RowAction::Command(id) if item.submenu.is_none() => (id.id(), 0),
                        RowAction::Document(id) => ("", id.get()),
                        _ => ("", 0),
                    };
                    rec.u8("kind", if item.submenu.is_some() { 3 } else { 0 })
                        .u8("depth", *depth)
                        .str("command", command)
                        .u64("document", document)
                        .str("label", &item.label)
                        .str("icon", item.icon.as_deref().unwrap_or(""))
                        .bool("enabled", !item.disabled)
                        .u8("checked", match item.checked { None => 0, Some(false) => 1, Some(true) => 2 })
                        .bool("danger", item.danger)
                }
            };
        })
        .done();
}
