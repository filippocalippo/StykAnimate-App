use super::{
    contexts::{self, Key, Ready, Row, list, num, object, text},
    model::*,
    recipes::{self, Call},
    *,
};
use crate::{
    answers::Session,
    commands::{CommandId, Effect, Notice, Severity},
    documents::{DocumentId, Documents},
    focus::FocusState,
    i18n::Msg,
    inspector::{FieldEvent, Scrub},
    number::{NumberEdit, Range, Settled},
    overlay::host::Host,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use styk_doc::Value;
use styk_services::{
    SpawnError, Spawner,
    clock::WallClock,
    random::{Draw, Kind, RandomSource},
    storage::Storage,
};
mod actions;
mod calls;
mod gestures;
pub mod overview;
mod popup;

pub(crate) fn notice(message: Msg) -> Effect {
    Effect::Notice(Notice {
        message,
        severity: Severity::Warning,
    })
}
fn busy(message: &Msg) -> bool {
    message.key == crate::documents::DocumentsError::Busy.message_key()
}
struct Gesture {
    document: DocumentId,
    lineage: u64,
    row: Row,
    binding: Option<Binding>,
    number: Option<NumberEdit>,
    gizmo: Option<gizmo::Drag>,
    started: bool,
    preview: Option<Call>,
    terminal: Option<Call>,
    settle: Option<bool>,
}
struct Rename {
    settle: bool,
    document: DocumentId,
    lineage: u64,
    row: RowId,
    text: String,
}
struct Reorder {
    row: Row,
    key: Key,
    source: RowId,
    origin: (f64, f64),
    active: bool,
    over: Option<RowId>,
}
enum RandomUse {
    Shuffle {
        authored: f64,
    },
    Preset {
        clip: Value,
        name: String,
        created: u64,
    },
}
struct Operation {
    started: bool,
    index: usize,
    cancelled: bool,
    key: Key,
    calls: Vec<Call>,
    draws: Option<Vec<Draw>>,
    offset: usize,
    ticket: u64,
    batch: Option<&'static str>,
    selected: Option<RowId>,
    random: Option<RandomUse>,
}
pub struct Panel {
    calls: calls::Lane,
    model: model::Panel,
    state: contexts::State,
    ready: Option<Ready>,
    lane: Option<contexts::Lane>,
    generation: u64,
    asked: Option<Key>,
    previews: Option<previews::Lane>,
    presentation: crate::i18n::Presentation,
    clip_clipboard: bool,
    random: Option<draws::Lane>,
    presets: Option<presets::Presets>,
    wall: Option<Arc<dyn WallClock>>,
    gesture: Option<Gesture>,
    reorder: Option<Reorder>,
    slider_active: bool,
    waiting_slider: Option<gestures::WaitingSlider>,
    waiting_reorder: Option<gestures::WaitingReorder>,
    rename: Option<Rename>,
    operation: Option<Operation>,
    ticket: u64,
    cleanup: Option<(DocumentId, u64, Call)>,
    deferred: Option<(DocumentId, u64, Event)>,
    clipboard: crate::clipboard::Effects,
    channels: HashMap<(DocumentId, u64), HashMap<Id, Vec<Id>>>,
    channel_order: VecDeque<Id>,
    popup_kind: Option<PopupKind>,
    replace_preset: Option<Id>,
    preset_text: String,
    channel_query: String,
    catalogue_mode: CatalogueMode,
    catalogue_query: String,
    catalogue_category: Option<Id>,
    pub(crate) seek: Option<f64>,
    now: u64,
    /// Every effect of the document by what it is on ([`overview`]), and what it was made from.
    overview: (Option<overview::OverviewKey>, Arc<overview::Overview>),
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            calls: Default::default(),
            model: Default::default(),
            state: contexts::State {
                count: 128,
                ..Default::default()
            },
            ready: None,
            lane: None,
            generation: 0,
            asked: None,
            previews: None,
            presentation: crate::i18n::Presentation::english(),
            clip_clipboard: false,
            random: None,
            presets: None,
            wall: None,
            gesture: None,
            reorder: None,
            slider_active: false,
            waiting_slider: None,
            waiting_reorder: None,
            rename: None,
            operation: None,
            ticket: 0,
            cleanup: None,
            deferred: None,
            clipboard: Default::default(),
            channels: HashMap::new(),
            channel_order: VecDeque::new(),
            popup_kind: None,
            replace_preset: None,
            preset_text: String::new(),
            channel_query: String::new(),
            catalogue_mode: CatalogueMode::Effects,
            catalogue_query: String::new(),
            catalogue_category: None,
            seek: None,
            now: 0,
            overview: (None, Arc::default()),
        }
    }
}
impl Panel {
    #[cfg(feature = "testing")]
    pub(super) fn projection_models(&self) -> usize {
        self.ready.as_ref().map_or(0, |r| r.projected_models)
    }
    pub fn model(&self) -> &model::Panel {
        &self.model
    }
    pub(crate) fn cancellable(&self) -> bool {
        self.reorder.is_some()
            || self.waiting_slider.is_some()
            || self.waiting_reorder.is_some()
            || self.gesture.is_some()
            || self.rename.is_some()
            || self.operation.is_some()
            || self.model.aim.is_some()
    }
    pub(crate) fn cancel(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        if let Some(o) = &mut self.operation {
            o.cancelled = true;
        }
        self.cancel_random();
        self.rename = None;
        self.reorder = None;
        self.model.row_drag = None;
        self.slider_active = false;
        let waiting_pointer =
            self.waiting_slider.take().is_some() | self.waiting_reorder.take().is_some();
        self.model.aim = None;
        self.deferred = None;
        if let Some(g) = &mut self.gesture {
            if !waiting_pointer {
                g.settle = Some(false);
            }
        }
        self.flush_gesture(documents, session, &mut effects);
        self.flush_operation(documents, session, &mut effects);
        self.bump();
        effects
    }
    pub(crate) fn start(
        &mut self,
        spawner: &dyn Spawner,
        wake: crate::frames::Wake,
    ) -> Result<(), SpawnError> {
        self.lane = Some(contexts::Lane::start(spawner, wake)?);
        Ok(())
    }
    pub fn start_services(
        &mut self,
        spawner: &dyn Spawner,
        random: Arc<dyn RandomSource>,
        storage: Option<Arc<dyn Storage>>,
        wall: Arc<dyn WallClock>,
        locale: String,
        wake: crate::frames::Wake,
    ) -> Result<(), SpawnError> {
        self.previews = Some(previews::Lane::start(spawner, wake.clone())?);
        self.random = Some(draws::Lane::start(spawner, random, wake.clone())?);
        self.wall = Some(wall);
        if let Some(storage) = storage {
            self.presets = Some(presets::Presets::start(spawner, storage, locale, wake)?);
        }
        Ok(())
    }
    pub fn idle(&self) -> bool {
        self.presets.as_ref().is_none_or(|p| p.idle())
    }
    pub fn pending(&self) -> bool {
        !self.calls.idle()
            || self.waiting_slider.is_some()
            || self.waiting_reorder.is_some()
            || self.model.pending
            || self.operation.is_some()
            || self.cleanup.is_some()
            || self.deferred.is_some()
            || self.gesture.as_ref().is_some_and(|g| {
                !g.started || g.preview.is_some() || g.terminal.is_some() || g.settle.is_some()
            })
            || self.gesture.is_some()
                && self
                    .asked
                    .as_ref()
                    .is_some_and(|key| self.ready.as_ref().is_none_or(|ready| &ready.key != key))
            || self.rename.as_ref().is_some_and(|r| r.settle)
    }
    pub fn deadline(&self) -> Option<u64> {
        self.presets.as_ref().and_then(|p| p.deadline())
    }
    /// The quit fence accepts only this storage lane, never a document edit or deferred intent.
    pub(crate) fn maintenance(&mut self, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        match event {
            Event::Finish { now } => {
                self.now = now;
                if let Some(p) = &mut self.presets {
                    p.finish();
                    if let Some(Err(error)) = p.poll(now) {
                        effects.push(notice(error.message()));
                    }
                }
            }
            Event::Wake { now } => {
                self.now = now;
                if let Some(p) = &mut self.presets {
                    if let Some(Err(error)) = p.poll(now) {
                        effects.push(notice(error.message()));
                    }
                }
            }
            Event::Abandon => {
                self.waiting_slider = None;
                self.waiting_reorder = None;
                if let Some(p) = &mut self.presets {
                    p.abandon();
                }
                self.cancel_random();
                self.deferred = None;
            }
            _ => {}
        }
        self.paint_draft();
        effects
    }
    pub(crate) fn settled(&self) -> bool {
        self.waiting_slider.is_none() && self.waiting_reorder.is_none() && self.edits_settled()
    }
    fn edits_settled(&self) -> bool {
        self.gesture.is_none()
            && self.rename.is_none()
            && self.cleanup.is_none()
            && self.operation.is_none()
            && self.calls.idle()
    }
    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
    fn current_row(&self, id: &RowId) -> Result<Row, Msg> {
        self.ready
            .as_ref()
            .filter(|_| !self.model.pending)
            .and_then(|r| r.rows.get(id))
            .cloned()
            .ok_or_else(recipes::missing)
    }
    fn key(&self, documents: &Documents) -> Option<Key> {
        let document = documents.active()?;
        let view = document.view().ok()?;
        self.asked
            .as_ref()
            .filter(|key| key.document == document.id() && key.lineage == document.lineage())
            .map(|key| Key {
                revision: view.revision,
                tick: view.tick,
                uids: view.selection.uids.clone(),
                joint: view.selection.joint,
                ..key.clone()
            })
    }
    fn same_input(a: &Key, b: &Key) -> bool {
        a.document == b.document
            && a.lineage == b.lineage
            && a.revision == b.revision
            && a.tick == b.tick
            && a.uids == b.uids
            && a.joint == b.joint
            && a.scope_equal(b)
    }
    pub(crate) fn refresh(
        &mut self,
        documents: &Documents,
        source: Option<Arc<dyn crate::frames::FrameDocument>>,
        view: &crate::view_state::ViewState,
        stage: crate::stage::View,
        playing: bool,
        enabled: bool,
        locale: &str,
        host: &Host,
    ) {
        if self
            .model
            .popup
            .as_ref()
            .is_some_and(|p| !host.stack().entries().iter().any(|e| e.id == p.overlay))
        {
            self.model.popup = None;
            self.popup_kind = None;
        }
        if self.presentation.locale() != locale {
            self.presentation = crate::i18n::Presentation::new(locale)
                .unwrap_or_else(crate::i18n::Presentation::english);
            self.state.locale = locale.into();
            self.bump();
        }
        self.clip_clipboard = documents.clipboard("vfxClip").is_some();
        if self.cleanup.is_some() {
            self.paint_draft();
            return;
        }
        let Some(document) = documents.active() else {
            self.model.rows.clear();
            self.model.gizmos.clear();
            self.model.identity = None;
            self.model.pending = false;
            return;
        };
        let Ok(session) = document.view() else {
            if self.gesture.is_some() {
                self.paint_draft();
                return;
            }
            self.model.pending = true;
            self.model.rows.clear();
            self.model.gizmos.clear();
            return;
        };
        let owner = (document.id(), document.lineage());
        if self
            .asked
            .as_ref()
            .is_some_and(|old| (old.document, old.lineage) != owner)
        {
            if let Some(old) = self.asked.as_ref() {
                self.channels.insert(
                    (old.document, old.lineage),
                    std::mem::take(&mut self.state.channels),
                );
            }
            self.state.channels = self.channels.remove(&owner).unwrap_or_default();
            self.channel_order = self.state.channels.keys().cloned().collect();
            self.state.scope = Scope::Selection;
            self.state.query.clear();
            self.state.selected = None;
            self.state.open.clear();
            self.state.closed.clear();
            self.state.advanced.clear();
            self.rename = None;
            self.cancel_random();
            self.bump();
        }
        self.channels
            .retain(|(id, lineage), _| documents.get(*id).is_some_and(|d| d.lineage() == *lineage));
        let key = Key {
            document: document.id(),
            lineage: document.lineage(),
            revision: session.revision,
            publication: documents.published().map(|(_, _, generation)| generation),
            tick: session.tick,
            uids: session.selection.uids.clone(),
            joint: session.selection.joint,
            scene: view.context() == crate::view_state::InspectorContext::Scene
                || session.selection.uids.is_empty(),
            generation: self.generation,
            view: stage,
            playing,
            enabled: enabled && self.state.environment.effects_enabled,
            camera_enabled: self.state.environment.camera_enabled,
            other_drag: self.state.environment.other_drag,
            focus: session.focus_lock.cloned(),
        };
        if self
            .reorder
            .as_ref()
            .is_some_and(|drag| !Self::same_input(&drag.key, &key))
        {
            self.reorder = None;
        }
        if self.asked.as_ref().is_some_and(|old| {
            old.uids != key.uids || old.joint != key.joint || old.scene != key.scene
        }) {
            self.state.scope = Scope::Selection;
            self.state.selected = None;
            self.model.aim = None;
        }
        self.asked = Some(key.clone());
        if self.ready.as_ref().is_some_and(|r| r.key == key) {
            self.paint_draft();
            return;
        }
        if let (Some(lane), Some(source), Ok(report)) = (&mut self.lane, source, document.records())
        {
            lane.request(contexts::Request {
                cancel: styk_services::Cancel::new(),
                key: key.clone(),
                state: self.state.clone(),
                source,
                report: report.clone(),
                focus: session.focus_lock.cloned(),
            });
            if let Some(ready) = lane.take(&key) {
                if ready.key == key {
                    if self.gesture.is_some() {
                        // Keep the controlled field draft stable, while the worker projects
                        // stage handles from the admitted preview, before commit or cancel.
                        self.model.gizmos = ready.model.gizmos.clone();
                    } else {
                        let popup = self.model.popup.take();
                        let aim = self.model.aim.take();
                        self.model = ready.model.clone();
                        self.model.popup = popup;
                        self.model.aim = aim;
                    }
                    lane.retire_ready(self.ready.replace(ready));
                    self.paint_draft();
                    return;
                }
            }
        }
        if self.gesture.is_some() {
            self.paint_draft();
            return;
        }
        self.model.pending = true;
        self.model.rows.clear();
        self.model.gizmos.clear();
        self.model.keys = None;
        self.model.locked = true;
        self.paint_draft();
    }
    fn paint_draft(&mut self) {
        self.model.row_drag = self.reorder.as_ref().map(|drag| model::RowDrag {
            source: drag.source.clone(),
            active: drag.active,
            drop_target: drag.over.clone(),
        });
        self.model.visible = self.state.visible;
        self.model.filter = self.state.filter;
        self.model.query = self.state.query.clone();
        let drag = self.gesture.as_ref().and_then(|g| g.gizmo.as_ref());
        for handle in &mut self.model.gizmos {
            handle.active =
                drag.is_some_and(|d| d.control.row == handle.row && d.kind == handle.kind);
        }
        if let Some(presets) = &self.presets {
            self.model.presets = presets.status().clone();
        }
        fn apply(rows: &mut [EffectRow], gesture: Option<&Gesture>, rename: Option<&Rename>) {
            for row in rows {
                if let Some(rename) = rename.filter(|r| r.row == row.id) {
                    row.rename = Some(TextDraft {
                        text: rename.text.clone(),
                        invalid: None,
                        max_utf16: Some(120),
                    });
                }
                if let Some(g) = gesture {
                    if let (Some(binding), Some(edit)) = (&g.binding, &g.number) {
                        for field in row.fields.iter_mut().chain(
                            row.timing
                                .iter_mut()
                                .flat_map(|t| t.start.iter_mut().chain(t.duration.iter_mut())),
                        ) {
                            if &field.binding == binding {
                                if let Control::Number(number) = &mut field.control {
                                    number.value = edit.value();
                                    number.draft = Some(TextDraft {
                                        text: edit.text(),
                                        invalid: edit.invalid().map(|_| {
                                            Msg::new("propertyControls.enterAFiniteNumber")
                                        }),
                                        max_utf16: None,
                                    });
                                }
                            }
                        }
                    }
                }
                apply(&mut row.members, gesture, rename);
            }
        }
        apply(
            &mut self.model.rows,
            self.gesture.as_ref(),
            self.rename.as_ref(),
        );
        fn aim_state(rows: &mut [EffectRow], picking: Option<&RowId>) {
            for row in rows {
                if let Some(aim) = &mut row.aim {
                    aim.picking = picking == Some(&row.id);
                }
                aim_state(&mut row.members, picking);
            }
        }
        aim_state(
            &mut self.model.rows,
            self.model.aim.as_ref().map(|aim| &aim.row),
        );
        self.model
            .actions
            .retain(|a| a.command != CommandId::VfxPaste);
        let disabled = self.model.locked || self.model.pending;
        if self.clipboard.legacy.is_some() {
            self.model.actions.push(contexts::action(
                CommandId::VfxPaste,
                Payload::LegacyClipboard,
                "vfxInspector.pasteEffect",
                disabled,
            ));
        }
        if self.clip_clipboard {
            self.model.actions.push(contexts::action(
                CommandId::VfxPaste,
                Payload::None,
                "vfxInspector.pasteEffectAnimation",
                disabled,
            ));
        }
        self.model.suggestions.clear();
        self.model.empty_text = None;
        self.model.empty_actions.clear();
        if self.model.visible
            && !self.model.pending
            && self.ready.as_ref().is_some_and(|r| r.targets.is_empty())
        {
            self.model.empty = Some(Msg::new("vfxInspector.selectAFigureToAddEffects"));
            self.model.empty_text = Some(Msg::new("vfxInspector.orGiveTheWholePictureALook"));
            self.model.empty_actions.push(contexts::action(
                CommandId::VfxScope,
                Payload::Scope(Scope::Scene),
                "vfxInspector.sceneEffects",
                false,
            ));
        }
        if self.model.visible
            && !self.model.pending
            && self.model.rows_total == 0
            && self.ready.as_ref().is_some_and(|r| !r.targets.is_empty())
        {
            let scene = self
                .ready
                .as_ref()
                .is_some_and(|r| r.targets.first() == Some(&Target::Scene));
            let effects = if scene {
                ["grade", "vignette", "bloom", "crt"]
            } else {
                ["glow", "outline", "shadow", "blur"]
            };
            let presets = if scene {
                &["Golden hour", "Retro screen"][..]
            } else {
                &["Power up", "Neon", "Hit flash"][..]
            };
            let available = self.catalogue(None, CatalogueMode::Effects, "", None);
            let looks = self.catalogue(None, CatalogueMode::Presets, "", None);
            self.model.suggestions.extend(
                looks
                    .iter()
                    .filter(|i| matches!(i.id, CatalogueId::User(_)))
                    .take(3)
                    .cloned(),
            );
            for name in
                effects
                    .into_iter()
                    .chain(["particles", "aura", "beam", "explosion", "smoke"])
            {
                if let Some(item) = available
                    .iter()
                    .find(|i| i.id == CatalogueId::Effect(name.into()))
                {
                    self.model.suggestions.push(item.clone());
                }
            }
            for name in presets {
                if let Some(item) = looks
                    .iter()
                    .find(|i| i.id == CatalogueId::Builtin((*name).into()))
                {
                    self.model.suggestions.push(item.clone());
                }
            }
            self.model.empty = Some(
                if self.state.filter == Filter::Playhead && self.model.total > 0 {
                    Msg::new("vfxInspector.noEffectsAtThisFrame")
                } else if scene {
                    Msg::new("vfxInspector.noEffectsOnTheScene")
                } else if self.ready.as_ref().is_some_and(|r| r.targets.len() == 1) {
                    Msg::new("vfxInspector.noEffectsOnFigure")
                        .with("name", self.model.target.clone())
                } else {
                    Msg::new("vfxInspector.noEffectsYet")
                },
            );
            if self.state.filter == Filter::Playhead && self.model.total > 0 {
                let mut action = contexts::action(
                    CommandId::VfxFilter,
                    Payload::Filter(Filter::All),
                    "vfxInspector.showAll2",
                    false,
                );
                action.label = action.label.with("total", self.model.total);
                self.model.empty_actions.push(action);
            } else {
                self.model.empty_text =
                    Some(Msg::new("vfxInspector.startWithOneOfTheseOrChooseAdd"));
            }
            for item in &mut self.model.suggestions {
                item.suggestion_meta = Some(match &item.id {
                    CatalogueId::Effect(kind) => {
                        if styk_eval::vfx::Kind::from_name(kind).is_some_and(|k| k.is_generator()) {
                            crate::i18n::Label::key("vfxInspector.generated")
                        } else {
                            item.category.clone()
                        }
                    }
                    CatalogueId::Builtin(_) => {
                        crate::i18n::Label::Msg(Msg::new("vfxInspector.lookSummary").with(
                            "summary",
                            Msg::count("counts.effects", item.effect_count as f64),
                        ))
                    }
                    CatalogueId::User(_) => crate::i18n::Label::Msg(
                        Msg::new("vfxInspector.myPresetSummary")
                            .with("summary", item.description.clone()),
                    ),
                });
            }
        }
        if let Some(previews) = &mut self.previews {
            let popup = match self.model.popup.as_ref().map(|p| &p.body) {
                Some(PopupBody::Catalogue { items, .. }) => items.as_slice(),
                _ => &[],
            };
            for item in popup.iter() {
                if let CatalogueId::Effect(kind) = &item.id {
                    if let Some(kind) = styk_eval::vfx::Kind::from_name(kind) {
                        previews.request(kind);
                    }
                }
            }
        }
    }
    fn cancel_random(&mut self) {
        if self.calls.idle() && self.operation.as_ref().is_none_or(|o| !o.started) {
            self.operation = None;
            if let Some(random) = &mut self.random {
                random.cancel();
            }
        }
    }
    fn submit(
        &mut self,
        calls: Vec<Call>,
        batch: Option<&'static str>,
        random: Option<RandomUse>,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if self.operation.is_some() {
            return Err(Msg::new("app.preparing"));
        }
        if let Some(ready) = &self.ready {
            for call in &calls {
                if call.method == "copyVfxClip" {
                    continue;
                }
                let owner = call.args.first().and_then(Value::as_str);
                let target = call.args.first().and_then(contexts::target);
                if ready.rows.values().any(|row| {
                    row.locked
                        && (owner.is_some() && owner == contexts::clip_id(&row.id)
                            || target.as_ref() == Some(&row.target))
                }) || matches!(call.method, "pasteVfx" | "pasteVfxClip") && ready.model.locked
                {
                    return Err(Msg::new(
                        "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
                    ));
                }
            }
        }
        let key = self.key(documents).ok_or_else(recipes::missing)?;
        let mut kinds: Vec<_> = calls.iter().flat_map(|c| c.kinds.iter().copied()).collect();
        if let Some(use_draw) = &random {
            kinds.insert(
                0,
                match use_draw {
                    RandomUse::Shuffle { .. } => Kind::Random,
                    RandomUse::Preset { .. } => Kind::Uuid,
                },
            );
        }
        self.ticket = self.ticket.wrapping_add(1);
        let ticket = self.ticket;
        let draws = if kinds.is_empty() {
            Some(Vec::new())
        } else {
            self.random
                .as_mut()
                .ok_or_else(|| Msg::new("native.vfx.randomFailed"))?
                .request(ticket, kinds.clone())
                .map_err(|_| Msg::new("native.vfx.randomFailed"))?;
            None
        };
        self.operation = Some(Operation {
            started: false,
            index: 0,
            cancelled: false,
            key,
            calls,
            draws,
            offset: 0,
            ticket,
            batch,
            selected: self.state.selected.clone(),
            random,
        });
        self.flush_operation(documents, session, effects);
        Ok(())
    }
    fn flush_operation(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) {
        if let Some(reply) = self.random.as_mut().and_then(|lane| lane.poll()) {
            if let Some(operation) = self.operation.as_mut().filter(|o| o.ticket == reply.ticket) {
                match reply.draws {
                    Ok(draws) => operation.draws = Some(draws),
                    Err(_) => {
                        self.operation = None;
                        effects.push(notice(Msg::new("native.vfx.randomFailed")));
                    }
                }
            }
        }
        let Some(mut operation) = self.operation.take() else {
            return;
        };
        let Some(draws) = operation.draws.take() else {
            self.operation = Some(operation);
            return;
        };
        let Some(current) = self.key(documents) else {
            if documents.active().is_some_and(|d| {
                d.id() == operation.key.document && d.lineage() == operation.key.lineage
            }) {
                operation.draws = Some(draws);
                self.operation = Some(operation);
            }
            return;
        };
        if !operation.started && !Self::same_input(&operation.key, &current) {
            return;
        }
        if documents.edits_locked() {
            return;
        }
        if let Some(random) = operation.random.take() {
            operation.offset = 1;
            match random {
                RandomUse::Shuffle { authored } => {
                    let Some(Draw::Random(r)) = draws.first() else {
                        effects.push(notice(Msg::new("native.vfx.randomFailed")));
                        return;
                    };
                    if let Some(call) = operation.calls.first_mut() {
                        call.args.push(object([(
                            "seed",
                            Value::Num(super::draws::shuffle(authored, *r)),
                        )]));
                    }
                }
                RandomUse::Preset {
                    clip,
                    name,
                    created,
                } => {
                    let Some(Draw::Uuid(id)) = draws.first() else {
                        return;
                    };
                    let result = self
                        .presets
                        .as_mut()
                        .ok_or(presets::Error::Loading)
                        .and_then(|p| p.save(&clip, &name, id, created));
                    if let Err(e) = result {
                        effects.push(notice(e.message()));
                    }
                    self.bump();
                    return;
                }
            }
        }
        let doc = operation.key.document;
        if operation.cancelled {
            // An admitted single command already owns its publication boundary. Consume
            // its receipt even if Escape arrives; otherwise the lane would stay occupied.
            if operation.batch.is_none() {
                match self.drain_call(session) {
                    Err(error) if busy(&error) => {
                        operation.draws = Some(draws);
                        self.operation = Some(operation);
                        return;
                    }
                    Err(error) => effects.push(notice(error)),
                    Ok(()) => {}
                }
            }
            if operation.batch.is_some() && (operation.started || !self.calls.idle()) {
                let cancel = Call::new("abortBatch", vec![]);
                match self.invoke(documents, session, doc, "operation", &cancel, &[]) {
                    Err(error) if busy(&error) => {
                        operation.draws = Some(draws);
                        self.operation = Some(operation);
                        return;
                    }
                    Err(error) => {
                        effects.push(notice(error));
                        self.cleanup = Some((doc, operation.key.lineage, cancel));
                    }
                    Ok(_) => {}
                }
            }
            self.bump();
            return;
        }
        if !operation.started {
            if let Some(label) = operation.batch {
                if let Err(error) = self.invoke(
                    documents,
                    session,
                    doc,
                    "operation",
                    &Call::new("beginBatch", vec![Value::str(label)]),
                    &[],
                ) {
                    if busy(&error) {
                        operation.draws = Some(draws);
                        self.operation = Some(operation);
                    } else {
                        effects.push(notice(error));
                    }
                    return;
                }
            }
            operation.started = true;
        }
        let mut failure = None;
        while operation.index < operation.calls.len() {
            let call = &operation.calls[operation.index];
            let end = operation.offset + call.kinds.len();
            match self.invoke(
                documents,
                session,
                doc,
                "operation",
                call,
                &draws[operation.offset..end],
            ) {
                Ok(value) => {
                    if call.select {
                        if let Some(id) = value.as_str() {
                            operation.selected = Some(if call.method == "duplicateVfx" {
                                RowId::Legacy {
                                    target: call
                                        .args
                                        .first()
                                        .and_then(contexts::target)
                                        .unwrap_or(Target::Scene),
                                    effect: id.into(),
                                }
                            } else {
                                RowId::Clip(id.into())
                            });
                        }
                    }
                }
                Err(error) if busy(&error) => {
                    operation.draws = Some(draws);
                    self.operation = Some(operation);
                    return;
                }
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
            operation.offset = end;
            operation.index += 1;
        }
        if failure.is_none() && operation.batch.is_some() {
            match self.invoke(
                documents,
                session,
                doc,
                "operation",
                &Call::new("endBatch", vec![]),
                &[],
            ) {
                Err(error) if busy(&error) => {
                    operation.draws = Some(draws);
                    self.operation = Some(operation);
                    return;
                }
                Err(error) => failure = Some(error),
                Ok(_) => {}
            }
        }
        if let Some(error) = failure {
            if operation.batch.is_some() {
                self.cleanup = Some((doc, operation.key.lineage, Call::new("abortBatch", vec![])));
            }
            effects.push(notice(error));
            self.flush_gesture(documents, session, effects);
        } else {
            self.state.selected = operation.selected;
            effects.push(Effect::RequestFrame);
        }
        self.bump();
    }
    fn flush_gesture(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) {
        if let Some((doc, lineage, call)) = self.cleanup.take() {
            if documents.get(doc).is_some_and(|d| d.lineage() == lineage) {
                match self.invoke(documents, session, doc, "cleanup", &call, &[]) {
                    Ok(_) => {}
                    Err(error) => {
                        self.cleanup = Some((doc, lineage, call));
                        if !busy(&error) {
                            effects.push(notice(error));
                        }
                        return;
                    }
                }
            }
        }
        let Some(mut g) = self.gesture.take() else {
            return;
        };
        if !documents
            .get(g.document)
            .is_some_and(|d| d.lineage() == g.lineage)
        {
            self.bump();
            return;
        }
        if !g.started {
            match self.invoke(
                documents,
                session,
                g.document,
                "begin",
                &recipes::begin(&g.row, g.binding.as_ref()),
                &[],
            ) {
                Ok(_) => g.started = true,
                Err(error) => {
                    if busy(&error) {
                        self.gesture = Some(g)
                    } else {
                        effects.push(notice(error));
                    }
                    return;
                }
            }
        }
        if g.settle != Some(false) {
            if let Some(call) = g.preview.take() {
                match self.invoke(documents, session, g.document, "preview", &call, &[]) {
                    Ok(_) => {
                        // Preview changes do not advance the history revision. Invalidate the
                        // projection on the accepted receipt, never just on input submission.
                        self.bump();
                        effects.push(Effect::RequestFrame);
                    }
                    Err(error) => {
                        if busy(&error) {
                            g.preview = Some(call);
                            self.gesture = Some(g);
                            return;
                        }
                        effects.push(notice(error));
                        g.settle = Some(false);
                    }
                }
            }
        }
        if g.settle == Some(true) {
            if let Some(call) = g.terminal.take() {
                match self.invoke(documents, session, g.document, "terminal", &call, &[]) {
                    Ok(_) => {}
                    Err(error) => {
                        if busy(&error) {
                            g.terminal = Some(call);
                            self.gesture = Some(g);
                            return;
                        }
                        effects.push(notice(error));
                        g.settle = Some(false);
                    }
                }
            }
        }
        if let Some(commit) = g.settle {
            match self.invoke(
                documents,
                session,
                g.document,
                "settle",
                &recipes::settle(&g.row, commit),
                &[],
            ) {
                Ok(_) => {
                    self.bump();
                    effects.push(Effect::RequestFrame);
                }
                Err(error) => {
                    if busy(&error) {
                        self.gesture = Some(g);
                        return;
                    }
                    effects.push(notice(error));
                    let cancel = recipes::settle(&g.row, false);
                    if self
                        .invoke(documents, session, g.document, "cleanup", &cancel, &[])
                        .is_err()
                    {
                        self.cleanup = Some((g.document, g.lineage, cancel));
                    }
                    self.bump();
                }
            }
        } else {
            self.gesture = Some(g);
        }
    }
    fn start_gesture(
        &mut self,
        row: Row,
        binding: Option<Binding>,
        number: Option<NumberEdit>,
        drag: Option<gizmo::Drag>,
        documents: &Documents,
    ) -> Result<(), Msg> {
        if row.locked {
            return Err(Msg::new(
                "errors.editorVfx.unlockThisLayerBeforeEditingEffects",
            ));
        }
        let key = self.key(documents).ok_or_else(recipes::missing)?;
        self.state.selected = Some(row.id.clone());
        if let Some(binding) = &binding {
            if let (Some(clip), Some(property)) = (
                contexts::clip_id(&row.id),
                contexts::property(&row, binding),
            ) {
                self.set_channels(clip.into(), Some(vec![property.into()]));
            }
        }
        self.gesture = Some(Gesture {
            document: key.document,
            lineage: key.lineage,
            row,
            binding,
            number,
            gizmo: drag,
            started: false,
            preview: None,
            terminal: None,
            settle: None,
        });
        Ok(())
    }
    fn number_event(
        &mut self,
        binding: Binding,
        event: FieldEvent,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) -> Result<(), Msg> {
        if matches!(event, FieldEvent::Scrub(Scrub::Begin))
            && self
                .gesture
                .as_ref()
                .and_then(|g| g.number.as_ref())
                .is_some_and(NumberEdit::gesture_open)
        {
            self.finish(documents, session, effects);
            if let Some(d) = documents.active() {
                self.deferred = Some((d.id(), d.lineage(), Event::Field { binding, event }));
            }
            return Ok(());
        }
        if self
            .gesture
            .as_ref()
            .is_some_and(|g| g.binding.as_ref() != Some(&binding))
        {
            self.finish(documents, session, effects);
            if !self.settled() {
                return Err(Msg::new("app.preparing"));
            }
        }
        if self.gesture.is_none() {
            let row = self.current_row(&binding.row)?;
            let field = find_field(&self.model.rows, &binding).ok_or_else(recipes::missing)?;
            let Control::Number(n) = &field.control else {
                return Err(recipes::missing());
            };
            let number = NumberEdit::new(
                n.value,
                Range {
                    min: n.min,
                    max: n.max,
                },
                n.step,
                n.precision as u32,
            );
            self.start_gesture(row, Some(binding.clone()), Some(number), None, documents)?;
        }
        let g = self.gesture.as_mut().ok_or_else(recipes::missing)?;
        let edit = g.number.as_mut().ok_or_else(recipes::missing)?;
        let mut settled = None;
        let preview = match event {
            FieldEvent::Focus => {
                edit.focus();
                false
            }
            FieldEvent::Input(text) => {
                edit.input(text);
                edit.invalid().is_none()
            }
            FieldEvent::Scrub(Scrub::Begin) => {
                edit.scrub_begin();
                false
            }
            FieldEvent::Scrub(Scrub::Delta { dx, keys }) => {
                edit.scrub_move(dx, keys);
                true
            }
            FieldEvent::KeyStep { direction, keys } => {
                edit.key_step(direction, keys);
                true
            }
            FieldEvent::Enter => {
                settled = Some(edit.enter());
                effects.push(Effect::Blur);
                false
            }
            FieldEvent::Blur => {
                settled = Some(edit.blur());
                false
            }
            FieldEvent::Escape => {
                settled = Some(edit.escape());
                false
            }
            FieldEvent::Scrub(Scrub::End) => {
                settled = Some(edit.scrub_end());
                false
            }
            FieldEvent::Scrub(Scrub::Cancel) => {
                settled = Some(edit.scrub_cancel());
                false
            }
            FieldEvent::KeyEnd => {
                settled = Some(edit.key_release());
                false
            }
        };
        if preview {
            g.preview = Some(recipes::number(&g.row, &binding, edit.value()));
        }
        if let Some(settled) = settled {
            g.settle = Some(!matches!(settled, Settled::Cancelled(_)));
        }
        self.flush_gesture(documents, session, effects);
        self.paint_draft();
        Ok(())
    }
    pub(crate) fn finish(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) {
        self.finish_waiting_pointer();
        self.reorder = None;
        self.model.row_drag = None;
        self.slider_active = false;
        self.flush_operation(documents, session, effects);
        self.model.aim = None;
        if let Some(g) = &mut self.gesture {
            if g.settle.is_none() {
                g.settle = Some(
                    g.number
                        .as_mut()
                        .is_none_or(|n| !matches!(n.enter(), Settled::Cancelled(_))),
                );
            }
        }
        self.flush_gesture(documents, session, effects);
        if let Some(rename) = &mut self.rename {
            rename.settle = true;
        }
        if self.gesture.is_none() && self.cleanup.is_none() {
            if let Some(rename) = self.rename.take() {
                if documents
                    .get(rename.document)
                    .is_some_and(|d| d.lineage() == rename.lineage)
                {
                    let name = String::from_utf16_lossy(
                        &rename
                            .text
                            .trim_matches(presets::data::whitespace)
                            .encode_utf16()
                            .take(120)
                            .collect::<Vec<_>>(),
                    );
                    let call = Call::new(
                        "setVfxClip",
                        vec![
                            Value::str(contexts::clip_id(&rename.row).unwrap_or("")),
                            object([("name", Value::str(&name))]),
                        ],
                    );
                    if let Err(error) =
                        self.invoke(documents, session, rename.document, "rename", &call, &[])
                    {
                        if busy(&error) {
                            self.rename = Some(rename)
                        } else {
                            effects.push(notice(error));
                        }
                    } else {
                        self.bump();
                    }
                }
            }
        }
    }
}
fn find_field<'a>(rows: &'a [EffectRow], binding: &Binding) -> Option<&'a Field> {
    for row in rows {
        if let Some(field) = row
            .fields
            .iter()
            .chain(
                row.timing
                    .iter()
                    .flat_map(|t| t.start.iter().chain(t.duration.iter())),
            )
            .find(|f| &f.binding == binding)
        {
            return Some(field);
        }
        if let Some(field) = find_field(&row.members, binding) {
            return Some(field);
        }
    }
    None
}
fn find_row<'a>(rows: &'a [EffectRow], id: &RowId) -> Option<&'a EffectRow> {
    rows.iter()
        .find(|r| &r.id == id)
        .or_else(|| rows.iter().find_map(|r| find_row(&r.members, id)))
}
impl crate::app::Lifecycle for Panel {
    fn finish(
        &mut self,
        documents: &mut Documents,
        session: &mut Session,
        effects: &mut Vec<Effect>,
    ) {
        Panel::finish(self, documents, session, effects)
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(lane) = self.lane.take() {
            lane.stop((
                self.ready.take(),
                self.gesture.take(),
                self.operation.take(),
                self.cleanup.take(),
                std::mem::take(&mut self.calls),
            ));
        }
    }
}
// Scope changes bump the projection generation; a pending operation retains only its document inputs.
impl Key {
    fn scope_equal(&self, other: &Self) -> bool {
        self.scene == other.scene
    }
}
