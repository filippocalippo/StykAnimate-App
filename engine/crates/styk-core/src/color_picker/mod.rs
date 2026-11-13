//! The colour picker's logic (`src/color-picker.mjs`, `src/color-palette.mjs`; inventory IN-058 to IN-069).
//!
//! The work is split with the Properties panel, which owns the paint (`docs/native/plans/B1-inspector-rest.md` on the `native-next` branch):
//! - [`crate::inspector::paint`] (B1): the paint model and the gradient draft ([`Draft`]); `inspector::Panel::picker`
//!   is the open request (its id, target, starting paint, `gradients`, `alpha`, the last commit's refusal), and
//!   `inspector::PaintEvent::Commit`/`Close` apply a chosen paint as one session command (one history entry, with
//!   today's selection guards and Edit together's frames) and end the request.
//! - Here: [`color`] (HSV and the fields' reads), [`palette`] (recent colours, personal palettes, the view, where `+`
//!   saves), [`model`] (what the popover shows), and [`Picker`], the one popover of a window: its draft, hue,
//!   fields, palette menu and eyedropper. [`Picker::update`] applies an [`Event`] and answers an [`Update`]: the
//!   `PaintEvent` or project palette command the application core sends on, and the focus or close it asks for.
//!
//! **Preview and commit, as today.** The draft is the preview: dragging the square, a stop or a slider changes only
//! the popover until the release, which commits once; a typed field, a key step, a swatch, a sampled colour or a
//! gradient action commits at once. A `live` picker commits every drag step instead. A refused commit shows on the
//! error line and the popover stays open. The colour the picker ends on, when a commit landed and it differs from the
//! colour it opened with, joins the recent colours as the popover closes.

pub mod color;
pub mod model;
pub mod palette;
pub mod persistence;
#[cfg(feature = "engine")]
pub(crate) mod wiring;

use std::sync::Arc;

use model::{FormKind, MenuItem, Model, Placement};
use palette::{Store, View};

use crate::focus::FocusId;
use crate::i18n::{Label, Msg, Presentation};
use crate::inspector::model::ColorTarget;
use crate::inspector::paint::{self, Draft, PaintSpec, PaintType};
use crate::inspector::PaintEvent;
use crate::overlay::placement::Rect;
use crate::overlay::Reason;

/// What opens the popover: today's `openColorPicker` options. For a colour row the core builds it from
/// `inspector::Panel::picker()` (`request`, `target`, `paint`, `gradients`, `alpha`).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The Inspector's request id ([`PaintEvent`]'s `request`).
    pub request: u64,
    pub target: ColorTarget,
    /// The control that opened it, when it held focus (focus returns there on close).
    pub anchor: Option<FocusId>,
    /// The anchor's bounds when it opened (today's `anchor.getBoundingClientRect()`, read once at open).
    pub anchor_rect: Option<Rect>,
    pub paint: PaintSpec,
    /// The Solid/Gradient tabs are offered (`gradients`).
    pub gradients: bool,
    /// The opacity slider and alpha field are offered (`alpha`).
    pub alpha: bool,
    /// Every drag step commits (`live`).
    pub live: bool,
    pub title: Msg,
    pub placement: Placement,
}

/// A pointer drag on the square or a stop. `Begin` and `Move` carry the pointer's place as fractions of the
/// surface's bounds, unclamped (`(clientX - left) / width`); the picker clamps them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    Begin { x: f64, y: f64 },
    Move { x: f64, y: f64 },
    /// The pointer was released: the change commits.
    End,
    /// The pointer was cancelled: nothing commits (the draft keeps what the drag did, as today).
    Cancel,
}

/// An arrow key on the square or a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
}

/// A key in the swatch grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    /// Delete or Backspace: removes an editable swatch.
    Delete,
}

/// What the popover's controls say.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The header's close button.
    Close,
    /// A Solid/Gradient tab.
    Mode { gradient: bool },
    /// The type select.
    Kind(PaintType),
    /// The angle field's text on change.
    Angle(String),
    Rotate,
    Reverse,
    /// A stop's button was clicked.
    SelectStop(usize),
    /// A stop's button is dragged along the ramp (only `x` counts).
    StopDrag { index: usize, drag: Drag },
    /// Left or Right on a stop's button.
    StopKey { index: usize, arrow: Arrow },
    /// Delete on a stop's button.
    StopDelete(usize),
    /// The stops toolbar's `+`: a stop at 50 %.
    AddStop,
    /// A click on the ramp itself (not a stop), at this fraction of its width.
    RampClick(f64),
    /// The stops toolbar's `-`.
    RemoveStop,
    /// The position field's text on change.
    Position(String),
    Sv(Drag),
    SvKey(Arrow),
    /// The hue slider moved (`input`), 0 to 360.
    Hue(f64),
    /// The hue slider was released or stepped (`change`).
    HueCommit,
    /// The opacity slider moved, 0 to 100.
    Alpha(f64),
    AlphaCommit,
    /// The alpha field's text on change.
    Opacity(String),
    /// The hex field's text on change.
    Hex(String),
    /// The eyedropper button.
    Eyedropper,
    Palette(PaletteEvent),
}

/// What the palette strip says.
#[derive(Clone, Debug, PartialEq)]
pub enum PaletteEvent {
    /// The Project or Recent tab.
    View(View),
    /// The `Mine v` button: opens the palettes menu, or closes it.
    Menu,
    /// A personal palette's row in the menu.
    Pick(Arc<str>),
    Item(MenuItem),
    /// A form's or the delete confirmation's Cancel: back to the menu's list.
    Cancel,
    ConfirmDelete,
    /// The name field's text.
    Name(String),
    /// The name form was submitted (Enter or its button).
    Submit,
    /// `+`: saves the current colour where it saves.
    Add,
    /// A swatch was clicked.
    Use(Arc<str>),
    /// A swatch was right-clicked (editable swatches only).
    Remove(Arc<str>),
    /// A key on the swatch at `index`.
    SwatchKey { index: usize, key: GridKey },
    /// Up or Down on a menu row (`from` is the focused row).
    MenuKey { from: FocusId, down: bool },
    /// A dragged swatch was dropped on the swatch at `index`.
    Move { color: Arc<str>, index: usize },
}

/// A change of the project's colours: one session command (`addPaletteColor`, `addPaletteColors`,
/// `removePaletteColor`, `movePaletteColor`), one history entry.
#[derive(Clone, Debug, PartialEq)]
pub enum ProjectEdit {
    Add(Arc<str>),
    AddMany(Vec<Arc<str>>),
    Remove(Arc<str>),
    Move(Arc<str>, usize),
}

/// What an event asks of the application core.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Update {
    /// To the Properties panel (`inspector::Event::Paint`); after a commit the core reports whether it landed with
    /// [`Picker::committed`].
    pub paint: Option<PaintEvent>,
    /// To the session; its answer comes back through [`Picker::project_edited`].
    pub project: Option<ProjectEdit>,
    /// The popover asks to close (its close button): the core closes its overlay through the host, which then
    /// reports [`Picker::closed`].
    pub close: bool,
    /// Move focus here (a swatch, a menu row, the name field, the `Mine` button).
    pub focus: Option<FocusId>,
}

/// A stage sample the eyedropper asked for: the core reads that pixel of the rendered frame (ST-089) and answers
/// with [`Picker::sampled`] and the same `request`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampleRequest {
    pub request: u64,
    pub x: f64,
    pub y: f64,
}

/// Where the palette's body is (`paletteMenu`: null, 'list', 'delete' or a form).
#[derive(Clone, Debug, PartialEq)]
enum Menu {
    List,
    Delete,
    Form { kind: FormKind, name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dragging {
    Sv,
    Stop,
}

struct Open {
    overlay: u64,
    request: Request,
    draft: Draft,
    hue: f64,
    initial_hex: String,
    changed: bool,
    /// The picker's own refusals (an invalid hex, a failed sample, a palette refusal); a commit's is the
    /// Inspector's (`PaintRequest::error`), copied here by [`Picker::committed`].
    error: Option<Msg>,
    eyedropper: bool,
    /// The sample in flight and the stop it fills (`selectedStop` at the press).
    sampling: Option<(u64, usize)>,
    dragging: Option<Dragging>,
    menu: Option<Menu>,
    /// "Add to this project" sent its colours: the Project view shows once they land.
    then_show_project: bool,
}

/// What an event needs beside the picker: the document's palette and the means to name a new personal palette.
pub struct Context<'a> {
    /// The project's colours (`None` without a document: no Project view, nothing saved there).
    pub project: Option<&'a [Arc<str>]>,
    /// The application clock and a random value: a new palette's id ([`Store::fresh_id`]).
    pub now_ms: u64,
    pub salt: u64,
    /// The default names ("My palette", "Project colors") are today's localized words.
    pub presentation: &'a Presentation,
}

/// The one colour picker of a window, with the palettes it shares.
#[derive(Default)]
pub struct Picker {
    open: Option<Open>,
    store: Store,
    /// A stage sampler exists: the eyedropper is offered.
    sampler: bool,
    next_sample: u64,
    /// Bumped by every change the model shows.
    version: u64,
}

/// The popover's place: today's `left`/`top` rule for the anchor's bounds at open, the window's size and the panel's
/// height (re-placed as the content grows).
pub fn place(anchor: Rect, window: (f64, f64), height: f64, placement: Placement) -> (f64, f64) {
    let below = placement == Placement::Below;
    let left = (if below { anchor.x - 8.0 } else { anchor.x - 292.0 }).min(window.0 - 300.0).max(8.0);
    let top = (if below { anchor.y + anchor.height + 8.0 } else { anchor.y }).min(window.1 - height - 8.0).max(8.0);
    (left, top)
}

impl Picker {
    /// A picker with the palettes loaded from storage.
    pub fn with_store(store: Store) -> Picker {
        Picker { store, ..Picker::default() }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The stored palettes are loading ([`Store::begin_load`]).
    pub fn begin_load(&mut self) {
        self.store.begin_load();
    }

    /// The stored palettes landed: the picker keeps its one store and adopts them ([`Store::adopt`]). True when changes
    /// made before the load were replayed onto them.
    pub fn loaded(&mut self, store: Store) -> bool {
        self.store.adopt(store)
    }

    /// Whether the stage can be sampled (the eyedropper is shown only then).
    pub fn set_sampler(&mut self, available: bool) {
        if self.sampler != available {
            self.sampler = available;
            self.bump();
        }
    }

    /// The model's key part: every change the popover shows, the palettes' included.
    pub fn version(&self) -> u64 {
        self.version.wrapping_add(self.store.version())
    }

    /// The overlay the popover is, while it is open.
    pub fn overlay(&self) -> Option<u64> {
        self.open.as_ref().map(|open| open.overlay)
    }

    /// The Inspector request it serves, while it is open.
    pub fn request(&self) -> Option<u64> {
        self.open.as_ref().map(|open| open.request.request)
    }

    /// The eyedropper is armed: the stage's presses belong to the picker ([`Picker::stage_press`]).
    pub fn eyedropper_armed(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.eyedropper)
    }

    fn bump(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    /// Opens the popover on `overlay` (the host's new popover) with the draft `normalizePaint(paint)`. A paint that
    /// does not normalize opens nothing and answers its refusal.
    pub fn open(&mut self, overlay: u64, request: Request) -> Result<(), Msg> {
        let draft = Draft::new(&request.paint)?;
        let first = draft.stop();
        self.open = Some(Open {
            overlay,
            hue: color::hsv(first.color).0,
            initial_hex: paint::hex(first.color),
            request,
            draft,
            changed: false,
            error: None,
            eyedropper: false,
            sampling: None,
            dragging: None,
            menu: None,
            then_show_project: false,
        });
        self.bump();
        Ok(())
    }

    /// The overlay closed (Escape, an outside press, the close button, a replacement, a document switch): a landed
    /// change that left a new colour is remembered; the eyedropper and any sample in flight end with it. Answers the
    /// Inspector's `Close` for its request.
    pub fn closed(&mut self, overlay: u64) -> Option<PaintEvent> {
        let open = self.open.take_if(|open| open.overlay == overlay)?;
        let hex = paint::hex(open.draft.stop().color);
        if open.changed && hex != open.initial_hex {
            self.store.remember(&hex);
        }
        self.bump();
        Some(PaintEvent::Close { request: open.request.request })
    }

    /// The host asks whether the popover may close for `reason`: Escape closes the palettes menu first.
    pub fn may_close(&mut self, reason: Reason) -> bool {
        let Some(open) = &mut self.open else { return true };
        if reason == Reason::Escape && open.menu.is_some() {
            open.menu = None;
            self.bump();
            return false;
        }
        true
    }

    /// A press on the stage while the eyedropper is armed is consumed (tools never see it); a primary press with no
    /// sample in flight and no drag asks for one. `None` when the press is not the picker's.
    pub fn stage_press(&mut self, x: f64, y: f64, primary: bool) -> Option<Option<SampleRequest>> {
        let open = self.open.as_mut().filter(|open| open.eyedropper)?;
        if !primary || open.sampling.is_some() || open.dragging.is_some() {
            return Some(None);
        }
        self.next_sample += 1;
        let request = self.next_sample;
        open.sampling = Some((request, open.draft.selected()));
        self.bump();
        Some(Some(SampleRequest { request, x, y }))
    }

    /// A sample's answer. A stale one (closed, another request) changes nothing; a colour fills the stop that was
    /// selected at the press and commits; a refusal shows on the error line.
    pub fn sampled(&mut self, request: u64, result: Result<[u8; 3], Msg>) -> Update {
        let Some(open) = self.open.as_mut().filter(|open| open.sampling.is_some_and(|(pending, _)| pending == request)) else {
            return Update::default();
        };
        let stop = open.sampling.take().map_or(0, |(_, stop)| stop);
        let update = match result {
            Ok(rgb) => {
                let selected = open.draft.selected();
                open.draft.select(stop);
                open.draft.set_color(rgb.map(f64::from));
                open.draft.select(selected);
                open.rehue();
                open.commit()
            }
            Err(message) => {
                open.error = Some(message);
                Update::default()
            }
        };
        self.bump();
        update
    }

    /// Whether the last commit landed (`inspector::Panel::picker().error`): a landed one clears the error line and
    /// marks the colour for the recent colours.
    pub fn committed(&mut self, result: Result<(), Msg>) {
        if let Some(open) = &mut self.open {
            match result {
                Ok(()) => {
                    open.changed = true;
                    open.error = None;
                }
                Err(message) => open.error = Some(message),
            }
            self.bump();
        }
    }

    /// A project palette command's answer: a refusal shows on the error line, success clears it. After "Add to this
    /// project" lands, the Project view shows (today's `addMany` then `setPaletteView('project')`).
    pub fn project_edited(&mut self, result: Result<(), Msg>) -> Update {
        let Some(open) = &mut self.open else { return Update::default() };
        let then_show = std::mem::take(&mut open.then_show_project);
        let mut update = Update::default();
        match result {
            Ok(()) => {
                open.error = None;
                if then_show {
                    open.menu = None;
                    if let Err(message) = self.store.set_view(View::Project) {
                        open.error = Some(message);
                    }
                    update.focus = Some(model::ids::VIEW_PROJECT);
                }
            }
            Err(message) => open.error = Some(message),
        }
        self.bump();
        update
    }

    /// Applies an event from the view.
    pub fn update(&mut self, event: Event, context: &Context<'_>) -> Update {
        let Some(open) = &mut self.open else { return Update::default() };
        let update = match event {
            Event::Palette(event) => open.palette(&mut self.store, event, context),
            event => open.apply(event),
        };
        self.bump();
        update
    }

    /// The popover's model, while it is open.
    pub fn model(&self, project: Option<&[Arc<str>]>) -> Option<Model> {
        let open = self.open.as_ref()?;
        Some(open.model(&self.store, project, self.sampler))
    }
}

impl Open {
    /// `commit()`: the normalized draft to the Inspector, or the reason it does not normalize on the error line.
    fn commit(&mut self) -> Update {
        match self.draft.paint() {
            Ok(paint) => Update { paint: Some(PaintEvent::Commit { request: self.request.request, paint }), ..Update::default() },
            Err(message) => {
                self.error = Some(message);
                Update::default()
            }
        }
    }

    /// Commits when `changed` (a draft operation that today calls `commit()`).
    fn commit_if(&mut self, changed: bool) -> Update {
        if changed { self.commit() } else { Update::default() }
    }

    /// `update()`: a drag step commits only in a live picker.
    fn step(&mut self) -> Update {
        let live = self.request.live;
        self.commit_if(live)
    }

    fn rehue(&mut self) {
        self.hue = color::hsv(self.draft.stop().color).0;
    }

    fn stops(&self) -> usize {
        self.draft.draft().stops.len()
    }

    fn apply(&mut self, event: Event) -> Update {
        match event {
            Event::Close => Update { close: true, ..Update::default() },
            Event::Mode { gradient } => {
                let changed = self.draft.set_gradient(gradient);
                self.commit_if(changed)
            }
            Event::Kind(kind) => {
                let changed = self.draft.set_type(kind);
                self.commit_if(changed)
            }
            Event::Angle(text) => {
                let changed = self.draft.set_angle(color::field_number(&text));
                self.commit_if(changed)
            }
            Event::Rotate => {
                let changed = self.draft.rotate();
                self.commit_if(changed)
            }
            Event::Reverse => {
                let changed = self.draft.reverse();
                self.commit_if(changed)
            }
            Event::SelectStop(index) if index < self.stops() => {
                self.draft.select(index);
                self.rehue();
                Update::default()
            }
            Event::StopDrag { index, drag } if index < self.stops() => match drag {
                Drag::Begin { x, .. } => {
                    self.draft.select(index);
                    self.rehue();
                    self.dragging = Some(Dragging::Stop);
                    self.draft.drag_stop(color::clamp(x));
                    Update::default()
                }
                Drag::Move { x, .. } if self.dragging == Some(Dragging::Stop) => {
                    self.draft.drag_stop(color::clamp(x));
                    Update::default()
                }
                Drag::End if self.dragging == Some(Dragging::Stop) => {
                    self.dragging = None;
                    self.commit()
                }
                Drag::Cancel => {
                    self.dragging = None;
                    Update::default()
                }
                _ => Update::default(),
            },
            Event::StopKey { index, arrow: arrow @ (Arrow::Left | Arrow::Right) } if index < self.stops() => {
                let changed = self.draft.nudge(index, if arrow == Arrow::Left { -0.01 } else { 0.01 });
                self.commit_if(changed)
            }
            Event::StopDelete(index) if index < self.stops() => {
                self.draft.select(index);
                self.remove()
            }
            Event::AddStop => self.add(0.5),
            Event::RampClick(fraction) => self.add(color::clamp(fraction)),
            Event::RemoveStop => self.remove(),
            Event::Position(text) => {
                let changed = self.draft.set_position(color::field_number(&text));
                self.commit_if(changed)
            }
            Event::Sv(drag) => match drag {
                Drag::Begin { x, y } => {
                    self.dragging = Some(Dragging::Sv);
                    self.sv_to(x, y)
                }
                Drag::Move { x, y } if self.dragging == Some(Dragging::Sv) => self.sv_to(x, y),
                Drag::End if self.dragging == Some(Dragging::Sv) => {
                    self.dragging = None;
                    self.commit()
                }
                Drag::Cancel => {
                    self.dragging = None;
                    Update::default()
                }
                _ => Update::default(),
            },
            Event::SvKey(arrow) => {
                let (_, s, v) = color::hsv(self.draft.stop().color);
                let s = color::clamp(s + match arrow { Arrow::Right => 0.01, Arrow::Left => -0.01, _ => 0.0 });
                let v = color::clamp(v + match arrow { Arrow::Up => 0.01, Arrow::Down => -0.01, _ => 0.0 });
                self.draft.set_color(color::rgb(self.hue, s, v));
                self.commit()
            }
            Event::Hue(value) => {
                self.hue = value;
                let (_, s, v) = color::hsv(self.draft.stop().color);
                self.draft.set_color(color::rgb(value, s, v));
                self.step()
            }
            Event::Alpha(value) => {
                self.draft.set_opacity(value / 100.0);
                self.step()
            }
            Event::HueCommit | Event::AlphaCommit => self.commit(),
            Event::Opacity(text) => {
                self.draft.set_opacity(color::field_number(&text) / 100.0);
                self.commit()
            }
            Event::Hex(text) => match paint::parse_color(&text) {
                Ok((rgb, opacity)) => {
                    self.draft.set_color(rgb.map(f64::from));
                    if self.request.alpha && color::typed_alpha(&text) {
                        self.draft.set_opacity(opacity);
                    }
                    self.rehue();
                    self.commit()
                }
                Err(message) => {
                    self.error = Some(message);
                    Update::default()
                }
            },
            Event::Eyedropper => {
                self.eyedropper = !self.eyedropper;
                Update::default()
            }
            Event::SelectStop(_) | Event::StopDrag { .. } | Event::StopKey { .. } | Event::StopDelete(_) | Event::Palette(_) => Update::default(),
        }
    }

    fn sv_to(&mut self, x: f64, y: f64) -> Update {
        self.draft.set_color(color::rgb(self.hue, color::clamp(x), 1.0 - color::clamp(y)));
        self.step()
    }

    fn add(&mut self, t: f64) -> Update {
        let changed = self.draft.add(t);
        if changed {
            self.rehue();
        }
        self.commit_if(changed)
    }

    fn remove(&mut self) -> Update {
        let changed = self.draft.remove();
        if changed {
            self.rehue();
        }
        self.commit_if(changed)
    }

    /// The palette strip's events (`paletteRoot`'s click, submit, contextmenu, keydown and drop handlers). A store
    /// action that succeeds clears the error line and one that refuses shows it (`paletteAction`).
    fn palette(&mut self, store: &mut Store, event: PaletteEvent, context: &Context<'_>) -> Update {
        let colors = context.project.unwrap_or(&[]);
        let mut update = Update::default();
        let mut result: Result<(), Msg> = Ok(());
        let first_item = |menu_store: &Store, menu: &Option<Menu>| first_menu_item(menu_store, menu, colors, context.project.is_some());
        match event {
            PaletteEvent::View(view) => {
                result = store.set_view(view);
                if result.is_ok() {
                    self.menu = None;
                }
            }
            PaletteEvent::Menu => {
                if self.menu.is_some() {
                    self.menu = None;
                    update.focus = Some(model::ids::MINE);
                    return update;
                }
                self.menu = Some(Menu::List);
                update.focus = first_item(store, &self.menu);
            }
            PaletteEvent::Pick(id) => {
                result = store.select(&id);
                if result.is_ok() {
                    self.menu = None;
                    update.focus = Some(model::ids::MINE);
                }
            }
            PaletteEvent::Item(MenuItem::New) => {
                let base = context.presentation.text(&Msg::new("colorPicker.myPalette"));
                self.menu = Some(Menu::Form { kind: FormKind::New, name: store.suggest_name(&base) });
                update.focus = Some(model::ids::NAME);
            }
            PaletteEvent::Item(MenuItem::CopyProject) => {
                let base = context.presentation.text(&Msg::new("colorPicker.projectColors"));
                self.menu = Some(Menu::Form { kind: FormKind::CopyProject, name: store.suggest_name(&base) });
                update.focus = Some(model::ids::NAME);
            }
            PaletteEvent::Item(MenuItem::Rename) => {
                let name = store.current().map_or_else(String::new, |mine| mine.name.to_string());
                self.menu = Some(Menu::Form { kind: FormKind::Rename, name });
                update.focus = Some(model::ids::NAME);
            }
            PaletteEvent::Item(MenuItem::Delete) => {
                self.menu = Some(Menu::Delete);
                update.focus = Some(model::ids::DELETE_CANCEL);
            }
            PaletteEvent::Item(MenuItem::ToProject) => match store.current() {
                Some(mine) if context.project.is_some() => {
                    update.project = Some(ProjectEdit::AddMany(mine.colors.clone()));
                    self.then_show_project = true;
                    return update;
                }
                _ => result = Err(Msg::new("errors.colorPalette.thatPaletteNoLongerExists")),
            },
            PaletteEvent::Cancel => {
                self.menu = Some(Menu::List);
                update.focus = first_item(store, &self.menu);
            }
            PaletteEvent::ConfirmDelete => {
                // The menu leaves first; deleting needs the palette to exist.
                self.menu = None;
                result = match store.current().map(|mine| mine.id.clone()) {
                    Some(id) => store.delete(&id).map(|_| ()),
                    None => Err(Msg::new("errors.colorPalette.thatPaletteNoLongerExists")),
                };
                update.focus = Some(model::ids::MINE);
            }
            PaletteEvent::Name(text) => {
                if let Some(Menu::Form { name, .. }) = &mut self.menu {
                    *name = text.chars().scan(0, |units, c| {
                        *units += c.len_utf16();
                        (*units <= palette::NAME_LIMIT).then_some(c)
                    }).collect();
                }
                return update;
            }
            PaletteEvent::Submit => {
                let Some(Menu::Form { kind, name }) = self.menu.clone() else { return update };
                result = match kind {
                    FormKind::Rename => match store.current().map(|mine| mine.id.clone()) {
                        Some(id) => store.rename(&id, &name).map(|_| ()),
                        None => Err(Msg::new("errors.colorPalette.thatPaletteNoLongerExists")),
                    },
                    FormKind::New | FormKind::CopyProject => {
                        let copied: &[Arc<str>] = if kind == FormKind::CopyProject { colors } else { &[] };
                        let id = store.fresh_id(context.now_ms, context.salt);
                        store.create(id, &name, copied).map(|_| ())
                    }
                };
                if result.is_ok() {
                    self.menu = None;
                    update.focus = Some(model::ids::MINE);
                }
            }
            PaletteEvent::Add => {
                let hex = paint::hex(self.draft.stop().color);
                match store.save_target(colors) {
                    Some(palette::Target::Mine) => {
                        result = match store.current().map(|mine| mine.id.clone()) {
                            Some(id) => store.add_personal(&id, &hex).map(|_| ()),
                            None => Ok(()),
                        };
                    }
                    Some(palette::Target::Project) if context.project.is_some() => {
                        update.project = palette::palette_hex(&hex).map(ProjectEdit::Add);
                        return update;
                    }
                    _ => {}
                }
            }
            PaletteEvent::Use(color) => {
                return match paint::parse_color(&color) {
                    Ok((rgb, _)) => {
                        self.draft.set_color(rgb.map(f64::from));
                        self.rehue();
                        self.commit()
                    }
                    Err(_) => update,
                };
            }
            PaletteEvent::Remove(color) => return self.remove_swatch(store, &color, context),
            PaletteEvent::SwatchKey { index, key } => {
                let shown = store.shown(colors);
                let count = shown.colors.len();
                if count == 0 || index >= count {
                    return update;
                }
                let target = match key {
                    GridKey::Left => index.saturating_sub(1),
                    GridKey::Right => (index + 1).min(count - 1),
                    GridKey::Up => index.saturating_sub(palette::COLUMNS),
                    GridKey::Down => (index + palette::COLUMNS).min(count - 1),
                    GridKey::Home => 0,
                    GridKey::End => count - 1,
                    GridKey::Delete => {
                        if shown.view == View::Recent {
                            return update;
                        }
                        let color = shown.colors[index].clone();
                        return self.remove_swatch(store, &color, context);
                    }
                };
                update.focus = Some(model::ids::swatch(target));
                return update;
            }
            PaletteEvent::MenuKey { from, down } => {
                let items = menu_items(store, &self.menu, colors, context.project.is_some());
                if let Some(at) = items.iter().position(|id| *id == from) {
                    let next = if down { (at + 1) % items.len() } else { (at + items.len() - 1) % items.len() };
                    update.focus = Some(items[next]);
                }
                return update;
            }
            PaletteEvent::Move { color, index } => match store.view(colors) {
                View::Mine => {
                    result = match store.current().map(|mine| mine.id.clone()) {
                        Some(id) => store.move_personal(&id, &color, index as f64).map(|_| ()),
                        None => Ok(()),
                    };
                }
                View::Project if context.project.is_some() => {
                    update.project = Some(ProjectEdit::Move(color, index));
                    return update;
                }
                _ => {}
            },
        }
        self.error = result.err();
        update
    }

    /// `removeSwatch`: removes the colour from the palette shown and moves focus to its neighbour (the next, else
    /// the previous).
    fn remove_swatch(&mut self, store: &mut Store, color: &Arc<str>, context: &Context<'_>) -> Update {
        let colors = context.project.unwrap_or(&[]);
        let shown = store.shown(colors);
        let mut update = Update::default();
        if let Some(at) = shown.colors.iter().position(|shown| shown == color)
            && shown.colors.len() > 1
        {
            update.focus = Some(model::ids::swatch(if at + 1 < shown.colors.len() { at } else { at - 1 }));
        }
        match shown.view {
            View::Mine => {
                let result = match store.current().map(|mine| mine.id.clone()) {
                    Some(id) => store.remove_personal(&id, color).map(|_| ()),
                    None => Ok(()),
                };
                self.error = result.err();
            }
            View::Project if context.project.is_some() => update.project = Some(ProjectEdit::Remove(color.clone())),
            _ => {}
        }
        update
    }

    fn model(&self, store: &Store, project: Option<&[Arc<str>]>, sampler: bool) -> Model {
        let stop = self.draft.stop();
        let draft = self.draft.draft();
        let (_, saturation, value) = color::hsv(stop.color);
        let gradient = (draft.kind != PaintType::Solid).then(|| model::Gradient {
            kind: draft.kind,
            angle: draft.angle,
            preview: self.draft.paint().unwrap_or_else(|_| draft.clone()),
            stops: draft
                .stops
                .iter()
                .enumerate()
                .map(|(index, stop)| model::StopButton {
                    offset: stop.offset,
                    color: stop.rgb(),
                    selected: index == self.draft.selected(),
                    label: Msg::new("colorPicker.stop").with("value", (index + 1) as f64).with("value2", color::round(stop.offset * 100.0)),
                })
                .collect(),
            position: color::round(stop.offset * 100.0) as i64,
            can_add: self.draft.can_add(),
            can_remove: self.draft.can_remove(),
        });
        Model {
            overlay: self.overlay,
            anchor: self.request.anchor,
            anchor_rect: self.request.anchor_rect,
            placement: self.request.placement,
            title: self.request.title.clone(),
            eyedropper: sampler.then_some(model::Eyedropper { armed: self.eyedropper, sampling: self.sampling.is_some() }),
            tabs: self.request.gradients.then_some(model::Tabs { gradient: draft.kind != PaintType::Solid }),
            gradient,
            sv: model::Sv {
                hue_color: color::hue_color(self.hue),
                saturation,
                value,
                saturation_percent: color::round(saturation * 100.0) as i64,
                brightness_percent: color::round(value * 100.0) as i64,
            },
            hue: self.hue,
            alpha: self.request.alpha.then(|| model::Alpha {
                slider: stop.opacity * 100.0,
                percent: color::round(stop.opacity * 100.0) as i64,
                color: stop.rgb(),
            }),
            hex: color::hex_field(stop.color).into(),
            palette: self.palette_model(store, project, &paint::hex(stop.color)),
            error: self.error.clone(),
        }
    }

    fn palette_model(&self, store: &Store, project: Option<&[Arc<str>]>, current: &str) -> model::Palette {
        let shown = store.shown(project.unwrap_or(&[]));
        let mut views = Vec::new();
        if project.is_some() {
            views.push(model::ViewTab { view: View::Project, pressed: shown.view == View::Project });
        }
        views.push(model::ViewTab { view: View::Recent, pressed: shown.view == View::Recent });
        let mine = match (shown.view, &shown.name) {
            (View::Mine, Some(name)) => Label::plain(name.clone()),
            _ => Label::key("colorPicker.mine"),
        };
        let add = shown.target.filter(|_| self.menu.is_none()).map(|target| add_button(&shown, target, current));
        let body = match &self.menu {
            Some(menu) => menu_body(menu, store, &shown, project),
            None => grid_body(&shown, current),
        };
        model::Palette { views, mine, mine_pressed: shown.view == View::Mine, menu_open: self.menu.is_some(), add, body }
    }
}

/// The `+` button's state and tip (`renderPalette`'s `add`).
fn add_button(shown: &palette::Shown, target: palette::Target, current: &str) -> model::AddButton {
    let named = |project: &'static str| match (target, &shown.name) {
        (palette::Target::Mine, Some(name)) => Label::plain(name.clone()),
        _ => Label::key(project),
    };
    let kept = shown.saved.iter().any(|color| **color == *current);
    let full = shown.saved.len() >= shown.limit;
    let upper = current.to_ascii_uppercase();
    let tip = if kept {
        Msg::new("colorPicker.colorAlreadyInPalette").with("color", Label::plain(upper)).with("name", named("colorPicker.projectColors"))
    } else if full {
        Msg::new("colorPicker.paletteFull").with("name", named("colorPicker.theProjectPalette"))
    } else {
        Msg::new("drawingView.addTo").with("value", Label::plain(upper)).with("where", named("colorPicker.projectColors"))
    };
    model::AddButton { enabled: !kept && !full, tip }
}

fn swatch_rgb(color: &str) -> [u8; 3] {
    paint::parse_color(color).map(|(rgb, _)| rgb).unwrap_or([0; 3])
}

/// `gridMarkup`: the swatches, or the view's empty hint.
fn grid_body(shown: &palette::Shown, current: &str) -> model::Body {
    let editable = shown.view != View::Recent;
    let name = match (shown.view, &shown.name) {
        (View::Mine, Some(name)) => Label::plain(name.clone()),
        (View::Project, _) => Label::key("colorPicker.project"),
        _ => Label::key("colorPicker.recent"),
    };
    if shown.colors.is_empty() {
        return model::Body::Empty(match shown.view {
            View::Project => Msg::new("colorPicker.saveTheColorsThisProjectReusesWithThey"),
            View::Mine => Msg::new("colorPicker.emptyPersonalPalette").with("name", name),
            View::Recent => Msg::new("colorPicker.colorsYouPaintAndPickAppearHere"),
        });
    }
    let pressed = shown.colors.iter().position(|color| **color == *current);
    let stop = pressed.unwrap_or(0);
    let swatches = shown
        .colors
        .iter()
        .enumerate()
        .map(|(index, color)| {
            let upper = color.to_ascii_uppercase();
            model::Swatch {
                color: color.clone(),
                rgb: swatch_rgb(color),
                pressed: Some(index) == pressed,
                tab_stop: index == stop,
                label: Msg::new("colorPicker.use").with("value", Label::plain(upper.clone())),
                tip: if editable { Label::Msg(Msg::new("colorPicker.swatchHint").with("color", Label::plain(upper))) } else { Label::plain(upper) },
            }
        })
        .collect();
    model::Body::Grid(model::Grid { label: Msg::new("colorPicker.paletteColors").with("name", name), editable, swatches })
}

/// `menuMarkup`: the palettes menu, a name form or the delete confirmation.
fn menu_body(menu: &Menu, store: &Store, shown: &palette::Shown, project: Option<&[Arc<str>]>) -> model::Body {
    let mine = store.current();
    match menu {
        Menu::Form { kind, name } => model::Body::Form(model::Form {
            kind: *kind,
            title: Msg::new(match kind {
                FormKind::Rename => "colorPicker.renamePalette",
                FormKind::CopyProject => "colorPicker.saveProjectColorsAsAPalette",
                FormKind::New => "colorPicker.newPalette",
            }),
            value: name.as_str().into(),
            submit: Msg::new(if *kind == FormKind::Rename { "colorPicker.rename" } else { "colorPicker.create" }),
        }),
        Menu::Delete => model::Body::Delete(model::DeleteConfirm {
            text: Msg::new("colorPicker.deleteAndItsColorsThisCanTBe")
                .with("name", Label::plain(mine.map_or_else(|| Arc::from(""), |mine| mine.name.clone())))
                .with("length", mine.map_or(0.0, |mine| mine.colors.len() as f64)),
        }),
        Menu::List => {
            let rows: Vec<model::PaletteRow> = store
                .palettes()
                .iter()
                .map(|palette| model::PaletteRow {
                    id: palette.id.clone(),
                    name: palette.name.clone(),
                    chips: palette.colors.iter().take(5).map(|color| swatch_rgb(color)).collect(),
                    count: palette.colors.len(),
                    checked: shown.view == View::Mine && mine.is_some_and(|mine| mine.id == palette.id),
                })
                .collect();
            let empty = rows.is_empty().then(|| Msg::new("colorPicker.keepThePalettesYouReuseLikeSkinTones"));
            let item = |action, key, disabled, rule_before| model::MenuAction { action, label: Msg::new(key), disabled, rule_before };
            let mut actions = vec![item(MenuItem::New, "colorPicker.newPalette2", false, true)];
            if project.is_some_and(|colors| !colors.is_empty()) {
                actions.push(item(MenuItem::CopyProject, "colorPicker.saveProjectColorsAsAPalette2", false, false));
            }
            if let Some(mine) = mine.filter(|_| shown.view == View::Mine) {
                if project.is_some() {
                    actions.push(model::MenuAction {
                        action: MenuItem::ToProject,
                        label: Msg::new("colorPicker.addPaletteToProject").with("name", Label::plain(mine.name.clone())),
                        disabled: mine.colors.is_empty(),
                        rule_before: true,
                    });
                }
                actions.push(item(MenuItem::Rename, "colorPicker.rename2", false, project.is_none()));
                actions.push(item(MenuItem::Delete, "colorPicker.delete2", false, false));
            }
            model::Body::Menu(model::Menu { rows, empty, actions })
        }
    }
}

/// The menu's enabled rows in their order (`.paint-palette-item:not(:disabled)`): the palettes, then the actions.
fn menu_items(store: &Store, menu: &Option<Menu>, project: &[Arc<str>], has_project: bool) -> Vec<FocusId> {
    if *menu != Some(Menu::List) {
        return Vec::new();
    }
    let shown = store.shown(project);
    let model::Body::Menu(list) = menu_body(&Menu::List, store, &shown, has_project.then_some(project)) else { return Vec::new() };
    (0..list.rows.len())
        .map(model::ids::palette)
        .chain(list.actions.iter().filter(|action| !action.disabled).map(|action| model::ids::action(action.action)))
        .collect()
}

/// Where focus goes as the menu's list opens: its first enabled row.
fn first_menu_item(store: &Store, menu: &Option<Menu>, project: &[Arc<str>], has_project: bool) -> Option<FocusId> {
    menu_items(store, menu, project, has_project).first().copied()
}
