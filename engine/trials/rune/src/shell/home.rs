//! Home: the page the application opens on (`docs/HOME.md`). Start a new animation in landscape, vertical or square,
//! or open a file; the projects the person opened or saved, with their pictures, pins and folders; Learn and Help.
//!
//! The list is the host's (`styk_host::library`, read and written on its own worker); its order, search and words are
//! the core's (`styk_core::shell::library`). Home shows over the docked window without moving it, and leaves as soon as
//! a project comes to the front.

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, SMALL, TITLE, c, ic, msg};
use rune::{Color, El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text, text_input};
use std::collections::HashMap;
use trial_shell::core::commands::{Command, CommandId};
use trial_shell::core::documents::DocumentId;
use trial_shell::core::i18n::Msg;
use trial_shell::core::shell::Event as ShellEvent;
use trial_shell::core::shell::library::{self, FileFacts, Project, Sort};
use trial_shell::core::shell::startup::CANVASES;
use trial_shell::look::Palette;
use trial_shell::styk_host::library::Change;

/// Which projects Home lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Pinned,
    Folder(String),
}

/// What Home keeps for itself: the search, the order and scope, an open card menu, the pictures it decoded.
#[derive(Default)]
pub struct Local {
    pub search: TextEdit,
    pub sort: Sort,
    pub scope: Scope,
    /// The card whose menu is open.
    pub menu: Option<String>,
    /// The new folder being named.
    pub folder: Option<TextEdit>,
    /// A project being renamed from its tab (the core's Rename has no dialog of its own yet).
    pub renaming: Option<(DocumentId, TextEdit)>,
    /// Open recent asked Home to show the list first.
    pub reveal_recent: bool,
    pub images: Option<rune::ImageCache>,
    pictures: HashMap<String, (usize, rune::Image)>,
    serial: u64,
    shown: bool,
}

fn t(s: &State, key: &'static str) -> String {
    msg(s, &Msg::new(key))
}

/// This part's turn: the list is read again each time Home shows, and the pictures that arrived are decoded once.
pub fn poll(s: &mut State, _tx: &mut Tx) -> bool {
    let showing = s.session.host().shell().home();
    let mut touched = false;
    if showing && !s.shell.home.shown {
        s.session.host_mut().library_change(Change::Refresh);
        touched = true;
    }
    s.shell.home.shown = showing;
    let serial = s.session.host().library().map_or(0, |lane| lane.latest().serial);
    if serial != s.shell.home.serial {
        s.shell.home.serial = serial;
        touched = true;
        if let (Some(lane), Some(cache)) = (s.session.host().library(), &s.shell.home.images) {
            for (id, png) in &lane.latest().pictures {
                let stamp = png.len();
                if s.shell.home.pictures.get(id).is_none_or(|(old, _)| *old != stamp) {
                    s.shell.home.pictures.insert(id.clone(), (stamp, cache.load(png.clone())));
                }
            }
        }
    }
    touched
}

/// Keys while a project's name is being typed: Enter renames, Escape gives up.
pub fn rename_key(s: &mut State, event: &KeyEvent) -> bool {
    match event.key {
        Key::Escape => s.shell.home.renaming = None,
        Key::Enter => {
            if let Some((id, edit)) = s.shell.home.renaming.take() {
                let name = edit.text.trim().to_string();
                if !name.is_empty() {
                    let request = trial_shell::core::documents::Request::Rename { document: id, name };
                    drop(s.session.host_mut().core.dispatch_document(request));
                }
            }
        }
        _ => return false,
    }
    true
}

fn start(s: &mut State, shape: usize) {
    let (_, _, width, height) = CANVASES[shape];
    if shape == 0 {
        s.run(CommandId::New);
        return;
    }
    if let Ok(startup) = trial_shell::styk_host::Host::startup_document() {
        let document = trial_shell::core::shell::startup::on_canvas(&startup, width, height);
        let name = t(s, "home.untitled");
        s.session.host_mut().open_document(document, name);
    }
}

fn open_listed(s: &mut State, project: &Project) {
    // A project that is open already comes to the front instead of opening twice.
    let open = s.session.core().documents.tabs().iter().find(|document| document.target().is_some_and(|target| library::same_path(&target.path().to_string_lossy(), &project.path))).map(|document| document.id());
    match open {
        Some(id) => s.send(Command::Activate(id)),
        None => s.session.host_mut().open(project.path.clone().into()),
    }
    if s.session.host().shell().home() && open.is_some() {
        s.shell_event(ShellEvent::Home);
    }
}

pub fn view(s: &State, p: &Palette) -> El {
    let host = s.session.host();
    let first = host.library().is_none_or(|lane| lane.latest().library.projects.is_empty()) && host.core.documents.tabs().is_empty();
    let front = host.core.documents.active().map(|document| document.project_name().to_string());
    // Head: welcome, and the way back to the project in front.
    let mut head = row().w_full().items_end().gap(16.0).child(
        col().gap(4.0).grow(1.0)
            .child(text(t(s, if first { "home.welcome" } else { "home.welcomeBack" })).font(rune::TextStyle::new(26.0, 700.0)).color(c(p.text_1)))
            .child(text(t(s, if first { "home.ledeFirst" } else { "home.lede" })).font(BODY).color(c(p.text_2))),
    );
    if let Some(name) = front {
        head = head.child(
            row().key("home-continue").h(40.0).px(16.0).gap(8.0).items_center().radius(20.0).border(1.0, c(p.line_2)).hover(c(p.surface_hover))
                .on_press(|s: &mut State| s.shell_event(ShellEvent::Home))
                .child(text(msg(s, &Msg::new("home.continue").with("name", name))).font(TITLE).color(c(p.text_1)).max_w(260.0).truncate())
                .child(ic("arrow-right", 16.0, c(p.text_1))),
        );
    }
    // Start: three canvases and a file.
    let mut tiles = row().w_full().gap(12.0);
    for (index, (_, key, width, height)) in CANVASES.iter().enumerate() {
        let ratio = *width as f32 / *height as f32;
        let (sw, sh) = if ratio >= 1.0 { (30.0, 30.0 / ratio) } else { (30.0 * ratio, 30.0) };
        tiles = tiles.child(
            tile(format!("home-start-{index}"), el().size(sw, sh).radius(3.0).fill(c(p.surface)).border(1.5, c(p.accent_line)), t(s, key), msg(s, &Msg::new("home.start.size").with("width", *width as f64).with("height", *height as f64)), p)
                .on_press(move |s: &mut State| start(s, index)),
        );
    }
    tiles = tiles.child(tile("home-start-open".into(), ic("folder", 20.0, c(p.text_2)), t(s, "home.start.open"), t(s, "home.start.openFor"), p).on_press(|s: &mut State| s.run(CommandId::Open)));
    let start = col().gap(12.0).child(text(t(s, "home.start.title")).font(HEAD).color(c(p.text_1))).child(tiles);
    let main = col().gap(24.0).grow(1.0).min_w(0.0).child(head).child(start).child(projects(s, p));
    let side = col().w(320.0).gap(16.0).child(learn(s, p)).child(help(s, p));
    let body = row().key("home-body").w_full().max_w(1240.0).padding(24.0).gap(24.0).items_start().child(main).child(side);
    let mut page = el().key("home").absolute(0.0, crate::band::HEIGHT).w_full().h(s.window[1] - crate::band::HEIGHT).fill(c(p.surface_field))
        .child(col().key("home-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).items_center().child(body));
    if let Some(menu) = card_menu(s, p) {
        page = page.child(menu);
    }
    page
}

fn tile(key: String, art: El, name: String, detail: String, p: &Palette) -> El {
    row().key(key).grow(1.0).min_w(0.0).padding(12.0).gap(12.0).items_center().radius(14.0).fill(c(p.surface)).hover(c(p.surface_hover)).border(1.0, c(p.line_1))
        .child(el().size(44.0, 44.0).radius(10.0).fill(c(p.surface_sunken)).center().child(art))
        .child(col().gap(2.0).min_w(0.0).child(text(name).font(LABEL).color(c(p.text_1)).truncate()).child(text(detail).font(SMALL).color(c(p.text_2)).truncate()))
}

fn chip(key: String, words: String, on: bool, p: &Palette) -> El {
    row().key(key).h(30.0).px(12.0).gap(6.0).items_center().radius(15.0)
        .fill(if on { c(p.surface_selected) } else { c(p.surface) })
        .hover(if on { c(p.surface_selected_hover) } else { c(p.surface_hover) })
        .child(text(words).font(LABEL).color(if on { c(p.accent_text) } else { c(p.text_1) }))
}

fn projects(s: &State, p: &Palette) -> El {
    let local = &s.shell.home;
    let mut tools = row().gap(8.0).items_center().child(text(t(s, "home.projects.title")).font(HEAD).color(c(p.text_1))).child(el().grow(1.0));
    let Some(lane) = s.session.host().library() else {
        // No data folder: no list is kept, as the browser build says.
        return col().gap(12.0).child(tools).child(empty(t(s, "home.projects.webTitle"), t(s, "home.projects.webText"), p));
    };
    let snapshot = lane.latest();
    tools = tools.child(
        row().key("home-search").w(220.0).h(32.0).px(10.0).gap(6.0).items_center().radius(9.0).fill(c(p.surface)).border(1.0, c(p.line_control))
            .child(ic("search", 14.0, c(p.text_3)))
            .child(text_input(&local.search, BODY).single_line().placeholder(t(s, "home.projects.search"), c(p.text_placeholder)).on_edit(|s: &mut State| &mut s.shell.home.search).grow(1.0)),
    );
    let order = match local.sort {
        Sort::Opened => "home.sort.recent",
        Sort::Name => "home.sort.name",
        Sort::Changed => "home.sort.modified",
    };
    tools = tools.child(
        row().key("home-sort").h(32.0).px(10.0).gap(6.0).items_center().radius(9.0).hover(c(p.surface_hover))
            .on_press(|s: &mut State| s.shell.home.sort = match s.shell.home.sort { Sort::Opened => Sort::Name, Sort::Name => Sort::Changed, Sort::Changed => Sort::Opened })
            .child(ic("sort", 15.0, c(p.text_2)))
            .child(text(msg(s, &Msg::new("home.projects.sortBy").with("order", t(s, order)))).font(LABEL).color(c(p.text_1))),
    );
    // Scopes: everything, the pinned ones, each folder, and a new folder.
    let all = snapshot.library.projects.len();
    let pinned = snapshot.library.projects.iter().filter(|project| project.pinned).count();
    let mut scopes = row().gap(6.0).wrap()
        .child(chip("home-scope-all".into(), format!("{}  {all}", t(s, "home.scope.all")), local.scope == Scope::All, p).on_press(|s: &mut State| s.shell.home.scope = Scope::All))
        .child(chip("home-scope-pinned".into(), format!("{}  {pinned}", t(s, "home.scope.pinned")), local.scope == Scope::Pinned, p).on_press(|s: &mut State| s.shell.home.scope = Scope::Pinned));
    for (index, folder) in snapshot.library.folders.iter().enumerate() {
        let count = snapshot.library.projects.iter().filter(|project| &project.folder == folder).count();
        let name = folder.clone();
        let on = local.scope == Scope::Folder(folder.clone());
        scopes = scopes.child(
            chip(format!("home-scope-folder-{index}"), format!("{folder}  {count}"), on, p)
                .on_press(move |s: &mut State| s.shell.home.scope = Scope::Folder(name.clone()))
                .on_secondary_press({
                    let name = folder.clone();
                    move |s: &mut State, _press, _tx: &mut Tx| s.session.host_mut().library_change(Change::DeleteFolder(name.clone()))
                }),
        );
    }
    scopes = match &local.folder {
        Some(edit) => scopes.child(
            row().key("home-new-folder").h(30.0).w(180.0).px(10.0).items_center().radius(15.0).border(1.0, c(p.accent_line))
                .child(text_input(edit, LABEL).single_line().placeholder(t(s, "home.folder.name"), c(p.text_placeholder)).on_edit(|s: &mut State| s.shell.home.folder.get_or_insert_with(TextEdit::default)).on_submit(|s: &mut State, _tx: &mut Tx| {
                    if let Some(edit) = s.shell.home.folder.take() {
                        s.session.host_mut().library_change(Change::CreateFolder(edit.text.clone()));
                    }
                }).grow(1.0)),
        ),
        None => scopes.child(
            row().key("home-scope-new").h(30.0).px(12.0).gap(6.0).items_center().radius(15.0).border(1.0, c(p.line_3)).hover(c(p.surface_hover))
                .on_press(|s: &mut State| s.shell.home.folder = Some(super::focused_edit()))
                .child(ic("plus", 13.0, c(p.text_2)))
                .child(text(t(s, "home.scope.newFolder")).font(LABEL).color(c(p.text_2))),
        ),
    };
    let facts = |project: &Project| snapshot.facts.get(&project.id).copied().unwrap_or_default();
    let folder = match &local.scope {
        Scope::Folder(name) => Some(name.as_str()),
        _ => None,
    };
    let mut shown = library::arrange(&snapshot.library, &facts, &local.search.text, folder, local.sort);
    if local.scope == Scope::Pinned {
        shown.retain(|project| project.pinned);
    }
    let grid = if shown.is_empty() {
        let query = local.search.text.trim().to_string();
        if !query.is_empty() {
            empty(msg(s, &Msg::new("home.projects.noMatch").with("query", query)), t(s, "home.projects.noMatchText"), p)
        } else if folder.is_some() {
            empty(t(s, "home.projects.emptyFolder"), t(s, "home.projects.emptyFolderText"), p)
        } else {
            empty(t(s, "home.projects.emptyTitle"), t(s, "home.projects.emptyText"), p)
        }
    } else {
        // Cards of at least 188 points fill each row, as today's auto-fill grid does.
        let width = (s.window[0] - 24.0 * 3.0 - 320.0).clamp(400.0, 1240.0 - 24.0 * 3.0 - 320.0);
        let columns = ((width + 12.0) / (188.0 + 12.0)).floor().max(1.0) as usize;
        let card_w = (width - 12.0 * (columns as f32 - 1.0)) / columns as f32;
        let mut grid = col().gap(12.0);
        for chunk in shown.chunks(columns) {
            let mut line = row().gap(12.0);
            for project in chunk {
                line = line.child(card(s, project, facts(project), card_w, p));
            }
            grid = grid.child(line);
        }
        grid
    };
    col().gap(12.0).child(tools).child(scopes).child(grid)
}

fn empty(title: String, detail: String, p: &Palette) -> El {
    col().w_full().padding(24.0).gap(6.0).radius(14.0).fill(c(p.surface)).border(1.0, c(p.line_1)).items_center()
        .child(text(title).font(TITLE).color(c(p.text_1)))
        .child(text(detail).font(BODY).color(c(p.text_2)).wrap())
}

fn when(s: &State, time: Option<f64>) -> String {
    let Some(time) = time else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64);
    let (unit, count) = library::relative_time(time, now);
    match unit {
        "justNow" => t(s, "home.time.now"),
        unit => {
            let english = match unit {
                "minutes" => "min",
                "hours" => "h",
                "days" => "d",
                "months" => "mo",
                _ => "y",
            };
            format!("{count} {english}")
        }
    }
}

fn card(s: &State, project: &Project, facts: FileFacts, width: f32, p: &Palette) -> El {
    let open = s.session.core().documents.tabs().iter().any(|document| document.target().is_some_and(|target| library::same_path(&target.path().to_string_lossy(), &project.path)));
    let pivot = matches!(project.extension().as_str(), "piv" | "stknds");
    let mut art = el().w_full().h(width * 9.0 / 16.0).radius(14.0).fill(if pivot { c(p.tint_time_soft) } else { c(p.surface_sunken) }).center();
    match s.shell.home.pictures.get(&project.id).filter(|_| !facts.missing) {
        Some((_, image)) => {
            // The whole stage as the person framed it: a vertical or square animation sits in the middle of the card.
            let (box_w, box_h) = (width, width * 9.0 / 16.0);
            let ratio = project.stats.map_or(16.0 / 9.0, |stats| stats.width as f32 / stats.height.max(1) as f32);
            let (w, h) = if ratio >= box_w / box_h { (box_w, box_w / ratio) } else { (box_h * ratio, box_h) };
            art = art.child(el().size(w, h).pixels(image.pixels()));
        }
        None => art = art.child(ic(if facts.missing { "warning" } else if pivot { "import" } else { "frame" }, 28.0, if pivot { c(p.tint_time_ink) } else { c(p.text_3) })),
    }
    if project.pinned {
        art = art.child(el().absolute(8.0, 8.0).size(22.0, 22.0).radius(11.0).fill(c(p.surface_raised)).center().child(ic("pin", 12.0, c(p.accent_text))));
    }
    let mut line = Vec::new();
    if facts.missing {
        line.push(t(s, "home.project.missing"));
    } else {
        if open {
            line.push(t(s, "home.project.open"));
        }
        match project.extension().as_str() {
            "piv" => line.push(t(s, "home.origin.pivot")),
            "stknds" => line.push(t(s, "home.origin.sticknodes")),
            _ => {}
        }
        if !project.folder.is_empty() && !matches!(s.shell.home.scope, Scope::Folder(_)) {
            line.push(project.folder.clone());
        }
        line.push(when(s, if s.shell.home.sort == Sort::Changed { facts.modified } else { Some(project.opened_at) }));
    }
    let meta = line.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let id = project.id.clone();
    let listed = project.clone();
    let mut words = row().w_full().px(12.0).pt(10.0).pb(12.0).gap(6.0).items_center()
        .child(col().gap(2.0).grow(1.0).min_w(0.0)
            .child(text(project.name().to_string()).font(LABEL).color(if facts.missing { c(p.text_3) } else { c(p.text_1) }).truncate())
            .child(row().gap(6.0).items_center()
                .children(open.then(|| el().size(6.0, 6.0).radius(3.0).fill(c(p.accent))))
                .child(text(meta).font(SMALL).color(if facts.missing { c(p.warning_text) } else { c(p.text_2) }).truncate())));
    words = words.child(
        el().key(format!("home-project-more-{id}")).size(28.0, 28.0).center().radius(14.0).hover(c(p.surface_hover))
            .on_press({
                let id = id.clone();
                move |s: &mut State| s.shell.home.menu = if s.shell.home.menu.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) }
            })
            .child(ic("more", 16.0, c(p.text_2))),
    );
    col().key(format!("home-project-{id}")).w(width).radius(14.0).fill(c(p.surface)).border(1.0, c(p.line_1)).hover(c(p.surface_hover))
        .on_press(move |s: &mut State| {
            if !facts.missing {
                open_listed(s, &listed);
            }
        })
        .child(art)
        .child(words)
}

/// A card's menu: open, pin, move to a folder, show in the file manager, take off the list.
fn card_menu(s: &State, p: &Palette) -> Option<El> {
    let id = s.shell.home.menu.clone()?;
    let lane = s.session.host().library()?;
    let project = lane.latest().library.projects.iter().find(|project| project.id == id)?.clone();
    let folders = lane.latest().library.folders.clone();
    let mut rows = col().key("home-project-menu").w(240.0).py(6.0).radius(14.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(10.0, 32.0, Color::BLACK.alpha(0.32));
    let item = |key: String, glyph: &str, words: String, danger: bool| {
        row().key(key).h(32.0).mx(6.0).px(10.0).gap(10.0).items_center().radius(8.0).hover(c(p.surface_hover))
            .child(ic(glyph, 15.0, if danger { c(p.danger_text) } else { c(p.text_2) }))
            .child(text(words).font(LABEL).color(if danger { c(p.danger_text) } else { c(p.text_1) }).truncate())
    };
    let listed = project.clone();
    rows = rows.child(item("home-menu-open".into(), "folder-open", t(s, "home.project.openIt"), false).on_press(move |s: &mut State| {
        s.shell.home.menu = None;
        open_listed(s, &listed);
    }));
    let (pin_id, pinned) = (project.id.clone(), project.pinned);
    rows = rows.child(item("home-menu-pin".into(), "pin", t(s, if pinned { "home.project.unpin" } else { "home.project.pin" }), false).on_press(move |s: &mut State| {
        s.shell.home.menu = None;
        s.session.host_mut().library_change(Change::Pin(pin_id.clone(), !pinned));
    }));
    rows = rows.child(el().h(9.0).w_full().center().child(el().h(1.0).w_full().mx(10.0).fill(c(p.line_1))));
    rows = rows.child(row().h(26.0).px(16.0).items_center().child(text(t(s, "home.project.moveTo")).font(SMALL).color(c(p.text_3))));
    for (index, folder) in std::iter::once(String::new()).chain(folders).enumerate() {
        let (target, project_id) = (folder.clone(), project.id.clone());
        let words = if folder.is_empty() { t(s, "home.folder.none") } else { folder.clone() };
        let current = project.folder == folder;
        rows = rows.child(item(format!("home-menu-folder-{index}"), if current { "check" } else { "folder" }, words, false).on_press(move |s: &mut State| {
            s.shell.home.menu = None;
            s.session.host_mut().library_change(Change::File(project_id.clone(), target.clone()));
        }));
    }
    rows = rows.child(el().h(9.0).w_full().center().child(el().h(1.0).w_full().mx(10.0).fill(c(p.line_1))));
    let path = project.path.clone();
    rows = rows.child(item("home-menu-reveal".into(), "folder", t(s, "home.project.reveal"), false).on_press(move |s: &mut State| {
        s.shell.home.menu = None;
        // The file manager, with the file selected: a program of the system's, started and not waited for.
        let _ = std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn();
    }));
    let remove_id = project.id.clone();
    rows = rows.child(item("home-menu-remove".into(), "trash", t(s, "home.project.remove"), true).on_press(move |s: &mut State| {
        s.shell.home.menu = None;
        s.session.host_mut().library_change(Change::Remove(remove_id.clone()));
    }));
    Some(
        el().key("home-menu-outside").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.shell.home.menu = None)
            .child(row().w_full().h_full().justify_center().items_center().child(rows)),
    )
}

fn learn(s: &State, p: &Palette) -> El {
    col().key("home-learn").w_full().padding(16.0).gap(10.0).radius(16.0).fill(c(p.surface)).border(1.0, c(p.line_1))
        .child(text(t(s, "home.learn.title")).font(HEAD).color(c(p.text_1)))
        .child(text(t(s, "home.learn.startHere")).font(SMALL).color(c(p.text_3)))
        .child(
            row().key("home-learn-start").h(40.0).px(14.0).gap(8.0).items_center().radius(20.0).fill(c(p.primary)).hover(c(p.primary_hover))
                .on_press(|s: &mut State| crate::shell::ask_command(s, CommandId::Tutorials))
                .child(ic("play", 14.0, c(p.on_primary)))
                .child(text(msg(s, &Msg::new("home.learn.start").with("minutes", 2.0))).font(TITLE).color(c(p.on_primary))),
        )
}

fn help(s: &State, p: &Palette) -> El {
    let line = |key: &str, glyph: &str, title: String, detail: String| {
        row().key(key.to_string()).h(52.0).px(10.0).gap(12.0).items_center().radius(10.0).hover(c(p.surface_hover))
            .child(el().size(32.0, 32.0).radius(9.0).fill(c(p.surface_sunken)).center().child(ic(glyph, 16.0, c(p.text_2))))
            .child(col().gap(2.0).child(text(title).font(LABEL).color(c(p.text_1))).child(text(detail).font(SMALL).color(c(p.text_2))))
    };
    col().key("home-help").w_full().padding(16.0).gap(6.0).radius(16.0).fill(c(p.surface)).border(1.0, c(p.line_1))
        .child(text(t(s, "home.help.title")).font(HEAD).color(c(p.text_1)))
        .child(line("home-help-shortcuts", "keyboard", t(s, "home.help.shortcuts"), t(s, "home.help.shortcutsLine")).on_press(|s: &mut State| s.shell.page = crate::shell::Page::Shortcuts))
        .child(line("home-help-commands", "search", t(s, "home.help.commands"), t(s, "home.help.commandsLine")).on_press(|s: &mut State| crate::shell::palette::open(s)))
}
