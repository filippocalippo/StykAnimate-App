//! The Background dialog (today's `src/background-dialog.mjs`, opened by `background-style`, Scene › Library): the
//! scene's background chosen from the document's library (searched, renamed), or a new fill made from a paint. Use and
//! Apply are one edit each, over Edit together's frames, and refuse once the document changed under the open dialog
//! (today's "The document changed. Open background settings again.").

use styk_doc::{Obj, Value};

use super::paint::{PaintSpec, PaintType};
use crate::answers::{self, Session};
use crate::documents::{DocumentId, Documents};
use crate::i18n::{Label, Msg, Presentation};

/// One background of the library list (White first, then the document's backgrounds the search keeps).
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// `background_id`; 0 is White.
    pub id: u32,
    pub name: Label,
    pub selected: bool,
}

/// What a background's fill is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Image,
    Solid,
    Linear,
    Radial,
}

/// The dialog as the front end shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    /// The library search typed so far.
    pub query: String,
    pub choices: Vec<Choice>,
    /// The background chosen in the list.
    pub selected: u32,
    /// The name field (the chosen background's name, as typed).
    pub name: String,
    /// Rename is offered (a background of the document is chosen, not White).
    pub can_rename: bool,
    /// The fill a new background gets (the chosen one's until a paint is chosen): what the preview swatch shows.
    pub paint: PaintSpec,
    pub fill: Fill,
    /// Apply fill is offered (an image's fill cannot be made from a paint).
    pub can_apply: bool,
    pub error: Option<Msg>,
    document: DocumentId,
    lineage: u64,
    revision: u64,
    range: Option<Value>,
    paint_dirty: bool,
}

/// What the dialog's front end sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Search(String),
    Choose(u32),
    Name(String),
    /// Renames the chosen background to the name typed (the dialog stays).
    Rename,
    /// A paint chosen for the new fill (the colour picker's result).
    Paint(PaintSpec),
    /// Use selected: the chosen background on the scene's frames.
    Use,
    /// Apply fill: a new background from the paint.
    Apply,
    Close,
}

fn backgrounds(report: &Value) -> Vec<Value> {
    report.get("backgrounds").and_then(Value::elements).map(|list| list.iter().collect()).unwrap_or_default()
}
fn id_of(background: &Value) -> u32 { background.get("background_id").and_then(Value::as_f64).map_or(0, |id| id as u32) }
fn text(value: &Value, key: &str) -> String { value.get(key).and_then(Value::as_str).unwrap_or("").to_string() }

impl Dialog {
    /// Opens on the background of the frame on show (`frame.background_id`), White when it has none.
    pub(crate) fn open(documents: &Documents, view: &crate::view_state::ViewState) -> Option<Dialog> {
        let document = documents.active()?;
        let report = document.records().ok()?;
        let frame = document.frame_records_ready().unwrap_or(Value::Null);
        let current = frame.get("background_id").and_then(Value::as_f64).map_or(0, |id| id as u32);
        let selected = backgrounds(report).iter().find(|bg| id_of(bg) == current).map_or(0, id_of);
        let mut dialog = Dialog {
            query: String::new(),
            choices: Vec::new(),
            selected,
            name: String::new(),
            can_rename: false,
            paint: PaintSpec::solid([255, 255, 255], 1.0),
            fill: Fill::Solid,
            can_apply: true,
            error: None,
            document: document.id(),
            lineage: document.lineage(),
            revision: document.revision(),
            range: crate::range::Range::of(view, document).map(|range| range.value()),
            paint_dirty: false,
        };
        dialog.choose(report, selected);
        Some(dialog)
    }

    /// `populate`: White, then each background whose name holds the search (the chosen one always).
    fn populate(&mut self, report: &Value) {
        let query = self.query.to_lowercase();
        let mut choices = vec![Choice { id: 0, name: Label::key("backgroundDialog.white"), selected: self.selected == 0 }];
        for bg in backgrounds(report) {
            let id = id_of(&bg);
            let name = text(&bg, "name");
            if id != self.selected && !name.to_lowercase().contains(&query) { continue; }
            let label = if name.is_empty() { Label::Msg(Msg::new("builderOutliner.partNumber").with("kind", Msg::new("backgroundDialog.background")).with("id", f64::from(id))) } else { Label::plain(name) };
            choices.push(Choice { id, name: label, selected: id == self.selected });
        }
        self.choices = choices;
    }

    /// `select(id)`: the chosen background's paint, fill, name.
    fn choose(&mut self, report: &Value, id: u32) {
        let chosen = backgrounds(report).into_iter().find(|bg| id_of(bg) == id);
        self.selected = if chosen.is_some() { id } else { 0 };
        self.paint = PaintSpec::of_background(chosen.as_ref()).unwrap_or_else(|_| PaintSpec::solid([255, 255, 255], 1.0));
        self.paint_dirty = chosen.as_ref().is_some_and(|bg| bg.get("paint").is_some_and(Value::truthy));
        let kind = chosen.as_ref().and_then(|bg| bg.get("kind")).and_then(Value::as_f64).unwrap_or(2.0);
        self.fill = match kind as u32 { 2 if chosen.is_some() => Fill::Solid, 3 => Fill::Linear, 4 => Fill::Radial, _ if chosen.is_none() => Fill::Solid, _ => Fill::Image };
        self.name = chosen.as_ref().map(|bg| text(bg, "name")).unwrap_or_default();
        self.can_rename = self.selected != 0;
        self.can_apply = self.fill != Fill::Image;
        self.populate(report);
    }

    /// `draft()`: the background Apply fill makes. A chosen paint makes it from the paint; otherwise it is the chosen
    /// background's fill under the name typed (the kind's name when none is).
    fn draft(&self, report: &Value, presentation: &Presentation) -> Result<Value, Msg> {
        let typed = self.name.trim();
        if self.paint_dirty && self.fill != Fill::Image {
            let name = if typed.is_empty() { presentation.text(&Msg::new("backgroundDialog.backgroundFill")) } else { typed.to_string() };
            return self.paint.background(Some(&name));
        }
        let chosen = backgrounds(report).into_iter().find(|bg| id_of(bg) == self.selected);
        let name = if typed.is_empty() {
            presentation.text(&Msg::new(match self.fill { Fill::Linear => "backgroundDialog.linearGradient", Fill::Radial => "backgroundDialog.radialGradient", _ => "backgroundDialog.solidColor" }))
        } else { typed.to_string() };
        let number = |key: &str, default: f64| chosen.as_ref().and_then(|bg| bg.get(key)).and_then(Value::as_f64).unwrap_or(default);
        let mut out = Obj::new();
        match self.fill {
            Fill::Image => return chosen.ok_or_else(|| Msg::new("errors.engineOwner.notSupported")),
            Fill::Solid => {
                out.set("kind", Value::Num(2.0));
                out.set("name", Value::str(&name));
                out.set("color", Value::Num(number("color", number("color_a", f64::from(0xffff_ffff_u32)))));
            }
            Fill::Linear | Fill::Radial => {
                let radial = self.fill == Fill::Radial;
                // Today's defaults: linear top to bottom, radial from the centre to 0.7.
                let defaults = if radial { [0.5, 0.5, 0.0, 0.7] } else { [0.5, 0.0, 0.5, 1.0] };
                out.set("kind", Value::Num(if radial { 4.0 } else { 3.0 }));
                out.set("name", Value::str(&name));
                out.set("color_a", Value::Num(number("color_a", number("color", f64::from(0xffff_ffff_u32)))));
                out.set("color_b", Value::Num(number("color_b", f64::from(0xffdd_eeff_u32))));
                for (key, default) in ["x1", "y1", "x2", "y2"].into_iter().zip(defaults) {
                    out.set(key, Value::Num(number(key, default)));
                }
            }
        }
        Ok(Value::object(out))
    }

    fn options(&self) -> Value {
        let mut options = Obj::new();
        if let Some(range) = &self.range { options.set("indices", range.clone()); }
        Value::object(options)
    }
}

impl super::Panel {
    /// The Background dialog, while it is open.
    pub fn background(&self) -> Option<&Dialog> { self.background.as_ref() }

    pub(crate) fn open_background(&mut self, documents: &Documents, view: &crate::view_state::ViewState) -> bool {
        self.background = Dialog::open(documents, view);
        self.background.is_some()
    }

    /// One event of the dialog. Use, Apply and Rename are one edit each; a refusal stays in the dialog.
    pub(crate) fn background_event(&mut self, documents: &mut Documents, session: &mut Session, presentation: &Presentation, event: Event) {
        let Some(mut dialog) = self.background.take() else { return };
        let report = documents.get(dialog.document).and_then(|document| document.records().ok().cloned()).unwrap_or(Value::Null);
        dialog.error = None;
        let current = documents.active().is_some_and(|document| (document.id(), document.lineage(), document.revision()) == (dialog.document, dialog.lineage, dialog.revision));
        let changed = Msg::new("errors.app.theDocumentChangedOpenBackgroundSettingsAgain");
        match event {
            Event::Search(query) => { dialog.query = query; dialog.populate(&report); }
            Event::Choose(id) => dialog.choose(&report, id),
            Event::Name(name) => dialog.name = name.chars().take(160).collect(),
            Event::Paint(paint) => match paint.normalize() {
                Ok(paint) => {
                    dialog.fill = match paint.kind { PaintType::Solid => Fill::Solid, PaintType::Radial => Fill::Radial, _ => Fill::Linear };
                    dialog.paint = paint;
                    dialog.paint_dirty = true;
                    dialog.can_apply = true;
                }
                Err(message) => dialog.error = Some(message),
            },
            Event::Close => return,
            Event::Rename | Event::Use | Event::Apply if !current => dialog.error = Some(changed),
            Event::Rename => {
                if dialog.selected == 0 { self.background = Some(dialog); return; }
                let name = dialog.name.trim().to_string();
                match answers::call(documents, dialog.document, "renameSceneBackground", &[Value::Num(f64::from(dialog.selected)), Value::str(&name)], session) {
                    Ok(_) => {
                        // The dialog's own rename keeps it usable (today's dialog asks to open it again after it).
                        dialog.revision = documents.get(dialog.document).map_or(dialog.revision, |document| document.revision());
                        let report = documents.get(dialog.document).and_then(|document| document.records().ok().cloned()).unwrap_or(Value::Null);
                        dialog.populate(&report);
                    }
                    Err(message) => dialog.error = Some(message),
                }
            }
            Event::Use => match answers::call(documents, dialog.document, "setSceneBackground", &[Value::Num(f64::from(dialog.selected)), dialog.options()], session) {
                Ok(_) => return,
                Err(message) => dialog.error = Some(message),
            },
            Event::Apply => {
                if !dialog.can_apply { self.background = Some(dialog); return; }
                match dialog.draft(&report, presentation).and_then(|asset| answers::call(documents, dialog.document, "importSceneBackground", &[asset, dialog.options()], session)) {
                    Ok(_) => return,
                    Err(message) => dialog.error = Some(message),
                }
            }
        }
        self.background = Some(dialog);
    }

    /// The dialog closes with its document (another project in front, the document closed).
    pub(crate) fn sync_background(&mut self, documents: &Documents) {
        if self.background.as_ref().is_some_and(|dialog| documents.active().is_none_or(|document| (document.id(), document.lineage()) != (dialog.document, dialog.lineage))) {
            self.background = None;
        }
    }
}

/// The route of `Owner::Properties`: the Properties panel's own dialogs.
pub(crate) fn route(core: &mut crate::app::Core, id: crate::commands::CommandId) -> Option<Vec<crate::commands::Effect>> {
    match id {
        crate::commands::CommandId::BackgroundStyle => {
            if core.timeline.playing() {
                drop(core.timeline_event(crate::timeline::Event::Action { id: crate::commands::CommandId::Play, payload: crate::timeline::Payload::None, now: core.now }));
            }
            let opened = core.inspector.open_background(&core.documents, &core.view);
            Some(if opened { vec![crate::commands::Effect::RequestFrame] } else { Vec::new() })
        }
        _ => None,
    }
}

