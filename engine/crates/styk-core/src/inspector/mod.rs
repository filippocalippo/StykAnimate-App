//! The Properties panel's logic (the reference slice of `docs/native/patterns.md` on the `native-next` branch).
//!
//! - [`model`]: the view model, one descriptor per context, plain data the interface draws with a generic kit.
//! - [`contexts`]: builds it from the session's cheap typed reads, the view state and ready facts (a port of
//!   `src/inspector-view.mjs`).
//! - [`property`]: the number properties and the gesture that edits one through the session; [`order`] the draw order.
//! - [`memory`]: which titled sections are open.
//! - [`paint`]: the paint model and the gradient editor's data; [`Panel::picker`] is the colour row's open picker,
//!   which commits each chosen paint as one edit ([`PaintEvent`]).
//! - [`Panel`]: the panel's own state (the field being edited and its gesture, pages, tabs) and [`Panel::update`], which
//!   turns an [`Event`] from the view into session calls and [`Effect`]s.
//!
//! The view model is rebuilt only when its key changes (the document, its revision, the frame on show, the selection,
//! the playhead, the view state, the section memory, the panel state, the facts shown) and never while a property
//! gesture of the active document is open: today the Inspector defers its refresh during a gesture and never reflows a
//! field being typed in. The refresh reads only what the session holds ready (`Document::frame_records_ready` and
//! friends): the frame on show, the document's views and the selection's bounds, when they need evaluating, come from
//! [`crate::facts`]; until they land the panel is pending (its last model, values cleared and controls disabled), and
//! a fact is shown only under its complete current key.

/// The Background dialog (`background-style`).
#[cfg(feature = "engine")]
pub mod background;
#[cfg(feature = "engine")]
pub mod contexts;
#[cfg(feature = "engine")]
pub mod facts;
#[cfg(feature = "engine")]
pub mod memory;
#[cfg(feature = "engine")]
pub mod monitor;
pub mod model;
pub mod order;
pub mod paint;
pub mod property;
pub mod quick;

use std::sync::Arc;

#[cfg(feature = "engine")]
use styk_doc::{Obj, Value};

#[cfg(feature = "engine")]
use crate::answers::{self, Session};
#[cfg(feature = "engine")]
use crate::app::Lifecycle;
#[cfg(feature = "engine")]
use crate::commands::{Effect, Notice, Severity};
#[cfg(feature = "engine")]
use crate::documents::{DocumentId, Documents, JobId};
#[cfg(feature = "engine")]
use crate::facts::{Facts, FactsKey};
#[cfg(feature = "engine")]
use crate::frames::FrameDocument;
#[cfg(feature = "engine")]
use crate::i18n::{Msg, Presentation};
#[cfg(feature = "engine")]
use crate::number::{NumberEdit, Range as FieldRange, Settled, StepKeys};
#[cfg(feature = "engine")]
use crate::range::Range;
#[cfg(feature = "engine")]
use crate::view_state::ViewState;
#[cfg(feature = "engine")]
use memory::SectionMemory;
use model::{Choice, ColorTarget, PanelAction, Segments, TextKey, Toggle};
#[cfg(feature = "engine")]
use model::{Inspector, OrderDirection, Pager, RenameTarget};
#[cfg(feature = "engine")]
use order::DrawKind;
#[cfg(feature = "engine")]
use property::Gesture;
use property::PropertyKey;
#[cfg(not(feature = "engine"))]
use crate::{i18n::Msg, number::StepKeys};

/// What a number field reports (the scrub label's events and the input's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scrub {
    Begin,
    Delta { dx: f64, keys: StepKeys },
    End,
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldEvent {
    Focus,
    Blur,
    Input(String),
    Enter,
    Escape,
    Scrub(Scrub),
    /// An arrow key (+1 up, -1 down) with its modifiers; holding it repeats inside one gesture.
    KeyStep { direction: i32, keys: StepKeys },
    KeyEnd,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RenameEvent {
    Begin,
    Input(String),
    Commit,
    Cancel,
}

/// What a text row reports (its input's focus, typing and keys).
#[derive(Clone, Debug, PartialEq)]
pub enum TextEvent {
    Focus,
    Input(String),
    /// Enter commits what changed and keeps focus, as an input's `change` on Enter does.
    Enter,
    /// Escape puts the name back.
    Escape,
    /// Leaving the field commits what changed.
    Blur,
}

/// What the Properties panel's view sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Field(PropertyKey, FieldEvent),
    Toggle(Toggle, bool),
    Choose(Choice, Arc<str>),
    /// An arrow key on a closed select: the next (+1) or previous (-1) option that can be chosen.
    ChooseStep(Choice, i32),
    Section { id: &'static str, open: bool },
    Act(PanelAction),
    Segment(Segments, &'static str),
    Color(ColorTarget),
    Rename(RenameEvent),
    Text(TextKey, TextEvent),
    /// The colour picker opened by [`Event::Color`] ([`Panel::picker`]).
    Paint(PaintEvent),
    /// The layer move's Cancel ([`Panel::layer_move`]).
    CancelLayerMove,
    /// The Background dialog's ([`Panel::background`]).
    #[cfg(feature = "engine")]
    Background(background::Event),
}

/// The figures' move to another layer while it runs on the session's worker, as its progress dialog shows it (today's
/// `changeFigureLayer`: the dialog appears once the move has run 150 ms, with Cancel).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerMoveView {
    /// The dialog shows (the move has run 150 ms).
    pub dialog: bool,
    /// "Move figures to layer".
    pub title: Msg,
    /// "Preserving animation…".
    pub status: Msg,
}

/// How a layer move's job ended, as the documents host reports it.
#[cfg(feature = "engine")]
#[derive(Debug)]
pub enum MoveOutcome {
    /// The session answered: whether anything moved, or its refusal.
    Called(Result<Value, Msg>),
    Cancelled,
    Failed(Msg),
    /// The document changed under it: nothing to apply.
    Stale,
}

/// A layer move in flight: its job, where it began and what it moves to.
#[cfg(feature = "engine")]
#[derive(Clone, Debug)]
struct LayerMove {
    job: JobId,
    document: DocumentId,
    layer: Arc<str>,
    /// When it started (the core's injected clock), stamped right after the dispatch that began it.
    started: Option<u64>,
    dialog: bool,
    /// The person closed the dialog (Escape, its close button), or another dialog took over: the move is cancelled and
    /// its dialog never shows.
    dismissed: bool,
    /// The dialogs open on the overlay host when the move started (today's `changeFigureLayer` notes the dialog's
    /// content and the open dialogs): a dialog opened meanwhile takes over and the move stops.
    dialogs: Option<Vec<u64>>,
}

/// The focus targets of the layer move's dialog.
pub mod ids {
    use crate::focus::FocusId;
    const BASE: u64 = (1 << 39) + 0x200;
    /// The dialog's Cancel (focused as it opens).
    pub const CANCEL: FocusId = FocusId(BASE);
    /// The dialog's close button.
    pub const CLOSE: FocusId = FocusId(BASE + 1);
    /// The overlay host's animation key of the dialog's indeterminate progress bar (`Host::phase`).
    pub const PROGRESS: u64 = BASE + 0xff;
}

/// The dialogs open on the overlay host, by identity.
#[cfg(feature = "engine")]
fn open_dialogs(host: &crate::overlay::host::Host) -> Vec<u64> {
    host.stack().entries().iter().filter(|entry| entry.kind == crate::overlay::Kind::Dialog).map(|entry| entry.id).collect()
}

/// Today's `changeFigureLayer` shows its dialog when the move takes this long.
#[cfg(feature = "engine")]
const LAYER_DIALOG_MS: u64 = 150;

/// What the colour picker sends about the request it was opened for ([`PaintRequest::id`]).
#[derive(Clone, Debug, PartialEq)]
pub enum PaintEvent {
    /// A paint chosen (a release, a swatch, the hex field, a stop added): applied as one edit, every chosen frame
    /// with Edit together where today's row does so. The picker stays open; a refusal shows in [`PaintRequest::error`].
    Commit { request: u64, paint: paint::PaintSpec },
    /// The picker closed (Escape, a press outside, its close button).
    Close { request: u64 },
}

/// The open colour picker, as its view reads it: what it starts from and what it allows.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintRequest {
    /// This opening's identity: events naming another one change nothing.
    pub id: u64,
    pub target: ColorTarget,
    /// The paint it starts from.
    pub paint: paint::PaintSpec,
    /// Whether the Solid │ Gradient tabs show (`gradients`) and the opacity slider and field (`alpha`).
    pub gradients: bool,
    pub alpha: bool,
    /// The last commit's refusal, shown inline; the next commit that lands clears it.
    pub error: Option<Msg>,
}

/// Where the panel asks focus to go (the interface maps each to its focus target).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusRequest {
    /// The header's rename field, which takes focus as renaming begins.
    Rename,
    /// The header's name, where focus returns when renaming ends.
    TargetName,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraTab {
    #[default]
    Transform,
    Motion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectorPart {
    Segment,
    #[default]
    Slider,
}

/// The panel's own state that its view model depends on.
#[cfg(feature = "engine")]
#[derive(Clone, Debug, Default)]
pub struct PanelState {
    pub camera_tab: CameraTab,
    pub connector_part: ConnectorPart,
    pub palette_page: usize,
    pub fills_page: usize,
    /// The camera move chosen in Camera › Motion (its id); the first when none is or it is gone.
    pub motion: Option<Arc<str>>,
    /// Extend's "Next keys" (`None`: today's 1), and what its section shows besides: the keyframes after this frame and
    /// the message the last Extend left here (`crate::movieclips`).
    pub next_keys: Option<u32>,
    pub movieclip: (u32, Option<Msg>),
    version: u64,
}

/// The facts the model shows, as of the last refresh: only facts made for the state on show (document, revision,
/// playhead, selection); anything else is not shown, and the rows built from it are pending.
#[cfg(feature = "engine")]
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// The selection's bounds; `None` while none are ready for exactly this state.
    pub bounds: Option<[f64; 4]>,
    /// What the facts lane made of the one selected figure (its style overlay, its resolution, its palette rows) for
    /// exactly this state.
    pub subject: Option<Arc<crate::facts::Subject>>,
    /// One figure is selected and the lane's facts for this state have not landed: its rows wait.
    pub awaiting: bool,
    key: Option<FactsKey>,
    pub(crate) figures: Arc<std::collections::HashMap<u32, Arc<crate::engine::doc::Figure>>>,
}

/// The number field being edited: its model (typed text, the open gesture's value) and its session gesture.
#[cfg(feature = "engine")]
#[derive(Debug)]
struct Field {
    key: PropertyKey,
    edit: NumberEdit,
    gesture: Option<Gesture>,
    /// The input holds focus (a scrub does not focus it).
    focused: bool,
    /// Several figures with different values: leaving without an edit keeps "Mixed".
    mixed: bool,
}

/// What the view shows of the field being edited.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldView {
    pub key: PropertyKey,
    pub text: String,
    pub invalid: Option<Msg>,
}

/// The open colour picker and what it was opened on.
#[cfg(feature = "engine")]
#[derive(Clone, Debug)]
struct Picker {
    request: PaintRequest,
    document: DocumentId,
    /// The selection (uid, uids, joint), the playhead and the figure it was opened on: a commit that finds the ones its
    /// row checks changed is refused ("Selection changed, reopen the colour picker").
    selection: (Option<u32>, Vec<u32>, i64),
    tick: u64,
    figure: Option<u32>,
    guard: Option<Value>,
    /// The palette colour a swatch replaces, and its row as it was when the picker opened (today's captured `entry`).
    from: Option<String>,
    /// The palette row a swatch replaces, as the facts lane made it when the picker opened (today's captured `entry`).
    targets: Option<Value>,
    /// The figure colour and opacity last applied (`previous`, `previousOpacity`): an opacity-only change keeps the
    /// colours.
    previous: (String, f64),
}

/// The name being typed in the header (rename in place).
#[derive(Clone, Debug, PartialEq)]
pub struct RenameView {
    pub text: String,
}

/// Where a name is being typed.
#[cfg(feature = "engine")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NamePlace {
    Header,
    Text(TextKey),
}

/// What a name renames, fixed when typing began.
#[cfg(feature = "engine")]
#[derive(Clone, Debug, PartialEq)]
enum NameTarget {
    /// The selected figure's definition (`updateFigureStyle({name})`).
    Figure,
    /// A layer, by its id (`renameLayer(id, name)`).
    Layer(Arc<str>),
    /// The selected movieclip's definition (`renameMovieclip(name)`).
    Movieclip,
}

/// A name being typed, in the header or in a text row. It keeps the document and the target it began on, so whatever
/// ends it (Enter, leaving the field, a command, another document becoming active) settles it there, as the input's
/// `change` event does today when it loses focus.
#[cfg(feature = "engine")]
#[derive(Clone, Debug)]
struct NameDraft {
    document: DocumentId,
    target: NameTarget,
    place: NamePlace,
    original: String,
    text: String,
    max_chars: Option<usize>,
}

#[cfg(feature = "engine")]
#[derive(Clone, Debug, PartialEq)]
struct Key {
    document: DocumentId,
    revision: u64,
    frame: Value,
    selection: (Option<u32>, Vec<u32>, i64),
    tick: u64,
    view: u64,
    memory: u64,
    panel: u64,
    facts: Option<FactsKey>,
    paste: bool,
    building: bool,
}

/// The Properties panel.
#[cfg(feature = "engine")]
#[derive(Debug, Default)]
pub struct Panel {
    state: PanelState,
    memory: SectionMemory,
    field: Option<Field>,
    name: Option<NameDraft>,
    picker: Option<Picker>,
    retired_picker: Option<Picker>,
    paint_job: Option<(JobId, u64)>,
    paint_queue: std::collections::VecDeque<(u64, paint::PaintSpec, ViewState)>,
    close_picker: bool,
    /// The paint each colour row's picker opens with, made with the model.
    pickers: Vec<(ColorTarget, contexts::Picked)>,
    layer_move: Option<LayerMove>,
    /// The overlay the layer move's dialog is, while it is open on the host.
    layer_dialog: Option<u64>,
    /// The last picker request's id.
    requests: u64,
    hinted: bool,
    model: Option<Arc<Inspector>>,
    key: Option<Key>,
    shown: Shown,
    /// The frame on show or the views are being made on a worker: the model is the pending copy of the last one.
    pending: bool,
    /// How many times the model was built (tests and the timing read it).
    pub builds: u64,
    /// Build's whole-branch scope: a part's colour and draw order edits reach its descendants (`builderStyleTargets`).
    branch_scope: bool,
    /// The section memory's version and the setting's value as last taken or saved ([`Panel::sync_memory`]).
    memory_seen: Option<(u64, Value)>,
    /// The Background dialog, while it is open.
    background: Option<background::Dialog>,
    /// Build is open: a part shows its Rig sections.
    building: bool,
}

/// A refusal of the documents host as the person reads it.
#[cfg(feature = "engine")]
pub fn host_refusal(error: &crate::documents::HostError) -> Msg {
    use crate::documents::HostError;
    match error {
        HostError::Documents(error) => Msg::owned(error.message_key().to_owned()),
        HostError::Edit(error) => crate::commands::refusal(error),
        other => Msg::new("native.inspector.layerMoveFailed").with("detail", other.to_string()),
    }
}

#[cfg(feature = "engine")]
fn warn(message: Msg) -> Effect {
    Effect::Notice(Notice { message, severity: Severity::Warning })
}

#[cfg(feature = "engine")]
fn object(pairs: &[(&str, Value)]) -> Value {
    let mut obj = Obj::new();
    for (key, value) in pairs {
        obj.set(key, value.clone());
    }
    Value::object(obj)
}

#[cfg(feature = "engine")]
impl Lifecycle for Panel {
    fn finish(&mut self, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>) {
        Panel::finish(self, documents, session, effects);
    }
}

#[cfg(feature = "engine")]
impl Panel {
    pub fn new(memory: SectionMemory) -> Panel {
        Panel { memory, ..Panel::default() }
    }

    pub fn memory(&self) -> &SectionMemory {
        &self.memory
    }

    /// Keeps the open sections and the saved `inspectorSections` setting together (today's `inspectorSections`): the
    /// setting's value is taken when it changed by itself (its load at start), and after a person toggled a section the
    /// value to save comes back.
    pub fn sync_memory(&mut self, saved: &Value) -> Option<Value> {
        let version = self.memory.version();
        match &self.memory_seen {
            Some((seen, value)) if *seen == version && value == saved => None,
            Some((seen, _)) if *seen != version => {
                let mut kinds = Obj::new();
                for (kind, open) in self.memory.saved() {
                    kinds.set(kind, Value::array(open.iter().map(|id| Value::str(id)).collect()));
                }
                let value = Value::object(kinds);
                self.memory_seen = Some((version, value.clone()));
                Some(value)
            }
            _ => {
                let lists = saved.as_obj().map(|kinds| kinds.iter().map(|(kind, open)| {
                    (kind.to_string(), open.elements().map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()).unwrap_or_default())
                }).collect::<Vec<(String, Vec<String>)>>()).unwrap_or_default();
                self.memory = SectionMemory::from_saved(lists);
                self.memory_seen = Some((self.memory.version(), saved.clone()));
                self.bump();
                None
            }
        }
    }

    /// The current view model (as of the last [`Panel::refresh`]).
    pub fn model(&self) -> Option<&Arc<Inspector>> {
        self.model.as_ref()
    }

    /// The evaluated instance (style overlays included) of the selected figure `uid`, from the facts the worker made for
    /// exactly this document, lineage, revision, playhead and selection (the reconciled facts lane); `None` while they are
    /// pending or were made for another state. Reading it is a key comparison: nothing is evaluated or scanned.
    pub fn instance_of(&self, document: &crate::documents::Document, uid: u32) -> Option<&Arc<crate::engine::doc::Figure>> {
        let shown = self.shown.key.as_ref()?;
        if shown.document != document.id().get() || shown.lineage != document.lineage()
            || shown.revision != document.revision() || shown.tick != facts::tick(document).to_bits()
            || shown.uids.as_ref() != facts::subjects(document) { return None; }
        self.shown.figures.get(&uid)
    }

    /// The facts the model shows.
    pub fn shown(&self) -> &Shown {
        &self.shown
    }

    /// Whether the panel waits for the frame on show or the document's views from a worker.
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The field being edited, as the view shows it.
    pub fn field(&self) -> Option<FieldView> {
        let field = self.field.as_ref()?;
        let text = if field.mixed && !field.edit.gesture_open() { String::new() } else { field.edit.text() };
        let invalid = field.edit.invalid().map(|invalid| match invalid {
            crate::number::Invalid::NotANumber => Msg::new("propertyControls.enterAFiniteNumber"),
            crate::number::Invalid::OutOfRange(range) => Msg::new("propertyControls.enterValueBetween").with("min", range.min).with("max", range.max),
        });
        Some(FieldView { key: field.key, text, invalid })
    }

    /// The header's name while it is renamed in place.
    pub fn rename(&self) -> Option<RenameView> {
        self.name.as_ref().filter(|draft| draft.place == NamePlace::Header).map(|draft| RenameView { text: draft.text.clone() })
    }

    /// The text row being typed in and its text.
    pub fn text_draft(&self) -> Option<(TextKey, String)> {
        let draft = self.name.as_ref()?;
        match draft.place {
            NamePlace::Text(key) => Some((key, draft.text.clone())),
            NamePlace::Header => None,
        }
    }

    /// What the facts lane made of the one selected figure, when it is for the state now.
    fn subject(&self, document: &crate::documents::Document) -> Option<&crate::facts::Subject> {
        let key = FactsKey::new(document.id().get(), document.lineage(), document.revision(), facts::tick(document), facts::subjects(document));
        (self.shown.key.as_ref() == Some(&key)).then_some(self.shown.subject.as_deref()).flatten()
    }

    fn reusable_subject(&self, document: &crate::documents::Document, frame: &Value) -> Option<&crate::facts::Subject> {
        let subject = self.shown.subject.as_deref()?;
        let selection = facts::selection(document);
        if selection.uid != Some(subject.uid) || (!selection.uids.is_empty() && selection.uids.as_slice() != [subject.uid]) { return None; }
        let key = self.shown.key.as_ref()?;
        if key.document != document.id().get() || key.lineage != document.lineage() || key.tick != facts::tick(document).to_bits() { return None; }
        let slot = subject.object.get("object_slot")?.as_f64()? as usize;
        let current = frame.get("objects")?.item(slot)?;
        if current.get("unique_id") != subject.object.get("unique_id") || current.get("figure_type_id") != subject.object.get("figure_type_id") { return None; }
        let definition = document.figure_ready(subject.figure)?;
        let handle = usize::try_from(facts::selection(document).joint).ok().and_then(|index| definition.segments.get(index)).map(|segment| segment.id);
        if !facts::same_appearance(&subject.object, &current, handle) { return None; }
        let figure = self.shown.figures.get(&subject.uid)?;
        if !Arc::ptr_eq(figure.base.as_ref().unwrap_or(figure), &definition) { return None; }
        Some(subject)
    }

    /// The open colour picker's request.
    pub fn layer_move(&self) -> Option<LayerMoveView> {
        self.layer_move.as_ref().map(|moving| LayerMoveView { dialog: moving.dialog, title: Msg::new("inspectorView.moveFiguresToLayer"), status: Msg::new("app.preservingAnimation") })
    }

    /// The layer move's dialog while it is open: its overlay and what it shows.
    pub fn layer_dialog(&self) -> Option<(u64, LayerMoveView)> {
        Some((self.layer_dialog?, self.layer_move()?))
    }

    /// Keeps the layer move's dialog in line with the move, on the overlay host (as recovery's dialogs are): it opens
    /// once the move has run 150 ms, with Cancel focused; it closes when the move ends, and focus returns where it
    /// was; a dialog the host closed (Escape, its close button) cancels the move, as today's dialog's `close` did.
    pub(crate) fn sync_dialog(&mut self, documents: &mut Documents, host: &mut crate::overlay::host::Host, focus: &mut crate::focus::FocusState) -> Vec<Effect> {
        use crate::focus::{FocusArea, FocusTarget, TargetKind};
        use crate::overlay::host::dialogs;
        struct Animation;
        impl Animation {
            fn start(id: u64) -> crate::overlay::host::Event {
                crate::overlay::host::Event::Animate { id, kind: Some(crate::overlay::host::Animation::Progress) }
            }
            fn stop(id: u64) -> crate::overlay::host::Event {
                crate::overlay::host::Event::Animate { id, kind: None }
            }
        }
        let mut effects = Vec::new();
        // A dialog opened since the move started takes over (`changeFigureLayer` aborts): the move is cancelled by its
        // own job, nothing is edited, and its dialog never shows over the newer one.
        if let Some(moving) = self.layer_move.as_mut()
            && !moving.dismissed
            && let Some(before) = &moving.dialogs
            && open_dialogs(host).iter().any(|id| !before.contains(id) && Some(*id) != self.layer_dialog)
        {
            moving.dismissed = true;
            // A refused cancel (the move already ended) leaves its completion to report.
            let _ = documents.dispatch(crate::documents::Request::Cancel(moving.job));
        }
        match (self.layer_move.as_mut(), self.layer_dialog) {
            (Some(moving), None) if moving.dialog && !moving.dismissed => {
                let targets = vec![FocusTarget::new(ids::CANCEL.0, FocusArea::Panels, TargetKind::Control), FocusTarget::new(ids::CLOSE.0, FocusArea::Panels, TargetKind::Control)];
                let (overlay, opened) = dialogs::open(host, focus, targets, ids::CANCEL);
                self.layer_dialog = overlay;
                effects.extend(opened);
                // Today's indeterminate <progress> sweeps while the move runs: a loop the host times.
                let now = host.now();
                effects.extend(dialogs::carry(host.event(Animation::start(ids::PROGRESS), focus, now)));
            }
            (Some(moving), Some(overlay)) if !dialogs::is_open(host, overlay) => {
                self.layer_dialog = None;
                let now = host.now();
                effects.extend(dialogs::carry(host.event(Animation::stop(ids::PROGRESS), focus, now)));
                moving.dismissed = true;
                // A refused cancel (the move already ended) leaves its completion to report.
                let _ = documents.dispatch(crate::documents::Request::Cancel(moving.job));
            }
            (None, Some(overlay)) => {
                self.layer_dialog = None;
                let now = host.now();
                effects.extend(dialogs::carry(host.event(Animation::stop(ids::PROGRESS), focus, now)));
                if dialogs::is_open(host, overlay) {
                    effects.extend(dialogs::close(host, focus, overlay));
                }
            }
            _ => {}
        }
        effects
    }

    /// Whether `job` is this panel's layer move.
    pub fn owns(&self, job: JobId) -> bool {
        self.layer_move.as_ref().is_some_and(|moving| moving.job == job) || self.paint_job.is_some_and(|(painting, _)| painting == job)
    }

    /// Stamps a move that began in the last dispatch with the core's clock.
    pub fn stamp(&mut self, now: u64, host: &crate::overlay::host::Host) {
        if let Some(moving) = self.layer_move.as_mut().filter(|moving| moving.started.is_none()) {
            moving.started = Some(now);
            moving.dialogs = Some(open_dialogs(host));
        }
    }

    /// The time the move's dialog is due, while it is not shown yet.
    pub fn deadline(&self) -> Option<u64> {
        self.layer_move.as_ref().filter(|moving| !moving.dialog).and_then(|moving| moving.started).map(|started| started.saturating_add(LAYER_DIALOG_MS))
    }

    /// The clock moved: the dialog shows once the move has run long enough.
    pub fn tick(&mut self, now: u64) {
        if let Some(moving) = self.layer_move.as_mut()
            && moving.started.is_some_and(|started| now >= started.saturating_add(LAYER_DIALOG_MS))
        {
            moving.dialog = true;
        }
    }

    /// The layer move's job ended. On success the layer becomes the active one and its track is selected
    /// (`setActiveLayer`, `selectTrack`); a cancel says so; a refusal or failure is reported.
    pub fn layer_moved(&mut self, documents: &mut Documents, view: &mut ViewState, session: &mut Session, job: JobId, outcome: MoveOutcome) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some((_, request)) = self.paint_job.take_if(|(painting, _)| *painting == job) {
            let result = match outcome {
                MoveOutcome::Called(result) => result,
                MoveOutcome::Failed(message) => Err(message),
                MoveOutcome::Cancelled | MoveOutcome::Stale => Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")),
            };
            if let Some(picker) = self.picker.as_mut().filter(|picker| picker.request.id == request) {
                match result {
                    Ok(answer) => { picker.guard = answer.get("guard").cloned().or_else(|| picker.guard.clone()); picker.request.error = None; }
                    Err(message) => { picker.request.error = Some(message); self.paint_queue.clear(); }
                }
            }
            effects.push(Effect::RequestFrame);
            if let Some((request, paint, accepted_view)) = self.paint_queue.pop_front() {
                self.paint_event(documents, &accepted_view, session, PaintEvent::Commit { request, paint }, &mut effects);
            } else if self.close_picker { self.dismiss_picker(); }
            return effects;
        }
        let Some(moving) = self.layer_move.take_if(|moving| moving.job == job) else { return effects };
        match outcome {
            MoveOutcome::Called(Ok(changed)) => {
                if changed.truthy() && documents.active().is_some_and(|document| document.id() == moving.document) {
                    match answers::call(documents, moving.document, "setActiveLayer", &[Value::str(&moving.layer)], session) {
                        Ok(_) => view.set_layers(vec![moving.layer.to_string()]),
                        Err(message) => effects.push(warn(message)),
                    }
                }
                effects.push(Effect::RequestFrame);
            }
            MoveOutcome::Called(Err(message)) | MoveOutcome::Failed(message) => effects.push(warn(message)),
            MoveOutcome::Cancelled => effects.push(warn(Msg::new("app.layerChangeCancelled"))),
            MoveOutcome::Stale => {}
        }
        effects
    }

    /// Starts moving the selected figures to `layer` on the session's worker (one history entry when it lands).
    fn move_to_layer(&mut self, documents: &mut Documents, id: DocumentId, layer: Arc<str>) -> Result<(), Msg> {
        use crate::documents::{DocumentsError, Effect as DocumentEffect, HostError, Request};
        if self.layer_move.is_some() {
            return Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst"));
        }
        let uids = documents.get(id).map(|document| facts::selection(document).uids.iter().map(|uid| Value::Num(f64::from(*uid))).collect()).unwrap_or_default();
        let request = Request::Call { document: id, method: "assignFiguresToLayer".into(), args: vec![Value::array(uids), Value::str(&layer)], view: Value::Null };
        match documents.dispatch(request) {
            Ok(DocumentEffect::Started(job)) => {
                self.layer_move = Some(LayerMove { job, document: id, layer, started: None, dialog: false, dismissed: false, dialogs: None });
                Ok(())
            }
            // Admission refused it (another job runs): the person is told, nothing is half done.
            Err((HostError::Documents(DocumentsError::Busy), _)) => Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")),
            Err((error, _)) => Err(host_refusal(&error)),
            Ok(_) => Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")),
        }
    }

    /// Build's whole-branch scope, which a part's colour and draw order edits follow.
    pub fn set_branch_scope(&mut self, on: bool) {
        self.branch_scope = on;
    }

    /// Extend's "Next keys" for the selected movieclip.
    pub fn next_keys(&self) -> u32 { self.state.next_keys.unwrap_or(1) }

    /// What the movieclip's Extend section shows besides its count: the keyframes after this frame and the last Extend's
    /// message here (the core sets them before each refresh).
    pub fn set_movieclip(&mut self, later: u32, message: Option<Msg>) {
        if self.state.movieclip != (later, message.clone()) {
            self.state.movieclip = (later, message);
            self.bump();
        }
    }

    fn set_next_keys(&mut self, count: f64) {
        if !count.is_finite() { return; }
        let count = count.round().clamp(1.0, 1_000_000.0) as u32;
        if self.state.next_keys != Some(count) {
            self.state.next_keys = Some(count);
            self.bump();
        }
    }

    /// Build is open (a part shows its Rig sections).
    pub fn set_building(&mut self, on: bool) {
        self.building = on;
    }

    pub fn painting(&self) -> bool { self.paint_job.is_some() || !self.paint_queue.is_empty() }

    pub fn picker(&self) -> Option<&PaintRequest> {
        if self.close_picker { return None; }
        self.picker.as_ref().map(|picker| &picker.request)
    }

    fn dismiss_picker(&mut self) {
        if self.retired_picker.is_none() {
            self.retired_picker = self.picker.take();
            self.close_picker = false;
        } else { self.close_picker = true; }
    }

    fn retire_picker(&mut self, facts: &mut Facts) {
        if self.retired_picker.is_some() && facts.can_retire() {
            assert!(facts.retire(Box::new(self.retired_picker.take())).is_ok());
        }
        if self.close_picker && self.paint_job.is_none() { self.dismiss_picker(); }
    }

    /// Whether a property gesture is open.
    pub fn gesture_open(&self) -> bool {
        self.field.as_ref().is_some_and(|field| field.gesture.is_some())
    }

    fn bump(&mut self) {
        self.state.version = self.state.version.wrapping_add(1);
    }

    /// Takes what the facts lane made and asks it for what the active document's state needs: the frame on show and the
    /// views when the session lacks them (`ready` false), and the bounds of two or more selected figures. A landed
    /// evaluation is adopted by the document it was made for while it is still at that revision. Never waits.
    fn facts(&mut self, documents: &Documents, facts: Option<&mut Facts>, source: Option<Arc<dyn FrameDocument>>) {
        let Some(document) = documents.active() else {
            if let Some(facts) = facts { facts.withdraw(); self.retire_picker(facts); self.retire_shown(facts); }
            return;
        };
        let selection = facts::selection(document);
        // The figures the facts are for: the selection, or the one figure a selected joint belongs to.
        let subjects = facts::subjects(document);
        let Some(facts) = facts else {
            // No lane: nothing waits for one (the definitions show).
            self.shown = Shown::default();
            return;
        };
        self.retire_picker(facts);
        let key = FactsKey::new(document.id().get(), document.lineage(), document.revision(), facts::tick(document), subjects);
        // Take what landed first. An unpublished key waits for its publication receipt.
        if let Some(landed) = facts.latest()
            && landed.key.document == key.document && landed.key.lineage == key.lineage
            && let Some((views, frame)) = &landed.evaluation
        {
            document.adopt_evaluation(landed.key.revision, views.clone(), f64::from_bits(landed.key.tick), frame.clone());
        }
        let ready = document.frame_records_ready().is_some();
        let measure = selection.uids.len() > 1;
        let asked = (!ready || !subjects.is_empty()) && source.is_some();
        if asked && let Some(source) = source {
            let publication = source.publication_receipt().or_else(|| documents.published().map(|(_, _, generation)| generation));
            facts.request(key.clone(), source, facts::records(document).clone(), publication);
        }
        if !asked { facts.withdraw(); }
        facts.flush();
        if self.shown.key.as_ref() == Some(&key) && let Some(landed) = facts.ready().filter(|landed| landed.key == key) {
            if self.shown.awaiting { self.key = None; }
            self.shown.awaiting = false;
            self.shown.bounds = landed.bounds.filter(|_| measure);
            return;
        }
        if !facts.ready().is_some_and(|landed| landed.key == key)
            && self.shown.key.as_ref().is_some_and(|old| old.document == key.document && old.lineage == key.lineage && old.tick == key.tick && old.uids == key.uids) {
            self.shown.awaiting = asked;
            self.shown.bounds = None;
            return;
        }
        if !self.retire_shown(facts) { self.shown.awaiting = asked; self.shown.bounds = None; return; }
        // A fact is shown only for exactly this state; otherwise nothing is, and its rows are pending.
        self.shown = match facts.ready() {
            Some(landed) if landed.key == key => Shown { bounds: landed.bounds.filter(|_| measure), subject: landed.subject.clone(), figures: landed.figures.clone(), awaiting: false, key: Some(landed.key.clone()) },
            _ => Shown { awaiting: !subjects.is_empty() && asked, ..Shown::default() },
        };
    }

    fn retire_shown(&mut self, facts: &mut Facts) -> bool {
        if self.shown.subject.is_none() && self.shown.figures.is_empty() { return true; }
        if !facts.can_retire() { return false; }
        let old = std::mem::take(&mut self.shown);
        // can_retire and retire run without intervening admission on this owner.
        assert!(facts.retire(Box::new(old)).is_ok());
        true
    }

    pub(crate) fn retire_final(&mut self, facts: &mut Facts) {
        facts.retire_final(Box::new((std::mem::take(&mut self.shown), self.picker.take(), self.retired_picker.take())));
    }

    /// Rebuilds the view model if anything it is built from changed. It reads only what the session holds ready and
    /// never evaluates, converts or measures (D7): until the frame on show and the views are ready the model is the
    /// pending copy of the last one.
    pub fn refresh(&mut self, documents: &mut Documents, view: &ViewState, facts: Option<&mut Facts>, source: Option<Arc<dyn FrameDocument>>, session: &mut Session) {
        self.sync_background(documents);
        let active = documents.active().map(|document| document.id());
        // A field whose gesture belongs to a document that is no longer active (a switch that bypassed the lifecycle, a
        // closed tab) is abandoned on its own document before anything is deferred.
        let orphaned = self.field.as_ref().and_then(|field| field.gesture.as_ref()).is_some_and(|gesture| Some(gesture.document) != active);
        if orphaned && let Some(gesture) = self.field.take().and_then(|field| field.gesture) {
            gesture.cancel(documents, session);
        }
        if self.key.as_ref().map(|key| key.document) != active {
            // The lifecycle settles a name before another document becomes active; one left here belongs to a document
            // that went away.
            if self.name.as_ref().is_some_and(|draft| Some(draft.document) != active) {
                self.name = None;
            }
            if self.field.as_ref().is_some_and(|field| field.gesture.is_none()) {
                self.field = None;
            }
        }
        // A picker belongs to the document it was opened on.
        if self.picker.as_ref().is_some_and(|picker| Some(picker.document) != active) {
            self.dismiss_picker();
            self.paint_queue.clear();
            if let Some((job, _)) = self.paint_job { let _ = documents.dispatch(crate::documents::Request::Cancel(job)); }
        }
        if self.gesture_open() && self.model.is_some() {
            return;
        }
        // A session that is busy (an open or a save in progress) keeps the model it had.
        if self.model.is_some() && documents.active().is_some_and(|document| document.view().is_err()) {
            return;
        }
        self.facts(documents, facts, source);
        let Some(document) = documents.active() else {
            self.model = None;
            self.key = None;
            self.pending = false;
            return;
        };
        let instances_ready = !self.shown.awaiting;
        let Some(frame) = document.frame_records_ready() else {
            // Not ready: the facts lane makes them; nothing is evaluated here.
            if !self.pending {
                self.model = self.model.as_deref().map(|model| Arc::new(contexts::pending(model)));
                self.pending = true;
            }
            self.key = None;
            return;
        };
        // Selection context is available before instance facts. Show its current layout immediately,
        // with pending controls, instead of leaving the previous figure's layout on show.
        self.pending = !instances_ready;
        let selection = facts::selection(document);
        let key = Key {
            document: document.id(),
            revision: document.revision(),
            frame: frame.clone(),
            selection: (selection.uid, selection.uids.clone(), selection.joint),
            tick: facts::tick(document).to_bits(),
            view: view.version(),
            memory: self.memory.version(),
            panel: self.state.version,
            facts: self.shown.key.clone(),
            paste: crate::camera_actions::can_paste(documents),
            building: self.building,
        };
        let same = self.key.as_ref().is_some_and(|old| old.frame.same_node(&key.frame) && Key { frame: Value::Null, ..old.clone() } == Key { frame: Value::Null, ..key.clone() });
        if same && self.model.is_some() {
            return;
        }
        let (built, pickers) = contexts::build(document, &frame, &contexts::Inputs { view, memory: &self.memory, panel: &self.state, shown: &self.shown, can_paste: key.paste, building: self.building });
        let built = if self.shown.awaiting && self.reusable_subject(document, &frame).is_none() { contexts::pending_derived(&built) } else { built };
        for section in &built.sections {
            if section.place == model::Place::Titled && !section.auto {
                self.memory.rule_released(built.kind.id(), section.id);
            }
        }
        self.builds += 1;
        self.pickers = pickers;
        if self.model.as_deref() != Some(&built) {
            self.model = Some(Arc::new(built));
        }
        self.key = Some(key);
    }

    fn row(&self, key: PropertyKey) -> Option<&model::NumberRow> {
        self.model.as_ref()?.number(key)
    }

    /// Ends the field's session gesture with the field model's outcome: a commit is one history entry; anything else,
    /// and any refusal, cancels the session's gesture explicitly before the panel lets go of it.
    fn settle(&mut self, documents: &mut Documents, session: &mut Session, settled: Settled, effects: &mut Vec<Effect>) {
        let Some(field) = self.field.as_mut() else { return };
        let Some(gesture) = field.gesture.take() else { return };
        match settled {
            Settled::Committed(value) => {
                let initial = gesture.initial;
                match gesture.commit(documents, value, session) {
                    Ok(true) => effects.push(Effect::RequestFrame),
                    Ok(false) => {}
                    Err(message) => {
                        field.edit.set_value(initial);
                        effects.push(warn(message));
                        effects.push(Effect::RequestFrame);
                    }
                }
            }
            Settled::Cancelled(_) | Settled::Unchanged => {
                gesture.cancel(documents, session);
                effects.push(Effect::RequestFrame);
            }
        }
    }

    /// Opens the session gesture of the field when it has none yet (`_begin` runs on every input until one begins).
    fn ensure_gesture(&mut self, documents: &mut Documents, session: &mut Session, id: DocumentId, view: &ViewState, effects: &mut Vec<Effect>) -> bool {
        let Some(field) = self.field.as_mut() else { return false };
        if field.gesture.is_some() {
            return true;
        }
        let range = documents.get(id).and_then(|document| Range::of(view, document));
        match Gesture::begin(documents, id, field.key, field.edit.value(), range, self.state.motion.as_deref(), self.branch_scope, session) {
            Ok(gesture) => {
                field.gesture = Some(gesture);
                true
            }
            Err(message) => {
                effects.push(warn(message));
                false
            }
        }
    }

    fn preview(&mut self, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>) {
        let Some(field) = self.field.as_mut() else { return };
        let value = field.edit.value();
        let Some(gesture) = field.gesture.as_mut() else { return };
        match gesture.preview(documents, value, session) {
            Ok(true) => effects.push(Effect::RequestFrame),
            Ok(false) => {}
            Err(message) => {
                // A refused preview ends the gesture where it began (`assertCurrent` cancels; a bad value is refused).
                if let Some(gesture) = field.gesture.take() {
                    field.edit.set_value(gesture.initial);
                    gesture.cancel(documents, session);
                }
                effects.push(warn(message));
                effects.push(Effect::RequestFrame);
            }
        }
    }

    /// Makes `key` the field being edited, ending another field's gesture first (a second gesture commits the first).
    fn take_field(&mut self, documents: &mut Documents, session: &mut Session, key: PropertyKey, effects: &mut Vec<Effect>) -> bool {
        if self.field.as_ref().is_some_and(|field| field.key == key) {
            return true;
        }
        self.finish(documents, session, effects);
        let Some(row) = self.row(key) else { return false };
        if row.disabled || row.pending {
            return false;
        }
        let edit = NumberEdit::new(row.value, FieldRange { min: row.min, max: row.max }, 1.0, row.precision);
        self.field = Some(Field { key, edit, gesture: None, focused: false, mixed: row.mixed });
        true
    }

    /// Commits whatever the panel has open (`propertyControls.commit()` before another edit, a command, a tab switch):
    /// the number field's gesture, then a name being typed, on the document it began on.
    pub fn finish(&mut self, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>) {
        self.finish_field(documents, session, effects);
        if let Some(draft) = self.name.take() {
            Self::commit_name(documents, session, draft, effects);
        }
    }

    fn finish_field(&mut self, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>) {
        let Some(field) = self.field.as_mut() else { return };
        // Whichever of the field's gestures is open ends committed: typing (or a held key), else a scrub.
        let settled = match field.edit.blur() {
            Settled::Unchanged => field.edit.scrub_end(),
            other => other,
        };
        self.settle(documents, session, settled, effects);
        // A gesture the field model had already settled still has its session side to close.
        if let Some(gesture) = self.field.take().and_then(|field| field.gesture) {
            gesture.cancel(documents, session);
        }
    }

    /// Runs one event of the panel's view against the active document.
    pub fn update(&mut self, documents: &mut Documents, view: &mut ViewState, session: &mut Session, presentation: &Presentation, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        let Some(id) = documents.active().map(|document| document.id()) else { return effects };
        let event = match event {
            Event::ChooseStep(choice, step) => match self.stepped_choice(choice, step) {
                Some(value) => Event::Choose(choice, value),
                None => return effects,
            },
            other => other,
        };
        match event {
            Event::Field(key, event) => self.field_event(documents, session, view, id, key, event, &mut effects),
            Event::Toggle(toggle, on) => {
                self.finish(documents, session, &mut effects);
                let result = match toggle {
                    Toggle::ApplyRange => {
                        view.set_apply_range(on);
                        Ok(())
                    }
                    Toggle::StaticJoint => answers::call(documents, id, "updateBuilderSegmentStyle", &[object(&[("static", Value::Bool(on))]), object(&[("branch", Value::Bool(false))])], session).map(|_| ()),
                    Toggle::SecondaryColor => {
                        let gradient = if on { object(&[("color", Value::str("#ffffff"))]) } else { Value::Null };
                        answers::call(documents, id, "updateBuilderSegmentStyle", &[object(&[("gradient", gradient)]), object(&[("branch", Value::Bool(false))])], session).map(|_| ())
                    }
                    Toggle::BuilderBranch => Err(Msg::new("errors.engineOwner.notSupported")),
                    Toggle::IkEnabled | Toggle::IkPinned | Toggle::IkStretch => {
                        let field = match toggle {
                            Toggle::IkEnabled => "enabled",
                            Toggle::IkPinned => "pinned",
                            _ => "allowStretch",
                        };
                        answers::call(documents, id, "setNodeIK", &[object(&[(field, Value::Bool(on))])], session).map(|_| ())
                    }
                    Toggle::ParallaxEnabled | Toggle::ParallaxLinked => {
                        let layer = documents.get(id).and_then(|document| document.records().ok()).map(|records| facts::active_layer(records).to_string()).unwrap_or_default();
                        let field = if toggle == Toggle::ParallaxEnabled { "enabled" } else { "linked" };
                        answers::call(documents, id, "setLayerParallax", &[Value::str(&layer), object(&[(field, Value::Bool(on))])], session).map(|_| ())
                    }
                };
                Self::report(result, &mut effects);
            }
            Event::Choose(choice, value) => {
                self.finish(documents, session, &mut effects);
                let result = match choice {
                    Choice::SegmentShape => answers::call(documents, id, "convertSegment", &[Value::str(&value)], session).map(|_| ()),
                    // On the session's worker (today's `assignFiguresToLayerAsync`); [`Panel::layer_moved`] finishes it.
                    Choice::FigureLayer => self.move_to_layer(documents, id, value.clone()),
                    Choice::MovieclipMode => answers::call(documents, id, "setMovieclipPlayback", &[object(&[("mode", Value::str(&value))]), object(&[("allFrames", Value::Bool(true))])], session).map(|_| ()),
                    Choice::ParallaxPreset => {
                        let layer = documents.get(id).and_then(|document| document.records().ok()).map(|records| facts::active_layer(records).to_string()).unwrap_or_default();
                        match value.parse::<f64>() {
                            Ok(response) => answers::call(documents, id, "setLayerParallax", &[Value::str(&layer), object(&[("x", Value::Num(response)), ("y", Value::Num(response)), ("linked", Value::Bool(true)), ("enabled", Value::Bool(true))])], session).map(|_| ()),
                            Err(_) => Ok(()),
                        }
                    }
                };
                Self::report(result, &mut effects);
            }
            Event::Section { id: section, open } => {
                if let Some(model) = &self.model {
                    let auto = model.section(section).is_some_and(|section| section.auto);
                    self.memory.toggle(model.kind.id(), section, open, auto);
                }
            }
            Event::Act(action) => self.act(documents, session, id, action, &mut effects),
            Event::Segment(Segments::CameraTab, value) => {
                self.finish(documents, session, &mut effects);
                self.state.camera_tab = if value == "motion" { CameraTab::Motion } else { CameraTab::Transform };
                self.bump();
            }
            Event::Segment(Segments::IkBend, value) => {
                self.finish(documents, session, &mut effects);
                let direction = value.parse::<f64>().unwrap_or(0.0).clamp(-1.0, 1.0);
                Self::report(answers::call(documents, id, "setNodeIK", &[object(&[("bendDirection", Value::Num(direction))])], session).map(|_| ()), &mut effects);
            }
            Event::Segment(Segments::ConnectorPart, value) => {
                self.state.connector_part = if value == "segment" { ConnectorPart::Segment } else { ConnectorPart::Slider };
                self.bump();
            }
            Event::Color(target) => self.open_picker(documents, session, id, target, &mut effects),
            Event::Paint(event) => self.paint_event(documents, view, session, event, &mut effects),
            Event::CancelLayerMove => {
                if let Some(job) = self.layer_move.as_ref().map(|moving| moving.job) {
                    // A refused cancel (the job already ended) leaves its completion to report.
                    let _ = documents.dispatch(crate::documents::Request::Cancel(job));
                }
            }
            Event::Rename(event) => self.rename_event(documents, session, presentation, id, event, &mut effects),
            Event::Text(key, event) => self.text_event(documents, session, id, key, event, &mut effects),
            Event::ChooseStep(..) => {}
            Event::Background(event) => self.background_event(documents, session, presentation, event),
        }
        effects
    }

    /// The option an arrow key moves a select to, from the model's options: the next enabled one, none past the ends.
    fn stepped_choice(&self, choice: Choice, step: i32) -> Option<Arc<str>> {
        fn find(rows: &[model::Row], choice: Choice) -> Option<&model::SelectRow> {
            rows.iter().find_map(|row| match row {
                model::Row::Select(select) if select.choice == choice => Some(select),
                model::Row::Grid { rows, .. } | model::Row::Group { rows, .. } => find(rows, choice),
                _ => None,
            })
        }
        let model = self.model.as_ref()?;
        let select = model.sections.iter().find_map(|section| find(&section.rows, choice))?;
        if select.disabled {
            return None;
        }
        let enabled: Vec<&Arc<str>> = select.options.iter().filter(|option| !option.disabled).map(|option| &option.value).collect();
        let current = select.value.as_ref().and_then(|value| enabled.iter().position(|option| *option == value));
        let next = match current {
            Some(at) => at.checked_add_signed(step as isize).filter(|next| *next < enabled.len())?,
            None if step > 0 => 0,
            None => enabled.len().checked_sub(1)?,
        };
        Some(enabled[next].clone())
    }

    fn act(&mut self, documents: &mut Documents, session: &mut Session, id: DocumentId, action: PanelAction, effects: &mut Vec<Effect>) {
        match action {
            PanelAction::Page(pager, step) => {
                let page = match pager {
                    Pager::Palette => &mut self.state.palette_page,
                    Pager::Fills => &mut self.state.fills_page,
                };
                *page = page.saturating_add_signed(step as isize);
                self.bump();
            }
            PanelAction::MovieclipNextKeys(count) => self.set_next_keys(f64::from(count)),
            PanelAction::IkChain(length) => {
                self.finish(documents, session, effects);
                Self::report(answers::call(documents, id, "setNodeIK", &[object(&[("chainLength", Value::Num(f64::from(length.clamp(1, 256))))])], session).map(|_| ()), effects);
            }
            PanelAction::ParallaxReference => {
                self.finish(documents, session, effects);
                let Some(document) = documents.get(id) else { return };
                let layer = document.records().ok().map(|records| facts::active_layer(records).to_string()).unwrap_or_default();
                let [x, y, _, _] = document.frame_records().map(|frame| facts::camera(&frame)).unwrap_or([0.0, 0.0, 1.0, 0.0]);
                Self::report(answers::call(documents, id, "setLayerParallax", &[Value::str(&layer), object(&[("reference", object(&[("x", Value::Num(x)), ("y", Value::Num(y))]))])], session).map(|_| ()), effects);
            }
            PanelAction::MotionAdd(_) | PanelAction::MotionSelect(_) | PanelAction::MotionToggle(_) | PanelAction::MotionDuplicate | PanelAction::MotionDelete | PanelAction::MotionBake => {
                self.finish(documents, session, effects);
                let clips = documents.get(id).and_then(|document| document.records().ok()).map(contexts::motion_clips).unwrap_or_default();
                let chosen = contexts::chosen_motion(&clips, self.state.motion.as_deref());
                let clip_id = |at: usize| clips.get(at).and_then(|clip| clip.get("id")).cloned();
                let named = |value: &Value| value.as_str().map(Arc::from).or_else(|| value.get("id").and_then(Value::as_str).map(Arc::from));
                let result = match action {
                    PanelAction::MotionAdd(kind) => match contexts::MOTION_KINDS.get(usize::from(kind)) {
                        Some(kind) => answers::call_drawing(documents, id, "addCameraMotion", &[Value::str(kind), Value::object(styk_doc::Obj::new())], session).map(|added| self.state.motion = named(&added)),
                        None => Ok(()),
                    },
                    PanelAction::MotionSelect(at) => {
                        self.state.motion = clip_id(at as usize).as_ref().and_then(Value::as_str).map(Arc::from);
                        Ok(())
                    }
                    PanelAction::MotionToggle(at) => match clips.get(at as usize) {
                        Some(clip) => {
                            let on = clip.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                            answers::call(documents, id, "setCameraMotion", &[clip.get("id").cloned().unwrap_or(Value::Null), object(&[("enabled", Value::Bool(!on))])], session).map(|_| ())
                        }
                        None => Ok(()),
                    },
                    PanelAction::MotionDuplicate => match chosen.and_then(clip_id) {
                        Some(clip) => answers::call_drawing(documents, id, "duplicateCameraMotion", &[clip], session).map(|copy| self.state.motion = named(&copy)),
                        None => Ok(()),
                    },
                    PanelAction::MotionDelete => match chosen.and_then(clip_id) {
                        Some(clip) => {
                            self.state.motion = None;
                            answers::call(documents, id, "deleteCameraMotion", &[clip], session).map(|_| ())
                        }
                        None => Ok(()),
                    },
                    _ => answers::call(documents, id, "bakeCameraMotion", &[], session).map(|_| ()),
                };
                self.bump();
                Self::report(result, effects);
            }
            PanelAction::DeletePolygon(index) => {
                self.finish(documents, session, effects);
                Self::report(answers::call(documents, id, "removePolygon", &[Value::Num(f64::from(index))], session).map(|_| ()), effects);
            }
            PanelAction::Order { kind, index, direction } => {
                // `builder-order`: `moveBuilderOrder({kind, index}, direction, {branch})`, after the open edit finishes.
                self.finish(documents, session, effects);
                let kind = match kind {
                    DrawKind::Polygon => "polygon",
                    DrawKind::Segment => "segment",
                };
                let direction = match direction {
                    OrderDirection::Back => "back",
                    OrderDirection::Down => "down",
                    OrderDirection::Up => "up",
                    OrderDirection::Front => "front",
                };
                let target = object(&[("kind", Value::str(kind)), ("index", Value::Num(f64::from(index)))]);
                let result = answers::call(documents, id, "moveBuilderOrder", &[target, Value::str(direction), object(&[("branch", Value::Bool(self.branch_scope))])], session);
                Self::report(result.map(|_| ()), effects);
            }
        }
    }

    /// A colour row pressed: the open edit finishes and the picker opens on what the row shows (`installColorPickers`).
    fn open_picker(&mut self, documents: &mut Documents, session: &mut Session, id: DocumentId, target: ColorTarget, effects: &mut Vec<Effect>) {
        // Retained picker payloads have bounded admission until the lane reclaims them.
        if self.retired_picker.is_some() || self.close_picker || self.paint_job.is_some() { return; }
        // A pending panel's colours may be stale: none opens a picker (the swatches are disabled too).
        if self.pending && documents.active().and_then(|document| document.frame_records_ready().and_then(|frame| self.reusable_subject(document, &frame))).is_none() {
            return;
        }
        self.finish(documents, session, effects);
        let Some(document) = documents.get(id) else { return };
        // What the row's picker opens with was made with the model; a row whose target is gone opens nothing, as the
        // resolver's `false` did.
        let Some(picked) = self.pickers.iter().find(|(row, _)| *row == target).map(|(_, picked)| picked.clone()) else { return };
        let frame = document.frame_records_ready();
        let subject = self.subject(document).or_else(|| frame.as_ref().and_then(|frame| self.reusable_subject(document, frame)));
        // A palette swatch captures the lane's row of its colour (`targets: entry`); until it is ready, it opens nothing.
        let targets = match &picked.from {
            Some(from) => match subject.and_then(|subject| subject.palette.iter().find(|(color, _)| color == from)) {
                Some((_, row)) => Some(row.clone()),
                None => return,
            },
            None => None,
        };
        let figure = subject.map(|subject| subject.figure);
        let guard = if matches!(target, ColorTarget::Segment | ColorTarget::SegmentGradient) {
            let Some(subject) = subject else { return };
            let selected = facts::selection(document);
            let Some(handle) = subject.definition.get("segments").and_then(|segments| usize::try_from(selected.joint).ok().and_then(|joint| segments.item(joint))).and_then(|segment| segment.get("segment_id").cloned()) else { return };
            Some(object(&[("definition", subject.definition.clone()), ("handle", handle), ("uid", Value::Num(f64::from(subject.uid))), ("joint", Value::Num(selected.joint as f64)), ("tick", Value::Num(facts::tick(document)))]))
        } else { None };
        let selection = facts::selection(document);
        let first = picked.paint.stops.first().copied().unwrap_or(paint::Stop::new(0.0, [0, 0, 0], 1.0));
        self.requests += 1;
        self.dismiss_picker();
        self.close_picker = false;
        self.picker = Some(Picker {
            request: PaintRequest { id: self.requests, target, paint: picked.paint, gradients: picked.gradients, alpha: picked.alpha, error: None },
            document: id,
            selection: (selection.uid, selection.uids.clone(), selection.joint),
            tick: facts::tick(document).to_bits(),
            figure,
            guard,
            from: picked.from,
            targets,
            previous: (paint::hex(first.color), first.opacity),
        });
        effects.push(Effect::PickColor(target));
    }

    fn paint_event(&mut self, documents: &mut Documents, view: &ViewState, session: &mut Session, event: PaintEvent, effects: &mut Vec<Effect>) {
        match event {
            PaintEvent::Close { request } => {
                if self.picker.as_ref().is_some_and(|picker| picker.request.id == request) {
                    if self.paint_job.is_some() { self.close_picker = true; } else { self.dismiss_picker(); }
                }
            }
            PaintEvent::Commit { request, paint } => {
                // Only the open picker's own request applies; another one leaves it as it is.
                if !self.picker.as_ref().is_some_and(|picker| picker.request.id == request) {
                    return;
                }
                if self.paint_job.is_some() {
                    // Each release is a history entry; a bounded queue never coalesces accepted commits.
                    if self.paint_queue.len() < 32 { self.paint_queue.push_back((request, paint, view.clone())); }
                    else if let Some(picker) = self.picker.as_mut() { picker.request.error = Some(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")); }
                    return;
                }
                let Some(mut picker) = self.picker.take() else { return };
                // An open number or name edit ends first, as the inspector's change does today.
                self.finish(documents, session, effects);
                let figure = documents.get(picker.document).and_then(|document| self.subject(document)).map(|subject| subject.figure);
                match Self::apply_paint(documents, view, session, &mut picker, &paint, figure, self.branch_scope) {
                    Ok(job) => {
                        self.paint_job = job.map(|job| (job, request));
                        picker.request.error = None;
                        effects.push(Effect::RequestFrame);
                    }
                    Err(message) => picker.request.error = Some(message),
                }
                self.picker = Some(picker);
            }
        }
    }

    /// One picked paint applied to the picker's row: one session command, one history entry.
    /// `figure` is the selected figure's type as the facts lane made it for the state now (`None` until it lands).
    fn apply_paint(documents: &mut Documents, view: &ViewState, session: &mut Session, picker: &mut Picker, paint: &paint::PaintSpec, figure: Option<u32>, branch: bool) -> Result<Option<JobId>, Msg> {
        let paint = paint.normalize()?;
        let id = picker.document;
        let document = documents.get(id).ok_or_else(|| Msg::new("errors.editorSessions.thisProjectIsNoLongerOpen"))?;
        let selection = facts::selection(document);
        let now = (selection.uid, selection.uids.clone(), selection.joint);
        let tick = facts::tick(document).to_bits();
        // Each row checks what today's resolver checks before it applies (the figure, where both states' facts say).
        let figure_changed = matches!((figure, picker.figure), (Some(now), Some(then)) if now != then);
        let changed = match picker.request.target {
            ColorTarget::Palette(_) => now.0 != picker.selection.0 || figure_changed || tick != picker.tick,
            ColorTarget::Figure => tick != picker.tick || now.1 != picker.selection.1,
            ColorTarget::Segment | ColorTarget::SegmentGradient => tick != picker.tick || now.0 != picker.selection.0 || now.2 != picker.selection.2 || figure_changed,
            ColorTarget::Background | ColorTarget::Polygon(_) | ColorTarget::VfxPaint => false,
        };
        if changed {
            let key = if matches!(picker.request.target, ColorTarget::Palette(_)) { "errors.app.selectionChangedReopenThePalette" } else { "errors.app.selectionChangedReopenTheColorPicker" };
            return Err(Msg::new(key));
        }
        let range = Range::of(view, document).map(|range| range.value());
        let ranged = |pairs: &[(&str, Value)]| {
            let mut options = Obj::new();
            if let Some(range) = &range {
                options.set("indices", range.clone());
            }
            for (key, value) in pairs {
                options.set(key, value.clone());
            }
            Value::object(options)
        };
        let first = paint.stops[0];
        let rgb = Value::array(first.color.iter().map(|channel| Value::Num(*channel)).collect());
        let no_branch = object(&[("branch", Value::Bool(branch))]);
        let guard = picker.guard.clone().unwrap_or(Value::Null);
        let mut call = |method: &str, args: &[Value]| {
            if matches!(method, "updateBuilderSegmentStyle" | "replaceFigureColor") {
                use crate::documents::{Request, Effect as DocumentEffect};
                let request = Request::Call { document: id, method: "@inspectorPaint".into(), args: vec![Value::str(method), Value::array(args.to_vec()), guard.clone()], view: Value::Null };
                match documents.dispatch(request) {
                    Ok(DocumentEffect::Started(job)) => Ok(Some(job)),
                    Err((error, _)) => Err(host_refusal(&error)),
                    Ok(_) => Err(Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")),
                }
            } else { answers::call(documents, id, method, args, session).map(|_| None) }
        };
        match picker.request.target {
            // The VFX panel commits its own paints; the Inspector never holds such a request.
            ColorTarget::VfxPaint => Err(Msg::new("errors.app.selectionChangedReopenTheColorPicker")),
            ColorTarget::Background => {
                if paint.is_solid() {
                    let background = paint.background(None)?;
                    call("setSceneColor", &[background.get("color").cloned().unwrap_or(Value::Null), ranged(&[])])
                } else {
                    let background = paint.background(Some(&format!("{} gradient", paint.kind.id())))?;
                    call("importSceneBackground", &[background, ranged(&[])])
                }
            }
            ColorTarget::Figure => {
                let value = paint::hex(first.color);
                let (previous, previous_opacity) = &picker.previous;
                // An opacity-only change keeps each segment's own colour.
                let color = if &value == previous && first.opacity != *previous_opacity { Value::Null } else { Value::str(&value) };
                call("setFigureColor", &[color, ranged(&[("opacity", Value::Num(first.opacity))])])?;
                picker.previous = (value, first.opacity);
                Ok(None)
            }
            ColorTarget::Segment => call("updateBuilderSegmentStyle", &[object(&[("paint", paint.to_value())]), no_branch]),
            ColorTarget::SegmentGradient => call("updateBuilderSegmentStyle", &[object(&[("gradient", object(&[("color", Value::str(&paint::hex(first.color)))]))]), no_branch]),
            ColorTarget::Polygon(index) => call("updatePolygon", &[Value::Num(f64::from(index)), object(&[("color", rgb), ("opacity", Value::Num(first.opacity))])]),
            ColorTarget::Palette(_) => {
                // `replaceFigureColor(entry.color, color, {targets: entry, indices})`: every commit reaches the row captured
                // at open, whatever colour the previous commit left it.
                let (Some(from), Some(targets)) = (picker.from.clone(), picker.targets.clone()) else { return Err(Msg::new("errors.app.selectionChangedReopenThePalette")) };
                let mut options = Obj::new();
                options.set("targets", targets);
                if let Some(range) = &range {
                    options.set("indices", range.clone());
                }
                call("replaceFigureColor", &[Value::str(&from), rgb, Value::object(options)])
            }
        }
    }

    fn report(result: Result<(), Msg>, effects: &mut Vec<Effect>) {
        match result {
            Ok(()) => effects.push(Effect::RequestFrame),
            Err(message) => effects.push(warn(message)),
        }
    }

    /// Commits a name where it began: once, when it changed and is not blank (a blank name keeps the old one).
    fn commit_name(documents: &mut Documents, session: &mut Session, draft: NameDraft, effects: &mut Vec<Effect>) {
        let text = draft.text;
        if text.trim().is_empty() || text == draft.original || documents.get(draft.document).is_none() {
            return;
        }
        let result = match draft.target {
            NameTarget::Figure => answers::call(documents, draft.document, "updateFigureStyle", &[object(&[("name", Value::str(&text))])], session),
            NameTarget::Layer(layer) => answers::call(documents, draft.document, "renameLayer", &[Value::str(&layer), Value::str(&text)], session),
            NameTarget::Movieclip => answers::call(documents, draft.document, "renameMovieclip", &[Value::str(&text)], session),
        };
        Self::report(result.map(|_| ()), effects);
    }

    fn begin_name(&mut self, documents: &Documents, id: DocumentId, target: RenameTarget, place: NamePlace, original: String, max_chars: Option<usize>) {
        let target = match target {
            RenameTarget::Figure => NameTarget::Figure,
            RenameTarget::Layer => NameTarget::Layer(documents.get(id).map(|document| facts::active_layer(facts::records(document))).unwrap_or_else(|| Arc::from("layer-1"))),
            RenameTarget::Movieclip => NameTarget::Movieclip,
        };
        self.name = Some(NameDraft { document: id, target, place, text: original.clone(), original, max_chars });
    }

    fn type_name(&mut self, place: NamePlace, text: String) {
        if let Some(draft) = self.name.as_mut().filter(|draft| draft.place == place) {
            draft.text = match draft.max_chars {
                Some(limit) => text.chars().take(limit).collect(),
                None => text,
            };
        }
    }

    fn rename_event(&mut self, documents: &mut Documents, session: &mut Session, presentation: &Presentation, id: DocumentId, event: RenameEvent, effects: &mut Vec<Effect>) {
        let Some(rename) = self.model.as_ref().and_then(|model| model.target.rename.clone()) else {
            self.name = None;
            return;
        };
        let header = self.name.as_ref().is_some_and(|draft| draft.place == NamePlace::Header);
        match event {
            RenameEvent::Begin => {
                if header {
                    return;
                }
                self.finish(documents, session, effects);
                let original = self.model.as_ref().map(|model| presentation.label(&model.target.name)).unwrap_or_default();
                self.begin_name(documents, id, rename.target, NamePlace::Header, original, rename.max_chars);
                effects.push(Effect::Focus(FocusRequest::Rename));
            }
            RenameEvent::Input(text) => self.type_name(NamePlace::Header, text),
            RenameEvent::Cancel => {
                if header {
                    self.name = None;
                    effects.push(Effect::Focus(FocusRequest::TargetName));
                }
            }
            RenameEvent::Commit => {
                // Enter or leaving the field commits; a blank or unchanged name keeps the old one.
                if !header {
                    return;
                }
                effects.push(Effect::Focus(FocusRequest::TargetName));
                if let Some(draft) = self.name.take() {
                    Self::commit_name(documents, session, draft, effects);
                }
            }
        }
    }

    fn text_event(&mut self, documents: &mut Documents, session: &mut Session, id: DocumentId, key: TextKey, event: TextEvent, effects: &mut Vec<Effect>) {
        let place = NamePlace::Text(key);
        let typing = self.name.as_ref().is_some_and(|draft| draft.place == place);
        let begin = |panel: &mut Panel, documents: &mut Documents, session: &mut Session, effects: &mut Vec<Effect>| {
            panel.finish(documents, session, effects);
            let Some(row) = panel.model.as_ref().and_then(|model| model.text(key)).cloned() else { return };
            let target = match key {
                TextKey::LayerName => RenameTarget::Layer,
            };
            panel.begin_name(documents, id, target, place, row.value.to_string(), row.max_chars);
        };
        match event {
            TextEvent::Focus if !typing => begin(self, documents, session, effects),
            TextEvent::Input(text) => {
                if !typing {
                    begin(self, documents, session, effects);
                }
                self.type_name(place, text);
            }
            TextEvent::Enter | TextEvent::Blur if typing => {
                if let Some(draft) = self.name.take() {
                    Self::commit_name(documents, session, draft, effects);
                }
            }
            TextEvent::Escape if typing => self.name = None,
            TextEvent::Focus | TextEvent::Enter | TextEvent::Escape | TextEvent::Blur => {}
        }
    }

    #[allow(clippy::too_many_arguments)] // One field event, with the owners it reaches.
    fn field_event(&mut self, documents: &mut Documents, session: &mut Session, view: &ViewState, id: DocumentId, key: PropertyKey, event: FieldEvent, effects: &mut Vec<Effect>) {
        // Extend's count is the panel's own: typed or stepped, it never opens a session gesture.
        if key == PropertyKey::MovieclipNextKeys {
            match event {
                FieldEvent::Input(text) => if let Ok(count) = text.trim().parse::<f64>() && count.fract() == 0.0 { self.set_next_keys(count) },
                FieldEvent::KeyStep { direction, .. } => self.set_next_keys(f64::from(self.next_keys()) + f64::from(direction.signum())),
                FieldEvent::Enter => effects.push(Effect::Blur),
                _ => {}
            }
            return;
        }
        let editing = self.field.as_ref().is_some_and(|field| field.key == key);
        match event {
            FieldEvent::Focus => {
                if !self.take_field(documents, session, key, effects) {
                    return;
                }
                if !self.hinted {
                    self.hinted = true;
                    effects.push(Effect::ScrubHint(Msg::new("inspector.scrubHint")));
                }
                if let Some(field) = self.field.as_mut() {
                    field.focused = true;
                    field.edit.focus();
                }
                self.ensure_gesture(documents, session, id, view, effects);
            }
            FieldEvent::Blur if editing => {
                let Some(field) = self.field.as_mut() else { return };
                let settled = field.edit.blur();
                field.focused = false;
                // A scrub of the label owns the field until it ends.
                if field.edit.gesture_open() {
                    return;
                }
                self.settle(documents, session, settled, effects);
                self.field = None;
            }
            FieldEvent::Input(text) => {
                if !self.take_field(documents, session, key, effects) {
                    return;
                }
                // The session gesture begins from the value before this edit (`_typed` begins, then previews).
                let began = self.ensure_gesture(documents, session, id, view, effects);
                if let Some(field) = self.field.as_mut() {
                    field.mixed = false;
                    field.edit.input(text);
                    if field.edit.invalid().is_some() {
                        return;
                    }
                }
                if began {
                    self.preview(documents, session, effects);
                }
            }
            FieldEvent::Enter if editing => {
                if let Some(field) = self.field.as_mut() {
                    let settled = field.edit.enter();
                    self.settle(documents, session, settled, effects);
                }
                effects.push(Effect::Blur);
            }
            FieldEvent::Escape if editing => {
                if let Some(field) = self.field.as_mut() {
                    let settled = if field.focused { field.edit.escape() } else { field.edit.scrub_cancel() };
                    self.settle(documents, session, settled, effects);
                }
                if !self.field.as_ref().is_some_and(|field| field.focused) {
                    self.field = None;
                }
            }
            FieldEvent::Scrub(Scrub::Begin) => {
                if !self.take_field(documents, session, key, effects) {
                    return;
                }
                if let Some(field) = self.field.as_mut() {
                    // A press on the label commits the open input gesture and begins the scrub's.
                    let settled = field.edit.scrub_begin();
                    field.mixed = false;
                    self.settle(documents, session, settled, effects);
                }
                self.ensure_gesture(documents, session, id, view, effects);
            }
            FieldEvent::Scrub(Scrub::Delta { dx, keys }) if editing => {
                if let Some(field) = self.field.as_mut() {
                    field.edit.scrub_move(dx, keys);
                }
                self.preview(documents, session, effects);
            }
            FieldEvent::Scrub(Scrub::End | Scrub::Cancel) | FieldEvent::KeyEnd if editing => {
                if let Some(field) = self.field.as_mut() {
                    let settled = match event {
                        FieldEvent::Scrub(Scrub::End) => field.edit.scrub_end(),
                        FieldEvent::Scrub(_) => field.edit.scrub_cancel(),
                        _ => field.edit.key_release(),
                    };
                    self.settle(documents, session, settled, effects);
                }
                if !self.field.as_ref().is_some_and(|field| field.focused) {
                    self.field = None;
                }
            }
            FieldEvent::KeyStep { direction, keys } => {
                if !self.take_field(documents, session, key, effects) {
                    return;
                }
                let began = self.ensure_gesture(documents, session, id, view, effects);
                if let Some(field) = self.field.as_mut() {
                    field.mixed = false;
                    field.edit.key_step(direction, keys);
                }
                if began {
                    self.preview(documents, session, effects);
                }
            }
            // An end, Enter or Escape of a field that is not the one being edited changes nothing.
            FieldEvent::Blur | FieldEvent::Enter | FieldEvent::Escape | FieldEvent::Scrub(_) | FieldEvent::KeyEnd => {}
        }
    }
}

#[cfg(all(test, feature = "engine"))]
mod facts_tests {
    use super::*;

    #[test]
    fn menu_instances_require_every_part_of_the_prepared_key_without_scanning() {
        struct Threads;
        impl styk_services::Spawner for Threads {
            fn spawn(&self, name: &str, job: styk_services::Job) -> Result<(), styk_services::SpawnError> {
                std::thread::Builder::new().name(name.to_owned()).spawn(job).map(|_| ()).map_err(|error| styk_services::SpawnError(error.to_string()))
            }
        }
        let mut core = crate::testing::core_with_document(
            include_bytes!("../../../../tests/edit/startup.document.json"), "Menus.styk",
            Arc::new(Threads),
        ).unwrap();
        crate::testing::call(&mut core, "select", "[1,0]").unwrap();
        let document = core.documents.active().unwrap();
        let key = FactsKey::new(document.id().get(), document.lineage(), document.revision(), facts::tick(document), facts::subjects(document));
        let mut panel = Panel::default();
        panel.shown.figures = core.inspector().shown.figures.clone();
        panel.shown.key = Some(key.clone());
        let before = crate::testing::frame_scans();
        assert!(panel.instance_of(document, 1).is_some());
        assert!(panel.instance_of(document, u32::MAX).is_none());
        for stale in [
            FactsKey { document: key.document + 1, ..key.clone() },
            FactsKey { lineage: key.lineage + 1, ..key.clone() },
            FactsKey { revision: key.revision + 1, ..key.clone() },
            FactsKey { tick: (facts::tick(document) + 0.5).to_bits(), ..key.clone() },
            FactsKey { uids: Arc::from([u32::MAX]), ..key.clone() },
        ] {
            panel.shown.key = Some(stale);
            assert!(panel.instance_of(document, 1).is_none());
        }
        assert_eq!(crate::testing::frame_scans(), before);
    }

    use std::sync::{Mutex, mpsc};
    struct Held(Mutex<Option<Box<dyn FnOnce() + Send>>>);
    impl styk_services::Spawner for Held {
        fn spawn(&self, _name: &str, run: Box<dyn FnOnce() + Send>) -> Result<(), styk_services::SpawnError> { *self.0.lock().unwrap() = Some(run); Ok(()) }
    }
    struct Pause(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl Drop for Pause { fn drop(&mut self) { self.0.send(()).unwrap(); self.1.recv().unwrap(); } }
    #[test]
    fn shown_last_owner_retires_on_the_lane_after_ready_has_gone() {
        let held = Held(Mutex::new(None));
        let (wake, wakes) = mpsc::channel();
        let mut facts = Facts::start(&held, Arc::new(move || { let _ = wake.send(std::thread::current().id()); })).unwrap();
        let report = styk_doc::json::parse(include_bytes!("../../../../tests/edit/property-sheet.document.json")).unwrap();
        let prepared = styk_eval::eval::Prepared::new(Arc::new(styk_eval::load::Loader::new().document(&report, "retirement").unwrap()));
        let map = Arc::new(std::collections::HashMap::from([(1, prepared.doc.figures[0].clone())]));
        let weak = Arc::downgrade(&map);
        let mut panel = Panel::default();
        panel.shown.figures = map.clone();
        assert!(facts.retire(Box::new(map)).is_ok());
        std::thread::spawn(held.0.lock().unwrap().take().unwrap());
        let timeout = std::time::Duration::from_secs(30);
        wakes.recv_timeout(timeout).unwrap();
        assert_eq!(weak.strong_count(), 1, "the ready owner was already destroyed");
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        assert!(facts.retire(Box::new(Pause(entered, gate))).is_ok());
        waiting.recv_timeout(timeout).unwrap();
        assert!(panel.retire_shown(&mut facts));
        assert!(panel.shown.figures.is_empty());
        let held_on_lane = weak.strong_count();
        release.send(()).unwrap();
        assert_eq!(held_on_lane, 1, "clearing Shown must transfer its last owner, not drop it on the interface");
        while weak.upgrade().is_some() { facts.flush(); assert_ne!(wakes.recv_timeout(timeout).unwrap(), std::thread::current().id()); }
    }
}
