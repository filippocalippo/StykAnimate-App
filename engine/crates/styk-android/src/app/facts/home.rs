//! The `home` section: whether Home shows, the project list as the person arranged it, the new canvases and the recovery
//! copies.
//!
//! The list is the host's project lane's last snapshot (`styk_host::library`: read and written on its own worker), arranged
//! by the core's rules (`styk_core::shell::library::arrange`: search, scope, order, pins first). Its lists are written only
//! while Home shows, so a turn of the editor (a drag, playback) never encodes up to 200 cards it does not show.

use std::sync::Arc;

use styk_core::i18n::{Label, Msg};
use styk_core::recovery::model;
use styk_core::shell::library::{self, FileFacts, Project, Sort};
use styk_core::shell::startup::CANVASES;

use super::Sources;
use crate::wire::Writer;

/// Where a project came from, by its file's extension: the card says so for files of other apps.
fn origin(project: &Project) -> u8 {
    match project.extension().as_str() {
        "piv" => 1,
        "stknds" => 2,
        _ => 0,
    }
}

/// When, relative to `now`, in the catalogue's words: "Just now", "5 min ago", "3 days ago".
fn when(p: &styk_core::i18n::Presentation, then: f64, now: f64) -> String {
    let (unit, count) = library::relative_time(then, now);
    let key = match unit {
        "justNow" => return p.label(&Label::key("home.time.now")),
        "minutes" => "native.home.time.minutes",
        "hours" => "native.home.time.hours",
        "days" => "native.home.time.days",
        "months" => "native.home.time.months",
        _ => "native.home.time.years",
    };
    p.text(&Msg::count(key, count as f64))
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let view = &sources.state.home;
    let documents = &host.core.documents;
    let shown = host.shell().home() || documents.active().is_none();
    let lane = host.library();
    let snapshot = lane.map(|lane| lane.latest());
    let empty = library::Library::default();
    let list = snapshot.map_or(&empty, |snapshot| &snapshot.library);
    let p = host.core.presentation();
    let facts = |project: &Project| snapshot.and_then(|snapshot| snapshot.facts.get(&project.id).copied()).unwrap_or_default();
    // Only while Home shows: the editor's turns encode three numbers here.
    let shown_projects: Vec<&Project> = if shown { library::arrange(list, &facts, &view.query, (!view.folder.is_empty()).then_some(view.folder.as_str()), view.sort) } else { Vec::new() };
    let shown_projects: Vec<&Project> = if view.pinned_only { shown_projects.into_iter().filter(|project| project.pinned).collect() } else { shown_projects };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64);
    let pictures = host.user_data().map(|data| data.join("project-library").join("previews"));
    let tabs = documents.tabs();
    let folders: &[String] = if shown { &list.folders } else { &[] };
    let canvases: &[(&str, &str, u32, u32)] = if shown { &CANVASES } else { &[] };
    // The recovery offer and its copies, as the core's recovery views word them.
    let recovery = documents.recovery_view().filter(|recovery| shown && recovery.visible && !recovery.copies.is_empty());
    let fallback = documents.active().map_or(Label::key("app.untitled"), |document| Label::plain(document.name()));
    let offer = recovery.and_then(|recovery| model::offer(&recovery.copies, &fallback, view.zone));
    let chooser = recovery.map(|recovery| model::chooser(&recovery.copies, recovery.selected.as_ref(), recovery.busy, recovery.error.as_deref(), view.zone));
    let rows = chooser.as_ref().map_or(&[][..], |chooser| chooser.rows.as_slice());
    let copies = recovery.map_or(&[][..], |recovery| recovery.copies.as_slice());
    writer
        .root("Home")
        .bool("shown", shown)
        .bool("available", lane.is_some())
        .bool("loaded", snapshot.is_some_and(|snapshot| snapshot.serial > 0))
        .str("query", &view.query)
        .str("folder", &view.folder)
        .bool("pinned_only", view.pinned_only)
        .u8("sort", match view.sort {
            Sort::Opened => 0,
            Sort::Name => 1,
            Sort::Changed => 2,
        })
        .u32("listed", list.projects.len() as u32)
        .u32("pinned", list.projects.iter().filter(|project| project.pinned).count() as u32)
        .list("projects", shown_projects.len(), |i, rec| {
            let project = shown_projects[i];
            let file: FileFacts = facts(project);
            let open = tabs.iter().find(|document| document.target().is_some_and(|target| library::same_path(&target.key(), &project.path)));
            let mut meta: Vec<String> = Vec::new();
            if file.missing {
                meta.push(p.label(&Label::key("home.project.missing")));
            } else {
                if open.is_some() {
                    meta.push(p.label(&Label::key("home.project.open")));
                }
                match origin(project) {
                    1 => meta.push(p.label(&Label::key("home.origin.pivot"))),
                    2 => meta.push(p.label(&Label::key("home.origin.sticknodes"))),
                    _ => {}
                }
                if !project.folder.is_empty() && view.folder.is_empty() {
                    meta.push(project.folder.clone());
                }
                let at = if view.sort == Sort::Changed { file.modified.unwrap_or(project.opened_at) } else { project.opened_at };
                meta.push(when(p, at, now));
            }
            let stats = project.stats;
            let picture = snapshot.and_then(|snapshot| snapshot.pictures.get(&project.id)).filter(|_| !file.missing);
            let picture_path = match (picture, &pictures) {
                (Some(_), Some(folder)) => folder.join(format!("{}.png", project.id)).to_string_lossy().into_owned(),
                _ => String::new(),
            };
            let stamp = picture.map_or(0, |bytes| (Arc::as_ptr(bytes) as *const u8 as usize as u64) ^ ((bytes.len() as u64) << 40));
            rec.str("id", &project.id)
                .str("name", project.name())
                .str("file", project.file_name())
                .str("folder", &project.folder)
                .bool("pinned", project.pinned)
                .bool("missing", file.missing)
                .u64("open", open.map_or(0, |document| document.id().get()))
                .u8("origin", origin(project))
                .str("meta", &meta.join(" \u{b7} "))
                .u32("frames", stats.map_or(0, |stats| stats.frames))
                .f32("seconds", stats.filter(|stats| stats.fps > 0.0).map_or(0.0, |stats| (f64::from(stats.frames) / stats.fps) as f32))
                .u32("width", stats.map_or(0, |stats| stats.width))
                .u32("height", stats.map_or(0, |stats| stats.height))
                .u64("bytes", file.bytes.unwrap_or(0))
                .str("picture", &picture_path)
                .u64("picture_stamp", stamp);
        })
        .list("folders", folders.len(), |i, rec| {
            let name = &folders[i];
            rec.str("name", name).u32("count", list.projects.iter().filter(|project| &project.folder == name).count() as u32);
        })
        .list("canvases", canvases.len(), |i, rec| {
            let (id, key, width, height) = canvases[i];
            rec.str("id", id).str("label", &p.label(&Label::key(key))).u32("width", width).u32("height", height);
        })
        .str("recovery_title", &offer.as_ref().map(|offer| p.label(&offer.title)).unwrap_or_default())
        .str("recovery_text", &offer.as_ref().map(|offer| p.label(&offer.text)).unwrap_or_default())
        .bool("recovery_busy", chooser.as_ref().is_some_and(|chooser| chooser.busy))
        .str("recovery_error", &chooser.as_ref().and_then(|chooser| chooser.error.as_ref()).map(|error| p.label(error)).unwrap_or_default())
        .list("recovery", rows.len(), |i, rec| {
            let row = &rows[i];
            let read_only = copies.iter().find(|copy| copy.slot == row.slot).is_some_and(|copy| copy.read_only);
            rec.str("slot", row.slot.id()).str("name", &p.label(&row.name)).str("time", &row.time).u64("size", row.size as u64).bool("discardable", !read_only);
        })
        .done();
}
