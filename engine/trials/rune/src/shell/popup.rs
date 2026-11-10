//! One menu system: every part's own menu (a timeline card's, a layer's, a dock panel's, the developer tools') opens in
//! the core's overlay host and is drawn by `menus::view` with every other menu, styled as today's. A part builds a
//! [`PopupMenu`] and calls `tx.open_menu(menu, anchor, on_pick)` from a handler, as it would Rune's native pop-up menu;
//! `on_pick` runs with the chosen item's id once a row is chosen, or `None` when the menu closes without one.
//!
//! The rows are the core's (`RowAction::Choice`, numbered across the menu and its submenus): keys, hover delay,
//! submenus, placement and focus return are the overlay host's. A menu anchored to an element opens beside that element
//! as last drawn (the compositor reads its rectangle), else at the pointer.

use crate::State;
use rune::{PointerPress, Tx};
use std::cell::RefCell;
use trial_shell::core::commands::Command;
use trial_shell::core::focus::FocusId;
use trial_shell::core::overlay::host::{Event as OverlayEvent, Purpose};
use trial_shell::core::overlay::menu::{Anchor, Entry, Item, RowAction};
use trial_shell::core::overlay::placement::Rect;

/// One choice of a [`PopupMenu`]: enabled and unchecked unless set.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupItem {
    id: String,
    title: String,
    enabled: bool,
    checked: bool,
    hint: Option<String>,
    icon: Option<String>,
    danger: bool,
}

impl PopupItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), enabled: true, checked: false, hint: None, icon: None, danger: false }
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// A check beside the title, as a picker shows its current value.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    /// The shortcut shown at the row's end (`ctrl+alt+m` shows as Ctrl+Alt+M). A hint: the menu registers nothing.
    pub fn key_equivalent(mut self, chord: rune::Shortcut) -> Self {
        let words: Vec<String> = chord.to_string().split('+').map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        }).collect();
        self.hint = Some(words.join("+"));
        self
    }
    /// One of the design's icons before the title.
    pub fn icon(mut self, glyph: impl Into<String>) -> Self {
        self.icon = Some(glyph.into());
        self
    }
    /// The row is destructive: its words are red, as today's Delete rows.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Item(PopupItem),
    Separator,
    Submenu(String, PopupMenu, bool),
}

/// The rows of a part's menu. Ids are unique across the menu and its submenus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopupMenu {
    parts: Vec<Part>,
}

impl PopupMenu {
    pub fn new() -> Self {
        Self::default()
    }
    /// A picker's menu: one row per `(id, title)`, `selected` checked.
    pub fn picker<I: Into<String>, T: Into<String>>(options: impl IntoIterator<Item = (I, T)>, selected: &str) -> Self {
        Self::new().items(options.into_iter().map(|(id, title)| {
            let id = id.into();
            let on = id == selected;
            PopupItem::new(id, title).checked(on)
        }))
    }
    pub fn item(mut self, item: PopupItem) -> Self {
        self.parts.push(Part::Item(item));
        self
    }
    pub fn items(mut self, items: impl IntoIterator<Item = PopupItem>) -> Self {
        self.parts.extend(items.into_iter().map(Part::Item));
        self
    }
    pub fn separator(mut self) -> Self {
        self.parts.push(Part::Separator);
        self
    }
    pub fn submenu(mut self, title: impl Into<String>, menu: PopupMenu) -> Self {
        self.parts.push(Part::Submenu(title.into(), menu, true));
        self
    }
    pub fn submenu_enabled(mut self, title: impl Into<String>, menu: PopupMenu, enabled: bool) -> Self {
        self.parts.push(Part::Submenu(title.into(), menu, enabled));
        self
    }
    /// A menu of the core's own rows (an application menu's): each command row's id is `run:<n>`, its command
    /// `commands[n]`; `run` answers a pick with the command to run.
    pub fn from_entries(entries: &[Entry], commands: &mut Vec<trial_shell::core::commands::CommandId>) -> Self {
        let mut menu = Self::new();
        for entry in entries {
            match entry {
                Entry::Separator => menu = menu.separator(),
                Entry::Label(_) => {}
                Entry::Item(item) if item.hidden => {}
                Entry::Item(item) => match (&item.submenu, &item.action) {
                    (Some(children), _) => menu = menu.submenu_enabled(item.label.clone(), Self::from_entries(children, commands), !item.disabled),
                    (None, RowAction::Command(id)) => {
                        let mut one = PopupItem::new(format!("run:{}", commands.len()), item.label.clone()).enabled(!item.disabled).checked(item.checked == Some(true));
                        commands.push(*id);
                        let hint = id.info().visible_bindings(trial_shell::core::shortcuts::Platform::Control, true, &[trial_shell::core::shortcuts::Scope::Global]).first().map(|key| trial_shell::core::shortcuts::format_binding(key, trial_shell::core::shortcuts::Platform::Control));
                        one.hint = hint;
                        one.icon = item.icon.clone();
                        one.danger = item.danger;
                        menu = menu.item(one);
                    }
                    (None, _) => {}
                },
            }
        }
        menu
    }

    /// The core's rows, each item numbered in `ids` (its choice number is its place there), with its hints.
    fn rows(&self, ids: &mut Vec<String>, hints: &mut Vec<(usize, String)>) -> Vec<Entry> {
        let mut out = Vec::new();
        for part in &self.parts {
            match part {
                Part::Separator => out.push(Entry::Separator),
                Part::Item(one) => {
                    let choice = ids.len();
                    ids.push(one.id.clone());
                    if let Some(hint) = &one.hint {
                        hints.push((choice, hint.clone()));
                    }
                    let mut row = Item::new(RowAction::Choice(choice), one.title.clone());
                    row.disabled = !one.enabled;
                    row.checked = one.checked.then_some(true);
                    row.icon = one.icon.clone();
                    row.danger = one.danger;
                    out.push(Entry::Item(row));
                }
                Part::Submenu(title, menu, enabled) => {
                    let children = menu.rows(ids, hints);
                    // A submenu's own row chooses nothing: its number is past every item's.
                    let mut row = Item::new(RowAction::Choice(usize::MAX - out.len()), title.clone());
                    row.disabled = !enabled;
                    row.submenu = Some(children);
                    out.push(Entry::Item(row));
                }
            }
        }
        out
    }
}

/// The command a pick of a [`PopupMenu::from_entries`] menu names.
pub fn run(commands: &[trial_shell::core::commands::CommandId], picked: Option<&str>) -> Option<trial_shell::core::commands::CommandId> {
    picked?.strip_prefix("run:")?.parse::<usize>().ok().and_then(|n| commands.get(n).copied())
}

/// Where a menu opens: below an element (by key), or at a point in window points.
#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Key(String),
    Point(f32, f32),
}

impl From<&str> for At {
    fn from(key: &str) -> Self {
        Self::Key(key.into())
    }
}
impl From<String> for At {
    fn from(key: String) -> Self {
        Self::Key(key)
    }
}
impl From<&String> for At {
    fn from(key: &String) -> Self {
        Self::Key(key.clone())
    }
}
impl From<PointerPress> for At {
    fn from(press: PointerPress) -> Self {
        Self::Point(press.x, press.y)
    }
}
impl From<(f32, f32)> for At {
    fn from((x, y): (f32, f32)) -> Self {
        Self::Point(x, y)
    }
}

type Pick = Box<dyn FnOnce(&mut State, Option<&str>, &mut Tx)>;

struct Request {
    menu: PopupMenu,
    at: At,
    on_pick: Pick,
}

thread_local! {
    /// The menu a handler asked for this turn (the newest wins), taken by the shell's next turn.
    static ASKED: RefCell<Option<Request>> = const { RefCell::new(None) };
}

/// Opening a part's menu from any handler that has the transaction.
pub trait OpenMenu {
    fn open_menu(&mut self, menu: PopupMenu, at: impl Into<At>, on_pick: impl FnOnce(&mut State, Option<&str>, &mut Tx) + 'static);
}

impl OpenMenu for Tx {
    fn open_menu(&mut self, menu: PopupMenu, at: impl Into<At>, on_pick: impl FnOnce(&mut State, Option<&str>, &mut Tx) + 'static) {
        ASKED.with(|asked| *asked.borrow_mut() = Some(Request { menu, at: at.into(), on_pick: Box::new(on_pick) }));
        // The shell's turn opens it: the very next one.
        self.wake_after(std::time::Duration::from_millis(1));
    }
}

struct Open {
    invoker: FocusId,
    ids: Vec<String>,
    on_pick: Pick,
}

/// What this part keeps: a menu waiting for its anchor's rectangle, and the menu open now.
#[derive(Default)]
pub struct Local {
    waiting: Option<(Request, u8)>,
    /// The waiting menu's anchor as the compositor last drew it (`None`: not drawn).
    rect: Option<(String, Option<[f32; 4]>)>,
    open: Option<Open>,
    serial: u64,
}

/// The element whose rectangle the compositor should read for the waiting menu.
pub fn wanted(s: &State) -> Option<String> {
    match &s.shell.popup.waiting {
        Some((Request { at: At::Key(key), .. }, _)) => Some(key.clone()),
        _ => None,
    }
}

/// The compositor read the waiting menu's anchor.
pub fn drawn(s: &mut State, key: String, rect: Option<[f32; 4]>) {
    s.shell.popup.rect = Some((key, rect));
}

/// The shell's turn: opens what was asked, hands chosen rows to their parts, and answers a menu closed without a choice.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut touched = false;
    if let Some(request) = ASKED.with(|asked| asked.borrow_mut().take()) {
        dismiss(s, tx);
        s.shell.popup.rect = None;
        s.shell.popup.waiting = Some((request, 0));
        touched = true;
    }
    if let Some((request, turns)) = s.shell.popup.waiting.take() {
        let anchor = match &request.at {
            // Window points: the interface's own are those divided by the UI scale.
            At::Point(x, y) => {
                let k = f64::from(crate::shell::ui_scale(s));
                Some(Anchor::Point { x: f64::from(*x) / k, y: f64::from(*y) / k })
            }
            At::Key(key) => match s.shell.popup.rect.take() {
                Some((drawn, Some([x, y, w, h]))) if &drawn == key => {
                    let k = crate::shell::ui_scale(s);
                    Some(Anchor::Root(Rect { x: f64::from(x / k), y: f64::from(y / k), width: f64::from(w / k), height: f64::from(h / k) }))
                }
                // Not drawn (scrolled away, or a key pressed it from elsewhere): at the pointer.
                Some((drawn, None)) if &drawn == key => Some(pointer(s)),
                _ if turns > 3 => Some(pointer(s)),
                _ => None,
            },
        };
        match anchor {
            Some(anchor) => open(s, request, anchor),
            None => {
                s.shell.popup.waiting = Some((request, turns + 1));
                tx.wake_after(std::time::Duration::from_millis(1));
            }
        }
        touched = true;
    }
    for (invoker, index) in s.session.host_mut().take_choices() {
        if s.shell.popup.open.as_ref().is_some_and(|open| open.invoker == invoker) {
            let open = s.shell.popup.open.take().expect("checked");
            if let Some(id) = open.ids.get(index) {
                (open.on_pick)(s, Some(id.as_str()), tx);
            }
            touched = true;
        }
    }
    // Closed without a choice (Escape, a press outside, another menu).
    let gone = s.shell.popup.open.as_ref().is_some_and(|open| !s.session.core().overlays().menus().iter().any(|menu| menu.purpose() == Purpose::Pick { invoker: open.invoker }));
    if gone {
        dismiss(s, tx);
        touched = true;
    }
    touched
}

fn pointer(s: &State) -> Anchor {
    let [x, y] = s.shell.pointer;
    Anchor::Point { x: f64::from(x), y: f64::from(y) }
}

fn dismiss(s: &mut State, tx: &mut Tx) {
    if let Some(open) = s.shell.popup.open.take() {
        (open.on_pick)(s, None, tx);
    }
}

fn open(s: &mut State, request: Request, anchor: Anchor) {
    let (mut ids, mut hints) = (Vec::new(), Vec::new());
    let entries = request.menu.rows(&mut ids, &mut hints);
    s.shell.popup.serial += 1;
    let invoker = FocusId((1 << 42) + s.shell.popup.serial);
    let now = s.session.now();
    s.send(Command::Overlay { event: OverlayEvent::OpenPick { entries, anchor, invoker, keyboard: false, hints }, now });
    s.shell.popup.open = Some(Open { invoker, ids, on_pick: request.on_pick });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_number_every_item_across_submenus() {
        let menu = PopupMenu::new()
            .item(PopupItem::new("a", "A").key_equivalent("ctrl+alt+m".parse().expect("a chord")))
            .separator()
            .submenu("More", PopupMenu::new().item(PopupItem::new("b", "B").checked(true)).item(PopupItem::new("c", "C").enabled(false)))
            .item(PopupItem::new("d", "D"));
        let (mut ids, mut hints) = (Vec::new(), Vec::new());
        let rows = menu.rows(&mut ids, &mut hints);
        assert_eq!(ids, ["a", "b", "c", "d"]);
        assert_eq!(hints, [(0, "Ctrl+Alt+M".to_string())]);
        assert_eq!(rows.len(), 4);
        let Entry::Item(more) = &rows[2] else { panic!("the submenu row") };
        let children = more.submenu.as_ref().expect("children");
        let Entry::Item(b) = &children[0] else { panic!() };
        assert_eq!((b.action.clone(), b.checked), (RowAction::Choice(1), Some(true)));
        let Entry::Item(c) = &children[1] else { panic!() };
        assert!(c.disabled);
    }
}
