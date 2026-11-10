//! The panel menu (a group header's right click or its ⋯ button): float, dock back, fold, move with the keyboard and
//! close the panel; the Window list of closed panels to reopen; the Layout menu (saved layouts, save, rename, delete,
//! export, import, reset, undo) and the workspace. Every item is one of the docking model's events.

use super::{store, title};
use crate::State;
use crate::ui::{BODY, LABEL, TITLE, c, msg};
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};
use crate::shell::popup::{OpenMenu as _, PopupItem, PopupMenu};
use trial_shell::core::dock::Event as DockEvent;
use trial_shell::core::i18n::Msg;
use trial_shell::core::layout::{GroupId, PanelId, Workspace};
use trial_shell::look::Palette;

/// A name being typed for a layout: a new one, or a new name for a saved one.
pub struct Naming {
    pub rename: Option<String>,
}

fn words(s: &State, key: &'static str) -> String {
    msg(s, &Msg::new(key))
}

/// Opens the panel menu of `group` at its ⋯ button (`anchor`) or where the pointer was pressed.
pub fn panel_menu(s: &mut State, tx: &mut Tx, group: GroupId, anchor: Option<String>, at: (f32, f32)) {
    let dock = s.session.core().dock();
    let Some(g) = dock.layout().groups().into_iter().find(|g| g.id == group).cloned() else { return };
    let Some(panel) = g.tabs.get(g.active).cloned() else { return };
    let floating = dock.host_of(group).map(|(id, _)| id);
    let folded = dock.solution().strips.contains_key(&group) || g.collapsed;
    let stage = g.tabs.iter().any(|p| p.kind == "stage");
    let name = title(s, &panel.kind);
    let mut menu = PopupMenu::new();
    match floating {
        Some(_) => menu = menu.item(PopupItem::new("dock-back", words(s, "dock.dockBack"))),
        None => menu = menu.item(PopupItem::new("float", words(s, "dockTabs.float"))),
    }
    if folded {
        menu = menu.item(PopupItem::new("expand", words(s, "dock.expand")));
    } else {
        menu = menu.item(PopupItem::new("fold", words(s, "dockTabs.foldToStrip")).enabled(!stage && floating.is_none()));
    }
    menu = menu
        .item(PopupItem::new("keyboard", words(s, "dock.moveWithKeyboard")).key_equivalent("ctrl+alt+m".parse().expect("a chord")))
        .item(PopupItem::new("close", msg(s, &Msg::new("dock.closePanel").with("title", name))))
        .separator()
        .submenu(words(s, "dock.window"), window_menu(s))
        .submenu(words(s, "layoutPopover.layout"), layout_menu(s))
        .submenu(words(s, "dock.workspace"), workspace_menu(s));
    #[cfg(feature = "devtools")]
    {
        menu = menu.submenu(words(s, "dev.mark"), crate::devtools::menu(s));
    }
    let on_pick = move |s: &mut State, picked: Option<&str>, tx: &mut Tx| {
        let Some(id) = picked else { return };
        match id {
            "float" => s.dock(DockEvent::Float(panel.clone())),
            "dock-back" => {
                if let Some(float) = floating {
                    s.dock(DockEvent::DockBack(float));
                }
            }
            "fold" => s.dock(DockEvent::Collapse { group, on: true }),
            "expand" => s.dock(DockEvent::Collapse { group, on: false }),
            "keyboard" => s.dock(DockEvent::MoveByKeyboard(panel.clone())),
            "close" => s.dock(DockEvent::Close(panel.clone())),
            other => picked_shared(s, tx, other),
        }
    };
    match anchor {
        Some(key) => tx.open_menu(menu, key.as_str(), on_pick),
        None => tx.open_menu(menu, at, on_pick),
    }
}

/// What the Window, Layout, Workspace and Developer submenus answer, wherever they are opened from.
pub fn picked_shared(s: &mut State, tx: &mut Tx, id: &str) {
    if let Some(kind) = id.strip_prefix("reopen:") {
        let panel = s.session.core().dock().closed().iter().find(|p| p.kind == kind).cloned().unwrap_or_else(|| PanelId::new(kind));
        s.dock(DockEvent::Reopen(panel));
    } else if let Some(named) = id.strip_prefix("apply:") {
        s.dock(DockEvent::ApplyLayout(named.to_string()));
    } else if let Some(named) = id.strip_prefix("rename:") {
        let name = s.session.core().dock().named().into_iter().find(|n| n.id == named).map(|n| n.name).unwrap_or_default();
        start_naming(s, tx, Some(named.to_string()), name);
    } else if let Some(named) = id.strip_prefix("delete:") {
        s.dock(DockEvent::DeleteLayout(named.to_string()));
    } else if let Some(named) = id.strip_prefix("export:") {
        store::export(s, tx, named.to_string());
    } else if let Some(workspace) = id.strip_prefix("workspace:") {
        let workspace = match workspace {
            "draw" => Workspace::Draw,
            "build" => Workspace::Rig,
            _ => Workspace::Animate,
        };
        s.dock(DockEvent::Workspace(workspace));
    } else {
        match id {
            "save-layout" => start_naming(s, tx, None, String::new()),
            "import-layout" => store::import(s, tx),
            "reset-layout" => s.dock(DockEvent::ResetLayout),
            "undo-layout" => s.dock(DockEvent::Undo),
            #[cfg(feature = "devtools")]
            other => crate::devtools::picked(s, other),
            #[cfg(not(feature = "devtools"))]
            _ => {}
        }
    }
}

/// The closed panels, each reopened where it was.
pub fn window_menu(s: &State) -> PopupMenu {
    let closed = s.session.core().dock().closed();
    if closed.is_empty() {
        return PopupMenu::new().item(PopupItem::new("none-closed", words(s, "dock.everyPanelIsOpen")).enabled(false));
    }
    PopupMenu::new().items(closed.iter().map(|panel| PopupItem::new(format!("reopen:{}", panel.kind), title(s, &panel.kind))))
}

/// The saved layouts and what can be done with them.
pub fn layout_menu(s: &State) -> PopupMenu {
    let dock = s.session.core().dock();
    let named = dock.named();
    let mut menu = PopupMenu::new();
    if named.is_empty() {
        menu = menu.item(PopupItem::new("none-saved", words(s, "dock.noSavedLayouts")).enabled(false));
    } else {
        menu = menu.items(named.iter().map(|n| PopupItem::new(format!("apply:{}", n.id), n.name.clone())));
    }
    menu = menu.separator().item(PopupItem::new("save-layout", words(s, "layoutPopover.saveAsPreset")));
    if !named.is_empty() {
        let each = |prefix: &str| PopupMenu::new().items(named.iter().map(|n| PopupItem::new(format!("{prefix}:{}", n.id), n.name.clone())));
        menu = menu
            .submenu(words(s, "layoutPopover.rename"), each("rename"))
            .submenu(words(s, "layoutPopover.delete"), each("delete"))
            .submenu(words(s, "dock.exportLayout"), each("export"));
    }
    menu.item(PopupItem::new("import-layout", words(s, "dock.importLayout")))
        .separator()
        .item(PopupItem::new("reset-layout", words(s, "layoutPopover.resetLayout")))
        .item(PopupItem::new("undo-layout", words(s, "dock.undoLayout")).enabled(dock.can_undo()).key_equivalent("ctrl+alt+z".parse().expect("a chord")))
}

fn workspace_menu(s: &State) -> PopupMenu {
    let current = s.session.core().dock().workspace();
    PopupMenu::new().items([("animate", Workspace::Animate, "dock.workspaceAnimate"), ("draw", Workspace::Draw, "dock.workspaceDraw"), ("build", Workspace::Rig, "dock.workspaceBuild")].map(|(id, workspace, key)| PopupItem::new(format!("workspace:{id}"), words(s, key)).checked(workspace == current)))
}

fn start_naming(s: &mut State, tx: &mut Tx, rename: Option<String>, name: String) {
    let mut edit = TextEdit::new(&name);
    edit.focused = true;
    s.dock_ui.name = edit;
    s.dock_ui.naming = Some(Naming { rename });
    tx.focus("layout-name", true);
}

fn finish_naming(s: &mut State) {
    let Some(naming) = s.dock_ui.naming.take() else { return };
    let name = s.dock_ui.name.text.trim().to_string();
    match naming.rename {
        Some(id) => s.dock(DockEvent::RenameLayout { id, name }),
        None => s.dock(DockEvent::SaveLayout(name)),
    }
}

/// Enter saves the name, Escape gives it up; the field keeps every other key.
pub fn naming_key(s: &mut State, event: &KeyEvent) -> bool {
    match event.key {
        Key::Enter => finish_naming(s),
        Key::Escape => s.dock_ui.naming = None,
        _ => return false,
    }
    true
}

/// The small card a layout's name is typed in, over the window.
pub fn naming(s: &State, p: &Palette) -> Option<El> {
    let naming = s.dock_ui.naming.as_ref()?;
    let heading = if naming.rename.is_some() { words(s, "layoutPopover.renamePreset") } else { words(s, "layoutPopover.saveLayoutAsPreset") };
    let button = |key: &str, words: String, primary: bool| {
        row().key(key.to_string()).h(32.0).px(14.0).items_center().radius(16.0)
            .fill(if primary { c(p.primary) } else { c(p.control_soft) })
            .hover(if primary { c(p.primary_hover) } else { c(p.control_soft_hover) })
            .child(text(words).font(LABEL).color(if primary { c(p.on_primary) } else { c(p.text_1) }))
    };
    let card = col()
        .key("layout-naming")
        .w(340.0)
        .padding(16.0)
        .gap(12.0)
        .radius(16.0)
        .fill(c(p.surface_raised))
        .border(1.0, c(p.line_1))
        .shadow(10.0, 32.0, Color::BLACK.alpha(0.5))
        .on_press(|_: &mut State| {})
        .child(text(heading).font(TITLE).color(c(p.text_1)))
        .child(
            el().h(34.0).px(10.0).radius(9.0).fill(c(p.surface_well)).items_center().child(
                text_input(&s.dock_ui.name, BODY)
                    .key("layout-name")
                    .single_line()
                    .w_full()
                    .placeholder(words(s, "dock.layoutName"), c(p.text_placeholder))
                    .color(c(p.text_1))
                    .on_edit(|s: &mut State| &mut s.dock_ui.name)
                    .on_submit(|s: &mut State, _tx: &mut Tx| finish_naming(s)),
            ),
        )
        .child(
            row().gap(8.0).justify_end()
                .child(button("layout-naming-cancel", words(s, "dock.cancel"), false).on_press(|s: &mut State| s.dock_ui.naming = None))
                .child(button("layout-naming-save", words(s, "dock.save"), true).on_press(finish_naming)),
        );
    Some(el().key("layout-naming-scrim").absolute(0.0, 0.0).w_full().h_full().center().fill(Color::BLACK.alpha(0.25)).on_press(|s: &mut State| s.dock_ui.naming = None).child(card))
}
