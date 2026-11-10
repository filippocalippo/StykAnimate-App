//! The docked window, drawn from the core's docking model (`styk_core::dock`).
//!
//! The model owns where every panel is: it solves the groups', headers', strips', floats' and dividers' rectangles for
//! the window, the drop zones and their preview, and the layout's own history. These files only place elements on its
//! rectangles and report what the person did (a tab pressed or dragged, a header dragged, a float's frame dragged, a
//! divider moved, a strip icon pressed, a menu item picked). Nothing here decides a layout.
//!
//! - `group.rs`: a group (its header with tabs, its body), a strip, a divider;
//! - `float.rs`: a float's frame and its grips;
//! - `menu.rs`: the panel menu (float, dock back, collapse, close), the Window list and the Layout menu;
//! - `store.rs`: loading and writing the arrangements, only when `STYK_USER_DATA_DIR` names a folder.

mod float;
mod group;
mod menu;
mod store;

use crate::State;
use crate::ui::{LABEL, SMALL, c, ic, msg};
use rune::{Color, El, Key, KeyEvent, Tx, el, row, text};
use trial_shell::core::dock::{Dock, Event as DockEvent};
use trial_shell::core::i18n::Msg;
use trial_shell::core::layout::{PanelId, Zone};
use trial_shell::look::{self, Palette};

pub use group::HEADER;
#[allow(unused_imports)]
pub use menu::{layout_menu, window_menu};

/// A panel's name in its tab, its strip's tooltip and the menus.
pub fn title(s: &State, kind: &str) -> String {
    match Dock::title_key(kind) {
        Some(key) => msg(s, &Msg::new(key)),
        None => kind.to_string(),
    }
}

/// A panel's glyph in strips and menus.
pub fn icon_of(kind: &str) -> &'static str {
    match kind {
        "properties" => "inspector",
        "vfx" => "fx",
        "library" => "library",
        "structure" => "structure",
        "timeline" => "timeline",
        "stage" => "scene",
        "layers" => "layers",
        "tools" => "cursor",
        "dev.profiler" => "activity",
        "dev.logs" => "list",
        "dev.parameters" => "sliders",
        _ => "panel-right",
    }
}

pub fn view(s: &State, p: &Palette) -> Vec<El> {
    let dock = s.session.core().dock();
    let solution = dock.solution();
    let mut out = Vec::new();
    // The groups docked in the window, then the strips of folded ones.
    for group in dock.layout().groups() {
        if dock.host_of(group.id).is_some() {
            continue;
        }
        if let Some(rect) = solution.groups.get(&group.id) {
            out.push(group::view(s, group, *rect, (rect.x, rect.y), None, false, p));
        }
    }
    for group in dock.layout().groups() {
        if let (Some(rect), None) = (solution.strips.get(&group.id), dock.host_of(group.id)) {
            out.push(group::strip(s, group, *rect, p));
        }
    }
    for divider in dock.dividers() {
        if dock.host_of(divider.split).is_none() {
            out.push(group::divider(s, divider, (0.0, 0.0), p));
        }
    }
    // Floats over the docked window, the front one last.
    for (float, frame) in dock.floats() {
        out.push(float::view(s, float, frame, p));
    }
    // An open flyout or sheet over everything docked: a press outside it closes it.
    if let (Some(open), Some(rect)) = (dock.open(), dock.open_rect())
        && let Some(group) = dock.layout().groups().into_iter().find(|g| g.id == open)
    {
        out.push(el().key("flyout-outside").absolute(0.0, 0.0).w_full().h_full().on_press(|s: &mut State| s.dock(DockEvent::Escape)));
        out.push(group::view(s, group, rect, (rect.x, rect.y), None, true, p).shadow(8.0, 28.0, Color::BLACK.alpha(0.45)));
    }
    // A panel on its way to another place: exactly where it would land, named, and its name at the pointer.
    if let Some(drag) = dock.drag() {
        let words = drag.label.as_ref().map(|label| msg(s, label));
        if let Some(preview) = drag.preview {
            let mut zone = el()
                .key("drop-preview")
                .absolute(preview.x as f32, preview.y as f32)
                .size(preview.w as f32, preview.h as f32)
                .radius(look::RADIUS)
                .fill(c(p.accent_soft).alpha(0.72))
                .border(1.5, c(p.accent_line))
                .instant_changes()
                .center();
            if let Some(words) = &words {
                let glyph = match drag.zone {
                    Some(Zone::Float { .. }) => "undock",
                    Some(Zone::Tab { .. }) => "panel-right",
                    _ => "dock",
                };
                zone = zone.child(
                    row().key("drop-label").h(32.0).px(12.0).gap(6.0).items_center().radius(16.0).fill(c(p.surface_raised)).shadow(2.0, 8.0, Color::BLACK.alpha(0.3))
                        .child(ic(glyph, 14.0, c(p.accent_text)))
                        .child(text(words.clone()).font(LABEL).color(c(p.accent_text))),
                );
            }
            out.push(zone);
        }
        let name = title(s, &drag.source.kind);
        out.push(
            el().key("drag-ghost")
                .absolute(drag.pointer.0 as f32 + 14.0, drag.pointer.1 as f32 + 14.0)
                .h(28.0)
                .px(10.0)
                .radius(14.0)
                .center()
                .fill(c(p.surface_raised))
                .instant_changes()
                .shadow(4.0, 14.0, Color::BLACK.alpha(0.4))
                .child(text(name).font(SMALL).color(c(p.text_1))),
        );
    }
    // The name a layout is saved or renamed under.
    if let Some(naming) = menu::naming(s, p) {
        out.push(naming);
    }
    out
}

/// What this part keeps for itself between frames: the panel whose tab or body has the keyboard, the name being
/// typed for a layout, the layout store's worker.
#[derive(Default)]
pub struct Local {
    pub focused: Option<PanelId>,
    pub naming: Option<menu::Naming>,
    /// The name being typed for a layout.
    pub name: rune::TextEdit,
    store: store::Store,
    /// Where F6 last landed in the core's list of regions.
    region: Option<usize>,
    /// Shift as the dock was last told it during a drag.
    shift: bool,
}

/// This part's turn in the frame loop. True when the view must run again.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    measure_tabs(s);
    store::poll(s, tx)
}

/// The width of a tab: its name in the tab's type, its padding, and room for its x when the group has several.
pub fn tab_width(s: &State, kind: &str, several: bool) -> f64 {
    let (w, _) = rune::text::measure(&title(s, kind), &[], LABEL, None);
    f64::from(w) + 24.0 + if several { 10.0 } else { 0.0 }
}

/// Tells the model how wide each group's tabs are, when that changed (a panel moved, the language changed).
fn measure_tabs(s: &mut State) {
    let dock = s.session.core().dock();
    let mut changed = Vec::new();
    for group in dock.layout().groups() {
        let several = group.tabs.len() > 1;
        let widths: Vec<f64> = group.tabs.iter().map(|panel| tab_width(s, &panel.kind, several)).collect();
        if dock.tab_widths(group.id) != Some(&widths) {
            changed.push((group.id, widths));
        }
    }
    for (group, widths) in changed {
        s.dock(DockEvent::TabWidths { group, widths });
    }
}

/// Tells the dock whether Shift is held while a panel is dragged (a drop with Shift floats it).
pub fn shift(s: &mut State, tx: &Tx) {
    let held = tx.mods().shift;
    if held != s.dock_ui.shift {
        s.dock_ui.shift = held;
        s.dock(DockEvent::Shift(held));
    }
}

/// A key nobody above took. True when this part used it.
pub fn key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.dock_ui.naming.is_some() {
        return menu::naming_key(s, event);
    }
    let dock = s.session.core().dock();
    let mods = event.mods;
    // The keyboard move: arrows step through the places the model accepts, Enter moves, Escape cancels, nothing else.
    if dock.moving() {
        match &event.key {
            Key::Left | Key::Up => s.dock(DockEvent::MoveStep(-1)),
            Key::Right | Key::Down | Key::Tab => s.dock(DockEvent::MoveStep(1)),
            Key::Enter => s.dock(DockEvent::MoveCommit),
            Key::Escape => s.dock(DockEvent::Escape),
            _ => {}
        }
        return true;
    }
    if matches!(event.key, Key::Escape) && dock.wants_escape() {
        s.dock(DockEvent::Escape);
        return true;
    }
    match &event.key {
        // Ctrl+Alt+M: the panel with the keyboard moves by keyboard.
        Key::Command('m') if mods.alt => {
            let panel = s.dock_ui.focused.clone().or_else(|| first_panel(s));
            match panel {
                Some(panel) => s.dock(DockEvent::MoveByKeyboard(panel)),
                None => s.notice = Some((msg(s, &Msg::new("dockKeyboard.focusAPanelToMoveIt")), std::time::Instant::now())),
            }
            true
        }
        // Ctrl+Alt+Z: the layout's own undo.
        Key::Command('z') if mods.alt => {
            s.dock(DockEvent::Undo);
            true
        }
        // F6 and Ctrl+F6: the next or previous region, in the order the model lists them.
        Key::Function(6) => {
            region(s, tx, !mods.cmd && !mods.shift);
            true
        }
        _ => false,
    }
}

fn first_panel(s: &State) -> Option<PanelId> {
    let dock = s.session.core().dock();
    dock.layout().groups().into_iter().find(|g| g.tabs.iter().all(|p| p.kind != "stage")).and_then(|g| g.tabs.get(g.active).cloned())
}

/// Moves the keyboard to the next region the model lists (`Dock::regions`), landing on the target it names.
fn region(s: &mut State, tx: &mut Tx, forward: bool) {
    use trial_shell::core::dock::ids;
    let regions = s.session.core().dock().regions();
    if regions.is_empty() {
        return;
    }
    let n = regions.len();
    let next = match (s.dock_ui.region, forward) {
        (Some(at), true) => (at + 1) % n,
        (Some(at), false) => (at + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    s.dock_ui.region = Some(next);
    let Some(target) = regions[next].target else {
        tx.focus("band", true);
        return;
    };
    let dock = s.session.core().dock();
    s.dock_ui.focused = dock.panel_of(target);
    let key = if let Some((group, index)) = ids::group_of(target) {
        format!("tab-{group}-{index}")
    } else if let Some((group, index)) = ids::strip_of(target) {
        format!("strip-{group}-{index}")
    } else if let Some(group) = ids::stage_header_of(target) {
        format!("header-{group}")
    } else if let Some(group) = ids::body_of(target) {
        format!("body-{group}")
    } else {
        return;
    };
    tx.focus(key, true);
}
