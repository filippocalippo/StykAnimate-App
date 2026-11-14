//! The `home` section: Home's list while Home is in front.

use styk_core::home::{self, Card, Scope};
use styk_core::i18n::Msg;
use styk_core::settings::SettingId;
use styk_core::shell::library::{same_path, Library, Project};
use styk_core::shell::startup::CANVASES;

use super::Sources;
use crate::wire::Writer;

/// The wall clock in milliseconds since the Unix epoch, to the minute: a card's "5 minutes ago" then changes the section's
/// bytes once a minute, not on every turn.
fn this_minute() -> f64 {
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |since| since.as_millis() as f64);
    (millis / 60_000.0).floor() * 60_000.0
}

pub fn encode(writer: &mut Writer, sources: &Sources) {
    let host = sources.host;
    let core = &host.core;
    let shown = core.documents.active().is_none() || host.shell().home();
    // The list costs only while Home is in front.
    let lane = host.library().filter(|_| shown);
    let screen = &sources.state.screens.home;
    let presentation = core.presentation();
    let sort = core.settings().value(SettingId::HomeSort);
    let sort = sort.as_str().unwrap_or("recent");
    let layout = core.settings().value(SettingId::HomeLayout);
    let empty = Library::default();
    let library = lane.map_or(&empty, |lane| &lane.latest().library);
    let facts = |project: &Project| lane.and_then(|lane| lane.latest().facts.get(&project.id).copied()).unwrap_or_default();
    let scope = home::valid_scope(screen.scope.clone(), library);
    let scopes = if lane.is_some() { home::scopes(library) } else { Vec::new() };
    let visible = if lane.is_some() { home::visible(library, &facts, &scope, &screen.query, home::sort_of(sort)) } else { Vec::new() };
    let first = (screen.first as usize).min(visible.len());
    let end = (first + screen.count as usize).min(visible.len());
    let now = this_minute();
    let tabs = core.documents.tabs();
    let cards: Vec<(Card, u64)> = visible[first..end]
        .iter()
        .map(|project| {
            let open = tabs.iter().find(|document| document.target().is_some_and(|target| same_path(&target.key(), &project.path))).map_or(0, |document| document.id().get());
            (home::card(project, facts(project), open != 0, now, presentation), open)
        })
        .collect();
    let (empty_title, empty_text) = if lane.is_none() || !visible.is_empty() {
        (String::new(), String::new())
    } else if !screen.query.is_empty() {
        (presentation.text(&Msg::new("home.projects.noMatch").with("query", screen.query.clone())), presentation.text(&Msg::new("home.projects.noMatchText")))
    } else if matches!(scope, Scope::Folder(_)) {
        (presentation.text(&Msg::new("home.projects.emptyFolder")), presentation.text(&Msg::new("home.projects.emptyFolderText")))
    } else {
        (presentation.text(&Msg::new("home.projects.emptyTitle")), presentation.text(&Msg::new("home.projects.emptyText")))
    };
    let folder_of = |scope: &Scope| match scope {
        Scope::Folder(name) => name.clone(),
        _ => String::new(),
    };
    writer
        .root("Home")
        .bool("shown", shown)
        .bool("available", host.library().is_some())
        .u8("scope", scope.kind())
        .str("folder", &folder_of(&scope))
        .str("query", &screen.query)
        .str("sort", sort)
        .str("layout", layout.as_str().unwrap_or("grid"))
        .list("scopes", scopes.len(), |i, rec| {
            let (scope, count) = &scopes[i];
            rec.u8("scope", scope.kind()).str("folder", &folder_of(scope)).str("title", &scope.title(presentation)).u32("count", *count as u32);
        })
        .u32("total", visible.len() as u32)
        .u32("first", first as u32)
        .list("projects", cards.len(), |i, rec| {
            let (card, open) = &cards[i];
            let picture = match (card.preview, lane) {
                (true, Some(lane)) => lane.picture_path(&card.id).to_string_lossy().into_owned(),
                _ => String::new(),
            };
            // The picture the list's worker read: its allocation and length change when a new one is stored.
            let stamp = lane.and_then(|lane| lane.latest().pictures.get(&card.id)).map_or(0, |bytes| (bytes.as_ptr() as u64) ^ bytes.len() as u64);
            rec.str("id", &card.id)
                .str("name", &card.name)
                .str("folder", &card.folder)
                .bool("pinned", card.pinned)
                .bool("missing", card.missing)
                .u64("open", *open)
                .str("origin", card.origin)
                .str("origin_label", &card.origin_label)
                .str("opened", &card.opened)
                .str("changed", &card.changed)
                .str("length", &card.length)
                .str("size", &card.size)
                .str("picture", &picture)
                .u64("picture_stamp", stamp);
        })
        .str("empty_title", &empty_title)
        .str("empty_text", &empty_text)
        .bool("starts_here", core.settings().value(SettingId::ShowHomeOnStartup).as_bool() != Some(false))
        .list("canvases", CANVASES.len(), |i, rec| {
            let (id, label, width, height) = CANVASES[i];
            rec.str("id", id).str("label", &presentation.text(&Msg::new(label))).u32("width", width).u32("height", height);
        })
        .list("ask", usize::from(screen.ask.is_some()), |_, rec| {
            let Some(ask) = &screen.ask else { return };
            let (value, max, danger) = match &ask.kind {
                styk_core::overlay::dialog::Kind::Prompt { value, max } => (value.as_str(), *max as u32, false),
                styk_core::overlay::dialog::Kind::Confirm { danger } => ("", 0, *danger),
                styk_core::overlay::dialog::Kind::Choose { .. } => ("", 0, false),
            };
            rec.u64("id", ask.id)
                .u8("kind", ask.kind.code())
                .str("title", &ask.title)
                .str("text", &ask.text)
                .str("value", value)
                .u32("max", max)
                .str("confirm", &ask.confirm)
                .str("cancel", &ask.cancel)
                .bool("danger", danger)
                .str("error", &ask.error);
        })
        .done();
}
