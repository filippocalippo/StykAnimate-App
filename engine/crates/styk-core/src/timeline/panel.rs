use super::{
    projection::{Projection, project},
    transport::{Audio, State, Transport},
    *,
};
use crate::{
    answers,
    commands::{Effect, Notice, Severity},
    documents::Documents,
    i18n::Msg,
    settings::{Settings, TimelineMode},
    stage::Surface,
    view_state::ViewState,
};
use std::sync::Arc;
use styk_doc::{Obj, Value};
use styk_services::{SpawnError, Spawner, worker::Worker};
mod edits;
mod more;
pub(super) use more::busy;
#[cfg(test)]
pub(super) use edits::display_for_tests;

struct Request {
    identity: Identity,
    records: Value,
}
#[derive(Clone, Copy, PartialEq, Eq)]
struct RangeKey {
    document: Identity,
    epoch: u64,
}
struct RangeRequest {
    key: RangeKey,
    records: Value,
    chosen: Selection,
    layers: Arc<[String]>,
    mode: TimelineMode,
}
fn resolve_range(request: RangeRequest) -> (RangeKey, Selection) {
    let chosen = if request.mode == TimelineMode::Advanced {
        if let (Selection::Span { first, last }, Some(tracks)) = (&request.chosen, request.records.path(&["_styk", "layerSheet", "tracks"]))
        {
            let mut ticks = std::collections::BTreeSet::from([*first]);
            if first < last {
                for id in request.layers.iter() {
                    if let Some(keys) = tracks.get(id).and_then(|track| track.get("keys")).and_then(Value::elements) {
                        ticks.extend(
                            keys.iter()
                                .filter_map(|key| key.get("tick").and_then(Value::as_f64))
                                .map(|tick| tick as usize)
                                .filter(|tick| first < tick && tick <= last),
                        );
                    }
                }
            }
            Selection::Items(ticks.into_iter().collect())
        } else {
            request.chosen
        }
    } else {
        request.chosen
    };
    (request.key, chosen)
}
/// A system picker and a decoder can both outlive the tab that requested a recording.
struct ImportTarget {
    owner: (crate::identity::DocumentId, u64),
    track: Option<String>,
    start: f64,
}

#[derive(Default)]
pub struct Panel {
    model: Model,
    worker: Option<Worker<Request, Projection>>,
    range_worker: Option<Worker<RangeRequest, (RangeKey, Selection)>>,
    range_asked: Option<RangeKey>,
    range_ready: Option<RangeKey>,
    range_current: Selection,
    range_pending: bool,
    asked: Option<Identity>,
    projection: Option<Projection>,
    retired: Vec<Box<dyn Send>>,
    transport: Transport,
    anchor: Option<(usize, usize)>,
    scrub: Option<(f64, u64, f64)>,
    pending_seek: Option<f64>,
    seek_flight: Option<f64>,
    raster_export: bool,
    audio: Option<crate::audio::AudioTransport>,
    audio_job: Option<u64>,
    audio_plan: Option<Arc<crate::audio::MixPlan>>,
    audio_failed: bool,
    audio_error: bool,
    audio_start_on_submit: bool,
    calls: Vec<Value>,
    flight: Option<crate::documents::JobId>,
    call_identity: Option<(crate::identity::DocumentId, u64)>,
    seek_requested: Option<f64>,
    /// The frame the interface shows, when it is ahead of the document's own playhead: a seek, a scrub and playback
    /// show their frame at once and tell the document afterwards.
    shown: Option<f64>,
    /// The newest frame the document has not been told about yet. One call carries it when the session is free.
    sync: Option<f64>,
    quality: transport::Quality,
    /// Since when, on the application clock, playback's frame has been failing. A frame that fails once (a picture not
    /// decoded yet, a budget refused for one frame) does not end playback: only one that keeps failing does.
    failing: Option<u64>,
    /// Why playback last gave up, in plain words, told to the person once beside the message.
    failure: Option<String>,
    automatic_quality: bool,
    /// The rows on show, as indices into the projection's rows: folded folders' layers and the rows Find layers
    /// leaves out are not among them. Rebuilt only when the projection, a fold or the words change.
    display: Display,
    /// Edits that arrived while the document was busy, run in order once it is free (newest eight).
    queued: std::collections::VecDeque<Edit>,
    /// Simple mode brings the card on show into view once its cards arrive.
    reveal_card: bool,
    /// The pictures of the cards, and the waveforms of the clips, each made on a lane of its own.
    thumbnails: Option<super::thumbnails::Lane>,
    waveforms: Option<crate::audio::waveform::Lane>,
    /// A recording being read for Import audio: its job, and where it goes.
    import: Option<Worker<ImportJob, Result<Value, Msg>>>,
    importing: Option<ImportTarget>,
    /// The pointer while a range or keys are dragged: where, whether the selection follows it, when last moved, and where
    /// the drag began (the edge only scrolls toward where the pointer went).
    edge: Option<([f64; 2], bool, u64, f64)>,
    /// A recording read and waiting for a free session, with its track and start.
    recording: Option<(Value, ImportTarget)>,
    /// What a lane answered that the person must hear (an unreadable file).
    notices: Vec<Msg>,
    /// Recordings whose decode here differs from their stored length, already told (once each).
    differing_told: std::collections::HashSet<Arc<str>>,
    /// `STYK_AUDIO_SYNC`: the picture's offset from the sound on every paced frame (`sync.rs`).
    sync_probe: Option<Option<super::sync::Probe>>,
}
/// A recording to read into an audio asset (`audio-timeline.mjs` `importFile`).
pub(super) struct ImportJob {
    /// The recording chosen, read through `files` (a path, or a provider's document).
    pub path: styk_services::files::FileTarget,
    pub files: Arc<dyn styk_services::files::Files>,
    pub id: String,
    /// The platform's decoder (the sound transport's), for a recording that is not a plain WAV; without one only WAV is read.
    pub decoder: Option<Arc<dyn styk_services::audio::AudioDecoder>>,
}
#[derive(Default)]
struct Display {
    rows: Vec<usize>,
    index: std::collections::HashMap<String, usize>,
    /// The display row above and below each one that is not a folder.
    neighbors: Vec<(usize, usize)>,
    collapsed: std::collections::HashSet<String>,
    stale: bool,
}
fn warning(message: Msg) -> Effect {
    Effect::Notice(Notice { message, severity: Severity::Warning })
}
fn invalid() -> Msg {
    Msg::new("errors.editorSessions.finishTheCurrentOperationFirst")
}
fn options(key: &str, value: bool) -> Value {
    let mut out = Obj::new();
    out.set(key, Value::Bool(value));
    Value::object(out)
}
impl Panel {
    pub fn start(&mut self, spawner: &dyn Spawner, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), SpawnError> {
        self.worker =
            Some(Worker::start(spawner, "styk timeline", |request: Request| project(request.identity, &request.records), wake.clone())?);
        self.range_worker = Some(Worker::start(spawner, "styk timeline range", resolve_range, wake.clone())?);
        self.waveforms = Some(crate::audio::waveform::Lane::start(spawner, wake.clone())?);
        self.import = Some(Worker::start(spawner, "styk audio import", more::read_recording, wake)?);
        self.asked = None;
        Ok(())
    }
    /// The cards' pictures: their own lane, with its own frame scheduler (`thumbnails.rs`).
    pub fn start_thumbnails(&mut self, spawner: Arc<dyn Spawner>, clock: Arc<dyn styk_services::Clock>, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), SpawnError> {
        self.thumbnails = Some(super::thumbnails::Lane::start(spawner, clock, wake)?);
        Ok(())
    }
    pub fn set_audio(&mut self, audio: Result<crate::audio::AudioTransport, String>) {
        match audio {
            Ok(audio) => {
                self.audio = Some(audio);
                self.audio_failed = false;
            }
            Err(_) => {
                self.audio_failed = true;
                self.audio_error = true;
            }
        }
    }
    pub fn model(&self) -> &Model {
        &self.model
    }
    /// The Simple timeline's cards (the scene's frames) that reach into ticks `from..to`, in order: what a front end's
    /// strip draws for the window it shows (the model's `cards` are the sheet's own window, laid out for the desktop).
    pub fn cards_in(&self, from: u32, to: u32) -> &[Card] {
        let Some(projection) = &self.projection else { return &[] };
        let first = projection.cards.partition_point(|card| card.end <= from);
        let last = projection.cards.partition_point(|card| card.tick < to).max(first);
        &projection.cards[first..last]
    }
    /// True when an index read from the projected rows/cards is safe to use for this document version.
    /// The last projection may still be visible while the replacement is being built.
    pub fn projection_current(&self) -> bool {
        self.projection.as_ref().is_some_and(|p| Some(p.identity) == self.model.identity)
    }
    /// Borrow the requested display rows, in display order, and their fold state. Unlike `model.layers`, these
    /// are not pre-clipped to the desktop viewport; a phone can page rows and intersect keys in its own frame window.
    pub fn rows_in(&self, first: usize, count: usize) -> impl Iterator<Item = (&Layer, bool)> {
        let display = &self.display;
        let projection = self.projection.as_ref().filter(|p| {
            self.model.identity.is_some_and(|id| id.document == p.identity.document && id.lineage == p.identity.lineage)
        });
        display.rows.iter().skip(first).take(count).filter_map(move |&index| {
            let layer = projection?.rows.get(index)?;
            Some((layer, layer.folder && display.collapsed.contains(&layer.id)))
        })
    }
    pub(crate) fn quality_changed(&mut self, quality: crate::settings::PlaybackQuality, stage: Option<&Surface>) {
        self.quality = Default::default();
        self.automatic_quality = quality == crate::settings::PlaybackQuality::Auto;
        if self.playing()
            && let Some(stage) = stage
        {
            stage.playback_quality(quality);
        }
    }
    /// The ticks the document's poses start at (its keyframes, as the cards list them), in order: what onion skins sample.
    pub fn key_ticks(&self) -> impl Iterator<Item = u32> + '_ {
        self.projection.iter().flat_map(|projection| projection.cards.iter().map(|card| card.tick))
    }
    /// Whether the interface's playhead is ahead of the document's (playback, a scrub, a seek on its way): the stage shows
    /// the interface's. Otherwise the document's playhead is the one on show.
    pub fn steering(&self) -> bool {
        self.playing() || self.scrub.is_some() || self.shown.is_some() || self.sync.is_some() || self.pending_seek.is_some() || self.seek_flight.is_some() || self.seek_requested.is_some()
    }
    pub fn playing(&self) -> bool {
        self.transport.playing()
    }
    pub fn deadline(&self) -> Option<u64> {
        [
            self.transport.deadline(),
            self.scrub.filter(|(x, _, origin)| self.model.geometry.edge_active(*x, *origin)).map(|(_, at, _)| at.saturating_add(16)),
            self.edge.filter(|(point, _, _, origin)| self.model.geometry.edge_active(point[0], *origin)).map(|(_, _, at, _)| at.saturating_add(16)),
            // A recording that was read is added at the next turn.
            self.recording.as_ref().map(|_| 0),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    pub fn refresh(&mut self, documents: &Documents, view: &mut ViewState, settings: &Settings) {
        let identity = documents.active().map(|d| Identity { document: d.id(), lineage: d.lineage(), revision: d.revision() });
        if identity.map(|id| (id.document, id.lineage)) != self.model.identity.map(|id| (id.document, id.lineage)) {
            self.pause();
            self.pending_seek = None;
            self.seek_flight = None;
            self.shown = None;
            self.sync = None;
            // Do not leak a clip, waveform or selected track between projects. The import
            // worker stays busy until its previous answer has been taken and discarded.
            self.importing = None;
            self.recording = None;
            self.model.audio.importing = false;
            self.model.audio.clip = None;
            self.model.audio.track = None;
            self.model.audio.tracks.clear();
            self.model.audio.end = 0.;
            self.anchor = None;
            self.scrub = None;
            self.transport.range(None, 0);
            view.set_timeline_selection(Selection::Empty);
            view.set_layers(Vec::new());
            let tick_width = self.model.geometry.tick_width;
            self.model.geometry = Default::default();
            self.model.geometry.tick_width = tick_width;
            self.display = Display { stale: true, ..Display::default() };
            self.model.filter.clear();
            self.model.active_layer.clear();
            self.model.renaming = None;
            self.queued.clear();
        }
        self.model.identity = identity;
        self.model.mode = settings.animation().timeline_mode;
        self.model.auto_key = settings.view().auto_key;
        self.transport.model.looping = settings.animation().loop_playback;
        let range_key = identity.map(|document| RangeKey { document, epoch: view.range_epoch() });
        if let Some(worker) = &self.range_worker {
            if let Some((key, chosen)) = worker.take() {
                self.range_asked = None;
                if Some(key) == range_key {
                    self.retired.push(Box::new(std::mem::replace(&mut self.range_current, chosen.clone())));
                    self.retired.push(Box::new(view.resolve_range(chosen)));
                    self.range_ready = Some(key);
                } else {
                    self.retired.push(Box::new(chosen));
                }
            }
            if self.range_ready != range_key {
                if !view.edit_range().is_empty() {
                    self.retired.push(Box::new(view.resolve_range(Selection::Empty)));
                }
                if view.range().is_empty() {
                    self.retired.push(Box::new(std::mem::take(&mut self.range_current)));
                    self.range_ready = range_key;
                } else if self.range_asked.is_none() {
                    if let (Some(key), Some(records)) = (range_key, documents.active().and_then(|d| d.records().ok())) {
                        let request = RangeRequest {
                            key,
                            records: records.clone(),
                            chosen: view.range().clone(),
                            layers: view.layer_selection(),
                            mode: self.model.mode,
                        };
                        if worker.submit(request).is_ok() {
                            self.range_asked = Some(key);
                        }
                    }
                }
            }
            self.range_pending = self.range_ready != range_key;
        }
        if let Some(worker) = &self.worker {
            if !self.retired.is_empty() {
                self.retired = worker.retire(std::mem::take(&mut self.retired)).err().unwrap_or_default();
            }
            if self.retired.is_empty() {
                if let Some(ready) = worker.take() {
                    self.asked = None;
                    if Some(ready.identity) == identity {
                        if let Some(old) = self.projection.replace(ready) {
                            self.retired.push(Box::new(old));
                        }
                        self.display.stale = true;
                    } else {
                        self.retired.push(Box::new(ready));
                    }
                }
            }
        }
        self.model.pending = identity.is_none()
            || self.range_pending
            || self.projection.as_ref().map(|p| p.identity) != identity
            || documents.active().is_none_or(|d| d.view().is_err())
            || self.flight.is_some()
            || !self.calls.is_empty();
        if self.projection.as_ref().map(|p| p.identity) != identity && self.asked.is_none() && self.retired.is_empty() {
            if let (Some(worker), Some(identity), Some(records)) =
                (&self.worker, identity, documents.active().and_then(|d| d.records().ok()))
            {
                if worker.submit(Request { identity, records: records.clone() }).is_ok() {
                    self.asked = Some(identity);
                }
            }
        }
        // While the session is busy or a newer projection is on its way, the rows of this document's last projection stay
        // on show: a timeline that empties for a turn on every frame change flickers.
        let kept = self.projection.as_ref().is_some_and(|p| identity.is_some_and(|id| p.identity.document == id.document && p.identity.lineage == id.lineage));
        self.model.disabled = (self.model.pending && !kept).then(|| Msg::new("app.preparing"));
        if self.model.pending && !kept {
            self.model.layers.clear();
            self.model.cards.clear();
        }
        if let Some(document) = documents.active() {
            if let (Ok(current), None) = (document.view(), self.shown) {
                self.model.tick = current.tick;
            }
            if let Some(shown) = self.shown {
                self.model.tick = shown;
            }
            // A seek lends this session to the worker. Keep the last known layer until the session
            // returns, just like the rows above; a document/lineage change already cleared it.
            if let Ok(records) = document.records() {
                let active = records.path(&["_styk", "layers", "activeId"]).and_then(Value::as_str).unwrap_or("");
                if self.model.active_layer != active {
                    active.clone_into(&mut self.model.active_layer);
                }
            }
        }
        if self.display.stale
            && let Some(p) = &self.projection
        {
            self.display.rebuild(p, &self.model.filter);
            let rows = self.display.rows.len();
            self.model.geometry.scroll(self.model.geometry.scroll_x, self.model.geometry.scroll_y, rows, p.total);
        }
        if let Some(p) = self.projection.as_ref().filter(|_| !self.model.pending || kept) {
            self.model.total = p.total;
            self.model.fps = p.fps;
            self.model.audible = p.audible;
            self.transport.range(self.transport.model.range, p.total);
            self.model.row_count = self.display.rows.len();
            self.model.card_count = p.cards.len();
            self.model.longest_card = p.longest;
            let tick = self.model.tick.max(0.).floor() as u32;
            let at = p.cards.partition_point(|card| card.tick <= tick).saturating_sub(1);
            self.model.current_card = p.cards.get(at).cloned();
            if std::mem::take(&mut self.reveal_card) && self.model.mode == TimelineMode::Simple {
                self.model.geometry.reveal_card(at, p.cards.len());
            }
            let visible = self.model.geometry.rows(self.display.rows.len());
            let ticks = self.model.geometry.ticks();
            self.model.first_row = visible.first().copied().unwrap_or(0);
            let display = &self.display;
            self.model.layers = visible
                .into_iter()
                .map(|index| {
                    let layer = &p.rows[display.rows[index]];
                    let mut visible = Layer {
                        index,
                        id: layer.id.clone(),
                        name: layer.name.clone(),
                        depth: layer.depth,
                        locked: layer.locked,
                        hidden: layer.hidden,
                        folder: layer.folder,
                        kind: layer.kind,
                        color: layer.color,
                        drawing: layer.drawing,
                        collapsed: layer.folder && display.collapsed.contains(&layer.id),
                        version: layer.version,
                        exposures: Vec::new(),
                    };
                    let from = layer.exposures.partition_point(|e| e.end <= ticks.start);
                    let to = layer.exposures.partition_point(|e| e.tick < ticks.end);
                    visible.exposures = layer.exposures[from..to.max(from)].to_vec();
                    visible
                })
                .collect();
            let visible = self.model.geometry.cards(p.cards.len());
            self.model.first_card = visible.start;
            self.model.cards = p.cards[visible].to_vec();
        }
        self.model.selected = view.range().clone();
        self.model.selected_layers = view.layer_selection();
        self.refresh_extras(documents, view);
        self.model.transport = self.transport.model.clone();
    }
    pub fn mode_changed(
        &mut self,
        documents: &mut Documents,
        view: &mut ViewState,
        session: &mut answers::Session,
        settings: &Settings,
    ) -> Result<(), Msg> {
        documents
            .set_auto_key(settings.animation().timeline_mode == TimelineMode::Advanced && settings.view().auto_key)
            .map_err(|e| Msg::owned(e.message_key().to_owned()))?;
        self.pause();
        self.anchor = None;
        self.scrub = None;
        self.pending_seek = None;
        self.seek_flight = None;
        if let Some(document) = documents.active() {
            answers::call(documents, document.id(), "keepSelectionOnSeek", &[], session)?;
        }
        if documents.active().is_some() && settings.animation().timeline_mode == TimelineMode::Advanced {
            self.call("disableFrameDrafts", &[]);
        }
        view.set_timeline_selection(Selection::Empty);
        view.set_layers(Vec::new());
        view.set_apply_range(false);
        self.reveal_card = true;
        Ok(())
    }
    /// Pauses playback for another owner's edit (the Library's insert pauses first, as today's `pause()`).
    pub fn pause_playback(&mut self) { if self.playing() { self.pause(); } }
    fn pause(&mut self) {
        self.transport.pause();
        if let Some(Some(probe)) = &mut self.sync_probe
            && let Some(report) = probe.take()
        {
            eprintln!("audio sync: {report:?}");
        }
        self.audio_job = None;
        self.audio_start_on_submit = false;
        if let Some(audio) = &mut self.audio {
            audio.stop();
        }
        if let Some(plan) = self.audio_plan.take() {
            self.retired.push(Box::new(plan));
        }
    }
    fn call(&mut self, method: &str, args: &[Value]) {
        // The document hears of the frame on show before anything that depends on it.
        if method != "seek" && method != "keepSelectionOnSeek" {
            self.push_sync();
        }
        let mut value = Obj::new();
        value.set("method", Value::str(method));
        value.set("args", Value::array(args.to_vec()));
        self.calls.push(Value::object(value));
    }
    /// Queues the one call that tells the document which frame is on show.
    fn push_sync(&mut self) {
        if let Some(tick) = self.sync.take() {
            if self.model.mode == TimelineMode::Simple {
                self.call("keepSelectionOnSeek", &[]);
            }
            self.call("seek", &[Value::Num(tick), options("allowBeyondEnd", self.model.mode == TimelineMode::Advanced)]);
            self.seek_requested = Some(tick);
        }
    }
    /// Tells the document when its session is free. Playback tells it once, when it stops.
    fn flush_sync(&mut self) {
        if self.flight.is_none() && self.calls.is_empty() && !self.playing() && self.scrub.is_none() {
            self.push_sync();
        }
    }
    fn flush_calls(&mut self, documents: &mut Documents) -> Result<(), Msg> {
        if self.calls.is_empty() || self.flight.is_some() {
            return Ok(());
        }
        let document = documents.active().ok_or_else(invalid)?;
        let identity = (document.id(), document.lineage());
        if self.call_identity.is_some_and(|wanted| wanted != identity) {
            self.calls.clear();
            self.seek_requested = None;
            return Err(invalid());
        }
        self.call_identity = Some(identity);
        let request = crate::documents::Request::Call {
            document: identity.0,
            method: "@timeline".into(),
            args: std::mem::take(&mut self.calls),
            view: Value::Null,
        };
        match documents.dispatch(request) {
            Ok(crate::documents::Effect::Started(job)) => {
                self.flight = Some(job);
                Ok(())
            }
            Err((
                crate::documents::HostError::Documents(crate::documents::DocumentsError::Busy),
                crate::documents::Request::Call { args, .. },
            )) => {
                self.calls = args;
                Ok(())
            }
            Err((error, _)) => {
                self.call_identity = None;
                self.seek_requested = None;
                Err(Msg::new("native.timeline.operationFailed").with("detail", error.to_string()))
            }
            Ok(_) => Err(invalid()),
        }
    }
    pub(crate) fn completed(&mut self, documents: &Documents, stage: Option<&Surface>, success: bool) {
        if self.flight.take().is_none() {
            return;
        }
        let current = documents.active().map(|d| (d.id(), d.lineage()));
        if !success || current != self.call_identity {
            self.pause();
            self.pending_seek = None;
            self.seek_flight = None;
            self.seek_requested = None;
            self.call_identity = None;
            return;
        }
        if let Some(tick) = self.seek_requested.take() {
            // The document caught up. When nothing newer is on show its playhead is the playhead again; a frame it
            // moved to something else (a clamp at the end) is shown.
            if self.sync.is_none() && !self.playing() {
                let settled = documents.active().and_then(|d| d.view().ok()).map_or(tick, |v| v.tick);
                if self.shown.take().is_some_and(|shown| shown != settled) {
                    if let Some(stage) = stage {
                        let _ = stage.event(crate::stage::Event::Frame(settled));
                    }
                }
                self.model.tick = settled;
            }
        }
        self.call_identity = None;
    }
    pub fn finish(&mut self, documents: &mut Documents, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        self.settle(documents, session, stage)?;
        // Busy keeps the final scrub target and the initiating command in Core's deferred slot.
        self.flush_seek(documents, session, stage)?;
        self.flush_sync();
        self.flush_calls(documents)?;
        if self.range_pending || self.pending_seek.is_some() || self.sync.is_some() || self.flight.is_some() || !self.calls.is_empty() {
            return Err(Msg::new("app.preparing"));
        }
        if let Some(document) = documents.active() {
            if document.view().is_err() {
                return Err(Msg::new("app.preparing"));
            }
        }
        Ok(())
    }
    /// Ends playback and a scrub, as `finish` does, without waiting for the document: what a command that only shows
    /// another frame needs before it runs.
    pub fn settle(&mut self, documents: &mut Documents, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        let was_playing = self.playing();
        self.pause();
        self.scrub = None;
        if was_playing {
            if let Some(stage) = stage {
                stage.end_transport();
            }
            if self.flight.is_none() && self.calls.is_empty() && self.pending_seek.is_none()
                && let Some(document) = documents.active().filter(|document| document.view().is_ok())
            {
                // Preserve today's immediate finish when the session is already ready.
                answers::call(documents, document.id(), "endFrameDraftPreview", &[], session)?;
            } else {
                // The exclusive session may still be seeking. Its existing queue retains
                // terminal cleanup until completion; another finish must not enqueue it again.
                self.call("endFrameDraftPreview", &[]);
            }
        }
        Ok(())
    }
    fn seek(&mut self, tick: f64, documents: &mut Documents, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        if !tick.is_finite() {
            return Err(invalid());
        }
        let _ = (documents, session);
        // Shown at once, from the frames of the revision on show: no document call stands between a seek and its
        // picture. The document is told by one call when its session is free (`flush_sync`).
        let mut tick = tick.max(0.);
        if self.model.mode == TimelineMode::Simple && self.model.total > 0 {
            tick = tick.min(f64::from(self.model.total - 1));
        }
        self.shown = Some(tick);
        self.sync = Some(tick);
        self.model.tick = tick;
        self.model.geometry.reveal(tick, None, self.model.row_count, self.model.total);
        if self.scrub.is_some()
            && self.model.audio.scrub_sound
            && let (Some(audio), Some(p)) = (&mut self.audio, &self.projection)
        {
            audio.scrub(&p.audio, tick / p.fps);
        }
        if let Some(stage) = stage {
            let _ = stage.event(crate::stage::Event::Frame(tick));
        }
        Ok(())
    }
    fn flush_seek(&mut self, documents: &mut Documents, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        // Every scrub target is shown as it arrives: nothing waits for the one before it.
        self.seek_flight = None;
        if let Some(tick) = self.pending_seek.take() {
            self.seek(tick, documents, session, stage)?;
        }
        Ok(())
    }
    fn select_layer(
        &mut self,
        mut id: String,
        modifiers: Modifiers,
        documents: &mut Documents,
        view: &mut ViewState,
        session: &mut answers::Session,
    ) -> Result<usize, Msg> {
        let p = self.projection.as_ref().ok_or_else(invalid)?;
        let shown = &self.display;
        let row = |id: &str| shown.index.get(id).copied().filter(|&at| !p.rows[shown.rows[at]].folder);
        // A folder's row folds and unfolds; it is never a member of the selection.
        let mut index = row(&id).ok_or_else(invalid)?;
        let _ = session;
        let mut selected = if modifiers.toggle { view.layers().to_vec() } else { Vec::new() };
        if modifiers.extend {
            let first = self.anchor.map_or(index, |(row, _)| row).min(shown.rows.len().saturating_sub(1));
            selected.extend(
                shown.rows[first.min(index)..=first.max(index)].iter().map(|&at| &p.rows[at]).filter(|r| !r.folder).map(|r| r.id.clone()),
            );
        } else if let Some(at) = selected.iter().position(|s| *s == id) {
            if selected.len() > 1 {
                selected.remove(at);
                id = selected.last().cloned().ok_or_else(invalid)?;
                index = row(&id).unwrap_or(index);
            }
        } else {
            selected.push(id.clone());
        }
        view.set_layers(selected);
        // The camera's and the scene's tracks show their own Properties, a layer's row the selection's (`selectedTrackId`).
        view.set_context(match id.as_str() {
            "camera" => crate::view_state::InspectorContext::Camera,
            "scene" => crate::view_state::InspectorContext::Scene,
            _ => crate::view_state::InspectorContext::Auto,
        });
        let total = p.total;
        self.model.geometry.reveal(self.model.tick, Some(index), shown.rows.len(), total);
        let contents = self.model.mode == TimelineMode::Advanced && id != "camera";
        let same = documents.active().and_then(|d| d.view().ok()).is_some_and(|v| v.sheet_selection == Some((id.as_str(), contents)));
        if !same {
            self.call("selectSheetLayer", &[Value::str(&id), options("contents", contents)]);
        }
        Ok(index)
    }
    pub fn update(
        &mut self,
        event: Event,
        documents: &mut Documents,
        view: &mut ViewState,
        session: &mut answers::Session,
        settings: &Settings,
        stage: Option<&Surface>,
    ) -> Vec<Effect> {
        let mut effects = Vec::new();
        let result = match event {
            Event::Viewport { width, height } => {
                self.model.geometry.viewport(width, height);
                self.model.geometry.strip_left = geometry::FRAME_BAR;
                Ok(())
            }
            Event::Scroll { x, y } => {
                if self.model.mode == TimelineMode::Simple {
                    self.model.geometry.scroll_cards(x, self.model.card_count);
                } else {
                    self.model.geometry.scroll(x, y, self.model.row_count, self.model.total);
                }
                Ok(())
            }
            Event::RasterExport(active) => {
                self.raster_export = active;
                if active { self.finish(documents, session, stage) } else { Ok(()) }
            }
            Event::Zoom { tick_width, anchor } => {
                self.zoom(tick_width, anchor);
                Ok(())
            }
            Event::Fit => {
                self.fit();
                Ok(())
            }
            Event::Edit(edit) => self.edit(edit, documents, view, session, stage),
            Event::Wake { now } => self.wake(now, documents, session, stage).and_then(|()| self.edge_step(now, documents, view, session, stage)).and_then(|()| self.drain(documents, view, session, stage)),
            Event::EdgeDrag { point, origin, extend, now } => {
                self.edge = point.map(|point| {
                    if self.edge.is_none() {
                        self.model.geometry.reset_edge();
                    }
                    (point, extend, self.edge.map_or(now, |(_, _, at, _)| at), origin)
                });
                Ok(())
            }
            Event::Action { id, payload, now } => self.action(id, payload, now, documents, view, session, settings, stage),
        };
        // Nothing the timeline does is refused for being busy or answered with Preparing: an edit the document cannot take
        // yet waits in the queue, and a press that lands on nothing (past the rows, before the first rows arrive) does
        // nothing, silently.
        let quiet = |message: &Msg| message.key == invalid().key || message.key == "app.preparing";
        if let Err(message) = result.as_ref()
            && !quiet(message)
        {
            effects.push(warning(message.clone()));
        }
        for message in std::mem::take(&mut self.notices) {
            effects.push(warning(message));
            if let Some(reason) = self.failure.take() {
                effects.push(warning(Msg::owned(reason)));
            }
        }
        self.flush_sync();
        if let Err(message) = self.flush_calls(documents)
            && !quiet(&message)
        {
            effects.push(warning(message));
        }
        if self.audio_error && self.playing() {
            self.audio_error = false;
            effects.push(warning(Msg::new("native.timeline.audioUnavailable")));
        }
        effects.push(Effect::RequestFrame);
        effects
    }
    #[allow(clippy::too_many_arguments)]
    fn action(
        &mut self,
        id: CommandId,
        payload: Payload,
        now: u64,
        documents: &mut Documents,
        view: &mut ViewState,
        session: &mut answers::Session,
        settings: &Settings,
        stage: Option<&Surface>,
    ) -> Result<(), Msg> {
        use CommandId::*;
        if documents.active().is_none() {
            return Err(invalid());
        }
        if (id == TimelineSelectCell && self.model.mode != TimelineMode::Advanced)
            || (id == TimelineSelectCard && self.model.mode != TimelineMode::Simple)
        {
            return Err(invalid());
        }
        let terminal = id == Cancel || (matches!(id, Play | PlayPan) && self.playing());
        // What only moves the frame on show needs no free session: it never waits for the document.
        let shows = matches!(id, TimelineSeek | TimelineGoToFrame | TimelineSetFps | TimelineScrub | Play | PlayPan | FirstFrame | PreviousFrame | NextFrame | LastFrame);
        // Selecting and moving through the sheet only needs its rows, which stay on show while the document is busy;
        // before the first rows of a document arrive there is nothing to press.
        if self.projection.is_none() && !terminal && !shows {
            return Ok(());
        }
        let modifiers = if let Payload::Modifiers(modifiers) = &payload { *modifiers } else { Modifiers::default() };
        let global = payload == Payload::GlobalNavigation;
        if matches!(id, AddFrame | ExtendKeyframe | DeleteFrame | InsertBlankKey | InsertCopiedKey | RemoveFrames | ClearKeys) {
            return self.edit(Edit::Frame(id), documents, view, session, stage);
        }
        if id == ToggleOnion {
            self.model.onion.on = !self.model.onion.on;
            return Ok(());
        }
        match (id, payload) {
            (Play | PlayPan, _) => {
                if self.playing() {
                    // Stopping only stops: the document hears where playback ended through the queued call, and
                    // nothing here waits for it.
                    self.settle(documents, session, stage)?;
                    self.flush_sync();
                    return Ok(());
                }
                if self.raster_export {
                    return Err(Msg::new("app.finishOrCancelTheExportBeforePlaying"));
                }
                // Before the stage exists there is nothing to play yet; the press is not refused with words.
                let Some(stage) = stage else {
                    return Ok(());
                };
                if self.transport.start(self.model.tick, self.model.total, now) {
                    self.quality = Default::default();
                    self.automatic_quality = settings.animation().playback_quality == crate::settings::PlaybackQuality::Auto;
                    if settings.animation().fit_view_on_playback {
                        let _ = stage.event(crate::stage::Event::FitCanvas);
                    }
                    stage.playback_quality(settings.animation().playback_quality);
                    if let (Some(audio), Some(p)) = (&mut self.audio, &self.projection) {
                        if p.audible {
                            let (first, end) = transport::normalize(self.transport.model.range, p.total);
                            self.audio_job =
                                Some(audio.prepare(&p.audio, first as f64 / p.fps, end as f64 / p.fps, crate::audio::Then::Hold));
                        }
                    }
                }
                self.wake(now, documents, session, Some(stage))
            }
            (TimelineSetFps, Payload::Number(fps)) => {
                if !fps.is_finite() {
                    return Err(invalid());
                }
                self.call("setFPS", &[Value::Num(fps)]);
                Ok(())
            }
            (TimelineSeek | TimelineGoToFrame, Payload::Number(value)) => {
                self.seek(if id == TimelineGoToFrame { value.round() - 1. } else { value }, documents, session, stage)
            }
            (TimelineSeek, Payload::EffectKey(value)) => {
                if !value.is_finite() { return Err(invalid()); }
                self.call("seek", &[Value::Num(value), options("allowBeyondEnd", true)]);
                self.seek_requested = Some(value);
                self.model.geometry.reveal(value, None, self.model.row_count, self.model.total);
                Ok(())
            }
            (TimelinePlaybackRange, Payload::EntireRange) => {
                self.transport.range(None, self.model.total);
                Ok(())
            }
            (TimelinePlaybackRange, Payload::Range { first, last }) => {
                if !first.is_finite() || !last.is_finite() {
                    return Err(invalid());
                }
                self.transport
                    .range(Some(((first.min(last).round() - 1.).max(0.) as u32, first.max(last).round().max(0.) as u32)), self.model.total);
                Ok(())
            }
            (TimelineGoToFrame | TimelineSetFps | TimelinePlaybackRange, Payload::None) => {
                self.model.editor = Some(id);
                Ok(())
            }
            (TimelineSelectLayer, Payload::Layer { id, modifiers }) => {
                let index = self.select_layer(id, modifiers, documents, view, session)?;
                if !modifiers.extend {
                    self.anchor = Some((index, self.model.tick as usize));
                }
                Ok(())
            }
            (TimelineSelectCell, cell @ (Payload::Cell { .. } | Payload::CellAt { .. })) => {
                let (row, tick, modifiers) = match cell {
                    Payload::Cell { point, modifiers } => {
                        let row = self.model.geometry.row(point[1], self.model.row_count).ok_or_else(invalid)?;
                        let tick = self.model.geometry.tick(point[0]).ok_or_else(invalid)? as usize;
                        (row, tick, modifiers)
                    }
                    Payload::CellAt { id, tick, modifiers } if tick < self.model.total => {
                        let row = *self.display.index.get(&id).ok_or_else(invalid)?;
                        (row, tick as usize, modifiers)
                    }
                    _ => return Err(invalid()),
                };
                let p = self.projection.as_ref().ok_or_else(invalid)?;
                let layer = &p.rows[*self.display.rows.get(row).ok_or_else(invalid)?];
                if layer.folder {
                    return Ok(());
                }
                let id = layer.id.clone();
                self.select_layer(id, modifiers, documents, view, session)?;
                let first = if modifiers.extend { self.anchor.map_or(tick, |(_, tick)| tick) } else { tick };
                view.set_timeline_selection(Selection::Span { first: first.min(tick), last: first.max(tick) });
                if !modifiers.extend {
                    self.anchor = Some((row, tick));
                }
                self.seek(tick as f64, documents, session, stage)
            }
            (TimelineSelectCard, Payload::Card { index, modifiers }) => {
                let p = self.projection.as_ref().ok_or_else(invalid)?;
                let tick = p.cards.get(index).ok_or_else(invalid)?.tick;
                let chosen = if modifiers.extend {
                    let from = self.anchor.map_or(index, |(_, index)| index).min(p.cards.len() - 1);
                    Selection::items(
                        p.cards[from.min(index)..=from.max(index)]
                            .iter()
                            .map(|card| if p.sheet { card.tick as usize } else { card.index })
                            .collect(),
                    )
                } else {
                    let at = if p.sheet { tick as usize } else { index };
                    Selection::Span { first: at, last: at }
                };
                view.set_timeline_selection(chosen);
                if !modifiers.extend {
                    self.anchor = Some((0, index));
                }
                self.model.geometry.reveal_card(index, p.cards.len());
                self.seek(tick as f64, documents, session, stage)
            }
            (TimelineScrub, Payload::Scrub { phase, x }) => {
                if phase == Phase::Cancel {
                    self.scrub = None;
                    self.pending_seek = None;
                    if let Some(audio) = &mut self.audio {
                        audio.end_scrub();
                    }
                    return Ok(());
                }
                let tick = self.model.geometry.tick(x).ok_or_else(invalid)?;
                self.pending_seek = Some(tick as f64);
                let origin = if phase == Phase::Begin {
                    self.model.geometry.reset_edge();
                    x
                } else {
                    self.scrub.map_or(x, |(_, _, origin)| origin)
                };
                self.scrub = (phase != Phase::End).then_some((x, now, origin));
                if phase == Phase::End {
                    if let Some(audio) = &mut self.audio {
                        audio.end_scrub();
                    }
                }
                self.flush_seek(documents, session, stage)
            }
            (SelectAll, _) => {
                let p = self.projection.as_ref().ok_or_else(invalid)?;
                view.set_layers(p.rows.iter().filter(|r| !r.folder).map(|r| r.id.clone()).collect());
                view.set_timeline_selection(if self.model.mode == TimelineMode::Simple {
                    Selection::items(p.cards.iter().map(|c| if p.sheet { c.tick as usize } else { c.index }).collect())
                } else {
                    Selection::Span { first: 0, last: p.total.saturating_sub(1) as usize }
                });
                Ok(())
            }
            (Cancel, _) => {
                self.pending_seek = None;
                self.scrub = None;
                self.model.editor = None;
                // Escape stops at once, as a pause does; nothing waits for the document.
                self.settle(documents, session, stage)?;
                self.flush_sync();
                Ok(())
            }
            (
                FirstFrame | PreviousFrame | NextFrame | LastFrame | PreviousKeyframe | NextKeyframe | PreviousExposure | NextExposure
                | TimelineLayerUp | TimelineLayerDown,
                _,
            ) => {
                let p = self.projection.as_ref().ok_or_else(invalid)?;
                let tick = self.model.tick;
                // Global transport actions preserve the timeline's selection. Only
                // focused cell navigation may move beyond the document's last tick.
                if global && self.model.mode == TimelineMode::Advanced && matches!(id, FirstFrame | PreviousFrame | NextFrame | LastFrame) {
                    let end = p.total.saturating_sub(1) as f64;
                    let next = match id { FirstFrame => 0., LastFrame => end, PreviousFrame => (tick - 1.).max(0.), _ => (tick + 1.).min(end) };
                    return self.seek(next.clamp(0., end), documents, session, stage);
                }
                if self.model.mode == TimelineMode::Simple {
                    let at = p.cards.partition_point(|card| card.tick as f64 <= tick).saturating_sub(1);
                    // Today's shared hotkey adapter treats both layer arrows as +1 in Simple mode.
                    let index = match id {
                        FirstFrame => 0,
                        LastFrame => p.cards.len().saturating_sub(1),
                        PreviousFrame | PreviousExposure | PreviousKeyframe => at.saturating_sub(1),
                        _ => (at + 1).min(p.cards.len().saturating_sub(1)),
                    };
                    return self.action(
                        TimelineSelectCard,
                        Payload::Card { index, modifiers },
                        now,
                        documents,
                        view,
                        session,
                        settings,
                        stage,
                    );
                }
                let shown = &self.display;
                let at = shown.index.get(&self.model.active_layer).or_else(|| view.layers().last().and_then(|id| shown.index.get(id))).copied().unwrap_or(0);
                if matches!(id, PreviousKeyframe | NextKeyframe) {
                    let keys = &p.rows[*shown.rows.get(at).ok_or_else(invalid)?].exposures;
                    let next = if id == PreviousKeyframe {
                        keys.partition_point(|k| (k.tick as f64) < tick).checked_sub(1).and_then(|i| keys.get(i))
                    } else {
                        keys.get(keys.partition_point(|k| k.tick as f64 <= tick))
                    };
                    return self.seek(next.map_or(tick, |key| key.tick as f64), documents, session, stage);
                }
                let row = match id {
                    TimelineLayerUp => shown.neighbors.get(at).map_or(at, |n| n.0),
                    TimelineLayerDown => shown.neighbors.get(at).map_or(at, |n| n.1),
                    _ => at,
                };
                let next = match id {
                    FirstFrame => 0.,
                    LastFrame => p.total.saturating_sub(1) as f64,
                    PreviousFrame | PreviousExposure => (tick - 1.).max(0.),
                    NextFrame | NextExposure => tick + 1.,
                    _ => tick,
                };
                let layer = p.rows[*shown.rows.get(row).ok_or_else(invalid)?].id.clone();
                self.select_layer(layer, modifiers, documents, view, session)?;
                let first = if modifiers.extend { self.anchor.map_or(next as usize, |(_, tick)| tick) } else { next as usize };
                view.set_timeline_selection(Selection::Span { first: first.min(next as usize), last: first.max(next as usize) });
                if !modifiers.extend {
                    self.anchor = Some((row, next as usize));
                }
                self.seek(next, documents, session, stage)
            }
            _ => Err(invalid()),
        }
    }
    /// Whether playback's frame has been failing for longer than a person would wait: a second and a half.
    fn gave_up(&mut self, now: u64) -> bool {
        let since = *self.failing.get_or_insert(now);
        now.saturating_sub(since) >= 1500
    }
    /// Ends playback because its frame could not be made, keeping the reason for the person.
    fn stop_failed(&mut self, stage: &Surface, reason: String) -> Msg {
        self.failing = None;
        self.failure = Some(reason);
        self.pause();
        stage.end_transport();
        Msg::new("native.timeline.frameUnavailable")
    }
    fn wake(&mut self, now: u64, documents: &mut Documents, session: &mut answers::Session, stage: Option<&Surface>) -> Result<(), Msg> {
        self.transport.observe(now);
        if let Some((x, at, origin)) = self.scrub {
            if self.model.geometry.edge_active(x, origin)
                && self.model.geometry.scrub_edge(x, now.saturating_sub(at), self.model.row_count, self.model.total)
            {
                self.pending_seek = self.model.geometry.tick(x).map(f64::from);
            }
            self.scrub = Some((x, now, origin));
        }
        self.flush_seek(documents, session, stage)?;
        let Some(stage) = stage else {
            return Ok(());
        };
        if self.automatic_quality
            && self.quality.update(self.transport.model.measured_fps, self.model.fps, now, self.transport.model.state == State::Buffering)
        {
            stage.playback_quality(match self.quality.index {
                1 => crate::settings::PlaybackQuality::Medium,
                2 => crate::settings::PlaybackQuality::Low,
                _ => crate::settings::PlaybackQuality::Normal,
            });
        }
        if let Some(demand) = stage.take_submission() {
            // Preparation/submission may have stalled since the earlier clock read. Match today's 1.5-frame re-anchor.
            if self.audio.as_ref().is_some_and(|audio| matches!(audio.reading(), styk_services::audio::clock::Reading::Running { sample, .. } if sample / crate::audio::RATE as f64 > (demand.tick + 1.5) / self.model.fps)) {
                self.audio_start_on_submit = true;
            }
            if self.transport.submitted(demand, now, self.model.fps) && self.audio_start_on_submit {
                self.audio_start_on_submit = false;
                if !self.audio_failed {
                    if let (Some(audio), Some(plan)) = (&mut self.audio, &self.audio_plan) {
                        let (_, end) = transport::normalize(self.transport.model.range, self.model.total);
                        audio.play(
                            plan.clone(),
                            (demand.tick / self.model.fps * crate::audio::RATE as f64).round() as u64,
                            (end as f64 / self.model.fps * crate::audio::RATE as f64).round() as u64,
                        );
                    }
                }
            }
        }
        let mut preparation_failed = false;
        if let Some(audio) = &mut self.audio {
            for event in audio.poll() {
                match event {
                    crate::audio::Event::Ready { job, plan } if self.audio_job == Some(job) => {
                        if let Some(old) = self.audio_plan.replace(plan) {
                            self.retired.push(Box::new(old));
                        }
                        self.audio_job = None;
                    }
                    crate::audio::Event::DeviceLost => {
                        self.audio_failed = true;
                        self.audio_error = true;
                        self.audio_job = None;
                        audio.stop();
                    }
                    crate::audio::Event::Failed { job, .. } if self.audio_job == Some(job) => {
                        self.audio_job = None;
                        audio.stop();
                        preparation_failed = true;
                    }
                    crate::audio::Event::Failed { .. } => {}
                    crate::audio::Event::Ready { plan, .. } => self.retired.push(Box::new(plan)),
                    crate::audio::Event::Started { .. } => {}
                    // A recording that decoded here longer or shorter than its project says still plays, fitted to its
                    // clips; the person is told once per recording, with today's message for it.
                    crate::audio::Event::Differing { recordings, .. } => {
                        for recording in recordings {
                            if self.differing_told.insert(recording.asset_id.clone()) {
                                self.notices.push(Msg::new("errors.audioEngine.theDecodedDurationOfHasChanged").with("name", recording.name));
                            }
                        }
                    }
                }
            }
        }
        if preparation_failed {
            self.pause();
            stage.end_transport();
            return Err(Msg::new("native.timeline.audioPreparationFailed"));
        }
        if self.projection.is_none() || !self.playing() {
            return Ok(());
        }
        let status = stage.status();
        if matches!(status, crate::stage::PaintStatus::Closed) || (matches!(status, crate::stage::PaintStatus::Failed(_)) && self.gave_up(now)) {
            return Err(self.stop_failed(stage, format!("the stage's picture at frame {}: {status:?}", self.model.tick.floor() as i64 + 1)));
        }
        let mut failed = matches!(status, crate::stage::PaintStatus::Failed(_));
        if !self.audio_failed && self.audio_job.is_none() && self.audio_plan.is_none() {
            if let (Some(audio), Some(p)) = (&mut self.audio, &self.projection) {
                if p.audible {
                    let (first, end) = transport::normalize(self.transport.model.range, p.total);
                    self.audio_job = Some(audio.prepare(&p.audio, first as f64 / p.fps, end as f64 / p.fps, crate::audio::Then::Hold));
                }
            }
        }
        let next = self.transport.next(self.model.tick, self.model.total);
        let range = transport::normalize(self.transport.model.range, self.model.total);
        let startup = self.transport.model.state == State::Starting;
        let ready = match next
            .map(|next| stage.prepare_playback(next as u32, range.0..range.1, self.transport.model.looping, startup, self.model.fps))
        {
            None => true,
            Some(Ok(ready)) => ready,
            Some(Err(error)) => {
                // One frame ahead that cannot be made does not end playback: the picture on show stays, and playback goes
                // on when the frame arrives. It ends only when the frame keeps failing.
                failed = true;
                if self.gave_up(now) {
                    return Err(self.stop_failed(stage, format!("the frame after {}: {error:?}", self.model.tick.floor() as i64 + 1)));
                }
                false
            }
        };
        // Neither the picture nor the frame ahead is failing: the grace period starts over.
        if !failed {
            self.failing = None;
        }
        let audible = self.projection.as_ref().is_some_and(|p| p.audible);
        // No output (none opened, no device): the picture plays on in silence, as `styk_host::Options::audio` promises.
        let audio = if self.audio_failed || !audible || self.audio.is_none() {
            Audio::Silent
        } else if self.audio_job.is_some() {
            Audio::Preparing
        } else if self.transport.model.state == State::Starting && self.audio_plan.is_some() {
            Audio::Silent
        } else {
            use styk_services::audio::clock::Reading;
            match self.audio.as_ref().map(|audio| audio.reading()) {
                Some(Reading::Pending | Reading::Starting) => Audio::Starting,
                Some(Reading::Running { sample, .. }) => Audio::Running(sample / crate::audio::RATE as f64),
                _ => Audio::Silent,
            }
        };
        if let Some(demand) = self.transport.tick(now, self.model.tick, self.model.fps, self.model.total, audio, ready) {
            if let Audio::Running(clock) = audio
                && let Some(probe) = self.sync_probe.get_or_insert_with(super::sync::Probe::from_env)
            {
                probe.record(now, demand.tick / self.model.fps - clock);
            }
            let previous = self.model.tick;
            // The paced frame goes straight to the stage; the document hears where playback stopped.
            let _ = (&documents, &session);
            self.shown = Some(demand.tick);
            self.sync = Some(demand.tick);
            self.model.tick = demand.tick;
            self.model.geometry.reveal(demand.tick, None, self.model.row_count, self.model.total);
            stage.transport_frame(demand);
            if !self.audio_failed {
                if let (Some(audio), Some(_plan)) = (&mut self.audio, &self.audio_plan) {
                    if !matches!(audio.reading(), styk_services::audio::clock::Reading::Running { .. }) || demand.tick < previous {
                        audio.stop();
                        self.audio_start_on_submit = true;
                    }
                }
            }
        } else if self.transport.model.state == State::Buffering {
            if let Some(audio) = &mut self.audio {
                audio.stop();
            }
        } else if !self.playing() {
            self.pause();
            stage.end_transport();
        }
        Ok(())
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        if let Some(worker) = self.range_worker.take() {
            worker.shutdown(Box::new(std::mem::take(&mut self.range_current)));
        }
        if let Some(worker) = self.worker.take() {
            worker.shutdown(Box::new((self.projection.take(), std::mem::take(&mut self.retired), self.audio_plan.take())));
        }
    }
}

#[cfg(test)]
mod mobile_window_tests {
    use super::*;

    #[test]
    fn busy_seek_keeps_the_layer_only_for_the_same_document_and_lineage() {
        use crate::documents::{HostOptions, PreparedDocument, Request as DocumentRequest};
        use crate::engine::{Budgets, Engine};
        use styk_services::{ManualSpawner, files::fake::MemoryFiles};

        let source = include_bytes!("../../../../tests/edit/startup.document.json");
        let engine = Engine::new(|| 0., Budgets::for_device(None));
        let prepared = PreparedDocument::open_bytes(&engine, Arc::from(source.as_slice()), "Project.styk", &|| false).unwrap();
        let mut documents = Documents::new();
        documents
            .attach_host(HostOptions {
                engine,
                spawner: Arc::new(ManualSpawner::default()),
                files: Arc::new(MemoryFiles::default()),
                startup: styk_doc::json::parse(source).unwrap(),
                clock: Arc::new(|| 0.),
                notify: Arc::new(|| {}),
            })
            .unwrap();
        let document = documents.open(prepared).map_err(|(error, _)| error).unwrap();
        let (mut panel, mut view, settings) = (Panel::default(), ViewState::default(), Settings::default());
        panel.refresh(&documents, &mut view, &settings);
        assert_eq!(panel.model.active_layer, "layer-1");

        // A manual spawner keeps the session off the foreground until we choose to run its job.
        let seek = DocumentRequest::Call { document, method: "seek".into(), args: vec![Value::Num(0.)], view: Value::Null };
        assert!(documents.dispatch(seek).is_ok());
        assert!(documents.active().unwrap().records().is_err());
        panel.refresh(&documents, &mut view, &settings);
        assert_eq!(panel.model.active_layer, "layer-1");

        let identity = panel.model.identity.unwrap();
        panel.model.identity = Some(Identity { lineage: identity.lineage + 1, ..identity });
        panel.refresh(&documents, &mut view, &settings);
        assert!(panel.model.active_layer.is_empty(), "a different lineage must not borrow a stale layer");
        panel.model.active_layer = "prior-file".into();
        panel.refresh(&Documents::new(), &mut view, &settings);
        assert!(panel.model.active_layer.is_empty(), "closing a document clears the layer");
    }

    #[test]
    fn front_end_windows_do_not_depend_on_the_desktop_viewport() {
        let id = Identity { document: DocumentId::preview(8), lineage: 9, revision: 10 };
        let mut p = project(id, &Value::Null);
        let mut row = p.rows[1].clone();
        row.folder = true;
        row.kind = RowKind::Folder;
        for i in 0..40 {
            row.id = format!("folder-{i}");
            p.rows.push(row.clone());
            p.parents.push(None);
        }
        let mut panel = Panel::default();
        panel.model.identity = Some(id);
        panel.display.collapsed.insert("folder-33".into());
        panel.display.rebuild(&p, "");
        panel.projection = Some(p);
        assert!(panel.projection_current());
        assert!(panel.model.layers.is_empty());
        let shown = panel.rows_in(35, 2).map(|(row, folded)| (row.id.as_str(), folded)).collect::<Vec<_>>();
        assert_eq!(shown, [("folder-33", true), ("folder-34", false)]);
        assert_eq!(panel.rows_in(41, usize::MAX).count(), 1);
        assert_eq!(panel.rows_in(usize::MAX, usize::MAX).count(), 0);

        panel.model.identity = Some(Identity { revision: 11, ..id });
        assert!(!panel.projection_current());
        assert_eq!(panel.rows_in(35, 2).count(), 2, "keep shown content while the worker catches up");
        panel.model.identity = Some(Identity { lineage: 10, ..id });
        assert_eq!(panel.rows_in(35, 2).count(), 0, "never return rows of a previous document incarnation");
    }
}
