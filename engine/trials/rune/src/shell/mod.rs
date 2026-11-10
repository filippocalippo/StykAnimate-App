//! The shell around the docked window: files and pickers, Home, the menus, the messages, the dialogs, Settings, Export,
//! the command palette, the keys and the window itself.
//!
//! Everything it decides is the core's or the host's: the band's layout and the tabs (`styk_core::shell`), the menus and
//! the message slot (`Core::overlays`), the close prompt and the recovery offer (`Core::recovery`), the shortcuts
//! (`Command::KeyPressed`), the project list (`styk_host::library`). This part places them on the window and turns what
//! the person does into their commands. It never waits: a picker answers on a later frame, a list arrives from its worker.

pub mod export;
pub mod home;
pub mod keys;
pub mod menus;
pub mod palette;
pub mod popup;
pub mod settings;
pub mod timing;
pub mod window;

use crate::State;
use crate::ui::{BODY, HEAD, LABEL, TITLE, c, ic, label, msg};
use rune::{Color, El, FileDialogOptions, Key, KeyEvent, Tx, col, el, row, text};
use std::path::PathBuf;
use trial_shell::core::commands::{Command, CommandId, DialogRequest};
use trial_shell::core::focus::{FocusArea, FocusId, FocusTarget, ScopeId, TargetKind};
use trial_shell::core::overlay::host::Event as OverlayEvent;
use trial_shell::core::overlay::messages::Tone;
use trial_shell::core::recovery::model::{Choice, Event as RecoveryEvent};
use trial_shell::core::shell::Event as ShellEvent;
use trial_shell::look::Palette;
use trial_shell::styk_host::Ask;

/// A page or dialog of the shell drawn over the window (besides Home, which the core's shell owns).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    None,
    Settings,
    Export,
    Palette,
    Shortcuts,
}

/// What this part keeps for itself between frames.
#[derive(Default)]
pub struct Local {
    pub page: Page,
    pub home: home::Local,
    pub settings: settings::Local,
    pub export: export::Local,
    pub palette: palette::Local,
    pub timing: timing::Local,
    pub popup: popup::Local,
    /// The tab whose menu is open.
    tab_menu: Option<trial_shell::core::documents::DocumentId>,
    title: String,
    /// Where the pointer last was, in window points: the panel under it hears the keys first.
    pub pointer: [f32; 2],
    /// The bounds last reported to the overlay host (the mark, the rows of the open menus).
    bounds: Vec<(FocusId, [f64; 4])>,
    registered: bool,
    deadline: Option<u64>,
    quitting: bool,
}

/// The focus targets this part registers so the registry knows which panel has the keys.
const STAGE_AREA: FocusId = FocusId(9_001);
const TIMELINE_AREA: FocusId = FocusId(9_002);

/// What this part draws over the docked window, in painter order: Home, a page, the menus, the dialogs, the message.
pub fn overlay(s: &State, p: &Palette) -> Vec<El> {
    let mut out = Vec::new();
    let host = s.session.host();
    if host.shell().home() {
        out.push(home::view(s, p));
    }
    match s.shell.page {
        Page::Settings => out.push(settings::view(s, p)),
        Page::Export => out.push(export::view(s, p)),
        Page::Palette => out.push(palette::view(s, p)),
        Page::Shortcuts => out.push(palette::shortcuts(s, p)),
        Page::None => {}
    }
    out.extend(board(s, p));
    out.extend(rename(s, p));
    out.extend(menus::view(s, p));
    if let Some(dialog) = closing(s, p) {
        out.push(dialog);
    }
    if let Some(dialog) = chooser(s, p) {
        out.push(dialog);
    }
    out.extend(export::progress(s, p));
    if let Some(message) = message(s, p) {
        out.push(message);
    }
    out
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut touched = false;
    let [width, height] = s.window;
    if width > 0.0 {
        s.session.host_mut().resized(width, height);
    }
    if !s.shell.registered {
        s.shell.registered = true;
        let targets = vec![FocusTarget::new(STAGE_AREA.0, FocusArea::Stage, TargetKind::Control), FocusTarget::new(TIMELINE_AREA.0, FocusArea::Timeline, TargetKind::Control)];
        let _ = s.session.host_mut().core.focus_mut().register(ScopeId::ROOT, targets);
    }
    // The pickers the core asked for: shown after this frame, answered on a later one.
    for (id, request) in s.session.host_mut().take_dialogs() {
        touched = true;
        match request {
            DialogRequest::Open { title, filters } => {
                let mut options = FileDialogOptions { title, ..Default::default() };
                for filter in &filters {
                    let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
                    options = options.filter(&filter.label, &extensions);
                }
                tx.open_file(options, move |s: &mut State, result, _tx: &mut Tx| answer(s, id, result.map_err(|error| error.to_string())));
            }
            DialogRequest::Save { title, name, filter } => {
                let extensions: Vec<&str> = filter.extensions.iter().map(String::as_str).collect();
                let file_name = if name.to_ascii_lowercase().ends_with(".styk") { name } else { format!("{name}.styk") };
                let options = FileDialogOptions { title, file_name: Some(file_name), ..Default::default() }.filter(&filter.label, &extensions);
                tx.save_file(options, move |s: &mut State, result, _tx: &mut Tx| answer(s, id, result.map_err(|error| error.to_string())));
            }
        }
    }
    for ask in s.session.host_mut().take_asks() {
        touched = true;
        let Ask::Command(id) = ask;
        ask_command(s, id);
    }
    if s.session.host().quit() && !s.shell.quitting {
        s.shell.quitting = true;
        tx.quit();
    }
    let title = s.session.host().title();
    if title != s.shell.title {
        s.shell.title = title.clone();
        tx.set_title(title);
        touched = true;
    }
    // The geometry the overlay host places submenus and the mark's menu from.
    let bounds = menus::bounds(s);
    if bounds != s.shell.bounds {
        s.shell.bounds = bounds.clone();
        let now = s.session.now();
        let rects = bounds.into_iter().map(|(id, [x, y, w, h])| (id, trial_shell::core::overlay::placement::Rect { x, y, width: w, height: h })).collect();
        s.send(Command::Overlay { event: OverlayEvent::Bounds(rects), now });
    }
    // The core's own deadlines (a message that times out, a submenu's hover delay, an autosave): one wake at the
    // earliest, never a timer per owner.
    let now = s.session.now();
    let deadline = s.session.core().wake_deadline(true);
    if deadline != s.shell.deadline {
        s.shell.deadline = deadline;
        if let Some(due) = deadline {
            tx.wake_after(std::time::Duration::from_millis(due.saturating_sub(now).max(1)));
        }
    }
    timing::poll(s);
    tab_menu(s, tx);
    touched |= popup::poll(s, tx);
    touched |= home::poll(s, tx);
    touched |= export::poll(s, tx);
    touched
}

fn answer(s: &mut State, id: u64, result: Result<Option<PathBuf>, String>) {
    s.session.host_mut().answer_dialog(id, result);
}

/// A registry command whose page or dialog belongs to the window.
pub fn ask_command(s: &mut State, id: CommandId) {
    match id {
        CommandId::Settings => s.shell.page = Page::Settings,
        CommandId::Export => export::open(s),
        CommandId::CommandPalette => palette::open(s),
        CommandId::Help => s.shell.page = Page::Shortcuts,
        CommandId::OpenRecent => {
            s.shell.home.reveal_recent = true;
            if !s.session.host().shell().home() {
                s.shell_event(ShellEvent::Home);
            }
        }
        CommandId::NewWindow => {
            // A second window is a second program on the same profile, as today's "New window".
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).spawn();
            }
        }
        CommandId::Rename => s.shell.home.renaming = s.session.core().documents.active().map(|document| (document.id(), rune::TextEdit::new(document.project_name()))),
        _ => {
            // A feature not ported yet says so in the message slot instead of pretending to run.
            let words = msg(s, &trial_shell::core::i18n::Msg::new(id.info().label));
            let now = s.session.now();
            let mut message = trial_shell::core::overlay::messages::Message::new((1 << 51) + now, format!("not-yet-{id:?}"), Tone::Info, false, Vec::new());
            message.text = format!("{words} · {}", msg(s, &trial_shell::core::i18n::Msg::new("native.notYet")));
            s.send(Command::Overlay { event: OverlayEvent::ShowMessage(message), now });
        }
    }
}

/// A key: an open page, dialog or menu hears it first, then Escape steps back, then the shortcut registry with the panel
/// under the pointer as the one with focus.
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let core = s.session.core();
    // A menu of the overlay host takes its keys (arrows, Enter, Escape, type-ahead).
    if !core.overlays().menus().is_empty() {
        if let Some(name) = keys::name(&event.key) {
            let name = match name.as_str() {
                "Space" => " ".to_string(),
                n if n.starts_with("Key") && n.len() == 4 => n[3..].to_ascii_lowercase(),
                _ => name,
            };
            let now = s.session.now();
            s.send(Command::Overlay { event: OverlayEvent::Key { key: name, ctrl: event.mods.ctrl, meta: false, alt: event.mods.alt }, now });
        }
        return true;
    }
    if let Some((_, closing)) = core.recovery().closing() {
        let save = closing.save_available;
        match event.key {
            Key::Escape => s.send(Command::Recovery(RecoveryEvent::Respond(Choice::Cancel))),
            Key::Enter if save => s.send(Command::Recovery(RecoveryEvent::Respond(Choice::Save))),
            _ => {}
        }
        return true;
    }
    if core.recovery_chooser().is_some() {
        if event.key == Key::Escape {
            s.send(Command::Recovery(RecoveryEvent::CancelChooser));
        }
        return true;
    }
    if s.shell.home.renaming.is_some() {
        return home::rename_key(s, event);
    }
    match s.shell.page {
        Page::Palette => return palette::key(s, event, tx),
        Page::Export => return export::key(s, event, tx),
        Page::Settings | Page::Shortcuts if event.key == Key::Escape => {
            s.shell.page = Page::None;
            return true;
        }
        Page::Settings | Page::Shortcuts => {}
        Page::None => {}
    }
    // The Ctrl+Tab board takes every key while it shows.
    if s.session.host().shell().board_open() {
        use trial_shell::core::shell::switcher::{self, BoardKey};
        let key = match event.key {
            Key::Tab => Some(BoardKey::Tab),
            Key::Right | Key::Down => Some(BoardKey::Forward),
            Key::Left | Key::Up => Some(BoardKey::Back),
            Key::Enter => Some(BoardKey::Commit),
            Key::Escape => Some(BoardKey::Escape),
            _ => None,
        };
        if let Some(key) = key.and_then(|key| switcher::board_key(key, event.mods.shift)) {
            s.shell_event(ShellEvent::SwitcherKey(key));
        }
        return true;
    }
    match event.key {
        Key::Tab if event.mods.ctrl => {
            s.shell_event(ShellEvent::CtrlTab { backwards: event.mods.shift, held: true });
            return true;
        }
        Key::PageDown if event.mods.ctrl => {
            s.shell_event(ShellEvent::Neighbour(1));
            return true;
        }
        Key::PageUp if event.mods.ctrl => {
            s.shell_event(ShellEvent::Neighbour(-1));
            return true;
        }
        Key::Escape if s.session.host().shell().home() && s.session.core().documents.active().is_some() => {
            s.shell_event(ShellEvent::Home);
            return true;
        }
        _ => {}
    }
    false
}

/// A key nobody took: the shortcut registry, with the panel under the pointer holding focus.
pub fn shortcut(s: &mut State, event: &KeyEvent, repeat: bool) -> bool {
    let Some(chord) = keys::chord(event) else { return false };
    focus_under_pointer(s);
    s.send(Command::KeyPressed { chord, repeat, prevented: false });
    true
}

/// A key came up: a held shortcut (Space to play or pan) ends, and the Ctrl+Tab board commits.
pub fn key_up(s: &mut State, event: &KeyEvent) -> bool {
    if matches!(event.key, Key::Modifier { modifier: rune::Modifier::ControlLeft | rune::Modifier::ControlRight, pressed: false }) && s.session.host().shell().board_open() {
        s.shell_event(ShellEvent::ModifierReleased);
        return true;
    }
    let Some(name) = keys::name(&event.key) else { return false };
    s.send(Command::KeyReleased { key: name, cancelled: false });
    true
}

fn focus_under_pointer(s: &mut State) {
    let [x, y] = s.shell.pointer;
    let dock = s.session.core().dock();
    let solution = dock.solution();
    let mut area = None;
    for group in dock.layout().groups() {
        let Some(rect) = solution.groups.get(&group.id) else { continue };
        let inside = f64::from(x) >= rect.x && f64::from(x) < rect.x + rect.w && f64::from(y) >= rect.y && f64::from(y) < rect.y + rect.h;
        if inside {
            area = group.tabs.get(group.active).map(|panel| panel.kind.clone());
        }
    }
    let target = match area.as_deref() {
        Some("timeline") => Some(TIMELINE_AREA),
        Some("stage") => Some(STAGE_AREA),
        _ => None,
    };
    let focus = s.session.host_mut().core.focus_mut();
    if let Some(target) = target {
        if focus.focused() != Some(target) {
            let _ = focus.focus(target);
        }
    }
}

/// The message slot: the core's current message, under the band's middle as today's stage header shows it.
fn message(s: &State, p: &Palette) -> Option<El> {
    let core = s.session.core();
    let message = core.overlays().messages().current()?;
    let (glyph, ink) = match message.tone {
        Tone::Success => (Some("check"), p.success_text),
        Tone::Warning => (Some("warning"), p.warning_text),
        Tone::Error => (Some("error"), p.danger_text),
        Tone::Info => (message.icon.as_deref(), p.accent_text),
    };
    let id = message.id;
    let mut pill = row().key("message").min_h(40.0).px(14.0).gap(8.0).items_center().radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(6.0, 18.0, Color::BLACK.alpha(0.3))
        .on_hover_change(|s: &mut State, over: bool, _tx: &mut Tx| {
            let now = s.session.now();
            s.send(Command::Overlay { event: OverlayEvent::MessageHover(over), now });
        });
    if let Some(glyph) = glyph.or(message.icon.as_deref()) {
        pill = pill.child(ic(glyph, 16.0, c(ink)));
    }
    if !message.title.is_empty() {
        pill = pill.child(text(message.title.clone()).font(TITLE).color(c(p.text_1)));
    }
    pill = pill.child(text(message.text.clone()).font(BODY).color(c(p.text_2)).max_w(560.0).truncate());
    if message.task {
        pill = pill.child(el().size(96.0, 4.0).radius(2.0).fill(c(p.slider_track)));
    }
    for (index, action) in message.actions.iter().enumerate() {
        let mut button = row().key(format!("message-action-{index}")).h(28.0).px(10.0).center().radius(14.0).hover(c(p.surface_hover))
            .on_press(move |s: &mut State| {
                let now = s.session.now();
                s.send(Command::Overlay { event: OverlayEvent::MessageAction { id, index }, now });
            })
            .child(text(action.label.clone()).font(TITLE).color(c(p.text_link)));
        if action.outline {
            button = button.border(1.0, c(p.line_2));
        }
        pill = pill.child(button);
    }
    if message.dismissible {
        pill = pill.child(
            el().key("message-dismiss").size(24.0, 24.0).center().radius(12.0).hover(c(p.surface_hover))
                .on_press(move |s: &mut State| {
                    let now = s.session.now();
                    s.send(Command::Overlay { event: OverlayEvent::MessageDismiss(id), now });
                })
                .child(ic("close", 12.0, c(p.text_3))),
        );
    }
    let top = crate::band::HEIGHT + 56.0;
    Some(el().key("message-row").absolute(0.0, top).w_full().center().child(pill))
}

fn button(key: &str, words: String, primary: bool, danger: bool, p: &Palette) -> El {
    let ink = if primary { c(p.on_primary) } else if danger { c(p.danger_text) } else { c(p.text_1) };
    row().key(key).h(34.0).px(14.0).center().radius(17.0)
        .fill(if primary { c(p.primary) } else { Color::TRANSPARENT })
        .hover(if primary { c(p.primary_hover) } else { c(p.surface_hover) })
        .child(text(words).font(TITLE).color(ink))
}

/// A dialog's card over a dimmed window.
pub fn modal(key: &str, width: f32, body: El, p: &Palette, dismiss: impl Fn(&mut State) + 'static) -> El {
    el().key(format!("{key}-backdrop")).absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_backdrop)).center()
        .child(col().key(key).w(width).padding(24.0).gap(16.0).radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).shadow(12.0, 40.0, Color::BLACK.alpha(0.35)).child(body).modal(true, dismiss))
}

/// The close prompt: save, discard or cancel the project's unsaved work (and Retry when its recovery copy failed).
fn closing(s: &State, p: &Palette) -> Option<El> {
    let (_, closing) = s.session.core().recovery().closing()?;
    let title = label(s, &closing.title);
    let body = label(s, &closing.body);
    let respond = |choice: Choice| move |s: &mut State| s.send(Command::Recovery(RecoveryEvent::Respond(choice)));
    let mut content = col().gap(14.0)
        .child(row().items_center().child(text(title).font(HEAD).color(c(p.text_1)).grow(1.0)).child(el().key("close-prompt-x").size(28.0, 28.0).center().radius(14.0).hover(c(p.surface_hover)).on_press(respond(Choice::Cancel)).child(ic("close", 14.0, c(p.text_3)))))
        .child(text(body).font(BODY).color(c(p.text_2)).wrap());
    if let Some(warning) = &closing.warning {
        content = content.child(el().px(12.0).py(9.0).radius(10.0).fill(c(p.danger_soft)).child(text(label(s, warning)).font(LABEL).color(c(p.danger_text)).wrap()));
    }
    let mut buttons = row().gap(8.0).items_center().child(el().grow(1.0));
    buttons = buttons.child(button("close-prompt-discard", msg(s, &trial_shell::core::i18n::Msg::new("appDialogs.donTSave")), false, true, p).on_press(respond(Choice::Discard)));
    buttons = buttons.child(button("close-prompt-cancel", msg(s, &trial_shell::core::i18n::Msg::new("common.cancel")), false, false, p).on_press(respond(Choice::Cancel)));
    if closing.retry() {
        buttons = buttons.child(button("close-prompt-retry", msg(s, &trial_shell::core::i18n::Msg::new("common.retry")), false, false, p).on_press(respond(Choice::Retry)));
    }
    if closing.save_available {
        buttons = buttons.child(button("close-prompt-save", msg(s, &trial_shell::core::i18n::Msg::new("common.save")), true, false, p).on_press(respond(Choice::Save)));
    }
    Some(modal("close-prompt", 420.0, content.child(buttons), p, |s: &mut State| s.send(Command::Recovery(RecoveryEvent::Respond(Choice::Cancel)))))
}

/// The recovery chooser: which autosaved copy to restore or discard.
fn chooser(s: &State, p: &Palette) -> Option<El> {
    let (_, chooser) = s.session.core().recovery_chooser()?;
    let mut list = col().gap(4.0);
    for (index, row_model) in chooser.rows.iter().enumerate() {
        let selected = chooser.selected == Some(index);
        let slot = row_model.slot.clone();
        let name = label(s, &row_model.name);
        list = list.child(
            row().key(format!("recovery-row-{index}")).h(44.0).px(12.0).gap(10.0).items_center().radius(10.0)
                .fill(if selected { c(p.surface_selected) } else { Color::TRANSPARENT })
                .hover(if selected { c(p.surface_selected_hover) } else { c(p.surface_hover) })
                .on_press(move |s: &mut State| s.send(Command::Recovery(RecoveryEvent::Pick(slot.clone()))))
                .child(ic("clock", 15.0, c(p.text_2)))
                .child(text(row_model.text(&name)).font(LABEL).color(c(p.text_1)).grow(1.0).truncate())
                .child(text(row_model.time.clone()).font(BODY).color(c(p.text_3))),
        );
    }
    let mut content = col().gap(14.0).child(text(msg(s, &trial_shell::core::i18n::Msg::new("appDialogs.restoreUnsavedWork"))).font(HEAD).color(c(p.text_1))).child(list);
    if let Some(error) = &chooser.error {
        content = content.child(text(label(s, error)).font(LABEL).color(c(p.danger_text)).wrap());
    }
    let mut buttons = row().gap(8.0).items_center().child(el().grow(1.0));
    if chooser.discard_available {
        buttons = buttons.child(button("recovery-discard", msg(s, &trial_shell::core::i18n::Msg::new("appDialogs.discard")), false, true, p).on_press(|s: &mut State| s.send(Command::Recovery(RecoveryEvent::DiscardChosen))));
    }
    buttons = buttons.child(button("recovery-cancel", msg(s, &trial_shell::core::i18n::Msg::new("common.cancel")), false, false, p).on_press(|s: &mut State| s.send(Command::Recovery(RecoveryEvent::CancelChooser))));
    buttons = buttons.child(button("recovery-restore", msg(s, &trial_shell::core::i18n::Msg::new("appDialogs.restore")), true, false, p).on_press(|s: &mut State| s.send(Command::Recovery(RecoveryEvent::RestoreChosen))));
    Some(modal("recovery-chooser", 480.0, content.child(buttons), p, |s: &mut State| s.send(Command::Recovery(RecoveryEvent::CancelChooser))))
}

/// The window is closing: every project is answered for first. True when it may close now.
pub fn close_requested(s: &mut State) -> bool {
    if s.session.host().quit() {
        return true;
    }
    s.session.host_mut().request_quit();
    s.session.host().quit()
}

/// Files dropped on the window open as projects, in order.
pub fn dropped(s: &mut State, files: &[PathBuf]) {
    for file in files {
        s.session.host_mut().open(file.clone());
    }
}

/// Writes a small file of the shell's (the window's size) staged and renamed, so a failure leaves the old one whole.
pub fn write_small(file: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let stage = file.with_extension("tmp");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&stage, bytes)?;
    std::fs::rename(&stage, file)
}

/// An empty field that takes the keys as it shows.
pub fn focused_edit() -> rune::TextEdit {
    let mut edit = rune::TextEdit::default();
    edit.focused = true;
    edit
}

/// A project tab's menu (a right click on the tab, or its Menu key): rename, save, close, close the saved ones. The band
/// says it is open (`shell::Menu::Tab`); it opens in the one menu system under the tab.
fn tab_menu(s: &mut State, tx: &mut Tx) {
    use popup::{OpenMenu as _, PopupItem, PopupMenu};
    let wanted = match s.session.host().shell().menu() {
        Some(trial_shell::core::shell::Menu::Tab(id)) => Some(id),
        _ => None,
    };
    if wanted == s.shell.tab_menu {
        return;
    }
    s.shell.tab_menu = wanted;
    let Some(id) = wanted else { return };
    let Some(frame) = s.session.host().shell().layout().items.iter().find(|item| matches!(item.item, trial_shell::core::shell::band::Item::Tab(tab, _) if tab == id)).map(|item| item.frame) else { return };
    let t = |key: &'static str| msg(s, &trial_shell::core::i18n::Msg::new(key));
    let menu = PopupMenu::new()
        .item(PopupItem::new("rename", t("commands.rename")).icon("file"))
        .item(PopupItem::new("save", t("common.save")).icon("save"))
        .separator()
        .item(PopupItem::new("close", t("commands.closeProject")).icon("close"))
        .item(PopupItem::new("close-saved", t("commands.closeSavedProjects")).icon("close"));
    tx.open_menu(menu, (frame.x, frame.y + frame.height + 4.0), move |s: &mut State, picked, _tx| {
        s.shell.tab_menu = None;
        s.shell_event(ShellEvent::CloseMenu);
        let run = match picked {
            Some("rename") => CommandId::Rename,
            Some("save") => CommandId::Save,
            Some("close") => CommandId::CloseProject,
            Some("close-saved") => CommandId::CloseSavedProjects,
            _ => return,
        };
        s.send(Command::Activate(id));
        s.send(Command::Run(run));
    });
}

/// The Ctrl+Tab board: the open projects, most recent first, while Ctrl is held.
fn board(s: &State, p: &Palette) -> Option<El> {
    let cards = s.session.host().shell().board()?;
    let mut line = row().gap(10.0);
    for (index, card) in cards.iter().enumerate() {
        line = line.child(
            col().key(format!("board-card-{index}")).w(180.0).padding(12.0).gap(6.0).radius(14.0)
                .fill(if card.selected { c(p.surface_selected) } else { c(p.surface) })
                .border(1.0, if card.selected { c(p.accent_line) } else { c(p.line_1) })
                .on_press(move |s: &mut State| s.shell_event(ShellEvent::SwitcherPick(index)))
                .child(el().w_full().h(90.0).radius(8.0).fill(c(p.surface_sunken)).center().child(ic("frame", 22.0, c(p.text_3))))
                .child(text(card.name.clone()).font(LABEL).color(c(p.text_1)).truncate())
                .child(text(msg(s, &trial_shell::core::i18n::Msg::new(if card.edited { "app.edited" } else { "app.saved" }))).font(BODY).color(c(p.text_2))),
        );
    }
    Some(el().key("board").absolute(0.0, 0.0).w_full().h_full().fill(c(p.surface_backdrop)).center().child(row().padding(16.0).radius(20.0).fill(c(p.surface_raised)).border(1.0, c(p.line_1)).child(line)))
}

/// Rename project: the name in a field; Enter renames through the document host, Escape gives up.
fn rename(s: &State, p: &Palette) -> Option<El> {
    let (_, edit) = s.shell.home.renaming.as_ref()?;
    let field = row().h(40.0).px(12.0).items_center().radius(10.0).fill(c(p.surface)).border(1.0, c(p.accent_line))
        .child(rune::text_input(edit, BODY).single_line().on_edit(|s: &mut State| &mut s.shell.home.renaming.get_or_insert_with(|| (trial_shell::core::documents::DocumentId::preview(0), rune::TextEdit::default())).1).grow(1.0));
    let body = col().gap(14.0)
        .child(text(msg(s, &trial_shell::core::i18n::Msg::new("commands.rename"))).font(HEAD).color(c(p.text_1)))
        .child(field)
        .child(row().gap(8.0).child(el().grow(1.0))
            .child(button("rename-cancel", msg(s, &trial_shell::core::i18n::Msg::new("common.cancel")), false, false, p).on_press(|s: &mut State| s.shell.home.renaming = None))
            .child(button("rename-ok", msg(s, &trial_shell::core::i18n::Msg::new("common.rename")), true, false, p).on_press(|s: &mut State| {
                let _ = home::rename_key(s, &KeyEvent { key: Key::Enter, mods: Default::default() });
            })));
    Some(modal("rename", 400.0, body, p, |s: &mut State| s.shell.home.renaming = None))
}

/// Today's tooltip (`.ui-tooltip`): the ink pill, 12 px medium words, the shortcut after a dot in the softer ink, shown
/// after 0.5 s and at once for 0.3 s after another hid (`tooltipDelay`), fading in over 160 ms.
pub fn tooltip_look(p: &Palette) -> rune::HelpLook {
    rune::HelpLook::system(true)
        .fill(c(p.surface_inverse))
        .ink(c(p.text_inverse))
        .ring(0.0, Color::TRANSPARENT)
        .radius(10.0)
        .padding(10.0, 4.0)
        .font(rune::TextStyle::new(12.0, 500.0).lh(16.0))
        .max_width(Some(280.0))
        .gap(6.0)
        .delay(0.5)
        .skip_delay(0.3)
        .fade(0.16, 0.08, 1.0)
        .keycaps(Color::TRANSPARENT, c(p.text_inverse_2), rune::TextStyle::new(12.0, 500.0).lh(16.0), false)
}

/// The UI scale the person chose (Settings › Appearance › UI scale, 75 to 150%), as a factor.
pub fn ui_scale(s: &State) -> f32 {
    let percent = s.session.core().settings().value(trial_shell::core::settings::SettingId::UiScale).as_f64().unwrap_or(100.0);
    (percent as f32 / 100.0).clamp(0.75, 1.5)
}

/// The colours of the theme the person chose (Settings › Appearance › Theme).
pub fn palette(s: &State) -> &'static Palette {
    use trial_shell::look::Theme;
    match s.session.core().settings().value(trial_shell::core::settings::SettingId::Theme).as_str() {
        Some("light") => Theme::Light.palette(),
        _ => trial_shell::look::palette(),
    }
}
