//! The palettes every picker shares (a port of `src/color-palette.mjs`).
//!
//! Three sources, as today:
//! - **Project** colours belong to the document (`_styk.palette.colors`); they change only through session commands
//!   (`addPaletteColor`, `addPaletteColors`, `removePaletteColor`, `movePaletteColor`), so they undo and save with
//!   the project. The picker reads them from the document on every refresh; this module never stores them.
//! - **Recent** colours belong to the application: the last [`RECENT_LIMIT`] colours painted or chosen.
//! - **Personal** palettes belong to the person: named palettes kept on this computer and offered in every project.
//!
//! [`Store`] holds the recent colours, the personal palettes, the chosen view and the chosen palette, in today's
//! `stykanimate.colors.v1` shape ([`Store::from_value`], [`Store::to_value`]); every rule that reads the project's
//! colours takes them as an argument. Each change bumps [`Store::version`], which the picker's model key holds
//! (today's `subscribePalette`).
//!
//! **Loading.** The stored palettes arrive from a worker ([`super::persistence`]). Until they do, the store records each
//! change it accepts ([`Store::begin_load`]); [`Store::adopt`] takes the loaded palettes and replays those changes onto
//! them, so a late load never overwrites what the person did before it.

use std::sync::Arc;

use styk_doc::{Obj, Value};

use crate::i18n::Msg;

pub const PROJECT_PALETTE_LIMIT: usize = 64;
pub const PERSONAL_PALETTE_LIMIT: usize = 64;
pub const PERSONAL_PALETTES_LIMIT: usize = 32;
pub const RECENT_LIMIT: usize = 12;
pub const NAME_LIMIT: usize = 60;
/// Today's local-storage key for the store.
pub const STORE_KEY: &str = "stykanimate.colors.v1";
/// Draw kept its recent colours with its brushes before palettes were shared (migrated once).
pub const LEGACY_BRUSH_KEY: &str = "stykanimate.drawing-brushes.v1";
/// The swatch grid's columns (arrow keys move by a row of this many).
pub const COLUMNS: usize = 10;

/// The palette a picker and Draw's rail show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Project,
    Recent,
    Mine,
}

impl View {
    pub fn name(self) -> &'static str {
        match self {
            View::Project => "project",
            View::Recent => "recent",
            View::Mine => "mine",
        }
    }

    pub fn from_name(name: &str) -> Option<View> {
        [View::Project, View::Recent, View::Mine].into_iter().find(|view| view.name() == name)
    }
}

/// Where `+` saves the current colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Project,
    Mine,
}

/// A named personal palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Personal {
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub colors: Vec<Arc<str>>,
}

/// What a palette surface shows (`paletteFor`).
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub view: View,
    /// The personal palette's name in the Mine view (Project and Recent are the views' own labels).
    pub name: Option<Arc<str>>,
    pub colors: Vec<Arc<str>>,
    pub target: Option<Target>,
    /// The colours already where `+` saves.
    pub saved: Vec<Arc<str>>,
    pub limit: usize,
}

/// What the store refused, as the person reads it (today's `errors.colorPalette.*`).
pub type Refusal = Msg;

/// `paletteHex`: lower-case `#rrggbb`, or nothing for anything else.
pub fn palette_hex(value: &str) -> Option<Arc<str>> {
    let lower = value.to_ascii_lowercase();
    let valid = lower.len() == 7 && lower.starts_with('#') && lower[1..].chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
    valid.then(|| Arc::from(lower))
}

/// `cleanList`: valid colours, first occurrence kept, at most `limit`.
pub fn clean_list<'a>(values: impl IntoIterator<Item = &'a Value>, limit: usize) -> Vec<Arc<str>> {
    let mut out: Vec<Arc<str>> = Vec::new();
    for value in values {
        if let Some(hex) = value.as_str().and_then(palette_hex)
            && !out.contains(&hex)
        {
            out.push(hex);
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

/// `cleanName`: runs of white space as one space, trimmed, at most [`NAME_LIMIT`] UTF-16 units.
pub fn clean_name(name: &str) -> String {
    let collapsed = name.split(char::is_whitespace).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    slice_utf16(&collapsed, NAME_LIMIT)
}

/// `String.prototype.slice(0, n)` in UTF-16 units; a surrogate pair cut in half is dropped whole.
fn slice_utf16(text: &str, units: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        used += c.len_utf16();
        if used > units {
            break;
        }
        out.push(c);
    }
    out
}

/// The project's colours in their saved order, tolerant of damaged files (`projectColors`).
pub fn project_colors(palette: Option<&Value>) -> Vec<Arc<str>> {
    let colors = palette.and_then(Value::as_obj).and_then(|palette| palette.get("colors")).and_then(Value::as_arr).unwrap_or(&[]);
    clean_list(colors, PROJECT_PALETTE_LIMIT)
}

/// The most changes kept while the stored palettes load; past it the loaded palettes win (see [`Store::adopt`]).
pub const JOURNAL_LIMIT: usize = 1024;

/// A change the store accepted before the stored palettes loaded, replayed onto them by [`Store::adopt`].
#[derive(Clone, Debug, PartialEq)]
enum Op {
    Remember(Arc<str>),
    SetRecent(Vec<Value>),
    Create { id: Arc<str>, name: String, colors: Vec<Arc<str>> },
    Rename { id: Arc<str>, name: String },
    Delete(Arc<str>),
    Add { id: Arc<str>, color: Arc<str> },
    Remove { id: Arc<str>, color: Arc<str> },
    Move { id: Arc<str>, color: Arc<str>, index: f64 },
    View(View),
    Select(Arc<str>),
}

/// The changes accepted while the stored palettes load.
#[derive(Clone, Debug, Default, PartialEq)]
enum Journal {
    /// Nothing loads (a store without persistence), or the load landed.
    #[default]
    Off,
    Recording(Vec<Op>),
    /// More than [`JOURNAL_LIMIT`] changes: the loaded palettes win.
    Overflowed,
}

/// The recent colours, the personal palettes, the view and the chosen palette.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    recent: Vec<Arc<str>>,
    view: Option<View>,
    mine: Option<Arc<str>>,
    palettes: Vec<Personal>,
    version: u64,
    journal: Journal,
}

impl Store {
    /// The store from today's saved shape (`load`): anything damaged is dropped; `legacy` is Draw's old brush store,
    /// read only when `saved` has no recent list.
    pub fn from_value(saved: &Value, legacy: Option<&Value>) -> Store {
        let saved = saved.as_obj();
        let field = |key: &str| saved.and_then(|saved| saved.get(key));
        let recent = match field("recent").and_then(Value::as_arr) {
            Some(list) => clean_list(list, RECENT_LIMIT),
            None => {
                let old = legacy.and_then(Value::as_obj).and_then(|legacy| legacy.get("recent")).and_then(Value::as_arr).unwrap_or(&[]);
                clean_list(old, RECENT_LIMIT)
            }
        };
        let mut palettes: Vec<Personal> = Vec::new();
        for entry in field("palettes").and_then(Value::as_arr).unwrap_or(&[]) {
            let entry = entry.as_obj();
            let id = entry.and_then(|entry| entry.get("id")).and_then(Value::as_str).map(|id| slice_utf16(id, 40)).unwrap_or_default();
            let name = entry.and_then(|entry| entry.get("name")).and_then(Value::as_str).map(clean_name).unwrap_or_default();
            if !id.is_empty() && !name.is_empty() && !palettes.iter().any(|palette| *palette.id == *id) {
                let colors = entry.and_then(|entry| entry.get("colors")).and_then(Value::as_arr).unwrap_or(&[]);
                palettes.push(Personal { id: id.into(), name: name.into(), colors: clean_list(colors, PERSONAL_PALETTE_LIMIT) });
            }
            if palettes.len() >= PERSONAL_PALETTES_LIMIT {
                break;
            }
        }
        let chosen = field("mine").and_then(Value::as_str);
        let mine = match chosen.filter(|id| palettes.iter().any(|palette| &*palette.id == *id)) {
            Some(id) => Some(Arc::from(id)),
            None => palettes.first().map(|palette| palette.id.clone()),
        };
        let view = field("view").and_then(Value::as_str).and_then(View::from_name);
        Store { recent, view, mine, palettes, version: 0, journal: Journal::Off }
    }

    /// The stored palettes are loading: from now on every accepted change is kept for [`Store::adopt`].
    pub fn begin_load(&mut self) {
        self.journal = Journal::Recording(Vec::new());
    }

    /// Whether the store waits for its stored palettes ([`Store::begin_load`] without [`Store::adopt`] yet).
    pub fn loading(&self) -> bool {
        self.journal != Journal::Off
    }

    /// Takes the loaded palettes and replays onto them, in order, every change accepted since [`Store::begin_load`].
    /// A change the loaded palettes refuse (a colour for a palette they lack, a full list) is skipped, as the same
    /// call on them would refuse it. A palette created before the load whose id the loaded ones already use gets a
    /// fresh id, and the changes that named it follow it. True when the replay changed the loaded palettes (they need
    /// a write). Past [`JOURNAL_LIMIT`] changes nothing is replayed: the loaded palettes win.
    pub fn adopt(&mut self, loaded: Store) -> bool {
        let journal = std::mem::take(&mut self.journal);
        let version = self.version.wrapping_add(1);
        *self = Store { journal: Journal::Off, version, ..loaded };
        let Journal::Recording(ops) = journal else { return false };
        let mut renamed: Vec<(Arc<str>, Arc<str>)> = Vec::new();
        let named = |renamed: &[(Arc<str>, Arc<str>)], id: &Arc<str>| renamed.iter().find(|(old, _)| old == id).map_or_else(|| id.clone(), |(_, new)| new.clone());
        for op in ops {
            let replayed = match op {
                Op::Remember(color) => {
                    self.remember(&color);
                    Ok(())
                }
                Op::SetRecent(colors) => {
                    self.set_recent(&colors);
                    Ok(())
                }
                Op::Create { id, name, colors } => {
                    let mut fresh = id.clone();
                    let mut step = 2u32;
                    while self.palettes.iter().any(|palette| palette.id == fresh) {
                        fresh = format!("{id}-{step}").into();
                        step += 1;
                    }
                    if fresh != id {
                        renamed.push((id, fresh.clone()));
                    }
                    self.create(fresh, &name, &colors).map(|_| ())
                }
                Op::Rename { id, name } => self.rename(&named(&renamed, &id), &name).map(|_| ()),
                Op::Delete(id) => self.delete(&named(&renamed, &id)).map(|_| ()),
                Op::Add { id, color } => self.add_personal(&named(&renamed, &id), &color).map(|_| ()),
                Op::Remove { id, color } => self.remove_personal(&named(&renamed, &id), &color).map(|_| ()),
                Op::Move { id, color, index } => self.move_personal(&named(&renamed, &id), &color, index).map(|_| ()),
                Op::View(view) => self.set_view(view),
                Op::Select(id) => self.select(&named(&renamed, &id)),
            };
            // A refusal here is the loaded palettes' answer to that change: it is skipped.
            drop(replayed);
        }
        self.version != version
    }

    fn record(&mut self, op: Op) {
        if let Journal::Recording(ops) = &mut self.journal {
            if ops.len() < JOURNAL_LIMIT {
                ops.push(op);
            } else {
                self.journal = Journal::Overflowed;
            }
        }
    }

    /// Today's saved shape (`JSON.stringify(store)`: `recent`, `view`, `mine`, `palettes`, in that order).
    pub fn to_value(&self) -> Value {
        let strings = |list: &[Arc<str>]| Value::array(list.iter().map(|color| Value::str(color)).collect());
        let mut out = Obj::new();
        out.set("recent", strings(&self.recent));
        out.set("view", self.view.map_or(Value::Null, |view| Value::str(view.name())));
        out.set("mine", self.mine.as_ref().map_or(Value::Null, |id| Value::str(id)));
        let palettes = self.palettes.iter().map(|palette| {
            let mut entry = Obj::new();
            entry.set("id", Value::str(&palette.id));
            entry.set("name", Value::str(&palette.name));
            entry.set("colors", strings(&palette.colors));
            Value::object(entry)
        });
        out.set("palettes", Value::array(palettes.collect()));
        Value::object(out)
    }

    /// Bumped by every change (the picker's model key and the persistence's dirty mark).
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn recent(&self) -> &[Arc<str>] {
        &self.recent
    }

    pub fn palettes(&self) -> &[Personal] {
        &self.palettes
    }

    /// The personal palette the Mine view shows.
    pub fn current(&self) -> Option<&Personal> {
        let mine = self.mine.as_ref()?;
        self.palettes.iter().find(|palette| palette.id == *mine)
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    fn personal(&self, id: &str) -> Result<usize, Refusal> {
        self.palettes.iter().position(|palette| &*palette.id == id).ok_or_else(|| Msg::new("errors.colorPalette.thatPaletteNoLongerExists"))
    }

    /// `rememberColor`: moves a colour to the front of the recent colours.
    pub fn remember(&mut self, value: &str) {
        let Some(hex) = palette_hex(value) else { return };
        if self.recent.first() == Some(&hex) {
            return;
        }
        self.recent.retain(|color| *color != hex);
        self.recent.insert(0, hex.clone());
        self.recent.truncate(RECENT_LIMIT);
        self.changed();
        self.record(Op::Remember(hex));
    }

    /// `setRecentColors`: replaces the recent colours (Draw's library property).
    pub fn set_recent<'a>(&mut self, colors: impl IntoIterator<Item = &'a Value>) {
        let colors: Vec<Value> = colors.into_iter().cloned().collect();
        self.recent = clean_list(&colors, RECENT_LIMIT);
        self.changed();
        self.record(Op::SetRecent(colors));
    }

    /// `suggestPaletteName`: `base`, then `base 2`, `base 3`, ... the first no palette has (case-insensitive).
    pub fn suggest_name(&self, base: &str) -> String {
        let taken: Vec<String> = self.palettes.iter().map(|palette| palette.name.to_lowercase()).collect();
        (1u32..)
            .map(|n| if n == 1 { base.to_owned() } else { format!("{base} {n}") })
            .find(|name| !taken.contains(&name.to_lowercase()))
            .unwrap_or_else(|| base.to_owned())
    }

    /// `createPersonalPalette`: makes a palette with the id the caller made unique (see [`Store::fresh_id`]), shows it.
    pub fn create(&mut self, id: Arc<str>, name: &str, colors: &[Arc<str>]) -> Result<Arc<str>, Refusal> {
        let clean = clean_name(name);
        if clean.is_empty() {
            return Err(Msg::new("errors.colorPalette.nameThePalette"));
        }
        if self.palettes.len() >= PERSONAL_PALETTES_LIMIT {
            return Err(Msg::new("errors.colorPalette.youCanKeepUpToPalettesDeleteOne").with("PERSONAL_PALETTES_LIMIT", PERSONAL_PALETTES_LIMIT as f64));
        }
        let values: Vec<Value> = colors.iter().map(|color| Value::str(color)).collect();
        self.palettes.push(Personal { id: id.clone(), name: clean.into(), colors: clean_list(&values, PERSONAL_PALETTE_LIMIT) });
        self.view = Some(View::Mine);
        self.mine = Some(id.clone());
        self.changed();
        self.record(Op::Create { id: id.clone(), name: name.to_owned(), colors: colors.to_vec() });
        Ok(id)
    }

    /// An id no palette has: today's `palette-<time base 36>-<5 random base-36 digits>`, with the random part drawn
    /// by the caller (`salt`) and stepped until it is unique in this store.
    pub fn fresh_id(&self, now_ms: u64, salt: u64) -> Arc<str> {
        let mut salt = salt;
        loop {
            let id = format!("palette-{}-{}", base36(now_ms), base36_digits(salt, 5));
            if !self.palettes.iter().any(|palette| *palette.id == *id) {
                return id.into();
            }
            salt = salt.wrapping_add(1);
        }
    }

    /// `renamePersonalPalette`: false when the name did not change.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<bool, Refusal> {
        let clean = clean_name(name);
        if clean.is_empty() {
            return Err(Msg::new("errors.colorPalette.nameThePalette"));
        }
        let at = self.personal(id)?;
        if *self.palettes[at].name == *clean {
            return Ok(false);
        }
        self.palettes[at].name = clean.into();
        self.changed();
        self.record(Op::Rename { id: self.palettes[at].id.clone(), name: name.to_owned() });
        Ok(true)
    }

    /// `deletePersonalPalette`.
    pub fn delete(&mut self, id: &str) -> Result<bool, Refusal> {
        let at = self.personal(id)?;
        self.palettes.remove(at);
        if self.mine.as_deref() == Some(id) {
            self.mine = self.palettes.first().map(|palette| palette.id.clone());
            if self.mine.is_none() && self.view == Some(View::Mine) {
                self.view = None;
            }
        }
        self.changed();
        self.record(Op::Delete(id.into()));
        Ok(true)
    }

    fn set_colors(&mut self, at: usize, colors: Vec<Arc<str>>) -> bool {
        if self.palettes[at].colors == colors {
            return false;
        }
        self.palettes[at].colors = colors;
        self.changed();
        true
    }

    /// `addPersonalColor`.
    pub fn add_personal(&mut self, id: &str, value: &str) -> Result<bool, Refusal> {
        let at = self.personal(id)?;
        let Some(hex) = palette_hex(value) else { return Err(Msg::new("errors.colorPalette.useAValidHexColor")) };
        let palette = &self.palettes[at];
        if palette.colors.contains(&hex) {
            return Ok(false);
        }
        if palette.colors.len() >= PERSONAL_PALETTE_LIMIT {
            return Err(Msg::new("errors.colorPalette.isFullRemoveAColorToAdd").with("name", palette.name.to_string()).with("value", hex.to_ascii_uppercase()));
        }
        let mut colors = palette.colors.clone();
        colors.push(hex.clone());
        let changed = self.set_colors(at, colors);
        if changed {
            self.record(Op::Add { id: id.into(), color: hex });
        }
        Ok(changed)
    }

    /// `removePersonalColor`.
    pub fn remove_personal(&mut self, id: &str, value: &str) -> Result<bool, Refusal> {
        let at = self.personal(id)?;
        let hex = palette_hex(value);
        let colors = self.palettes[at].colors.iter().filter(|color| Some(*color) != hex.as_ref()).cloned().collect();
        let changed = self.set_colors(at, colors);
        if changed {
            self.record(Op::Remove { id: id.into(), color: value.into() });
        }
        Ok(changed)
    }

    /// `movePersonalColor`: the colour taken out and put back at `index` (clamped, truncated toward zero).
    pub fn move_personal(&mut self, id: &str, value: &str, index: f64) -> Result<bool, Refusal> {
        let at = self.personal(id)?;
        let Some(hex) = palette_hex(value).filter(|hex| self.palettes[at].colors.contains(hex)) else { return Ok(false) };
        let mut next: Vec<Arc<str>> = self.palettes[at].colors.iter().filter(|color| **color != hex).cloned().collect();
        let place = if index.is_finite() { index.trunc() } else { 0.0 };
        let place = place.clamp(0.0, next.len() as f64) as usize;
        next.insert(place, hex.clone());
        let changed = self.set_colors(at, next);
        if changed {
            self.record(Op::Move { id: id.into(), color: hex, index });
        }
        Ok(changed)
    }

    /// `paletteView(project)`: the chosen view, or the project once it has colours, else Recent.
    pub fn view(&self, project: &[Arc<str>]) -> View {
        let fallback = if project.is_empty() { View::Recent } else { View::Project };
        match self.view {
            Some(View::Mine) => if self.current().is_some() { View::Mine } else { fallback },
            Some(view) => view,
            None => fallback,
        }
    }

    /// `setPaletteView`: Project or Recent (Mine is chosen with [`Store::select`]).
    pub fn set_view(&mut self, view: View) -> Result<(), Refusal> {
        if view == View::Mine {
            return Err(Msg::new("errors.colorPalette.chooseTheProjectOrRecentColors"));
        }
        if self.view != Some(view) {
            self.view = Some(view);
            self.changed();
            self.record(Op::View(view));
        }
        Ok(())
    }

    /// `selectPersonalPalette`: shows a personal palette.
    pub fn select(&mut self, id: &str) -> Result<(), Refusal> {
        let at = self.personal(id)?;
        let id = self.palettes[at].id.clone();
        if self.view != Some(View::Mine) || self.mine.as_ref() != Some(&id) {
            self.view = Some(View::Mine);
            self.mine = Some(id.clone());
            self.changed();
            self.record(Op::Select(id));
        }
        Ok(())
    }

    /// `saveTarget(project)`: the project in its view and, until a view is chosen, while it has no colours (so the
    /// first colour saved switches to it); the personal palette in Mine; nothing in a chosen Recent.
    pub fn save_target(&self, project: &[Arc<str>]) -> Option<Target> {
        match self.view(project) {
            View::Recent => (self.view.is_none() && project.is_empty()).then_some(Target::Project),
            View::Project => Some(Target::Project),
            View::Mine => Some(Target::Mine),
        }
    }

    /// `paletteFor(project)`: what a palette surface shows.
    pub fn shown(&self, project: &[Arc<str>]) -> Shown {
        let view = self.view(project);
        let mine = if view == View::Mine { self.current() } else { None };
        let target = self.save_target(project);
        let colors = match (view, mine) {
            (View::Project, _) => project.to_vec(),
            (_, Some(mine)) => mine.colors.clone(),
            _ => self.recent.clone(),
        };
        let saved = match target {
            Some(Target::Mine) => self.current().map(|mine| mine.colors.clone()).unwrap_or_default(),
            Some(Target::Project) => project.to_vec(),
            None => Vec::new(),
        };
        let limit = if target == Some(Target::Mine) { PERSONAL_PALETTE_LIMIT } else { PROJECT_PALETTE_LIMIT };
        Shown { view, name: mine.map(|mine| mine.name.clone()), colors, target, saved, limit }
    }
}

fn base36(mut value: u64) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if value == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while value > 0 {
        out.push(DIGITS[(value % 36) as usize]);
        value /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

fn base36_digits(value: u64, count: usize) -> String {
    let text = base36(value % 36u64.pow(count as u32));
    format!("{text:0>count$}")
}
